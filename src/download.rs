use anyhow::Context;
use dialoguer::Confirm;
use futures_util::StreamExt;
use indicatif::ProgressBar;
use netease_qq_music_api::{
    MusicClient,
    models::{LoginToken, Platform, Song, SongQuality},
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;

use crate::auth;
use crate::file::{create_output_dir, detect_extension, sanitize_filename};
use crate::metadata;
use crate::progress::{DownloadProgress, truncate_song_message};

static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(600))
        .build()
        .expect("创建 HTTP 客户端失败")
});

const SONG_TIMEOUT: Duration = Duration::from_secs(600);
const DOWNLOAD_PROGRESS_INTERVAL: Duration = Duration::from_millis(120);
const DOWNLOAD_PROGRESS_BYTE_STEP: u64 = 512 * 1024;

/// 下载配置：将所有跨函数穿透的参数收敛到一个 struct。
pub struct DownloadConfig {
    pub platform: Platform,
    pub quality: SongQuality,
    pub output_dir: PathBuf,
    pub concurrency: usize,
    pub skip_prompt: bool,
    pub save_lrc: bool,
}

/// 单曲下载（通过 ID）。
pub async fn download_single(
    client: Arc<MusicClient>,
    id: &str,
    config: &DownloadConfig,
    token: Option<LoginToken>,
) -> anyhow::Result<()> {
    let songs = client
        .detail()
        .song()
        .id(id)
        .platform(config.platform)
        .send()
        .await
        .context("获取歌曲详情失败")?;

    if songs.songs.is_empty() {
        anyhow::bail!("未找到歌曲: {}", id);
    }

    let output_dir = create_output_dir(&config.output_dir, None);
    download_songs(client, &songs.songs, config, &output_dir, token).await
}

/// 专辑/歌单下载（通过 ID）。
pub async fn download_collection(
    client: Arc<MusicClient>,
    id: &str,
    is_playlist: bool,
    config: &DownloadConfig,
    token: Option<LoginToken>,
) -> anyhow::Result<()> {
    let (name, songs) = if is_playlist {
        let id_u64: u64 = id.parse().context("歌单 ID 必须是数字")?;
        let detail = client
            .detail()
            .playlist()
            .id(id_u64)
            .platform(config.platform)
            .send()
            .await
            .context("获取歌单详情失败")?;
        (detail.name, detail.songs)
    } else {
        let detail = client
            .detail()
            .album()
            .id(id)
            .platform(config.platform)
            .send()
            .await
            .context("获取专辑详情失败")?;
        (detail.name, detail.songs)
    };

    if songs.is_empty() {
        anyhow::bail!("{} 中没有歌曲", if is_playlist { "歌单" } else { "专辑" });
    }

    let prefix = if is_playlist { "playlist" } else { "album" };
    let dir_name = format!("{}-{}", prefix, sanitize_filename(&name));
    let output_dir = create_output_dir(&config.output_dir, Some(&dir_name));

    // 预览确认
    println!(
        "\n{}: \"{}\" ({} 首)",
        if is_playlist { "歌单" } else { "专辑" },
        name,
        songs.len()
    );

    let preview_count = songs.len().min(5);
    for song in songs.iter().take(preview_count) {
        let artist_str = song
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        println!("  {}. {} - {}", song.id, song.name, artist_str);
    }
    if songs.len() > preview_count {
        println!("  ... 及 {} 首", songs.len() - preview_count);
    }

    if !config.skip_prompt
        && !Confirm::new()
            .with_prompt(format!("开始下载 {} 首歌曲？", songs.len()))
            .default(true)
            .interact()
            .unwrap_or(false)
    {
        anyhow::bail!("用户取消下载");
    }

    download_songs(client, &songs, config, &output_dir, token).await
}

/// 核心：并行下载歌曲列表。
async fn download_songs(
    client: Arc<MusicClient>,
    songs: &[Song],
    config: &DownloadConfig,
    output_dir: &Path,
    token: Option<LoginToken>,
) -> anyhow::Result<()> {
    let total = songs.len();
    let progress = Arc::new(DownloadProgress::new(total as u64));
    let semaphore = Arc::new(Semaphore::new(config.concurrency));

    let mut handles = tokio::task::JoinSet::new();

    for song in songs {
        let client = Arc::clone(&client);
        let song = song.clone();
        let platform = config.platform;
        let quality = config.quality.clone();
        let save_lrc = config.save_lrc;
        let token = token.clone();
        let output_dir = output_dir.to_path_buf();
        let sem = Arc::clone(&semaphore);
        let progress = Arc::clone(&progress);

        handles.spawn(async move {
            let _permit = sem.acquire_owned().await.expect("信号量异常");
            let pb = progress.add_song(&format!("{} - {}", song.name, artist_str(&song)));
            let result = tokio::time::timeout(
                SONG_TIMEOUT,
                download_one(
                    client,
                    &song,
                    platform,
                    quality,
                    &output_dir,
                    &pb,
                    token,
                    save_lrc,
                ),
            )
            .await;
            let download_result = match result {
                Ok(Ok(outcome)) => {
                    if outcome.skipped {
                        DownloadResult::Skipped {
                            name: outcome.display_name,
                        }
                    } else {
                        DownloadResult::Success {
                            name: outcome.display_name,
                            cover_missing: outcome.cover_missing,
                        }
                    }
                }
                Ok(Err(e)) => DownloadResult::Failure {
                    name: song.name.clone(),
                    error: format!("{:#}", e),
                },
                Err(_) => DownloadResult::Failure {
                    name: song.name.clone(),
                    error: "下载超时".to_string(),
                },
            };
            (pb, download_result)
        });
    }

    // 收集结果，按完成顺序处理以保证进度条及时更新
    let mut results: Vec<DownloadResult> = Vec::with_capacity(total);
    while let Some(result) = handles.join_next().await {
        match result {
            Ok((pb, r)) => {
                progress.inc_completed();
                progress.finish_song(&pb, r.progress_message());
                results.push(r);
            }
            Err(e) => {
                progress.inc_completed();
                results.push(DownloadResult::Failure {
                    name: String::from("(task)"),
                    error: format!("任务异常: {:#}", e),
                });
            }
        }
    }

    progress.finish_all();

    // 汇总
    let success: Vec<_> = results
        .iter()
        .filter(|r| matches!(r, DownloadResult::Success { .. }))
        .collect();
    let failed: Vec<_> = results
        .iter()
        .filter(|r| matches!(r, DownloadResult::Failure { .. }))
        .collect();
    let skipped: Vec<_> = results
        .iter()
        .filter(|r| matches!(r, DownloadResult::Skipped { .. }))
        .collect();
    let cover_missing: Vec<_> = results
        .iter()
        .filter(|r| {
            matches!(
                r,
                DownloadResult::Success {
                    cover_missing: true,
                    ..
                }
            )
        })
        .collect();

    eprintln!("下载完成: {}/{} 成功", success.len(), total);

    if !skipped.is_empty() {
        eprintln!("{} 首跳过（文件已存在）:", skipped.len());
        for s in &skipped {
            if let DownloadResult::Skipped { name } = s {
                eprintln!("  ⏭ {}", name);
            }
        }
    }

    if !failed.is_empty() {
        eprintln!("{} 首失败:", failed.len());
        for f in &failed {
            if let DownloadResult::Failure { name, error, .. } = f {
                eprintln!("  ✗ {} — {}", name, error);
            }
        }
    }

    if !cover_missing.is_empty() {
        eprintln!("{} 首封面下载失败（音频已下载）:", cover_missing.len());
        for item in &cover_missing {
            if let DownloadResult::Success { name, .. } = item {
                eprintln!("  ! {}", name);
            }
        }
    }

    Ok(())
}

/// 下载单首歌曲的完整流程。
#[allow(clippy::too_many_arguments)]
async fn download_one(
    client: Arc<MusicClient>,
    song: &Song,
    platform: Platform,
    quality: SongQuality,
    output_dir: &Path,
    pb: &ProgressBar,
    token: Option<LoginToken>,
    save_lrc: bool,
) -> anyhow::Result<DownloadOutcome> {
    // 1. 获取播放 URL
    pb.set_message("获取下载链接...");
    let url_req = client
        .playback()
        .url()
        .id(&song.id)
        .level(quality)
        .platform(platform);
    let url_result = if let Some(ref t) = token {
        url_req.login(auth::token_ref(t)).send().await
    } else {
        url_req.send().await
    }
    .context("获取播放 URL 失败")?;

    if url_result.url.is_empty() {
        anyhow::bail!("未获取到下载链接（可能需要登录或歌曲已下架）");
    }

    // 2. 确定文件名
    let artist_s = artist_str(song);
    let title_safe = sanitize_filename(&song.name);
    let artist_safe = sanitize_filename(&artist_s);
    let ext = detect_extension(&url_result.url);
    let file_path = output_dir.join(format!("{} - {}.{}", title_safe, artist_safe, ext));
    let display_name = format!("{} - {}.{}", song.name, artist_s, ext);

    // 文件已存在则跳过
    if file_path.exists() {
        return Ok(DownloadOutcome {
            display_name,
            cover_missing: false,
            skipped: true,
        });
    }

    pb.set_message(truncate_song_message(&display_name));

    // 3. 下载音频
    download_audio(&url_result.url, &file_path, pb).await?;

    // 4. 获取歌词
    pb.set_message("获取歌词...");
    let lyric = client
        .playback()
        .lyric()
        .id(&song.id)
        .platform(platform)
        .send()
        .await
        .ok();

    if save_lrc {
        if let Some(ref lyric) = lyric {
            if !lyric.lyric.is_empty() {
                metadata::save_external_lrc(&file_path, &lyric.lyric).ok();
            }
        }
    }

    // 5. 下载封面（3 次重试）
    pb.set_message("下载封面...");
    let cover = download_cover_with_retries(&song.pic_url, 3).await;
    let cover_missing = cover.is_none();

    // 6. 嵌入元数据（spawn_blocking 避免阻塞 async runtime）
    pb.set_message("写入元数据...");
    let lrc = lyric.as_ref().map_or_else(String::new, |l| l.lyric.clone());
    let meta_path = file_path.clone();
    let meta_song = song.clone();
    let meta_cover = cover.clone();
    tokio::task::spawn_blocking(move || {
        metadata::embed_metadata(&meta_path, &meta_song, &lrc, meta_cover.as_deref())
    })
    .await
    .ok()
    .and_then(|r| r.ok());

    Ok(DownloadOutcome {
        display_name,
        cover_missing,
        skipped: false,
    })
}

/// 流式下载音频文件。
async fn download_audio(url: &str, path: &Path, pb: &ProgressBar) -> anyhow::Result<()> {
    let response = HTTP.get(url).send().await.context("请求下载链接失败")?;

    let total = response.content_length().unwrap_or(0);
    if total > 0 {
        pb.set_length(total);
    }

    let mut file = tokio::fs::File::create(path)
        .await
        .context("创建文件失败")?;

    let mut stream = response.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_progress_update = Instant::now();
    let mut last_progress_bytes = 0;

    while let Some(chunk) = stream.next().await {
        let chunk = chunk.context("下载数据流中断")?;
        file.write_all(&chunk).await.context("写入文件失败")?;
        downloaded += chunk.len() as u64;

        let elapsed = last_progress_update.elapsed();
        let byte_delta = downloaded.saturating_sub(last_progress_bytes);
        let is_complete = total > 0 && downloaded >= total;
        if elapsed >= DOWNLOAD_PROGRESS_INTERVAL
            || byte_delta >= DOWNLOAD_PROGRESS_BYTE_STEP
            || is_complete
        {
            pb.set_position(downloaded);
            last_progress_update = Instant::now();
            last_progress_bytes = downloaded;
        }
    }

    pb.set_position(downloaded);
    file.flush().await.context("刷新文件缓冲区失败")?;
    Ok(())
}

/// 下载封面图，失败时重试指定次数。
async fn download_cover_with_retries(url: &str, max_retries: u32) -> Option<Vec<u8>> {
    for attempt in 1..=max_retries {
        if let Ok(resp) = HTTP.get(url).send().await {
            if let Ok(bytes) = resp.bytes().await {
                if !bytes.is_empty() {
                    return Some(bytes.to_vec());
                }
            }
        }
        if attempt < max_retries {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    }
    None
}

fn artist_str(song: &Song) -> String {
    song.artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(",")
}

struct DownloadOutcome {
    display_name: String,
    cover_missing: bool,
    skipped: bool,
}

enum DownloadResult {
    Success { name: String, cover_missing: bool },
    Failure { name: String, error: String },
    Skipped { name: String },
}

impl DownloadResult {
    fn progress_message(&self) -> String {
        match self {
            DownloadResult::Success { name, .. } => format!("✓ {name}"),
            DownloadResult::Failure { name, .. } => format!("✗ {name}"),
            DownloadResult::Skipped { name } => format!("⏭ {name}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[tokio::test]
    async fn joinset_results_in_completion_order() {
        // 验证 JoinSet 按完成顺序返回结果（非插入顺序），
        // 这是进度条实时更新的基础。
        let mut handles = tokio::task::JoinSet::new();
        let completed: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));

        // 以相反延迟 spawn 3 个任务：task 0 最慢，task 2 最快
        for i in 0..3u32 {
            let completed = Arc::clone(&completed);
            // i=0 延迟 50ms, i=1 延迟 20ms, i=2 延迟 5ms
            let delay_ms = match i {
                0 => 50,
                1 => 20,
                _ => 5,
            };
            handles.spawn(async move {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                completed.lock().unwrap().push(i);
                i
            });
        }

        let mut results = Vec::new();
        while let Some(result) = handles.join_next().await {
            results.push(result.unwrap());
        }

        // 最快完成的 task 2 应该最先出现在结果中
        assert_eq!(results, vec![2, 1, 0], "结果应该按完成顺序排列");
    }
}

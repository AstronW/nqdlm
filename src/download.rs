use anyhow::Context;
use dialoguer::Confirm;
use futures_util::{StreamExt, stream};
use indicatif::ProgressBar;
use netease_qq_music_api::{
    MusicClient,
    models::{LoginToken, Platform, Song, SongQuality},
};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

use crate::auth;
use crate::file::{AudioFileTarget, create_output_dir, plan_audio_file_target, sanitize_filename};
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
const MAX_CONCURRENT_DOWNLOADS: usize = 32;
const AUDIO_DOWNLOAD_RETRIES: u32 = 3;

/// 下载配置：将所有跨函数穿透的参数收敛到一个 struct。
pub struct DownloadConfig {
    pub platform: Platform,
    pub quality: SongQuality,
    pub output_dir: PathBuf,
    pub concurrency: usize,
    pub skip_prompt: bool,
    pub save_lrc: bool,
}

pub fn validate_concurrency(concurrency: usize) -> anyhow::Result<usize> {
    if concurrency == 0 {
        anyhow::bail!("并行下载数必须大于 0");
    }
    if concurrency > MAX_CONCURRENT_DOWNLOADS {
        anyhow::bail!("并行下载数不能超过 {}", MAX_CONCURRENT_DOWNLOADS);
    }
    Ok(concurrency)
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
    let concurrency = validate_concurrency(config.concurrency)?;
    let total = songs.len();
    let progress = Arc::new(DownloadProgress::new(total as u64));
    let platform = config.platform;
    let quality = config.quality.clone();
    let save_lrc = config.save_lrc;
    let output_dir = output_dir.to_path_buf();
    let mut downloads = stream::iter(songs.iter().cloned())
        .map(|song| {
            let client = Arc::clone(&client);
            let quality = quality.clone();
            let token = token.clone();
            let output_dir = output_dir.clone();
            let progress = Arc::clone(&progress);

            async move {
                let identity = SongDownloadIdentity::from_song(&song);
                let pb = progress.add_song(&identity.progress_name());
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
                    Ok(Ok(outcome)) => DownloadResult::from(outcome),
                    Ok(Err(e)) => {
                        DownloadResult::failure(identity, DownloadFailure::Error(format!("{e:#}")))
                    }
                    Err(_) => DownloadResult::failure(identity, DownloadFailure::Timeout),
                };
                (pb, download_result)
            }
        })
        .buffer_unordered(concurrency);

    // 收集结果，按完成顺序处理以保证进度条及时更新
    let mut results: Vec<DownloadResult> = Vec::with_capacity(total);
    while let Some((pb, r)) = downloads.next().await {
        progress.inc_completed();
        progress.finish_song(&pb, r.progress_message());
        results.push(r);
    }

    progress.finish_all();

    let summary = DownloadSummary::new(&results, total);
    summary.print();
    summary.ensure_no_failures()?;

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
    let target = plan_audio_file_target(output_dir, &song.name, &artist_s, &url_result.url);

    // 文件已存在则跳过
    if target.path.exists() {
        return Ok(DownloadOutcome {
            target,
            skipped: true,
        });
    }

    pb.set_message(truncate_song_message(&target.display_name));

    // 3. 下载音频
    if matches!(
        download_audio(&url_result.url, &target.path, pb).await?,
        AudioDownloadResult::SkippedExisting
    ) {
        return Ok(DownloadOutcome {
            target,
            skipped: true,
        });
    }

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

    // 5. 下载封面（3 次重试）
    pb.set_message("下载封面...");
    let cover = download_cover_with_retries(&song.pic_url, 3).await;

    // 6. 写入元数据，失败不影响音频下载结果。
    pb.set_message("写入元数据...");
    metadata::write_song_metadata(metadata::MetadataWriteRequest {
        path: &target.path,
        song,
        lrc: lyric.as_ref().map(|lyric| lyric.lyric.as_str()),
        cover_bytes: cover.as_deref(),
        save_external_lrc: save_lrc,
    })
    .await;

    Ok(DownloadOutcome {
        target,
        skipped: false,
    })
}

/// 流式下载音频文件。
async fn download_audio(
    url: &str,
    path: &Path,
    pb: &ProgressBar,
) -> anyhow::Result<AudioDownloadResult> {
    let response = request_audio_with_retries(url).await?;

    let total = response.content_length().unwrap_or(0);
    if total > 0 {
        pb.set_length(total);
    }

    let mut file = create_audio_file(path).await?;
    let Some(file) = file.as_mut() else {
        return Ok(AudioDownloadResult::SkippedExisting);
    };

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
    Ok(AudioDownloadResult::Downloaded)
}

async fn request_audio_with_retries(url: &str) -> anyhow::Result<reqwest::Response> {
    for attempt in 1..=AUDIO_DOWNLOAD_RETRIES {
        match request_audio(url).await {
            Ok(response) => return Ok(response),
            Err(_) if attempt < AUDIO_DOWNLOAD_RETRIES => {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Err(e) => {
                return Err(e).context(format!(
                    "下载请求失败（已重试 {} 次）",
                    AUDIO_DOWNLOAD_RETRIES - 1
                ));
            }
        }
    }

    unreachable!("audio download retry loop always returns")
}

async fn request_audio(url: &str) -> anyhow::Result<reqwest::Response> {
    let response = HTTP.get(url).send().await.context("请求下载链接失败")?;
    response.error_for_status().context("下载链接返回错误状态")
}

async fn create_audio_file(path: &Path) -> anyhow::Result<Option<tokio::fs::File>> {
    match tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .await
    {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(None),
        Err(e) => Err(e).context("创建文件失败"),
    }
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

struct SongDownloadIdentity {
    id: String,
    title: String,
    artist: String,
}

impl SongDownloadIdentity {
    fn from_song(song: &Song) -> Self {
        Self {
            id: song.id.clone(),
            title: song.name.clone(),
            artist: artist_str(song),
        }
    }

    fn progress_name(&self) -> String {
        format!("{} - {}", self.title, self.artist)
    }
}

struct DownloadOutcome {
    target: AudioFileTarget,
    skipped: bool,
}

enum AudioDownloadResult {
    Downloaded,
    SkippedExisting,
}

enum DownloadResult {
    Success {
        target: AudioFileTarget,
    },
    Failure {
        identity: SongDownloadIdentity,
        reason: DownloadFailure,
    },
    Skipped {
        target: AudioFileTarget,
    },
}

impl DownloadResult {
    fn failure(identity: SongDownloadIdentity, reason: DownloadFailure) -> Self {
        Self::Failure { identity, reason }
    }

    fn is_success(&self) -> bool {
        matches!(self, Self::Success { .. })
    }

    fn is_failure(&self) -> bool {
        matches!(self, Self::Failure { .. })
    }

    fn progress_message(&self) -> String {
        match self {
            Self::Success { target, .. } => format!("✓ {}", target.display_name),
            Self::Failure { identity, .. } => format!("✗ {}", identity.title),
            Self::Skipped { target } => format!("⏭ {}", target.display_name),
        }
    }

    fn failure_summary_line(&self) -> Option<String> {
        match self {
            Self::Failure { identity, reason } => Some(format!(
                "✗ {} - {} - {} — {}",
                identity.id,
                identity.title,
                identity.artist,
                reason.message()
            )),
            _ => None,
        }
    }
}

impl From<DownloadOutcome> for DownloadResult {
    fn from(outcome: DownloadOutcome) -> Self {
        if outcome.skipped {
            Self::Skipped {
                target: outcome.target,
            }
        } else {
            Self::Success {
                target: outcome.target,
            }
        }
    }
}

enum DownloadFailure {
    Error(String),
    Timeout,
}

impl DownloadFailure {
    fn message(&self) -> &str {
        match self {
            Self::Error(message) => message,
            Self::Timeout => "下载超时",
        }
    }
}

struct DownloadSummary<'a> {
    results: &'a [DownloadResult],
    total: usize,
}

impl<'a> DownloadSummary<'a> {
    fn new(results: &'a [DownloadResult], total: usize) -> Self {
        Self { results, total }
    }

    fn success_count(&self) -> usize {
        self.results.iter().filter(|r| r.is_success()).count()
    }

    fn failed_count(&self) -> usize {
        self.results.iter().filter(|r| r.is_failure()).count()
    }

    fn skipped_count(&self) -> usize {
        self.results
            .iter()
            .filter(|r| matches!(r, DownloadResult::Skipped { .. }))
            .count()
    }

    fn ensure_no_failures(&self) -> anyhow::Result<()> {
        let failed = self.failed_count();
        if failed > 0 {
            anyhow::bail!("{failed} 首下载失败");
        }
        Ok(())
    }

    fn print(&self) {
        eprintln!(
            "下载完成: {}/{} 成功，{} 首跳过",
            self.success_count(),
            self.total,
            self.skipped_count()
        );

        if self.failed_count() == 0 {
            return;
        }

        eprintln!("{} 首失败:", self.failed_count());
        for line in self
            .results
            .iter()
            .filter_map(DownloadResult::failure_summary_line)
        {
            eprintln!("{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zero_concurrency() {
        assert!(validate_concurrency(0).is_err());
    }

    #[test]
    fn rejects_excessive_concurrency() {
        assert!(validate_concurrency(MAX_CONCURRENT_DOWNLOADS + 1).is_err());
    }

    #[test]
    fn accepts_max_concurrency() {
        assert_eq!(
            validate_concurrency(MAX_CONCURRENT_DOWNLOADS).unwrap(),
            MAX_CONCURRENT_DOWNLOADS
        );
    }

    #[tokio::test]
    async fn create_audio_file_skips_existing_without_truncating() {
        let path = std::env::temp_dir().join(format!(
            "nqdlm-existing-{}-{}.mp3",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        tokio::fs::write(&path, b"existing").await.unwrap();

        let created = create_audio_file(&path).await.unwrap();

        assert!(created.is_none());
        assert_eq!(tokio::fs::read(&path).await.unwrap(), b"existing");

        tokio::fs::remove_file(path).await.unwrap();
    }

    #[test]
    fn download_outcome_turns_existing_file_into_skipped_result() {
        let target = AudioFileTarget {
            path: PathBuf::from("song.mp3"),
            display_name: "song - artist.mp3".to_string(),
        };

        let result = DownloadResult::from(DownloadOutcome {
            target,
            skipped: true,
        });

        assert!(matches!(result, DownloadResult::Skipped { .. }));
        assert_eq!(result.progress_message(), "⏭ song - artist.mp3");
    }

    #[test]
    fn download_failure_keeps_song_identity_and_reason() {
        let result = DownloadResult::failure(
            SongDownloadIdentity {
                id: "123".to_string(),
                title: "song".to_string(),
                artist: "artist".to_string(),
            },
            DownloadFailure::Timeout,
        );

        assert_eq!(result.progress_message(), "✗ song");
        assert_eq!(
            result.failure_summary_line().as_deref(),
            Some("✗ 123 - song - artist — 下载超时")
        );
    }

    #[test]
    fn download_summary_counts_success_skipped_and_failed_separately() {
        let success = DownloadResult::Success {
            target: AudioFileTarget {
                path: PathBuf::from("ok.mp3"),
                display_name: "ok.mp3".to_string(),
            },
        };
        let skipped = DownloadResult::Skipped {
            target: AudioFileTarget {
                path: PathBuf::from("skip.mp3"),
                display_name: "skip.mp3".to_string(),
            },
        };
        let failure = DownloadResult::failure(
            SongDownloadIdentity {
                id: "1".to_string(),
                title: "bad".to_string(),
                artist: "artist".to_string(),
            },
            DownloadFailure::Error("boom".to_string()),
        );
        let results = vec![success, skipped, failure];
        let summary = DownloadSummary::new(&results, results.len());

        assert_eq!(summary.success_count(), 1);
        assert_eq!(summary.skipped_count(), 1);
        assert_eq!(summary.failed_count(), 1);
    }

    #[test]
    fn download_summary_returns_error_when_any_song_failed() {
        let failure = DownloadResult::failure(
            SongDownloadIdentity {
                id: "1".to_string(),
                title: "bad".to_string(),
                artist: "artist".to_string(),
            },
            DownloadFailure::Error("boom".to_string()),
        );
        let results = vec![failure];
        let summary = DownloadSummary::new(&results, results.len());

        assert_eq!(
            summary.ensure_no_failures().unwrap_err().to_string(),
            "1 首下载失败"
        );
    }

    #[test]
    fn download_summary_allows_skipped_without_failure() {
        let skipped = DownloadResult::Skipped {
            target: AudioFileTarget {
                path: PathBuf::from("skip.mp3"),
                display_name: "skip.mp3".to_string(),
            },
        };
        let results = vec![skipped];
        let summary = DownloadSummary::new(&results, results.len());

        assert!(summary.ensure_no_failures().is_ok());
    }
}

use anyhow::Context;
use id3::frame::{
    Picture as Id3Picture, PictureType as Id3PictureType, SynchronisedLyrics,
    SynchronisedLyricsType, TimestampFormat,
};
use id3::{Tag as Id3Tag, TagLike, Version};
use lofty::config::WriteOptions;
use lofty::file::FileType;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::read_from_path;
use lofty::tag::ItemKey;
use netease_qq_music_api::models::Song;
use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

static TIMESTAMP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\d{1,3}:\d{2}(\.\d{1,3})?\]").unwrap());
static TIMESTAMP_CAPTURE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[(\d{1,3}):(\d{2})(?:\.(\d{1,3}))?\]").unwrap());
static META_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[(ti|ar|al|by|offset|la|ve|length):").unwrap());

fn parse_lrc_timestamp(minutes: &str, seconds: &str, fraction: Option<&str>) -> Option<u32> {
    let minutes = minutes.parse::<u32>().ok()?;
    let seconds = seconds.parse::<u32>().ok()?;
    if seconds >= 60 {
        return None;
    }

    let millis = match fraction {
        Some(value) if value.len() == 1 => value.parse::<u32>().ok()? * 100,
        Some(value) if value.len() == 2 => value.parse::<u32>().ok()? * 10,
        Some(value) => value[..3.min(value.len())].parse::<u32>().ok()?,
        None => 0,
    };

    Some(minutes * 60_000 + seconds * 1_000 + millis)
}

fn parse_lrc_entries(lrc: &str) -> Vec<(u32, String)> {
    let mut entries = Vec::new();

    for line in lrc.lines() {
        if META_TAG_RE.is_match(line) {
            continue;
        }

        let timestamps = TIMESTAMP_CAPTURE_RE
            .captures_iter(line)
            .filter_map(|capture| {
                parse_lrc_timestamp(&capture[1], &capture[2], capture.get(3).map(|m| m.as_str()))
            })
            .collect::<Vec<_>>();

        if timestamps.is_empty() {
            continue;
        }

        let text = TIMESTAMP_RE.replace_all(line, "").trim().to_string();
        if text.is_empty() {
            continue;
        }

        for timestamp in timestamps {
            entries.push((timestamp, text.clone()));
        }
    }

    entries.sort_by_key(|(timestamp, _)| *timestamp);
    entries
}

pub struct MetadataWriteRequest<'a> {
    pub path: &'a Path,
    pub song: &'a Song,
    pub lrc: Option<&'a str>,
    pub cover_bytes: Option<&'a [u8]>,
    pub save_external_lrc: bool,
}

pub async fn write_song_metadata(request: MetadataWriteRequest<'_>) {
    let lrc = request.lrc.unwrap_or("");

    if should_save_external_lrc(request.save_external_lrc, lrc) {
        if let Err(e) = save_external_lrc(request.path, lrc) {
            eprintln!("警告: 外部 LRC 写入失败: {e:#}");
        }
    }

    if let Err(e) =
        write_embedded_metadata(request.path, request.song, lrc, request.cover_bytes).await
    {
        eprintln!("警告: 元数据写入失败: {e:#}");
    }
}

async fn write_embedded_metadata(
    path: &Path,
    song: &Song,
    lrc: &str,
    cover_bytes: Option<&[u8]>,
) -> anyhow::Result<()> {
    let path = path.to_path_buf();
    let song = song.clone();
    let lrc = lrc.to_string();
    let cover_bytes = cover_bytes.map(Vec::from);

    tokio::task::spawn_blocking(move || embed_metadata(&path, &song, &lrc, cover_bytes.as_deref()))
        .await
        .context("元数据写入任务失败")?
}

fn should_save_external_lrc(save_external_lrc: bool, lrc: &str) -> bool {
    save_external_lrc && !lrc.is_empty()
}

/// 保存外部 .lrc 文件。
fn save_external_lrc(audio_path: &Path, lrc: &str) -> anyhow::Result<()> {
    let lrc_path = audio_path.with_extension("lrc");
    std::fs::write(&lrc_path, lrc).context("写入 LRC 文件失败")?;
    Ok(())
}

/// 将元数据嵌入音频文件。
fn embed_metadata(
    path: &Path,
    song: &Song,
    lrc: &str,
    cover_bytes: Option<&[u8]>,
) -> anyhow::Result<()> {
    let artist_str = song
        .artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");

    let synced_lyrics = parse_lrc_entries(lrc);

    if uses_id3v2(path) {
        embed_id3v2(path, song, &artist_str, synced_lyrics, cover_bytes)?;
    } else {
        embed_lofty(path, song, &artist_str, lrc, cover_bytes)?;
    }

    Ok(())
}

fn uses_id3v2(path: &Path) -> bool {
    matches!(
        FileType::from_path(path).map(|file_type| file_type.primary_tag_type()),
        Some(lofty::tag::TagType::Id3v2)
    )
}

fn embed_id3v2(
    path: &Path,
    song: &Song,
    artist_str: &str,
    synced_lyrics: Vec<(u32, String)>,
    cover_bytes: Option<&[u8]>,
) -> anyhow::Result<()> {
    let mut tag = Id3Tag::read_from_path(path).unwrap_or_else(|_| Id3Tag::new());

    tag.set_title(String::from(&song.name));
    tag.set_artist(String::from(artist_str));
    tag.set_album(String::from(&song.album.name));
    tag.remove("USLT");
    tag.remove("SYLT");

    if !synced_lyrics.is_empty() {
        tag.add_frame(SynchronisedLyrics {
            lang: String::from("und"),
            timestamp_format: TimestampFormat::Ms,
            content_type: SynchronisedLyricsType::Lyrics,
            description: String::new(),
            content: synced_lyrics,
        });
    }

    if let Some(cover) = cover_bytes {
        tag.add_frame(Id3Picture {
            mime_type: id3_cover_mime(cover).to_string(),
            picture_type: Id3PictureType::CoverFront,
            description: String::new(),
            data: cover.to_vec(),
        });
    }

    tag.write_to_path(path, Version::Id3v24)
        .context("保存 ID3v2 标签失败")?;
    Ok(())
}

fn embed_lofty(
    path: &Path,
    song: &Song,
    artist_str: &str,
    lrc_content: &str,
    cover_bytes: Option<&[u8]>,
) -> anyhow::Result<()> {
    let mut tagged_file = read_from_path(path).context("无法打开文件")?;
    if tagged_file.primary_tag().is_none() {
        tagged_file.insert_tag(lofty::tag::Tag::new(tagged_file.primary_tag_type()));
    }
    let tag = tagged_file.primary_tag_mut().unwrap();

    tag.set_title(String::from(&song.name));
    tag.set_artist(String::from(artist_str));
    tag.set_album(String::from(&song.album.name));
    tag.insert_text(ItemKey::Lyrics, String::from(lrc_content));

    if let Some(cover) = cover_bytes {
        let mime = detect_cover_mime(cover);
        let picture =
            Picture::new_unchecked(PictureType::CoverFront, Some(mime), None, cover.to_vec());
        tag.set_picture(0, picture);
    }

    tag.save_to_path(path, WriteOptions::default())
        .context("保存音频标签失败")?;
    Ok(())
}

fn id3_cover_mime(data: &[u8]) -> &'static str {
    if data.len() >= 3 && data[..3] == [0xFF, 0xD8, 0xFF] {
        "image/jpeg"
    } else if data.len() >= 4 && data[..4] == [0x89, 0x50, 0x4E, 0x47] {
        "image/png"
    } else {
        "image/jpeg"
    }
}

fn detect_cover_mime(data: &[u8]) -> MimeType {
    if data.len() >= 3 && data[..3] == [0xFF, 0xD8, 0xFF] {
        MimeType::Jpeg
    } else if data.len() >= 4 && data[..4] == [0x89, 0x50, 0x4E, 0x47] {
        MimeType::Png
    } else {
        MimeType::Jpeg
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_lrc_entries() {
        let lrc = "[00:12.34]第一句歌词\n[01:02.003]第二句歌词\n";
        let result = parse_lrc_entries(lrc);
        assert_eq!(
            result,
            vec![
                (12_340, String::from("第一句歌词")),
                (62_003, String::from("第二句歌词"))
            ]
        );
    }

    #[test]
    fn test_parse_lrc_entries_handles_multiple_timestamps() {
        let lrc = "[00:01.00][00:02.50]重复歌词\n";
        let result = parse_lrc_entries(lrc);
        assert_eq!(
            result,
            vec![
                (1_000, String::from("重复歌词")),
                (2_500, String::from("重复歌词"))
            ]
        );
    }

    #[test]
    fn external_lrc_requires_flag_and_content() {
        assert!(should_save_external_lrc(true, "[00:01.00]歌词"));
        assert!(!should_save_external_lrc(false, "[00:01.00]歌词"));
        assert!(!should_save_external_lrc(true, ""));
    }

    #[test]
    fn test_detect_cover_mime_jpeg() {
        let data = [0xFF, 0xD8, 0xFF, 0x00];
        assert_eq!(detect_cover_mime(&data), MimeType::Jpeg);
    }

    #[test]
    fn test_detect_cover_mime_png() {
        let data = [0x89, 0x50, 0x4E, 0x47];
        assert_eq!(detect_cover_mime(&data), MimeType::Png);
    }
}

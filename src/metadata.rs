use anyhow::Context;
use lofty::config::WriteOptions;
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
static META_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[(ti|ar|al|by|offset|la|ve|length):").unwrap());

/// 将 LRC 时间戳去除，返回纯文本歌词。
pub fn strip_timestamps(lrc: &str) -> String {
    lrc.lines()
        .map(|line| TIMESTAMP_RE.replace_all(line, ""))
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty() && !META_TAG_RE.is_match(line))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 构建最终的 LRC 内容（原文 + 可选翻译）。
pub fn build_lrc_content(lrc: &str, trans_lyric: Option<&str>) -> String {
    let mut content = lrc.to_string();
    if let Some(trans) = trans_lyric {
        if !content.ends_with('\n') {
            content.push('\n');
        }
        for line in trans.lines() {
            content.push_str(&format!("[trans:] {}\n", line));
        }
    }
    content
}

/// 保存外部 .lrc 文件。
pub fn save_external_lrc(
    audio_path: &Path,
    lrc: &str,
    trans_lyric: Option<&str>,
) -> anyhow::Result<()> {
    let lrc_content = build_lrc_content(lrc, trans_lyric);
    let lrc_path = audio_path.with_extension("lrc");
    std::fs::write(&lrc_path, lrc_content).context("写入 LRC 文件失败")?;
    Ok(())
}

/// 将元数据嵌入音频文件。
pub fn embed_metadata(
    path: &Path,
    song: &Song,
    lrc: &str,
    trans_lyric: Option<&str>,
    cover_bytes: Option<&[u8]>,
) -> anyhow::Result<()> {
    let artist_str = song
        .artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");

    let plain_lyrics = strip_timestamps(lrc);
    let lrc_content = build_lrc_content(lrc, trans_lyric);

    // 根据扩展名选择不同的写入路径
    let is_flac = path
        .extension()
        .is_some_and(|e| e.to_str().is_some_and(|s| s.eq_ignore_ascii_case("flac")));

    if is_flac {
        embed_flac(
            path,
            song,
            &artist_str,
            &plain_lyrics,
            &lrc_content,
            cover_bytes,
        )?;
    } else {
        embed_mp3(
            path,
            song,
            &artist_str,
            &plain_lyrics,
            &lrc_content,
            cover_bytes,
        )?;
    }

    Ok(())
}

fn embed_mp3(
    path: &Path,
    song: &Song,
    artist_str: &str,
    plain_lyrics: &str,
    lrc_content: &str,
    cover_bytes: Option<&[u8]>,
) -> anyhow::Result<()> {
    let mut tagged_file = read_from_path(path).context("无法打开文件")?;
    if tagged_file.primary_tag().is_none() {
        tagged_file.insert_tag(lofty::tag::Tag::new(lofty::tag::TagType::Id3v2));
    }
    let tag = tagged_file.primary_tag_mut().unwrap();

    tag.set_title(String::from(&song.name));
    tag.set_artist(String::from(artist_str));
    tag.set_album(String::from(&song.album.name));
    tag.insert_text(ItemKey::Lyrics, String::from(plain_lyrics));
    tag.insert_text(
        ItemKey::Unknown(String::from("SYNCHRONISED_LYRICS")),
        String::from(lrc_content),
    );

    if let Some(cover) = cover_bytes {
        let mime = detect_cover_mime(cover);
        let picture =
            Picture::new_unchecked(PictureType::CoverFront, Some(mime), None, cover.to_vec());
        tag.set_picture(0, picture);
    }

    tag.save_to_path(path, WriteOptions::default())
        .context("保存 MP3 标签失败")?;
    Ok(())
}

fn embed_flac(
    path: &Path,
    song: &Song,
    artist_str: &str,
    plain_lyrics: &str,
    lrc_content: &str,
    cover_bytes: Option<&[u8]>,
) -> anyhow::Result<()> {
    let mut tagged_file = read_from_path(path).context("无法打开文件")?;
    if tagged_file.first_tag().is_none() {
        tagged_file.insert_tag(lofty::tag::Tag::new(lofty::tag::TagType::VorbisComments));
    }
    let tag = tagged_file.first_tag_mut().unwrap();

    tag.set_title(String::from(&song.name));
    tag.set_artist(String::from(artist_str));
    tag.set_album(String::from(&song.album.name));
    tag.insert_text(ItemKey::Lyrics, String::from(plain_lyrics));
    tag.insert_text(
        ItemKey::Unknown(String::from("LYRICS")),
        String::from(lrc_content),
    );

    if let Some(cover) = cover_bytes {
        let mime = detect_cover_mime(cover);
        let picture =
            Picture::new_unchecked(PictureType::CoverFront, Some(mime), None, cover.to_vec());
        tag.set_picture(0, picture);
    }

    tag.save_to_path(path, WriteOptions::default())
        .context("保存 FLAC 标签失败")?;
    Ok(())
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
    fn test_strip_timestamps_basic() {
        let lrc = "[00:12.34]第一句歌词\n[00:23.45]第二句歌词\n";
        let result = strip_timestamps(lrc);
        assert_eq!(result, "第一句歌词\n第二句歌词");
    }

    #[test]
    fn test_strip_timestamps_filters_meta() {
        let lrc = "[ti:歌名]\n[ar:歌手]\n[00:12.34]歌词内容\n";
        let result = strip_timestamps(lrc);
        assert_eq!(result, "歌词内容");
    }

    #[test]
    fn test_strip_timestamps_empty() {
        assert_eq!(strip_timestamps(""), "");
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

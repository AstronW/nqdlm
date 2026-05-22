use std::path::{Path, PathBuf};

/// 已知的音频文件扩展名。
const KNOWN_AUDIO_EXTS: &[&str] = &["mp3", "flac", "ogg", "wav", "aac", "wma", "m4a"];

/// Windows 保留文件名（不区分大小写）。
const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// 清理文件名：trim、压缩连续空白、替换非法字符为全角、处理 Windows 保留名、空值回退。
pub fn sanitize_filename(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return "Unknown".to_string();
    }

    let mut result = String::with_capacity(trimmed.len());
    let mut prev_was_whitespace = false;

    for c in trimmed.chars() {
        if c.is_whitespace() {
            if !prev_was_whitespace {
                result.push(' ');
                prev_was_whitespace = true;
            }
        } else {
            prev_was_whitespace = false;
            match c {
                '/' => result.push('／'),
                '\\' => result.push('＼'),
                ':' => result.push('：'),
                '*' => result.push('＊'),
                '?' => result.push('？'),
                '"' => result.push('＂'),
                '<' => result.push('＜'),
                '>' => result.push('＞'),
                '|' => result.push('｜'),
                '\0' => {}
                _ => result.push(c),
            }
        }
    }

    let result = result.trim().to_string();
    if result.is_empty() {
        return "Unknown".to_string();
    }

    let upper = result.to_uppercase();
    if WINDOWS_RESERVED.iter().any(|r| *r == upper) {
        format!("_{}", result)
    } else {
        result
    }
}

/// 从 URL 路径中推断文件扩展名。回退到 "mp3"。
pub fn detect_extension(url: &str) -> &'static str {
    if let Some(path) = url.split('?').next() {
        if let Some(ext) = path.split('.').next_back() {
            let ext = ext.to_lowercase();
            if KNOWN_AUDIO_EXTS.contains(&ext.as_str()) {
                return match ext.as_str() {
                    "mp3" => "mp3",
                    "flac" => "flac",
                    "ogg" => "ogg",
                    "wav" => "wav",
                    "aac" => "aac",
                    "wma" => "wma",
                    "m4a" => "m4a",
                    _ => "mp3",
                };
            }
        }
    }
    "mp3"
}

/// 创建输出目录。如果提供了 collection_name（歌单/专辑名），则创建子目录。
pub fn create_output_dir(base: &Path, collection_name: Option<&str>) -> PathBuf {
    let dir = match collection_name {
        Some(name) => {
            let safe = sanitize_filename(name);
            base.join(&safe)
        }
        None => base.to_path_buf(),
    };
    std::fs::create_dir_all(&dir).ok();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_slashes() {
        assert_eq!(sanitize_filename("a/b/c"), "a／b／c");
    }

    #[test]
    fn test_sanitize_colon() {
        assert_eq!(sanitize_filename("a:b"), "a：b");
    }

    #[test]
    fn test_sanitize_special_chars() {
        assert_eq!(sanitize_filename("a*b?c\"d<e>f|g"), "a＊b？c＂d＜e＞f｜g");
    }

    #[test]
    fn test_sanitize_normal_name() {
        assert_eq!(sanitize_filename("晴天_周杰伦"), "晴天_周杰伦");
    }

    #[test]
    fn test_compress_whitespace() {
        assert_eq!(sanitize_filename("a  b   c"), "a b c");
    }

    #[test]
    fn test_compress_tabs_and_newlines() {
        assert_eq!(sanitize_filename("a\t\tb\n\nc"), "a b c");
    }

    #[test]
    fn test_trim() {
        assert_eq!(sanitize_filename("  hello  "), "hello");
    }

    #[test]
    fn test_empty_fallback() {
        assert_eq!(sanitize_filename(""), "Unknown");
    }

    #[test]
    fn test_whitespace_only() {
        assert_eq!(sanitize_filename("   \t\n  "), "Unknown");
    }

    #[test]
    fn test_all_illegal_chars_become_fullwidth() {
        assert_eq!(sanitize_filename("*/:\\<>|"), "＊／：＼＜＞｜");
    }

    #[test]
    fn test_null_only_is_unknown() {
        assert_eq!(sanitize_filename("\0\0\0"), "Unknown");
    }

    #[test]
    fn test_windows_reserved_con() {
        assert_eq!(sanitize_filename("CON"), "_CON");
    }

    #[test]
    fn test_windows_reserved_nul() {
        assert_eq!(sanitize_filename("NUL"), "_NUL");
    }

    #[test]
    fn test_windows_reserved_case_insensitive() {
        assert_eq!(sanitize_filename("con"), "_con");
    }

    #[test]
    fn test_windows_reserved_com1() {
        assert_eq!(sanitize_filename("COM1"), "_COM1");
    }

    #[test]
    fn test_windows_reserved_lpt1() {
        assert_eq!(sanitize_filename("LPT1"), "_LPT1");
    }

    #[test]
    fn test_non_reserved_passes_through() {
        assert_eq!(sanitize_filename("CON1"), "CON1");
    }

    #[test]
    fn test_detect_mp3() {
        assert_eq!(detect_extension("https://example.com/song.mp3"), "mp3");
    }

    #[test]
    fn test_detect_flac() {
        assert_eq!(detect_extension("https://example.com/song.flac"), "flac");
    }

    #[test]
    fn test_detect_default() {
        assert_eq!(
            detect_extension("https://example.com/stream?key=abc"),
            "mp3"
        );
    }
}

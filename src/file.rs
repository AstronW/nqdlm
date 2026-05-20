use std::path::{Path, PathBuf};

/// 已知的音频文件扩展名。
const KNOWN_AUDIO_EXTS: &[&str] = &["mp3", "flac", "ogg", "wav", "aac", "wma", "m4a"];

/// 替换文件名中的非法字符，返回安全的文件名片段。
pub fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            _ => c,
        })
        .collect()
}

/// 如果路径已存在，追加 (1), (2) 等后缀。
pub fn dedup_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }

    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().map(|e| e.to_string_lossy().to_string());

    for i in 1u32.. {
        let new_name = if let Some(ref ext) = ext {
            format!("{}_{}.{}", stem, i, ext)
        } else {
            format!("{}_{}", stem, i)
        };
        let new_path = path.with_file_name(&new_name);
        if !new_path.exists() {
            return new_path;
        }
    }

    unreachable!()
}

/// 从 URL 路径中推断文件扩展名。
/// 回退到 "mp3"。
pub fn detect_extension(url: &str) -> &'static str {
    if let Some(path) = url.split('?').next() {
        if let Some(ext) = path.split('.').next_back() {
            let ext = ext.to_lowercase();
            if KNOWN_AUDIO_EXTS.contains(&ext.as_str()) {
                // 返回字符串字面量映射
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
        assert_eq!(sanitize_filename("a/b/c"), "a_b_c");
    }

    #[test]
    fn test_sanitize_colon() {
        assert_eq!(sanitize_filename("a:b"), "a_b");
    }

    #[test]
    fn test_sanitize_special_chars() {
        assert_eq!(sanitize_filename("a*b?c\"d<e>f|g"), "a_b_c_d_e_f_g");
    }

    #[test]
    fn test_sanitize_normal_name() {
        assert_eq!(sanitize_filename("晴天_周杰伦"), "晴天_周杰伦");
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

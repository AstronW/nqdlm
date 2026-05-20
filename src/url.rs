use clap::ValueEnum;
use regex::Regex;
use std::sync::LazyLock;

static NETEASE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)music\.163\.com/#/(song|album|playlist)\?id=(\d+)").unwrap());

static TENCENT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)y\.qq\.com/n/ryqq_v2/(songDetail|albumDetail|playlist)/([\w]+)").unwrap()
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ResourceType {
    Song,
    Album,
    Playlist,
}

#[derive(Debug, PartialEq)]
pub enum Platform {
    Netease,
    Tencent,
}

/// 从 URL 中提取 (Platform, ResourceType, id)。
pub fn parse_url(url: &str) -> Option<(Platform, ResourceType, String)> {
    if let Some(caps) = NETEASE_RE.captures(url) {
        let resource_type = match caps.get(1)?.as_str().to_lowercase().as_str() {
            "song" => ResourceType::Song,
            "album" => ResourceType::Album,
            "playlist" => ResourceType::Playlist,
            _ => return None,
        };
        Some((Platform::Netease, resource_type, caps[2].to_string()))
    } else if let Some(caps) = TENCENT_RE.captures(url) {
        let resource_type = match caps.get(1)?.as_str().to_lowercase().as_str() {
            "songdetail" => ResourceType::Song,
            "albumdetail" => ResourceType::Album,
            "playlist" => ResourceType::Playlist,
            _ => return None,
        };
        Some((Platform::Tencent, resource_type, caps[2].to_string()))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_netease_song() {
        let (platform, r#type, id) = parse_url("https://music.163.com/#/song?id=108914").unwrap();
        assert_eq!(platform, Platform::Netease);
        assert_eq!(r#type, ResourceType::Song);
        assert_eq!(id, "108914");
    }

    #[test]
    fn test_netease_album() {
        let (platform, r#type, id) = parse_url("https://music.163.com/#/album?id=12345").unwrap();
        assert_eq!(platform, Platform::Netease);
        assert_eq!(r#type, ResourceType::Album);
        assert_eq!(id, "12345");
    }

    #[test]
    fn test_netease_playlist() {
        let (platform, r#type, id) =
            parse_url("https://music.163.com/#/playlist?id=8903867087").unwrap();
        assert_eq!(platform, Platform::Netease);
        assert_eq!(r#type, ResourceType::Playlist);
        assert_eq!(id, "8903867087");
    }

    #[test]
    fn test_netease_https() {
        let (platform, r#type, id) = parse_url("https://music.163.com/#/song?id=108914").unwrap();
        assert_eq!(platform, Platform::Netease);
        assert_eq!(r#type, ResourceType::Song);
        assert_eq!(id, "108914");
    }

    #[test]
    fn test_tencent_song() {
        let (platform, r#type, id) =
            parse_url("https://y.qq.com/n/ryqq_v2/songDetail/001uDuzI321pOR").unwrap();
        assert_eq!(platform, Platform::Tencent);
        assert_eq!(r#type, ResourceType::Song);
        assert_eq!(id, "001uDuzI321pOR");
    }

    #[test]
    fn test_tencent_album() {
        let (platform, r#type, id) =
            parse_url("https://y.qq.com/n/ryqq_v2/albumDetail/000ZFQFs3tsftS").unwrap();
        assert_eq!(platform, Platform::Tencent);
        assert_eq!(r#type, ResourceType::Album);
        assert_eq!(id, "000ZFQFs3tsftS");
    }

    #[test]
    fn test_tencent_playlist() {
        let (platform, r#type, id) =
            parse_url("https://y.qq.com/n/ryqq_v2/playlist/7702818519").unwrap();
        assert_eq!(platform, Platform::Tencent);
        assert_eq!(r#type, ResourceType::Playlist);
        assert_eq!(id, "7702818519");
    }

    #[test]
    fn test_invalid_url() {
        assert!(parse_url("https://example.com/foo").is_none());
        assert!(parse_url("not a url").is_none());
        assert!(parse_url("").is_none());
    }

    #[test]
    fn test_netease_partial_url() {
        // 移动端分享链接的一部分
        let (platform, r#type, id) =
            parse_url("http://music.163.com/#/playlist?id=443637511").unwrap();
        assert_eq!(platform, Platform::Netease);
        assert_eq!(r#type, ResourceType::Playlist);
        assert_eq!(id, "443637511");
    }

    #[test]
    fn test_tencent_case_insensitive() {
        let (platform, r#type, id) =
            parse_url("HTTPS://Y.QQ.COM/N/RYQQ_V2/SONGDETAIL/ABC123").unwrap();
        assert_eq!(platform, Platform::Tencent);
        assert_eq!(r#type, ResourceType::Song);
        assert_eq!(id, "ABC123");
    }

    #[test]
    fn test_netease_with_query_params() {
        let (platform, r#type, id) =
            parse_url("https://music.163.com/#/song?id=108914&userid=123").unwrap();
        assert_eq!(platform, Platform::Netease);
        assert_eq!(r#type, ResourceType::Song);
        assert_eq!(id, "108914");
    }
}

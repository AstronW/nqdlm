use clap::ValueEnum;
use netease_qq_music_api::models::Platform;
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

#[derive(Debug, PartialEq, Eq)]
pub struct DownloadRequest {
    pub platform: Platform,
    pub resource_type: ResourceType,
    pub id: String,
}

pub fn resolve_download_request(
    input: &str,
    explicit_platform: Option<Platform>,
    explicit_resource_type: Option<ResourceType>,
) -> anyhow::Result<DownloadRequest> {
    if let Some(request) = parse_url(input) {
        return Ok(request);
    }

    if let (Some(platform), Some(resource_type)) = (explicit_platform, explicit_resource_type) {
        return Ok(DownloadRequest {
            platform,
            resource_type,
            id: input.to_string(),
        });
    }

    anyhow::bail!("无法解析 URL，请提供 --platform 和 --type 参数")
}

/// 从 URL 中提取完整下载请求。
fn parse_url(url: &str) -> Option<DownloadRequest> {
    if let Some(caps) = NETEASE_RE.captures(url) {
        let resource_type = match caps.get(1)?.as_str().to_lowercase().as_str() {
            "song" => ResourceType::Song,
            "album" => ResourceType::Album,
            "playlist" => ResourceType::Playlist,
            _ => return None,
        };
        Some(DownloadRequest {
            platform: Platform::Netease,
            resource_type,
            id: caps[2].to_string(),
        })
    } else if let Some(caps) = TENCENT_RE.captures(url) {
        let resource_type = match caps.get(1)?.as_str().to_lowercase().as_str() {
            "songdetail" => ResourceType::Song,
            "albumdetail" => ResourceType::Album,
            "playlist" => ResourceType::Playlist,
            _ => return None,
        };
        Some(DownloadRequest {
            platform: Platform::Tencent,
            resource_type,
            id: caps[2].to_string(),
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_netease_song() {
        let request = parse_url("https://music.163.com/#/song?id=108914").unwrap();
        assert_eq!(request.platform, Platform::Netease);
        assert_eq!(request.resource_type, ResourceType::Song);
        assert_eq!(request.id, "108914");
    }

    #[test]
    fn test_netease_album() {
        let request = parse_url("https://music.163.com/#/album?id=12345").unwrap();
        assert_eq!(request.platform, Platform::Netease);
        assert_eq!(request.resource_type, ResourceType::Album);
        assert_eq!(request.id, "12345");
    }

    #[test]
    fn test_netease_playlist() {
        let request = parse_url("https://music.163.com/#/playlist?id=8903867087").unwrap();
        assert_eq!(request.platform, Platform::Netease);
        assert_eq!(request.resource_type, ResourceType::Playlist);
        assert_eq!(request.id, "8903867087");
    }

    #[test]
    fn test_netease_https() {
        let request = parse_url("https://music.163.com/#/song?id=108914").unwrap();
        assert_eq!(request.platform, Platform::Netease);
        assert_eq!(request.resource_type, ResourceType::Song);
        assert_eq!(request.id, "108914");
    }

    #[test]
    fn test_tencent_song() {
        let request = parse_url("https://y.qq.com/n/ryqq_v2/songDetail/001uDuzI321pOR").unwrap();
        assert_eq!(request.platform, Platform::Tencent);
        assert_eq!(request.resource_type, ResourceType::Song);
        assert_eq!(request.id, "001uDuzI321pOR");
    }

    #[test]
    fn test_tencent_album() {
        let request = parse_url("https://y.qq.com/n/ryqq_v2/albumDetail/000ZFQFs3tsftS").unwrap();
        assert_eq!(request.platform, Platform::Tencent);
        assert_eq!(request.resource_type, ResourceType::Album);
        assert_eq!(request.id, "000ZFQFs3tsftS");
    }

    #[test]
    fn test_tencent_playlist() {
        let request = parse_url("https://y.qq.com/n/ryqq_v2/playlist/7702818519").unwrap();
        assert_eq!(request.platform, Platform::Tencent);
        assert_eq!(request.resource_type, ResourceType::Playlist);
        assert_eq!(request.id, "7702818519");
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
        let request = parse_url("http://music.163.com/#/playlist?id=443637511").unwrap();
        assert_eq!(request.platform, Platform::Netease);
        assert_eq!(request.resource_type, ResourceType::Playlist);
        assert_eq!(request.id, "443637511");
    }

    #[test]
    fn test_tencent_case_insensitive() {
        let request = parse_url("HTTPS://Y.QQ.COM/N/RYQQ_V2/SONGDETAIL/ABC123").unwrap();
        assert_eq!(request.platform, Platform::Tencent);
        assert_eq!(request.resource_type, ResourceType::Song);
        assert_eq!(request.id, "ABC123");
    }

    #[test]
    fn test_netease_with_query_params() {
        let request = parse_url("https://music.163.com/#/song?id=108914&userid=123").unwrap();
        assert_eq!(request.platform, Platform::Netease);
        assert_eq!(request.resource_type, ResourceType::Song);
        assert_eq!(request.id, "108914");
    }

    #[test]
    fn url_takes_precedence_over_explicit_request_args() {
        let request = resolve_download_request(
            "https://music.163.com/#/song?id=108914",
            Some(Platform::Tencent),
            Some(ResourceType::Playlist),
        )
        .unwrap();

        assert_eq!(request.platform, Platform::Netease);
        assert_eq!(request.resource_type, ResourceType::Song);
        assert_eq!(request.id, "108914");
    }

    #[test]
    fn explicit_request_args_resolve_plain_id() {
        let request =
            resolve_download_request("108914", Some(Platform::Netease), Some(ResourceType::Song))
                .unwrap();

        assert_eq!(request.platform, Platform::Netease);
        assert_eq!(request.resource_type, ResourceType::Song);
        assert_eq!(request.id, "108914");
    }

    #[test]
    fn request_resolution_requires_platform_and_resource_type_for_plain_id() {
        assert!(resolve_download_request("108914", Some(Platform::Netease), None).is_err());
        assert!(resolve_download_request("108914", None, Some(ResourceType::Song)).is_err());
    }
}

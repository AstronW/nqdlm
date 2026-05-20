mod auth;
mod cli;
mod display;
mod download;
mod file;
mod metadata;
mod qr;
mod url;

use anyhow::Context;
use clap::Parser;
use cli::{CliArgs, Command, PlatformArg, ResourceTypeArg};
use dialoguer::Select;
use netease_qq_music_api::{
    MusicClient,
    models::{Platform, SongQuality},
};
use std::path::PathBuf;
use std::sync::Arc;

use url::parse_url;

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("错误: {:#}", e);
        std::process::exit(1);
    }
}

async fn run() -> anyhow::Result<()> {
    let args = CliArgs::parse();

    let client = MusicClient::new();
    let mut credentials = auth::load_credentials();

    match &args.command {
        Some(Command::Login { platform }) => {
            let platform = resolve_platform(*platform).context("未指定平台")?;
            let token = auth::login_flow(&client, platform).await?;
            match platform {
                Platform::Netease => credentials.netease = Some(token),
                Platform::Tencent => credentials.tencent = Some(token),
            }
            auth::save_credentials(&credentials)?;
        }
        None => {
            let input = args.input.as_deref().context("请提供 URL 或 ID")?;

            // URL 解析
            let (platform, resource_type, id) = if let Some((p, t, id)) = parse_url(input) {
                let platform = into_api_platform(p);
                let resource_type = into_resource_type(t);
                (platform, resource_type, id)
            } else if let (Some(platform), Some(resource_type)) =
                (args.platform, args.resource_type)
            {
                // 显式参数回退
                (
                    Platform::from(platform),
                    into_resource_type_from_arg(resource_type),
                    input.to_string(),
                )
            } else {
                anyhow::bail!("无法解析 URL，请提供 --platform 和 --type 参数");
            };

            let quality: SongQuality = args.quality.into();
            let output = PathBuf::from(&args.output);

            // 检查凭证
            let token = match auth::ensure_valid_token(&client, &mut credentials, platform).await {
                Ok(t) => Some(t),
                Err(e) => {
                    eprintln!("警告: {}，将尝试无登录下载", e);
                    None
                }
            };

            let client = Arc::new(client);

            match resource_type {
                ResourceType::Song => {
                    download::download_single(client, &id, platform, quality, &output, token)
                        .await?;
                }
                ResourceType::Album => {
                    download::download_collection(
                        client,
                        &id,
                        platform,
                        quality,
                        &output,
                        false,
                        args.concurrency,
                        args.skip_prompt,
                        token,
                    )
                    .await?;
                }
                ResourceType::Playlist => {
                    download::download_collection(
                        client,
                        &id,
                        platform,
                        quality,
                        &output,
                        true,
                        args.concurrency,
                        args.skip_prompt,
                        token,
                    )
                    .await?;
                }
            }
        }
    }

    Ok(())
}

#[derive(Debug)]
enum ResourceType {
    Song,
    Album,
    Playlist,
}

fn resolve_platform(arg: Option<PlatformArg>) -> Option<Platform> {
    match arg {
        Some(p) => Some(Platform::from(p)),
        None => {
            let items = vec!["网易云音乐", "QQ 音乐"];
            let selection = Select::new()
                .with_prompt("选择平台")
                .items(&items)
                .default(0)
                .interact()
                .ok()?;
            match selection {
                0 => Some(Platform::Netease),
                1 => Some(Platform::Tencent),
                _ => None,
            }
        }
    }
}

fn into_api_platform(p: url::Platform) -> Platform {
    match p {
        url::Platform::Netease => Platform::Netease,
        url::Platform::Tencent => Platform::Tencent,
    }
}

fn into_resource_type(t: url::ResourceType) -> ResourceType {
    match t {
        url::ResourceType::Song => ResourceType::Song,
        url::ResourceType::Album => ResourceType::Album,
        url::ResourceType::Playlist => ResourceType::Playlist,
    }
}

fn into_resource_type_from_arg(t: ResourceTypeArg) -> ResourceType {
    match t {
        ResourceTypeArg::Song => ResourceType::Song,
        ResourceTypeArg::Album => ResourceType::Album,
        ResourceTypeArg::Playlist => ResourceType::Playlist,
    }
}

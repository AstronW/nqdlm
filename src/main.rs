mod auth;
mod cli;
mod download;
mod file;
mod metadata;
mod progress;
mod qr;
mod url;

use anyhow::Context;
use clap::{CommandFactory, Parser};
use clap_complete::generate;
use cli::{CliArgs, Command, PlatformArg};
use dialoguer::Select;
use netease_qq_music_api::{
    MusicClient,
    models::{Platform, SongQuality},
};
use std::path::PathBuf;
use std::sync::Arc;

use url::{ResourceType, parse_url};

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
    let mut credentials = auth::load_credentials()?;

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
        Some(Command::Completions { shell }) => {
            let mut cmd = CliArgs::command();
            generate(*shell, &mut cmd, "nqdlm", &mut std::io::stdout());
            // clap_complete 的 fish 生成器不支持位置参数，导致 fish 回退到文件补全。
            // 追加此行使 fish 在顶层的 INPUT 位置参数处不显示文件列表。
            if matches!(shell, clap_complete::Shell::Fish) {
                println!("complete -c nqdlm -n \"__fish_nqdlm_needs_command\" -f");
            }
        }
        None => {
            let input = args.input.as_deref().context("请提供 URL 或 ID")?;

            // URL 解析
            let (platform, resource_type, id) = if let Some((p, t, id)) = parse_url(input) {
                let platform = into_api_platform(p);
                (platform, t, id)
            } else if let (Some(platform), Some(resource_type)) =
                (args.platform, args.resource_type)
            {
                // 显式参数回退
                (Platform::from(platform), resource_type, input.to_string())
            } else {
                anyhow::bail!("无法解析 URL，请提供 --platform 和 --type 参数");
            };

            let quality: SongQuality = args.quality.into();
            let output = PathBuf::from(&args.output);
            let concurrency = download::validate_concurrency(args.concurrency)?;

            // 检查凭证
            let token = match auth::ensure_valid_token(&client, &mut credentials, platform).await {
                Ok(t) => Some(t),
                Err(e) => {
                    eprintln!("警告: {}，将尝试无登录下载", e);
                    None
                }
            };

            let client = Arc::new(client);

            let config = download::DownloadConfig {
                platform,
                quality,
                output_dir: output,
                concurrency,
                skip_prompt: args.skip_prompt,
                save_lrc: args.save_lrc,
            };

            match resource_type {
                ResourceType::Song => {
                    download::download_single(client, &id, &config, token).await?;
                }
                ResourceType::Album => {
                    download::download_collection(client, &id, false, &config, token).await?;
                }
                ResourceType::Playlist => {
                    download::download_collection(client, &id, true, &config, token).await?;
                }
            }
        }
    }

    Ok(())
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

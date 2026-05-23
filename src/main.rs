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

use url::{ResourceType, resolve_download_request};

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
    let mut credential_flow = auth::CredentialFlow::load()?;

    match &args.command {
        Some(Command::Login { platform }) => {
            let platform = resolve_platform(*platform).context("未指定平台")?;
            credential_flow.login(&client, platform).await?;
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
            let request = resolve_download_request(
                input,
                args.platform.map(Platform::from),
                args.resource_type,
            )?;

            let quality: SongQuality = args.quality.into();
            let output = PathBuf::from(&args.output);
            let concurrency = download::validate_concurrency(args.concurrency)?;

            let token = credential_flow
                .download_token(&client, request.platform)
                .await;

            let client = Arc::new(client);

            let config = download::DownloadConfig {
                platform: request.platform,
                quality,
                output_dir: output,
                concurrency,
                skip_prompt: args.skip_prompt,
                save_lrc: args.save_lrc,
            };

            match request.resource_type {
                ResourceType::Song => {
                    download::download_single(client, &request.id, &config, token).await?;
                }
                ResourceType::Album => {
                    download::download_collection(client, &request.id, false, &config, token)
                        .await?;
                }
                ResourceType::Playlist => {
                    download::download_collection(client, &request.id, true, &config, token)
                        .await?;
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

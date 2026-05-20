use anyhow::Context;
use dialoguer::Confirm;
use netease_qq_music_api::{
    MusicClient,
    client::LoginTokenRef,
    models::{LoginStatus, LoginToken, Platform},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

const POLL_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Credentials {
    pub netease: Option<LoginToken>,
    pub tencent: Option<LoginToken>,
}

pub fn credentials_path() -> PathBuf {
    let mut path = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    path.push("nqdlm");
    path.push("credentials.json");
    path
}

pub fn load_credentials() -> Credentials {
    let path = credentials_path();
    if path.exists() {
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    } else {
        Credentials::default()
    }
}

pub fn save_credentials(creds: &Credentials) -> anyhow::Result<()> {
    let path = credentials_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("无法创建凭证目录")?;
    }
    let json = serde_json::to_string_pretty(creds).context("凭证序列化失败")?;
    std::fs::write(&path, json).context("凭证写入失败")?;
    Ok(())
}

fn token_is_expired(token: &LoginToken) -> bool {
    match token {
        LoginToken::Netease(t) => t.is_expired(),
        LoginToken::Tencent(t) => t.expires_at().is_some_and(|exp| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;
            exp <= now
        }),
    }
}

pub fn token_ref(token: &LoginToken) -> LoginTokenRef<'_> {
    match token {
        LoginToken::Netease(t) => LoginTokenRef::Netease(t),
        LoginToken::Tencent(t) => LoginTokenRef::Tencent(t),
    }
}

/// 执行完整的登录流程：创建会话 → 渲染 QR → 轮询状态 → 返回 token。
pub async fn login_flow(client: &MusicClient, platform: Platform) -> anyhow::Result<LoginToken> {
    let platform_name = platform_display(platform);

    let session = client
        .login()
        .session()
        .platform(platform)
        .send()
        .await
        .context("创建登录会话失败")?;

    // 渲染 QR 码
    let qr_str = crate::qr::render_qr(session.qr_code()).context("QR 码渲染失败")?;
    println!("\n{}", qr_str);
    println!("请使用 {} 客户端扫描上方二维码", platform_name);

    loop {
        tokio::time::sleep(POLL_INTERVAL).await;

        match session.status().await {
            Ok(LoginStatus::Success(token)) => {
                println!("登录成功！");
                return Ok(token);
            }
            Ok(LoginStatus::QrCodeExpired) => {
                anyhow::bail!("二维码已过期，请重新登录");
            }
            Ok(LoginStatus::WaitingConfirm) => {}
            Ok(LoginStatus::WaitingScan) => {}
            Err(e) => {
                anyhow::bail!("登录轮询出错: {:#}", e);
            }
        }
    }
}

/// 确保指定平台有有效 token。
/// 有效 → 返回；过期 → 刷新；无效/缺失 → 询问登录。
pub async fn ensure_valid_token(
    client: &MusicClient,
    creds: &mut Credentials,
    platform: Platform,
) -> anyhow::Result<LoginToken> {
    let platform_name = platform_display(platform);

    let existing: Option<LoginToken> = match platform {
        Platform::Netease => creds.netease.clone(),
        Platform::Tencent => creds.tencent.clone(),
    };

    let existing = match existing {
        Some(t) if !token_is_expired(&t) => return Ok(t),
        Some(t) => {
            // 过期，尝试刷新
            println!("{} 凭证已过期，尝试刷新...", platform_name);
            match client.login().refresh().token(token_ref(&t)).send().await {
                Ok(new_token) => {
                    set_cred(creds, platform, &new_token);
                    save_credentials(creds).context("保存刷新凭证失败")?;
                    println!("{} 凭证已自动刷新", platform_name);
                    return Ok(new_token);
                }
                Err(e) => {
                    eprintln!("{} 凭证刷新失败: {:#}", platform_name, e);
                    Some(t) // 刷新失败，保持旧 token 用于提示
                }
            }
        }
        None => None,
    };

    let prompt = match existing {
        Some(_) => format!("{} 登录凭证已过期且无法刷新，是否重新登录？", platform_name),
        None => format!("{} 未登录，是否现在登录？", platform_name),
    };

    if !Confirm::new()
        .with_prompt(&prompt)
        .default(true)
        .interact()
        .unwrap_or(false)
    {
        anyhow::bail!("用户取消登录");
    }

    let token = login_flow(client, platform).await?;
    set_cred(creds, platform, &token);
    save_credentials(creds).context("保存登录凭证失败")?;
    Ok(token)
}

fn set_cred(creds: &mut Credentials, platform: Platform, token: &LoginToken) {
    match platform {
        Platform::Netease => creds.netease = Some(token.clone()),
        Platform::Tencent => creds.tencent = Some(token.clone()),
    }
}

pub fn platform_display(platform: Platform) -> &'static str {
    match platform {
        Platform::Netease => "网易云音乐",
        Platform::Tencent => "QQ 音乐",
    }
}

use anyhow::Context;
use dialoguer::Confirm;
use netease_qq_music_api::{
    MusicClient,
    client::LoginTokenRef,
    models::{LoginStatus, LoginToken, Platform},
};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

const POLL_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Credentials {
    netease: Option<LoginToken>,
    tencent: Option<LoginToken>,
}

pub struct CredentialFlow {
    credentials: Credentials,
}

impl CredentialFlow {
    pub fn load() -> anyhow::Result<Self> {
        Ok(Self {
            credentials: load_credentials()?,
        })
    }

    pub async fn login(&mut self, client: &MusicClient, platform: Platform) -> anyhow::Result<()> {
        let token = login_flow(client, platform).await?;
        self.set(platform, &token);
        self.save().context("保存登录凭证失败")
    }

    pub async fn download_token(
        &mut self,
        client: &MusicClient,
        platform: Platform,
    ) -> Option<LoginToken> {
        match self.ensure_valid_token(client, platform).await {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("警告: {}，将尝试无登录下载", e);
                None
            }
        }
    }

    async fn ensure_valid_token(
        &mut self,
        client: &MusicClient,
        platform: Platform,
    ) -> anyhow::Result<LoginToken> {
        let platform_name = platform_display(platform);
        let existing = self.get(platform).cloned();

        let existing = match existing {
            Some(t) if !token_is_expired(&t) => return Ok(t),
            Some(t) => {
                // 过期，尝试刷新
                println!("{} 凭证已过期，尝试刷新...", platform_name);
                match client.login().refresh().token(token_ref(&t)).send().await {
                    Ok(new_token) => {
                        self.set(platform, &new_token);
                        self.save().context("保存刷新凭证失败")?;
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
        self.set(platform, &token);
        self.save().context("保存登录凭证失败")?;
        Ok(token)
    }

    fn get(&self, platform: Platform) -> Option<&LoginToken> {
        match platform {
            Platform::Netease => self.credentials.netease.as_ref(),
            Platform::Tencent => self.credentials.tencent.as_ref(),
        }
    }

    fn set(&mut self, platform: Platform, token: &LoginToken) {
        match platform {
            Platform::Netease => self.credentials.netease = Some(token.clone()),
            Platform::Tencent => self.credentials.tencent = Some(token.clone()),
        }
    }

    fn save(&self) -> anyhow::Result<()> {
        save_credentials(&self.credentials)
    }
}

fn credentials_path() -> anyhow::Result<PathBuf> {
    let mut path = dirs::config_dir().context("无法确定系统配置目录")?;
    path.push("nqdlm");
    path.push("credentials.json");
    Ok(path)
}

fn load_credentials() -> anyhow::Result<Credentials> {
    let path = credentials_path()?;
    match fs::read_to_string(&path) {
        Ok(content) => parse_credentials(&content)
            .with_context(|| format!("凭证文件格式无效: {}", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Credentials::default()),
        Err(e) => Err(e).context("凭证读取失败"),
    }
}

fn parse_credentials(content: &str) -> anyhow::Result<Credentials> {
    serde_json::from_str(content).context("凭证 JSON 解析失败")
}

fn save_credentials(creds: &Credentials) -> anyhow::Result<()> {
    let path = credentials_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("无法创建凭证目录")?;
        secure_credentials_dir(parent).context("无法设置凭证目录权限")?;
    }
    let json = serde_json::to_string_pretty(creds).context("凭证序列化失败")?;
    write_credentials_atomic(&path, json.as_bytes()).context("凭证写入失败")?;
    Ok(())
}

fn write_credentials_atomic(path: &Path, content: &[u8]) -> anyhow::Result<()> {
    let temp_path = credentials_temp_path(path)?;
    let write_result = (|| -> anyhow::Result<()> {
        let mut file = create_credentials_file(&temp_path).context("创建临时凭证文件失败")?;
        file.write_all(content).context("写入临时凭证文件失败")?;
        file.sync_all().context("同步临时凭证文件失败")?;
        fs::rename(&temp_path, path).context("替换凭证文件失败")?;
        secure_credentials_file(path).context("无法设置凭证文件权限")?;
        Ok(())
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }

    write_result
}

fn credentials_temp_path(path: &Path) -> anyhow::Result<PathBuf> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("无效的凭证文件名")?;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    Ok(path.with_file_name(format!(
        ".{file_name}.tmp.{}.{}",
        std::process::id(),
        suffix
    )))
}

fn create_credentials_file(path: &Path) -> anyhow::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(path).map_err(Into::into)
}

#[cfg(unix)]
fn secure_credentials_dir(path: &Path) -> std::io::Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn secure_credentials_dir(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn secure_credentials_file(path: &Path) -> std::io::Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn secure_credentials_file(_path: &Path) -> std::io::Result<()> {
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
async fn login_flow(client: &MusicClient, platform: Platform) -> anyhow::Result<LoginToken> {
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

pub fn platform_display(platform: Platform) -> &'static str {
    match platform {
        Platform::Netease => "网易云音乐",
        Platform::Tencent => "QQ 音乐",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_credentials_dir() -> PathBuf {
        std::env::temp_dir().join(format!(
            "nqdlm-credentials-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn credential_flow_starts_without_platform_tokens() {
        let flow = CredentialFlow {
            credentials: Credentials::default(),
        };

        assert!(flow.get(Platform::Netease).is_none());
        assert!(flow.get(Platform::Tencent).is_none());
    }

    #[test]
    fn platform_display_uses_domain_names() {
        assert_eq!(platform_display(Platform::Netease), "网易云音乐");
        assert_eq!(platform_display(Platform::Tencent), "QQ 音乐");
    }

    #[test]
    fn parse_credentials_rejects_invalid_json() {
        assert!(parse_credentials("not json").is_err());
    }

    #[test]
    fn parse_credentials_defaults_missing_platform_tokens() {
        let credentials = parse_credentials("{}").unwrap();

        assert!(credentials.netease.is_none());
        assert!(credentials.tencent.is_none());
    }

    #[test]
    fn atomic_write_replaces_existing_credentials() {
        let dir = temp_credentials_dir();
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("credentials.json");
        fs::write(&path, b"old").unwrap();

        write_credentials_atomic(&path, b"new").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"new");

        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn credentials_files_use_private_unix_permissions() {
        let dir = temp_credentials_dir();
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("credentials.json");

        secure_credentials_dir(&dir).unwrap();
        write_credentials_atomic(&path, b"{}").unwrap();

        let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        let file_mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;

        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);

        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}

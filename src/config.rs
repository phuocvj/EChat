use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use crate::crypto;
use crate::dpapi;

pub const BUILTIN_SUPABASE_URL: &str = match option_env!("ECHAT_DEFAULT_SUPABASE_URL") {
    Some(v) => v,
    None => "",
};

pub const BUILTIN_SUPABASE_ANON_KEY: &str = match option_env!("ECHAT_DEFAULT_SUPABASE_ANON_KEY") {
    Some(v) => v,
    None => "",
};

pub const BUILTIN_GITHUB_REPO: &str = match option_env!("ECHAT_DEFAULT_GITHUB_REPO") {
    Some(v) => v,
    None => "",
};

pub const BUILTIN_ROOM_KDF_DOMAIN: &str = crypto::BUILTIN_ROOM_KDF_DOMAIN;

/// Server configuration (`config.toml` / `echat.toml`).
/// Notice: session tokens are NEVER stored here; they live encrypted in the per-user session store.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppConfig {
    pub supabase_url: String,
    pub supabase_anon_key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub github_repo: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub room_kdf_domain: String,
    /// Legacy plaintext fields read only for one-time migration into encrypted session store,
    /// and never serialized back out.
    #[serde(default, skip_serializing)]
    saved_token: Option<String>,
    #[serde(default, skip_serializing)]
    saved_username: Option<String>,
}

/// Encrypted user session stored strictly inside `%APPDATA%\echat\session.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SessionFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    encrypted_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    encrypted_e2ee_key: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SavedSession {
    pub username: Option<String>,
    pub token: Option<String>,
    pub e2ee_private_key: Option<[u8; 32]>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatUiStyle {
    Modern,
    Basic,
}

impl Default for ChatUiStyle {
    fn default() -> Self {
        Self::Modern
    }
}

impl ChatUiStyle {
    pub fn toggle(self) -> Self {
        match self {
            Self::Modern => Self::Basic,
            Self::Basic => Self::Modern,
        }
    }

    pub fn label_vi(self) -> &'static str {
        match self {
            Self::Modern => "Hiện đại (2 bên)",
            Self::Basic => "Cơ bản (1 bên)",
        }
    }
}

/// Per-user local preferences stored in `%APPDATA%\echat\settings.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserSettings {
    #[serde(default)]
    pub chat_ui_style: ChatUiStyle,
    #[serde(default = "default_true")]
    pub notifications_enabled: bool,
    #[serde(default = "default_true")]
    pub notify_only_when_hidden: bool,
    #[serde(default = "default_true")]
    pub notify_sound: bool,
    #[serde(default = "default_true")]
    pub notify_dm: bool,
    #[serde(default = "default_true")]
    pub notify_servers: bool,
    #[serde(default = "default_true")]
    pub notify_private: bool,
    #[serde(default = "default_true")]
    pub notify_friend_presence: bool,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            chat_ui_style: ChatUiStyle::Modern,
            notifications_enabled: true,
            notify_only_when_hidden: true,
            notify_sound: true,
            notify_dm: true,
            notify_servers: true,
            notify_private: true,
            notify_friend_presence: true,
        }
    }
}

impl AppConfig {
    pub fn is_server_configured(&self) -> bool {
        let url = self.supabase_url.trim();
        let key = self.supabase_anon_key.trim();
        !url.is_empty()
            && !key.is_empty()
            && (url.starts_with("https://") || url.starts_with("http://"))
            && !url.contains("YOUR-PROJECT-ID")
            && !key.contains("YOUR-SUPABASE-ANON")
    }

    pub fn normalized_url(&self) -> String {
        self.supabase_url.trim().trim_end_matches('/').to_string()
    }

    pub fn normalized_github_repo(&self) -> Option<String> {
        let r = self
            .github_repo
            .trim()
            .trim_start_matches("https://github.com/")
            .trim_start_matches("http://github.com/")
            .trim_end_matches(".git")
            .trim_matches('/');
        if r.contains('/') && r.split('/').count() == 2 {
            Some(r.to_string())
        } else {
            None
        }
    }

    pub fn effective_room_kdf_domain(&self) -> &str {
        let configured = self.room_kdf_domain.trim();
        if !configured.is_empty() {
            configured
        } else if !BUILTIN_ROOM_KDF_DOMAIN.trim().is_empty() {
            BUILTIN_ROOM_KDF_DOMAIN.trim()
        } else {
            crypto::DEFAULT_ROOM_KDF_DOMAIN
        }
    }
}

/// Private per-user directory (`%APPDATA%\echat`), separated from `echat.exe`
/// so sharing the app folder never accidentally leaks personal session files.
pub fn appdata_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("echat")
}

pub fn session_file_path() -> PathBuf {
    appdata_dir().join("session.toml")
}

pub fn settings_file_path() -> PathBuf {
    appdata_dir().join("settings.toml")
}

pub fn load_settings() -> UserSettings {
    let path = settings_file_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return UserSettings::default();
    };
    toml::from_str::<UserSettings>(&raw).unwrap_or_default()
}

pub fn save_settings(settings: &UserSettings) -> Result<()> {
    let path = settings_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create settings dir {}", parent.display()))?;
    }
    let text = toml::to_string_pretty(settings).context("Failed to serialize settings")?;
    fs::write(&path, text)
        .with_context(|| format!("Failed to write settings to {}", path.display()))?;
    Ok(())
}

/// Candidate locations for server config in priority order:
/// 1. Explicit path from CLI `--config`
/// 2. `./echat.toml` if it already exists
/// 3. `echat.toml` next to `echat.exe` if it already exists
/// 4. `%APPDATA%\echat\config.toml` (default save location!)
pub fn resolve_config_path(cli_path: Option<&Path>) -> PathBuf {
    if let Some(p) = cli_path {
        return p.to_path_buf();
    }

    let cwd_file = PathBuf::from("echat.toml");
    if cwd_file.exists() {
        return cwd_file;
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let exe_cfg = dir.join("echat.toml");
            if exe_cfg.exists() {
                return exe_cfg;
            }
        }
    }

    appdata_dir().join("config.toml")
}

/// Try loading `.env` (simple KEY=VALUE parser) if present in cwd or next to exe.
fn load_dotenv_fallback(cfg: &mut AppConfig) {
    let mut candidates = vec![PathBuf::from(".env")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(".env"));
        }
    }

    for path in candidates {
        if let Ok(content) = fs::read_to_string(&path) {
            for line in content.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    let key = k.trim();
                    let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
                    if key == "SUPABASE_URL" && cfg.supabase_url.is_empty() {
                        cfg.supabase_url = val;
                    } else if key == "SUPABASE_ANON_KEY" && cfg.supabase_anon_key.is_empty() {
                        cfg.supabase_anon_key = val;
                    } else if (key == "ECHAT_ROOM_KDF_DOMAIN" || key == "ROOM_KDF_DOMAIN")
                        && cfg.room_kdf_domain.is_empty()
                    {
                        cfg.room_kdf_domain = val;
                    }
                }
            }
        }
    }
}

pub fn load_config(
    cli_path: Option<&Path>,
    cli_url: Option<String>,
    cli_key: Option<String>,
    cli_repo: Option<String>,
    cli_room_domain: Option<String>,
) -> (AppConfig, PathBuf, SavedSession) {
    let path = resolve_config_path(cli_path);
    let mut cfg = if path.exists() {
        fs::read_to_string(&path)
            .ok()
            .and_then(|s| toml::from_str::<AppConfig>(&s).ok())
            .unwrap_or_default()
    } else {
        AppConfig::default()
    };

    // One-time migration: if legacy plaintext saved_token exists in echat.toml,
    // move it into DPAPI-encrypted `%APPDATA%\echat\session.toml` and strip it from echat.toml.
    let legacy_token = cfg.saved_token.take();
    let legacy_user = cfg.saved_username.take();
    if let Some(tok) = legacy_token.as_deref().filter(|s| !s.trim().is_empty()) {
        let uname = legacy_user.as_deref().unwrap_or("");
        let _ = save_session(uname, Some(tok), None);
        // Rewrite legacy echat.toml without saved_token/saved_username
        let _ = save_config(&path, &cfg);
    }

    load_dotenv_fallback(&mut cfg);

    if cfg.supabase_url.trim().is_empty() && !BUILTIN_SUPABASE_URL.trim().is_empty() {
        cfg.supabase_url = BUILTIN_SUPABASE_URL.trim().to_string();
    }
    if cfg.supabase_anon_key.trim().is_empty() && !BUILTIN_SUPABASE_ANON_KEY.trim().is_empty() {
        cfg.supabase_anon_key = BUILTIN_SUPABASE_ANON_KEY.trim().to_string();
    }
    if cfg.github_repo.trim().is_empty() && !BUILTIN_GITHUB_REPO.trim().is_empty() {
        cfg.github_repo = BUILTIN_GITHUB_REPO.trim().to_string();
    }
    if cfg.room_kdf_domain.trim().is_empty() && !BUILTIN_ROOM_KDF_DOMAIN.trim().is_empty() {
        cfg.room_kdf_domain = BUILTIN_ROOM_KDF_DOMAIN.trim().to_string();
    }

    if let Ok(env_url) = std::env::var("SUPABASE_URL") {
        if !env_url.trim().is_empty() {
            cfg.supabase_url = env_url;
        }
    }
    if let Ok(env_key) = std::env::var("SUPABASE_ANON_KEY") {
        if !env_key.trim().is_empty() {
            cfg.supabase_anon_key = env_key;
        }
    }
    if let Ok(env_repo) = std::env::var("ECHAT_GITHUB_REPO") {
        if !env_repo.trim().is_empty() {
            cfg.github_repo = env_repo;
        }
    }
    if let Ok(env_domain) = std::env::var("ECHAT_ROOM_KDF_DOMAIN")
        .or_else(|_| std::env::var("ROOM_KDF_DOMAIN"))
    {
        if !env_domain.trim().is_empty() {
            cfg.room_kdf_domain = env_domain.trim().to_string();
        }
    }

    if let Some(url) = cli_url {
        cfg.supabase_url = url;
    }
    if let Some(key) = cli_key {
        cfg.supabase_anon_key = key;
    }
    if let Some(repo) = cli_repo {
        cfg.github_repo = repo;
    }
    if let Some(domain) = cli_room_domain {
        if !domain.trim().is_empty() {
            cfg.room_kdf_domain = domain.trim().to_string();
        }
    }

    let session = load_session();
    (cfg, path, session)
}

pub fn save_config(path: &Path, cfg: &AppConfig) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create config dir {}", parent.display()))?;
        }
    }
    let text = toml::to_string_pretty(cfg).context("Failed to serialize config")?;
    fs::write(path, text)
        .with_context(|| format!("Failed to write config to {}", path.display()))?;
    Ok(())
}

pub fn load_session() -> SavedSession {
    let path = session_file_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return SavedSession::default();
    };
    let Ok(sf) = toml::from_str::<SessionFile>(&raw) else {
        return SavedSession::default();
    };
    let token = sf
        .encrypted_token
        .as_deref()
        .and_then(|enc| dpapi::unprotect_string(enc).ok())
        .filter(|s| !s.trim().is_empty());

    let e2ee_private_key = sf
        .encrypted_e2ee_key
        .as_deref()
        .and_then(|enc| dpapi::unprotect_string(enc).ok())
        .and_then(|b64| crypto::decode_private_key_b64(&b64).ok());

    SavedSession {
        username: sf.username,
        token,
        e2ee_private_key,
    }
}

pub fn save_session(
    username: &str,
    token: Option<&str>,
    e2ee_private_key: Option<&[u8; 32]>,
) -> Result<()> {
    let path = session_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create session dir {}", parent.display()))?;
    }

    let encrypted_token = match token.filter(|t| !t.trim().is_empty()) {
        Some(t) => Some(dpapi::protect_string(t)?),
        None => None,
    };
    let encrypted_e2ee_key = match e2ee_private_key {
        Some(k) => Some(dpapi::protect_string(&crypto::encode_private_key_b64(k))?),
        None => None,
    };

    let sf = SessionFile {
        username: if username.trim().is_empty() {
            None
        } else {
            Some(username.trim().to_string())
        },
        encrypted_token,
        encrypted_e2ee_key,
    };
    let text = toml::to_string_pretty(&sf).context("Failed to serialize session")?;
    fs::write(&path, text)
        .with_context(|| format!("Failed to write session to {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn clear_session_token(keep_username: Option<&str>) {
    let uname = keep_username.unwrap_or("");
    let _ = save_session(uname, None, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_supabase_config_format_valid() {
        if !BUILTIN_SUPABASE_URL.is_empty() {
            assert!(
                BUILTIN_SUPABASE_URL.starts_with("https://")
                    || BUILTIN_SUPABASE_URL.starts_with("http://")
            );
        }
        let sample = AppConfig {
            supabase_url: "https://example.supabase.co".into(),
            supabase_anon_key: "sb_publishable_example_key_1234567890".into(),
            ..Default::default()
        };
        assert!(sample.is_server_configured());
        assert!(!AppConfig::default().is_server_configured());
    }

    #[test]
    fn session_file_is_in_appdata_echat() {
        let p = session_file_path();
        assert!(p.ends_with(Path::new("echat").join("session.toml")));
    }
}

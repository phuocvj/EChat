use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::Deserialize;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub title: String,
    pub notes: String,
    pub asset_name: String,
    pub download_url: String,
    pub asset_size: u64,
    pub html_url: String,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Remove leftover `echat.exe.old`, `echat.exe.old.*`, and `echat.exe.new` files created
/// during previous self-updates. Spawns a brief background retry task in case the previous
/// process is still exiting and releasing its Windows file lock.
pub fn cleanup_old_binary() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent().map(Path::to_path_buf) else {
        return;
    };
    let Some(base_name) = exe.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()) else {
        return;
    };

    let targets = find_leftover_files(&dir, &base_name);
    let mut locked = Vec::new();
    for path in targets {
        if fs::remove_file(&path).is_err() && path.exists() {
            locked.push(path);
        }
    }

    if !locked.is_empty() {
        tokio::spawn(async move {
            for _ in 0..30 {
                tokio::time::sleep(Duration::from_millis(150)).await;
                locked.retain(|p| p.exists() && fs::remove_file(p).is_err());
                if locked.is_empty() {
                    break;
                }
            }
        });
    }
}

fn find_leftover_files(dir: &Path, base_name_lower: &str) -> Vec<PathBuf> {
    let old_exact = format!("{base_name_lower}.old");
    let old_prefix = format!("{base_name_lower}.old.");
    let new_exact = format!("{base_name_lower}.new");
    let new_prefix = format!("{base_name_lower}.new.");

    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name == old_exact
            || name.starts_with(&old_prefix)
            || name == new_exact
            || name.starts_with(&new_prefix)
        {
            out.push(entry.path());
        }
    }
    out
}

/// Schedule a hidden background deletion of `echat.exe.old` right after the current process exits.
/// Ensures `echat.exe.old` is deleted automatically even if the user closes the app without restarting
/// or updates via `--update`.
pub fn schedule_deferred_delete(old_path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let escaped = old_path.to_string_lossy().replace('"', "");
        let cmd_str = format!(
            "for /L %i in (1,1,15) do @(if not exist \"{escaped}\" (exit /b 0) else (del /f /q \"{escaped}\" >nul 2>&1 & ping -n 1 -w 300 127.0.0.1 >nul))"
        );
        let _ = Command::new("cmd.exe")
            .args(["/C", &cmd_str])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = fs::remove_file(old_path);
    }
}

/// Launch the newly updated `echat.exe` in a clean console window and let the old process exit
/// immediately so Windows releases the file lock on `echat.exe.old`.
pub fn launch_updated_binary(exe_path: &Path) {
    let passthrough_args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        let _ = Command::new(exe_path)
            .args(passthrough_args)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        use std::process::Command;
        let _ = Command::new(exe_path).args(passthrough_args).spawn();
    }
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

fn select_windows_asset(assets: &[GhAsset]) -> Option<&GhAsset> {
    // Prefer exact `echat.exe` (case-insensitive), then any `.exe` asset.
    assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("echat.exe"))
        .or_else(|| {
            assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
        })
}

fn build_http_client(timeout_secs: u64) -> Result<Client> {
    Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(10))
        .user_agent(format!("echat/{CURRENT_VERSION}"))
        .build()
        .context("Failed to initialize updater HTTP client")
}

/// Query GitHub Releases `/releases/latest` for `repo` (`owner/repo`).
/// Returns `Ok(Some(ReleaseInfo))` if a newer version is available, or `Ok(None)` if up to date.
pub async fn check_latest_release(repo: &str) -> Result<Option<ReleaseInfo>> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let client = build_http_client(15)?;

    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .with_context(|| format!("Không thể kết nối GitHub ({repo})"))?;

    let status = resp.status();
    if status.as_u16() == 404 {
        return Err(anyhow!(
            "Chưa tìm thấy Release trên GitHub repo '{repo}' (hoặc repo đang Private)"
        ));
    }
    if status.as_u16() == 403 {
        return Err(anyhow!(
            "GitHub API tạm giới hạn lượt truy cập (403). Thử lại sau ít phút."
        ));
    }
    if !status.is_success() {
        return Err(anyhow!("GitHub API trả về mã lỗi HTTP {}", status.as_u16()));
    }

    let gh: GhRelease = resp
        .json()
        .await
        .context("Không đọc được dữ liệu JSON từ GitHub Release")?;

    if !is_newer(&gh.tag_name, CURRENT_VERSION) {
        return Ok(None);
    }

    let asset = select_windows_asset(&gh.assets).ok_or_else(|| {
        anyhow!(
            "Release {} chưa đính kèm file echat.exe trong Assets!",
            gh.tag_name
        )
    })?;

    let version = gh
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    let title = gh
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("EChat v{version}"));
    let notes = gh
        .body
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Bản cập nhật mới của EChat.".to_string());

    Ok(Some(ReleaseInfo {
        tag_name: gh.tag_name,
        version,
        title,
        notes,
        asset_name: asset.name.clone(),
        download_url: asset.browser_download_url.clone(),
        asset_size: asset.size,
        html_url: gh.html_url,
    }))
}

/// Download the new `echat.exe` from GitHub Release, validate PE header, and atomically swap
/// the running executable on Windows using a unique PID-suffixed backup name so a locked
/// leftover `.old` file can never block an update.
/// Returns `(updated_exe_path, backup_old_path)`.
pub async fn download_and_install<F>(
    release: &ReleaseInfo,
    mut on_progress: F,
) -> Result<(PathBuf, PathBuf)>
where
    F: FnMut(u64, u64),
{
    let current_exe = std::env::current_exe().context("Cannot resolve current executable path")?;
    let pid = std::process::id();
    let new_path = append_ext(&current_exe, &format!("new.{pid}"));
    let old_path = append_ext(&current_exe, &format!("old.{pid}"));

    let client = build_http_client(180)?;
    let mut resp = client
        .get(&release.download_url)
        .header("Accept", "application/octet-stream")
        .send()
        .await
        .context("Không thể tải file cập nhật từ GitHub")?;

    if !resp.status().is_success() {
        return Err(anyhow!(
            "Tải file thất bại (HTTP {})",
            resp.status().as_u16()
        ));
    }

    let total = resp.content_length().unwrap_or(release.asset_size);
    let mut file = File::create(&new_path).with_context(|| {
        format!(
            "Không thể ghi vào {} (kiểm tra quyền ghi thư mục)",
            new_path.display()
        )
    })?;

    let mut downloaded: u64 = 0;
    let mut first_two_bytes = [0u8; 2];
    let mut header_len = 0usize;

    while let Some(chunk) = resp.chunk().await.context("Lỗi mạng khi đang tải bản cập nhật")? {
        if header_len < 2 {
            let take = (2 - header_len).min(chunk.len());
            first_two_bytes[header_len..header_len + take].copy_from_slice(&chunk[..take]);
            header_len += take;
        }
        file.write_all(&chunk)
            .context("Lỗi ghi file khi tải bản cập nhật")?;
        downloaded += chunk.len() as u64;
        on_progress(downloaded, total);
    }
    file.flush()?;
    drop(file);

    // Basic integrity checks: valid Windows PE header ('MZ') and sane file size
    if header_len < 2 || &first_two_bytes != b"MZ" {
        let _ = fs::remove_file(&new_path);
        return Err(anyhow!(
            "File tải về không phải file .exe hợp lệ (thiếu MZ header)"
        ));
    }
    if downloaded < 100_000 {
        let _ = fs::remove_file(&new_path);
        return Err(anyhow!(
            "File tải về quá nhỏ ({downloaded} bytes), huỷ cập nhật để đảm bảo an toàn"
        ));
    }
    if release.asset_size > 0 && downloaded != release.asset_size {
        let _ = fs::remove_file(&new_path);
        return Err(anyhow!(
            "Kích thước tải về không khớp ({downloaded} != {} bytes)",
            release.asset_size
        ));
    }

    // Windows allows renaming a currently running .exe to a unique backup name, then moving the new .exe into place.
    if old_path.exists() {
        let _ = fs::remove_file(&old_path);
    }

    if let Err(e) = fs::rename(&current_exe, &old_path) {
        let _ = fs::remove_file(&new_path);
        return Err(anyhow!(
            "Không thể sao lưu file cũ {} ({e})",
            current_exe.display()
        ));
    }

    if let Err(e) = fs::rename(&new_path, &current_exe) {
        // Roll back so the user is never left without echat.exe
        let _ = fs::rename(&old_path, &current_exe);
        let _ = fs::remove_file(&new_path);
        return Err(anyhow!("Không thể thay thế file echat.exe mới ({e})"));
    }

    Ok((current_exe, old_path))
}

fn append_ext(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".");
    os.push(suffix);
    PathBuf::from(os)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison() {
        assert_eq!(parse_semver("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_semver("1.10.3"), Some((1, 10, 3)));
        assert_eq!(parse_semver("v2.0.0-rc.1"), Some((2, 0, 0)));
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("v0.1.10", "0.1.2"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.0.9", "0.1.0"));
    }

    #[test]
    fn picks_echat_exe_asset_first() {
        let assets = vec![
            GhAsset {
                name: "other-tool.exe".into(),
                browser_download_url: "https://example.com/other.exe".into(),
                size: 10,
            },
            GhAsset {
                name: "echat.exe".into(),
                browser_download_url: "https://example.com/echat.exe".into(),
                size: 20,
            },
        ];
        let picked = select_windows_asset(&assets).unwrap();
        assert_eq!(picked.name, "echat.exe");
    }
}

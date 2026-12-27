use crate::daemon;
use crate::models::UpdateOutput;
use crate::skill;
use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::Deserialize;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const REPO_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/JoseIgnacioGC/ytfind/releases/latest";

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

struct UpdateLock {
    path: PathBuf,
}

impl UpdateLock {
    fn acquire() -> Result<Self> {
        let dir = daemon::app_data_dir()?;
        fs::create_dir_all(&dir)?;
        let path = dir.join("update.lock");
        if path.exists() {
            let stale = fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| SystemTime::now().duration_since(t).ok())
                .map(|d| d.as_secs() > 120)
                .unwrap_or(false);
            if stale {
                let _ = fs::remove_file(&path);
            }
        }
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|_| anyhow!("Another ytfind update is already running"))?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "{now}");
        Ok(Self { path })
    }
}

impl Drop for UpdateLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn cleanup_stale_old_binary() {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        let old = exe.with_extension("exe.old");
        if old.exists() {
            let _ = fs::remove_file(old);
        }
    }
}

fn local_uv_path() -> Result<PathBuf> {
    let bin = if cfg!(windows) { "uv.exe" } else { "uv" };
    Ok(daemon::app_data_dir()?.join("bin").join(bin))
}

fn uv_archive_url() -> Option<(&'static str, bool)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some((
            "https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-pc-windows-msvc.zip",
            true,
        )),
        ("linux", "x86_64") => Some((
            "https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-unknown-linux-gnu.tar.gz",
            false,
        )),
        ("linux", "aarch64") => Some((
            "https://github.com/astral-sh/uv/releases/latest/download/uv-aarch64-unknown-linux-gnu.tar.gz",
            false,
        )),
        ("macos", "aarch64") => Some((
            "https://github.com/astral-sh/uv/releases/latest/download/uv-aarch64-apple-darwin.tar.gz",
            false,
        )),
        ("macos", "x86_64") => Some((
            "https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-apple-darwin.tar.gz",
            false,
        )),
        _ => None,
    }
}

fn ytfind_asset_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("ytfind-windows-x86_64.zip"),
        ("linux", "x86_64") => Some("ytfind-linux-x86_64.tar.gz"),
        ("linux", "aarch64") => Some("ytfind-linux-aarch64.tar.gz"),
        ("macos", "aarch64") => Some("ytfind-macos-arm64.tar.gz"),
        ("macos", "x86_64") => Some("ytfind-macos-x86_64.tar.gz"),
        _ => None,
    }
}

fn extract_archive(archive: &Path, dest: &Path, is_zip: bool) -> Result<()> {
    fs::create_dir_all(dest)?;
    let status = if is_zip {
        #[cfg(windows)]
        {
            let script = format!(
                "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                archive.to_string_lossy().replace('\'', "''"),
                dest.to_string_lossy().replace('\'', "''")
            );
            Command::new("powershell")
                .args(["-NoProfile", "-Command", &script])
                .status()
                .context("Failed to run PowerShell Expand-Archive")?
        }
        #[cfg(not(windows))]
        {
            Command::new("unzip")
                .args(["-o", &archive.to_string_lossy(), "-d", &dest.to_string_lossy()])
                .status()
                .context("Failed to run unzip")?
        }
    } else {
        Command::new("tar")
            .args([
                "-xzf",
                &archive.to_string_lossy(),
                "-C",
                &dest.to_string_lossy(),
            ])
            .status()
            .context("Failed to run tar")?
    };
    if !status.success() {
        return Err(anyhow!("Archive extraction failed with status {status}"));
    }
    Ok(())
}

fn find_file_recursive(dir: &Path, target_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && p.file_name().and_then(|n| n.to_str()) == Some(target_name) {
            return Some(p);
        }
        if p.is_dir() {
            if let Some(found) = find_file_recursive(&p, target_name) {
                return Some(found);
            }
        }
    }
    None
}

fn download_file_sync(url: &str, dest: &Path) -> Result<()> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent(format!("ytfind/{}", env!("CARGO_PKG_VERSION")))
        .build()?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let bytes = rt.block_on(async {
        let resp = client.get(url).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!("HTTP {} downloading {}", resp.status().as_u16(), url));
        }
        resp.bytes().await.map_err(|e| anyhow!(e))
    })?;
    if bytes.len() < 10_000 {
        return Err(anyhow!("Downloaded archive is unexpectedly small ({} bytes)", bytes.len()));
    }
    fs::write(dest, &bytes)?;
    Ok(())
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)?.permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) -> Result<()> {
    Ok(())
}

fn binary_works(path: &Path) -> bool {
    Command::new(path)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn ensure_uv_binary() -> Result<PathBuf> {
    if binary_works(Path::new("uv")) {
        return Ok(PathBuf::from("uv"));
    }
    let local = local_uv_path()?;
    if local.exists() && binary_works(&local) {
        return Ok(local);
    }
    let Some((url, is_zip)) = uv_archive_url() else {
        return Err(anyhow!(
            "uv is required but no prebuilt binary matches {}/{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
    };
    eprintln!("uv not found; downloading local uv into {}", local.display());
    let temp_root = std::env::temp_dir().join(format!("ytfind-uv-{}", rand::random::<u32>()));
    fs::create_dir_all(&temp_root)?;
    let ext = if is_zip { "zip" } else { "tar.gz" };
    let archive = temp_root.join(format!("uv.{ext}"));
    let extract_dir = temp_root.join("out");

    let res = (|| -> Result<PathBuf> {
        download_file_sync(url, &archive)?;
        extract_archive(&archive, &extract_dir, is_zip)?;
        let bin_name = if cfg!(windows) { "uv.exe" } else { "uv" };
        let found = find_file_recursive(&extract_dir, bin_name)
            .ok_or_else(|| anyhow!("Could not locate {bin_name} inside downloaded archive"))?;
        if let Some(parent) = local.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&found, &local)?;
        set_executable(&local)?;
        if !binary_works(&local) {
            return Err(anyhow!("Downloaded uv failed --version check"));
        }
        Ok(local)
    })();
    let _ = fs::remove_dir_all(&temp_root);
    res
}

async fn stop_daemon_and_wait() -> bool {
    let was_running = daemon::daemon_status().await.running;
    if !was_running {
        return true;
    }
    daemon::daemon_stop().await;
    for _ in 0..30 {
        if !daemon::daemon_status().await.running {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

async fn fetch_latest_release(client: &Client) -> Result<GhRelease> {
    let resp = client.get(REPO_LATEST_RELEASE_URL).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "Failed to query latest release: HTTP {}",
            resp.status().as_u16()
        ));
    }
    Ok(resp.json::<GhRelease>().await?)
}

fn replace_current_exe(new_bin: &Path) -> Result<()> {
    let current = std::env::current_exe().context("Cannot resolve current executable path")?;
    let parent = current
        .parent()
        .ok_or_else(|| anyhow!("Executable has no parent directory"))?;
    let staged = parent.join(if cfg!(windows) {
        "ytfind.new.exe"
    } else {
        ".ytfind.new"
    });
    fs::copy(new_bin, &staged)?;
    set_executable(&staged)?;

    #[cfg(windows)]
    {
        let backup = current.with_extension("exe.old");
        let _ = fs::remove_file(&backup);
        fs::rename(&current, &backup).context("Failed to move running ytfind.exe aside")?;
        if let Err(e) = fs::rename(&staged, &current) {
            let _ = fs::rename(&backup, &current);
            let _ = fs::remove_file(&staged);
            return Err(anyhow!("Failed to place updated ytfind.exe: {e}"));
        }
    }

    #[cfg(not(windows))]
    {
        fs::rename(&staged, &current).context("Failed to atomically replace ytfind binary")?;
    }
    Ok(())
}

async fn maybe_update_binary(client: &Client) -> Result<(bool, Option<String>)> {
    let current_ver = env!("CARGO_PKG_VERSION");
    let release = fetch_latest_release(client).await?;
    let remote_ver = release.tag_name.trim_start_matches('v').to_string();
    if remote_ver == current_ver {
        return Ok((false, Some(remote_ver)));
    }
    let Some(asset_name) = ytfind_asset_name() else {
        return Err(anyhow!(
            "No release binary available for {}/{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
    };
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == asset_name)
        .ok_or_else(|| anyhow!("Release {} is missing asset {asset_name}", release.tag_name))?;

    let is_zip = asset_name.ends_with(".zip");
    let temp_root = std::env::temp_dir().join(format!("ytfind-self-{}", rand::random::<u32>()));
    fs::create_dir_all(&temp_root)?;
    let archive = temp_root.join(asset_name);
    let extract_dir = temp_root.join("out");

    let dl_bytes = client.get(&asset.browser_download_url).send().await?;
    if !dl_bytes.status().is_success() {
        let _ = fs::remove_dir_all(&temp_root);
        return Err(anyhow!(
            "Failed to download {asset_name}: HTTP {}",
            dl_bytes.status().as_u16()
        ));
    }
    let raw = dl_bytes.bytes().await?;
    if raw.len() < 100_000 {
        let _ = fs::remove_dir_all(&temp_root);
        return Err(anyhow!("Downloaded binary archive is unexpectedly small"));
    }
    fs::write(&archive, &raw)?;

    let res = tokio::task::spawn_blocking(move || -> Result<()> {
        extract_archive(&archive, &extract_dir, is_zip)?;
        let bin_name = if cfg!(windows) { "ytfind.exe" } else { "ytfind" };
        let extracted = find_file_recursive(&extract_dir, bin_name)
            .ok_or_else(|| anyhow!("Missing {bin_name} in release archive"))?;
        set_executable(&extracted)?;
        if !binary_works(&extracted) {
            return Err(anyhow!("Extracted binary failed --version check"));
        }
        replace_current_exe(&extracted)?;
        Ok(())
    })
    .await?;

    let _ = fs::remove_dir_all(&temp_root);
    res?;
    Ok((true, Some(remote_ver)))
}

pub async fn run_update(deps_only: bool) -> Result<UpdateOutput> {
    let _lock = UpdateLock::acquire()?;
    let daemon_stopped = stop_daemon_and_wait().await;
    let previous_version = env!("CARGO_PKG_VERSION").to_string();

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent(format!("ytfind/{previous_version}"))
        .build()?;

    let (binary_updated, latest_version) = if deps_only {
        (false, None)
    } else {
        maybe_update_binary(&client).await?
    };

    let versions = daemon::upgrade_worker_deps().await?;
    let mut skills_synced = Vec::new();
    for existing in skill::find_all_existing_skill_files() {
        let p_str = existing.to_string_lossy().to_string();
        if skill::install_skill(None, Some(&p_str)).is_ok() {
            skills_synced.push(p_str);
        }
    }

    Ok(UpdateOutput {
        binary_updated,
        previous_version,
        latest_version,
        deps_updated: true,
        versions,
        skills_synced,
        daemon_stopped,
    })
}

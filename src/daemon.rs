use crate::models::{DaemonStatusOutput, Diagnostic};
use anyhow::{anyhow, Context, Result};
use directories::BaseDirs;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::ffi::OsStr;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use windows_sys::Win32::Foundation::CloseHandle;
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    CreateProcessW, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, PROCESS_INFORMATION,
    STARTF_USESHOWWINDOW, STARTUPINFOW,
};

const WORKER_SCRIPT: &str = include_str!("../assets/worker.py");

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct DaemonState {
    pub pid: u32,
    pub port: u16,
    pub token: String,
    pub ttl_s: f64,
    pub started_unix: u64,
    pub versions: Value,
}

#[derive(Deserialize, Debug)]
struct HealthResponse {
    ok: bool,
    pid: u32,
    uptime_s: f64,
    idle_s: f64,
    ttl_s: f64,
    cache_entries: usize,
    versions: Value,
}

pub struct WorkerCallResult {
    pub value: Value,
    pub daemon_warm: bool,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn app_data_dir() -> Result<PathBuf> {
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return Ok(PathBuf::from(local).join("ytfind"));
        }
    }
    let base = BaseDirs::new().ok_or_else(|| anyhow!("Cannot resolve local app data directory"))?;
    Ok(base.data_local_dir().join("ytfind"))
}

pub fn venv_dir() -> Result<PathBuf> {
    Ok(app_data_dir()?.join("worker-venv"))
}

pub fn worker_python_path() -> Result<PathBuf> {
    #[cfg(windows)]
    let rel = Path::new("Scripts").join("python.exe");
    #[cfg(not(windows))]
    let rel = Path::new("bin").join("python");
    Ok(venv_dir()?.join(rel))
}

pub fn worker_daemon_python_path() -> Result<PathBuf> {
    #[cfg(windows)]
    {
        let pythonw = venv_dir()?.join("Scripts").join("pythonw.exe");
        if pythonw.exists() {
            return Ok(pythonw);
        }
    }
    worker_python_path()
}

pub fn worker_script_path() -> Result<PathBuf> {
    Ok(app_data_dir()?.join("worker.py"))
}

pub fn state_file_path() -> Result<PathBuf> {
    Ok(app_data_dir()?.join("daemon.json"))
}

pub fn materialize_worker_script() -> Result<PathBuf> {
    let path = worker_script_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let needs_write = match fs::read_to_string(&path) {
        Ok(existing) => existing != WORKER_SCRIPT,
        Err(_) => true,
    };
    if needs_write {
        fs::write(&path, WORKER_SCRIPT)?;
    }
    Ok(path)
}

pub fn ensure_worker_venv() -> Result<PathBuf> {
    let py = worker_python_path()?;
    if py.exists() {
        return Ok(py);
    }
    let vdir = venv_dir()?;
    if let Some(parent) = vdir.parent() {
        fs::create_dir_all(parent)?;
    }
    let st1 = Command::new("uv")
        .args(["venv", &vdir.to_string_lossy()])
        .status()
        .context("Failed to execute 'uv venv'")?;
    if !st1.success() {
        return Err(anyhow!("'uv venv' exited with status {st1}"));
    }
    let st2 = Command::new("uv")
        .args([
            "pip",
            "install",
            "--python",
            &py.to_string_lossy(),
            "yt-dlp",
            "youtube-transcript-api",
        ])
        .status()
        .context("Failed to execute 'uv pip install'")?;
    if !st2.success() {
        return Err(anyhow!("'uv pip install' exited with status {st2}"));
    }
    Ok(py)
}

fn local_client(timeout_ms: u64) -> Client {
    Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .no_proxy()
        .build()
        .unwrap_or_else(|_| Client::new())
}

fn read_state() -> Option<DaemonState> {
    let path = state_file_path().ok()?;
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str::<DaemonState>(&raw).ok()
}

async fn ping_health(state: &DaemonState) -> Option<HealthResponse> {
    let client = local_client(350);
    let url = format!("http://127.0.0.1:{}/health", state.port);
    let resp = client
        .get(&url)
        .bearer_auth(&state.token)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<HealthResponse>().await.ok().filter(|h| h.ok)
}

#[cfg(windows)]
fn quote_win_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            out.push_str(&"\\".repeat(backslashes * 2 + 1));
            out.push('"');
            backslashes = 0;
        } else {
            if backslashes > 0 {
                out.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
            }
            out.push(ch);
        }
    }
    if backslashes > 0 {
        out.push_str(&"\\".repeat(backslashes * 2));
    }
    out.push('"');
    out
}

fn spawn_detached_worker(py: &Path, script: &Path, state_path: &Path, token: &str, ttl_s: u64) -> Result<()> {
    let args = [
        script.to_string_lossy().to_string(),
        "serve".to_string(),
        "--state".to_string(),
        state_path.to_string_lossy().to_string(),
        "--token".to_string(),
        token.to_string(),
        "--ttl".to_string(),
        ttl_s.to_string(),
    ];

    #[cfg(windows)]
    {
        let mut cmdline = quote_win_arg(&py.to_string_lossy());
        for a in &args {
            cmdline.push(' ');
            cmdline.push_str(&quote_win_arg(a));
        }
        let mut wide: Vec<u16> = OsStr::new(&cmdline)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        si.dwFlags = STARTF_USESHOWWINDOW;
        si.wShowWindow = 0;
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let flags = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP;
        let ok = unsafe {
            CreateProcessW(
                std::ptr::null(),
                wide.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                flags,
                std::ptr::null(),
                std::ptr::null(),
                &si,
                &mut pi,
            )
        };
        if ok == 0 {
            return Err(anyhow!(
                "CreateProcessW failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        unsafe {
            CloseHandle(pi.hThread);
            CloseHandle(pi.hProcess);
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        use std::os::unix::process::CommandExt;
        Command::new(py)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .context("Failed to spawn detached worker daemon")?;
        Ok(())
    }
}

pub async fn ensure_daemon(ttl_s: u64) -> Result<(DaemonState, bool)> {
    let script = materialize_worker_script()?;
    let _ = ensure_worker_venv()?;
    let py = worker_daemon_python_path()?;

    if let Some(existing) = read_state() {
        if ping_health(&existing).await.is_some() {
            return Ok((existing, true));
        }
    }

    let state_path = state_file_path()?;
    let _ = fs::remove_file(&state_path);
    let token = format!("{:032x}", rand::random::<u128>());
    spawn_detached_worker(&py, &script, &state_path, &token, ttl_s)?;

    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if let Some(st) = read_state() {
            if st.token == token && ping_health(&st).await.is_some() {
                return Ok((st, false));
            }
        }
        tokio::time::sleep(Duration::from_millis(45)).await;
    }

    Err(anyhow!("Timed out waiting for background worker daemon to become healthy"))
}

pub async fn daemon_status() -> DaemonStatusOutput {
    if let Some(st) = read_state() {
        if let Some(h) = ping_health(&st).await {
            return DaemonStatusOutput {
                running: true,
                pid: Some(h.pid),
                port: Some(st.port),
                uptime_s: Some(h.uptime_s),
                idle_s: Some(h.idle_s),
                ttl_s: Some(h.ttl_s),
                cache_entries: Some(h.cache_entries),
            };
        }
    }
    DaemonStatusOutput {
        running: false,
        pid: None,
        port: None,
        uptime_s: None,
        idle_s: None,
        ttl_s: None,
        cache_entries: None,
    }
}

pub async fn daemon_stop() -> bool {
    let Some(st) = read_state() else {
        return false;
    };
    let client = local_client(1000);
    let url = format!("http://127.0.0.1:{}/shutdown", st.port);
    let stopped = client
        .post(&url)
        .bearer_auth(&st.token)
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false);

    if let Ok(path) = state_file_path() {
        let _ = fs::remove_file(path);
    }
    stopped
}

async fn call_oneshot(action: &str, payload: &Value) -> Result<Value> {
    let script = materialize_worker_script()?;
    let py = ensure_worker_venv()?;
    let req_json = serde_json::json!({
        "action": action,
        "payload": payload,
    })
    .to_string();

    tokio::task::spawn_blocking(move || -> Result<Value> {
        let mut cmd = Command::new(&py);
        cmd.args([script.to_string_lossy().as_ref(), "oneshot"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn().context("Failed to spawn oneshot Python worker")?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(req_json.as_bytes())?;
        }
        let output = child.wait_with_output()?;
        if !output.status.success() {
            let err_s = String::from_utf8_lossy(&output.stderr);
            return Err(anyhow!("Worker oneshot failed: {}", err_s.trim()));
        }
        let val: Value = serde_json::from_slice(&output.stdout)
            .context("Invalid JSON returned from oneshot worker")?;
        Ok(val)
    })
    .await?
}

pub async fn call_worker(
    action: &str,
    payload: &Value,
    use_daemon: bool,
    ttl_s: u64,
) -> Result<WorkerCallResult> {
    let mut diagnostics = Vec::new();
    if use_daemon {
        match ensure_daemon(ttl_s).await {
            Ok((st, warm)) => {
                let client = local_client(45_000);
                let url = format!("http://127.0.0.1:{}/{}", st.port, action);
                match client
                    .post(&url)
                    .bearer_auth(&st.token)
                    .json(payload)
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {
                        let val: Value = resp
                            .json()
                            .await
                            .context("Invalid JSON returned from daemon worker")?;
                        return Ok(WorkerCallResult {
                            value: val,
                            daemon_warm: warm,
                            diagnostics,
                        });
                    }
                    Ok(resp) => {
                        diagnostics.push(Diagnostic::daemon_fallback(&format!(
                            "HTTP {}",
                            resp.status().as_u16()
                        )));
                    }
                    Err(e) => {
                        diagnostics.push(Diagnostic::daemon_fallback(&e.to_string()));
                    }
                }
            }
            Err(e) => {
                diagnostics.push(Diagnostic::daemon_fallback(&e.to_string()));
            }
        }
    }

    let val = call_oneshot(action, payload).await?;
    Ok(WorkerCallResult {
        value: val,
        daemon_warm: false,
        diagnostics,
    })
}

pub async fn probe_versions() -> Value {
    if let Some(st) = read_state() {
        if let Some(h) = ping_health(&st).await {
            return h.versions;
        }
    }
    let Ok(script) = materialize_worker_script() else {
        return Value::Null;
    };
    let Ok(py) = worker_python_path() else {
        return Value::Null;
    };
    if !py.exists() {
        return Value::Null;
    }
    tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new(&py);
        cmd.args([script.to_string_lossy().as_ref(), "versions"]);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| serde_json::from_slice::<Value>(&o.stdout).ok())
            .unwrap_or(Value::Null)
    })
    .await
    .unwrap_or(Value::Null)
}

pub async fn update_deps(ttl_s: u64) -> Result<(Value, bool)> {
    let was_running = daemon_status().await.running;
    if was_running {
        daemon_stop().await;
    }
    let py = ensure_worker_venv()?;
    let py_str = py.to_string_lossy().to_string();
    let status = tokio::task::spawn_blocking(move || {
        Command::new("uv")
            .args([
                "pip",
                "install",
                "--upgrade",
                "--python",
                &py_str,
                "yt-dlp",
                "youtube-transcript-api",
            ])
            .status()
    })
    .await??;

    if !status.success() {
        return Err(anyhow!("'uv pip install --upgrade' failed with status {status}"));
    }

    let restarted = if was_running {
        ensure_daemon(ttl_s).await.is_ok()
    } else {
        false
    };
    let versions = probe_versions().await;
    Ok((versions, restarted))
}

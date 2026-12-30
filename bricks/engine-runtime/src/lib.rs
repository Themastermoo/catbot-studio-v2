//! Dual-GPU ComfyUI & VoiceStudio Runtime Brick (`studio.runtime/v1`).
//!
//! Discovers existing local installs (such as `~/Toolbox/ComfyUI` for NVIDIA `:8188` and
//! `~/Toolbox/ComfyUI-AMD` for AMD `:8189`), supervises Studio-started loopback processes with
//! Linux OOM isolation (`oom_score_adj = 700`), persists per-job GPU routing, and enforces
//! idle auto-stop (`REQ-001..003`, `REQ-047`).

pub mod managed;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use managed::{
    COMFYUI_VERSION, InstallProgress, ManagedComfyConfig, ManagedInstaller,
    default_toolbox_models_dir, discover_managed_comfy_installs, managed_base_dir,
    managed_models_dir, managed_root, sync_managed_base_and_paths,
};

pub const CONTRACT: &str = "studio.runtime/v1";
pub const DEFAULT_IDLE_STOP_MINUTES: u64 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuBackend {
    Nvidia,
    Amd,
    Cpu,
    Auto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComfyInstall {
    pub id: String,
    pub name: String,
    pub root_dir: PathBuf,
    pub python_bin: PathBuf,
    pub main_py: PathBuf,
    pub backend: GpuBackend,
    pub default_port: u16,
    #[serde(default)]
    pub studio_owned: bool,
    #[serde(default)]
    pub base_dir: Option<PathBuf>,
    #[serde(default)]
    pub temp_dir: Option<PathBuf>,
    #[serde(default)]
    pub database_url: Option<String>,
    #[serde(default)]
    pub extra_model_paths: Option<PathBuf>,
    #[serde(default)]
    pub env_vars: Vec<(String, String)>,
    #[serde(default)]
    pub extra_args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeLaunchSpec {
    pub install_id: String,
    pub listen_host: String,
    pub port: u16,
    pub args: Vec<String>,
    pub oom_score_adj: i32,
    pub idle_stop_minutes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct JobRouting {
    /// Preferred install id (e.g. "comfyui-amd" or "comfyui") for image jobs.
    pub image_install: String,
    /// Preferred install id for video jobs.
    pub video_install: String,
    /// Preferred install id for audio / battle jobs.
    pub audio_install: String,
    /// Idle minutes before Studio stops ComfyUI instances it started itself (0 = never).
    pub idle_stop_minutes: u64,
}

impl Default for JobRouting {
    fn default() -> Self {
        Self {
            image_install: "studio-comfy-rocm".into(),
            video_install: "studio-comfy-rocm".into(),
            audio_install: "studio-comfy-cuda".into(),
            idle_stop_minutes: DEFAULT_IDLE_STOP_MINUTES,
        }
    }
}

/// A user-connected already-running loopback ComfyUI endpoint (`http://127.0.0.1:<port>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectedComfyEndpoint {
    pub id: String,
    pub name: String,
    pub url: String,
    pub backend: GpuBackend,
}

pub fn is_loopback_http_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    let Some(rest) = trimmed.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    host.starts_with("127.0.0.1:")
        || host == "127.0.0.1"
        || host.starts_with("localhost:")
        || host == "localhost"
        || host.starts_with("[::1]:")
        || host == "[::1]"
}

pub fn load_connected_endpoints(data_dir: &Path) -> Vec<ConnectedComfyEndpoint> {
    std::fs::read_to_string(data_dir.join("connected-comfyui.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_connected_endpoints(data_dir: &Path, list: &[ConnectedComfyEndpoint]) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec_pretty(list).map_err(|e| e.to_string())?;
    std::fs::write(data_dir.join("connected-comfyui.json"), bytes).map_err(|e| e.to_string())
}

pub fn upsert_connected_endpoint(
    data_dir: &Path,
    name: &str,
    url: &str,
    backend: GpuBackend,
) -> Result<ConnectedComfyEndpoint, String> {
    let clean_url = url.trim().trim_end_matches('/').to_string();
    if !is_loopback_http_url(&clean_url) {
        return Err("Only loopback http://127.0.0.1:<port> or http://localhost:<port> ComfyUI addresses are allowed.".into());
    }
    let clean_name = if name.trim().is_empty() {
        format!("Running ComfyUI ({})", clean_url.trim_start_matches("http://"))
    } else {
        name.trim().to_string()
    };
    let slug: String = clean_name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let id = format!("ext-{}", slug.trim_matches('-'));
    let entry = ConnectedComfyEndpoint {
        id: id.clone(),
        name: clean_name,
        url: clean_url.clone(),
        backend,
    };
    let mut all = load_connected_endpoints(data_dir);
    all.retain(|e| e.id != id && e.url != clean_url);
    all.push(entry.clone());
    save_connected_endpoints(data_dir, &all)?;
    Ok(entry)
}

pub fn remove_connected_endpoint(data_dir: &Path, id: &str) -> Result<bool, String> {
    let mut all = load_connected_endpoints(data_dir);
    let before = all.len();
    all.retain(|e| e.id != id);
    let changed = all.len() != before;
    if changed {
        save_connected_endpoints(data_dir, &all)?;
    }
    Ok(changed)
}

impl JobRouting {
    pub fn load(data_dir: &Path) -> Self {
        std::fs::read_to_string(data_dir.join("runtime-routing.json"))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(data_dir.join("runtime-routing.json"), bytes).map_err(|e| e.to_string())
    }
}

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("refusing non-loopback listen host '{0}'")]
    NonLoopbackHost(String),
    #[error("ComfyUI install at '{0}' is missing main.py or comfy/")]
    InvalidInstall(String),
    #[error("failed to start ComfyUI '{0}': {1}")]
    SpawnFailed(String, String),
}

fn find_venv_python(dir: &Path) -> PathBuf {
    for rel in [
        ".venv/bin/python",
        "venv/bin/python",
        ".venv/Scripts/python.exe",
        "venv/Scripts/python.exe",
    ] {
        let cand = dir.join(rel);
        if cand.is_file() {
            return cand;
        }
    }
    PathBuf::from("python3")
}

fn looks_like_comfy_dir(dir: &Path) -> bool {
    dir.join("main.py").is_file() && dir.join("comfy").is_dir()
}

fn classify_backend(dir_name: &str) -> (GpuBackend, u16) {
    let lower = dir_name.to_ascii_lowercase();
    if lower.contains("amd") || lower.contains("rocm") || lower.contains("vulkan") {
        (GpuBackend::Amd, 8189)
    } else {
        (GpuBackend::Nvidia, 8188)
    }
}

/// Scans `roots` (typically `$HOME/Toolbox` and `$HOME`) for folders whose name starts with
/// `ComfyUI` and contain `main.py` + `comfy/`.
pub fn discover_comfy_installs(roots: &[PathBuf]) -> Vec<ComfyInstall> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if !path.is_dir() || !name.to_ascii_lowercase().starts_with("comfyui") {
                continue;
            }
            if !looks_like_comfy_dir(&path) {
                continue;
            }
            let canon = path.canonicalize().unwrap_or(path);
            if !seen.insert(canon.clone()) {
                continue;
            }
            let (backend, default_port) = classify_backend(&name);
            let id = name.to_ascii_lowercase().replace(' ', "-");
            let env_vars = match backend {
                GpuBackend::Nvidia => vec![("CUDA_VISIBLE_DEVICES".into(), "0".into())],
                GpuBackend::Amd => vec![("HIP_VISIBLE_DEVICES".into(), "0".into())],
                _ => Vec::new(),
            };
            found.push(ComfyInstall {
                id,
                name,
                python_bin: find_venv_python(&canon),
                main_py: canon.join("main.py"),
                root_dir: canon,
                backend,
                default_port,
                studio_owned: false,
                base_dir: None,
                temp_dir: None,
                database_url: None,
                extra_model_paths: None,
                env_vars,
                extra_args: Vec::new(),
            });
        }
    }
    found.sort_by_key(|i| i.default_port);
    found
}

/// Discovers Studio's own managed ComfyUI builds first, followed by external ComfyUI installs.
pub fn discover_all_comfy_installs(data_dir: &Path, external_roots: &[PathBuf]) -> Vec<ComfyInstall> {
    let mut out = discover_managed_comfy_installs(data_dir);
    out.extend(discover_comfy_installs(external_roots));
    out
}

/// Builds a loopback-only launch specification with high `oom_score_adj` so Linux kills ComfyUI
/// first under memory pressure instead of Catbot V2.
pub fn build_launch_spec(
    install: &ComfyInstall,
    port: u16,
    idle_stop_minutes: u64,
) -> Result<RuntimeLaunchSpec, RuntimeError> {
    if !looks_like_comfy_dir(&install.root_dir) {
        return Err(RuntimeError::InvalidInstall(
            install.root_dir.display().to_string(),
        ));
    }
    let mut args = vec![
        install.main_py.to_string_lossy().to_string(),
        "--listen".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string(),
        "--disable-auto-launch".into(),
        "--disable-pinned-memory".into(),
    ];
    if let Some(ref base) = install.base_dir {
        args.push("--base-directory".into());
        args.push(base.to_string_lossy().to_string());
    }
    if let Some(ref temp) = install.temp_dir {
        args.push("--temp-directory".into());
        args.push(temp.to_string_lossy().to_string());
    }
    if let Some(ref db) = install.database_url {
        args.push("--database-url".into());
        args.push(db.clone());
    }
    if let Some(ref yaml) = install.extra_model_paths
        && yaml.is_file()
    {
        args.push("--extra-model-paths-config".into());
        args.push(yaml.to_string_lossy().to_string());
    }
    args.extend(install.extra_args.iter().cloned());
    Ok(RuntimeLaunchSpec {
        install_id: install.id.clone(),
        listen_host: "127.0.0.1".into(),
        port,
        args,
        oom_score_adj: 700,
        idle_stop_minutes,
    })
}

struct ManagedProc {
    child: Child,
    port: u16,
    last_used: Instant,
}

/// Supervises only ComfyUI processes that Studio itself launched (never kills user-started copies).
pub struct RuntimeSupervisor {
    procs: Mutex<HashMap<String, ManagedProc>>,
}

impl Default for RuntimeSupervisor {
    fn default() -> Self {
        Self {
            procs: Mutex::new(HashMap::new()),
        }
    }
}

impl RuntimeSupervisor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_managed_running(&self, install_id: &str) -> bool {
        let mut procs = self.procs.lock().unwrap();
        if let Some(entry) = procs.get_mut(install_id) {
            if matches!(entry.child.try_wait(), Ok(None)) {
                return true;
            }
            procs.remove(install_id);
        }
        false
    }

    pub fn touch(&self, install_id: &str) {
        if let Some(entry) = self.procs.lock().unwrap().get_mut(install_id) {
            entry.last_used = Instant::now();
        }
    }

    pub fn start(&self, install: &ComfyInstall, idle_stop_minutes: u64) -> Result<u16, RuntimeError> {
        let spec = build_launch_spec(install, install.default_port, idle_stop_minutes)?;
        let mut procs = self.procs.lock().unwrap();
        if let Some(entry) = procs.get_mut(&install.id)
            && matches!(entry.child.try_wait(), Ok(None))
        {
            entry.last_used = Instant::now();
            return Ok(entry.port);
        }
        if let Some(ref temp) = install.temp_dir {
            let _ = std::fs::create_dir_all(temp);
        }
        let mut cmd = Command::new(&install.python_bin);
        cmd.args(&spec.args)
            .current_dir(&install.root_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (k, v) in &install.env_vars {
            cmd.env(k, v);
        }
        let child = cmd
            .spawn()
            .map_err(|e| RuntimeError::SpawnFailed(install.id.clone(), e.to_string()))?;

        // Raise Linux OOM score so memory pressure terminates ComfyUI before Catbot V2 (REQ-047).
        #[cfg(target_os = "linux")]
        {
            let oom_path = format!("/proc/{}/oom_score_adj", child.id());
            let _ = std::fs::write(oom_path, spec.oom_score_adj.to_string());
        }

        let port = spec.port;
        procs.insert(
            install.id.clone(),
            ManagedProc {
                child,
                port,
                last_used: Instant::now(),
            },
        );
        Ok(port)
    }

    pub fn stop(&self, install_id: &str) -> bool {
        if let Some(mut entry) = self.procs.lock().unwrap().remove(install_id) {
            let _ = entry.child.kill();
            let _ = entry.child.wait();
            return true;
        }
        false
    }

    pub fn stop_idle(&self, idle_minutes: u64) -> Vec<String> {
        if idle_minutes == 0 {
            return Vec::new();
        }
        let limit = Duration::from_secs(idle_minutes * 60);
        let mut stopped = Vec::new();
        let mut procs = self.procs.lock().unwrap();
        let expired: Vec<String> = procs
            .iter()
            .filter(|(_, p)| p.last_used.elapsed() >= limit)
            .map(|(k, _)| k.clone())
            .collect();
        for id in expired {
            if let Some(mut entry) = procs.remove(&id) {
                let _ = entry.child.kill();
                let _ = entry.child.wait();
                stopped.push(id);
            }
        }
        stopped
    }

    pub fn stop_all(&self) {
        let mut procs = self.procs.lock().unwrap();
        for (_, mut entry) in procs.drain() {
            let _ = entry.child.kill();
            let _ = entry.child.wait();
        }
    }
}

impl Drop for RuntimeSupervisor {
    fn drop(&mut self) {
        self.stop_all();
    }
}

/// Resolves the ComfyUI loopback URL for a job kind (`image` / `video` / `audio`), checking
/// connected custom endpoints, Studio-owned managed installs, and external installs.
pub fn resolve_comfy_url_for_job_with_connected(
    installs: &[ComfyInstall],
    connected: &[ConnectedComfyEndpoint],
    routing: &JobRouting,
    job_kind: &str,
    fallback: &str,
) -> String {
    let want = match job_kind {
        "video" => &routing.video_install,
        "audio" => &routing.audio_install,
        _ => &routing.image_install,
    };
    if let Some(ep) = connected.iter().find(|e| e.id.eq_ignore_ascii_case(want)) {
        return ep.url.clone();
    }
    if let Some(found) = installs.iter().find(|i| i.id.eq_ignore_ascii_case(want)) {
        return format!("http://127.0.0.1:{}", found.default_port);
    }
    // Fall back to matching backend when default studio-comfy-* isn't installed yet.
    if want.contains("rocm") || want.contains("amd") {
        if let Some(amd) = installs.iter().find(|i| i.backend == GpuBackend::Amd) {
            return format!("http://127.0.0.1:{}", amd.default_port);
        }
    } else if (want.contains("cuda") || want.contains("nvidia"))
        && let Some(nv) = installs.iter().find(|i| i.backend == GpuBackend::Nvidia)
    {
        return format!("http://127.0.0.1:{}", nv.default_port);
    }
    if let Some(first) = installs.first() {
        return format!("http://127.0.0.1:{}", first.default_port);
    }
    if let Some(ep) = connected.first() {
        return ep.url.clone();
    }
    fallback.to_string()
}

pub fn resolve_comfy_url_for_job(
    installs: &[ComfyInstall],
    routing: &JobRouting,
    job_kind: &str,
    fallback: &str,
) -> String {
    resolve_comfy_url_for_job_with_connected(installs, &[], routing, job_kind, fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_nvidia_and_amd_comfyui_installs_and_routes_jobs() {
        let dir = std::env::temp_dir().join(format!("studio-rt-{}", std::process::id()));
        let nv = dir.join("ComfyUI");
        let amd = dir.join("ComfyUI-AMD");
        std::fs::create_dir_all(nv.join("comfy")).unwrap();
        std::fs::create_dir_all(amd.join("comfy")).unwrap();
        std::fs::write(nv.join("main.py"), "# comfy").unwrap();
        std::fs::write(amd.join("main.py"), "# comfy amd").unwrap();

        let installs = discover_comfy_installs(std::slice::from_ref(&dir));
        assert_eq!(installs.len(), 2);
        assert_eq!(installs[0].backend, GpuBackend::Nvidia);
        assert_eq!(installs[0].default_port, 8188);
        assert_eq!(installs[1].backend, GpuBackend::Amd);
        assert_eq!(installs[1].default_port, 8189);

        let routing = JobRouting::default();
        assert_eq!(
            resolve_comfy_url_for_job(&installs, &routing, "image", "http://127.0.0.1:8188"),
            "http://127.0.0.1:8189"
        );
        assert_eq!(
            resolve_comfy_url_for_job(&installs, &routing, "audio", "http://127.0.0.1:8188"),
            "http://127.0.0.1:8188"
        );

        let spec = build_launch_spec(&installs[1], 8189, DEFAULT_IDLE_STOP_MINUTES).unwrap();
        assert_eq!(spec.listen_host, "127.0.0.1");
        assert!(spec.oom_score_adj >= 500);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! Dual-GPU ComfyUI & VoiceStudio Runtime Brick (`studio.runtime/v1`).
//!
//! Discovers existing local installs (such as `~/Toolbox/ComfyUI` for NVIDIA and
//! `~/Toolbox/ComfyUI-AMD` for AMD), maps each install to its GPU backend and loopback port,
//! enforces 127.0.0.1-only launches, and prepares OOM-isolated process specs (`REQ-001..003`, `REQ-047`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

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

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("refusing non-loopback listen host '{0}'")]
    NonLoopbackHost(String),
    #[error("ComfyUI install at '{0}' is missing main.py or comfy/")]
    InvalidInstall(String),
}

fn find_venv_python(dir: &Path) -> PathBuf {
    for rel in [".venv/bin/python", "venv/bin/python", ".venv/Scripts/python.exe", "venv/Scripts/python.exe"] {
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

/// Scans `roots` (typically `$HOME` and `$HOME/Toolbox`) for folders whose name starts with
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
            found.push(ComfyInstall {
                id,
                name,
                python_bin: find_venv_python(&canon),
                main_py: canon.join("main.py"),
                root_dir: canon,
                backend,
                default_port,
            });
        }
    }
    found.sort_by_key(|i| i.default_port);
    found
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
    Ok(RuntimeLaunchSpec {
        install_id: install.id.clone(),
        listen_host: "127.0.0.1".into(),
        port,
        args: vec![
            install.main_py.to_string_lossy().to_string(),
            "--listen".into(),
            "127.0.0.1".into(),
            "--port".into(),
            port.to_string(),
            "--disable-auto-launch".into(),
            "--disable-pinned-memory".into(),
        ],
        oom_score_adj: 700,
        idle_stop_minutes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_nvidia_and_amd_comfyui_installs_and_builds_loopback_spec() {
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

        let spec = build_launch_spec(&installs[1], 8189, DEFAULT_IDLE_STOP_MINUTES).unwrap();
        assert_eq!(spec.listen_host, "127.0.0.1");
        assert!(spec.oom_score_adj >= 500);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

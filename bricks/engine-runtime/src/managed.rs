//! Studio-Owned Managed ComfyUI Installer & Layout (`studio.runtime/v1`).
//!
//! Mirrors Catbot Studio V1's managed ComfyUI architecture inside Studio V2's data directory:
//! - `<data_dir>/managed-comfyui/app-v0.48.2/` — shared ComfyUI source (GPL-3.0, unchanged)
//! - `<data_dir>/managed-comfyui/venv-{cuda,rocm,cpu}/` — per-GPU Python 3.12 environments via `uv`
//! - `<data_dir>/managed-comfyui/base/` — shared models, custom_nodes, input, output, user folders
//! - `<data_dir>/managed-comfyui/databases/` & `temp-<slug>/` — per-card isolated DB & temp dirs
//! - Optional `extra_model_paths.yaml` linker to share existing `~/Toolbox/ComfyUI/models` with
//!   zero disk duplication.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::{ComfyInstall, GpuBackend, JobRouting, RuntimeSupervisor};

pub const COMFYUI_VERSION: &str = "v0.48.2";
pub const COMFYUI_REPO_URL: &str = "https://github.com/comfyanonymous/ComfyUI.git";

pub const MANAGED_MODEL_SUBDIRS: &[&str] = &[
    "checkpoints",
    "diffusion_models",
    "unet",
    "loras",
    "vae",
    "text_encoders",
    "clip",
    "controlnet",
    "upscale_models",
    "audio_encoders",
    "embeddings",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ManagedComfyConfig {
    /// When true and `~/Toolbox/ComfyUI/models` exists, generates `extra_model_paths.yaml` so
    /// Studio's own ComfyUI also sees existing local models without duplicating disk space.
    pub share_toolbox_models: bool,
    /// Managed install ids to auto-start when `studio-engine` launches.
    pub auto_start_ids: Vec<String>,
}

impl Default for ManagedComfyConfig {
    fn default() -> Self {
        Self {
            share_toolbox_models: true,
            auto_start_ids: Vec::new(),
        }
    }
}

impl ManagedComfyConfig {
    pub fn load(data_dir: &Path) -> Self {
        std::fs::read_to_string(managed_root(data_dir).join("config.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        let root = managed_root(data_dir);
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(root.join("config.json"), bytes).map_err(|e| e.to_string())
    }
}

pub fn managed_root(data_dir: &Path) -> PathBuf {
    data_dir.join("managed-comfyui")
}

pub fn managed_app_dir(data_dir: &Path) -> PathBuf {
    managed_root(data_dir).join(format!("app-{COMFYUI_VERSION}"))
}

pub fn managed_base_dir(data_dir: &Path) -> PathBuf {
    managed_root(data_dir).join("base")
}

pub fn managed_models_dir(data_dir: &Path) -> PathBuf {
    managed_base_dir(data_dir).join("models")
}

pub fn backend_slug(backend: GpuBackend) -> &'static str {
    match backend {
        GpuBackend::Nvidia => "cuda",
        GpuBackend::Amd => "rocm",
        GpuBackend::Cpu | GpuBackend::Auto => "cpu",
    }
}

pub fn backend_port(backend: GpuBackend) -> u16 {
    match backend {
        GpuBackend::Nvidia => 3921,
        GpuBackend::Amd => 3925,
        GpuBackend::Cpu | GpuBackend::Auto => 3920,
    }
}

pub fn backend_install_id(backend: GpuBackend) -> String {
    format!("studio-comfy-{}", backend_slug(backend))
}

pub fn backend_venv_dir(data_dir: &Path, backend: GpuBackend) -> PathBuf {
    managed_root(data_dir).join(format!("venv-{}", backend_slug(backend)))
}

fn venv_python(venv_dir: &Path) -> PathBuf {
    let unix = venv_dir.join("bin/python");
    if unix.is_file() {
        return unix;
    }
    venv_dir.join("Scripts/python.exe")
}

pub fn default_toolbox_models_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let cand = home.join("Toolbox/ComfyUI/models");
    if cand.is_dir() { Some(cand) } else { None }
}

/// Ensures Studio's shared `base/` library and optional `extra_model_paths.yaml` exist.
pub fn sync_managed_base_and_paths(data_dir: &Path, share_toolbox: bool) -> Result<Option<PathBuf>, String> {
    let root = managed_root(data_dir);
    let base = managed_base_dir(data_dir);
    for dir in ["models", "custom_nodes", "input", "output", "user"] {
        std::fs::create_dir_all(base.join(dir)).map_err(|e| e.to_string())?;
    }
    for sub in MANAGED_MODEL_SUBDIRS {
        std::fs::create_dir_all(base.join("models").join(sub)).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(root.join("databases")).map_err(|e| e.to_string())?;

    let yaml_path = root.join("extra_model_paths.yaml");
    if share_toolbox
        && let Some(tb_models) = default_toolbox_models_dir()
    {
        let base_str = tb_models.display();
        let yaml = format!(
            "toolbox_shared:\n\
             \x20\x20base_path: \"{base_str}\"\n\
             \x20\x20checkpoints: checkpoints/\n\
             \x20\x20diffusion_models: diffusion_models/\n\
             \x20\x20unet: unet/\n\
             \x20\x20loras: loras/\n\
             \x20\x20vae: vae/\n\
             \x20\x20text_encoders: text_encoders/\n\
             \x20\x20clip: clip/\n\
             \x20\x20controlnet: controlnet/\n\
             \x20\x20upscale_models: upscale_models/\n\
             \x20\x20audio_encoders: audio_encoders/\n\
             \x20\x20embeddings: embeddings/\n"
        );
        std::fs::write(&yaml_path, yaml).map_err(|e| e.to_string())?;
        return Ok(Some(yaml_path));
    }
    let _ = std::fs::remove_file(&yaml_path);
    Ok(None)
}

/// Discovers any Studio-owned managed ComfyUI builds already installed in `<data_dir>/managed-comfyui`.
pub fn discover_managed_comfy_installs(data_dir: &Path) -> Vec<ComfyInstall> {
    let app_dir = managed_app_dir(data_dir);
    if !app_dir.join("main.py").is_file() || !app_dir.join("comfy").is_dir() {
        return Vec::new();
    }
    let cfg = ManagedComfyConfig::load(data_dir);
    let extra_paths = sync_managed_base_and_paths(data_dir, cfg.share_toolbox_models)
        .ok()
        .flatten();
    let root = managed_root(data_dir);
    let base = managed_base_dir(data_dir);
    let mut out = Vec::new();

    for backend in [GpuBackend::Nvidia, GpuBackend::Amd, GpuBackend::Cpu] {
        let slug = backend_slug(backend);
        let venv = backend_venv_dir(data_dir, backend);
        let py = venv_python(&venv);
        if !py.is_file() {
            continue;
        }
        let db_path = root.join("databases").join(format!("comfyui-{slug}.db"));
        let temp_dir = root.join(format!("temp-{slug}"));
        let env_vars = match backend {
            GpuBackend::Nvidia => vec![("CUDA_VISIBLE_DEVICES".into(), "0".into())],
            GpuBackend::Amd => vec![("HIP_VISIBLE_DEVICES".into(), "0".into())],
            GpuBackend::Cpu | GpuBackend::Auto => Vec::new(),
        };
        let extra_args = if backend == GpuBackend::Cpu {
            vec!["--cpu".into()]
        } else {
            Vec::new()
        };
        let label = match backend {
            GpuBackend::Nvidia => "Studio ComfyUI (NVIDIA CUDA)",
            GpuBackend::Amd => "Studio ComfyUI (AMD ROCm)",
            GpuBackend::Cpu | GpuBackend::Auto => "Studio ComfyUI (CPU)",
        };
        out.push(ComfyInstall {
            id: backend_install_id(backend),
            name: label.into(),
            root_dir: app_dir.clone(),
            python_bin: py,
            main_py: app_dir.join("main.py"),
            backend,
            default_port: backend_port(backend),
            studio_owned: true,
            base_dir: Some(base.clone()),
            temp_dir: Some(temp_dir),
            database_url: Some(format!("sqlite:///{}", db_path.display())),
            extra_model_paths: extra_paths.clone(),
            env_vars,
            extra_args,
        });
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallProgress {
    pub state: String, // "idle" | "running" | "done" | "failed"
    pub backend: String,
    pub step: u8,
    pub total_steps: u8,
    pub step_label: String,
    pub error: Option<String>,
    pub log: Vec<String>,
}

impl Default for InstallProgress {
    fn default() -> Self {
        Self {
            state: "idle".into(),
            backend: String::new(),
            step: 0,
            total_steps: 6,
            step_label: "Ready to install Studio's own ComfyUI".into(),
            error: None,
            log: Vec::new(),
        }
    }
}

pub struct ManagedInstaller {
    progress: Mutex<InstallProgress>,
    log_ring: Mutex<VecDeque<String>>,
}

impl Default for ManagedInstaller {
    fn default() -> Self {
        Self {
            progress: Mutex::new(InstallProgress::default()),
            log_ring: Mutex::new(VecDeque::with_capacity(80)),
        }
    }
}

impl ManagedInstaller {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> InstallProgress {
        let mut p = self.progress.lock().unwrap().clone();
        p.log = self.log_ring.lock().unwrap().iter().cloned().collect();
        p
    }

    fn set_step(&self, step: u8, label: &str) {
        let mut p = self.progress.lock().unwrap();
        p.step = step;
        p.step_label = label.to_string();
        drop(p);
        self.push_log(format!("[{step}/6] {label}"));
    }

    fn push_log(&self, line: impl Into<String>) {
        let s = line.into();
        if s.trim().is_empty() {
            return;
        }
        let mut ring = self.log_ring.lock().unwrap();
        if ring.len() >= 80 {
            ring.pop_front();
        }
        ring.push_back(s);
    }

    fn run_logged(&self, cmd: &mut Command) -> Result<(), String> {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("failed to spawn command: {e}"))?;
        let out = child.stdout.take();
        let err = child.stderr.take();
        let t_out = out.map(|pipe| {
            std::thread::spawn(move || {
                let mut lines = Vec::new();
                for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                    lines.push(line);
                }
                lines
            })
        });
        let t_err = err.map(|pipe| {
            std::thread::spawn(move || {
                let mut lines = Vec::new();
                for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                    lines.push(line);
                }
                lines
            })
        });
        let status = child.wait().map_err(|e| e.to_string())?;
        if let Some(h) = t_out
            && let Ok(lines) = h.join()
        {
            for l in lines.into_iter().rev().take(15).collect::<Vec<_>>().into_iter().rev() {
                self.push_log(l);
            }
        }
        if let Some(h) = t_err
            && let Ok(lines) = h.join()
        {
            for l in lines.into_iter().rev().take(15).collect::<Vec<_>>().into_iter().rev() {
                self.push_log(l);
            }
        }
        if !status.success() {
            return Err(format!("command exited with status {status}"));
        }
        Ok(())
    }

    /// Starts installing Studio's own managed ComfyUI (`v0.48.2`) for `backend` in a background thread.
    pub fn start_install(
        self: &Arc<Self>,
        data_dir: PathBuf,
        backend: GpuBackend,
        share_toolbox_models: bool,
        supervisor: Arc<RuntimeSupervisor>,
    ) -> Result<(), String> {
        {
            let mut p = self.progress.lock().unwrap();
            if p.state == "running" {
                return Err("An installation is already in progress.".into());
            }
            *p = InstallProgress {
                state: "running".into(),
                backend: backend_slug(backend).into(),
                step: 1,
                total_steps: 6,
                step_label: "Finding uv package manager".into(),
                error: None,
                log: Vec::new(),
            };
        }
        self.log_ring.lock().unwrap().clear();

        let me = Arc::clone(self);
        std::thread::spawn(move || {
            let res = me.do_install(&data_dir, backend, share_toolbox_models, &supervisor);
            let mut p = me.progress.lock().unwrap();
            match res {
                Ok(()) => {
                    p.state = "done".into();
                    p.step = 6;
                    p.step_label = format!("Studio ComfyUI ({}) installed and running!", backend_slug(backend).to_uppercase());
                }
                Err(e) => {
                    p.state = "failed".into();
                    p.error = Some(e.clone());
                    p.step_label = format!("Install failed: {e}");
                }
            }
        });
        Ok(())
    }

    fn do_install(
        &self,
        data_dir: &Path,
        backend: GpuBackend,
        share_toolbox_models: bool,
        supervisor: &RuntimeSupervisor,
    ) -> Result<(), String> {
        let slug = backend_slug(backend);
        self.set_step(1, "Checking uv & git tools");
        let uv_bin = find_uv_binary()?;
        self.push_log(format!("Using uv at {}", uv_bin.display()));

        let root = managed_root(data_dir);
        let app_dir = managed_app_dir(data_dir);
        let venv_dir = backend_venv_dir(data_dir, backend);
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        sync_managed_base_and_paths(data_dir, share_toolbox_models)?;

        // Step 2: Clone ComfyUI v0.48.2 once (shared across all GPU builds).
        self.set_step(2, &format!("Downloading ComfyUI {COMFYUI_VERSION}"));
        if !app_dir.join("main.py").is_file() {
            let _ = std::fs::remove_dir_all(&app_dir);
            let mut git = Command::new("git");
            git.args([
                "clone",
                "--depth",
                "1",
                "--branch",
                COMFYUI_VERSION,
                COMFYUI_REPO_URL,
            ])
            .arg(&app_dir);
            self.run_logged(&mut git).map_err(|e| format!("git clone ComfyUI failed: {e}"))?;
        } else {
            self.push_log(format!("ComfyUI {COMFYUI_VERSION} already present at {}", app_dir.display()));
        }

        // Step 3: Create per-GPU venv and install PyTorch from the official GPU wheel index.
        self.set_step(3, &format!("Installing Python 3.12 + PyTorch ({})", slug.to_uppercase()));
        if !venv_python(&venv_dir).is_file() {
            let mut mk = Command::new(&uv_bin);
            mk.args(["venv", "--python", "3.12"]).arg(&venv_dir);
            self.run_logged(&mut mk).map_err(|e| format!("uv venv failed: {e}"))?;
        }
        let py = venv_python(&venv_dir);
        let torch_indexes: &[&str] = match backend {
            GpuBackend::Nvidia => &[
                "https://download.pytorch.org/whl/cu126",
                "https://download.pytorch.org/whl/cu124",
            ],
            GpuBackend::Amd => &[
                "https://download.pytorch.org/whl/rocm6.3",
                "https://download.pytorch.org/whl/rocm6.2",
            ],
            GpuBackend::Cpu | GpuBackend::Auto => &["https://download.pytorch.org/whl/cpu"],
        };
        let mut torch_ok = false;
        let mut last_err = String::new();
        for idx in torch_indexes {
            self.push_log(format!("Installing PyTorch from {idx}…"));
            let mut pip = Command::new(&uv_bin);
            pip.args([
                "pip",
                "install",
                "--python",
                &py.to_string_lossy(),
                "torch",
                "torchvision",
                "torchaudio",
                "--index-url",
                idx,
            ]);
            match self.run_logged(&mut pip) {
                Ok(()) => {
                    torch_ok = true;
                    break;
                }
                Err(e) => {
                    last_err = e;
                    self.push_log(format!("Index {idx} failed, trying fallback…"));
                }
            }
        }
        if !torch_ok {
            return Err(format!("PyTorch install failed: {last_err}"));
        }

        // Step 4: Install ComfyUI requirements.
        self.set_step(4, "Installing ComfyUI Python packages");
        let reqs = app_dir.join("requirements.txt");
        let mut req_cmd = Command::new(&uv_bin);
        req_cmd.args([
            "pip",
            "install",
            "--python",
            &py.to_string_lossy(),
            "-r",
            &reqs.to_string_lossy(),
        ]);
        self.run_logged(&mut req_cmd).map_err(|e| format!("requirements.txt install failed: {e}"))?;

        // Step 5: Verify PyTorch + GPU visibility.
        self.set_step(5, "Verifying GPU acceleration");
        let mut verify = Command::new(&py);
        verify.args([
            "-c",
            "import torch; print('torch', torch.__version__, 'cuda_avail=', torch.cuda.is_available(), 'dev=', torch.cuda.get_device_name(0) if torch.cuda.is_available() else 'cpu')",
        ]);
        match backend {
            GpuBackend::Nvidia => { verify.env("CUDA_VISIBLE_DEVICES", "0"); }
            GpuBackend::Amd => { verify.env("HIP_VISIBLE_DEVICES", "0"); }
            _ => {}
        }
        let _ = self.run_logged(&mut verify);

        // Step 6: Save auto-start config, point JobRouting at Studio's own ComfyUI, and start it!
        self.set_step(6, "Starting Studio's own ComfyUI");
        let mut cfg = ManagedComfyConfig::load(data_dir);
        cfg.share_toolbox_models = share_toolbox_models;
        let id = backend_install_id(backend);
        if !cfg.auto_start_ids.contains(&id) {
            cfg.auto_start_ids.push(id.clone());
        }
        cfg.save(data_dir)?;

        let mut routing = JobRouting::load(data_dir);
        match backend {
            GpuBackend::Amd => {
                routing.image_install = id.clone();
                routing.video_install = id.clone();
            }
            GpuBackend::Nvidia => {
                routing.audio_install = id.clone();
                if routing.image_install == "comfyui-amd" || routing.image_install.is_empty() {
                    routing.image_install = id.clone();
                }
            }
            _ => {}
        }
        let _ = routing.save(data_dir);

        let installs = discover_managed_comfy_installs(data_dir);
        if let Some(inst) = installs.into_iter().find(|i| i.id == id) {
            let port = supervisor
                .start(&inst, routing.idle_stop_minutes)
                .map_err(|e| e.to_string())?;
            self.push_log(format!("Studio ComfyUI ({}) listening on 127.0.0.1:{port}", slug.to_uppercase()));
        }
        Ok(())
    }
}

fn find_uv_binary() -> Result<PathBuf, String> {
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for cand in [
            home.join(".local/bin/uv"),
            home.join(".cargo/bin/uv"),
            home.join(".local/share/catbot/expansions/studio/data/tools/uv"),
        ] {
            if cand.is_file() {
                return Ok(cand);
            }
        }
    }
    if Command::new("uv").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok() {
        return Ok(PathBuf::from("uv"));
    }
    Err("`uv` not found (expected in ~/.local/bin/uv or PATH). Install uv first via `curl -LsSf https://astral.sh/uv/install.sh | sh`.".into())
}

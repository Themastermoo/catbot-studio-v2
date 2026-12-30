//! Model Vault Brick (`studio.models/v1`).
//!
//! Scans local ComfyUI model directories (`checkpoints`, `loras`, `vae`, `controlnet`, `clip`),
//! scans `~/Downloads/*.safetensors` for safe copy-import (never overwriting existing files),
//! evaluates deterministic VRAM fit against available GPU memory, checks free disk space, and
//! parses/filters Hugging Face model targets (`REQ-010..015`, `REQ-033..040`).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

pub const CONTRACT: &str = "studio.models/v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    Checkpoint,
    DiffusionModel,
    Lora,
    Vae,
    TextEncoder,
    ControlNet,
    Clip,
    Upscaler,
    AudioEncoder,
    Embedding,
    Other,
}

impl ModelKind {
    pub fn subdir(self) -> &'static str {
        match self {
            ModelKind::Checkpoint | ModelKind::Other => "checkpoints",
            ModelKind::DiffusionModel => "diffusion_models",
            ModelKind::Lora => "loras",
            ModelKind::Vae => "vae",
            ModelKind::TextEncoder => "text_encoders",
            ModelKind::ControlNet => "controlnet",
            ModelKind::Clip => "clip",
            ModelKind::Upscaler => "upscale_models",
            ModelKind::AudioEncoder => "audio_encoders",
            ModelKind::Embedding => "embeddings",
        }
    }

    pub fn from_hint(raw: &str) -> Self {
        let l = raw.to_ascii_lowercase();
        if l.contains("lora") {
            ModelKind::Lora
        } else if l.contains("vae") {
            ModelKind::Vae
        } else if l.contains("control") || l.contains("canny") || l.contains("depth") {
            ModelKind::ControlNet
        } else if l.contains("upscale") || l.contains("esrgan") {
            ModelKind::Upscaler
        } else if l.contains("clip") || l.contains("t5xxl") || l.contains("umt5") || l.contains("qwen") {
            ModelKind::TextEncoder
        } else if l.contains("flux") || l.contains("krea") || l.contains("acestep") || l.contains("unet") || l.contains("wan") {
            ModelKind::DiffusionModel
        } else {
            ModelKind::Checkpoint
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VramFit {
    FitsComfortably,
    TightFit,
    NeedsOffload,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalModelFile {
    pub name: String,
    pub kind: ModelKind,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub fit_16gb: VramFit,
    pub fit_8gb: VramFit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadCandidate {
    pub file_name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub guessed_kind: ModelKind,
    pub fit_16gb: VramFit,
    pub fit_8gb: VramFit,
}

pub fn estimate_vram_fit(file_size_bytes: u64, gpu_vram_mib: u64) -> VramFit {
    let model_mib = file_size_bytes / (1024 * 1024);
    let working_mib = model_mib.saturating_mul(125) / 100;
    if working_mib.saturating_mul(100) <= gpu_vram_mib.saturating_mul(80) {
        VramFit::FitsComfortably
    } else if working_mib <= gpu_vram_mib {
        VramFit::TightFit
    } else {
        VramFit::NeedsOffload
    }
}

fn collect_model_files(base: &Path, dir: &Path, kind: ModelKind, depth: u8, out: &mut Vec<LocalModelFile>) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_model_files(base, &p, kind, depth + 1, out);
            continue;
        }
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "safetensors" | "ckpt" | "gguf" | "pt" | "pth") {
            continue;
        }
        let size_bytes = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        let rel = p
            .strip_prefix(base)
            .ok()
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| entry.file_name().to_string_lossy().to_string());
        out.push(LocalModelFile {
            name: rel,
            kind,
            path: p,
            size_bytes,
            fit_16gb: estimate_vram_fit(size_bytes, 16_384),
            fit_8gb: estimate_vram_fit(size_bytes, 8_192),
        });
    }
}

/// Scans a ComfyUI `models/` directory across all standard model folders.
pub fn scan_models_dir(models_dir: &Path) -> Vec<LocalModelFile> {
    let subdirs = [
        ("checkpoints", ModelKind::Checkpoint),
        ("diffusion_models", ModelKind::DiffusionModel),
        ("unet", ModelKind::DiffusionModel),
        ("loras", ModelKind::Lora),
        ("vae", ModelKind::Vae),
        ("text_encoders", ModelKind::TextEncoder),
        ("clip", ModelKind::Clip),
        ("controlnet", ModelKind::ControlNet),
        ("upscale_models", ModelKind::Upscaler),
        ("audio_encoders", ModelKind::AudioEncoder),
        ("embeddings", ModelKind::Embedding),
    ];
    let mut out = Vec::new();
    for (sub, kind) in subdirs {
        let dir = models_dir.join(sub);
        if dir.is_dir() {
            collect_model_files(&dir, &dir, kind, 0, &mut out);
        }
    }
    out.sort_by_key(|m| m.name.to_lowercase());
    out
}

/// Scans `<comfy_root>/models/<subdir>` for `.safetensors`, `.ckpt`, `.gguf`, `.pt`, and `.pth` files.
pub fn scan_comfy_models(comfy_root: &Path) -> Vec<LocalModelFile> {
    scan_models_dir(&comfy_root.join("models"))
}

/// Lists `.safetensors` files in `downloads_dir` for one-click safe import (`REQ-035`).
pub fn scan_downloads_safetensors(downloads_dir: &Path) -> Vec<DownloadCandidate> {
    let Ok(entries) = std::fs::read_dir(downloads_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.to_ascii_lowercase().ends_with(".safetensors") {
            continue;
        }
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        out.push(DownloadCandidate {
            guessed_kind: ModelKind::from_hint(&name),
            file_name: name,
            path: p,
            size_bytes,
            fit_16gb: estimate_vram_fit(size_bytes, 16_384),
            fit_8gb: estimate_vram_fit(size_bytes, 8_192),
        });
    }
    out.sort_by_key(|d| d.file_name.to_lowercase());
    out
}

/// Safely copies a `.safetensors` file from `downloads_dir` into `<comfy_root>/models/<subdir>/`.
/// Never overwrites an existing model file and blocks path traversal (`REQ-034`, `REQ-035`).
pub fn import_from_downloads(
    downloads_dir: &Path,
    file_name: &str,
    comfy_root: &Path,
    kind: ModelKind,
) -> Result<PathBuf, String> {
    if file_name.contains('/') || file_name.contains('\\') || file_name.contains("..") {
        return Err("Invalid model filename.".into());
    }
    if !file_name.to_ascii_lowercase().ends_with(".safetensors") {
        return Err("Only .safetensors files can be imported safely.".into());
    }
    let src = downloads_dir.join(file_name);
    if !src.is_file() {
        return Err(format!("File '{file_name}' not found in Downloads."));
    }
    let dest_dir = comfy_root.join("models").join(kind.subdir());
    std::fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
    let dest = dest_dir.join(file_name);
    if dest.exists() {
        return Err(format!("Model '{file_name}' already exists in {}.", dest_dir.display()));
    }
    std::fs::copy(&src, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Returns free disk space in bytes on the filesystem containing `path` (`REQ-013`).
pub fn free_disk_bytes(path: &Path) -> Option<u64> {
    let target = if path.exists() {
        path
    } else {
        path.parent().unwrap_or(Path::new("/"))
    };
    let out = Command::new("df")
        .args(["-PB1", &target.to_string_lossy()])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().nth(1)?;
    let cols: Vec<&str> = line.split_whitespace().collect();
    cols.get(3)?.parse::<u64>().ok()
}

/// Filters adult/NSFW Hugging Face results per `REQ-040`.
pub fn is_nsfw_model(repo_id: &str, tags: &[String]) -> bool {
    let lower_id = repo_id.to_ascii_lowercase();
    let bad = ["nsfw", "not-for-all-audiences", "hentai", "porn", "xxx", "erotic", "nudity"];
    if bad.iter().any(|w| lower_id.contains(w)) {
        return true;
    }
    tags.iter().any(|t| {
        let lt = t.to_ascii_lowercase();
        bad.iter().any(|w| lt.contains(w))
    })
}

/// Validates a Hugging Face `.safetensors` direct resolve URL (`REQ-033`, security baseline).
pub fn validate_hf_safetensors_url(url: &str) -> Result<(String, String), String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://huggingface.co/") {
        return Err("Only https://huggingface.co/ URLs are allowed.".into());
    }
    let clean = trimmed.split('?').next().unwrap_or(trimmed);
    let file_name = clean
        .rsplit('/')
        .next()
        .filter(|s| s.to_ascii_lowercase().ends_with(".safetensors"))
        .ok_or_else(|| "URL must point to a .safetensors file on huggingface.co.".to_string())?
        .to_string();
    if file_name.contains("..") || file_name.contains('\\') {
        return Err("Invalid filename in URL.".into());
    }
    let download_url = trimmed.replace("/blob/", "/resolve/");
    Ok((download_url, file_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_vram_fit_and_filters_nsfw_and_imports_safely() {
        let gib = 1024 * 1024 * 1024;
        assert_eq!(estimate_vram_fit(6 * gib, 16_384), VramFit::FitsComfortably);
        assert_eq!(estimate_vram_fit(12 * gib, 16_384), VramFit::TightFit);
        assert_eq!(estimate_vram_fit(12 * gib, 8_192), VramFit::NeedsOffload);

        assert!(is_nsfw_model("user/my-model", &["not-for-all-audiences".into()]));
        assert!(!is_nsfw_model("stabilityai/sdxl-turbo", &["diffusers".into()]));

        let (dl, fname) = validate_hf_safetensors_url(
            "https://huggingface.co/stabilityai/sdxl-turbo/blob/main/sd_xl_turbo_1.0_fp16.safetensors",
        )
        .unwrap();
        assert!(dl.contains("/resolve/"));
        assert_eq!(fname, "sd_xl_turbo_1.0_fp16.safetensors");

        let tmp = std::env::temp_dir().join(format!("mv-test-{}", std::process::id()));
        let dl_dir = tmp.join("Downloads");
        let comfy = tmp.join("ComfyUI");
        std::fs::create_dir_all(&dl_dir).unwrap();
        std::fs::write(dl_dir.join("demo_lora.safetensors"), b"weights").unwrap();
        let found = scan_downloads_safetensors(&dl_dir);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].guessed_kind, ModelKind::Lora);

        let copied = import_from_downloads(&dl_dir, "demo_lora.safetensors", &comfy, ModelKind::Lora).unwrap();
        assert!(copied.is_file());
        // Never overwrites an existing file!
        assert!(import_from_downloads(&dl_dir, "demo_lora.safetensors", &comfy, ModelKind::Lora).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

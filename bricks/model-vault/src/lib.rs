//! Model Vault Brick (`studio.models/v1`).
//!
//! Scans local ComfyUI model directories (`checkpoints`, `loras`, `vae`, `controlnet`, `clip`),
//! evaluates deterministic VRAM fit against available GPU memory, and models approval-gated
//! downloads (`REQ-010..015`, `REQ-033..040`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const CONTRACT: &str = "studio.models/v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    Checkpoint,
    Lora,
    Vae,
    ControlNet,
    Clip,
    Other,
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
}

pub fn estimate_vram_fit(file_size_bytes: u64, gpu_vram_mib: u64) -> VramFit {
    let model_mib = file_size_bytes / (1024 * 1024);
    // Account for ~25% activation/KV/latent overhead alongside weights.
    let working_mib = model_mib.saturating_mul(125) / 100;
    if working_mib.saturating_mul(100) <= gpu_vram_mib.saturating_mul(80) {
        VramFit::FitsComfortably
    } else if working_mib <= gpu_vram_mib {
        VramFit::TightFit
    } else {
        VramFit::NeedsOffload
    }
}

/// Scans `<comfy_root>/models/<subdir>` for `.safetensors`, `.ckpt`, and `.gguf` files.
pub fn scan_comfy_models(comfy_root: &Path) -> Vec<LocalModelFile> {
    let subdirs = [
        ("checkpoints", ModelKind::Checkpoint),
        ("loras", ModelKind::Lora),
        ("vae", ModelKind::Vae),
        ("controlnet", ModelKind::ControlNet),
        ("clip", ModelKind::Clip),
    ];
    let mut out = Vec::new();
    for (sub, kind) in subdirs {
        let dir = comfy_root.join("models").join(sub);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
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
            let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let name = entry.file_name().to_string_lossy().to_string();
            out.push(LocalModelFile {
                name,
                kind,
                path: p,
                size_bytes,
            });
        }
    }
    out.sort_by_key(|m| m.name.to_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_vram_fit_deterministically() {
        let gib = 1024 * 1024 * 1024;
        assert_eq!(estimate_vram_fit(6 * gib, 16_384), VramFit::FitsComfortably);
        assert_eq!(estimate_vram_fit(12 * gib, 16_384), VramFit::TightFit);
        assert_eq!(estimate_vram_fit(12 * gib, 8_192), VramFit::NeedsOffload);
    }
}

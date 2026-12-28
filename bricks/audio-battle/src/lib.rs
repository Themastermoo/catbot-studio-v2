//! Sound Studio & Rap Battle Brick (`studio.audio/v1`).
//!
//! Modularized home for Catbot Studio's bar-aligned two-voice Rap Battle and sound generation
//! pipeline (`REQ-041..046`), with step-resumable state (`Go on`) and voice-similarity warning.

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const CONTRACT: &str = "studio.audio/v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceSource {
    ComfyWorkflow,
    VoiceStudio,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RapperConfig {
    pub name: String,
    pub color: String,
    pub ai_model: String,
    pub voice_source: VoiceSource,
    pub voice_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BattleRoundSpec {
    pub id: String,
    pub theme: String,
    pub producer_model: String,
    pub rapper_a: RapperConfig,
    pub rapper_b: RapperConfig,
    pub bars_per_verse: u32,
    pub bpm: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BattleRecord {
    pub spec: BattleRoundSpec,
    pub stage: String, // "ready" | "writing" | "voicing" | "mixing" | "done" | "stopped"
    pub verse_a: Vec<String>,
    pub verse_b: Vec<String>,
    pub voice_warning: Option<String>,
    pub created_at: String,
}

impl Default for BattleRoundSpec {
    fn default() -> Self {
        Self {
            id: "battle-1".into(),
            theme: "Local Dual-GPU vs The Cloud".into(),
            producer_model: "qwen4:ud-iq4_xs".into(),
            rapper_a: RapperConfig {
                name: "MC Vulkan".into(),
                color: "coral".into(),
                ai_model: "qwen4:ud-iq4_xs".into(),
                voice_source: VoiceSource::VoiceStudio,
                voice_name: "Deep Studio A".into(),
            },
            rapper_b: RapperConfig {
                name: "MC Tensor".into(),
                color: "purple".into(),
                ai_model: "llama3.1:8b".into(),
                voice_source: VoiceSource::ComfyWorkflow,
                voice_name: "Sharp Flow B".into(),
            },
            bars_per_verse: 8,
            bpm: 92,
        }
    }
}

/// Checks if both rappers share the same voice source + voice name (`REQ-046`).
pub fn voice_similarity_warning(a: &RapperConfig, b: &RapperConfig) -> Option<String> {
    if a.voice_source == b.voice_source
        && !a.voice_name.trim().is_empty()
        && a.voice_name.trim().eq_ignore_ascii_case(b.voice_name.trim())
    {
        Some(format!(
            "{} and {} are using the same voice ('{}') and will sound much alike.",
            a.name, b.name, a.voice_name
        ))
    } else {
        None
    }
}

pub fn load_battles(data_dir: &Path) -> Vec<BattleRecord> {
    std::fs::read_to_string(data_dir.join("battles.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_battles(data_dir: &Path, list: &[BattleRecord]) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec_pretty(list).map_err(|e| e.to_string())?;
    std::fs::write(data_dir.join("battles.json"), bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_battle_spec_and_voice_similarity_warning() {
        let mut spec = BattleRoundSpec::default();
        assert_eq!(spec.bars_per_verse, 8);
        assert!(voice_similarity_warning(&spec.rapper_a, &spec.rapper_b).is_none());

        spec.rapper_b.voice_source = spec.rapper_a.voice_source.clone();
        spec.rapper_b.voice_name = spec.rapper_a.voice_name.clone();
        assert!(voice_similarity_warning(&spec.rapper_a, &spec.rapper_b).is_some());
    }
}

//! Sound Studio & Rap Battle Brick (`studio.audio/v1`).
//!
//! Modularized home for Catbot Studio's bar-aligned two-voice Rap Battle and sound generation
//! pipeline (`REQ-041..046`), coordinated with `gpu-lease` and Catbot V2's Asset Bus.

use serde::{Deserialize, Serialize};

pub const CONTRACT: &str = "studio.audio/v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BattleRoundSpec {
    pub round: u32,
    pub rapper_a: String,
    pub rapper_b: String,
    pub bars_per_verse: u32,
    pub bpm: u32,
}

impl Default for BattleRoundSpec {
    fn default() -> Self {
        Self {
            round: 1,
            rapper_a: "MC One".into(),
            rapper_b: "MC Two".into(),
            bars_per_verse: 8,
            bpm: 92,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_battle_spec_has_bar_aligned_defaults() {
        let spec = BattleRoundSpec::default();
        assert_eq!(spec.bars_per_verse, 8);
        assert!(spec.bpm >= 60);
    }
}

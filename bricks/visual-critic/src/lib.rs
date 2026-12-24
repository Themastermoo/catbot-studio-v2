//! Studio V2 Local Visual Critic ("Eyes").
//!
//! Evaluates generated renders strictly on a local 4B–8B VLM (never sending user pictures
//! to an online cloud AI) against the Art Director's `CreativeBrief`, producing a structured
//! `CritiqueVerdict` and concrete next-round parameter tweaks.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreativeBrief {
    pub title: String,
    pub prompt_goal: String,
    pub style_notes: String,
    pub aspect_ratio: String,
    pub min_pass_score: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CritiqueVerdict {
    pub iteration: u32,
    /// Quality score `0..=100` against the Creative Brief.
    pub score: u8,
    pub passed: bool,
    pub issues: Vec<String>,
    pub prompt_delta: Option<String>,
    pub cfg_adjustment: Option<f32>,
}

/// Narrow port implemented by a local VLM adapter (e.g., Qwen-VL on the 8 GB GPU) or test mock.
pub trait VisualCriticPort: Send + Sync {
    fn evaluate(
        &self,
        brief: &CreativeBrief,
        iteration: u32,
        image_bytes: &[u8],
    ) -> CritiqueVerdict;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_structured_brief_and_verdict() {
        let verdict = CritiqueVerdict {
            iteration: 1,
            score: 74,
            passed: false,
            issues: vec!["lighting too flat".into()],
            prompt_delta: Some("dramatic rim lighting, deep shadows".into()),
            cfg_adjustment: Some(0.5),
        };
        let s = serde_json::to_string(&verdict).unwrap();
        let back: CritiqueVerdict = serde_json::from_str(&s).unwrap();
        assert_eq!(back, verdict);
    }
}

//! Studio Producer Mind Brick (`studio.producer/v1`).
//!
//! Coordinates the Studio Producer workflow: offers ideas first (`REQ-018`), guards renders behind
//! an explicit **Make it** gate (`REQ-009`), and supports **Change this** / **More like this**.

use serde::{Deserialize, Serialize};

pub const CONTRACT: &str = "studio.producer/v1";
pub const PRODUCER_PROMPT: &str = include_str!("../../../prompts/producer.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioMedium {
    Image,
    Sound,
    Video,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdeaCard {
    pub id: String,
    pub medium: StudioMedium,
    pub title: String,
    pub brief: String,
    pub style_notes: String,
    pub ready_to_make: bool,
}

pub fn starter_ideas(medium: StudioMedium) -> Vec<IdeaCard> {
    match medium {
        StudioMedium::Image => vec![
            IdeaCard {
                id: "concept-keyart".into(),
                medium,
                title: "Key Concept Art".into(),
                brief: "Dramatic wide-angle environment establishing shot with clear focal silhouette".into(),
                style_notes: "painterly concept art, volumetric rim lighting, crisp architectural detail".into(),
                ready_to_make: true,
            },
            IdeaCard {
                id: "character-sheet".into(),
                medium,
                title: "Character Portrait".into(),
                brief: "Expressive character bust with signature costume and readable materials".into(),
                style_notes: "stylized digital illustration, studio softbox key light, clean background".into(),
                ready_to_make: true,
            },
        ],
        StudioMedium::Sound => vec![IdeaCard {
            id: "soundtrack-loop".into(),
            medium,
            title: "Ambient Loop / Theme".into(),
            brief: "Bar-locked background soundtrack loop ready for VoiceStudio or game scenes".into(),
            style_notes: "warm analog synth pad with crisp percussion".into(),
            ready_to_make: true,
        }],
        StudioMedium::Video => vec![IdeaCard {
            id: "turntable-clip".into(),
            medium,
            title: "Short Motion Clip".into(),
            brief: "Smooth 3-second atmospheric camera pan over a key concept frame".into(),
            style_notes: "cinematic slow dolly, subtle dust motes".into(),
            ready_to_make: true,
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_starter_ideas_for_every_medium() {
        assert!(!starter_ideas(StudioMedium::Image).is_empty());
        assert!(!starter_ideas(StudioMedium::Sound).is_empty());
        assert!(!starter_ideas(StudioMedium::Video).is_empty());
        assert!(PRODUCER_PROMPT.contains("Producer"));
    }
}

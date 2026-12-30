//! Sound Studio & Rap Battle Brick (`studio.audio/v1`).
//!
//! Full Rap Battle customization & state brick implementing the design decisions in
//! `Catbot Studio Benchmark - Rap Battle.md` and `LLM Diss-Track Battle Harness Design.md`
//! (`REQ-041..046`): swappable Producer AI, per-rapper Writer AI, Voice Source switch
//! (ComfyUI Audio vs VoiceStudio), per-rapper Voice Generator Model picker, 6-rapper roster
//! presets, beat/BPM/key/rounds/bars customization, syllable checks, and smart voice-similarity
//! warning (including the measured ACE-Step same-gender vocal warning).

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
pub struct RosterPreset {
    pub id: String,
    pub name: String,
    pub gender: String, // "male" | "female"
    pub color: String,
    pub persona: String,
    pub vocal_style: String,
}

/// The six signature Catbot Studio battle rappers from `Catbot Studio Benchmark - Rap Battle.md` §8.
pub fn default_roster() -> Vec<RosterPreset> {
    vec![
        RosterPreset {
            id: "ace".into(),
            name: "Ace".into(),
            gender: "male".into(),
            color: "coral".into(),
            persona: "Cocky boom-bap veteran who brags about tight timing and heavyweight bars.".into(),
            vocal_style: "gritty male rap vocal, confident boom-bap delivery, crisp diction".into(),
        },
        RosterPreset {
            id: "duchess".into(),
            name: "Duchess".into(),
            gender: "female".into(),
            color: "purple".into(),
            persona: "Razor-sharp royal lyricist who dismantles sloppy punchlines with effortless poise.".into(),
            vocal_style: "sharp female rap vocal, punchy cadence, high clarity, commanding tone".into(),
        },
        RosterPreset {
            id: "byte".into(),
            name: "Byte".into(),
            gender: "male".into(),
            color: "teal".into(),
            persona: "Fast-spitting hardware nerd obsessed with VRAM, shaders, and latency.".into(),
            vocal_style: "fast male rap vocal, agile double-time flow, energetic".into(),
        },
        RosterPreset {
            id: "echo".into(),
            name: "Echo".into(),
            gender: "female".into(),
            color: "blue".into(),
            persona: "Cool, sarcastic storyteller who flips the opponent's own lines right back at them.".into(),
            vocal_style: "smooth alto female rap vocal, laid-back sarcastic delivery, rhythmic".into(),
        },
        RosterPreset {
            id: "rusty".into(),
            name: "Rusty".into(),
            gender: "male".into(),
            color: "amber".into(),
            persona: "Old-school garage-built cyborg rapper with heavy gravel and zero patience for hype.".into(),
            vocal_style: "deep raspy male rap vocal, heavy old-school cadence, aggressive".into(),
        },
        RosterPreset {
            id: "fizz".into(),
            name: "Fizz".into(),
            gender: "female".into(),
            color: "pink".into(),
            persona: "Chaotic high-energy trickster packing wordplay, jokes, and wild tempo switches.".into(),
            vocal_style: "bright expressive female rap vocal, bouncy playful flow, dynamic".into(),
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RapperConfig {
    pub preset_id: String,
    pub name: String,
    pub persona: String,
    pub color: String,
    /// Writer AI model (e.g. Ollama model tag) that writes this rapper's bars.
    pub ai_model: String,
    /// ComfyUI Audio workflow or VoiceStudio synthesis.
    pub voice_source: VoiceSource,
    /// Which audio/voice model generates this rapper's voice (e.g. `acestep_v1.5_xl_turbo_bf16.safetensors`,
    /// `OmniVoice`, `Higgs Audio v2`, `YuE2`, `ChatterBox`).
    pub voice_model: String,
    /// `"male"` or `"female"` — used for voice prompts and the ACE-Step same-gender warning.
    pub voice_gender: String,
    /// Vocal delivery tags, ComfyUI workflow name, or VoiceStudio voice profile name.
    pub voice_name: String,
}

impl Default for RapperConfig {
    fn default() -> Self {
        Self {
            preset_id: "ace".into(),
            name: "Ace".into(),
            persona: "Cocky boom-bap veteran who brags about tight timing and heavyweight bars.".into(),
            color: "coral".into(),
            ai_model: String::new(),
            voice_source: VoiceSource::ComfyWorkflow,
            voice_model: "acestep_v1.5_xl_turbo_bf16.safetensors".into(),
            voice_gender: "male".into(),
            voice_name: "gritty male rap vocal, confident boom-bap delivery".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BattleRoundSpec {
    pub id: String,
    pub theme: String,
    pub producer_model: String,
    pub rapper_a: RapperConfig,
    pub rapper_b: RapperConfig,
    /// Number of verses per rapper (1 or 2).
    pub rounds: u32,
    /// Bars per verse (8 or 12; Doc §8 uses 12 bars, 8-12 syllables per bar).
    pub bars_per_verse: u32,
    /// Tempo in BPM (Doc `session.md`: 84..98 typical, 70..140 supported).
    pub bpm: u32,
    /// Musical key (e.g. `"C minor"`, `"F minor"`, `"Auto"`).
    pub musical_key: String,
    /// Beat & instrumentation style tags shared by both rappers.
    pub style_tags: String,
    /// Shared instrumental / beat generator model.
    pub beat_model: String,
    /// Optional roast notes / facts fed to both rappers so bars hit real targets.
    pub roast_notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BattleRecord {
    pub spec: BattleRoundSpec,
    pub stage: String, // "ready" | "session" | "writing" | "voicing" | "mixing" | "done" | "stopped"
    #[serde(default)]
    pub hook: Vec<String>,
    pub verse_a: Vec<String>,
    pub verse_b: Vec<String>,
    pub voice_warning: Option<String>,
    #[serde(default)]
    pub syllable_report: Option<String>,
    pub created_at: String,
}

impl Default for BattleRoundSpec {
    fn default() -> Self {
        Self {
            id: "battle-1".into(),
            theme: "Local Dual-GPU vs The Cloud".into(),
            producer_model: String::new(),
            rapper_a: RapperConfig {
                preset_id: "ace".into(),
                name: "Ace".into(),
                persona: "Cocky boom-bap veteran who brags about tight timing and heavyweight bars.".into(),
                color: "coral".into(),
                ai_model: String::new(),
                voice_source: VoiceSource::ComfyWorkflow,
                voice_model: "acestep_v1.5_xl_turbo_bf16.safetensors".into(),
                voice_gender: "male".into(),
                voice_name: "gritty male rap vocal, confident boom-bap delivery".into(),
            },
            rapper_b: RapperConfig {
                preset_id: "duchess".into(),
                name: "Duchess".into(),
                persona: "Razor-sharp royal lyricist who dismantles sloppy punchlines with effortless poise.".into(),
                color: "purple".into(),
                ai_model: String::new(),
                voice_source: VoiceSource::ComfyWorkflow,
                voice_model: "acestep_v1.5_xl_turbo_bf16.safetensors".into(),
                voice_gender: "female".into(),
                voice_name: "sharp female rap vocal, punchy cadence, high clarity".into(),
            },
            rounds: 1,
            bars_per_verse: 12,
            bpm: 92,
            musical_key: "C minor".into(),
            style_tags: "dark boom bap, heavy 808s, vinyl crackle, gritty hip-hop drums, synth bass".into(),
            beat_model: "acestep_v1.5_xl_turbo_bf16.safetensors".into(),
            roast_notes: String::new(),
        }
    }
}

fn is_acestep_model(model: &str) -> bool {
    let l = model.to_ascii_lowercase();
    l.contains("acestep") || l.contains("ace-step") || l.contains("ace_step")
}

/// Checks whether the two rappers are likely to sound too similar (`REQ-046` & Benchmark Doc §8).
pub fn voice_similarity_warning(a: &RapperConfig, b: &RapperConfig) -> Option<String> {
    if a.voice_source == b.voice_source
        && !a.voice_name.trim().is_empty()
        && a.voice_name.trim().eq_ignore_ascii_case(b.voice_name.trim())
        && a.voice_model.trim().eq_ignore_ascii_case(b.voice_model.trim())
    {
        return Some(format!(
            "{} and {} are using the exact same voice ('{}') and will sound much alike.",
            a.name, b.name, a.voice_name
        ));
    }
    if a.voice_source == VoiceSource::ComfyWorkflow
        && b.voice_source == VoiceSource::ComfyWorkflow
        && is_acestep_model(&a.voice_model)
        && is_acestep_model(&b.voice_model)
        && !a.voice_gender.trim().is_empty()
        && a.voice_gender.eq_ignore_ascii_case(&b.voice_gender)
    {
        let kind = if a.voice_gender.eq_ignore_ascii_case("female") {
            "woman's"
        } else {
            "man's"
        };
        return Some(format!(
            "{} and {} will sound much alike: ACE-Step has about one {kind} rap voice. Pair Male vs Female, or switch one seat to VoiceStudio / a voice LoRA.",
            a.name, b.name
        ));
    }
    None
}

/// Estimates syllable count for a single bar to enforce the 8–12 syllable rap discipline (`rapper.md`).
pub fn estimate_line_syllables(line: &str) -> usize {
    let mut total = 0usize;
    for raw in line.split_whitespace() {
        let word: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if word.is_empty() {
            continue;
        }
        let bytes = word.as_bytes();
        let mut count = 0usize;
        let mut prev_vowel = false;
        for &b in bytes {
            let is_v = matches!(b, b'a' | b'e' | b'i' | b'o' | b'u' | b'y');
            if is_v && !prev_vowel {
                count += 1;
            }
            prev_vowel = is_v;
        }
        if word.ends_with('e') && count > 1 && !word.ends_with("le") {
            count -= 1;
        }
        total += count.max(1);
    }
    total
}

/// Produces a concise syllable/bar check summary for a pair of verses.
pub fn summarize_verse_check(verse_a: &[String], verse_b: &[String], target_bars: u32) -> String {
    let stats = |lines: &[String]| -> (usize, usize, usize) {
        if lines.is_empty() {
            return (0, 0, 0);
        }
        let mut min_s = usize::MAX;
        let mut max_s = 0usize;
        for l in lines {
            let s = estimate_line_syllables(l);
            min_s = min_s.min(s);
            max_s = max_s.max(s);
        }
        (lines.len(), min_s, max_s)
    };
    let (na, mina, maxa) = stats(verse_a);
    let (nb, minb, maxb) = stats(verse_b);
    format!(
        "Target {target_bars} bars (8–12 syl/bar) · Verse A: {na} bars ({mina}–{maxa} syl) · Verse B: {nb} bars ({minb}–{maxb} syl)"
    )
}

pub fn load_battle_setup(data_dir: &Path) -> BattleRoundSpec {
    std::fs::read_to_string(data_dir.join("battle-setup.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_battle_setup(data_dir: &Path, spec: &BattleRoundSpec) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec_pretty(spec).map_err(|e| e.to_string())?;
    std::fs::write(data_dir.join("battle-setup.json"), bytes).map_err(|e| e.to_string())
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
        assert_eq!(spec.bars_per_verse, 12);
        // Ace (male) vs Duchess (female) on ACE-Step -> no warning!
        assert!(voice_similarity_warning(&spec.rapper_a, &spec.rapper_b).is_none());

        // Male vs Male on ACE-Step -> triggers the measured same-gender ACE-Step warning!
        spec.rapper_b.voice_gender = "male".into();
        let warn = voice_similarity_warning(&spec.rapper_a, &spec.rapper_b).unwrap();
        assert!(warn.contains("ACE-Step"));

        // Switching one seat to VoiceStudio clears the ACE-Step warning.
        spec.rapper_b.voice_source = VoiceSource::VoiceStudio;
        spec.rapper_b.voice_model = "OmniVoice".into();
        assert!(voice_similarity_warning(&spec.rapper_a, &spec.rapper_b).is_none());

        // Syllable check sanity.
        let s = estimate_line_syllables("Local silicon runs hotter than the cloud");
        assert!((8..=13).contains(&s), "got {s}");
    }
}

//! ComfyUI Blinds & Editor Door Brick (`studio.blinds/v1`).
//!
//! Wraps ComfyUI's live graph editor behind toggleable two-leaf Blinds controls synced two-way
//! with the underlying workflow graph, handles safe non-overwriting picture hand-in to ComfyUI's
//! `input/` folder, and injects `hands.js` into proxied ComfyUI HTML (`REQ-004..009`, `REQ-019`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use comfy_graph::{NodeInput, WorkflowGraph};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CONTRACT: &str = "studio.blinds/v1";
pub const HANDS_JS: &str = include_str!("../assets/hands.js");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlindsPosition {
    /// Simple controls covering ComfyUI's graph (default for finished Studio).
    Closed,
    /// Two blinds parted wide revealing ComfyUI's live node graph + bot hand overlay.
    Open,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlindControl {
    pub key: String,
    pub label: String,
    pub kind: String, // "checkpoint" | "prompt" | "negative" | "number" | "select" | "image"
    pub node_id: String,
    pub input_name: String,
    pub value: Value,
}

/// Extracts high-level Blind controls (checkpoint, positive/negative prompt, steps, cfg, dimensions,
/// input image) directly from a `WorkflowGraph` so the Blinds UI stays 2-way synced with ComfyUI.
pub fn extract_blind_controls(graph: &WorkflowGraph) -> Vec<BlindControl> {
    let mut controls = Vec::new();
    for (node_id, node) in &graph.nodes {
        match node.class_type.as_str() {
            "CheckpointLoaderSimple" => {
                if let Some(NodeInput::Literal(val)) = node.inputs.get("ckpt_name") {
                    controls.push(BlindControl {
                        key: format!("{node_id}.ckpt_name"),
                        label: "Checkpoint".into(),
                        kind: "checkpoint".into(),
                        node_id: node_id.clone(),
                        input_name: "ckpt_name".into(),
                        value: val.clone(),
                    });
                }
            }
            "CLIPTextEncode" => {
                if let Some(NodeInput::Literal(val)) = node.inputs.get("text") {
                    let is_neg = node_id == "3";
                    controls.push(BlindControl {
                        key: format!("{node_id}.text"),
                        label: if is_neg { "Negative Prompt" } else { "Prompt" }.into(),
                        kind: if is_neg { "negative" } else { "prompt" }.into(),
                        node_id: node_id.clone(),
                        input_name: "text".into(),
                        value: val.clone(),
                    });
                }
            }
            "KSampler" => {
                for (field, label, kind) in [
                    ("steps", "Steps", "number"),
                    ("cfg", "CFG Scale", "number"),
                    ("sampler_name", "Sampler", "select"),
                    ("seed", "Seed", "number"),
                ] {
                    if let Some(NodeInput::Literal(val)) = node.inputs.get(field) {
                        controls.push(BlindControl {
                            key: format!("{node_id}.{field}"),
                            label: label.into(),
                            kind: kind.into(),
                            node_id: node_id.clone(),
                            input_name: field.into(),
                            value: val.clone(),
                        });
                    }
                }
            }
            "EmptyLatentImage" => {
                for (field, label) in [("width", "Width"), ("height", "Height")] {
                    if let Some(NodeInput::Literal(val)) = node.inputs.get(field) {
                        controls.push(BlindControl {
                            key: format!("{node_id}.{field}"),
                            label: label.into(),
                            kind: "number".into(),
                            node_id: node_id.clone(),
                            input_name: field.into(),
                            value: val.clone(),
                        });
                    }
                }
            }
            "LoadImage" => {
                if let Some(NodeInput::Literal(val)) = node.inputs.get("image") {
                    controls.push(BlindControl {
                        key: format!("{node_id}.image"),
                        label: "Input Picture".into(),
                        kind: "image".into(),
                        node_id: node_id.clone(),
                        input_name: "image".into(),
                        value: val.clone(),
                    });
                }
            }
            _ => {}
        }
    }
    controls
}

/// Applies Blind control edits (`"<node_id>.<input_name>" -> Value`) onto a cloned `WorkflowGraph`.
pub fn apply_blind_values(graph: &mut WorkflowGraph, values: &HashMap<String, Value>) {
    for (key, val) in values {
        if let Some((node_id, input_name)) = key.split_once('.')
            && let Some(node) = graph.nodes.get_mut(node_id)
        {
            node.inputs
                .insert(input_name.to_string(), NodeInput::Literal(val.clone()));
        }
    }
}

/// Injects `hands.js` cleanly into ComfyUI's root HTML response served through the loopback Editor Door.
pub fn inject_hands_into_html(html: &str) -> String {
    let tag = format!("<script>{HANDS_JS}</script>");
    if let Some(idx) = html.rfind("</body>") {
        let mut out = String::with_capacity(html.len() + tag.len() + 2);
        out.push_str(&html[..idx]);
        out.push_str(&tag);
        out.push_str(&html[idx..]);
        out
    } else {
        format!("{html}{tag}")
    }
}

/// Saves an uploaded user picture into `<comfy_root>/input/` without ever overwriting an existing
/// file (`REQ-019`). Returns the final filename inside `input/`.
pub fn save_input_picture(
    comfy_root: &Path,
    raw_name: &str,
    bytes: &[u8],
) -> Result<(String, PathBuf), String> {
    let clean: String = raw_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    let base_name = if clean.trim_matches('.').is_empty() {
        "picture.png".to_string()
    } else {
        clean
    };
    let input_dir = comfy_root.join("input");
    std::fs::create_dir_all(&input_dir).map_err(|e| e.to_string())?;

    let (stem, ext) = base_name
        .rsplit_once('.')
        .map(|(s, e)| (s.to_string(), format!(".{e}")))
        .unwrap_or((base_name.clone(), ".png".into()));

    let mut chosen = base_name;
    let mut n = 2usize;
    while input_dir.join(&chosen).exists() {
        chosen = format!("{stem}-{n}{ext}");
        n += 1;
    }
    let path = input_dir.join(&chosen);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok((chosen, path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use comfy_graph::GraphNode;
    use std::collections::BTreeMap;

    #[test]
    fn extracts_and_applies_blind_controls_and_injects_hands() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "1".into(),
            GraphNode {
                class_type: "CheckpointLoaderSimple".into(),
                inputs: BTreeMap::from([("ckpt_name".into(), NodeInput::Literal(serde_json::json!("sdxl.safetensors")))]),
            },
        );
        nodes.insert(
            "2".into(),
            GraphNode {
                class_type: "CLIPTextEncode".into(),
                inputs: BTreeMap::from([("text".into(), NodeInput::Literal(serde_json::json!("cyberpunk cat")))]),
            },
        );
        let mut graph = WorkflowGraph { nodes };
        let controls = extract_blind_controls(&graph);
        assert_eq!(controls.len(), 2);
        assert_eq!(controls[0].label, "Checkpoint");
        assert_eq!(controls[1].label, "Prompt");

        apply_blind_values(
            &mut graph,
            &HashMap::from([("2.text".into(), serde_json::json!("space cat"))]),
        );
        assert_eq!(graph.nodes["2"].inputs["text"], NodeInput::Literal(serde_json::json!("space cat")));

        let html = inject_hands_into_html("<html><body><div>Comfy</div></body></html>");
        assert!(html.contains("catbotStudioHands"));
    }
}

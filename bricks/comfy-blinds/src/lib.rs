//! ComfyUI Blinds & Editor Door Brick (`studio.blinds/v1`).
//!
//! Wraps ComfyUI's live graph editor behind toggleable two-leaf Blinds controls synced two-way
//! with the underlying workflow graph (`REQ-004..009`, Decision 2026-12-21).

use comfy_graph::{NodeInput, WorkflowGraph};
use serde::{Deserialize, Serialize};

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
    pub node_id: String,
    pub input_name: String,
    pub value: serde_json::Value,
}

/// Extracts high-level Blind controls (checkpoint, positive/negative prompt, steps, cfg, dimensions)
/// directly from a `WorkflowGraph` so the Blinds UI stays 2-way synced with ComfyUI.
pub fn extract_blind_controls(graph: &WorkflowGraph) -> Vec<BlindControl> {
    let mut controls = Vec::new();
    for (node_id, node) in &graph.nodes {
        match node.class_type.as_str() {
            "CheckpointLoaderSimple" => {
                if let Some(NodeInput::Literal(val)) = node.inputs.get("ckpt_name") {
                    controls.push(BlindControl {
                        key: format!("{node_id}.ckpt_name"),
                        label: "Checkpoint".into(),
                        node_id: node_id.clone(),
                        input_name: "ckpt_name".into(),
                        value: val.clone(),
                    });
                }
            }
            "CLIPTextEncode" => {
                if let Some(NodeInput::Literal(val)) = node.inputs.get("text") {
                    let label = if node_id == "3" { "Negative Prompt" } else { "Prompt" };
                    controls.push(BlindControl {
                        key: format!("{node_id}.text"),
                        label: label.into(),
                        node_id: node_id.clone(),
                        input_name: "text".into(),
                        value: val.clone(),
                    });
                }
            }
            "KSampler" => {
                for (field, label) in [("steps", "Steps"), ("cfg", "CFG Scale"), ("sampler_name", "Sampler")] {
                    if let Some(NodeInput::Literal(val)) = node.inputs.get(field) {
                        controls.push(BlindControl {
                            key: format!("{node_id}.{field}"),
                            label: label.into(),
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
                            node_id: node_id.clone(),
                            input_name: field.into(),
                            value: val.clone(),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    controls
}

#[cfg(test)]
mod tests {
    use super::*;
    use comfy_graph::GraphNode;
    use std::collections::BTreeMap;

    #[test]
    fn extracts_key_blind_controls_from_graph() {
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
        let graph = WorkflowGraph { nodes };
        let controls = extract_blind_controls(&graph);
        assert_eq!(controls.len(), 2);
        assert_eq!(controls[0].label, "Checkpoint");
        assert_eq!(controls[1].label, "Prompt");
        assert!(HANDS_JS.contains("catbotStudioHands"));
    }
}

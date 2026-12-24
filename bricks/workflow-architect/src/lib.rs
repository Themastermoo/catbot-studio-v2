//! Studio V2 Workflow Architect Brick.
//!
//! Enforces two hard Studio invariants:
//! 1. **Strict copy-on-edit:** Never overwrites a user's saved ComfyUI workflow file;
//!    always writes edits into a versioned Studio copy so originals remain byte-for-byte identical.
//! 2. **Deterministic Rust validation:** Validates every wire, node class, socket type, and
//!    installed checkpoint/LoRA via shared `comfy-graph` BEFORE ComfyUI ever sees a job.

use std::path::{Path, PathBuf};

use comfy_graph::{GraphValidationError, NodeCatalog, NodeInput, WorkflowGraph, validate_graph};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphEdit {
    pub node_id: String,
    pub input_name: String,
    pub value: serde_json::Value,
}

#[derive(Debug, Error)]
pub enum ArchitectError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("node '{0}' not found in workflow")]
    UnknownNode(String),
    #[error("deterministic graph validation failed with {} error(s)", .0.len())]
    InvalidGraph(Vec<GraphValidationError>),
}

/// Loads a user workflow, applies edits to a fresh Studio copy, validates via `comfy-graph`,
/// and saves ONLY the copy—leaving `source_path` untouched byte for byte.
pub fn edit_and_validate_copy(
    source_path: &Path,
    copies_dir: &Path,
    edits: &[GraphEdit],
    catalog: &NodeCatalog,
) -> Result<(PathBuf, WorkflowGraph), ArchitectError> {
    let raw = std::fs::read_to_string(source_path)?;
    let mut graph: WorkflowGraph = serde_json::from_str(&raw)?;

    for edit in edits {
        let node = graph
            .nodes
            .get_mut(&edit.node_id)
            .ok_or_else(|| ArchitectError::UnknownNode(edit.node_id.clone()))?;
        node.inputs
            .insert(edit.input_name.clone(), NodeInput::Literal(edit.value.clone()));
    }

    validate_graph(&graph, catalog).map_err(ArchitectError::InvalidGraph)?;

    std::fs::create_dir_all(copies_dir)?;
    let stem = source_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("workflow");
    let copy_path = copies_dir.join(format!("{stem}-studio-{}.json", Uuid::new_v4().simple()));
    std::fs::write(&copy_path, serde_json::to_string_pretty(&graph)?)?;
    Ok((copy_path, graph))
}

#[cfg(test)]
mod tests {
    use super::*;
    use comfy_graph::{GraphNode, NodeSchema};
    use std::collections::{BTreeMap, HashSet};

    fn catalog() -> NodeCatalog {
        let mut schemas = BTreeMap::new();
        schemas.insert(
            "CheckpointLoaderSimple".into(),
            NodeSchema {
                class_type: "CheckpointLoaderSimple".into(),
                inputs: BTreeMap::from([("ckpt_name".into(), "STRING".into())]),
                outputs: vec!["MODEL".into(), "CLIP".into(), "VAE".into()],
            },
        );
        schemas.insert(
            "CLIPTextEncode".into(),
            NodeSchema {
                class_type: "CLIPTextEncode".into(),
                inputs: BTreeMap::from([
                    ("clip".into(), "CLIP".into()),
                    ("text".into(), "STRING".into()),
                ]),
                outputs: vec!["CONDITIONING".into()],
            },
        );
        NodeCatalog {
            schemas,
            installed_models: HashSet::from(["flux_dev.safetensors".into()]),
        }
    }

    #[test]
    fn preserves_original_workflow_byte_for_byte_and_blocks_missing_models() {
        let tmp = tempfile::tempdir().unwrap();
        let orig_path = tmp.path().join("my_concept.json");
        let base = WorkflowGraph {
            nodes: BTreeMap::from([
                (
                    "1".into(),
                    GraphNode {
                        class_type: "CheckpointLoaderSimple".into(),
                        inputs: BTreeMap::from([(
                            "ckpt_name".into(),
                            NodeInput::Literal(serde_json::json!("flux_dev.safetensors")),
                        )]),
                    },
                ),
                (
                    "2".into(),
                    GraphNode {
                        class_type: "CLIPTextEncode".into(),
                        inputs: BTreeMap::from([
                            ("clip".into(), NodeInput::Link("1".into(), 1)),
                            ("text".into(), NodeInput::Literal(serde_json::json!("old prompt"))),
                        ]),
                    },
                ),
            ]),
        };
        let orig_bytes = serde_json::to_vec_pretty(&base).unwrap();
        std::fs::write(&orig_path, &orig_bytes).unwrap();

        let (copy_path, updated) = edit_and_validate_copy(
            &orig_path,
            &tmp.path().join("copies"),
            &[GraphEdit {
                node_id: "2".into(),
                input_name: "text".into(),
                value: serde_json::json!("bioluminescent cathedral concept art"),
            }],
            &catalog(),
        )
        .unwrap();

        assert_ne!(copy_path, orig_path);
        assert!(copy_path.exists());
        assert_eq!(std::fs::read(&orig_path).unwrap(), orig_bytes);
        assert_eq!(
            updated.nodes["2"].inputs["text"],
            NodeInput::Literal(serde_json::json!("bioluminescent cathedral concept art"))
        );

        // Switching to a missing checkpoint fails deterministically before ComfyUI runs.
        let err = edit_and_validate_copy(
            &orig_path,
            &tmp.path().join("copies"),
            &[GraphEdit {
                node_id: "1".into(),
                input_name: "ckpt_name".into(),
                value: serde_json::json!("not_installed.safetensors"),
            }],
            &catalog(),
        );
        assert!(matches!(err, Err(ArchitectError::InvalidGraph(_))));
    }
}

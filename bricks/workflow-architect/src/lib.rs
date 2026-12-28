//! Studio V2 Workflow Architect Brick.
//!
//! Enforces three hard Studio invariants:
//! 1. **Strict copy-on-edit:** Never overwrites a user's saved ComfyUI workflow file;
//!    always writes edits into a versioned Studio copy so originals remain byte-for-byte identical.
//! 2. **Deterministic Rust validation:** Validates every wire, node class, socket type, and
//!    installed checkpoint/LoRA via shared `comfy-graph` BEFORE ComfyUI ever sees a job.
//! 3. **Safe JSON & ComfyUI PNG workflow import (`REQ-036`):** Extracts `prompt` metadata directly
//!    from PNG `tEXt` chunks and saves under a non-colliding filename.

use std::collections::HashSet;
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedWorkflowInfo {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub is_copy: bool,
    pub read_only: bool,
    pub node_count: usize,
    pub missing_models: Vec<String>,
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
    #[error("invalid workflow import: {0}")]
    Import(String),
}

/// Checks which checkpoint/LoRA/VAE filenames referenced in `graph` are missing from `installed`.
pub fn find_missing_models(graph: &WorkflowGraph, installed: &HashSet<String>) -> Vec<String> {
    let mut missing = Vec::new();
    for node in graph.nodes.values() {
        for key in ["ckpt_name", "lora_name", "vae_name", "control_net_name"] {
            if let Some(NodeInput::Literal(serde_json::Value::String(name))) = node.inputs.get(key)
                && !name.trim().is_empty()
                && !installed.contains(name)
                && !missing.contains(name)
            {
                missing.push(name.clone());
            }
        }
    }
    missing
}

/// Lists `.json` ComfyUI API-format workflows from `(dir, is_copy, read_only)` sources.
pub fn list_workflows(
    sources: &[(PathBuf, bool, bool)],
    installed_models: &HashSet<String>,
) -> Vec<SavedWorkflowInfo> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (dir, is_copy, read_only) in sources {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_file() || p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let canon = p.canonicalize().unwrap_or(p);
            if !seen.insert(canon.clone()) {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&canon) else {
                continue;
            };
            let Ok(graph) = parse_workflow_json(&raw) else {
                continue;
            };
            let name = canon
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("workflow")
                .to_string();
            let missing_models = if installed_models.is_empty() {
                Vec::new()
            } else {
                find_missing_models(&graph, installed_models)
            };
            out.push(SavedWorkflowInfo {
                id: name.to_ascii_lowercase().replace(' ', "-"),
                name,
                path: canon,
                is_copy: *is_copy,
                read_only: *read_only,
                node_count: graph.nodes.len(),
                missing_models,
            });
        }
    }
    out.sort_by_key(|w| (w.is_copy, w.name.to_lowercase()));
    out
}

/// Parses either a `{ "nodes": { ... } }` Studio graph or a raw ComfyUI API prompt map `{ "1": { "class_type": ... } }`.
pub fn parse_workflow_json(raw: &str) -> Result<WorkflowGraph, ArchitectError> {
    if let Ok(g) = serde_json::from_str::<WorkflowGraph>(raw)
        && !g.nodes.is_empty()
    {
        return Ok(g);
    }
    let val: serde_json::Value = serde_json::from_str(raw)?;
    if let Some(obj) = val.as_object() {
        let wrapped = serde_json::json!({ "nodes": obj });
        if let Ok(g) = serde_json::from_value::<WorkflowGraph>(wrapped)
            && !g.nodes.is_empty()
        {
            return Ok(g);
        }
    }
    Err(ArchitectError::Import("JSON is not a ComfyUI API workflow graph.".into()))
}

/// Extracts the ComfyUI `prompt` JSON embedded inside a PNG file's `tEXt` chunk (`REQ-036`).
pub fn extract_png_prompt_json(bytes: &[u8]) -> Option<String> {
    const PNG_SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if !bytes.starts_with(PNG_SIG) {
        return None;
    }
    let mut pos = 8;
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().ok()?) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.checked_add(len)?;
        if data_end + 4 > bytes.len() {
            break;
        }
        if kind == b"tEXt" {
            let chunk = &bytes[data_start..data_end];
            if let Some(nul) = chunk.iter().position(|&b| b == 0) {
                let key = std::str::from_utf8(&chunk[..nul]).ok()?;
                if key == "prompt" {
                    return String::from_utf8(chunk[nul + 1..].to_vec()).ok();
                }
            }
        }
        pos = data_end + 4;
    }
    None
}

/// Imports a `.json` or ComfyUI `.png` workflow into `dest_dir` without overwriting existing files (`REQ-036`).
pub fn import_workflow_bytes(
    dest_dir: &Path,
    raw_name: &str,
    bytes: &[u8],
) -> Result<(PathBuf, WorkflowGraph), ArchitectError> {
    let json_text = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        extract_png_prompt_json(bytes)
            .ok_or_else(|| ArchitectError::Import("PNG does not contain a ComfyUI 'prompt' chunk.".into()))?
    } else {
        String::from_utf8(bytes.to_vec())
            .map_err(|_| ArchitectError::Import("File is neither a valid UTF-8 JSON nor a ComfyUI PNG.".into()))?
    };
    let graph = parse_workflow_json(&json_text)?;
    std::fs::create_dir_all(dest_dir)?;
    let stem: String = Path::new(raw_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("imported-workflow")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' '))
        .collect::<String>()
        .trim()
        .to_string();
    let stem = if stem.is_empty() { "imported-workflow".into() } else { stem };
    let mut candidate = dest_dir.join(format!("{stem}.json"));
    let mut n = 2usize;
    while candidate.exists() {
        candidate = dest_dir.join(format!("{stem}-{n}.json"));
        n += 1;
    }
    std::fs::write(&candidate, serde_json::to_string_pretty(&graph)?)?;
    Ok((candidate, graph))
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
    let mut graph = parse_workflow_json(&raw)?;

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
    use std::collections::BTreeMap;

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

    #[test]
    fn extracts_png_prompt_chunk_and_imports_without_overwriting() {
        let prompt = r#"{"1":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":"sdxl.safetensors"}}}"#;
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut payload = b"prompt\0".to_vec();
        payload.extend_from_slice(prompt.as_bytes());
        png.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        png.extend_from_slice(b"tEXt");
        png.extend_from_slice(&payload);
        png.extend_from_slice(&[0u8; 4]); // CRC placeholder

        let tmp = tempfile::tempdir().unwrap();
        let (p1, g1) = import_workflow_bytes(tmp.path(), "art.png", &png).unwrap();
        let (p2, _) = import_workflow_bytes(tmp.path(), "art.png", &png).unwrap();
        assert_eq!(g1.nodes.len(), 1);
        assert_ne!(p1, p2);
    }
}

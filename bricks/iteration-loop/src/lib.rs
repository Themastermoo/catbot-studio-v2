//! Studio V2 Autonomous 2-Tier Multi-Modal Iteration Loop.
//!
//! Executes the end-to-end concept-art workflow:
//! `Art Director Brief -> Budgeted Run Cap N -> Dual-GPU Lease (16 GB AMD ComfyUI + 8 GB NVIDIA VLM)`
//! `-> Workflow Architect + comfy-graph Validator -> ComfyUI Render -> Local VLM Critique`
//! `-> Repeat up to N or Critic Pass / User Stop -> Top Finalists + Saved Reusable Workflow`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use asset_bus::{AssetKind, AssetRecord, sha256_hex};
use chrono::Utc;
use comfy_graph::{NodeCatalog, WorkflowGraph};
use gpu_lease::{GpuLeaseError, GpuLeasePort, LeaseRequest};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;
use visual_critic::{CreativeBrief, CritiqueVerdict, VisualCriticPort};
use workflow_architect::{ArchitectError, GraphEdit, edit_and_validate_copy};

/// Narrow execution port wrapping ComfyUI (or a Blender/CAD renderer in future Studios).
pub trait RenderEnginePort: Send + Sync {
    fn render(&self, graph: &WorkflowGraph, iteration: u32) -> Result<Vec<u8>, String>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetedRunConfig {
    pub max_iterations: u32,
    pub render_gpu_id: Option<String>,
    pub render_vram_mb: u64,
    pub critic_gpu_id: Option<String>,
    pub critic_vram_mb: u64,
    pub prompt_node_id: String,
    pub prompt_input_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IterationOutcome {
    pub run_id: Uuid,
    pub stopped_early: bool,
    pub passed: bool,
    pub iterations_run: u32,
    pub best_score: u8,
    pub saved_workflow_path: Option<PathBuf>,
    pub finalist_assets: Vec<AssetRecord>,
    #[serde(skip)]
    pub finalist_pngs: Vec<(String, u8, Vec<u8>)>,
    pub verdicts: Vec<CritiqueVerdict>,
}

#[derive(Debug, Error)]
pub enum LoopError {
    #[error("budgeted run requires max_iterations >= 1")]
    ZeroBudget,
    #[error("gpu lease error: {0}")]
    Gpu(#[from] GpuLeaseError),
    #[error("workflow architect error: {0}")]
    Architect(#[from] ArchitectError),
    #[error("render engine failed: {0}")]
    Render(String),
}

struct GpuGuard<'a> {
    broker: &'a dyn GpuLeasePort,
    lease_id: Uuid,
}

impl Drop for GpuGuard<'_> {
    fn drop(&mut self) {
        let _ = self.broker.release(self.lease_id);
    }
}

/// Runs the bounded dual-GPU autonomous iteration loop with zero VRAM reload thrashing.
#[allow(clippy::too_many_arguments)]
pub fn run_autonomous_iteration(
    brief: &CreativeBrief,
    base_workflow_path: &Path,
    copies_dir: &Path,
    catalog: &NodeCatalog,
    budget: &BudgetedRunConfig,
    gpu_broker: &dyn GpuLeasePort,
    renderer: &dyn RenderEnginePort,
    critic: &dyn VisualCriticPort,
    stop_flag: &Arc<AtomicBool>,
) -> Result<IterationOutcome, LoopError> {
    if budget.max_iterations == 0 {
        return Err(LoopError::ZeroBudget);
    }

    // Hold BOTH GPU leases steadily across all iteration rounds -> ZERO model reload thrashing!
    // 1. Resident 4B-8B Visual Critic on the 8 GB GPU.
    let critic_lease = gpu_broker.acquire(LeaseRequest {
        holder: "studio:visual-critic".into(),
        purpose: "4b-vlm-critic".into(),
        preferred_gpu_id: budget.critic_gpu_id.clone(),
        vram_mb: budget.critic_vram_mb,
        exclusive: false,
    })?;
    let _critic_guard = GpuGuard {
        broker: gpu_broker,
        lease_id: critic_lease.lease_id,
    };

    // 2. Exclusive ComfyUI render lease on the 16 GB GPU.
    let render_lease = gpu_broker.acquire(LeaseRequest {
        holder: "studio:comfyui".into(),
        purpose: brief.title.clone(),
        preferred_gpu_id: budget.render_gpu_id.clone(),
        vram_mb: budget.render_vram_mb,
        exclusive: true,
    })?;
    let _render_guard = GpuGuard {
        broker: gpu_broker,
        lease_id: render_lease.lease_id,
    };

    let run_id = Uuid::new_v4();
    let mut current_prompt = format!("{}, {}", brief.prompt_goal, brief.style_notes);
    let mut verdicts = Vec::new();
    let mut finalists: Vec<(u8, AssetRecord, PathBuf, Vec<u8>)> = Vec::new();
    let mut stopped_early = false;
    let mut passed = false;

    for iter in 1..=budget.max_iterations {
        if stop_flag.load(Ordering::SeqCst) {
            stopped_early = true;
            break;
        }

        // 1. Copy-on-edit + deterministic comfy-graph validation BEFORE touching ComfyUI.
        let (copy_path, graph) = edit_and_validate_copy(
            base_workflow_path,
            copies_dir,
            &[GraphEdit {
                node_id: budget.prompt_node_id.clone(),
                input_name: budget.prompt_input_name.clone(),
                value: serde_json::json!(current_prompt),
            }],
            catalog,
        )?;

        // 2. Render via ComfyUI on the exclusively leased 16 GB GPU.
        let img_bytes = renderer
            .render(&graph, iter)
            .map_err(LoopError::Render)?;

        let asset = AssetRecord {
            asset_id: Uuid::new_v4(),
            kind: AssetKind::Image,
            filename: format!("concept_run_{}_iter_{iter}.png", run_id.simple()),
            mime_type: "image/png".into(),
            size_bytes: img_bytes.len() as u64,
            sha256_hex: sha256_hex(&img_bytes),
            producer_id: "studio".into(),
            parent_asset_id: None,
            created_at: Utc::now(),
        };

        // 3. Evaluate on the resident 8 GB VLM Critic.
        let verdict = critic.evaluate(brief, iter, &img_bytes);
        finalists.push((verdict.score, asset, copy_path, img_bytes));
        if let Some(ref delta) = verdict.prompt_delta {
            current_prompt = format!("{current_prompt}, {delta}");
        }
        let iter_passed = verdict.passed || verdict.score >= brief.min_pass_score;
        verdicts.push(verdict);

        if iter_passed {
            passed = true;
            break;
        }
    }

    // Rank best finalists highest-score first and keep top 2.
    finalists.sort_by_key(|a| std::cmp::Reverse(a.0));
    let best_score = finalists.first().map(|f| f.0).unwrap_or(0);
    let saved_workflow_path = finalists.first().map(|f| f.2.clone());
    let mut finalist_assets = Vec::new();
    let mut finalist_pngs = Vec::new();
    for (score, asset, _wf, bytes) in finalists.into_iter().take(2) {
        finalist_pngs.push((asset.filename.clone(), score, bytes));
        finalist_assets.push(asset);
    }

    Ok(IterationOutcome {
        run_id,
        stopped_early,
        passed,
        iterations_run: verdicts.len() as u32,
        best_score,
        saved_workflow_path,
        finalist_assets,
        finalist_pngs,
        verdicts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use comfy_graph::{GraphNode, NodeInput, NodeSchema};
    use gpu_lease::{GpuDevice, GpuVendor, InMemoryGpuBroker};
    use std::collections::{BTreeMap, HashSet};

    struct MockComfy;
    impl RenderEnginePort for MockComfy {
        fn render(&self, _graph: &WorkflowGraph, iteration: u32) -> Result<Vec<u8>, String> {
            Ok(format!("rendered-frame-iter-{iteration}").into_bytes())
        }
    }

    struct ImprovingVlmCritic;
    impl VisualCriticPort for ImprovingVlmCritic {
        fn evaluate(&self, _brief: &CreativeBrief, iteration: u32, _img: &[u8]) -> CritiqueVerdict {
            let score = (60 + iteration * 15).min(100) as u8;
            CritiqueVerdict {
                iteration,
                score,
                passed: score >= 85,
                issues: if score < 85 {
                    vec!["boost atmospheric depth".into()]
                } else {
                    vec![]
                },
                prompt_delta: if score < 85 {
                    Some("volumetric fog, dramatic rim light".into())
                } else {
                    None
                },
                cfg_adjustment: None,
            }
        }
    }

    #[test]
    fn autonomous_dual_gpu_loop_iterates_passes_and_releases_both_gpu_leases() {
        let tmp = tempfile::tempdir().unwrap();
        let wf_path = tmp.path().join("base_concept.json");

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
        let catalog = NodeCatalog {
            schemas,
            installed_models: HashSet::from(["flux_dev.safetensors".into()]),
        };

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
                            ("text".into(), NodeInput::Literal(serde_json::json!("seed"))),
                        ]),
                    },
                ),
            ]),
        };
        let orig_bytes = serde_json::to_vec_pretty(&base).unwrap();
        std::fs::write(&wf_path, &orig_bytes).unwrap();

        let broker = InMemoryGpuBroker::new(vec![
            GpuDevice {
                id: "amd-0".into(),
                vendor: GpuVendor::Amd,
                name: "AMD 16GB".into(),
                total_vram_mb: 16384,
                reserved_headroom_mb: 1638,
            },
            GpuDevice {
                id: "nvidia-0".into(),
                vendor: GpuVendor::Nvidia,
                name: "RTX 2070 Super 8GB".into(),
                total_vram_mb: 8192,
                reserved_headroom_mb: 819,
            },
        ]);

        let brief = CreativeBrief {
            title: "Bioluminescent Forest".into(),
            prompt_goal: "concept art of an ancient bioluminescent forest".into(),
            style_notes: "painterly, cinematic".into(),
            aspect_ratio: "16:9".into(),
            min_pass_score: 85,
        };
        let budget = BudgetedRunConfig {
            max_iterations: 4,
            render_gpu_id: Some("amd-0".into()),
            render_vram_mb: 12288,
            critic_gpu_id: Some("nvidia-0".into()),
            critic_vram_mb: 4096,
            prompt_node_id: "2".into(),
            prompt_input_name: "text".into(),
        };

        let stop = Arc::new(AtomicBool::new(false));
        let out = run_autonomous_iteration(
            &brief,
            &wf_path,
            &tmp.path().join("copies"),
            &catalog,
            &budget,
            &broker,
            &MockComfy,
            &ImprovingVlmCritic,
            &stop,
        )
        .unwrap();

        // Passes on iteration 2 (score 90 >= 85), delivers finalists + copy, keeps original intact.
        assert!(out.passed);
        assert_eq!(out.iterations_run, 2);
        assert_eq!(out.best_score, 90);
        assert_eq!(out.finalist_assets.len(), 2);
        assert!(out.saved_workflow_path.unwrap().exists());
        assert_eq!(std::fs::read(&wf_path).unwrap(), orig_bytes);

        // Both GPU leases released cleanly on exit!
        assert!(broker.active_leases().is_empty());
    }
}

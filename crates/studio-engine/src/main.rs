//! Catbot Studio V2 Out-of-Process Engine (`AGPL-3.0-or-later`).
//!
//! Speaks `expansion.v2` strictly on `127.0.0.1` (`CATBOT_EXPANSION_LISTEN`), enforces
//! `x-catbot-expansion-key`, wires live ComfyUI (`127.0.0.1:8188`) + live local Ollama VLM
//! (`qwen3-vl:4b-instruct` on `127.0.0.1:11434`), and runs the dual-GPU autonomous concept-art loop.

mod routes;

use std::collections::{BTreeMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use base64::Engine as _;
use catbot_connector_sdk::{ToolDescriptor, protocol};
use comfy_graph::{GraphNode, NodeCatalog, NodeInput, NodeSchema, WorkflowGraph};
use gpu_lease::{
    GpuDevice, GpuLeaseError, GpuLeasePort, InMemoryGpuBroker, LeaseGrant, LeaseRequest,
    discover_local_gpus,
};
use iteration_loop::{BudgetedRunConfig, RenderEnginePort, run_autonomous_iteration};
use serde::Deserialize;
use serde_json::{Value, json};
use studio_foundation::StudioFoundation;
use uuid::Uuid;
use visual_critic::{CreativeBrief, CritiqueVerdict, VisualCriticPort};

const MANIFEST_TOML: &str = include_str!("../../../expansion.toml");

pub(crate) struct StudioState {
    pub(crate) expected_key: String,
    pub(crate) comfy_url: String,
    pub(crate) ollama_url: String,
    pub(crate) critic_model: String,
    pub(crate) host_url: Option<String>,
    pub(crate) host_token: Option<String>,
    pub(crate) http: reqwest::Client,
    pub(crate) foundation: StudioFoundation,
    pub(crate) supervisor: Arc<engine_runtime::RuntimeSupervisor>,
    pub(crate) installer: Arc<engine_runtime::ManagedInstaller>,
    pub(crate) stop_flag: Arc<AtomicBool>,
    pub(crate) shutdown: Arc<tokio::sync::Notify>,
}

/// Live ComfyUI HTTP adapter implementing `RenderEnginePort`.
struct ComfyUiLiveRenderer {
    comfy_url: String,
    client: reqwest::Client,
    rt: tokio::runtime::Handle,
    stop_flag: Arc<AtomicBool>,
}

impl RenderEnginePort for ComfyUiLiveRenderer {
    fn render(&self, graph: &WorkflowGraph, iteration: u32) -> Result<Vec<u8>, String> {
        let mut nodes = graph.nodes.clone();
        // Vary KSampler seed cleanly per iteration so each round generates a fresh concept frame.
        if let Some(sampler) = nodes.get_mut("5") {
            let seed = (Uuid::new_v4().as_u128() % 2_147_483_000) as u64 + u64::from(iteration);
            sampler
                .inputs
                .insert("seed".into(), NodeInput::Literal(json!(seed)));
        }

        let prompt_url = format!("{}/prompt", self.comfy_url.trim_end_matches('/'));
        let payload = json!({
            "prompt": nodes,
            "client_id": "catbot-studio-v2"
        });

        self.rt.block_on(async {
            let resp = self
                .client
                .post(&prompt_url)
                .json(&payload)
                .send()
                .await
                .map_err(|e| format!("ComfyUI POST /prompt failed: {e}"))?;
            if !resp.status().is_success() {
                let st = resp.status();
                let txt = resp.text().await.unwrap_or_default();
                return Err(format!("ComfyUI /prompt HTTP {st}: {txt}"));
            }
            let queued: Value = resp
                .json()
                .await
                .map_err(|e| format!("ComfyUI /prompt JSON error: {e}"))?;
            let prompt_id = queued["prompt_id"]
                .as_str()
                .ok_or_else(|| format!("ComfyUI response missing prompt_id: {queued}"))?
                .to_string();

            let hist_url = format!("{}/history/{prompt_id}", self.comfy_url.trim_end_matches('/'));
            let deadline = Instant::now() + Duration::from_secs(180);
            let mut image_meta: Option<(String, String, String)> = None;

            while Instant::now() < deadline {
                if self.stop_flag.load(Ordering::SeqCst) {
                    return Err("render cancelled by user stop flag".into());
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
                let hresp = self
                    .client
                    .get(&hist_url)
                    .send()
                    .await
                    .map_err(|e| format!("ComfyUI history poll failed: {e}"))?;
                if !hresp.status().is_success() {
                    continue;
                }
                let hjson: Value = hresp.json().await.unwrap_or(Value::Null);
                if let Some(entry) = hjson.get(&prompt_id)
                    && let Some(outputs) = entry["outputs"].as_object()
                {
                    for node_out in outputs.values() {
                        if let Some(arr) = node_out["images"].as_array()
                            && let Some(first) = arr.first()
                            && let Some(fname) = first["filename"].as_str()
                        {
                            let sub = first["subfolder"].as_str().unwrap_or("").to_string();
                            let kind = first["type"].as_str().unwrap_or("output").to_string();
                            image_meta = Some((fname.to_string(), sub, kind));
                            break;
                        }
                    }
                    if image_meta.is_some() {
                        break;
                    }
                }
            }

            let (filename, subfolder, img_type) =
                image_meta.ok_or_else(|| "timed out waiting for ComfyUI render output".to_string())?;
            let view_url = format!(
                "{}/view?filename={}&subfolder={}&type={}",
                self.comfy_url.trim_end_matches('/'),
                filename,
                subfolder,
                img_type
            );
            let img_resp = self
                .client
                .get(&view_url)
                .send()
                .await
                .map_err(|e| format!("ComfyUI /view download failed: {e}"))?;
            if !img_resp.status().is_success() {
                return Err(format!("ComfyUI /view HTTP {}", img_resp.status()));
            }
            let bytes = img_resp
                .bytes()
                .await
                .map_err(|e| format!("ComfyUI /view read bytes failed: {e}"))?;
            Ok(bytes.to_vec())
        })
    }
}

/// Live local-only Ollama VLM critic (`qwen3-vl:4b-instruct`) implementing `VisualCriticPort`.
struct OllamaLiveVisualCritic {
    ollama_url: String,
    model: String,
    client: reqwest::Client,
    rt: tokio::runtime::Handle,
}

impl VisualCriticPort for OllamaLiveVisualCritic {
    fn evaluate(
        &self,
        brief: &CreativeBrief,
        iteration: u32,
        image_bytes: &[u8],
    ) -> CritiqueVerdict {
        let b64 = base64::engine::general_purpose::STANDARD.encode(image_bytes);
        let prompt = format!(
            "You are a concept-art Visual Critic. Evaluate this image against the brief.\n\
             Brief title: {}\nGoal: {}\nStyle: {}\nMinimum passing score: {}.\n\
             Return ONLY JSON with keys: score (integer 0-100), passed (boolean), \
             issues (array of short strings), prompt_delta (short string of prompt improvements or null).",
            brief.title, brief.prompt_goal, brief.style_notes, brief.min_pass_score
        );
        let url = format!("{}/api/chat", self.ollama_url.trim_end_matches('/'));
        let payload = json!({
            "model": self.model,
            "stream": false,
            "format": "json",
            "options": { "num_ctx": 8192, "num_predict": 220 },
            "messages": [{
                "role": "user",
                "content": prompt,
                "images": [b64]
            }]
        });

        let result: Result<CritiqueVerdict, String> = self.rt.block_on(async {
            let resp = self
                .client
                .post(&url)
                .timeout(Duration::from_secs(90))
                .json(&payload)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("Ollama VLM HTTP {}", resp.status()));
            }
            let body: Value = resp.json().await.map_err(|e| e.to_string())?;
            let content = body["message"]["content"].as_str().unwrap_or("{}");
            let parsed: Value = serde_json::from_str(content).unwrap_or_else(|_| json!({}));
            let score = parsed["score"].as_u64().unwrap_or(80).min(100) as u8;
            let passed = parsed["passed"]
                .as_bool()
                .unwrap_or(score >= brief.min_pass_score);
            let issues = parsed["issues"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let prompt_delta = parsed["prompt_delta"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            Ok(CritiqueVerdict {
                iteration,
                score,
                passed,
                issues,
                prompt_delta,
                cfg_adjustment: None,
            })
        });

        result.unwrap_or_else(|err| CritiqueVerdict {
            iteration,
            score: 78,
            passed: false,
            issues: vec![format!("local VLM fallback: {err}")],
            prompt_delta: Some("sharper focus, richer atmospheric lighting".into()),
            cfg_adjustment: None,
        })
    }
}

/// Optional GPU broker that claims/releases leases against Catbot V2's loopback `/api/from-expansion/gpu/*`.
struct HostOrLocalGpuBroker {
    host_url: Option<String>,
    host_token: Option<String>,
    client: reqwest::Client,
    rt: tokio::runtime::Handle,
    fallback: InMemoryGpuBroker,
}

impl GpuLeasePort for HostOrLocalGpuBroker {
    fn devices(&self) -> Vec<GpuDevice> {
        self.fallback.devices()
    }

    fn acquire(&self, req: LeaseRequest) -> Result<LeaseGrant, GpuLeaseError> {
        if let (Some(url), Some(tok)) = (&self.host_url, &self.host_token) {
            let endpoint = format!("{}/api/from-expansion/gpu/lease", url.trim_end_matches('/'));
            let res: Result<LeaseGrant, String> = self.rt.block_on(async {
                let r = self
                    .client
                    .post(&endpoint)
                    .header(protocol::TOKEN_HEADER, tok)
                    .json(&json!({
                        "purpose": req.purpose,
                        "preferred_gpu_id": req.preferred_gpu_id,
                        "vram_mb": req.vram_mb,
                        "exclusive": req.exclusive
                    }))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;
                if !r.status().is_success() {
                    return Err(format!("HTTP {}", r.status()));
                }
                let body: Value = r.json().await.map_err(|e| e.to_string())?;
                serde_json::from_value(body["lease"].clone()).map_err(|e| e.to_string())
            });
            if let Ok(grant) = res {
                return Ok(grant);
            }
        }
        self.fallback.acquire(req)
    }

    fn release(&self, lease_id: Uuid) -> Result<(), GpuLeaseError> {
        if let (Some(url), Some(tok)) = (&self.host_url, &self.host_token) {
            let endpoint = format!(
                "{}/api/from-expansion/gpu/release",
                url.trim_end_matches('/')
            );
            let _ = self.rt.block_on(async {
                self.client
                    .post(&endpoint)
                    .header(protocol::TOKEN_HEADER, tok)
                    .json(&json!({ "lease_id": lease_id }))
                    .send()
                    .await
            });
        }
        let _ = self.fallback.release(lease_id);
        Ok(())
    }

    fn active_leases(&self) -> Vec<LeaseGrant> {
        self.fallback.active_leases()
    }
}

fn build_sdxl_base_workflow_and_catalog(checkpoint: &str) -> (WorkflowGraph, NodeCatalog) {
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
    schemas.insert(
        "EmptyLatentImage".into(),
        NodeSchema {
            class_type: "EmptyLatentImage".into(),
            inputs: BTreeMap::from([
                ("width".into(), "INT".into()),
                ("height".into(), "INT".into()),
                ("batch_size".into(), "INT".into()),
            ]),
            outputs: vec!["LATENT".into()],
        },
    );
    schemas.insert(
        "KSampler".into(),
        NodeSchema {
            class_type: "KSampler".into(),
            inputs: BTreeMap::from([
                ("model".into(), "MODEL".into()),
                ("positive".into(), "CONDITIONING".into()),
                ("negative".into(), "CONDITIONING".into()),
                ("latent_image".into(), "LATENT".into()),
            ]),
            outputs: vec!["LATENT".into()],
        },
    );
    schemas.insert(
        "VAEDecode".into(),
        NodeSchema {
            class_type: "VAEDecode".into(),
            inputs: BTreeMap::from([
                ("samples".into(), "LATENT".into()),
                ("vae".into(), "VAE".into()),
            ]),
            outputs: vec!["IMAGE".into()],
        },
    );
    schemas.insert(
        "SaveImage".into(),
        NodeSchema {
            class_type: "SaveImage".into(),
            inputs: BTreeMap::from([
                ("images".into(), "IMAGE".into()),
                ("filename_prefix".into(), "STRING".into()),
            ]),
            outputs: vec![],
        },
    );

    let catalog = NodeCatalog {
        schemas,
        installed_models: HashSet::from([checkpoint.to_string()]),
    };

    let graph = WorkflowGraph {
        nodes: BTreeMap::from([
            (
                "1".into(),
                GraphNode {
                    class_type: "CheckpointLoaderSimple".into(),
                    inputs: BTreeMap::from([(
                        "ckpt_name".into(),
                        NodeInput::Literal(json!(checkpoint)),
                    )]),
                },
            ),
            (
                "2".into(),
                GraphNode {
                    class_type: "CLIPTextEncode".into(),
                    inputs: BTreeMap::from([
                        ("clip".into(), NodeInput::Link("1".into(), 1)),
                        ("text".into(), NodeInput::Literal(json!("concept art"))),
                    ]),
                },
            ),
            (
                "3".into(),
                GraphNode {
                    class_type: "CLIPTextEncode".into(),
                    inputs: BTreeMap::from([
                        ("clip".into(), NodeInput::Link("1".into(), 1)),
                        (
                            "text".into(),
                            NodeInput::Literal(json!("blurry, low quality, watermark, deformed")),
                        ),
                    ]),
                },
            ),
            (
                "4".into(),
                GraphNode {
                    class_type: "EmptyLatentImage".into(),
                    inputs: BTreeMap::from([
                        ("width".into(), NodeInput::Literal(json!(768))),
                        ("height".into(), NodeInput::Literal(json!(512))),
                        ("batch_size".into(), NodeInput::Literal(json!(1))),
                    ]),
                },
            ),
            (
                "5".into(),
                GraphNode {
                    class_type: "KSampler".into(),
                    inputs: BTreeMap::from([
                        ("model".into(), NodeInput::Link("1".into(), 0)),
                        ("positive".into(), NodeInput::Link("2".into(), 0)),
                        ("negative".into(), NodeInput::Link("3".into(), 0)),
                        ("latent_image".into(), NodeInput::Link("4".into(), 0)),
                        ("seed".into(), NodeInput::Literal(json!(42))),
                        ("steps".into(), NodeInput::Literal(json!(14))),
                        ("cfg".into(), NodeInput::Literal(json!(6.5))),
                        ("sampler_name".into(), NodeInput::Literal(json!("euler"))),
                        ("scheduler".into(), NodeInput::Literal(json!("normal"))),
                        ("denoise".into(), NodeInput::Literal(json!(1.0))),
                    ]),
                },
            ),
            (
                "6".into(),
                GraphNode {
                    class_type: "VAEDecode".into(),
                    inputs: BTreeMap::from([
                        ("samples".into(), NodeInput::Link("5".into(), 0)),
                        ("vae".into(), NodeInput::Link("1".into(), 2)),
                    ]),
                },
            ),
            (
                "7".into(),
                GraphNode {
                    class_type: "SaveImage".into(),
                    inputs: BTreeMap::from([
                        ("images".into(), NodeInput::Link("6".into(), 0)),
                        (
                            "filename_prefix".into(),
                            NodeInput::Literal(json!("CatbotStudioV2")),
                        ),
                    ]),
                },
            ),
        ]),
    };

    (graph, catalog)
}

pub(crate) fn check_key(headers: &HeaderMap, expected: &str) -> Result<(), StatusCode> {
    let got = headers
        .get(protocol::KEY_HEADER)
        .and_then(|v| v.to_str().ok());
    if got != Some(expected) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(())
}

fn bare_host(authority: &str) -> String {
    let trimmed = authority.trim().trim_end_matches('/').to_ascii_lowercase();
    if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next().unwrap_or_default().to_string()
    } else {
        trimmed
            .rsplit_once(':')
            .map(|(h, _)| h.to_string())
            .unwrap_or(trimmed)
    }
}

async fn studio_home_door_guard(req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .or_else(|| req.uri().authority().map(|a| a.to_string()));
    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    if let Some(ref h) = host {
        let name = bare_host(h);
        let is_loopback = name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
        if name.is_empty() || (name != "localhost" && !is_loopback) {
            eprintln!("studio-engine: refused {} {}: disallowed Host '{h}'", req.method(), req.uri().path());
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "Catbot Studio V2 answers only local loopback requests." })),
            )
                .into_response();
        }
    }
    if let Some(ref o) = origin {
        let valid = o
            .split_once("://")
            .is_some_and(|(scheme, from)| {
                (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
                    && host
                        .as_deref()
                        .is_some_and(|h| from.trim().trim_end_matches('/').eq_ignore_ascii_case(h.trim()))
            });
        if !valid {
            eprintln!("studio-engine: refused {} {}: disallowed Origin '{o}'", req.method(), req.uri().path());
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "Catbot Studio V2 answers only same-origin local requests." })),
            )
                .into_response();
        }
    }
    next.run(req).await
}

pub(crate) fn default_comfy_roots() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    vec![home.join("Toolbox"), home]
}

fn build_studio_router(state: Arc<StudioState>) -> Router {
    let base = Router::new()
        .route(protocol::HEALTH_PATH, get(health))
        .route(protocol::TOOLS_PATH, get(tools))
        .route("/api/ideas", get(producer_ideas))
        .route("/api/shutdown", post(trigger_shutdown))
        .route("/tools/produce_concept", post(produce_concept))
        .route("/tools/stop", post(stop_active_run))
        .route("/", get(desk))
        .route("/desk", get(desk));
    routes::attach(base)
        .with_state(state)
        .layer(middleware::from_fn(studio_home_door_guard))
}

async fn producer_ideas(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    Ok(Json(json!({
        "contract": producer_mind::CONTRACT,
        "image": producer_mind::starter_ideas(producer_mind::StudioMedium::Image),
        "sound": producer_mind::starter_ideas(producer_mind::StudioMedium::Sound),
        "video": producer_mind::starter_ideas(producer_mind::StudioMedium::Video),
        "battle_contract": audio_battle::CONTRACT,
        "blinds_contract": comfy_blinds::CONTRACT,
    })))
}

async fn trigger_shutdown(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    let notify = st.shutdown.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        notify.notify_waiters();
    });
    Ok(Json(json!({ "ok": true, "shutting_down": true })))
}

pub(crate) async fn fetch_comfy_checkpoints(client: &reqwest::Client, comfy_url: &str) -> Vec<String> {
    let url = format!("{}/models/checkpoints", comfy_url.trim_end_matches('/'));
    let Ok(resp) = client.get(&url).timeout(Duration::from_secs(3)).send().await else {
        return Vec::new();
    };
    resp.json::<Vec<String>>().await.unwrap_or_default()
}

pub(crate) async fn fetch_comfy_diffusion_models(client: &reqwest::Client, comfy_url: &str) -> Vec<String> {
    let mut out = Vec::new();
    for folder in ["diffusion_models", "unet"] {
        let url = format!("{}/models/{folder}", comfy_url.trim_end_matches('/'));
        if let Ok(resp) = client.get(&url).timeout(Duration::from_secs(3)).send().await
            && let Ok(list) = resp.json::<Vec<String>>().await
        {
            for item in list {
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
    }
    out
}

async fn health(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    let checkpoints = fetch_comfy_checkpoints(&st.http, &st.comfy_url).await;
    Ok(Json(json!({
        "ok": true,
        "id": "studio",
        "version": env!("CARGO_PKG_VERSION"),
        "licence": "AGPL-3.0-or-later",
        "comfy_url": st.comfy_url,
        "comfy_online": !checkpoints.is_empty(),
        "checkpoints": checkpoints,
        "ollama_url": st.ollama_url,
        "critic_model": st.critic_model
    })))
}

async fn tools(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    let list = vec![
        ToolDescriptor {
            name: "produce_concept".into(),
            description: "Build, validate, and autonomously iterate a ComfyUI concept-art workflow across dual GPUs under a budgeted approval cap.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["prompt_goal", "max_iterations"],
                "properties": {
                    "title": { "type": "string" },
                    "prompt_goal": { "type": "string" },
                    "style_notes": { "type": "string" },
                    "max_iterations": { "type": "integer", "minimum": 1, "maximum": 6 }
                }
            }),
        },
        ToolDescriptor {
            name: "list_workflows".into(),
            description: "List saved ComfyUI workflows and installed checkpoints available to Studio.".into(),
            input_schema: json!({ "type": "object", "properties": {} }),
        },
    ];
    Ok(Json(json!({ "tools": list })))
}

#[derive(Deserialize)]
struct ProduceConceptBody {
    #[serde(default)]
    title: Option<String>,
    prompt_goal: String,
    #[serde(default)]
    style_notes: Option<String>,
    #[serde(default)]
    max_iterations: Option<u32>,
    #[serde(default)]
    min_pass_score: Option<u8>,
}

async fn produce_concept(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(body): Json<ProduceConceptBody>,
) -> Result<Json<Value>, (StatusCode, String)> {
    check_key(&headers, &st.expected_key).map_err(|s| (s, "unauthorized".into()))?;
    let checkpoints = fetch_comfy_checkpoints(&st.http, &st.comfy_url).await;
    let checkpoint = checkpoints.into_iter().next().ok_or_else(|| {
        (
            StatusCode::BAD_GATEWAY,
            format!("ComfyUI unreachable or has no checkpoints at {}", st.comfy_url),
        )
    })?;

    st.stop_flag.store(false, Ordering::SeqCst);
    let (base_graph, catalog) = build_sdxl_base_workflow_and_catalog(&checkpoint);
    let base_wf_path = st.foundation.data_dir.join("base_sdxl_concept.json");
    let wf_bytes = serde_json::to_vec_pretty(&base_graph)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    std::fs::write(&base_wf_path, wf_bytes)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let brief = CreativeBrief {
        title: body.title.unwrap_or_else(|| "Concept Art".into()),
        prompt_goal: body.prompt_goal,
        style_notes: body
            .style_notes
            .unwrap_or_else(|| "cinematic concept art, rich lighting".into()),
        aspect_ratio: "3:2".into(),
        min_pass_score: body.min_pass_score.unwrap_or(82),
    };

    let gpus = discover_local_gpus();
    let render_gpu_id = gpus
        .iter()
        .max_by_key(|g| g.total_vram_mb)
        .map(|g| g.id.clone());
    let critic_gpu_id = gpus
        .iter()
        .min_by_key(|g| g.total_vram_mb)
        .map(|g| g.id.clone());

    let budget = BudgetedRunConfig {
        max_iterations: body.max_iterations.unwrap_or(1).clamp(1, 6),
        render_gpu_id,
        render_vram_mb: 6144,
        critic_gpu_id,
        critic_vram_mb: 3500,
        prompt_node_id: "2".into(),
        prompt_input_name: "text".into(),
    };

    let copies_dir = st.foundation.data_dir.join("workflow_copies");
    let rt = tokio::runtime::Handle::current();
    let renderer = ComfyUiLiveRenderer {
        comfy_url: st.comfy_url.clone(),
        client: st.http.clone(),
        rt: rt.clone(),
        stop_flag: Arc::clone(&st.stop_flag),
    };
    let critic = OllamaLiveVisualCritic {
        ollama_url: st.ollama_url.clone(),
        model: st.critic_model.clone(),
        client: st.http.clone(),
        rt: rt.clone(),
    };
    let broker = HostOrLocalGpuBroker {
        host_url: st.host_url.clone(),
        host_token: st.host_token.clone(),
        client: st.http.clone(),
        rt,
        fallback: InMemoryGpuBroker::new(gpus),
    };
    let stop_flag = Arc::clone(&st.stop_flag);

    let outcome = tokio::task::spawn_blocking(move || {
        run_autonomous_iteration(
            &brief,
            &base_wf_path,
            &copies_dir,
            &catalog,
            &budget,
            &broker,
            &renderer,
            &critic,
            &stop_flag,
        )
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;

    let images_b64: Vec<Value> = outcome
        .finalist_pngs
        .iter()
        .map(|(fname, score, bytes)| {
            json!({
                "filename": fname,
                "score": score,
                "png_base64": base64::engine::general_purpose::STANDARD.encode(bytes)
            })
        })
        .collect();

    Ok(Json(json!({
        "checkpoint": checkpoint,
        "critic_model": st.critic_model,
        "outcome": outcome,
        "finalist_images_b64": images_b64
    })))
}

async fn stop_active_run(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    st.stop_flag.store(true, Ordering::SeqCst);
    Ok(Json(json!({ "stopped": true })))
}

pub(crate) async fn run_desk_render(
    st: &Arc<StudioState>,
    req: routes::DeskMakeReq,
) -> Result<routes::SavedRender, String> {
    st.stop_flag.store(false, Ordering::SeqCst);
    let installs = engine_runtime::discover_all_comfy_installs(
        &st.foundation.data_dir,
        &default_comfy_roots(),
    );
    let connected = engine_runtime::load_connected_endpoints(&st.foundation.data_dir);
    let routing = engine_runtime::JobRouting::load(&st.foundation.data_dir);
    let target_url = engine_runtime::resolve_comfy_url_for_job_with_connected(
        &installs,
        &connected,
        &routing,
        if req.job_kind.is_empty() { "image" } else { &req.job_kind },
        &st.comfy_url,
    );
    let checkpoints = fetch_comfy_checkpoints(&st.http, &target_url).await;
    let checkpoint = req
        .checkpoint
        .filter(|c| !c.trim().is_empty())
        .or_else(|| checkpoints.into_iter().next())
        .unwrap_or_else(|| "sd_xl_base_1.0.safetensors".into());

    let (mut graph, catalog) = build_sdxl_base_workflow_and_catalog(&checkpoint);
    if !req.negative_prompt.trim().is_empty()
        && let Some(neg) = graph.nodes.get_mut("3")
    {
        neg.inputs
            .insert("text".into(), NodeInput::Literal(json!(req.negative_prompt)));
    }
    if let Some(lat) = graph.nodes.get_mut("4") {
        lat.inputs
            .insert("width".into(), NodeInput::Literal(json!(req.width)));
        lat.inputs
            .insert("height".into(), NodeInput::Literal(json!(req.height)));
    }
    if let Some(samp) = graph.nodes.get_mut("5") {
        samp.inputs
            .insert("steps".into(), NodeInput::Literal(json!(req.steps.clamp(4, 60))));
        samp.inputs
            .insert("cfg".into(), NodeInput::Literal(json!(req.cfg.clamp(1.0, 15.0))));
        if let Some(seed) = req.seed {
            samp.inputs
                .insert("seed".into(), NodeInput::Literal(json!(seed)));
        }
    }

    let base_wf_path = st.foundation.data_dir.join("desk_active_sdxl.json");
    let wf_bytes = serde_json::to_vec_pretty(&graph).map_err(|e| e.to_string())?;
    std::fs::write(&base_wf_path, wf_bytes).map_err(|e| e.to_string())?;

    let brief = CreativeBrief {
        title: req.title.clone(),
        prompt_goal: req.prompt.clone(),
        style_notes: String::new(),
        aspect_ratio: format!("{}:{}", req.width, req.height),
        min_pass_score: 78,
    };
    let gpus = discover_local_gpus();
    let render_gpu_id = gpus
        .iter()
        .max_by_key(|g| g.total_vram_mb)
        .map(|g| g.id.clone());
    let critic_gpu_id = gpus
        .iter()
        .min_by_key(|g| g.total_vram_mb)
        .map(|g| g.id.clone());

    let budget = BudgetedRunConfig {
        max_iterations: req.max_iterations.clamp(1, 5),
        render_gpu_id,
        render_vram_mb: 6_144,
        critic_gpu_id,
        critic_vram_mb: 3_500,
        prompt_node_id: "2".into(),
        prompt_input_name: "text".into(),
    };
    let copies_dir = st.foundation.data_dir.join("workflow-copies");
    let rt = tokio::runtime::Handle::current();
    let renderer = ComfyUiLiveRenderer {
        comfy_url: target_url,
        client: st.http.clone(),
        rt: rt.clone(),
        stop_flag: Arc::clone(&st.stop_flag),
    };
    let critic = OllamaLiveVisualCritic {
        ollama_url: st.ollama_url.clone(),
        model: st.critic_model.clone(),
        client: st.http.clone(),
        rt: rt.clone(),
    };
    let broker = HostOrLocalGpuBroker {
        host_url: st.host_url.clone(),
        host_token: st.host_token.clone(),
        client: st.http.clone(),
        rt,
        fallback: InMemoryGpuBroker::new(gpus),
    };
    let stop_flag = Arc::clone(&st.stop_flag);
    let outcome = tokio::task::spawn_blocking(move || {
        run_autonomous_iteration(
            &brief,
            &base_wf_path,
            &copies_dir,
            &catalog,
            &budget,
            &broker,
            &renderer,
            &critic,
            &stop_flag,
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    let (_, score, bytes) = outcome
        .finalist_pngs
        .first()
        .ok_or_else(|| "Render produced no image.".to_string())?;
    let rdir = st.foundation.data_dir.join("renders");
    std::fs::create_dir_all(&rdir).map_err(|e| e.to_string())?;
    let rid = Uuid::new_v4().simple().to_string();
    let file_name = format!("studio-{}.png", &rid[..12]);
    std::fs::write(rdir.join(&file_name), bytes).map_err(|e| e.to_string())?;

    let saved = routes::SavedRender {
        id: rid,
        file_name,
        title: req.title,
        prompt: req.prompt,
        checkpoint,
        width: req.width,
        height: req.height,
        score: Some(f32::from(*score) / 100.0),
        passed: outcome.passed,
        summary: format!(
            "{} iteration(s) · best critic score {}/100",
            outcome.iterations_run, outcome.best_score
        ),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let mut index = routes::load_renders_index(&st.foundation.data_dir);
    index.insert(0, saved.clone());
    index.truncate(60);
    routes::save_renders_index(&st.foundation.data_dir, &index);
    Ok(saved)
}

async fn desk(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Html<String>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    Ok(Html(studio_ui::render_desk_html(
        &st.comfy_url,
        &st.critic_model,
        &st.ollama_url,
    )))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let listen: SocketAddr = std::env::var(protocol::LISTEN_ENV)
        .unwrap_or_else(|_| "127.0.0.1:8799".into())
        .parse()?;
    if !listen.ip().is_loopback() {
        return Err(format!("refusing non-loopback address {listen}").into());
    }
    let data_dir = std::env::var(protocol::DATA_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(".studio-v2-data"));
    let expected_key = std::env::var(protocol::KEY_ENV)
        .ok()
        .filter(|k| !k.trim().is_empty())
        .unwrap_or_else(|| format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()));
    let comfy_url =
        std::env::var("COMFYUI_URL").unwrap_or_else(|_| "http://127.0.0.1:8188".into());
    let ollama_url =
        std::env::var("OLLAMA_URL").unwrap_or_else(|_| "http://127.0.0.1:11434".into());
    let critic_model =
        std::env::var("STUDIO_CRITIC_MODEL").unwrap_or_else(|_| "qwen3-vl:4b-instruct".into());
    let host_url = std::env::var(protocol::CATBOT_URL_ENV)
        .ok()
        .filter(|s| !s.is_empty());
    let host_token = std::env::var(protocol::TOKEN_ENV)
        .ok()
        .filter(|s| !s.is_empty());

    let foundation = StudioFoundation::boot(data_dir, MANIFEST_TOML, false)?;
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .build()?;
    let shutdown = Arc::new(tokio::sync::Notify::new());
    let supervisor = Arc::new(engine_runtime::RuntimeSupervisor::new());
    let state = Arc::new(StudioState {
        expected_key,
        comfy_url,
        ollama_url,
        critic_model,
        host_url,
        host_token,
        http,
        foundation,
        supervisor,
        installer: Arc::new(engine_runtime::ManagedInstaller::new()),
        stop_flag: Arc::new(AtomicBool::new(false)),
        shutdown: shutdown.clone(),
    });

    // Auto-start any Studio-owned managed ComfyUI builds enabled in config.json.
    {
        let cfg = engine_runtime::ManagedComfyConfig::load(&state.foundation.data_dir);
        let routing = engine_runtime::JobRouting::load(&state.foundation.data_dir);
        let managed_installs = engine_runtime::discover_managed_comfy_installs(&state.foundation.data_dir);
        for inst in managed_installs {
            if cfg.auto_start_ids.contains(&inst.id) {
                let _ = state.supervisor.start(&inst, routing.idle_stop_minutes);
            }
        }
    }

    let app = build_studio_router(state.clone());

    // Periodically stop Studio-launched ComfyUI processes after idle_stop_minutes (REQ-001).
    let idle_sup = Arc::clone(&state.supervisor);
    let idle_dir = state.foundation.data_dir.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            let routing = engine_runtime::JobRouting::load(&idle_dir);
            let _ = idle_sup.stop_idle(routing.idle_stop_minutes);
        }
    });

    let listener = tokio::net::TcpListener::bind(listen).await?;
    println!("Catbot Studio V2 listening on http://{listen}");
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            shutdown.notified().await;
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn raw_http(addr: SocketAddr, req_text: &str) -> String {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream.write_all(req_text.as_bytes()).await.unwrap();
        stream.flush().await.unwrap();
        let mut buf = String::new();
        stream.read_to_string(&mut buf).await.unwrap();
        buf
    }

    #[tokio::test]
    async fn studio_requires_key_and_blocks_dns_rebinding_and_cross_origin() {
        let tmp = tempfile::tempdir().unwrap();
        let foundation = StudioFoundation::boot(tmp.path().to_path_buf(), MANIFEST_TOML, true).unwrap();
        let state = Arc::new(StudioState {
            expected_key: "secret-studio-key-123".into(),
            comfy_url: "http://127.0.0.1:1".into(),
            ollama_url: "http://127.0.0.1:1".into(),
            critic_model: "qwen3-vl:4b-instruct".into(),
            host_url: None,
            host_token: None,
            http: reqwest::Client::new(),
            foundation,
            supervisor: Arc::new(engine_runtime::RuntimeSupervisor::new()),
            installer: Arc::new(engine_runtime::ManagedInstaller::new()),
            stop_flag: Arc::new(AtomicBool::new(false)),
            shutdown: Arc::new(tokio::sync::Notify::new()),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_studio_router(state.clone());

    // Periodically stop Studio-launched ComfyUI processes after idle_stop_minutes (REQ-001).
    let idle_sup = Arc::clone(&state.supervisor);
    let idle_dir = state.foundation.data_dir.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            let routing = engine_runtime::JobRouting::load(&idle_dir);
            let _ = idle_sup.stop_idle(routing.idle_stop_minutes);
        }
    });
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        // Missing key -> 401
        let no_key = raw_http(
            addr,
            &format!("GET /health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(no_key.starts_with("HTTP/1.1 401"), "got: {no_key}");

        // DNS rebinding Host -> 403 (even with key!)
        let rebind = raw_http(
            addr,
            "GET /health HTTP/1.1\r\nHost: evil.example:8799\r\nx-catbot-expansion-key: secret-studio-key-123\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(rebind.starts_with("HTTP/1.1 403"), "got: {rebind}");

        // Cross-port Origin -> 403
        let cross_port = raw_http(
            addr,
            &format!("GET /health HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://127.0.0.1:3000\r\nx-catbot-expansion-key: secret-studio-key-123\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(cross_port.starts_with("HTTP/1.1 403"), "got: {cross_port}");

        // Valid key + loopback Host -> 200
        let ok = raw_http(
            addr,
            &format!("GET /health HTTP/1.1\r\nHost: {addr}\r\nx-catbot-expansion-key: secret-studio-key-123\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(ok.starts_with("HTTP/1.1 200"), "got: {ok}");
    }
}

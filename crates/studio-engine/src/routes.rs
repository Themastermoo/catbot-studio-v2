//! Studio V2 REST API & ComfyUI Editor Door routes (`/api/*`, `/comfy-door/*`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use audio_battle::{
    BattleRecord, BattleRoundSpec, RapperConfig, default_roster, load_battle_setup, load_battles,
    save_battle_setup, save_battles, summarize_verse_check, voice_similarity_warning,
};
use axum::body::{Body, to_bytes};
use axum::extract::{Path as AxumPath, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use base64::Engine as _;
use chrono::Utc;
use comfy_blinds::{apply_blind_values, extract_blind_controls, inject_hands_into_html, save_input_picture};
use engine_runtime::{
    GpuBackend, JobRouting, ManagedComfyConfig, default_toolbox_models_dir,
    discover_all_comfy_installs, load_connected_endpoints, managed_base_dir, managed_models_dir,
    remove_connected_endpoint, resolve_comfy_url_for_job_with_connected,
    sync_managed_base_and_paths, upsert_connected_endpoint,
};
use model_vault::{
    ModelKind, free_disk_bytes, import_from_downloads, is_nsfw_model, scan_comfy_models,
    scan_downloads_safetensors, scan_models_dir,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;
use workflow_architect::{import_workflow_bytes, list_workflows, parse_workflow_json};

use crate::{
    StudioState, check_key, default_comfy_roots, fetch_comfy_checkpoints,
    fetch_comfy_diffusion_models, run_desk_render,
};

const MAX_UPLOAD_BYTES: usize = 24 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedRender {
    pub id: String,
    pub file_name: String,
    pub title: String,
    pub prompt: String,
    pub checkpoint: String,
    pub width: u32,
    pub height: u32,
    pub score: Option<f32>,
    pub passed: bool,
    pub summary: String,
    pub created_at: String,
}

pub fn attach(router: Router<Arc<StudioState>>) -> Router<Arc<StudioState>> {
    router
        .route("/api/runtime", get(runtime_info))
        .route("/api/runtime/routing", axum::routing::put(save_routing))
        .route("/api/runtime/managed/status", get(managed_status))
        .route("/api/runtime/managed/install", post(install_managed_comfy))
        .route("/api/runtime/managed/share-models", axum::routing::put(set_share_toolbox_models))
        .route("/api/runtime/connect", post(connect_external_comfy))
        .route("/api/runtime/connect/{id}", axum::routing::delete(disconnect_external_comfy))
        .route("/api/runtime/{id}/start", post(start_comfy))
        .route("/api/runtime/{id}/stop", post(stop_comfy))
        .route("/api/models", get(local_models_info))
        .route("/api/models/import-local", post(import_local_model))
        .route("/api/models/hf-search", get(hf_search))
        .route("/api/workflows", get(get_workflows))
        .route("/api/workflows/read", get(read_workflow))
        .route("/api/workflows/import", post(import_workflow))
        .route("/api/workflows/copy-edit", post(copy_edit_workflow))
        .route("/api/renders", get(list_renders))
        .route("/api/renders/{file}", get(get_render_file))
        .route("/api/desk/make", post(desk_make))
        .route("/api/input-picture", post(upload_input_picture))
        .route("/api/producer/say", post(producer_say))
        .route("/api/battles", get(get_battles))
        .route("/api/battles/options", get(get_battle_options))
        .route("/api/battles/setup", axum::routing::put(put_battle_setup))
        .route("/api/battles/start", post(start_battle))
        .route("/comfy-door", any(comfy_door_root))
        .route("/comfy-door/", any(comfy_door_root))
        .route("/comfy-door/{*rest}", any(comfy_door_subpath))
}

fn renders_dir(st: &StudioState) -> PathBuf {
    st.foundation.data_dir.join("renders")
}

fn copies_dir(st: &StudioState) -> PathBuf {
    st.foundation.data_dir.join("workflow-copies")
}

fn starter_workflows_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../workflows")
}

pub fn load_renders_index(data_dir: &Path) -> Vec<SavedRender> {
    std::fs::read_to_string(data_dir.join("renders.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_renders_index(data_dir: &Path, list: &[SavedRender]) {
    let _ = std::fs::create_dir_all(data_dir);
    if let Ok(bytes) = serde_json::to_vec_pretty(list) {
        let _ = std::fs::write(data_dir.join("renders.json"), bytes);
    }
}

async fn probe_comfy_version(client: &reqwest::Client, url: &str) -> (bool, Option<String>) {
    let target = format!("{}/system_stats", url.trim_end_matches('/'));
    match client.get(&target).timeout(Duration::from_millis(700)).send().await {
        Ok(r) if r.status().is_success() => {
            let v: Value = r.json().await.unwrap_or(Value::Null);
            let ver = v["system"]["comfyui_version"].as_str().map(str::to_string);
            (true, ver)
        }
        _ => (false, None),
    }
}

async fn runtime_info(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    let installs = discover_all_comfy_installs(&st.foundation.data_dir, &default_comfy_roots());
    let connected = load_connected_endpoints(&st.foundation.data_dir);
    let routing = JobRouting::load(&st.foundation.data_dir);
    let mut active_url =
        resolve_comfy_url_for_job_with_connected(&installs, &connected, &routing, "image", &st.comfy_url);

    let mut out = Vec::new();
    let mut first_online_url: Option<String> = None;
    let mut active_is_online = false;
    for inst in &installs {
        let url = format!("http://127.0.0.1:{}", inst.default_port);
        let (online, comfy_version) = probe_comfy_version(&st.http, &url).await;
        if online {
            if url == active_url {
                active_is_online = true;
            }
            if first_online_url.is_none() {
                first_online_url = Some(url.clone());
            }
        }
        out.push(json!({
            "id": inst.id,
            "name": inst.name,
            "root_dir": inst.root_dir,
            "backend": inst.backend,
            "default_port": inst.default_port,
            "url": url,
            "online": online,
            "comfy_version": comfy_version,
            "studio_owned": inst.studio_owned,
            "managed_by_studio": st.supervisor.is_managed_running(&inst.id),
        }));
    }
    let mut connected_out = Vec::new();
    for ep in &connected {
        let (online, comfy_version) = probe_comfy_version(&st.http, &ep.url).await;
        if online {
            if ep.url == active_url {
                active_is_online = true;
            }
            if first_online_url.is_none() {
                first_online_url = Some(ep.url.clone());
            }
        }
        connected_out.push(json!({
            "id": ep.id,
            "name": ep.name,
            "url": ep.url,
            "backend": ep.backend,
            "online": online,
            "comfy_version": comfy_version,
        }));
    }
    if !active_is_online && let Some(up) = first_online_url {
        active_url = up;
    }
    let live_checkpoints = fetch_comfy_checkpoints(&st.http, &active_url).await;
    let live_diffusion_models = fetch_comfy_diffusion_models(&st.http, &active_url).await;
    let managed_cfg = ManagedComfyConfig::load(&st.foundation.data_dir);
    let gpus = gpu_lease::discover_local_gpus();
    Ok(Json(json!({
        "contract": engine_runtime::CONTRACT,
        "active_comfy_url": active_url,
        "live_checkpoints": live_checkpoints,
        "live_diffusion_models": live_diffusion_models,
        "routing": routing,
        "installs": out,
        "connected": connected_out,
        "managed": {
            "comfy_version": engine_runtime::COMFYUI_VERSION,
            "base_dir": managed_base_dir(&st.foundation.data_dir),
            "share_toolbox_models": managed_cfg.share_toolbox_models,
            "toolbox_models_dir": default_toolbox_models_dir(),
            "progress": st.installer.snapshot(),
            "gpus": gpus,
        },
    })))
}

#[derive(Deserialize)]
struct ConnectExternalReq {
    #[serde(default)]
    name: String,
    url: String,
    #[serde(default)]
    backend: Option<String>,
}

async fn connect_external_comfy(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(req): Json<ConnectExternalReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    let backend = match req.backend.as_deref().unwrap_or("auto").to_ascii_lowercase().as_str() {
        "amd" | "rocm" => GpuBackend::Amd,
        "nvidia" | "cuda" => GpuBackend::Nvidia,
        "cpu" => GpuBackend::Cpu,
        _ => GpuBackend::Auto,
    };
    let entry = upsert_connected_endpoint(&st.foundation.data_dir, &req.name, &req.url, backend)
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))))?;
    let (online, comfy_version) = probe_comfy_version(&st.http, &entry.url).await;
    Ok(Json(json!({
        "ok": true,
        "endpoint": entry,
        "online": online,
        "comfy_version": comfy_version,
    })))
}

async fn disconnect_external_comfy(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    let removed = remove_connected_endpoint(&st.foundation.data_dir, &id)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))))?;
    Ok(Json(json!({ "ok": removed })))
}

async fn managed_status(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    let cfg = ManagedComfyConfig::load(&st.foundation.data_dir);
    Ok(Json(json!({
        "comfy_version": engine_runtime::COMFYUI_VERSION,
        "base_dir": managed_base_dir(&st.foundation.data_dir),
        "share_toolbox_models": cfg.share_toolbox_models,
        "toolbox_models_dir": default_toolbox_models_dir(),
        "progress": st.installer.snapshot(),
    })))
}

#[derive(Deserialize)]
struct InstallManagedReq {
    backend: String,
    #[serde(default = "default_true_bool")]
    share_toolbox_models: bool,
}

fn default_true_bool() -> bool {
    true
}

async fn install_managed_comfy(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(req): Json<InstallManagedReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    let backend = match req.backend.trim().to_ascii_lowercase().as_str() {
        "cuda" | "nvidia" => GpuBackend::Nvidia,
        "rocm" | "amd" => GpuBackend::Amd,
        "cpu" => GpuBackend::Cpu,
        other => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Unknown backend '{other}' (expected cuda, rocm, or cpu).") })),
            ));
        }
    };
    st.installer
        .start_install(
            st.foundation.data_dir.clone(),
            backend,
            req.share_toolbox_models,
            Arc::clone(&st.supervisor),
        )
        .map_err(|e| (StatusCode::CONFLICT, Json(json!({ "error": e }))))?;
    Ok(Json(json!({
        "ok": true,
        "progress": st.installer.snapshot(),
    })))
}

#[derive(Deserialize)]
struct ShareModelsReq {
    enabled: bool,
}

async fn set_share_toolbox_models(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(req): Json<ShareModelsReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    let mut cfg = ManagedComfyConfig::load(&st.foundation.data_dir);
    cfg.share_toolbox_models = req.enabled;
    cfg.save(&st.foundation.data_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))))?;
    let _ = sync_managed_base_and_paths(&st.foundation.data_dir, req.enabled);
    Ok(Json(json!({ "ok": true, "share_toolbox_models": req.enabled })))
}

async fn save_routing(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(routing): Json<JobRouting>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    routing
        .save(&st.foundation.data_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))))?;
    Ok(Json(json!({ "ok": true, "routing": routing })))
}

async fn start_comfy(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    let installs = discover_all_comfy_installs(&st.foundation.data_dir, &default_comfy_roots());
    let Some(inst) = installs.into_iter().find(|i| i.id == id) else {
        return Err((StatusCode::NOT_FOUND, Json(json!({ "error": "ComfyUI install not found." }))));
    };
    let routing = JobRouting::load(&st.foundation.data_dir);
    let port = st
        .supervisor
        .start(&inst, routing.idle_stop_minutes)
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))))?;
    Ok(Json(json!({ "ok": true, "port": port })))
}

async fn stop_comfy(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    let stopped = st.supervisor.stop(&id);
    Ok(Json(json!({ "ok": true, "stopped": stopped })))
}

async fn local_models_info(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    let installs = discover_all_comfy_installs(&st.foundation.data_dir, &default_comfy_roots());
    let mut files = Vec::new();
    let mut seen_names = HashSet::new();
    let managed_models = managed_models_dir(&st.foundation.data_dir);
    if managed_models.is_dir() {
        for m in scan_models_dir(&managed_models) {
            if seen_names.insert(format!("{:?}:{}", m.kind, m.name)) {
                files.push(m);
            }
        }
    }
    for inst in &installs {
        let dir = inst
            .base_dir
            .as_ref()
            .map(|b| b.join("models"))
            .unwrap_or_else(|| inst.root_dir.join("models"));
        for m in scan_models_dir(&dir) {
            if seen_names.insert(format!("{:?}:{}", m.kind, m.name)) {
                files.push(m);
            }
        }
    }
    if let Some(tb) = default_toolbox_models_dir() {
        for m in scan_models_dir(&tb) {
            if seen_names.insert(format!("{:?}:{}", m.kind, m.name)) {
                files.push(m);
            }
        }
    }
    files.sort_by_key(|m| m.name.to_lowercase());
    let dl_dir = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Downloads"))
        .unwrap_or_else(|| PathBuf::from("Downloads"));
    let downloads = scan_downloads_safetensors(&dl_dir);
    let disk_path = installs
        .first()
        .map(|i| i.root_dir.as_path())
        .unwrap_or(st.foundation.data_dir.as_path());
    let free_disk = free_disk_bytes(disk_path);
    Ok(Json(json!({
        "contract": model_vault::CONTRACT,
        "count": files.len(),
        "models": files,
        "downloads": downloads,
        "free_disk_bytes": free_disk,
    })))
}

#[derive(Deserialize)]
struct ImportLocalModelReq {
    file_name: String,
    kind: ModelKind,
}

async fn import_local_model(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(req): Json<ImportLocalModelReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    let installs = discover_all_comfy_installs(&st.foundation.data_dir, &default_comfy_roots());
    let routing = JobRouting::load(&st.foundation.data_dir);
    let target = installs
        .iter()
        .find(|i| i.id == routing.image_install)
        .or_else(|| installs.first())
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "No local ComfyUI install found." })),
            )
        })?;
    let dl_dir = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Downloads"))
        .unwrap_or_else(|| PathBuf::from("Downloads"));
    let root = target
        .base_dir
        .clone()
        .unwrap_or_else(|| target.root_dir.clone());
    let fname = req.file_name;
    let kind = req.kind;
    let dest = tokio::task::spawn_blocking(move || import_from_downloads(&dl_dir, &fname, &root, kind))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))))?;
    Ok(Json(json!({ "ok": true, "path": dest })))
}

#[derive(Deserialize)]
struct HfQuery {
    q: String,
}

async fn hf_search(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Query(q): Query<HfQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    let url = format!(
        "https://huggingface.co/api/models?search={}&limit=20&sort=downloads&direction=-1",
        q.q.trim().replace(' ', "+")
    );
    let resp = st
        .http
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, Json(json!({ "error": e.to_string() }))))?;
    let arr: Vec<Value> = resp.json().await.unwrap_or_default();
    let results: Vec<Value> = arr
        .into_iter()
        .filter(|m| {
            let id = m["id"].as_str().unwrap_or("");
            let tags: Vec<String> = m["tags"]
                .as_array()
                .map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            !id.is_empty() && !is_nsfw_model(id, &tags)
        })
        .take(12)
        .map(|m| {
            json!({
                "id": m["id"],
                "downloads": m["downloads"],
                "likes": m["likes"],
            })
        })
        .collect();
    Ok(Json(json!({ "results": results })))
}

async fn get_workflows(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    let installs = discover_all_comfy_installs(&st.foundation.data_dir, &default_comfy_roots());
    let mut installed_names = HashSet::new();
    let mut sources = vec![
        (starter_workflows_dir(), false, true),
        (copies_dir(&st), true, false),
    ];
    let managed_models = managed_models_dir(&st.foundation.data_dir);
    if managed_models.is_dir() {
        for m in scan_models_dir(&managed_models) {
            installed_names.insert(m.name);
        }
        sources.push((
            managed_base_dir(&st.foundation.data_dir).join("user/default/workflows"),
            false,
            true,
        ));
    }
    for inst in &installs {
        for m in scan_comfy_models(&inst.root_dir) {
            installed_names.insert(m.name);
        }
        sources.push((inst.root_dir.join("user/default/workflows"), false, true));
    }
    let workflows = list_workflows(&sources, &installed_names);
    Ok(Json(json!({ "workflows": workflows })))
}

#[derive(Deserialize)]
struct ReadWorkflowQuery {
    path: String,
}

async fn read_workflow(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Query(q): Query<ReadWorkflowQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    let p = PathBuf::from(&q.path);
    let raw = std::fs::read_to_string(&p)
        .map_err(|e| (StatusCode::NOT_FOUND, Json(json!({ "error": e.to_string() }))))?;
    let graph = parse_workflow_json(&raw)
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))))?;
    let controls = extract_blind_controls(&graph);
    Ok(Json(json!({ "graph": graph, "controls": controls })))
}

#[derive(Deserialize)]
struct Base64Upload {
    name: String,
    content_base64: String,
}

async fn import_workflow(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(req): Json<Base64Upload>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(req.content_base64.trim())
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))))?;
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, Json(json!({ "error": "File exceeds 24 MB." }))));
    }
    let (saved, graph) = import_workflow_bytes(&copies_dir(&st), &req.name, &bytes)
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))))?;
    let name = saved.file_stem().and_then(|s| s.to_str()).unwrap_or("workflow");
    Ok(Json(json!({ "ok": true, "name": name, "path": saved, "node_count": graph.nodes.len() })))
}

#[derive(Deserialize)]
struct CopyEditReq {
    source_path: String,
    values: HashMap<String, Value>,
}

async fn copy_edit_workflow(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(req): Json<CopyEditReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    let src = PathBuf::from(&req.source_path);
    let raw = std::fs::read_to_string(&src)
        .map_err(|e| (StatusCode::NOT_FOUND, Json(json!({ "error": e.to_string() }))))?;
    let mut graph = parse_workflow_json(&raw)
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))))?;
    apply_blind_values(&mut graph, &req.values);

    let dest_dir = copies_dir(&st);
    std::fs::create_dir_all(&dest_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;
    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("workflow");
    let copy_path = dest_dir.join(format!("{stem}-copy-{}.json", &Uuid::new_v4().simple().to_string()[..8]));
    let json_out = serde_json::to_string_pretty(&graph)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;
    std::fs::write(&copy_path, json_out)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;
    Ok(Json(json!({ "ok": true, "copy_path": copy_path })))
}

async fn list_renders(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    let list = load_renders_index(&st.foundation.data_dir);
    Ok(Json(json!({ "renders": list })))
}

async fn get_render_file(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    AxumPath(file): AxumPath<String>,
) -> Response {
    if check_key(&headers, &st.expected_key).is_err() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if file.contains('/') || file.contains('\\') || file.contains("..") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let path = renders_dir(&st).join(&file);
    match std::fs::read(&path) {
        Ok(bytes) => {
            let mut out = Response::new(Body::from(bytes));
            out.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
            out
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
pub struct DeskMakeReq {
    pub title: String,
    pub prompt: String,
    #[serde(default)]
    pub negative_prompt: String,
    pub checkpoint: Option<String>,
    #[serde(default = "default_dim")]
    pub width: u32,
    #[serde(default = "default_dim")]
    pub height: u32,
    #[serde(default = "default_steps")]
    pub steps: u32,
    #[serde(default = "default_cfg")]
    pub cfg: f64,
    #[serde(default = "default_rounds")]
    pub max_iterations: u32,
    pub seed: Option<u64>,
    #[serde(default)]
    pub job_kind: String,
}
fn default_dim() -> u32 { 1024 }
fn default_steps() -> u32 { 20 }
fn default_cfg() -> f64 { 6.5 }
fn default_rounds() -> u32 { 1 }

async fn desk_make(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(req): Json<DeskMakeReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    let saved = run_desk_render(&st, req)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, Json(json!({ "error": e }))))?;
    Ok(Json(json!({ "ok": true, "render": saved, "message": format!("Rendered '{}' cleanly.", saved.title) })))
}

async fn upload_input_picture(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(req): Json<Base64Upload>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(req.content_base64.trim())
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))))?;
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, Json(json!({ "error": "Picture exceeds 24 MB." }))));
    }
    let installs = discover_all_comfy_installs(&st.foundation.data_dir, &default_comfy_roots());
    let root = installs
        .first()
        .map(|i| i.base_dir.clone().unwrap_or_else(|| i.root_dir.clone()))
        .unwrap_or_else(|| st.foundation.data_dir.clone());
    let (file_name, path) = save_input_picture(&root, &req.name, &bytes)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))))?;
    Ok(Json(json!({ "ok": true, "file_name": file_name, "path": path })))
}

#[derive(Deserialize)]
struct ProducerSayReq {
    text: String,
}

async fn producer_say(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(req): Json<ProducerSayReq>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    let url = format!("{}/api/chat", st.ollama_url.trim_end_matches('/'));
    let body = json!({
        "model": "llama3.1:8b",
        "stream": false,
        "think": false,
        "messages": [
            { "role": "system", "content": producer_mind::PRODUCER_PROMPT },
            { "role": "user", "content": req.text }
        ]
    });
    let reply = match st.http.post(&url).json(&body).timeout(Duration::from_secs(20)).send().await {
        Ok(r) if r.status().is_success() => {
            let v: Value = r.json().await.unwrap_or(Value::Null);
            v["message"]["content"]
                .as_str()
                .map(str::to_string)
                .filter(|s| !s.trim().is_empty())
        }
        _ => None,
    };
    let reply = reply.unwrap_or_else(|| {
        let ideas = producer_mind::starter_ideas(producer_mind::StudioMedium::Image);
        let bullets: Vec<String> = ideas
            .iter()
            .map(|i| format!("• {}: {} ({})", i.title, i.brief, i.style_notes))
            .collect();
        format!("Here are a few creative directions we can render right now:\n{}\n\nOpen the Image Desk whenever you're ready and press Make it!", bullets.join("\n"))
    });
    Ok(Json(json!({ "ok": true, "reply": reply, "suggested_prompt": req.text.trim() })))
}

async fn get_battles(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    Ok(Json(json!({ "battles": load_battles(&st.foundation.data_dir) })))
}

async fn fetch_ollama_models(client: &reqwest::Client, ollama_url: &str) -> Vec<String> {
    let url = format!("{}/api/tags", ollama_url.trim_end_matches('/'));
    let Ok(r) = client.get(&url).timeout(Duration::from_secs(2)).send().await else {
        return Vec::new();
    };
    let Ok(v) = r.json::<Value>().await else {
        return Vec::new();
    };
    let mut list: Vec<String> = v["models"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    // Prefer local Qwen text models first (per Benchmark Doc §8 / Studio V1).
    list.sort_by_key(|name| {
        let l = name.to_ascii_lowercase();
        let is_qwen = l.contains("qwen");
        let is_vl = l.contains("-vl");
        (!is_qwen, is_vl, l)
    });
    list
}

fn discover_voicestudio_models() -> Vec<Value> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let vs_models = home.join("Toolbox/VoiceStudio/models");
        if let Ok(entries) = std::fs::read_dir(&vs_models) {
            for entry in entries.flatten() {
                let raw = entry.file_name().to_string_lossy().to_string();
                let lower = raw.to_ascii_lowercase();
                let (id, label) = if lower.contains("omnivoice") {
                    ("OmniVoice", "OmniVoice (VoiceStudio · installed)")
                } else if lower.contains("higgs-audio") {
                    ("Higgs Audio v2", "Higgs Audio v2 (VoiceStudio · installed)")
                } else if lower.contains("chatterbox") {
                    ("ChatterBox", "ChatterBox (VoiceStudio · installed)")
                } else if lower.contains("kokoro") {
                    ("Kokoro", "Kokoro TTS (VoiceStudio · installed)")
                } else {
                    continue;
                };
                if seen.insert(id.to_string()) {
                    found.push(json!({ "id": id, "label": label, "installed": true }));
                }
            }
        }
    }
    for (id, label) in [
        ("OmniVoice", "OmniVoice (VoiceStudio)"),
        ("Higgs Audio v2", "Higgs Audio v2 (VoiceStudio)"),
        ("ChatterBox", "ChatterBox Voice Clone (VoiceStudio)"),
    ] {
        if seen.insert(id.to_string()) {
            found.push(json!({ "id": id, "label": label, "installed": false }));
        }
    }
    found
}

fn discover_comfy_voice_models(st: &StudioState) -> Vec<Value> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let installs = discover_all_comfy_installs(&st.foundation.data_dir, &default_comfy_roots());
    let mut dirs = vec![managed_models_dir(&st.foundation.data_dir)];
    for inst in &installs {
        dirs.push(
            inst.base_dir
                .as_ref()
                .map(|b| b.join("models"))
                .unwrap_or_else(|| inst.root_dir.join("models")),
        );
    }
    if let Some(tb) = default_toolbox_models_dir() {
        dirs.push(tb);
    }
    for dir in dirs {
        for m in scan_models_dir(&dir) {
            let l = m.name.to_ascii_lowercase();
            let is_audio = matches!(m.kind, ModelKind::AudioEncoder)
                || l.contains("ace")
                || l.contains("yue")
                || l.contains("audio")
                || l.contains("music")
                || l.contains("rap")
                || l.contains("vocal")
                || l.contains("chatter");
            if is_audio && seen.insert(m.name.clone()) {
                found.push(json!({
                    "id": m.name,
                    "label": format!("{} (installed)", m.name),
                    "installed": true,
                }));
            }
        }
    }
    for (id, label) in [
        ("acestep_v1.5_xl_turbo_bf16.safetensors", "ACE-Step 1.5 XL Turbo (ComfyUI)"),
        ("acestep_v1.5_xl + RapMachine LoRA", "ACE-Step 1.5 XL + RapMachine LoRA"),
        ("acestep_v1.5_xl + Lyric2Vocal LoRA", "ACE-Step 1.5 XL + Lyric2Vocal LoRA"),
        ("YuE2", "YuE2 Full-Song Generator (ComfyUI)"),
        ("Stable Audio 3", "Stable Audio 3 (Instrumental / Beat Bed)"),
        ("ChatterBox Voice Conversion", "ChatterBox Voice Conversion (ComfyUI)"),
    ] {
        if seen.insert(id.to_string()) {
            found.push(json!({ "id": id, "label": label, "installed": false }));
        }
    }
    found
}

async fn get_battle_options(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    let ai_models = fetch_ollama_models(&st.http, &st.ollama_url).await;
    let comfy_voice_models = discover_comfy_voice_models(&st);
    let voicestudio_models = discover_voicestudio_models();
    let mut setup = load_battle_setup(&st.foundation.data_dir);
    let default_ai = ai_models.first().cloned().unwrap_or_else(|| "qwen3-vl:4b-instruct".into());
    if setup.producer_model.trim().is_empty() {
        setup.producer_model = default_ai.clone();
    }
    if setup.rapper_a.ai_model.trim().is_empty() {
        setup.rapper_a.ai_model = default_ai.clone();
    }
    if setup.rapper_b.ai_model.trim().is_empty() {
        setup.rapper_b.ai_model = ai_models.get(1).cloned().unwrap_or(default_ai);
    }
    Ok(Json(json!({
        "roster": default_roster(),
        "ai_models": ai_models,
        "comfy_voice_models": comfy_voice_models,
        "voicestudio_models": voicestudio_models,
        "setup": setup,
    })))
}

async fn put_battle_setup(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(spec): Json<BattleRoundSpec>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_key(&headers, &st.expected_key)
        .map_err(|s| (s, Json(json!({ "error": "unauthorized" }))))?;
    save_battle_setup(&st.foundation.data_dir, &spec)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))))?;
    Ok(Json(json!({ "ok": true, "setup": spec })))
}

async fn write_battle_hook(
    client: &reqwest::Client,
    ollama_url: &str,
    model: &str,
    spec: &BattleRoundSpec,
) -> Vec<String> {
    let url = format!("{}/api/chat", ollama_url.trim_end_matches('/'));
    let body = json!({
        "model": model,
        "stream": false,
        "think": false,
        "messages": [
            {
                "role": "system",
                "content": "You are the Studio Producer. Write a shared 4-line rap battle hook that both rappers perform. Each line is 7 to 11 syllables, rhyming in pairs (AABB), neutral (takes no side, no rapper names). Output only the 4 lines."
            },
            {
                "role": "user",
                "content": format!("Theme: {}. BPM: {}. Key: {}. Beat style: {}.", spec.theme, spec.bpm, spec.musical_key, spec.style_tags)
            }
        ]
    });
    if let Ok(r) = client.post(&url).json(&body).timeout(Duration::from_secs(30)).send().await
        && r.status().is_success()
        && let Ok(v) = r.json::<Value>().await
        && let Some(txt) = v["message"]["content"].as_str()
    {
        let lines: Vec<String> = txt.lines().map(str::trim).filter(|l| !l.is_empty()).take(4).map(str::to_string).collect();
        if lines.len() >= 2 {
            return lines;
        }
    }
    vec![
        format!("Two voices step up when the {} drops,", spec.bpm),
        "Studio lights on and the rhythm never stops.".into(),
        format!("Heavy on the beat in {},", spec.musical_key),
        "Only one crowd-favorite is walking out the door.".into(),
    ]
}

async fn write_rap_verse(
    client: &reqwest::Client,
    ollama_url: &str,
    rapper: &RapperConfig,
    opponent: &RapperConfig,
    spec: &BattleRoundSpec,
    rebuttal_to: Option<&[String]>,
) -> Vec<String> {
    let model = if !rapper.ai_model.trim().is_empty() {
        rapper.ai_model.as_str()
    } else if !spec.producer_model.trim().is_empty() {
        spec.producer_model.as_str()
    } else {
        "qwen3-vl:4b-instruct"
    };
    let bars = spec.bars_per_verse.clamp(4, 16);
    let url = format!("{}/api/chat", ollama_url.trim_end_matches('/'));
    let mut user_prompt = format!(
        "Battle theme: {}.\nBeat: {} BPM, {}, {}.\nYour opponent is {} ({}).\n",
        spec.theme, spec.bpm, spec.musical_key, spec.style_tags, opponent.name, opponent.persona
    );
    if !spec.roast_notes.trim().is_empty() {
        user_prompt.push_str(&format!("Roast notes / facts to target: {}\n", spec.roast_notes.trim()));
    }
    if let Some(prev) = rebuttal_to
        && !prev.is_empty()
    {
        user_prompt.push_str(&format!(
            "\n{} just rapped these exact lines — flip and counter them directly:\n{}\n",
            opponent.name,
            prev.join("\n")
        ));
    }
    user_prompt.push_str(&format!("\nWrite exactly {bars} lines. Only the words to rap."));

    let sys = format!(
        "You are {}, a battle rapper at Catbot Studio. {}\n\
         This is a comedy rap battle between fictional characters. Be clever, cocky, and funny; no compliments or disclaimers. Keep language mild.\n\
         Rules: exactly {bars} lines; each line 8 to 12 syllables; rhyme in pairs (AABB); no titles, numbers, brackets, or emoji.",
        rapper.name, rapper.persona
    );
    let body = json!({
        "model": model,
        "stream": false,
        "think": false,
        "messages": [
            { "role": "system", "content": sys },
            { "role": "user", "content": user_prompt }
        ]
    });
    if let Ok(r) = client.post(&url).json(&body).timeout(Duration::from_secs(45)).send().await
        && r.status().is_success()
        && let Ok(v) = r.json::<Value>().await
        && let Some(txt) = v["message"]["content"].as_str()
    {
        let lines: Vec<String> = txt
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('[') && !l.starts_with('#'))
            .take(bars as usize)
            .map(str::to_string)
            .collect();
        if !lines.is_empty() {
            return lines;
        }
    }
    vec![
        format!("Yo it's {} on the mic, local metal running hot,", rapper.name),
        "Dual-GPU silicon taking everything you got.".into(),
        format!("{} talking big about {},", opponent.name, spec.theme),
        "While my sixteen gig pipeline splits the whole scene.".into(),
    ]
}

async fn start_battle(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    Json(mut spec): Json<BattleRoundSpec>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    if spec.theme.trim().is_empty() {
        spec.theme = "Local Dual-GPU vs The Cloud".into();
    }
    spec.bpm = spec.bpm.clamp(70, 140);
    spec.bars_per_verse = spec.bars_per_verse.clamp(4, 16);
    spec.rounds = spec.rounds.clamp(1, 2);

    // Resolve default local Ollama model if any seat left blank.
    let models = fetch_ollama_models(&st.http, &st.ollama_url).await;
    let fallback_ai = models.first().cloned().unwrap_or_else(|| "qwen3-vl:4b-instruct".into());
    if spec.producer_model.trim().is_empty() {
        spec.producer_model = fallback_ai.clone();
    }
    if spec.rapper_a.ai_model.trim().is_empty() {
        spec.rapper_a.ai_model = fallback_ai.clone();
    }
    if spec.rapper_b.ai_model.trim().is_empty() {
        spec.rapper_b.ai_model = fallback_ai;
    }

    // Persist setup so customizations stay between visits.
    let _ = save_battle_setup(&st.foundation.data_dir, &spec);

    let warning = voice_similarity_warning(&spec.rapper_a, &spec.rapper_b);
    let hook = write_battle_hook(&st.http, &st.ollama_url, &spec.producer_model, &spec).await;

    // Sequential "Pass the Mic" so Rapper B sees Rapper A's exact bars and counters them!
    let mut verse_a = Vec::new();
    let mut verse_b = Vec::new();
    for _round in 0..spec.rounds {
        let va = write_rap_verse(
            &st.http,
            &st.ollama_url,
            &spec.rapper_a,
            &spec.rapper_b,
            &spec,
            if verse_b.is_empty() { None } else { Some(&verse_b) },
        )
        .await;
        let vb = write_rap_verse(
            &st.http,
            &st.ollama_url,
            &spec.rapper_b,
            &spec.rapper_a,
            &spec,
            Some(&va),
        )
        .await;
        verse_a.extend(va);
        verse_b.extend(vb);
    }

    let syllable_report = Some(summarize_verse_check(
        &verse_a,
        &verse_b,
        spec.bars_per_verse * spec.rounds,
    ));

    spec.id = Uuid::new_v4().to_string();
    let rec = BattleRecord {
        spec,
        stage: "done".into(),
        hook,
        verse_a,
        verse_b,
        voice_warning: warning,
        syllable_report,
        created_at: Utc::now().to_rfc3339(),
    };
    let mut all = load_battles(&st.foundation.data_dir);
    all.insert(0, rec.clone());
    all.truncate(20);
    let _ = save_battles(&st.foundation.data_dir, &all);
    Ok(Json(json!({ "ok": true, "battle": rec })))
}

async fn comfy_door_root(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    req: Request,
) -> Response {
    if check_key(&headers, &st.expected_key).is_err() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    proxy_comfy(&st, "", req).await
}

async fn comfy_door_subpath(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
    AxumPath(rest): AxumPath<String>,
    req: Request,
) -> Response {
    if check_key(&headers, &st.expected_key).is_err() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    proxy_comfy(&st, &rest, req).await
}

async fn proxy_comfy(st: &StudioState, subpath: &str, req: Request) -> Response {
    let installs = discover_all_comfy_installs(&st.foundation.data_dir, &default_comfy_roots());
    let connected = load_connected_endpoints(&st.foundation.data_dir);
    let routing = JobRouting::load(&st.foundation.data_dir);
    let mut base = resolve_comfy_url_for_job_with_connected(
        &installs,
        &connected,
        &routing,
        "image",
        &st.comfy_url,
    );
    if !probe_comfy_version(&st.http, &base).await.0 {
        for inst in &installs {
            let cand = format!("http://127.0.0.1:{}", inst.default_port);
            if cand != base && probe_comfy_version(&st.http, &cand).await.0 {
                base = cand;
                break;
            }
        }
    }
    if !probe_comfy_version(&st.http, &base).await.0 {
        for ep in &connected {
            if ep.url != base && probe_comfy_version(&st.http, &ep.url).await.0 {
                base = ep.url.clone();
                break;
            }
        }
    }
    let method = req.method().clone();
    let query = req.uri().query().map(|q| format!("?{q}")).unwrap_or_default();
    let target = format!("{}/{}{query}", base.trim_end_matches('/'), subpath.trim_start_matches('/'));
    let ct = req.headers().get(header::CONTENT_TYPE).cloned();
    let body_bytes = if matches!(method, Method::GET | Method::HEAD) {
        Vec::new()
    } else {
        to_bytes(req.into_body(), MAX_UPLOAD_BYTES).await.map(|b| b.to_vec()).unwrap_or_default()
    };

    let Ok(m) = reqwest::Method::from_bytes(method.as_str().as_bytes()) else {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    };
    let mut up = st.http.request(m, &target);
    if let Some(v) = ct.and_then(|c| c.to_str().ok().map(str::to_string)) {
        up = up.header("content-type", v);
    }
    if !body_bytes.is_empty() {
        up = up.body(body_bytes);
    }

    match up.send().await {
        Ok(resp) => {
            let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let resp_ct = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("application/octet-stream")
                .to_string();
            let raw = resp.bytes().await.unwrap_or_default();
            let final_bytes = if resp_ct.contains("text/html") {
                inject_hands_into_html(&String::from_utf8_lossy(&raw)).into_bytes()
            } else {
                raw.to_vec()
            };
            let mut out = Response::new(Body::from(final_bytes));
            *out.status_mut() = status;
            if let Ok(v) = HeaderValue::from_str(&resp_ct) {
                out.headers_mut().insert(header::CONTENT_TYPE, v);
            }
            out.headers_mut().insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("SAMEORIGIN"));
            out
        }
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            axum::response::Html(format!(
                "<!DOCTYPE html><html><body style='margin:0;background:#0b0f17;color:#94a3b8;font-family:system-ui;padding:24px'>\
                 <h3 style='color:#e5edf8'>ComfyUI is offline at <code>{base}</code></h3>\
                 <p>Open the <b>⚙ Setup</b> tab in Studio V2 to start your NVIDIA (:8188) or AMD (:8189) ComfyUI install.</p>\
                 </body></html>"
            )),
        )
            .into_response(),
    }
}

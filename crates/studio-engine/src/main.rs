//! Catbot Studio V2 Out-of-Process Engine (`AGPL-3.0-or-later`).
//!
//! Speaks `expansion.v2` strictly on `127.0.0.1` (`CATBOT_EXPANSION_LISTEN`), enforces
//! `x-catbot-expansion-key`, answers `/health` and `/tools`, and serves the Blinds Desk UI.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::Html,
    routing::get,
};
use catbot_connector_sdk::{ToolDescriptor, protocol};
use serde_json::{Value, json};
use studio_foundation::StudioFoundation;

const MANIFEST_TOML: &str = include_str!("../../../expansion.toml");

struct StudioState {
    expected_key: Option<String>,
    _foundation: StudioFoundation,
}

fn check_key(headers: &HeaderMap, expected: &Option<String>) -> Result<(), StatusCode> {
    if let Some(key) = expected {
        let got = headers
            .get(protocol::KEY_HEADER)
            .and_then(|v| v.to_str().ok());
        if got != Some(key.as_str()) {
            return Err(StatusCode::UNAUTHORIZED);
        }
    }
    Ok(())
}

async fn health(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Json<Value>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    Ok(Json(json!({
        "ok": true,
        "id": "studio",
        "version": env!("CARGO_PKG_VERSION"),
        "licence": "AGPL-3.0-or-later"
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
                    "prompt_goal": { "type": "string" },
                    "style_notes": { "type": "string" },
                    "max_iterations": { "type": "integer", "minimum": 1, "maximum": 8 }
                }
            }),
        },
        ToolDescriptor {
            name: "list_workflows".into(),
            description: "List saved ComfyUI workflows and installed models available to Studio.".into(),
            input_schema: json!({ "type": "object", "properties": {} }),
        },
    ];
    Ok(Json(json!({ "tools": list })))
}

async fn desk(
    headers: HeaderMap,
    State(st): State<Arc<StudioState>>,
) -> Result<Html<&'static str>, StatusCode> {
    check_key(&headers, &st.expected_key)?;
    Ok(Html(
        "<!DOCTYPE html><html><head><meta charset='utf-8'><title>Catbot Studio V2</title></head>\
         <body style='margin:0;background:#0b0f17;color:#e5edf8;font-family:system-ui;padding:20px'>\
         <h2>Catbot Studio V2 — Desk &amp; Blinds</h2>\
         <p>Out-of-process AGPL-3.0 engine online on 127.0.0.1 (expansion.v2, dual-GPU lease ready).</p>\
         </body></html>",
    ))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let listen: SocketAddr = std::env::var(protocol::LISTEN_ENV)
        .unwrap_or_else(|_| "127.0.0.1:8790".into())
        .parse()?;
    if !listen.ip().is_loopback() {
        return Err(format!("refusing non-loopback address {listen}").into());
    }
    let data_dir = std::env::var(protocol::DATA_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(".studio-v2-data"));
    let expected_key = std::env::var(protocol::KEY_ENV)
        .ok()
        .filter(|k| !k.is_empty());

    let foundation = StudioFoundation::boot(data_dir, MANIFEST_TOML, false)?;
    let state = Arc::new(StudioState {
        expected_key,
        _foundation: foundation,
    });

    let app = Router::new()
        .route(protocol::HEALTH_PATH, get(health))
        .route(protocol::TOOLS_PATH, get(tools))
        .route("/", get(desk))
        .route("/desk", get(desk))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(listen).await?;
    println!("Catbot Studio V2 listening on http://{listen}");
    axum::serve(listener, app).await?;
    Ok(())
}

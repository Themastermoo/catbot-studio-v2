//! Embedded zero-CDN Studio V2 Desk & Blinds UI (`studio.ui/v1`).

pub const CONTRACT: &str = "studio.ui/v1";
pub const DESK_CSS: &str = include_str!("../assets/studio.css");
pub const DESK_JS: &str = include_str!("../assets/desk.js");

pub fn render_desk_html(
    comfy_url: &str,
    critic_model: &str,
    ollama_url: &str,
    checkpoints_json: &str,
    installs_json: &str,
) -> String {
    format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Catbot Studio V2 — ComfyUI Desk &amp; Blinds</title>
<style>{DESK_CSS}</style>
</head>
<body>
  <header class="st-top">
    <div class="st-brand">
      <strong>🎨 Catbot Studio V2</strong>
      <span id="blinds-pill" class="pill ok">BLINDS CLOSED</span>
    </div>
    <div class="st-actions">
      <button id="btn-blinds" class="btn accent">🪟 Open ComfyUI Blinds</button>
      <button id="btn-refresh" class="btn">↻ Refresh</button>
    </div>
  </header>

  <main class="st-grid">
    <section class="card">
      <div class="row"><strong>ComfyUI Runtime &amp; GPUs</strong><span class="mono">{comfy_url}</span></div>
      <div id="installs" class="stack"></div>
      <div class="mono">Visual Critic: <code>{critic_model}</code> @ <code>{ollama_url}</code></div>
    </section>

    <section class="card">
      <div class="row"><strong>Checkpoints Loaded</strong><span id="ckpt-count" class="pill">0</span></div>
      <div id="ckpts" class="stack mono"></div>
    </section>
  </main>

  <section id="comfy-stage" class="card st-stage" hidden>
    <div class="row">
      <strong>Live ComfyUI Editor</strong>
      <a class="btn" href="{comfy_url}" target="_blank" rel="noopener">↗ Open ComfyUI in Tab</a>
    </div>
    <iframe id="comfy-frame" class="st-frame" title="ComfyUI Live Editor" data-src="{comfy_url}"></iframe>
  </section>

  <script>
    window.__STUDIO_BOOT__ = {{
      comfyUrl: {comfy_url:?},
      checkpoints: {checkpoints_json},
      installs: {installs_json}
    }};
    {DESK_JS}
  </script>
</body>
</html>"##
    )
}

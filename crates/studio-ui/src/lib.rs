//! Embedded zero-CDN Studio V2 Desk & Blinds UI (`studio.ui/v1`).
//!
//! Implements the 6-room Catbot V2 Glass Fences & Digital Doors style guide (`docs/STYLE_GUIDE.md`)
//! with automatic Dark/Light `[data-theme]` inheritance from Catbot V2.

pub const CONTRACT: &str = "studio.ui/v1";
pub const DESK_CSS: &str = include_str!("../assets/studio.css");
pub const DESK_JS: &str = include_str!("../assets/desk.js");

pub fn render_desk_html(
    _comfy_url: &str,
    critic_model: &str,
    _ollama_url: &str,
) -> String {
    format!(
        r##"<!DOCTYPE html>
<html lang="en" data-theme="dark">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Catbot Studio V2</title>
<style>{DESK_CSS}</style>
</head>
<body>
<div class="studio-shell">
  <header class="st-head">
    <div class="st-head-left">
      <nav class="st-rooms" role="tablist" aria-label="Studio rooms">
        <button type="button" class="room-tab active" role="tab" data-room="front" style="--room:var(--identity-teal)">🏠 Front</button>
        <button type="button" class="room-tab" role="tab" data-room="image" style="--room:var(--identity-coral)">🖼 Image</button>
        <button type="button" class="room-tab" role="tab" data-room="sound" style="--room:var(--identity-purple)">🎵 Sound</button>
        <button type="button" class="room-tab" role="tab" data-room="video" style="--room:var(--identity-blue)">🎬 Video</button>
        <button type="button" class="room-tab" role="tab" data-room="workflows" style="--room:var(--identity-green)">🔀 Workflows</button>
        <button type="button" class="room-tab" role="tab" data-room="setup" style="--room:var(--identity-silver)">⚙ Setup <span id="setup-dot" class="health-dot"></span></button>
      </nav>
    </div>
    <div class="st-head-right">
      <span id="top-status-pill" class="pill">CHECKING…</span>
      <button type="button" id="btn-models" class="btn btn-sm">📦 Models</button>
      <button type="button" id="btn-blinds" class="btn btn-accent btn-sm" hidden>🪟 Open Blinds</button>
      <button type="button" id="btn-refresh" class="btn btn-sm" title="Refresh Studio">↻</button>
    </div>
  </header>

  <main class="st-stage">
    <!-- Room 1: Front Page -->
    <section id="room-front" class="room-view">
      <div class="front-wrap">
        <div class="producer-hero">
          <div class="producer-capsule">
            <h2>Hey! What are we making today?</h2>
            <form id="front-form" class="producer-form">
              <input id="front-input" type="text" placeholder="Describe a picture, video, or track — or ask for ideas…" autocomplete="off" />
              <button type="submit" class="btn btn-accent">Send</button>
            </form>
            <div id="front-reply" class="producer-reply" hidden></div>
          </div>
          <div class="producer-orb" aria-hidden="true">
            <svg width="46" height="46" viewBox="0 0 64 64" fill="none">
              <circle cx="32" cy="34" r="22" fill="#0f172a" stroke="#2dd4bf" stroke-width="2.5"/>
              <path d="M16 20L22 10L28 18M48 20L42 10L36 18" stroke="#2dd4bf" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/>
              <rect x="18" y="28" width="28" height="12" rx="6" fill="#142238" stroke="#2dd4bf" stroke-width="2"/>
              <circle cx="26" cy="34" r="2.6" fill="#2dd4bf"/><circle cx="38" cy="34" r="2.6" fill="#2dd4bf"/>
            </svg>
          </div>
          <div class="mono">Studio Producer · Visual Critic: {critic_model}</div>
        </div>

        <div class="room-arc" role="group" aria-label="Studio rooms">
          <button type="button" class="arc-portal" data-go="image" style="--room:var(--identity-coral)"><span class="ico">🖼</span><span>Image</span></button>
          <button type="button" class="arc-portal" data-go="sound" style="--room:var(--identity-purple)"><span class="ico">🎵</span><span>Sound</span></button>
          <button type="button" class="arc-portal" data-go="video" style="--room:var(--identity-blue)"><span class="ico">🎬</span><span>Video</span></button>
        </div>

        <div class="projects-fence">
          <div class="card">
            <div class="row"><strong>In Progress (Workflows)</strong><span class="mono">Copy-on-edit safe</span></div>
            <div id="front-inprogress" class="stack"></div>
          </div>
          <div class="card">
            <div class="row"><strong>Saved Renders</strong><span class="mono">Recent pieces</span></div>
            <div id="front-saved" class="stack"></div>
          </div>
        </div>
      </div>
    </section>

    <!-- Rooms 2 & 4: Persistent ComfyUI + Two-Leaf Digital Blinds Desk -->
    <section id="desk-wrap" class="desk-wrap away">
      <div class="producer-strip">
        <div class="row-start" style="min-width:0;flex:1">
          <span id="desk-mode-pill" class="pill pill-ok">IMAGE DESK</span>
          <span id="producer-strip-msg" class="producer-strip-msg">Blinds closed · tell me what we're making or press Make it.</span>
        </div>
        <label class="btn btn-sm" style="cursor:pointer">
          📎 Hand in Picture
          <input id="desk-pic-input" type="file" accept="image/*" hidden />
        </label>
      </div>

      <div id="desk-glass" class="desk-glass">
        <iframe id="comfy-frame" class="comfy-iframe" title="Live ComfyUI Editor"></iframe>

        <div id="open-hud" class="open-hud" hidden>
          <span class="mono">ComfyUI Live + hands.js</span>
          <button type="button" id="btn-hud-make" class="btn btn-accent btn-sm">▶ Make it</button>
          <button type="button" id="btn-hud-close" class="btn btn-sm">🪟 Close Blinds</button>
        </div>

        <div class="blind-seam" aria-hidden="true"></div>

        <!-- Left Blind Leaf: Plain Controls -->
        <div class="blind-leaf blind-left">
          <div class="blind-scroll">
            <div class="row">
              <div class="field grow"><label for="desk-wf">Workflow</label><select id="desk-wf"></select></div>
              <div class="field grow"><label for="desk-ckpt">Model</label><select id="desk-ckpt"></select></div>
            </div>
            <div class="field">
              <label for="desk-prompt">Prompt</label>
              <textarea id="desk-prompt" rows="4" placeholder="Painterly concept art of a glowing glass conservatory in a cyberpunk forest, volumetric lighting…"></textarea>
            </div>
            <div class="field">
              <label for="desk-neg">Negative Prompt</label>
              <textarea id="desk-neg" rows="2">blurry, watermark, low quality, deformed, text</textarea>
            </div>
            <div class="field">
              <label>Aspect Ratio</label>
              <div class="chip-row">
                <button type="button" class="chip active" data-aspect="1024x1024">1:1 · 1024</button>
                <button type="button" class="chip" data-aspect="1280x720">16:9 · 1280×720</button>
                <button type="button" class="chip" data-aspect="720x1280">9:16 · 720×1280</button>
                <button type="button" class="chip" data-aspect="768x768">Fast · 768</button>
              </div>
            </div>
            <div class="row">
              <div class="field grow"><label for="desk-steps">Steps</label><input id="desk-steps" type="number" min="4" max="60" value="20" /></div>
              <div class="field grow"><label for="desk-cfg">CFG</label><input id="desk-cfg" type="number" min="1" max="15" step="0.5" value="6.5" /></div>
              <div class="field grow">
                <label for="desk-rounds">Critic Loop</label>
                <select id="desk-rounds">
                  <option value="1">1 round (fast)</option>
                  <option value="2">2 rounds (VLM critic)</option>
                  <option value="3">3 rounds (VLM critic)</option>
                </select>
              </div>
            </div>
          </div>
          <div class="blind-foot">
            <button type="button" id="btn-make" class="btn btn-accent">▶ Make it</button>
            <div id="desk-prog" class="progress-bar"><span></span></div>
            <button type="button" id="btn-stop" class="btn btn-danger btn-sm" disabled>■ Stop</button>
          </div>
        </div>

        <!-- Right Blind Leaf: Render Preview & VLM Critic -->
        <div class="blind-leaf blind-right">
          <div class="blind-scroll">
            <div class="row">
              <strong>Render Stage</strong>
              <span id="critic-pill" class="pill">AWAITING RENDER</span>
            </div>
            <div id="render-frame" class="render-frame"></div>
            <div id="critic-note" class="mono"></div>
            <div id="render-actions" class="row-start" hidden>
              <button type="button" id="btn-change-this" class="btn btn-sm">✎ Change this</button>
              <button type="button" id="btn-more-like" class="btn btn-accent btn-sm">↻ More like this</button>
              <a id="btn-dl-render" class="btn btn-sm" href="#">⬇ Save PNG</a>
            </div>
            <div id="filmstrip" class="filmstrip"></div>
          </div>
        </div>
      </div>
    </section>

    <!-- Room 3: Sound & Rap Battle -->
    <section id="room-sound" class="room-view" hidden>
      <div class="card stack">
        <div class="row">
          <div>
            <strong>🎵 Sound Studio &amp; Rap Battle Customization</strong>
            <div class="muted">Swap the Producer AI, each rapper's Writer AI, Voice Source (ComfyUI Audio vs VoiceStudio), Voice Generator Model, beat &amp; bar rules.</div>
          </div>
          <div class="row-start">
            <button type="button" id="btn-battle-save" class="btn btn-sm">💾 Save Setup</button>
            <button type="button" id="btn-battle-start" class="btn btn-accent">▶ Start Rap Battle</button>
          </div>
        </div>

        <div class="battle-top-grid">
          <div class="field">
            <label for="battle-theme">Battle Topic / Theme</label>
            <input id="battle-theme" type="text" value="Local Dual-GPU vs The Cloud" />
          </div>
          <div class="field">
            <label for="battle-producer-ai">Producer AI (Orchestrator)</label>
            <select id="battle-producer-ai"></select>
          </div>
          <div class="field">
            <label for="battle-beat-model">Shared Beat Model</label>
            <select id="battle-beat-model"></select>
          </div>
        </div>

        <div class="battle-settings-grid">
          <div class="field">
            <label for="battle-rounds">Rounds (Verses Each)</label>
            <select id="battle-rounds">
              <option value="1">1 verse each</option>
              <option value="2">2 verses each</option>
            </select>
          </div>
          <div class="field">
            <label for="battle-bars">Bars per Verse</label>
            <select id="battle-bars">
              <option value="8">8 bars</option>
              <option value="12" selected>12 bars (Benchmark)</option>
            </select>
          </div>
          <div class="field">
            <label for="battle-bpm">Tempo (BPM)</label>
            <input id="battle-bpm" type="number" min="70" max="140" value="92" />
          </div>
          <div class="field">
            <label for="battle-key">Musical Key</label>
            <select id="battle-key">
              <option value="C minor">C minor</option>
              <option value="F minor">F minor</option>
              <option value="G minor">G minor</option>
              <option value="A minor">A minor</option>
              <option value="D minor">D minor</option>
              <option value="E minor">E minor</option>
              <option value="Auto">Auto (Producer decides)</option>
            </select>
          </div>
        </div>

        <div class="battle-top-grid" style="grid-template-columns:minmax(0,1.2fr) minmax(0,1fr)">
          <div class="field">
            <label for="battle-style-tags">Beat &amp; Instrumental Style Tags</label>
            <input id="battle-style-tags" type="text" value="dark boom bap, heavy 808s, vinyl crackle, gritty hip-hop drums, synth bass" />
          </div>
          <div class="field">
            <label for="battle-roast-notes">Roast Dossier / Target Facts (optional)</label>
            <input id="battle-roast-notes" type="text" placeholder="e.g. Ace runs out of VRAM on 8K; Duchess still writes in Vim…" />
          </div>
        </div>

        <div id="battle-warn" class="pill pill-warn" hidden>⚠ Both rappers share the same voice and will sound much alike.</div>

        <div class="battle-grid">
          <div class="card rapper-card" style="--seat:var(--identity-coral)">
            <div class="row">
              <strong>Rapper A</strong>
              <select id="rap-preset-a" aria-label="Rapper A roster preset"></select>
            </div>
            <div class="row">
              <div class="field grow"><label for="rap-name-a">Name</label><input id="rap-name-a" type="text" value="Ace" /></div>
              <div class="field" style="width:110px">
                <label for="rap-gender-a">Voice Type</label>
                <select id="rap-gender-a">
                  <option value="male">Male</option>
                  <option value="female">Female</option>
                </select>
              </div>
            </div>
            <div class="field"><label for="rap-ai-a">Writer AI Model</label><select id="rap-ai-a"></select></div>
            <div class="field">
              <label>Voice Source</label>
              <div class="seg-switch">
                <button type="button" data-voice-a="voice_studio">VoiceStudio</button>
                <button type="button" class="active" data-voice-a="comfy_workflow">ComfyUI Audio</button>
              </div>
            </div>
            <div class="field"><label for="rap-vmodel-a">Voice Generator Model</label><select id="rap-vmodel-a"></select></div>
            <div class="field"><label for="rap-voice-a">Voice Profile / Delivery Tags</label><input id="rap-voice-a" type="text" value="gritty male rap vocal, confident boom-bap delivery" /></div>
            <div class="field"><label for="rap-persona-a">Persona</label><input id="rap-persona-a" type="text" value="Cocky boom-bap veteran who brags about tight timing and heavyweight bars." /></div>
          </div>

          <div class="vs-badge">VS</div>

          <div class="card rapper-card" style="--seat:var(--identity-purple)">
            <div class="row">
              <strong>Rapper B</strong>
              <select id="rap-preset-b" aria-label="Rapper B roster preset"></select>
            </div>
            <div class="row">
              <div class="field grow"><label for="rap-name-b">Name</label><input id="rap-name-b" type="text" value="Duchess" /></div>
              <div class="field" style="width:110px">
                <label for="rap-gender-b">Voice Type</label>
                <select id="rap-gender-b">
                  <option value="male">Male</option>
                  <option value="female" selected>Female</option>
                </select>
              </div>
            </div>
            <div class="field"><label for="rap-ai-b">Writer AI Model</label><select id="rap-ai-b"></select></div>
            <div class="field">
              <label>Voice Source</label>
              <div class="seg-switch">
                <button type="button" data-voice-b="voice_studio">VoiceStudio</button>
                <button type="button" class="active" data-voice-b="comfy_workflow">ComfyUI Audio</button>
              </div>
            </div>
            <div class="field"><label for="rap-vmodel-b">Voice Generator Model</label><select id="rap-vmodel-b"></select></div>
            <div class="field"><label for="rap-voice-b">Voice Profile / Delivery Tags</label><input id="rap-voice-b" type="text" value="sharp female rap vocal, punchy cadence, high clarity" /></div>
            <div class="field"><label for="rap-persona-b">Persona</label><input id="rap-persona-b" type="text" value="Razor-sharp royal lyricist who dismantles sloppy punchlines with effortless poise." /></div>
          </div>
        </div>
      </div>
      <div id="battle-output" class="stack"></div>
    </section>

    <!-- Room 5: Workflows Workbench -->
    <section id="room-workflows" class="room-view" hidden>
      <div class="row">
        <div><strong>🔀 Workflows Workbench</strong> <span class="mono">Copy-on-edit: user workflows stay untouched byte-for-byte</span></div>
        <label class="btn btn-accent btn-sm" style="cursor:pointer">
          + Import Workflow (.json / .png)
          <input id="wf-import-input" type="file" accept=".json,.png" hidden />
        </label>
      </div>
      <div class="wf-grid">
        <div class="card" style="overflow-y:auto"><strong>Saved Workflows</strong><div id="wf-list" class="stack"></div></div>
        <div id="wf-canvas" class="wf-canvas"></div>
        <div class="card" style="overflow-y:auto"><strong>Controls &amp; Copy-Edit</strong><div id="wf-inspector" class="stack"></div></div>
      </div>
    </section>

    <!-- Room 6: Dual-GPU Setup & Health -->
    <section id="room-setup" class="room-view" hidden>
      <!-- TOP (Default): Studio's Own Managed ComfyUI -->
      <div class="card stack">
        <div class="row">
          <div>
            <strong>🛠 Studio's Own ComfyUI (Default)</strong>
            <div id="setup-health-note" class="mono"></div>
          </div>
          <span id="setup-health-pill" class="pill">CHECKING…</span>
        </div>
        <div id="setup-managed" class="stack"></div>
        <div id="setup-studio-gpus" class="gpu-grid"></div>
      </div>

      <!-- Job-to-GPU Routing -->
      <div class="card">
        <div class="row">
          <strong>⚡ Which ComfyUI Runs Each Job</strong>
          <label class="row-start mono">Idle auto-stop (Studio-started only):
            <select id="setup-idle">
              <option value="15">15 minutes</option>
              <option value="30">30 minutes</option>
              <option value="60">60 minutes</option>
              <option value="0">Never</option>
            </select>
          </label>
        </div>
        <div id="setup-routing" class="stack"></div>
      </div>

      <!-- DOWN BELOW (Optional): Connect to an Already-Installed or Running ComfyUI -->
      <div class="card stack">
        <div class="row">
          <div>
            <strong>🔌 Connect to an Already-Installed or Running ComfyUI</strong>
            <div class="muted">Prefer an existing ComfyUI install on this PC or one you already run manually? Connect it here instead.</div>
          </div>
        </div>
        <div id="setup-external-gpus" class="gpu-grid"></div>
        <form id="setup-connect-form" class="battle-top-grid" style="align-items:end">
          <div class="field">
            <label for="connect-url">Running ComfyUI Loopback URL</label>
            <input id="connect-url" type="text" placeholder="http://127.0.0.1:8188" />
          </div>
          <div class="field">
            <label for="connect-name">Label (optional)</label>
            <input id="connect-name" type="text" placeholder="e.g. My Custom ComfyUI" />
          </div>
          <div class="row-start" style="padding-bottom:1px">
            <select id="connect-backend" aria-label="GPU Backend">
              <option value="amd">AMD</option>
              <option value="nvidia">NVIDIA</option>
              <option value="cpu">CPU</option>
            </select>
            <button type="submit" class="btn btn-accent">🔌 Connect</button>
          </div>
        </form>
        <div id="setup-connected-list" class="stack"></div>
      </div>
    </section>
  </main>
</div>

<!-- Import Models Modal -->
<div id="models-modal" class="modal-backdrop" hidden>
  <div class="modal-card" role="dialog" aria-label="Models Vault & Importer">
    <div class="row">
      <strong>📦 Model Vault &amp; Importer</strong>
      <div class="row-start">
        <span id="models-disk" class="mono"></span>
        <button type="button" id="btn-models-close" class="btn btn-sm">✕ Close</button>
      </div>
    </div>
    <div class="card">
      <strong>Search Hugging Face (SFW filtered)</strong>
      <form id="hf-search-form" class="row">
        <input id="hf-query" type="search" class="grow" placeholder="e.g. sdxl turbo, flux dev, realvisxl…" />
        <button type="submit" class="btn btn-accent btn-sm">Search</button>
      </form>
      <div id="hf-results" class="stack"></div>
    </div>
    <div class="card">
      <strong>~/Downloads (.safetensors — safe non-overwriting copy)</strong>
      <div id="models-downloads" class="stack"></div>
    </div>
    <div class="card">
      <strong>Installed Local Models (Deterministic VRAM Fit)</strong>
      <div id="models-installed" class="stack"></div>
    </div>
  </div>
</div>

<script>{DESK_JS}</script>
</body>
</html>"##
    )
}

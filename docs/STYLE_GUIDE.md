# Catbot Studio V2 — UI Layout Analysis & Catbot V2 Style Guide

> Translates every workflow and layout capability of **Catbot Studio V1** (`studio-ui`, `REQ-001`–`REQ-047`) into **Catbot V2's Glass Fences & Digital Doors** visual system—so Studio V2 feels native inside Catbot V2 on desktop and Android while keeping ComfyUI simple behind blinds.

---

## 1. Analysis of Catbot Studio V1's UI Layout

Studio V1 (`~/Projects/Catbot-Studio/crates/studio-ui`) uses a traditional **2-pane fixed shell**: a `248px` left navigation sidebar + a single full-height right stage switching between 6 rooms, built on flat dark charcoal (`#121212` / `#1f1f1f`) and rounded Apple-like pill cards (`16–22px` radii, blue `#1084fe` accent).

### What V1 Accomplishes (Every Surface to Preserve)

| V1 Surface | Layout & Job | Key Interactions |
|---|---|---|
| **1. Shell & Navigation** | `248px` left sidebar: Rooms (`Front`, `Image`, `Sound`, `Video`), Projects list, Producer crew card, footer (`Workflows`, `Setup` + health dot). | Persistent room memory (`sessionStorage`), `?side=0` when hosted, Catbot theme sync. |
| **2. Front Page** | Centered Producer mascot (`148px`) + comic speech bubble (`"Hey! What are we making today?"`), **3 circular Room doors** arranged in an arc (`Image` coral · `Sound` purple dipped `+30px` · `Video` blue), and a 2-column **Projects** card (`In progress` / `Saved`). | Typing in the bubble slides a `58%` top chat drawer open and shrinks the Producer (`scale(0.46)`) & room doors (`80px`) below it. |
| **3. Image & Video Desk** (`desk.rs`) | Top action bar (room glyph, workflow picker, **Import Models**, **Blinds Open/Close** toggle) + central **Glass Stage** housing the **persistent ComfyUI iframe** (never unmounted when switching rooms) covered by **two 50% vertical-slat Blinds** (`left`: plain controls + **Make it** footer; `right`: large render preview + **Change this** / **More like this** + `62px` thumbnail strip + VLM discrepancy notice) + right `320px` **Producer side-pane** (animated head + speech bubble + chat + image drop + model picker). | Blinds slide apart `±101%` to reveal ComfyUI live with `hands.js` editing; 2-way sync between Blinds controls and ComfyUI nodes; approval-gated **Missing Model Download** cards (`REQ-013..015`); **Suggestion cards** with deterministic VRAM-fit badges (`REQ-037..039`). |
| **4. Workflows Inspector** (`workflows.rs`) | 3-column grid (`220px` saved list · `1fr` dotted pan/zoom SVG node graph · `270px` right inspector with `Plugs` / `Run` tabs). | Click any node input to plug/edit values, highlight missing models in orange, run directly with inline results, copy-on-edit safety. |
| **5. Sound & Rap Battle** (`battle.rs`, `battle_match.rs`) | Setup: Producer row + **2 colored Rapper seat cards** flanking a `VS` badge (AI picker + `ComfyUI | VoiceStudio` sliding pill switch) + theme input + **Start**. Live Match: Ring spotlight + 4-stage pip progress bar + comic dialogue + side-by-side verses + big `64px` audio player + synced karaoke lyrics + step-resumable **Go on**. | Live animated equalizer bars / thinking dots; silence guard; voice-similarity warning; Past Battles list. |
| **6. Setup & GPU Health** (`setup.rs`) | Responsive `auto-fit` **GPU columns** (`CUDA` green · `ROCm` coral · `CPU` silver) showing ComfyUI & VoiceStudio installs + status + install log, **Job-to-GPU routing pills**, existing-install URL/folder rows, and top **Health Card** (`ok` / `warning` / `trouble`). | Auto-detects `~/Toolbox/ComfyUI` & `~/Toolbox/ComfyUI-AMD`; OOM-isolated process controls. |
| **7. Import Models Modal** | Centered `620px` overlay (`8vh` from top) with Hugging Face URL/search bar, `~/Downloads/*.safetensors` local picker, VRAM/type badges, and resumable SHA-256 download progress. | Adult-content filter (`REQ-040`), safetensors metadata sniffing, disk-space check. |

### Why V1 Needs a V2 Redesign
1. **Duplicate Chrome & Wasted Width:** Inside Catbot V2's sliding-door layout, Catbot V2 **already keeps a live Bot Chat Fence on the left (`28%`)** and has its own `38px` top bar. Putting V1's `248px` left sidebar AND `320px` right Producer column inside the remaining `72%` squeezes ComfyUI's canvas to `<50%` of the monitor.
2. **Visual Mismatch:** V1's flat `#121212` charcoal + iOS `#1084fe` blue clashes with Catbot V2's deep midnight-slate radial glass (`#0b0f17` → `#142238`), crisp `1px` translucent borders, and `#2dd4bf` teal / `#60a5fa` sky glow.
3. **Rigid Panes vs. Fences:** Catbot V2's signature identity is compact, high-readability **Glass Fence Panels** (`panel` + `panel-head` + `panel-body`), dense `12–13.5px` typography, tactile resizers, and GPU-composited **Digital Sliding Doors**.

---

## 2. Catbot V2 Style System for Studio V2

Studio V2 adopts Catbot V2's exact design tokens (`crates/catbot-ui/assets/style.css`) and mirrors `[data-theme="dark" | "light"]` automatically from the parent Catbot V2 window.

### 2.1 Color & Glass Surface Tokens

| Token | Dark (Default) | Light (`[data-theme="light"]`) | Studio Usage |
|---|---|---|---|
| `--bg` / `--bg-grad` | `#0b0f17` · radial `#142238 → #070a10` | `#e9eff6` · radial `#fff → #dbe5f0` | Studio canvas backdrop |
| `--panel` | `rgb(17 24 39 / 0.84)` + `blur(14px)` | `rgba(255 255 255 / 0.82)` | Every Fence card, Blinds pane, Inspector |
| `--c-glass` | `15 23 42` | `255 255 255` | Panel headers (`0.88`), nested cards (`0.72`), pills (`0.70`) |
| `--c-well` | `11 17 30` | `243 246 250` | ComfyUI canvas well, dotted workflow canvas, code/log boxes |
| `--c-raised` | `30 41 59` | `241 245 249` | Default buttons, hover rows, active segmented pills |
| `--border` | `rgb(148 163 184 / 0.18)` | `rgba(51 65 85 / 0.20)` | All `1px` panel/card/control borders |
| `--border-glow` | `rgb(45 212 191 / 0.44)` | `rgba(13 148 136 / 0.55)` | Active/focused cards, hover buttons, Studio chamber border |
| `--accent` / `--accent-2` | `#2dd4bf` (teal) / `#60a5fa` (sky) | `#0b7a70` / `#2563eb` | Primary **Make it** CTA, active tabs, digital door seam |
| `--warn` / `--danger` | `#f59e0b` / `#f87171` | `#b45309` / `#b91c1c` | Missing models, VLM discrepancy dots, Stop & errors |
| `--text` / `--muted` | `#e5edf8` / `#94a3b8` | `#16202e` / `#526073` | Primary copy vs. metadata & hints |

### 2.2 Room & Hardware Identity Accents (Shared 12-Color Palette)
Carry over V1's intuitive room color-coding using Catbot V2's exact `--identity-*` tokens as subtle border/glow tints (never loud flat fills):

- **Front / Producer:** `--identity-teal` (`#01A492`) + `--accent` (`#2dd4bf`)
- **Image Desk:** `--identity-coral` (`#E5634E`)
- **Sound / Rap Battle:** `--identity-purple` (`#8d69ce`)
- **Video Desk:** `--identity-blue` (`#377FE6`)
- **Workflows:** `--identity-green` (`#009957`)
- **Setup / GPUs:** `--identity-silver` (`#A8ADB4`), with **NVIDIA/CUDA** in `--identity-green` and **AMD/ROCm/Vulkan** in `--identity-coral`

### 2.3 Typography, Density & Geometry
- **Fonts:** Zero-CDN native stack matching Catbot V2:
  - UI: `system-ui, -apple-system, "Segoe UI", Roboto, sans-serif` (`13px` body, `11.5px` headers/buttons, `600` weight)
  - Technical / Models / VRAM / Ports: `ui-monospace, "JetBrains Mono", Menlo, monospace` (`11px`, `font-variant-numeric: tabular-nums`)
- **Radii Scale (Crisper than V1's 18–22px bubbles):**
  - Fence panels / modals: `12px` (`--radius`)
  - Inner cards / thumb tiles / inputs: `10px`
  - Buttons / selects / segmented tabs: `8px` (`7px` inside segmented switches)
  - Status pills / room badges / progress bars: `999px`
- **Compact Chrome:**
  - Studio header strip: `34px` high (`panel-head` gradient `90deg, rgb(var(--c-glow) / 0.14), rgb(var(--c-glass) / 0.92)`)
  - All primary CTAs (`▶ Make it`, `🪟 Blinds`, `⬇ Download`): `.btn-accent` teal-to-sky gradient (`rgb(var(--c-glow) / 0.24) → rgb(var(--c-sky) / 0.24)`) with `1px solid var(--border-glow)` and `--bright` text.

---

## 3. V2 Layout Mapping — Same Power, Zero Redundant Chrome

When the user switches Catbot V2's top bar to **`🎨 Studio`**, the two **Digital Sliding Doors** open across the center + right (`72%`), leaving **Catbot V2's live Bot Chat Fence on the left (`28%`)** with a draggable vertical splitter between them.

### 3.1 Replace V1's `248px` Left Sidebar with a Compact Top Room Strip
Instead of burning `248px` on a second sidebar beside Catbot V2's Bot Chat:
- The Studio Workspace header (`panel-head`) holds a segmented **Room Pill Bar** modeled directly on Catbot V2's `.mode-switch`:
  `[ 🏠 Front | 🖼 Image | 🎵 Sound | 🎬 Video | 🔀 Workflows | ⚙ Setup • ]`
- Right side of the same `34px` bar holds context-aware actions:
  - In **Image / Video**: Workflow dropdown · `📦 Models` · **`🪟 Open/Close Blinds`** pill · `✕ Back to Catbot`
  - In **Setup**: live `ONLINE / WARNING` pill (mirrored as a dot on the `Setup` tab)

### 3.2 Unified Producer / Crew Chat (Zero Double Chat)
- On Desktop, the left rail is **Catbot V2's Bot Chat Fence** (defaulting to the Studio Producer or any chosen bot via the header `Chat:` picker).
- Inside the **Image / Video Desk**, instead of V1's permanent `320px` right Producer sidebar, show a slim **`36px` Producer Status Strip** above the Blinds stage (`[Animated Mascot 24px] "Swapped checkpoint to sdxl_turbo — ready when you press Make it" [Open Chat ↗]`). Users direct the Producer from the left Bot Chat Fence (or tap the strip on mobile), giving ComfyUI **100% of the Studio column width**.

### 3.3 The Six Rooms in Catbot V2 Style

1. **Front Page (`🏠 Front`)**
   - Keep V1's memorable emotional centerpiece, restyled in V2 glass:
     - Animated **Producer mascot** (`112px`) with teal halo + glass **Command Capsule** (`"What are we making today?"` input + attach picture button + teal send button).
     - **3 Room Arc Portals** (`Image` coral · `Sound` purple dipped `18px` · `Video` blue): translucent glass circles (`92px`) with `1.5px` identity-colored rings that glow on hover.
     - **Projects Fence Card** below: 2-column `.card` (`In Progress` | `Saved`) using compact V2 rows with thumbnail previews and one-click resume.

2. **Image & Video Desk (`🖼 Image` / `🎬 Video`) — The ComfyUI Blinds Stage**
   - **Persistent ComfyUI Layer:** Single iframe pointed at the loopback Editor Door (`hands.js` injected), kept mounted via `visibility: hidden; position: absolute; inset: 0` when switching rooms so active ComfyUI graphs never reset.
   - **Catbot V2 Digital Blinds (Upgrade from V1's flat slats):**
     - Reuse Catbot V2's exact GPU-composited two-leaf door physics (`translate3d(-102%,0,0)` / `translate3d(102%,0,0)`, `490ms cubic-bezier(0.16, 1, 0.3, 1)` open / `270ms` close, glowing `2px` teal center seam) with subtle vertical slat lines (`repeating-linear-gradient(90deg, rgb(var(--c-glow) / 0.04) 0 1px, transparent 1px 40px)`).
     - **Left Blind Leaf (Plain Controls Fence):**
       - Prompt / Negative Prompt inputs, Checkpoint & Aspect/Steps/CFG chips, Picture Hand-In drop zone (`REQ-019..022`), inline **Missing Model Download** card (`REQ-013..015`) with amber border & disk-space readout, and pinned bottom action bar (**`▶ Make it`** `.btn-accent` + live progress bar + **`■ Stop`** `.btn-danger`).
     - **Right Blind Leaf (Render Stage & VLM Critic):**
       - Crisp framed preview image on `--c-well` backdrop, VLM double-check badge (`✓ Matches brief` teal / `⚠ Discrepancy spotted` amber, `REQ-030..032`), action row (**`✎ Change this`**, **`↻ More like this`**, **`↗ Send to Artifacts`**), and scrollable `58px` square thumbnail filmstrip at the bottom.
   - **Blinds Open State:** Both leaves slide cleanly off-stage; a floating translucent **`🪟 Close Blinds`** pill + **`▶ Make it`** mini-bar stays docked at top-right so you can tweak nodes in ComfyUI and run immediately.

3. **Workflows (`🔀 Workflows`)**
   - 3-column Fences grid with tactile Catbot V2 splitters:
     - Left (`210px`): Saved Workflows list (user workflows marked read-only lock icon; Studio copies tagged `copy`).
     - Center (`1fr`): Dotted `--c-well` pan/zoom SVG graph with teal-highlighted plugged nodes and amber-outlined missing-model nodes.
     - Right (`260px`): Segmented `Plugs | Run` Fence card + **`+ Import Workflow (.json / .png)`** button.

4. **Sound & Rap Battle (`🎵 Sound`)**
   - Keep V1's beloved stage layout, upgraded to V2 glass:
     - Compact Producer selector `.card`, 2 identity-tinted **Rapper Seat Cards** flanking a glowing purple `VS` badge, V2 segmented `ComfyUI | VoiceStudio` pill switch, and theme bar.
     - Live Match view uses V2 glass `.card`s for the spotlight ring, 4-stage teal/purple pip bar, side-by-side lyric cards, synced karaoke fade mask, and **`▶ Go on`** resume card on interruption.

5. **Setup & Dual-GPU Runtime (`⚙ Setup`)**
   - Mirrors Catbot V2's **Dual-GPU VRAM Deck** visual language:
     - Top **Health Banner** `.card` (`ALL READY` teal / `WARNING` amber / `TROUBLE` rose).
     - Side-by-side **GPU Fence Cards** (`AMD 16 GB · :8189` coral accent | `NVIDIA RTX 2070 SUPER 8 GB · :8188` green accent) showing live VRAM bar, ComfyUI install path (`~/Toolbox/ComfyUI*`), `▶ Start / ■ Stop / ↻ Restart` buttons, and OOM-isolated status pill.
     - **Job Routing Matrix** (Image · Video · Audio · Visual Critic → GPU pill toggle) + **15-minute idle auto-stop** toggle.

6. **Import Models Overlay (`📦 Models`)**
   - Catbot V2 `.modal` glass dialog (`max-width: 620px`, `--modal` `#111827`, `1px solid var(--border-glow)`):
     - Hugging Face URL/search bar (safe/SFW filter always on), `~/Downloads/*.safetensors` local scanner tab, deterministic **VRAM Fit pills** (`Fits 16GB` teal · `Tight` amber · `Offload` muted), and resumable SHA-256 download rows with `Pause / Resume`.

---

## 4. Motion, Accessibility & Mobile Rules

- **Pure GPU Transitions:** Only animate `transform` and `opacity` (`translate3d`, `scale`) on Blinds leaves and panel switches; suspend `backdrop-filter` during transitions (matching Catbot V2's `.is-transitioning` rule) to keep WebKitGTK silky at 60fps.
- **Reduced Motion:** Under `@media (prefers-reduced-motion: reduce)`, all Blinds, breathing Producer animations, and progress sweeps snap cleanly with zero motion sickness.
- **Phone / Android Companion (`<= 820px`):**
  - Top Room Strip becomes a horizontally scrollable pill strip; the two Blinds leaves stack vertically (`Controls` above `Preview`, or toggleable `Controls | Preview` segmented tab on narrow screens) while Catbot V2's hardware Back button returns from Studio → Catbot Chat cleanly.
- **Zero-CDN & Strict CSP:** No external fonts, scripts, or CDN links. Everything ships embedded inside `crates/studio-ui` and serves strictly over `/x/studio/*` with `X-Frame-Options: SAMEORIGIN`.

---

## 5. Implementation Checklist for `crates/studio-ui`

1. **Theme Bridge:** Inherit `data-theme` (`dark`/`light`) from parent Catbot V2 document (via `MutationObserver` + `postMessage` fallback).
2. **Base Tokens (`studio.css`):** Import the exact `--bg`, `--panel`, `--c-*`, `--accent`, `--identity-*`, `.btn`, `.pill`, `.card`, and `.digital-doors` classes so Studio V2 is indistinguishable in craft from Catbot V2.
3. **Room Shell (`desk.js`):** Implement the 6-room segmented strip + persistent hidden-when-away ComfyUI iframe + 2-leaf Digital Blinds stage.
4. **Progressive Wiring:** Connect `Setup` → `/api/runtime`, `Models` → `/api/models` + HF importer, `Image/Video Desk` → `comfy-blinds` + `producer-mind` + `iteration-loop`, and `Sound` → `audio-battle`.

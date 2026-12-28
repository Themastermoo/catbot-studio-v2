# Catbot Studio V2 — Modular ComfyUI Architecture

`Catbot-StudioV2` is an out-of-process **AGPL-3.0-or-later** companion module for **Catbot V2**, built on the **Foundation + Modular Bricks** pattern and independently installable/updatable from Catbot V2's **`🧩 Modules`** Fence (`catbot-module.json`).

## Folder & Crate Map

| Folder | Crate | Contract | Role |
|---|---|---|---|
| `foundation/studio-foundation` | `studio-foundation` | — | WAL SQLite `studio.db`, `studio.lock`, manifest self-check |
| `bricks/engine-runtime` | `engine-runtime` | `studio.runtime/v1` | Discovers `~/Toolbox/ComfyUI` (:8188 NVIDIA) & `~/Toolbox/ComfyUI-AMD` (:8189 AMD), loopback launch specs, OOM isolation (`oom_score_adj`), 15m idle stop |
| `bricks/model-vault` | `model-vault` | `studio.models/v1` | Local checkpoint/LoRA/VAE scanner, deterministic VRAM fit, approval-gated model imports |
| `bricks/workflow-architect` | `workflow-architect` | — | Local node/subgraph index, deterministic `comfy-graph` validation, copy-on-edit workflow safety |
| `bricks/comfy-blinds` | `comfy-blinds` | `studio.blinds/v1` | 2-way Blinds controls + `hands.js` bridge over live ComfyUI |
| `bricks/visual-critic` | `visual-critic` | — | Local-only 4B–8B VLM structured `CritiqueVerdict` |
| `bricks/producer-mind` | `producer-mind` | `studio.producer/v1` | Ideas-first Producer persona, **Make it** gate, Change-This / More-Like-This |
| `bricks/iteration-loop` | `iteration-loop` | — | Dual-GPU autonomous render + critic loop with Budgeted Run cap & Stop |
| `bricks/audio-battle` | `audio-battle` | `studio.audio/v1` | Sound Studio & bar-aligned Rap Battle pipeline |
| `crates/studio-ui` | `studio-ui` | `studio.ui/v1` | Embedded zero-CDN Studio Desk & Blinds UI served at `/x/studio/desk` |
| `crates/studio-engine` | `studio-engine` | `expansion.v2` | Loopback `127.0.0.1:8799` host wiring all bricks + graceful `/api/shutdown` for hot updates |
| `workflows/` | — | — | Starter copy-on-edit ComfyUI workflow templates |
| `prompts/` | — | — | Studio Producer system prompts |

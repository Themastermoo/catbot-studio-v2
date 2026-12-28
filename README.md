# Catbot Studio V2

Out-of-process **AGPL-3.0-or-later** ComfyUI + multi-modal studio module for **Catbot V2**, built on the **Foundation + Modular Rust Bricks** architecture and managed independently via Catbot V2's **`🧩 Modules`** Fence (`catbot-module.json`).

## Workspace Layout

- **License firewall:** Imports Catbot V2's shared `Apache-2.0` bricks (`catbot-connector-sdk`, `sql-ledger`, `gpu-lease`, `comfy-graph`, `asset-bus`) one-way and runs as a separate loopback process on `127.0.0.1:8799`. Zero AGPL code ever enters `CatbotV2`.
- **`foundation/studio-foundation`:** WAL SQLite `studio.db` via `sql-ledger` + `studio.lock` process ownership + `expansion.toml` manifest self-check.
- **`bricks/engine-runtime` (`studio.runtime/v1`):** Discovers local `~/Toolbox/ComfyUI` (:8188 NVIDIA) & `~/Toolbox/ComfyUI-AMD` (:8189 AMD) installs, builds loopback-only OOM-isolated launch specs, and manages idle auto-stop.
- **`bricks/model-vault` (`studio.models/v1`):** Scans local ComfyUI checkpoints/LoRAs/VAEs/ControlNets/CLIPs and computes deterministic VRAM fit.
- **`bricks/workflow-architect`:** Local Node/Subgraph Index, deterministic `comfy-graph` validation, and strict **copy-on-edit** workflow protection.
- **`bricks/comfy-blinds` (`studio.blinds/v1`):** 2-way Blinds controls + `assets/hands.js` bridge over live ComfyUI.
- **`bricks/visual-critic`:** Local-only 4B–8B VLM structured `CritiqueVerdict` evaluating renders against an Art Director's `CreativeBrief`.
- **`bricks/producer-mind` (`studio.producer/v1`):** Ideas-first Studio Producer persona (`prompts/producer.md`), **Make it** gate, and Change-This / More-Like-This flow.
- **`bricks/iteration-loop`:** 2-Tier dual-GPU autonomous concept-art loop with Budgeted Run cap `N` and instant **Stop**.
- **`bricks/audio-battle` (`studio.audio/v1`):** Modular Sound Studio & bar-aligned Rap Battle pipeline.
- **`crates/studio-ui` (`studio.ui/v1`):** Zero-CDN interactive Studio Desk & Blinds UI served at `/x/studio/desk`.
- **`crates/studio-engine`:** Loopback `127.0.0.1:8799` server answering `/health`, `/tools`, `/api/runtime`, `/api/models`, `/api/ideas`, `/api/shutdown`, `/tools/produce_concept`, `/tools/stop`, and `/desk`.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the full contract map.

## Build, Test & Run

```sh
cargo test --workspace --offline
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo build --release --offline -p studio-engine
```

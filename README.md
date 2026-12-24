# Catbot Studio V2

Out-of-process **AGPL-3.0** multi-modal studio expansion for **Catbot V2**, redesigned on the **Foundation + Modular Rust Bricks** architecture.

## Architecture

- **License firewall:** Imports Catbot V2's shared `Apache-2.0` bricks (`catbot-connector-sdk`, `sql-ledger`, `gpu-lease`, `comfy-graph`, `asset-bus`) one-way and runs as a separate loopback process on `127.0.0.1`. Zero AGPL/GPL code ever enters `CatbotV2`.
- **`foundation/studio-foundation`:** WAL SQLite `studio.db` via `sql-ledger` + `studio.lock` process ownership + `expansion.toml` manifest self-check.
- **`bricks/workflow-architect`:** Local Node/Subgraph Index, deterministic `comfy-graph` validation (catching bad wires and missing models before ComfyUI runs), and strict **copy-on-edit** workflow protection (original user workflows stay byte-for-byte untouched).
- **`bricks/visual-critic`:** Local-only 4B–8B VLM structured `CritiqueVerdict` evaluating renders against an Art Director's `CreativeBrief`.
- **`bricks/iteration-loop`:** 2-Tier Autonomous Concept-Art Pipeline—leases the 16 GB AMD GPU exclusively to ComfyUI while keeping the 4B–8B Visual Critic resident on the 8 GB NVIDIA GPU, enforces the upfront Budgeted Run cap `N` and instant **Stop**, and returns finalists + the saved reusable workflow.
- **`crates/studio-engine`:** Loopback `127.0.0.1` server answering `/health`, `/tools`, `/tools/produce_concept`, `/tools/stop`, and `/desk` (interactive Blinds Open/Closed UI), wired to live ComfyUI (`127.0.0.1:8188`) and local Ollama VLM (`qwen3-vl:4b-instruct` on `127.0.0.1:11434`), authenticated by `x-catbot-expansion-key`.

## Build, Test & Run

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
CATBOT_EXPANSION_LISTEN=127.0.0.1:8799 cargo run -p studio-engine
```

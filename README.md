# Sable

A Rust browser runtime that makes AI agents cheaper, faster and more accurate on the web. See [PLAN.md](PLAN.md) for the architecture and roadmap.

Instead of sending screenshots or raw DOM to the model, Sable compiles the page into a short text outline with **stable element IDs**. It sends **deltas** between steps and runs **batched action programs** locally, with no model round trip between operations.

```text
@page "Orders" http://localhost:3100/ops/orders | view 0-713 of 1180
main
  h1 Orders
  [f3k2a search "Search orders"] [bq81z "Search"] [f8a1c select "Status" ="All" opts:All|Pending|Paid|…]
  table "Orders"
    Order | Date | Customer | Total | Status
    [a7c2x "#1042"] | 2026-11-27 | Ada Li | $84.10 | Paid
  … 12 lines below (9 controls)
```

## Components

| Path | What it is |
|---|---|
| [`crates/sable-cdp-gen`](crates/sable-cdp-gen) | Generates typed Rust for Chrome's whole DevTools protocol (59 domains) from Chrome's own protocol description |
| [`crates/sable-cdp`](crates/sable-cdp) | Async CDP client: one WebSocket with multiplexed sessions, isolated page contexts, all page data fetched in one parallel capture |
| [`crates/sable-observe`](crates/sable-observe) | **Observation compiler**: DOM + accessibility tree → compact outline. Stable IDs, viewport scoping, modal focus, occlusion detection, password masking, deltas |
| [`crates/sable-act`](crates/sable-act) | **Action engine**: runs `click/fill/select/check/press/wait_for/…` programs. Checks each target is visible and uncovered before acting, waits for network and DOM to go quiet instead of sleeping, re-finds elements that re-render, and requires confirmation for destructive actions |
| [`crates/sable-server`](crates/sable-server) | HTTP API (axum) over a warm browser |
| [`proving-grounds`](proving-grounds) | Next.js test site: OpsDesk (admin) + ShopLite (store), 40 tasks with state checkers, chaos modes (`latency`, `popups`, `layout`, `redesign`) |
| [`agent`](agent) | Python agent loop (official `anthropic` SDK), a screenshot-only baseline using Claude's computer toolset, and the `sable-bench` harness |

## Run it

```bash
cargo build --release
(cd proving-grounds && npm install && npm run build && npm start)       # :3100
./target/release/sable-server --port 7400                               # :7400
(cd agent && python3 -m venv .venv && .venv/bin/pip install -e ".[dev]")
```

```bash
cargo test                                                    # Rust (real headless Chrome)
(cd proving-grounds && npm test)                              # every task checker
(cd agent && .venv/bin/pytest)                                # agent loop with a scripted stand-in model
cargo run --release -p sable-observe --example measure        # outline size vs HTML / accessibility JSON / screenshot
cargo run --release -p sable-act --example scripted           # solve 6 tasks through the real UI, no model
```

Benchmark (costs real API money: set `ANTHROPIC_API_KEY`, and keep `--budget` low):

```bash
cd agent
.venv/bin/sable-bench run --arm sable  --tasks all --out results/sable.jsonl  --budget 5
.venv/bin/sable-bench run --arm vision --tasks all --out results/vision.jsonl --budget 5
.venv/bin/sable-bench report results/*.jsonl --failures
```

## Measured so far

Apple Silicon laptop, Chrome 158 headless, release build. Token counts are estimates (text ≈ chars/4; images ⌈w/28⌉·⌈h/28⌉).

**Observation size on 10 real sites** (median ratio vs Sable's viewport outline):

| | vs Sable outline |
|---|---|
| Raw HTML | **78×** larger |
| Raw accessibility-tree JSON | **206×** larger |
| A screenshot | **1.6×** larger |

Compiling a page takes 0.1–7.4 ms. One Wikipedia article: 2.2M tokens of accessibility JSON compiles to a 1.3k-token viewport outline.

**Scripted runs through the real UI, no model** (`examples/scripted.rs`): 6/6 tasks pass the app's own checker, 1.2–2.4 s each, including the popup and redesign chaos variants.

**Browser layer:** ~50 µs per CDP round trip, ~83 µs per JS evaluate.

**Not measured yet:** model-in-the-loop success rate, cost and latency against the screenshot baseline. That needs an API key and a spending budget.

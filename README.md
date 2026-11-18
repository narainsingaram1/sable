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
| [`agent`](agent) | Python agent loop (Anthropic or OpenRouter), a screenshot-only baseline, **skills** (learn from a passing run, replay with no model calls), and the `sable-bench` harness |
| [`infra`](infra), [`deploy`](deploy) | Azure Bicep (Container Apps, ACR, Key Vault, Storage, Log Analytics/App Insights, optional AKS + KEDA), Dockerfiles, docker-compose, AKS manifests |
| [`.github/workflows`](.github/workflows) | CI (Rust, Node, Python, full-stack e2e, Bicep build, Docker builds) and a manual OIDC deploy to Azure |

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

### Free models via OpenRouter

The agent can also run on OpenRouter's OpenAI-compatible API, including free models. An adapter translates requests and replies, so the agent loops, harness and reports are unchanged. Set `OPENROUTER_API_KEY` in your shell, then:

```bash
.venv/bin/sable-bench models               # free models with tool calling (add --vision for image input)
.venv/bin/sable-bench run --provider openrouter --model <id>:free --arm sable  --tasks all --parallel 2 --rpm 15 --out results/or-sable.jsonl
.venv/bin/sable-bench run --provider openrouter --model <id>:free --arm vision --tasks all --parallel 2 --rpm 15 --out results/or-vision.jsonl
```

- **Same model for both arms:** use one model for `sable` and `vision` so the comparison is fair. The vision arm needs a model listed with `vision`.
- **Rate limits:** free tiers are rate-limited. `--rpm` caps requests per minute across workers, and 429 responses are retried with backoff.
- **Metrics:** cost is $0 on free models, so compare tokens, model calls, ops ÷ optimal and wall-clock time.
- **Reproducibility:** avoid the `openrouter/free` router, which switches models between calls.
- **Data use:** some free endpoints log prompts, so only point them at test sites.

The Azure deployment in PLAN.md is unaffected: the model provider is just the API the agent calls.

### Skills

`--skills DIR` makes the harness learn from every passing run and replay on later ones. A skill is the run's action programs with element ids swapped for locators (kind, role, name, row context), and instruction values (order numbers, codes, emails, quoted text) swapped for parameters. "Refund order #1042" and "Refund order #1077" therefore share a skill. Replay runs the actions with no model calls, then makes one model call to confirm (and answer, if the task asks a question). If replay breaks, the agent takes over from that point.

```bash
.venv/bin/sable-bench run --tasks all --repeats 2 --skills skills/ --out results/skills.jsonl
.venv/bin/sable-bench report results/skills.jsonl     # rows "sable" vs "sable+skill"
```

## Deploy to Azure

```bash
docker compose up -d sable proving-grounds          # the same images locally
az group create -n sable-rg -l eastus2
az deployment group create -g sable-rg -f infra/main.bicep -p deployApps=false   # registry, identity, vault, storage, monitoring
# push images (CI does this: .github/workflows/deploy.yml), then:
az deployment group create -g sable-rg -f infra/main.bicep -p imageTag=<tag> -p openRouterApiKey=$OPENROUTER_API_KEY
az containerapp job start -g sable-rg -n <benchJobName> --args "run --provider openrouter --model <id>:free --tasks all"
```

- **Public:** Proving Grounds only. sable-server is internal to the Container Apps environment and scales 0–5 on concurrent requests.
- **Secrets:** API keys live in Key Vault and reach the benchmark job through the managed identity.
- **Results:** written to an Azure Files share.
- **AKS:** `deployAks=true` adds a cluster with a tainted `browsers` node pool (scales from zero), KEDA and workload identity. Apply [deploy/k8s/sable.yaml](deploy/k8s/sable.yaml) to it.
- **Deploy workflow:** `.github/workflows/deploy.yml` logs in with OIDC (federated credentials, no stored passwords), builds images in ACR and deploys both passes.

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

**Skills (scripted stand-in model):** the first run solves a task in 3 model calls and saves a skill. The repeat replays the same operations and finishes in **1** model call.

**Not measured yet:** success rate, tokens and latency with a real model against the screenshot baseline. That needs an API key (Anthropic, or a free OpenRouter model).

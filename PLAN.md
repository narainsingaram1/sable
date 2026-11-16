# Sable — a browser runtime that makes agents cheaper, faster, and more accurate

> **One-line pitch:** Same model, same tasks, *X× fewer tokens, Y× lower latency, +Z pts success* vs. browser-use / Stagehand / the reference computer-use loop — because Sable treats the browser as a **compiler target**, not a camera.

Everything below is the architecture, the stack, the benchmark harness, the test site, and a week-by-week build order. Numbers marked **target** are hypotheses you must measure, never claims.

---

## 0. Why this is a real problem (grounding from the papers you sent)

| Finding | Source | What Sable does about it |
|---|---|---|
| Planning + reflection LLM calls are ~75–94% of task latency; later steps take ~3× longer than early ones because the prompt grows | OSWorld-Human (arXiv 2506.16042) | Fewer LLM calls per task (action batching, compiled skills); append-only, cache-friendly context so growth is cheap |
| Top agents take 1.4–2.7× more steps than a human-optimal trajectory | OSWorld-Human | Macro-actions with local guards; measure **steps ÷ human-optimal steps** as a headline metric |
| Accessibility-tree extraction took 3–26 s per observation and added thousands of tokens | OSWorld-Human | Extract the page in Rust straight off CDP `DOMSnapshot.captureSnapshot` in one round trip; compress to a compact Page IR |
| Grounding (clicking the wrong thing) causes ~23% of errors and up to 30 extra steps | OSWorld-Human | Act on **stable semantic element IDs**, not pixel coordinates; vision only as a fallback |
| Consecutive screenshots are mostly redundant; dropping redundant patches cut tokens ~46% and *raised* success ~3% | ReVision (arXiv 2605.11212) | Same idea, but on structure: send **diffs** of the Page IR between steps, and crop only changed regions when an image is needed |
| Vision agent used ~45× the input tokens, ~6.6× the steps, and ~50× the time of an API agent on the same task | Reflex benchmark via Baytech | **API discovery:** watch the page's own XHR/fetch traffic and promote stable endpoints to direct tools |
| Caching the full history + batch-pruning screenshots (20→1) gave 29–76× cheaper runs and 4–5× faster | Asana engineering | Cache-aware context manager: append-only messages, breakpoint on latest tool result, prune in batches |

**Your thesis:** Most of the cost of browser agents comes from the *interface between the model and the browser*, not the model. Sable is a new interface.

---

## 1. System overview

```
                        ┌──────────────────────────────────────────────┐
                        │                sable-planner                 │
   task ───────────────▶│  model router · context manager · skill      │
                        │  retrieval · verifier · budget/cost meter    │
                        └───────▲───────────────────────────┬──────────┘
                     Page IR / diffs                macro-action program
                                │                           ▼
┌───────────────────────────────┴───────────────────────────────────────────┐
│                         sable-core  (Rust, tokio)                          │
│  ┌────────────┐ ┌──────────────┐ ┌────────────┐ ┌───────────┐ ┌─────────┐ │
│  │ CDP client │ │ Observation  │ │ Action VM  │ │ Net tap + │ │ Skill   │ │
│  │ (raw WS,   │ │ compiler     │ │ (guards,   │ │ API       │ │ compiler│ │
│  │ codegen'd) │ │ DOM→Page IR, │ │ waits,     │ │ discovery │ │ + replay│ │
│  │            │ │ diff, crops  │ │ batching)  │ │           │ │         │ │
│  └─────┬──────┘ └──────────────┘ └────────────┘ └───────────┘ └─────────┘ │
└────────┼──────────────────────────────────────────────────────────────────┘
         │ CDP over WebSocket (one connection, multiplexed sessions)
┌────────▼────────────────────────────┐        ┌───────────────────────────┐
│ sable-fleet: warm Chromium pool     │        │ sable-bench + Proving     │
│ (chrome-headless-shell), isolated   │◀──────▶│ Grounds (test web apps    │
│ BrowserContexts, AKS / ACA on Azure │        │ with checkers), dashboard │
└─────────────────────────────────────┘        └───────────────────────────┘
```

Five ideas, each one measurable on its own (that's what makes the ablation table on your README compelling):

1. **Observation compiler:** DOM + AX tree → compact, stable-ID **Page IR** → **delta** per step.
2. **Action VM:** the model emits a short *program* of actions with guards; Rust runs it with zero LLM round trips between steps.
3. **Cache-aware context manager:** append-only history designed so ≥85% of input tokens are cache reads (**target**).
4. **Skill compiler:** successful trajectories become parameterized, self-healing replay scripts → repeat tasks cost ~0 LLM calls.
5. **API discovery:** the network tap finds the JSON endpoints the UI calls, and the agent can call them directly.

Plus a **model router** that only goes to a bigger model when needed.

---

## 2. Technology choices (and why each one is defensible in an interview)

| Layer | Choice | Why |
|---|---|---|
| Core runtime | **Rust 1.8x, tokio, multi-thread runtime** | Real latency wins: fast DOM processing, no GC pauses, cheap concurrency for hundreds of sessions per node |
| CDP protocol | **Own client**: `tokio-tungstenite` + `serde` types generated at build time from `browser_protocol.json` / `js_protocol.json` (build.rs codegen) | Shows depth; avoids Playwright's Node hop. Fallback: `chromiumoxide` if you run short on time |
| JSON | `sonic-rs` (SIMD) for the hot CDP path, `serde_json` elsewhere | DOMSnapshot payloads are MBs; parsing speed matters |
| Images | `image`, `fast_image_resize`, `img_hash` (dHash) / own SSIM on tiles, `webp` encoder | Dirty-region crops, perceptual dedupe |
| Hashing / diff | `xxhash-rust` (xxh3) for subtree hashes; custom tree diff (keyed by stable ID) | O(n) diffs |
| Text compression for IR | Own tokenizer-aware formatter; verify with Claude `count_tokens` | You optimize for **tokens**, not bytes |
| Service API | **gRPC via `tonic`** (internal) + **`axum`** REST/WebSocket (public); protobuf schemas in `proto/` | Typed, streaming observations |
| SDKs | **Python** via `PyO3` + `maturin`; **TypeScript** via `napi-rs`; **MCP server** (`rmcp` crate) so any agent (Claude Code, etc.) can use Sable | Adoption story: "drop-in for browser-use" |
| LLM calls | Claude Messages API. Rust has no official Anthropic SDK, so the planner calls the HTTP API with `reqwest` + typed structs (or write the planner in Python with the official `anthropic` SDK; your call — see §4.6) | |
| Models | `claude-haiku-5-5` ($0.10/$0.50 per MTok) for routine steps, `claude-sonnet-5-5` ($2/$10) default, `claude-opus-5-5` ($4/$20) for hard recovery | Huge price spread = big router wins |
| Cloud | **Azure** (details §7): AKS + KEDA, Container Apps for the demo, Blob Storage, PostgreSQL Flexible Server + pgvector, Managed Redis, Monitor/App Insights, **Claude on Microsoft Foundry** | Azure is a natural fit, not a sticker: Claude models run on Foundry, so the whole stack can live in one cloud |
| Storage | Postgres (runs, skills, metrics) + pgvector (skill retrieval) ; Blob (traces, rrweb recordings, screenshots) ; DuckDB/Parquet locally for benchmark analysis | |
| Observability | `tracing` + `tracing-opentelemetry` → OTel Collector → Azure Monitor; Prometheus metrics via `metrics` crate | Every LLM call/CDP call is a span → flame graphs of an agent run (great screenshot for README) |
| Test site | **Next.js 15 + TypeScript**, Postgres, seeded deterministically; hosted on Azure Static Web Apps + Container Apps | You need a site you control so you can measure ground truth |
| Dashboard | Next.js + **rrweb** session replay + Recharts; side-by-side "Sable vs baseline" replays with token meters | This is what recruiters actually look at |
| Benchmarks | Your own Proving Grounds + public: **WebArena** (self-hosted Docker), **WebVoyager** / **Online-Mind2Web** subsets, optionally **OSWorld** Chrome subset | |
| CI | GitHub Actions: `cargo nextest`, `clippy -D warnings`, `cargo deny`, criterion benches with regression gates, nightly benchmark run to Azure | |
| IaC | **Bicep** (Azure-native) or Terraform `azurerm`; pick Bicep to show Azure fluency | |

---

## 3. Repository layout

```
sable/
├─ Cargo.toml                    # workspace
├─ crates/
│  ├─ sable-cdp/                 # codegen'd CDP types + WS client + session mux
│  │  ├─ build.rs                # reads protocol JSON → src/gen/*.rs
│  │  └─ src/{conn.rs,session.rs,events.rs}
│  ├─ sable-observe/             # Page IR compiler, differ, region cropper
│  │  └─ src/{snapshot.rs,ir.rs,ids.rs,prune.rs,diff.rs,render.rs,vision.rs}
│  ├─ sable-act/                 # Action VM: ops, guards, waits, actionability checks
│  ├─ sable-net/                 # Fetch-domain tap, endpoint clustering, API tool synthesis
│  ├─ sable-skills/              # trajectory → skill compiler, self-healing locators, replay
│  ├─ sable-planner/             # LLM client, router, context manager, verifier, budgets
│  ├─ sable-fleet/               # Chromium pool, context leasing, health, autoscale hooks
│  ├─ sable-server/              # tonic + axum, auth, session API
│  ├─ sable-mcp/                 # MCP server exposing Sable tools
│  └─ sable-bench/               # runner, baselines adapters, metrics, reports
├─ bindings/{python,node}/       # PyO3 / napi-rs
├─ proto/sable/v1/*.proto
├─ proving-grounds/              # Next.js test apps + task suite + checkers
├─ dashboard/                    # Next.js results + replay viewer
├─ infra/bicep/                  # Azure IaC
├─ deploy/{docker,helm}/
└─ docs/{architecture.md,ir-spec.md,results.md}
```

---

## 4. Component designs (granular)

### 4.1 `sable-cdp` — browser control without Playwright

- **One WebSocket per browser**, flattened target sessions (`Target.setAutoAttach {flatten:true}`), demux by `sessionId`. Request IDs from an `AtomicU64`; responses routed via `DashMap<u64, oneshot::Sender>`.
- **Pipelining:** fire independent commands concurrently (e.g. `DOMSnapshot.captureSnapshot` ‖ `Accessibility.getFullAXTree` ‖ `Page.getLayoutMetrics`) and `join!` them. Measure ms per observation.
- **Domains enabled:** `Page`, `Runtime`, `DOM`, `DOMSnapshot`, `Accessibility`, `Input`, `Network` (or `Fetch` for interception), `Emulation`, `Target`. Disable everything else (less event noise).
- **Readiness signal** (replaces `sleep(2)` and fixed `networkidle` waits): a composite "quiescence" detector in Rust:
  - in-flight request count (from `Network.requestWillBeSent` / `loadingFinished`) == 0 for 150 ms, ignoring long-polls/websockets/analytics hosts (denylist);
  - no DOM mutations for 100 ms (inject one tiny `MutationObserver` via `Page.addScriptToEvaluateOnNewDocument` that bumps a counter you read through a `Runtime.addBinding` callback);
  - no running CSS animations on the target element (`Animation` domain, optional).
  Track **wasted-wait ms** as a metric; this alone is a big latency win over fixed sleeps.
- **Isolation:** each agent session = `Target.createBrowserContext` inside a long-lived browser (milliseconds) instead of launching Chromium (hundreds of ms+). Hard isolation (separate processes) is a fleet-level option.

### 4.2 `sable-observe` — the observation compiler (the heart of the project)

**Input:** `DOMSnapshot.captureSnapshot{computedStyles:[display,visibility,opacity,cursor,pointer-events], includeDOMRects:true, includePaintOrder:true}` + `Accessibility.getFullAXTree`, joined on `backendNodeId`. Pierce shadow roots and same-origin iframes (snapshot includes them; for cross-origin OOPIFs, attach to the child target and merge).

**Pipeline:**
1. **Visibility + interactability pass:** drop nodes that are `display:none`, zero-area, `opacity:0`, off-screen beyond 1.5 viewports, or occluded (use paint order + rects: a node whose center point is covered by a later-painted opaque node is occluded). Mark interactables: native controls, ARIA roles (button, link, checkbox, combobox, tab, menuitem, option…), `cursor:pointer`, `contenteditable`, `tabindex>=0`, nodes with click listeners (`DOMDebugger.getEventListeners` only for ambiguous candidates — it's slow).
2. **Semantic collapse:** merge wrapper `div`/`span` chains; fold text into its nearest semantic ancestor; collapse repeated siblings (lists/tables) into a **template + rows** form; truncate long text with a per-node budget and a "…(+N chars) expand:#id" handle.
3. **Stable IDs:** ID = short base-36 hash of (role, accessible name, nearest landmark path, sibling index among same-role siblings). Stable across re-renders and *mostly* across sessions — this is what skills and diffs key on. Keep a `HashMap<StableId, BackendNodeId>` per page version.
4. **Rendering (token-optimized text):**
   ```
   @page "Orders · Admin" url=/admin/orders?page=2 scroll=0/3400
   nav  [a1 link "Dashboard"] [a2 link "Orders"*] [a3 link "Customers"]
   main
     h1 "Orders"
     [f1 textbox "Search orders" =""] [f2 combobox "Status" ="All" opts:6]
     table "Orders" cols:(#,Customer,Total,Status) rows:25 showing:1-10
       r1 (#1042, "Ada Li", $84.10, Pending)  [r1.b view]
       ...
     [p2 button "Next page"]
   ```
   Rules: one line per meaningful node, ≤ 2 levels of indentation, IDs in brackets, state as `=value`, `*`=current, `!`=disabled. Compare ≥3 formats (this one, JSON, HTML-lite) with `count_tokens` and success rate; keep the winner — that comparison is itself a nice blog post.
5. **Delta encoding:** after step 1, send only `+ added`, `- removed`, `~ changed` lines keyed by stable ID, plus a 1-line summary (`navigated: no · modal opened: "Confirm delete"`). Fall back to a full IR when > 40% of nodes changed (**tunable**). This is the structural analog of ReVision's patch dropping.
6. **Focus windows:** IR is scoped to the active modal/dialog when one exists (everything else is inert anyway).
7. **Vision fallback (only when needed):** triggers — canvas/SVG-heavy region with few interactables, `<img>`-only buttons with empty names, the planner explicitly asks `look(region)`, or verifier ambiguity. Then: screenshot via `Page.captureScreenshot{clip}` of the **dirty region only** (tile 64×64, dHash per tile vs last frame, union of changed tiles → bounding box), downscale to the smallest size that keeps text legible, WebP. Overlay set-of-marks labels with stable IDs so the model still answers with IDs, not coordinates.

**Metrics for this crate:** IR tokens per page (p50/p95) vs raw a11y tree vs raw HTML vs screenshot; observation latency ms; ID stability % across reloads; information-loss check = % of benchmark tasks still solvable by an oracle given only the IR.

### 4.3 `sable-act` — the Action VM

The model doesn't call one tool per round trip; it emits a **program**:

```json
{"ops":[
  {"op":"fill","id":"f1","text":"1042"},
  {"op":"press","key":"Enter"},
  {"op":"wait_for","expect":{"exists":{"role":"row","name_contains":"#1042"}},"timeout_ms":4000},
  {"op":"click","id":"r1.b"},
  {"op":"assert","expect":{"url_matches":"/admin/orders/1042"}}
],
"on_fail":"return_observation"}
```

- **Ops:** `click, fill, select, check, press, hover, scroll_to, upload, navigate, back, wait_for, assert, extract{schema}, call_api{tool,args}, run_skill{name,args}`.
- **Guards/expectations** are checked in Rust after each op against the fresh IR — the first failing guard stops the program and returns a diff + error. This is OSWorld-Human's "action grouping" made safe.
- **Actionability checks before each input** (visible, enabled, stable box for 2 frames, not covered) → scroll into view → dispatch real `Input.dispatchMouseEvent` at the element's box center (from `DOM.getContentQuads`), so you act like a user, not via JS `.click()`.
- **Speculative observation:** while the LLM is still generating (streaming), start pre-computing the IR; when the plan arrives, the first op can run immediately. Also *speculatively prefetch* the next IR right after the last op.
- **Destructive-action gate:** ops on elements whose names match delete/pay/submit/send patterns require `confirm:true` from the planner, and the server can require human approval. (Good safety story for interviews.)

### 4.4 `sable-net` — API discovery ("why click when you can call")

- Tap `Network.requestWillBeSent` / `responseReceived` / `getResponseBody` for XHR/fetch with JSON bodies on the task's origin.
- **Cluster** requests into endpoint templates (`GET /api/orders?page={int}&status={enum}`), infer JSON schemas from samples (`schemars`-style inference), link each to the UI action that triggered it (timestamp correlation with the last Action VM op).
- **Promote** endpoints seen ≥2 times with stable schemas to **read-only** tools (`GET` only by default; writes require explicit opt-in + same cookies/CSRF headers captured from the session). The planner sees: `api.list_orders(page:int,status:enum) -> {id,customer,total,status}[]`.
- For extraction-heavy tasks ("find the 3 most expensive pending orders") this collapses dozens of paginate-and-read steps into one call. Measure it separately.
- Respect robots/ToS: only on your Proving Grounds and benchmark sites by default; behind a flag.

### 4.5 `sable-skills` — compile once, replay forever

- After a **verified success**, convert the trajectory into a skill:
  - identify parameters (values that came from the task text → `{{order_id}}`);
  - each step stores a **locator bundle**: stable ID, role+name, text, relative landmark path, CSS fallback, last-known bbox;
  - store pre/post-conditions from the guards.
- **Retrieval:** embed task text (Azure OpenAI embeddings or a local `fastembed` model in Rust) → pgvector top-k filtered by origin → planner sees skill signatures, can call `run_skill`.
- **Self-healing replay:** if a locator fails, try the bundle in order; if all fail, hand back to the LLM for *just that step* with a small IR, then patch the skill (versioned).
- **Metric:** cost/latency of the 2nd–Nth run of a task family vs the 1st. Headline example: "first run 9 LLM calls, repeat runs 0–1".

### 4.6 `sable-planner` — the LLM side

**Where it lives:** Rust (`reqwest` against the Messages API) for the single-binary story, *or* Python with the official `anthropic` SDK calling Sable via the PyO3 bindings. Recommendation: **Python planner first** (faster to iterate, official SDK, easier to compare with browser-use which is Python), Rust core underneath. Port later only if it's the bottleneck (it won't be — the model is).

**Context manager (designed for prompt caching):**
- Order: `tools` (frozen, sorted) → `system` (frozen, no timestamps) → `messages` (append-only).
- `cache_control` breakpoint on the **latest tool result** each turn (Asana's key move), plus one on the system prompt. Verify with `usage.cache_read_input_tokens`; alert if a turn's cache read is 0 (silent invalidator).
- Observations are diffs (small), so history grows slowly; when it gets big, **prune in batches** (e.g. replace the N oldest full-IR observations with one-line summaries every K turns, not every turn) so most turns keep a warm prefix.
- Per-turn guidance goes into **mid-conversation system messages** instead of editing the top-level `system`, which keeps the cached prefix intact.
- Evaluate the beta **message threads** feature (API keeps the conversation server-side so each request only sends new messages → smaller requests, lower time-to-first-token). Note it can't be combined with compaction or most context editing, so pick per experiment.
- Track `task_budget` (beta) so the model paces itself under a token ceiling.

**Model router:**
- Default executor `claude-sonnet-5-5`, `effort: "low"` for routine steps.
- Routine/predictable steps (form filling with known values, pagination, extraction into a schema) → `claude-haiku-5-5`.
- Escalate to `claude-opus-5-5` on: 2 consecutive guard failures, verifier disagreement, or a planner self-reported low confidence.
- **Important caveat to measure, not assume:** prompt caches are model-scoped, so switching models mid-task loses the cached prefix. Compare (a) cascade vs (b) a single model with adjusted `effort`. Report cost per *completed* task, not per call. This trade-off analysis is exactly the kind of insight that impresses reviewers.

**Tools exposed to the model:** `act(program)`, `observe(scope?)`, `look(region)`, `expand(id)`, `extract(schema)`, `api.*` (discovered), `run_skill`, `done(answer, evidence_ids)`. Use `strict: true` tool schemas. Note: on the current models, forced `tool_choice` is rejected — use `auto` + clear instructions.

**Verifier (cheap, mostly local):** task checker hooks when available; otherwise the guard results + a Haiku call that sees only the final IR + `done` evidence. Don't pay for a big-model reflection call every step (that's the 75–94% latency bucket).

**Baseline mode:** the same planner can run in "screenshot-only" mode using Anthropic's computer-use tool (`computer_toolset_20260801` on current models) so you compare against vision-first *with your own harness too*.

### 4.7 `sable-fleet` — browsers at scale

- `chrome-headless-shell` (smaller, faster cold start than full Chrome) in a distroless-ish container; flags: `--disable-gpu --no-first-run --disable-background-networking --disable-extensions --mute-audio --disable-dev-shm-usage` (+ `--remote-debugging-pipe` if you go pipe transport).
- **Warm pool:** N browsers per pod, each hosting up to M contexts; leases tracked in Redis (`SET lease:{ctx} … PX`); reaper for leaked contexts; recycle a browser after K contexts or RSS > threshold.
- **Autoscale** on a custom metric `sable_pending_leases` with KEDA.
- **Metrics:** context acquire ms p50/p99 (**target**: low tens of ms warm), sessions per vCPU, RSS per session, browser crash rate.
- Compare to cold-launch Playwright/Puppeteer numbers in the same container → a clean, honest chart.

---

## 5. Proving Grounds — the test site you control

Public live websites change daily, which makes your numbers irreproducible. Build a **suite of realistic, deterministic web apps** with ground-truth checkers, then *also* report public benchmarks.

**Apps (Next.js 15 App Router, Tailwind, Postgres via Drizzle; each seeded from a fixed RNG seed):**
1. **ShopLite:** e-commerce (search, filters, variants, cart, coupons, checkout with *test* payment form, order history).
2. **OpsDesk:** admin panel (paginated tables, bulk actions, modals, role permissions, CSV export) — the classic Reflex-style task.
3. **Mailroom:** web email client (threads, labels, compose, attachments, search).
4. **Calendly-ish booking:** date pickers, timezones, availability grids (hard widget territory).
5. **FormForge:** long multi-step forms, conditional fields, validation errors, file upload.
6. **Wikidocs:** long-content reading/extraction (tests IR truncation & `expand`).

**Built-in difficulty knobs** (query param / cookie, so the same task can run at several levels):
- `?chaos=layout` → randomized class names, shuffled DOM order with same visual layout (tests that you don't rely on CSS selectors);
- `?chaos=latency` → injected 50–2000 ms API jitter (tests readiness detection);
- `?chaos=shadow` → widgets in shadow DOM / cross-origin iframes;
- `?chaos=canvas` → a chart that's only drawn on canvas (forces vision fallback);
- `?chaos=popups` → cookie banners, newsletter modals, toasts;
- `?chaos=redesign` → v2 UI to test skill self-healing.

**Tasks:** ~150 tasks as YAML: `{id, app, seed, chaos[], instruction, max_steps, human_optimal_steps, checker}`. Checkers query the app's DB/API for the final state (e.g. "order #1042 has status=Refunded and refund amount=$84.10") or validate the answer string. `human_optimal_steps` is recorded by you doing the task once with a recorder → gives a WES-style efficiency score like OSWorld-Human.

**Hosting:** Azure Container Apps (apps + API) + Azure Database for PostgreSQL; a `/__reset?seed=` endpoint (dev-only, token-protected) to reset state between runs. Also runnable fully via `docker compose up` so anyone can reproduce your numbers.

---

## 6. Benchmark harness & metrics (`sable-bench`)

**Arms (same model + same tasks + same step budget for all):**
1. `browser-use` (latest release) with Claude Sonnet 5.5
2. `Stagehand` (Browserbase's open-source SDK) with Claude Sonnet 5.5
3. Reference vision loop: screenshots + `computer_toolset_20260801`
4. Sable full
5. Sable ablations: −diffs, −action VM batching, −cache manager, −skills, −API discovery, −router, −smart waits

**Per-run metrics (written to Parquet + Postgres):**
- success (checker), partial credit
- input tokens (uncached / cache-write / cache-read), output tokens, **$ per task** and **$ per successful task**
- wall-clock total, time-to-first-action, LLM time vs browser time vs waiting time (from spans)
- LLM calls per task, steps, **steps ÷ human-optimal**, WES-style efficiency score
- observation tokens per step p50/p95, vision fallbacks per task
- retries / guard failures / escalations
- browser: context acquire ms, RSS, CPU-seconds

**Statistics:** ≥3 runs per task per arm (agents are noisy); report mean ± 95% bootstrap CI; paired comparisons per task (Wilcoxon signed-rank) — reviewers notice this rigor.

**Public benchmarks:** WebArena (self-host its Docker sites: shopping, admin, GitLab, Reddit, map) on a 100–200 task subset; WebVoyager or Online-Mind2Web subset for live sites (report separately, flag as noisy). Optional stretch: OSWorld Chrome-only tasks.

**Cost guardrails:** hard per-run token cap, per-suite $ budget, and run Haiku-only smoke suites in CI; full suites nightly/weekly.

**Headline table you're aiming for (fill with real numbers):**

| Arm | Success | $/success | Input tok/task | Cache-read % | Wall-clock p50 | LLM calls | Steps ÷ optimal |
|---|---|---|---|---|---|---|---|
| browser-use | | | | | | | |
| Stagehand | | | | | | | |
| Vision loop | | | | | | | |
| **Sable** | | | | | | | |

Reasonable **targets** to aim for (not promises): ≥10× fewer input tokens than the vision loop, ≥3× lower median wall-clock than browser-use, success equal or better, repeat-task cost near zero via skills.

---

## 7. Azure architecture (meaningful, not decorative)

| Need | Azure service | Notes |
|---|---|---|
| Model access | **Claude on Microsoft Foundry** (same per-token prices as Anthropic's API; billed through Microsoft Marketplace) | Python planner uses the official SDK's `AnthropicFoundry` client; keep an Anthropic-API path too. Opus 5.5 fast mode exists as a separate `-fast` deployment on Foundry — an interesting latency experiment |
| Browser fleet | **AKS** (user node pool, D-series), **KEDA** autoscaling on `sable_pending_leases`; optional pod sandboxing (Kata) node pool for hard isolation | Shows real infra skills |
| Cheap demo hosting | **Azure Container Apps** for `sable-server`, Proving Grounds, dashboard | Scale-to-zero keeps your bill tiny |
| State | **Azure Database for PostgreSQL Flexible Server** + `pgvector` | runs, metrics, skills |
| Leases / queues | **Azure Managed Redis** | context leases, rate limits |
| Artifacts | **Blob Storage** (cool tier after 7 days via lifecycle rule) | rrweb recordings, traces, crops |
| Registry | **ACR** | images built by GitHub Actions with OIDC (no secrets) |
| Secrets | **Key Vault** + workload identity | API keys never in env files |
| Observability | **Azure Monitor / Application Insights** via OTel Collector; Managed Grafana dashboards | flame graphs of agent runs |
| IaC | **Bicep** modules in `infra/bicep/` | `azd up` for one-command deploy is a nice touch |

Budget tip: use the Azure for Students credit; scale AKS to 0 user nodes when idle, use Container Apps for everything always-on.

---

## 8. Public API sketch

```proto
service Sable {
  rpc CreateSession(CreateSessionReq) returns (Session);          // leases a context
  rpc Navigate(NavigateReq) returns (Observation);
  rpc Observe(ObserveReq) returns (Observation);                   // full | diff | scoped
  rpc Act(ActReq) returns (ActResult);                             // program of ops
  rpc Look(LookReq) returns (Image);                               // dirty-region crop with marks
  rpc StreamEvents(SessionRef) returns (stream Event);             // nav, dialogs, downloads
  rpc RunTask(TaskReq) returns (stream TaskEvent);                 // full agent loop
  rpc CloseSession(SessionRef) returns (Usage);
}
```

Python:
```python
from sable import Sable
s = Sable(endpoint="…")
result = s.run_task("Refund order #1042 in full", start_url="https://opsdesk…", budget_usd=0.05)
print(result.success, result.usage.cost_usd, result.timings.wall_ms)
```

MCP: `sable-mcp` exposes `observe / act / look / extract / run_skill` so Claude Code or any MCP client can drive Sable directly.

---

## 9. Build order (≈12 weeks, part-time friendly)

**Phase 1 — Foundations (weeks 1–3)**
- W1: Cargo workspace, CDP codegen (`build.rs`), WS client, session mux; launch headless shell; navigate + screenshot; criterion bench for round-trip latency.
- W2: DOMSnapshot + AX join; visibility/occlusion pass; first Page IR renderer; golden-file tests on 30 saved pages (`insta` snapshot tests).
- W3: Proving Grounds v0 (OpsDesk + ShopLite, 40 tasks, checkers, seed reset). docker-compose.

**Phase 2 — Agent loop + baselines (weeks 4–5)**
- W4: Python planner (official `anthropic` SDK), single-op tools, prompt caching done right, cost meter. Run baseline arms (browser-use, Stagehand, vision loop) → **first honest results table**, even if Sable loses.
- W5: Action VM with guards + actionability + quiescence waits. Re-measure.

**Phase 3 — The efficiency stack (weeks 6–8)**
- W6: Delta observations, focus windows, IR format bake-off with `count_tokens`.
- W7: Model router + escalation; cascade vs single-model-low-effort experiment.
- W8: Vision fallback with dirty-region crops + set-of-marks; chaos modes.

**Phase 4 — Compounding wins (weeks 9–10)**
- W9: Skill compiler + pgvector retrieval + self-healing replay; `?chaos=redesign` tests.
- W10: Network tap + API discovery (read-only tools).

**Phase 5 — Scale, ship, show (weeks 11–12)**
- W11: Fleet warm pool on AKS + KEDA, Bicep, OTel → App Insights; load test (k6 or Rust `goose`) for sessions/node.
- W12: WebArena subset run, ablation table, dashboard with side-by-side replays, README + 2-minute demo video + blog post ("Where browser agents waste tokens, and how we cut it by X×").

Cut list if you're short on time (in order): API discovery → fleet on AKS (keep Container Apps) → Node bindings → own CDP codegen (use `chromiumoxide`).

---

## 10. Testing strategy

- **Unit:** IR pruning rules, ID hashing stability, diff correctness (property tests with `proptest`: `apply(diff(a,b), a) == b`).
- **Golden pages:** saved MHTML/HTML snapshots of real sites → `insta` snapshots of the IR; review diffs in PRs.
- **Integration:** Proving Grounds in Docker inside CI; 20-task smoke suite with Haiku on every PR, failing if success drops or tokens/task rise > 10%.
- **Perf:** criterion benches for observe/diff/act latency with regression thresholds.
- **Fuzz:** `cargo fuzz` on the CDP message parser and IR renderer.
- **Chaos:** run the suite under every `?chaos=` mode nightly.

---

## 11. Risks and how to handle them

| Risk | Mitigation |
|---|---|
| Baselines look unfairly bad | Use each baseline's recommended config, same model/step limits, publish configs + raw logs; invite PRs |
| IR loses information the model needed | Oracle solvability check; `expand(id)` and `look(region)` escape hatches; track "fallback rate" |
| Stable IDs drift across renders | Multi-signal locator bundles; measure ID stability; fall back to role+name matching |
| Cache invalidated silently | Assert `cache_read_input_tokens > 0` after turn 2; log the first differing byte of the prefix in debug mode |
| API costs during development | Haiku 5.5 for dev loops, small smoke suites, hard budgets, replay recorded LLM responses in tests |
| Scope creep | The cut list in §9; ship Phase 1–3 even if 4–5 slip — that alone is a strong project |
| Site ToS / safety | Only benchmark sites you host or that permit automation; destructive-op gate; no CAPTCHA solving |

---

## 12. What goes on the resume (fill in real numbers at the end)

- **Sable — high-efficiency browser runtime for AI agents (Rust, CDP, Claude, Azure AKS).** Built a Rust runtime that compiles live web pages into a compact, diffable semantic representation and executes guarded multi-step action programs, cutting input tokens **__×** and median task latency **__×** vs. browser-use/Stagehand at equal or higher success on a 150-task benchmark and a WebArena subset.
- Designed a cache-aware context manager and model router (Haiku→Sonnet→Opus) reaching **__%** prompt-cache read rate and **$__** per successful task; trajectory-to-skill compiler made repeat tasks **__×** cheaper.
- Deployed a warm Chromium fleet on Azure (AKS + KEDA, Postgres/pgvector, Blob, App Insights via OpenTelemetry) serving **__** concurrent sessions/node with **__ ms** p99 session acquire.

The README should lead with: the results table, one flame-graph screenshot, one side-by-side replay GIF (Sable vs. baseline with live token counters), and a one-command reproduction (`docker compose up && sable-bench run --suite smoke`).

---

## 13. First concrete steps (this week)

1. `cargo new --lib` workspace with `sable-cdp`, `sable-observe`; download `browser_protocol.json` + `js_protocol.json` from the ChromeDevTools devtools-protocol repo into `crates/sable-cdp/protocol/`.
2. Get `chrome-headless-shell` via `npx @puppeteer/browsers install chrome-headless-shell@stable`.
3. Write the WS client + `Page.navigate` + `DOMSnapshot.captureSnapshot`; print node counts and timing for 10 sites.
4. Scaffold `proving-grounds/` with OpsDesk (orders table + refund modal) and 10 tasks with checkers.
5. Measure the baseline (browser-use on those 10 tasks) **before** optimizing anything — that's your "before" picture.

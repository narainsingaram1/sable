# Sable

A Rust browser runtime that makes AI agents cheaper, faster and more accurate on the web. See [PLAN.md](PLAN.md) for the full architecture and roadmap.

**Status: week 1 — typed CDP client.**

## What's here

| Crate | What it does |
|---|---|
| [`sable-cdp-gen`](crates/sable-cdp-gen) | Generates typed Rust bindings from Chrome's own protocol description: structs, enums that tolerate unknown values, `Command`/`Event` traits, and cycle-aware boxing. Compiles all 59 domains; Sable builds 20 by default. |
| [`sable-cdp`](crates/sable-cdp) | Async CDP client: one WebSocket with many flattened sessions, a lock-free table of pending replies, per-session event routing, and responses decoded once (borrowed `RawValue` envelope → typed result). Browser launcher, isolated per-page browser contexts, navigate / evaluate / screenshot, and pipelined page capture (DOMSnapshot ‖ AX tree ‖ layout metrics). |

## Run it

```bash
cargo test                                             # unit + real-Chrome integration tests
cargo run --release -p sable-cdp --example probe       # capture cost on 10 real sites
cargo bench -p sable-cdp                               # latency micro-benchmarks
scripts/update-protocol.sh                             # re-dump protocol.json from your Chrome
```

Uses `$SABLE_CHROME`, or finds Chrome / Chromium / chrome-headless-shell on its own.

## First measurements

Chrome 158, headless, Apple Silicon laptop, release build. These are single runs, so treat them as rough.

| Benchmark (criterion) | Median |
|---|---|
| `Browser.getVersion` round trip | 49.6 µs |
| `Runtime.evaluate("1+1")` round trip | 82.8 µs |
| Capture of a 1,000-item page, pipelined | 86.2 ms |
| Capture of a 1,000-item page, sequential | 91.0 ms |
| New isolated page (context + target + attach + enable) | 89.4 ms |

Probe on real sites (median over 10): pipelined capture 23.5 ms vs 32.1 ms sequential (1.37×).

The raw payload is the problem Sable exists to solve. A single Wikipedia article snapshot is **11.8 MB** of JSON (20.6k DOM nodes, 24k accessibility nodes). Week 2's observation compiler turns that into a compact page outline with stable IDs.

## Next (week 2)

Observation compiler: join DOMSnapshot and AX tree, prune invisible and occluded nodes, assign stable IDs, render a token-efficient Page IR, and add golden tests.

"""Benchmark harness: run tasks from Proving Grounds, grade, and report.

    sable-bench run --arm sable --model claude-opus-5-5 --tasks all --out results/sable.jsonl
    sable-bench run --arm vision --model claude-opus-5-5 --tasks all --out results/vision.jsonl
    sable-bench report results/*.jsonl

Requires sable-server (default http://127.0.0.1:7400) and Proving Grounds
(default http://localhost:3100) to be running.
"""

from __future__ import annotations

import argparse
import json
import os
import statistics
import sys
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

import httpx

from .agent import SableAgent
from .client import SableClient
from .llm import LLM, AnthropicLLM
from .skills import SkillStore, run_with_skills
from .vision import FUNCTION_TOOLS, VisionAgent

DEFAULT_MODEL = {"anthropic": "claude-opus-5-5"}


def make_llm(args: argparse.Namespace) -> LLM:
    if args.provider == "openrouter":
        from .openrouter import OpenRouterLLM

        return OpenRouterLLM(rpm=args.rpm)
    return AnthropicLLM()


def fetch_tasks(pg: str) -> list[dict]:
    return httpx.get(f"{pg}/pg/tasks", timeout=30).json()["tasks"]


def grade(pg: str, task_id: str, run: str, answer: str) -> dict:
    return httpx.get(f"{pg}/pg/check", params={"task": task_id, "run": run, "answer": answer}, timeout=30).json()


def run_one(task: dict, args: argparse.Namespace, llm: LLM, repeat: int) -> dict:
    sable = SableClient(args.sable)
    run_id = f"{args.arm}-{task['id']}-{repeat}-{uuid.uuid4().hex[:8]}"
    sid = sable.create_session()
    try:
        obs = sable.navigate(sid, f"{args.pg}/pg/reset?task={task['id']}&run={run_id}")
        if args.arm == "vision":
            tools = FUNCTION_TOOLS if args.provider == "openrouter" else None
            agent = VisionAgent(llm, sable, model=args.model, effort=args.effort, max_steps=args.max_steps, max_cost=args.max_cost, tools=tools)
        else:
            agent = SableAgent(llm, sable, model=args.model, effort=args.effort, max_steps=args.max_steps, max_cost=args.max_cost, escalate_to=args.escalate_to)
        store = SkillStore(args.skills) if args.skills and args.arm == "sable" else None
        if store:
            res = run_with_skills(agent, sable, sid, task["instruction"], obs["text"], store)
        else:
            res = agent.run(sid, task["instruction"], obs["text"])
        g = grade(args.pg, task["id"], run_id, res.answer)
        if store:
            if res.skill == "replayed":
                store.record(task["instruction"], bool(g.get("pass")))
            if g.get("pass") and res.skill != "replayed":
                store.learn(task["instruction"], res.programs, task["id"])
    finally:
        sable.close(sid)
    rec = {
        "arm": args.arm,
        "provider": args.provider,
        "model": args.model,
        "effort": args.effort,
        "task": task["id"],
        "app": task["app"],
        "chaos": task["chaos"],
        "optimal_steps": task["optimalSteps"],
        "repeat": repeat,
        "run": run_id,
        "pass": bool(g.get("pass")),
        "check_detail": g.get("detail"),
        **res.metrics(),
        "transcript": res.transcript if args.transcripts else None,
        "ts": time.time(),
    }
    return rec


def cmd_run(args: argparse.Namespace) -> None:
    tasks = fetch_tasks(args.pg)
    if args.tasks != "all":
        want = set(args.tasks.split(","))
        tasks = [t for t in tasks if t["id"] in want or t["app"] in want]
    if not tasks:
        sys.exit("no matching tasks")
    if not args.model:
        args.model = DEFAULT_MODEL.get(args.provider)
        if not args.model:
            sys.exit("--model is required with --provider openrouter (see `sable-bench models`)")
    llm = make_llm(args)
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    lock = threading.Lock()
    jobs = [(t, r) for r in range(args.repeats) for t in tasks]
    # With skills, finish each repeat before the next so later repeats can
    # reuse what earlier ones learned.
    waves = [[j for j in jobs if j[1] == r] for r in range(args.repeats)] if args.skills else [jobs]
    print(f"{len(jobs)} runs ({len(tasks)} tasks × {args.repeats}) arm={args.arm} provider={args.provider} model={args.model}")
    spent = 0.0
    stop = False
    with ThreadPoolExecutor(max_workers=args.parallel) as pool, out.open("a") as f:
        for wave in waves:
            if stop:
                break
            futs = {pool.submit(run_one, t, args, llm, r): (t, r) for t, r in wave}
            for fut in as_completed(futs):
                t, r = futs[fut]
                try:
                    rec = fut.result()
                except Exception as e:  # infrastructure failure, not a model failure
                    rec = {"arm": args.arm, "model": args.model, "task": t["id"], "repeat": r, "pass": False, "error": f"harness: {e}", "cost_usd": 0.0}
                with lock:
                    spent += rec.get("cost_usd", 0.0)
                    f.write(json.dumps(rec) + "\n")
                    f.flush()
                mark = "PASS" if rec["pass"] else "FAIL"
                skill = f" skill={rec['skill']}" if rec.get("skill", "none") != "none" else ""
                print(f"{mark} {rec['task']:<30} ${rec.get('cost_usd', 0):.4f} {rec.get('wall_s', 0):6.1f}s calls={rec.get('llm_calls', '-')}{skill} {rec.get('error') or ''}", flush=True)
                if spent > args.budget:
                    print(f"budget ${args.budget} reached; stopping", flush=True)
                    pool.shutdown(cancel_futures=True)
                    stop = True
                    break
    print(f"spent ${spent:.4f}; results in {out}")


def pct(xs: list[float], q: float) -> float:
    if not xs:
        return float("nan")
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(q * len(xs)))]


def summarize(records: list[dict]) -> list[dict]:
    groups: dict[tuple, list[dict]] = {}
    for r in records:
        arm = r["arm"] + ("+skill" if r.get("skill") == "replayed" else "")
        groups.setdefault((arm, r.get("model"), r.get("effort")), []).append(r)
    rows = []
    for (arm, model, effort), rs in sorted(groups.items(), key=lambda kv: tuple(str(x) for x in kv[0])):
        ok = [r for r in rs if r["pass"]]
        cost = sum(r.get("cost_usd", 0) for r in rs)
        mean = lambda k: statistics.fmean([r.get(k) or 0 for r in rs])  # noqa: E731
        ratio = [r["ops"] / r["optimal_steps"] for r in rs if r.get("optimal_steps") and r.get("ops") is not None]
        rows.append({
            "arm": arm,
            "model": model,
            "effort": effort,
            "runs": len(rs),
            "success": len(ok) / len(rs),
            "cost_per_task": cost / len(rs),
            "cost_per_success": cost / len(ok) if ok else float("nan"),
            "input_tokens": mean("total_input_tokens"),
            "cache_hit": mean("cache_hit_rate"),
            "output_tokens": mean("output_tokens"),
            "llm_calls": mean("llm_calls"),
            "ops_over_optimal": statistics.fmean(ratio) if ratio else float("nan"),
            "wall_p50": pct([r.get("wall_s", 0) for r in rs], 0.5),
            "wall_p90": pct([r.get("wall_s", 0) for r in rs], 0.9),
            "llm_share": mean("llm_s") / max(mean("wall_s"), 1e-9),
            "obs_tokens": mean("obs_tokens_mean"),
        })
    return rows


def cmd_report(args: argparse.Namespace) -> None:
    records = [json.loads(l) for p in args.files for l in Path(p).read_text().splitlines() if l.strip()]
    rows = summarize(records)
    print("| arm | model | runs | success | $/task | $/success | input tok/task | cache hit | LLM calls | ops ÷ optimal | wall p50 | wall p90 | obs tok/step |")
    print("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
    for r in rows:
        print(
            f"| {r['arm']} | {r['model']} ({r['effort']}) | {r['runs']} | {r['success']:.0%} | ${r['cost_per_task']:.4f} | ${r['cost_per_success']:.4f} | "
            f"{r['input_tokens']:,.0f} | {r['cache_hit']:.0%} | {r['llm_calls']:.1f} | {r['ops_over_optimal']:.2f} | {r['wall_p50']:.1f}s | {r['wall_p90']:.1f}s | {r['obs_tokens']:,.0f} |"
        )
    failures = [r for r in records if not r["pass"]]
    if failures and args.failures:
        print("\nFailures:")
        for r in failures:
            print(f"- {r['arm']} {r['task']}: {r.get('error') or r.get('check_detail')}")


def cmd_models(args: argparse.Namespace) -> None:
    from .openrouter import list_models

    ms = list_models(free_only=not args.paid, tools=True, vision=args.vision)
    for m in ms:
        print(f"{m['id']:<60} ctx={m['context'] or '?':<8} {'vision' if m['vision'] else ''}")
    print(f"\n{len(ms)} models ({'any price' if args.paid else 'free'}, tool calling{', image input' if args.vision else ''})")


def main(argv: list[str] | None = None) -> None:
    p = argparse.ArgumentParser(prog="sable-bench")
    sub = p.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--arm", choices=["sable", "vision"], default="sable")
    r.add_argument("--provider", choices=["anthropic", "openrouter"], default="anthropic")
    r.add_argument("--model", default=None, help="default: claude-opus-5-5 for anthropic; required for openrouter")
    r.add_argument("--rpm", type=float, default=15, help="client-side requests/minute cap (openrouter)")
    r.add_argument("--effort", default="low", choices=["low", "medium", "high", "xhigh", "max"])
    r.add_argument("--escalate-to", default=None, help="stronger model to switch to after repeated failures")
    r.add_argument("--tasks", default="all", help="'all', an app (ops/shop), or comma-separated task ids")
    r.add_argument("--repeats", type=int, default=1)
    r.add_argument("--parallel", type=int, default=4)
    r.add_argument("--max-steps", type=int, default=30)
    r.add_argument("--max-cost", type=float, default=1.0, help="per-task USD cap")
    r.add_argument("--budget", type=float, default=10.0, help="whole-run USD cap")
    r.add_argument("--pg", default=os.environ.get("PG_URL", "http://localhost:3100"))
    r.add_argument("--sable", default=os.environ.get("SABLE_URL", "http://127.0.0.1:7400"))
    r.add_argument("--out", default=os.environ.get("BENCH_OUT", "results/run.jsonl"))
    r.add_argument("--transcripts", action="store_true")
    r.add_argument("--skills", default=None, help="directory to learn/replay skills (sable arm)")
    r.set_defaults(fn=cmd_run)
    rep = sub.add_parser("report")
    rep.add_argument("files", nargs="+")
    rep.add_argument("--failures", action="store_true")
    rep.set_defaults(fn=cmd_report)
    m = sub.add_parser("models", help="list OpenRouter models that support tool calling")
    m.add_argument("--vision", action="store_true", help="only models that accept images (needed for --arm vision)")
    m.add_argument("--paid", action="store_true", help="include paid models")
    m.set_defaults(fn=cmd_models)
    args = p.parse_args(argv)
    args.fn(args)


if __name__ == "__main__":
    main()

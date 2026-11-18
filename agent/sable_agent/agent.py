"""The Sable agent loop: compact text observations + batched action programs."""

from __future__ import annotations

import json
import time
from dataclasses import dataclass, field
from typing import Any

from .client import SableClient, SableError
from .llm import LLM, request
from .pricing import Usage
from .prompts import SYSTEM, TOOLS


@dataclass
class RunResult:
    answer: str = ""
    claimed_success: bool = False
    finished: bool = False
    error: str | None = None
    steps: int = 0  # LLM calls
    ops: int = 0  # browser operations executed
    failed_programs: int = 0
    usage: Usage = field(default_factory=Usage)
    wall_s: float = 0.0
    llm_s: float = 0.0
    browser_s: float = 0.0
    obs_tokens: list[int] = field(default_factory=list)
    transcript: list[dict] = field(default_factory=list)
    #: Executed act programs ({ops, targets, completed}), for skill learning.
    programs: list[dict] = field(default_factory=list)
    #: "none" | "replayed" | "replay_failed"
    skill: str = "none"

    def metrics(self) -> dict:
        u = self.usage
        return {
            "finished": self.finished,
            "claimed_success": self.claimed_success,
            "answer": self.answer,
            "error": self.error,
            "llm_calls": self.steps,
            "ops": self.ops,
            "failed_programs": self.failed_programs,
            "input_tokens": u.input,
            "cache_read_tokens": u.cache_read,
            "cache_write_tokens": u.cache_write,
            "output_tokens": u.output,
            "total_input_tokens": u.total_input,
            "cache_hit_rate": round(u.cache_hit_rate, 4),
            "cost_usd": round(u.cost, 6),
            "models": u.by_model,
            "unpriced_calls": u.unpriced_calls,
            "wall_s": round(self.wall_s, 3),
            "llm_s": round(self.llm_s, 3),
            "browser_s": round(self.browser_s, 3),
            "obs_tokens_mean": round(sum(self.obs_tokens) / len(self.obs_tokens), 1) if self.obs_tokens else 0,
            "skill": self.skill,
        }


def _blocks(content: Any) -> list[Any]:
    return list(content or [])


def _tool_result(tool_use_id: str, content: Any, is_error: bool = False) -> dict:
    r: dict[str, Any] = {"type": "tool_result", "tool_use_id": tool_use_id, "content": content}
    if is_error:
        r["is_error"] = True
    return r


class SableAgent:
    """Drives one browser session with an LLM until `done` or a budget runs out.

    `escalate_to`: if set, switch to this (stronger) model after
    `escalate_after` consecutive failed programs. Note that prompt caches are
    per model, so escalation re-reads the history at full price once.
    """

    def __init__(
        self,
        llm: LLM,
        sable: SableClient,
        model: str = "claude-opus-5-5",
        effort: str = "low",
        max_steps: int = 25,
        max_cost: float = 1.0,
        escalate_to: str | None = None,
        escalate_after: int = 2,
    ):
        self.llm, self.sable = llm, sable
        self.model, self.effort = model, effort
        self.max_steps, self.max_cost = max_steps, max_cost
        self.escalate_to, self.escalate_after = escalate_to, escalate_after

    def run(self, sid: str, instruction: str, first_observation: str, note: str | None = None, res: RunResult | None = None) -> RunResult:
        res = res or RunResult()
        t_start = time.perf_counter() - res.wall_s
        model = self.model
        consecutive_failures = 0
        preface = f"\n\n{note}" if note else ""
        messages: list[dict] = [
            {"role": "user", "content": f"Task: {instruction}{preface}\n\nCurrent page:\n{first_observation}"}
        ]
        res.obs_tokens.append(len(first_observation) // 4)
        try:
            while res.steps < self.max_steps and res.usage.cost < self.max_cost:
                t = time.perf_counter()
                resp = self.llm.create(**request(model, self.effort, SYSTEM, TOOLS, messages))
                res.llm_s += time.perf_counter() - t
                res.steps += 1
                res.usage.add(model, resp.usage)
                messages.append({"role": "assistant", "content": resp.content})
                res.transcript.append({"model": model, "stop": resp.stop_reason, "content": _summarize(resp.content)})

                if resp.stop_reason == "refusal":
                    res.error = "model refused"
                    break
                calls = [b for b in _blocks(resp.content) if getattr(b, "type", None) == "tool_use"]
                if not calls:
                    if resp.stop_reason == "max_tokens":
                        res.error = "hit max_tokens"
                        break
                    # The model answered in text without calling done; accept it.
                    text = " ".join(getattr(b, "text", "") for b in _blocks(resp.content) if getattr(b, "type", None) == "text")
                    res.answer, res.finished = text.strip(), True
                    break

                results: list[dict] = []
                finished = False
                for call in calls:
                    name, args = call.name, dict(call.input or {})
                    if name == "done":
                        res.answer = str(args.get("answer", ""))
                        res.claimed_success = bool(args.get("success", False))
                        res.finished = finished = True
                        results.append(_tool_result(call.id, "ok"))
                        continue
                    tb = time.perf_counter()
                    try:
                        content, failed = self._tool(sid, name, args, res)
                    except SableError as e:
                        content, failed = f"error: {e}", True
                    res.browser_s += time.perf_counter() - tb
                    if name == "act":
                        consecutive_failures = consecutive_failures + 1 if failed else 0
                    results.append(_tool_result(call.id, content, is_error=failed and name != "act"))
                messages.append({"role": "user", "content": results})
                if finished:
                    break
                if self.escalate_to and model != self.escalate_to and consecutive_failures >= self.escalate_after:
                    model = self.escalate_to
            else:
                res.error = res.error or ("step budget exhausted" if res.steps >= self.max_steps else "cost budget exhausted")
        except Exception as e:  # surface API / network errors in the run record
            res.error = f"{type(e).__name__}: {e}"
        res.wall_s = time.perf_counter() - t_start
        return res

    def _tool(self, sid: str, name: str, args: dict, res: RunResult) -> tuple[Any, bool]:
        if name == "act":
            ops = args.get("ops") or []
            if not isinstance(ops, list) or not ops:
                return "error: ops must be a non-empty list", True
            r = self.sable.act(sid, ops)
            res.programs.append({"ops": ops, "targets": r.get("targets", {}), "completed": r["report"]["completed"]})
            res.ops += r["report"]["completed"]
            failed = r["report"]["failure"] is not None
            res.failed_programs += failed
            obs = r["observation"]
            res.obs_tokens.append(obs["tokens_est"])
            return f"{r['summary']}\n\n{obs['text']}", failed
        if name == "observe":
            mode = "page" if args.get("scope") == "page" else "full"
            obs = self.sable.observe(sid, mode)
            res.obs_tokens.append(obs["tokens_est"])
            return obs["text"], False
        if name == "look":
            img = self.sable.look(sid, str(args.get("id", "")))
            return [
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": img["png_base64"]}},
                {"type": "text", "text": f"Crop around {args.get('id')}"},
            ], False
        return f"error: unknown tool {name}", True


def _summarize(content: Any) -> list:
    out = []
    for b in _blocks(content):
        t = getattr(b, "type", None)
        if t == "text":
            out.append({"text": b.text[:500]})
        elif t == "tool_use":
            out.append({"tool": b.name, "input": json.loads(json.dumps(b.input, default=str))})
    return out

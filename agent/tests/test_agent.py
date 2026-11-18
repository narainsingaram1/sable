"""Agent loop tests with a scripted stand-in model (no API calls, no cost)."""

from __future__ import annotations

import copy
import re
from types import SimpleNamespace as NS

import httpx
import pytest

from sable_agent.agent import SableAgent
from sable_agent.client import SableClient
from sable_agent.llm import request
from sable_agent.pricing import Usage
from sable_agent.vision import VisionAgent, to_chord

PG, SABLE = "http://localhost:3100", "http://127.0.0.1:7400"


def servers_up() -> bool:
    try:
        return httpx.get(f"{SABLE}/healthz", timeout=2).status_code == 200 and httpx.get(f"{PG}/pg/tasks", timeout=5).status_code == 200
    except httpx.HTTPError:
        return False


needs_servers = pytest.mark.skipif(not servers_up(), reason="sable-server and Proving Grounds must be running")


def test_request_defaults():
    kw = request("claude-opus-5-5", "low", "sys", [], [])
    assert kw["cache_control"] == {"type": "ephemeral"}
    assert kw["output_config"] == {"effort": "low"}
    assert kw["fallbacks"] == "default" and kw["betas"] == ["server-side-fallback-2026-07-01"]
    kw = request("claude-haiku-5-5", "low", "sys", [], [])
    assert "fallbacks" not in kw and "betas" not in kw


def test_usage_cost():
    u = Usage()
    u.add("claude-opus-5-5", NS(input_tokens=1_000_000, output_tokens=0, cache_read_input_tokens=1_000_000, cache_creation_input_tokens=0))
    assert abs(u.cost - 4.20) < 1e-9
    assert u.cache_hit_rate == 0.5


def test_key_chords():
    assert to_chord("ctrl+s") == "Control+s"
    assert to_chord("Return") == "Enter"
    assert to_chord("shift+Tab") == "Shift+Tab"


class FakeLLM:
    """Plays a scripted policy and records every request."""

    def __init__(self, policy):
        self.policy, self.calls, self.n = policy, [], 0

    def create(self, **kw):
        # Snapshot: the agent keeps appending to the same list.
        self.calls.append({**kw, "messages": copy.deepcopy(kw["messages"])})
        self.n += 1
        blocks = self.policy(self.n, kw["messages"])
        content = [NS(type="tool_use", id=f"tu{self.n}_{i}", name=n, input=a) for i, (n, a) in enumerate(blocks)]
        return NS(content=content, stop_reason="tool_use", usage=NS(input_tokens=100, output_tokens=20, cache_read_input_tokens=900, cache_creation_input_tokens=50))


def last_text(messages) -> str:
    m = messages[-1]["content"]
    if isinstance(m, str):
        return m
    return "\n".join(r["content"] for r in m if isinstance(r.get("content"), str))


def find(text: str, name: str) -> str:
    m = re.search(r"\[([abfoc][0-9a-z]{4})[^\]]*\"" + re.escape(name) + r"\"", text)
    assert m, f"{name!r} not in:\n{text}"
    return m.group(1)


@needs_servers
def test_agent_solves_task_with_append_only_history():
    seen: dict[str, str] = {}

    def policy(n, messages):
        t = last_text(messages)
        if n == 1:
            return [("act", {"ops": [{"op": "click", "id": find(t, "Settings")}, {"op": "wait_for", "expect": {"text": "Timezone"}}]})]
        if n == 2:
            seen["obs2"] = t
            return [("act", {"ops": [
                {"op": "select", "id": find(t, "Timezone"), "value": "Europe/Berlin"},
                {"op": "click", "id": find(t, "Save settings")},
                {"op": "wait_for", "expect": {"text": "Settings saved"}},
            ]})]
        return [("done", {"answer": "Timezone set", "success": True})]

    sable = SableClient(SABLE)
    sid = sable.create_session()
    run = f"pytest-{id(policy)}"
    try:
        obs = sable.navigate(sid, f"{PG}/pg/reset?task=ops-settings-timezone&run={run}")
        llm = FakeLLM(policy)
        res = SableAgent(llm, sable).run(sid, "Set the workspace timezone to Europe/Berlin", obs["text"])
    finally:
        sable.close(sid)
    assert res.finished and res.error is None, res
    assert res.steps == 3 and res.ops == 5 and res.failed_programs == 0
    assert httpx.get(f"{PG}/pg/check", params={"task": "ops-settings-timezone", "run": run}).json()["pass"]
    # Prompt-cache precondition: system/tools identical, history append-only.
    for a, b in zip(llm.calls, llm.calls[1:]):
        assert a["system"] == b["system"] and a["tools"] == b["tools"]
        assert len(b["messages"]) > len(a["messages"])
        assert b["messages"][: len(a["messages"])] == a["messages"]
    assert res.usage.calls == 3 and res.usage.cache_hit_rate > 0.8


@needs_servers
def test_vision_protocol_echoes_toolset_name():
    def policy(n, messages):
        if n == 1:
            return [("screenshot", {}), ("left_click", {"coordinate": [5, 5]}), ("bogus_member", {}), ("type", {"text": "x"})]
        return [("done", {"answer": "ok", "success": True})]

    sable = SableClient(SABLE)
    sid = sable.create_session()
    try:
        sable.navigate(sid, f"{PG}/ops")
        llm = FakeLLM(policy)
        res = VisionAgent(llm, sable).run(sid, "look around")
    finally:
        sable.close(sid)
    results = llm.calls[1]["messages"][-1]["content"]
    assert all(r["toolset_name"] == "computer" for r in results)
    assert results[0]["content"][0]["type"] == "image"
    assert results[2].get("is_error") and results[3]["content"].startswith("Not executed")
    assert res.finished

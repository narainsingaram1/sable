"""OpenRouter adapter tests with a mocked HTTP transport (no key, no network)."""

from __future__ import annotations

import json
import re
from types import SimpleNamespace as NS

import httpx
import pytest

from sable_agent.agent import SableAgent
from sable_agent.client import SableClient
from sable_agent.llm import request
from sable_agent.openrouter import OpenRouterError, OpenRouterLLM, from_openai, to_openai_messages, to_openai_tools
from sable_agent.pricing import Usage
from sable_agent.prompts import SYSTEM, TOOLS
from sable_agent.vision import FUNCTION_TOOLS, TOOLS as CLAUDE_VISION_TOOLS

from .test_agent import PG, SABLE, needs_servers


def reply(tool_calls=None, content=None, finish="tool_calls", usage=None):
    return {
        "model": "x",
        "choices": [{"finish_reason": finish, "message": {"role": "assistant", "content": content, "tool_calls": tool_calls}}],
        "usage": usage or {"prompt_tokens": 1000, "completion_tokens": 50, "prompt_tokens_details": {"cached_tokens": 600}},
    }


def call(id_, name, args):
    return {"id": id_, "type": "function", "function": {"name": name, "arguments": json.dumps(args)}}


def test_message_translation_round_trip():
    assistant = [NS(type="text", text="Clicking."), NS(type="tool_use", id="c1", name="act", input={"ops": [{"op": "click", "id": "b1234"}]})]
    msgs = [
        {"role": "user", "content": "Task: x"},
        {"role": "assistant", "content": assistant},
        {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "c1", "content": "ok: 1/1 ops"},
            {"type": "tool_result", "tool_use_id": "c2", "toolset_name": "computer", "is_error": True, "content": "boom"},
            {"type": "tool_result", "tool_use_id": "c3", "content": [{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}}]},
        ]},
    ]
    out = to_openai_messages("sys", msgs)
    assert out[0] == {"role": "system", "content": "sys"}
    assert out[2]["tool_calls"][0]["function"] == {"name": "act", "arguments": json.dumps({"ops": [{"op": "click", "id": "b1234"}]})}
    assert out[2]["content"] == "Clicking."
    assert out[3] == {"role": "tool", "tool_call_id": "c1", "content": "ok: 1/1 ops"}
    assert out[4]["content"].startswith("ERROR: boom") and "toolset_name" not in out[4]
    assert out[5]["role"] == "tool" and "image" in out[5]["content"]
    assert out[6]["content"][1]["image_url"]["url"] == "data:image/png;base64,AAAA"


def test_tools_translate_and_reject_claude_only_toolsets():
    fns = to_openai_tools(TOOLS)
    assert [f["function"]["name"] for f in fns] == ["act", "observe", "look", "done"]
    assert fns[0]["function"]["parameters"]["required"] == ["ops"]
    assert len(to_openai_tools(FUNCTION_TOOLS)) == len(FUNCTION_TOOLS)
    with pytest.raises(OpenRouterError):
        to_openai_tools(CLAUDE_VISION_TOOLS)


def test_response_parsing():
    r = from_openai(reply([call("a", "act", {"ops": []}), {"id": "b", "function": {"name": "done", "arguments": "{bad json"}}]))
    assert r.stop_reason == "tool_use"
    assert [b.name for b in r.content] == ["act", "done"]
    assert r.content[1].input == {"_unparseable_arguments": "{bad json"}
    assert (r.usage.input_tokens, r.usage.cache_read_input_tokens, r.usage.output_tokens) == (400, 600, 50)
    assert from_openai(reply(content="hi", finish="length")).stop_reason == "max_tokens"
    with pytest.raises(OpenRouterError):
        from_openai({"error": {"message": "No endpoints found that support tool use"}})


def test_retries_rate_limits_then_succeeds():
    hits = []

    def handler(req: httpx.Request) -> httpx.Response:
        hits.append(json.loads(req.content))
        if len(hits) == 1:
            return httpx.Response(429, headers={"retry-after": "0"}, json={"error": {"message": "rate limited"}})
        return httpx.Response(200, json=reply(content="done", finish="stop"))

    llm = OpenRouterLLM(transport=httpx.MockTransport(handler), rpm=0)
    r = llm.create(**request("meta-llama/some-model:free", "low", SYSTEM, TOOLS, [{"role": "user", "content": "hi"}]))
    assert len(hits) == 2 and r.stop_reason == "end_turn"
    sent = hits[-1]
    assert "cache_control" not in sent and "fallbacks" not in sent and sent["tool_choice"] == "auto"


def test_free_models_cost_nothing_and_unknown_models_are_flagged():
    u = Usage()
    u.add("vendor/model:free", NS(input_tokens=10**6, output_tokens=10**6, cache_read_input_tokens=0, cache_creation_input_tokens=0))
    assert u.cost == 0 and u.unpriced_calls == 0
    u.add("vendor/paid-model", NS(input_tokens=1, output_tokens=1, cache_read_input_tokens=0, cache_creation_input_tokens=0))
    assert u.unpriced_calls == 1


@needs_servers
def test_agent_runs_through_openrouter_adapter():
    """Scripted 'model' behind a mocked OpenRouter endpoint drives the real stack."""
    turn = {"n": 0}

    def handler(req: httpx.Request) -> httpx.Response:
        body = json.loads(req.content)
        turn["n"] += 1
        last = body["messages"][-1]["content"]
        text = last if isinstance(last, str) else json.dumps(last)
        ids = dict((n, i) for i, n in re.findall(r'\[([abfoc][0-9a-z]{4})[^\]]*?"([^"]+)"', text))
        if turn["n"] == 1:
            return httpx.Response(200, json=reply([call("t1", "act", {"ops": [{"op": "click", "id": ids["Settings"]}, {"op": "wait_for", "expect": {"text": "Timezone"}}]})]))
        if turn["n"] == 2:
            return httpx.Response(200, json=reply([call("t2", "act", {"ops": [
                {"op": "select", "id": ids["Timezone"], "value": "Europe/Berlin"},
                {"op": "click", "id": ids["Save settings"]},
                {"op": "wait_for", "expect": {"text": "Settings saved"}},
            ]})]))
        return httpx.Response(200, json=reply([call("t3", "done", {"answer": "ok", "success": True})]))

    llm = OpenRouterLLM(transport=httpx.MockTransport(handler), rpm=0)
    sable = SableClient(SABLE)
    sid = sable.create_session()
    run = f"pytest-or-{id(handler)}"
    try:
        obs = sable.navigate(sid, f"{PG}/pg/reset?task=ops-settings-timezone&run={run}")
        res = SableAgent(llm, sable, model="vendor/model:free").run(sid, "Set timezone to Europe/Berlin", obs["text"])
    finally:
        sable.close(sid)
    assert res.finished and res.error is None, res.error
    assert res.usage.cost == 0 and res.steps == 3
    assert httpx.get(f"{PG}/pg/check", params={"task": "ops-settings-timezone", "run": run}).json()["pass"]

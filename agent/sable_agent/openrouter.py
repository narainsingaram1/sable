"""OpenRouter provider (OpenAI-compatible chat completions).

`OpenRouterLLM.create(**kwargs)` accepts the same Anthropic-style request the
agents already build (system, tools, messages with tool_use / tool_result
blocks) and returns an Anthropic-shaped response (content blocks,
stop_reason, usage). The agent loops stay provider-agnostic.

The key is read from the OPENROUTER_API_KEY environment variable.
"""

from __future__ import annotations

import json
import os
import random
import threading
import time
from types import SimpleNamespace as NS
from typing import Any

import httpx

BASE_URL = "https://openrouter.ai/api/v1"
# Anthropic-only request fields with no OpenAI equivalent.
_DROP = {"cache_control", "output_config", "betas", "fallbacks", "thinking", "speed"}


class OpenRouterError(RuntimeError):
    pass


class RateLimiter:
    """Client-side requests-per-minute cap shared by all worker threads."""

    def __init__(self, rpm: float):
        self.interval = 60.0 / rpm if rpm > 0 else 0.0
        self.lock = threading.Lock()
        self.next_at = 0.0

    def wait(self) -> None:
        if not self.interval:
            return
        with self.lock:
            now = time.monotonic()
            at = max(now, self.next_at)
            self.next_at = at + self.interval
        if at > now:
            time.sleep(at - now)


def _get(b: Any, k: str, default: Any = None) -> Any:
    return b.get(k, default) if isinstance(b, dict) else getattr(b, k, default)


def _image_url(block: Any) -> str:
    src = _get(block, "source", {})
    return f"data:{_get(src, 'media_type', 'image/png')};base64,{_get(src, 'data', '')}"


def _parts(content: Any) -> tuple[list[dict], bool]:
    """Anthropic text/image blocks → OpenAI content parts (+ has_image)."""
    if isinstance(content, str):
        return [{"type": "text", "text": content}], False
    parts, img = [], False
    for b in content or []:
        t = _get(b, "type")
        if t == "text":
            parts.append({"type": "text", "text": _get(b, "text", "")})
        elif t == "image":
            parts.append({"type": "image_url", "image_url": {"url": _image_url(b)}})
            img = True
    return parts, img


def to_openai_tools(tools: list[dict]) -> list[dict]:
    out = []
    for t in tools:
        if "name" not in t:  # server-side Anthropic toolsets have no OpenAI form
            raise OpenRouterError(f"tool type {t.get('type')!r} is Anthropic-only; use function tools with OpenRouter")
        out.append({
            "type": "function",
            "function": {"name": t["name"], "description": t.get("description", ""), "parameters": t["input_schema"]},
        })
    return out


def to_openai_messages(system: str | None, messages: list[dict]) -> list[dict]:
    out: list[dict] = [{"role": "system", "content": system}] if system else []
    for m in messages:
        role, content = m["role"], m["content"]
        if role == "assistant":
            text = " ".join(_get(b, "text", "") for b in content if _get(b, "type") == "text").strip()
            calls = [
                {
                    "id": _get(b, "id"),
                    "type": "function",
                    "function": {"name": _get(b, "name"), "arguments": json.dumps(_get(b, "input") or {})},
                }
                for b in content
                if _get(b, "type") == "tool_use"
            ]
            msg: dict[str, Any] = {"role": "assistant", "content": text or None}
            if calls:
                msg["tool_calls"] = calls
            out.append(msg)
            continue
        if isinstance(content, str):
            out.append({"role": "user", "content": content})
            continue
        # A user turn: tool results become `tool` messages; images in them
        # (tool messages are text-only) follow in one extra user message.
        follow_up: list[dict] = []
        plain: list[Any] = []
        for b in content:
            if _get(b, "type") != "tool_result":
                plain.append(b)
                continue
            c = _get(b, "content", "")
            if isinstance(c, str):
                text = c
            else:
                parts, has_img = _parts(c)
                text = " ".join(p["text"] for p in parts if p["type"] == "text") or ("(image attached below)" if has_img else "")
                follow_up += [p for p in parts if p["type"] == "image_url"]
            if _get(b, "is_error"):
                text = f"ERROR: {text}"
            out.append({"role": "tool", "tool_call_id": _get(b, "tool_use_id"), "content": text})
        if plain:
            parts, _ = _parts(plain)
            out.append({"role": "user", "content": parts})
        if follow_up:
            out.append({"role": "user", "content": [{"type": "text", "text": "Screenshot:"}, *follow_up]})
    return out


_STOP = {"tool_calls": "tool_use", "stop": "end_turn", "length": "max_tokens", "content_filter": "refusal"}


def from_openai(data: dict) -> Any:
    if data.get("error"):
        raise OpenRouterError(str(data["error"].get("message", data["error"])))
    choice = (data.get("choices") or [{}])[0]
    msg = choice.get("message") or {}
    content: list[Any] = []
    if msg.get("content"):
        content.append(NS(type="text", text=msg["content"]))
    for i, c in enumerate(msg.get("tool_calls") or []):
        fn = c.get("function", {})
        raw = fn.get("arguments") or "{}"
        try:
            args = json.loads(raw) if isinstance(raw, str) else raw
        except json.JSONDecodeError:
            args = {"_unparseable_arguments": raw}
        content.append(NS(type="tool_use", id=c.get("id") or f"call_{i}", name=fn.get("name", ""), input=args if isinstance(args, dict) else {}))
    finish = choice.get("finish_reason") or choice.get("native_finish_reason") or "stop"
    stop = "tool_use" if any(b.type == "tool_use" for b in content) else _STOP.get(finish, "end_turn")
    u = data.get("usage") or {}
    cached = (u.get("prompt_tokens_details") or {}).get("cached_tokens") or 0
    usage = NS(
        input_tokens=max((u.get("prompt_tokens") or 0) - cached, 0),
        output_tokens=u.get("completion_tokens") or 0,
        cache_read_input_tokens=cached,
        cache_creation_input_tokens=0,
    )
    return NS(content=content, stop_reason=stop, usage=usage, model=data.get("model"))


class OpenRouterLLM:
    def __init__(self, api_key: str | None = None, rpm: float = 15, max_retries: int = 6, transport: httpx.BaseTransport | None = None):
        key = api_key or os.environ.get("OPENROUTER_API_KEY")
        if not key and transport is None:
            raise OpenRouterError("set OPENROUTER_API_KEY")
        self.http = httpx.Client(
            base_url=BASE_URL,
            timeout=180,
            transport=transport,
            headers={"Authorization": f"Bearer {key or 'test'}", "X-Title": "sable-bench"},
        )
        self.limiter = RateLimiter(rpm)
        self.max_retries = max_retries

    def create(self, **kw: Any) -> Any:
        body = {
            "model": kw["model"],
            "max_tokens": kw.get("max_tokens", 4096),
            "messages": to_openai_messages(kw.get("system"), kw["messages"]),
            "tools": to_openai_tools(kw.get("tools", [])),
            "tool_choice": "auto",
        }
        unknown = set(kw) - _DROP - {"model", "max_tokens", "system", "tools", "messages"}
        if unknown:
            raise OpenRouterError(f"unsupported request fields: {sorted(unknown)}")
        for attempt in range(self.max_retries + 1):
            self.limiter.wait()
            r = self.http.post("/chat/completions", json=body)
            if r.status_code in (429, 500, 502, 503, 504) and attempt < self.max_retries:
                retry_after = r.headers.get("retry-after")
                delay = float(retry_after) if retry_after and retry_after.replace(".", "", 1).isdigit() else min(60, 2 ** attempt)
                time.sleep(delay + random.random())
                continue
            try:
                data = r.json()
            except ValueError:
                raise OpenRouterError(f"HTTP {r.status_code}: {r.text[:300]}") from None
            if r.status_code >= 400:
                err = data.get("error", {})
                raise OpenRouterError(f"HTTP {r.status_code}: {err.get('message', err) if isinstance(err, dict) else err}")
            return from_openai(data)
        raise OpenRouterError("retries exhausted")


def list_models(free_only: bool = True, tools: bool = True, vision: bool = False) -> list[dict]:
    """Public model catalog (no key needed), filtered."""
    data = httpx.get(f"{BASE_URL}/models", timeout=30).json()["data"]
    out = []
    for m in data:
        p = m.get("pricing") or {}
        free = str(p.get("prompt", "1")) in ("0", "0.0") and str(p.get("completion", "1")) in ("0", "0.0")
        params = m.get("supported_parameters") or []
        mods = (m.get("architecture") or {}).get("input_modalities") or []
        if (free_only and not free) or (tools and "tools" not in params) or (vision and "image" not in mods):
            continue
        out.append({"id": m["id"], "context": m.get("context_length"), "vision": "image" in mods})
    return sorted(out, key=lambda x: x["id"])

"""Baseline: the standard screenshot loop with Claude's computer toolset.

Same model, same tasks, same browser — but the model sees screenshots and
acts with pixel coordinates, which is how most browser agents work today.
"""

from __future__ import annotations

import time
from typing import Any

from .agent import RunResult, _blocks, _summarize
from .client import SableClient, SableError
from .llm import LLM, request
from .prompts import DONE_TOOL, VISION_SYSTEM

TOOLSET = {"type": "computer_toolset_20260801", "configs": {"zoom": {"enabled": False}}}
TOOLS = [TOOLSET, DONE_TOOL]

_XY = {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "[x, y] in screenshot pixels"}


def _fn(name: str, description: str, props: dict, required: list[str]) -> dict:
    return {"name": name, "description": description, "input_schema": {"type": "object", "properties": props, "required": required}}


#: The same actions as plain function tools, for providers without Claude's
#: computer toolset (e.g. OpenRouter models). Names match toolset members so
#: one executor serves both.
FUNCTION_TOOLS = [
    _fn("screenshot", "Capture the current screen.", {}, []),
    _fn("left_click", "Click at a point.", {"coordinate": _XY}, ["coordinate"]),
    _fn("double_click", "Double-click at a point.", {"coordinate": _XY}, ["coordinate"]),
    _fn("mouse_move", "Move the pointer.", {"coordinate": _XY}, ["coordinate"]),
    _fn("type", "Type text at the current focus.", {"text": {"type": "string"}}, ["text"]),
    _fn("key", "Press a key or combo, e.g. Return, Tab, ctrl+a.", {"text": {"type": "string"}, "repeat": {"type": "integer"}}, ["text"]),
    _fn(
        "scroll",
        "Scroll the page.",
        {"scroll_direction": {"type": "string", "enum": ["up", "down", "left", "right"]}, "scroll_amount": {"type": "integer"}, "coordinate": _XY},
        ["scroll_direction"],
    ),
    _fn("wait", "Wait some seconds.", {"duration": {"type": "number"}}, ["duration"]),
    DONE_TOOL,
]

# xdotool-style key names the model uses → Sable chords.
KEYS = {
    "return": "Enter", "enter": "Enter", "kp_enter": "Enter", "tab": "Tab", "escape": "Escape", "esc": "Escape",
    "backspace": "Backspace", "delete": "Delete", "space": "Space", "up": "ArrowUp", "down": "ArrowDown",
    "left": "ArrowLeft", "right": "ArrowRight", "home": "Home", "end": "End", "page_up": "PageUp",
    "page_down": "PageDown", "pageup": "PageUp", "pagedown": "PageDown",
}
MODS = {"ctrl": "Control", "control": "Control", "alt": "Alt", "shift": "Shift", "super": "Meta", "cmd": "Meta", "meta": "Meta"}


def to_chord(text: str) -> str:
    parts = [p for p in text.split("+") if p]
    *mods, key = parts or [""]
    return "+".join([MODS.get(m.lower(), m) for m in mods] + [KEYS.get(key.lower(), key)])


def _result(tool_use_id: str, content: Any, is_error: bool = False) -> dict:
    r: dict[str, Any] = {"type": "tool_result", "tool_use_id": tool_use_id, "toolset_name": "computer", "content": content}
    if is_error:
        r["is_error"] = True
    return r


def _image(png_b64: str) -> list[dict]:
    return [{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": png_b64}}]


class VisionAgent:
    def __init__(
        self,
        llm: LLM,
        sable: SableClient,
        model: str = "claude-opus-5-5",
        effort: str = "low",
        max_steps: int = 40,
        max_cost: float = 2.0,
        tools: list | None = None,
    ):
        self.llm, self.sable, self.model, self.effort = llm, sable, model, effort
        self.max_steps, self.max_cost = max_steps, max_cost
        self.tools = tools or TOOLS

    def run(self, sid: str, instruction: str, first_observation: str = "") -> RunResult:
        res = RunResult()
        t0 = time.perf_counter()
        shot = self.sable.screenshot(sid)
        messages: list[dict] = [{"role": "user", "content": [{"type": "text", "text": f"Task: {instruction}"}, *_image(shot["png_base64"])]}]
        res.obs_tokens.append(-(-shot["width"] // 28) * -(-shot["height"] // 28))
        try:
            while res.steps < self.max_steps and res.usage.cost < self.max_cost:
                t = time.perf_counter()
                resp = self.llm.create(**request(self.model, self.effort, VISION_SYSTEM, self.tools, messages))
                res.llm_s += time.perf_counter() - t
                res.steps += 1
                res.usage.add(self.model, resp.usage)
                messages.append({"role": "assistant", "content": resp.content})
                res.transcript.append({"model": self.model, "stop": resp.stop_reason, "content": _summarize(resp.content)})
                if resp.stop_reason == "refusal":
                    res.error = "model refused"
                    break
                calls = [b for b in _blocks(resp.content) if getattr(b, "type", None) == "tool_use"]
                if not calls:
                    text = " ".join(getattr(b, "text", "") for b in _blocks(resp.content) if getattr(b, "type", None) == "text")
                    res.answer, res.finished = text.strip(), True
                    break
                results: list[dict] = []
                failed = False
                finished = False
                for call in calls:
                    if call.name == "done":
                        res.answer = str(call.input.get("answer", ""))
                        res.claimed_success = bool(call.input.get("success", False))
                        res.finished = finished = True
                        results.append({"type": "tool_result", "tool_use_id": call.id, "content": "ok"})
                        continue
                    if failed:
                        results.append(_result(call.id, "Not executed: an earlier computer action in this turn failed.", True))
                        continue
                    tb = time.perf_counter()
                    try:
                        content = self._member(sid, call.name, dict(call.input or {}), res)
                        results.append(_result(call.id, content))
                        res.ops += 1
                    except (SableError, ValueError, KeyError) as e:
                        failed = True
                        results.append(_result(call.id, f"Error: {e}", True))
                    res.browser_s += time.perf_counter() - tb
                messages.append({"role": "user", "content": results})
                if finished:
                    break
            else:
                res.error = "step budget exhausted" if res.steps >= self.max_steps else "cost budget exhausted"
        except Exception as e:
            res.error = f"{type(e).__name__}: {e}"
        res.wall_s = time.perf_counter() - t0
        return res

    def _member(self, sid: str, name: str, a: dict, res: RunResult) -> Any:
        s = self.sable
        xy = a.get("coordinate")
        if name == "screenshot":
            shot = s.screenshot(sid)
            res.obs_tokens.append(-(-shot["width"] // 28) * -(-shot["height"] // 28))
            return _image(shot["png_base64"])
        if name in ("left_click", "double_click", "triple_click"):
            if not xy:
                raise ValueError("coordinate required")
            clicks = {"left_click": 1, "double_click": 2, "triple_click": 3}[name]
            s.raw(sid, type="click", x=xy[0], y=xy[1], clicks=clicks)
            return "OK"
        if name == "mouse_move":
            s.raw(sid, type="move", x=xy[0], y=xy[1])
            return "OK"
        if name == "type":
            s.raw(sid, type="type", text=a["text"])
            return "OK"
        if name == "key":
            for _ in range(int(a.get("repeat", 1))):
                s.raw(sid, type="key", key=to_chord(a["text"]))
            return "OK"
        if name == "scroll":
            amount = float(a.get("scroll_amount", 3)) * 100
            dx, dy = {"up": (0, -amount), "down": (0, amount), "left": (-amount, 0), "right": (amount, 0)}[a["scroll_direction"]]
            x, y = xy or (640, 360)
            s.raw(sid, type="scroll", x=x, y=y, dx=dx, dy=dy)
            return "OK"
        if name == "wait":
            s.raw(sid, type="wait", ms=int(float(a.get("duration", 1)) * 1000))
            return "OK"
        raise ValueError(f"{name} is not supported in this environment")

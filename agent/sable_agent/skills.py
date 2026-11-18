"""Skills: compile a successful run into a parameterized, replayable recipe.

A run that passed is a list of action programs. Each element id in them is
replaced by a *locator* (kind, role, accessible name, record context) so it
can be found again on a fresh page, and values that came from the task
instruction (order numbers, codes, emails, quoted text) become parameters.
"Refund order #1042 in full." and "Refund order #1077 in full." then share
one skill.

Replaying a skill costs zero model calls for the actions; the model is only
asked once at the end to confirm completion (and give an answer if needed).
"""

from __future__ import annotations

import hashlib
import json
import re
import time
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any

from .client import SableClient, SableError

# Values worth parameterizing: quoted text, emails, and tokens with digits
# (order numbers, tracking codes, phone numbers, prices, dates).
_PARAM = re.compile(r'"([^"]+)"|([\w.+-]+@[\w-]+\.[\w.]+)|(\+?[A-Za-z0-9$#/.-]*\d[A-Za-z0-9$#/.-]*)')
_STR_FIELDS = ("text", "value", "url", "key")
_EXPECT_FIELDS = ("text", "gone", "url_contains", "title_contains", "control")


def template_of(instruction: str) -> tuple[str, list[str]]:
    """'Refund order #1042 in full.' → ('Refund order #{p0} in full.', ['1042'])"""
    values: list[str] = []

    def sub(m: re.Match) -> str:
        raw = m.group(1) or m.group(2) or m.group(3)
        v = raw.strip(".,;:").lstrip("#$")
        if len(v) < 2:
            return m.group(0)
        values.append(v)
        return m.group(0).replace(v, f"{{p{len(values) - 1}}}", 1)

    return _PARAM.sub(sub, instruction), values


def _swap(s: str, pairs: list[tuple[str, str]]) -> str:
    # Longest first so "1042.50" isn't half-replaced by "1042".
    for a, b in sorted(pairs, key=lambda p: -len(p[0])):
        s = s.replace(a, b)
    return s


def _map_strings(op: dict, f) -> dict:
    out = dict(op)
    for k in _STR_FIELDS:
        if isinstance(out.get(k), str):
            out[k] = f(out[k])
    if isinstance(out.get("expect"), dict):
        out["expect"] = {k: f(v) if k in _EXPECT_FIELDS and isinstance(v, str) else v for k, v in out["expect"].items()}
    if isinstance(out.get("target"), dict):
        out["target"] = {k: f(v) if k in ("name", "context") else v for k, v in out["target"].items()}
    return out


@dataclass
class Skill:
    template: str
    n_params: int
    programs: list[list[dict]]
    source_task: str = ""
    created: float = field(default_factory=time.time)
    successes: int = 0
    failures: int = 0

    @property
    def key(self) -> str:
        return hashlib.sha1(self.template.encode()).hexdigest()[:16]

    def instantiate(self, values: list[str]) -> list[list[dict]]:
        pairs = [(f"{{p{i}}}", v) for i, v in enumerate(values)]
        return [[_map_strings(op, lambda s: _swap(s, pairs)) for op in prog] for prog in self.programs]


def compile_skill(instruction: str, programs: list[dict], source_task: str = "") -> Skill | None:
    """Turn recorded programs ({ops, targets, completed}) into a Skill."""
    template, values = template_of(instruction)
    pairs = [(v, f"{{p{i}}}") for i, v in enumerate(values)]
    compiled: list[list[dict]] = []
    for p in programs:
        ops = p["ops"][: p["completed"]]
        out = []
        for op in ops:
            op = dict(op)
            if "id" in op:
                t = p["targets"].get(op.pop("id"))
                if t is None:
                    return None  # id we can't describe → not replayable
                op["target"] = t
            out.append(_map_strings(op, lambda s: _swap(s, pairs)))
        if out:
            compiled.append(out)
    if not compiled:
        return None
    return Skill(template=template, n_params=len(values), programs=compiled, source_task=source_task)


class SkillStore:
    """One JSON file per skill. (In the Azure deployment this maps to Blob
    storage / Postgres; the interface stays the same.)"""

    def __init__(self, root: str | Path, max_failures: int = 2):
        self.root = Path(root)
        self.root.mkdir(parents=True, exist_ok=True)
        self.max_failures = max_failures

    def _path(self, key: str) -> Path:
        return self.root / f"{key}.json"

    def lookup(self, instruction: str) -> tuple[Skill, list[str]] | None:
        template, values = template_of(instruction)
        p = self._path(hashlib.sha1(template.encode()).hexdigest()[:16])
        if not p.exists():
            return None
        s = Skill(**json.loads(p.read_text()))
        if s.n_params != len(values) or s.failures >= self.max_failures:
            return None
        return s, values

    def save(self, s: Skill) -> None:
        tmp = self._path(s.key).with_suffix(".tmp")
        tmp.write_text(json.dumps(asdict(s), indent=1))
        tmp.replace(self._path(s.key))

    def learn(self, instruction: str, programs: list[dict], task: str = "") -> Skill | None:
        s = compile_skill(instruction, programs, task)
        if s:
            existing = self.lookup(instruction)
            if existing:
                s.successes = existing[0].successes
            self.save(s)
        return s

    def record(self, instruction: str, ok: bool) -> None:
        hit = self.lookup(instruction)
        if hit:
            s = hit[0]
            if ok:
                s.successes += 1
            else:
                s.failures += 1
            self.save(s)


def _resolve(controls: list[dict], t: dict) -> str | None:
    same = [c for c in controls if c["class"] == t["class"] and c["role"] == t["role"] and c["name"] == t["name"]]
    if len(same) > 1:
        same = [c for c in same if c["context"] == t["context"]] or same[:1]
    return same[0]["id"] if same else None


@dataclass
class ReplayResult:
    ok: bool
    programs_done: int
    message: str
    ops: int = 0
    seconds: float = 0.0


def replay(sable: SableClient, sid: str, programs: list[list[dict]], find_timeout: float = 4.0) -> ReplayResult:
    t0 = time.perf_counter()
    ops_done = 0
    for i, prog in enumerate(programs):
        deadline = time.perf_counter() + find_timeout
        while True:
            controls = sable._req("GET", f"/v1/sessions/{sid}/controls")["controls"]
            ops: list[dict[str, Any]] = []
            missing = None
            for op in prog:
                op = dict(op)
                t = op.pop("target", None)
                if t is not None:
                    cid = _resolve(controls, t)
                    if cid is None:
                        missing = t
                        break
                    op["id"] = cid
                ops.append(op)
            if missing is None or time.perf_counter() > deadline:
                break
            time.sleep(0.2)  # the page may still be rendering the next step
        if missing is not None:
            return ReplayResult(False, i, f"could not find {missing['role']} {missing['name']!r}", ops_done, time.perf_counter() - t0)
        try:
            r = sable.act(sid, ops)
        except SableError as e:
            return ReplayResult(False, i, str(e), ops_done, time.perf_counter() - t0)
        ops_done += r["report"]["completed"]
        if r["report"]["failure"] is not None:
            return ReplayResult(False, i, r["summary"], ops_done, time.perf_counter() - t0)
    return ReplayResult(True, len(programs), "ok", ops_done, time.perf_counter() - t0)


def run_with_skills(agent, sable: SableClient, sid: str, instruction: str, first_observation: str, store: SkillStore):
    """Replay a matching skill if there is one, then let the agent confirm
    (one model call when the replay worked) or continue from where it broke."""
    from .agent import RunResult

    hit = store.lookup(instruction)
    if not hit:
        return agent.run(sid, instruction, first_observation)
    skill, values = hit
    res = RunResult()
    rr = replay(sable, sid, skill.instantiate(values))
    res.ops += rr.ops
    res.browser_s += rr.seconds
    res.wall_s = rr.seconds
    obs = sable.observe(sid, "full")["text"]
    if rr.ok:
        res.skill = "replayed"
        note = ("A saved skill has already performed the steps for this task. Check the page: if the task is complete, "
                "call done (with the exact answer if the task asks a question); otherwise finish it.")
    else:
        res.skill = "replay_failed"
        note = f"A saved skill was replayed but stopped at step {rr.programs_done + 1}: {rr.message}. Continue from the current page."
    return agent.run(sid, instruction, obs, note=note, res=res)

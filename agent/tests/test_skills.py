"""Skill learning and replay."""

from __future__ import annotations

import httpx

from sable_agent.agent import SableAgent
from sable_agent.client import SableClient
from sable_agent.skills import SkillStore, compile_skill, run_with_skills, template_of

from .test_agent import PG, SABLE, FakeLLM, find, last_text, needs_servers


def test_templates_extract_task_values():
    t, v = template_of('Mark order #1042 as shipped with carrier UPS and tracking number 1Z999AA10123456784.')
    assert v == ["1042", "1Z999AA10123456784"]
    assert t == "Mark order #{p0} as shipped with carrier UPS and tracking number {p1}."
    t2, v2 = template_of("Mark order #1077 as shipped with carrier UPS and tracking number 9X1.")
    assert t2 == t and v2 == ["1077", "9X1"]
    assert template_of('Add the note "Call back" to order #1001.')[1] == ["Call back", "1001"]
    assert template_of("Add 3 mugs to the cart.")[1] == []  # single digits stay literal


def test_compile_and_instantiate_with_new_values():
    programs = [
        {"ops": [{"op": "fill", "id": "f1111", "text": "1042"}, {"op": "press", "key": "Enter"}],
         "targets": {"f1111": {"class": "f", "role": "search", "name": "Search orders", "context": ""}}, "completed": 2},
        {"ops": [{"op": "click", "id": "a2222"}, {"op": "click", "id": "b3333"}],
         "targets": {"a2222": {"class": "a", "role": "link", "name": "#1042", "context": "#1042"}}, "completed": 1},
    ]
    s = compile_skill("Refund order #1042 in full.", programs)
    assert s and s.n_params == 1
    # Only the completed prefix of the second program is kept.
    assert len(s.programs[1]) == 1
    inst = s.instantiate(["1077"])
    assert inst[0][0]["text"] == "1077" and "id" not in inst[0][0]
    assert inst[1][0]["target"]["name"] == "#1077"
    # A program referring to an id we can't describe is not replayable.
    assert compile_skill("x", [{"ops": [{"op": "click", "id": "zzz"}], "targets": {}, "completed": 1}]) is None


@needs_servers
def test_learn_then_replay_with_one_model_call(tmp_path):
    store = SkillStore(tmp_path)
    instruction = "Set the workspace timezone to Europe/Berlin and save the settings."

    def solve(n, messages):
        t = last_text(messages)
        if n == 1:
            return [("act", {"ops": [{"op": "click", "id": find(t, "Settings")}, {"op": "wait_for", "expect": {"text": "Timezone"}}]})]
        if n == 2:
            return [("act", {"ops": [
                {"op": "select", "id": find(t, "Timezone"), "value": "Europe/Berlin"},
                {"op": "click", "id": find(t, "Save settings")},
                {"op": "wait_for", "expect": {"text": "Settings saved"}},
            ]})]
        return [("done", {"answer": "done", "success": True})]

    def confirm_only(n, messages):
        assert n == 1, "replay should leave only the confirmation call"
        assert "saved skill has already performed" in messages[0]["content"]
        return [("done", {"answer": "done", "success": True})]

    sable = SableClient(SABLE)
    results = []
    for i, policy in enumerate([solve, confirm_only]):
        run = f"pytest-skill-{i}-{id(store)}"
        sid = sable.create_session()
        try:
            obs = sable.navigate(sid, f"{PG}/pg/reset?task=ops-settings-timezone&run={run}")
            res = run_with_skills(SableAgent(FakeLLM(policy), sable), sable, sid, instruction, obs["text"], store)
        finally:
            sable.close(sid)
        passed = httpx.get(f"{PG}/pg/check", params={"task": "ops-settings-timezone", "run": run}).json()["pass"]
        assert passed, (i, res.error)
        if i == 0:
            assert res.skill == "none" and store.learn(instruction, res.programs)
        results.append(res)
    first, second = results
    assert second.skill == "replayed" and second.steps == 1 and first.steps == 3
    assert second.ops == first.ops

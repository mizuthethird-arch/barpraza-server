"""A small valid fragment and inventory that the tests change one thing at a time."""

import copy

CASES = {f"demo/test/rules.test.ts#{n}": {"id": f"demo/test/rules.test.ts#{n}", "file": "test/rules.test.ts", "n": n,
                                         "title": f"keeps rule {n}", "describe": ["rules"], "table": False, "rows": None}
         for n in range(1, 4)}
CASES["demo/test/unit/sum.test.ts#1"] = {"id": "demo/test/unit/sum.test.ts#1", "file": "test/unit/sum.test.ts", "n": 1,
                                         "title": "adds %s", "describe": [], "table": True, "rows": 4}


def atom(atom_id, role, after, write, **more):
    return {"id": atom_id, "block": 6 if role == "tester" else 7, "role": role, "t": f"Step {atom_id}", "goal": "One rule holds.",
            "why": "The next step needs it.", "after": after, "read": [], "facts": ["F-DEMO"], "skills": [],
            "do": ["Answer 409 when the rule is broken."], "write": [write], "instead": [],
            "proof": {"cmd": "cargo test -p demo", "success": "test result: ok"}, "risk": "low", "research": "R0",
            "needs": "small", **more}


def task(key, phase, deps, atoms):
    files = sorted({path for a in atoms for path in a["write"]})
    return {"key": key, "phase": phase, "r": "BE", "p": "C", "e": 1, "t": f"Task {key}", "d": "What it is.", "goal": "It works.",
            "dw": "Its tests pass.", "demo": "cargo test -p demo", "files": files, "reads": [], "deps": deps,
            "tables": [], "surf": [], "risk": "low", "atoms": atoms}


def pair(name, layer, file):
    """A tester atom with one new test and the builder atom that turns it green."""
    return [atom("a1", "tester", [], file, layer=layer, newTests=[[name, "it answers 200"]]),
            atom("a2", "builder", ["a1"], "modules/demo/src/lib.rs", greensNew=[name])]


def fragment():
    rules, unit = "modules/demo/tests/rules.rs", "modules/demo/tests/unit_sum.rs"
    return copy.deepcopy({
        "facts": {"F-DEMO": {"text": "The limit is 25.", "source": "here", "checked": "2026-12-31", "state": "confirmed"}},
        "risks": [["high", "Money", "A sum is wrong.", "Integer cents.", "low", "builder", ["demo.rules"]]],
        "tasks": [
            task("foundation.gate", "P00", [], pair("gate_opens", "unit", "crates/kernel/tests/gate.rs")),
            task("demo.schema", "P01", ["foundation.gate"], pair("schema_applies", "integration", "modules/demo/tests/schema.rs")),
            task("demo.rules", "P01", ["demo.schema"], [
                atom("a1", "tester", [], rules, ports=["demo/test/rules.test.ts#1-2"]),
                atom("a2", "tester", ["a1"], unit, ports=["demo/test/unit/sum.test.ts"]),
                atom("a3", "builder", ["a1", "a2"], "modules/demo/src/rules.rs",
                     greens=["demo/test/rules.test.ts#1-2", "demo/test/unit/sum.test.ts"])]),
            task("demo.parity", "P01", ["demo.schema", "demo.rules"], pair("smoke_reads", "smoke", "modules/demo/tests/smoke.rs")),
            task("whole.journeys", "P07", ["demo.parity"], [
                atom("a1", "tester", [], "tests/e2e/order.rs", layer="e2e", modules=["demo"], newTests=[["journey_orders", "a guest orders"]]),
                atom("a2", "builder", ["a1"], "app/src/main.rs", greensNew=["journey_orders"])])],
        "retired": [{"cases": "demo/test/rules.test.ts#3", "reason": "The broker is gone."}],
        "adapted": [{"cases": "demo/test/rules.test.ts#2", "how": "On the relay."}]})


BASE = {"meta": {"project": "Demo"}, "phases": [{"id": p, "stage": "S1", "n": p} for p in ("P00", "P01", "P07")],
        "roles": {"BE": {"n": "Backend"}}, "tiers": {"C": ["Core", ""]}}

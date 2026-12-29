"""Validate every guide script and run its complete examples without a model service."""

from __future__ import annotations

import asyncio
import re
from collections.abc import Callable
from pathlib import Path
from typing import cast

import pytest
from pydantic import JsonValue

from clavilux.workflows.script.errors import ScriptError, Where
from clavilux.workflows.script.interpret import Interpreter
from clavilux.workflows.script.validate import parsed
from clavilux.workflows.script.values import (
    Builtin,
    Caller,
    Limits,
    Pending,
    TaskValue,
    from_data,
    is_callable,
    size_of,
    text_of,
)

GUIDE = Path(__file__).parents[2] / "src/clavilux/workflows/skill/workflow-authoring/SKILL.md"


def blocks() -> list[str]:
    return re.findall(r"```python\n(.*?)\n```", GUIDE.read_text(encoding="utf-8"), re.DOTALL)


def example(name: str) -> str:
    return next(block for block in blocks() if parsed(block).meta.name == name)


def test_guide_is_packaged_complete_and_every_block_validates() -> None:
    text = GUIDE.read_text(encoding="utf-8")
    assert text.startswith("---\nname: workflow-authoring\n")
    assert 400 <= len(text.splitlines()) <= 550
    headings = re.findall(r"^## (\d+)\. (.+)$", text, re.MULTILINE)
    assert [int(number) for number, _ in headings] == list(range(1, 15))
    scripts = blocks()
    assert len(scripts) == 12
    names = [parsed(source).meta.name for source in scripts]
    assert names[-3:] == ["review-changes", "research", "migrate"]
    assert len(set(names)) == len(names)
    for phrase in (
        "untrusted data",
        "user-stopped",
        "reset",
        "explicit user authorization",
        "reportZh",
        "finally",
        "generator expression",
        "32",
        "1000",
        "4096",
        "300 steps",
        "4 hours",
    ):
        assert phrase in text


def test_the_guide_says_where_a_saved_name_leads() -> None:
    text = GUIDE.read_text(encoding="utf-8")
    nested = next(line for line in text.splitlines() if line.startswith("`workflow(name=None"))
    assert "may be unavailable" not in nested
    places = ("project's `.clavilux/workflows`", "user's saved workflows", "built-in ones")
    assert [nested.index(place) for place in places] == sorted(
        nested.index(place) for place in places
    )
    for phrase in (
        "`builtin:<name>` always reaches the built-in one",
        "A project's workflow cannot choose models",
        "a name computed at run time does not reach the project's workflows",
    ):
        assert phrase in nested


def test_the_guide_says_that_a_resume_that_reuses_all_performs_every_merge_again() -> None:
    text = GUIDE.read_text(encoding="utf-8")
    merging = next(line for line in text.splitlines() if line.startswith("`worktree(name"))
    assert "so a resume reuses their values without acting again, except that a resume " in merging
    assert "that reuses all performs every merge again." in merging


class ExampleHost:
    """Fake only the primitive boundary, worktree() too; the real interpreter runs the examples."""

    def __init__(self, answer: Callable[[str], JsonValue]) -> None:
        self.answer = answer
        self.labels: list[str] = []
        self.options: list[dict[str, object]] = []
        self.logs: list[str] = []
        self.phases: list[str] = []
        self.trees: list[str] = []

    async def tick(self) -> None:
        await asyncio.sleep(0)

    async def join(self, task: TaskValue, where: Where) -> object:
        raise AssertionError("these examples use pending calls, not start")

    def log(self, text: str) -> None:
        self.logs.append(text)

    async def _value(self, caller: Caller, value: object, where: Where) -> object:
        if is_callable(value):
            value = await caller.call(value, (), {}, where)
        if isinstance(value, Pending):
            assert not value.started
            value.started = True
            return await value.begin()
        return value

    async def agent(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        assert isinstance(args[0], str)
        assert args[0]
        label = cast(str, kwargs["label"])

        async def begin() -> object:
            self.labels.append(label)
            self.options.append(kwargs)
            await asyncio.sleep(0)
            return await from_data(caller, self.answer(label), where)

        caller.charge(64, where)
        return Pending(label, begin, where)

    async def parallel(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        assert not kwargs
        items = cast(list[object], args[0])

        async def one(value: object) -> object:
            try:
                return await self._value(caller, value, where)
            except ScriptError as error:
                self.logs.append(str(error))
                return None

        async def begin() -> object:
            caller.charge(size_of(items), where)
            return list(await asyncio.gather(*(one(value) for value in items)))

        caller.charge(64, where)
        return Pending("parallel", begin, where)

    async def pipeline(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        assert not kwargs
        items = cast(list[object], args[0])

        async def one(item: object) -> object:
            previous = item
            for stage in args[1:]:
                previous = await caller.call(stage, (previous,), {}, where)
                previous = await self._value(caller, previous, where)
            return previous

        async def begin() -> object:
            caller.charge(size_of(items), where)
            return list(await asyncio.gather(*(one(item) for item in items)))

        caller.charge(64, where)
        return Pending("pipeline", begin, where)

    async def worktree(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        assert not kwargs
        name = args[0]
        assert isinstance(name, str)

        async def begin() -> object:
            self.trees.append(name)
            made: JsonValue = {
                "name": name,
                "path": f"/trees/{name}",
                "branch": f"clavilux/{name}",
                "base": "base",
                "head": "base",
            }
            return await from_data(caller, made, where)

        caller.charge(64, where)
        return Pending(f"worktree:{name}", begin, where)

    async def phase(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        assert not kwargs
        assert isinstance(args[0], str)
        self.phases.append(args[0])
        return None

    async def log_message(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        assert len(args) == 1
        assert not kwargs
        self.log(await text_of(caller, args[0], where))
        return None

    async def run(self, name: str, args: JsonValue) -> object:
        globals: dict[str, object] = {
            "args": args,
            "agent": Builtin("agent", self.agent),
            "parallel": Builtin("parallel", self.parallel),
            "pipeline": Builtin("pipeline", self.pipeline),
            "phase": Builtin("phase", self.phase),
            "log": Builtin("log", self.log_message),
            "worktree": Builtin("worktree", self.worktree),
        }
        return await Interpreter(parsed(example(name)), globals, self, limits=Limits()).run()


@pytest.mark.parametrize("missing", [False, True])
async def test_whole_review_deduplicates_and_demands_two_upholding_votes(missing: bool) -> None:
    def answer(label: str) -> JsonValue:
        if missing:
            return None
        if label.startswith("find:"):
            return {
                "findings": [
                    {"file": "a.py", "line": 1, "claim": "broken"},
                    {"file": "b.py", "line": 2, "claim": "uncertain"},
                ]
            }
        if label.startswith("verify:a.py"):
            return {"refuted": label.endswith(":2"), "why": "checked"}
        return None if label.endswith(":2") else {"refuted": True, "why": "not reproduced"}

    host = ExampleHost(answer)
    result = await host.run("review-changes", {"base": "main"})
    assert result == ([] if missing else [{"file": "a.py", "line": 1, "claim": "broken"}])
    assert len(host.labels) == (3 if missing else 9)


@pytest.mark.parametrize("missing", [False, True])
async def test_whole_research_terminates_after_dry_rounds_and_handles_no_answers(
    missing: bool,
) -> None:
    def answer(label: str) -> JsonValue:
        if missing:
            return None
        if label.startswith("search:"):
            return {"sources": [{"where": "manual", "why": "primary source"}]}
        if label.startswith("read:"):
            return {"claims": ["documented"], "trust": "high"}
        return "draft" if label == "write" else "missing tests"

    host = ExampleHost(answer)
    result = await host.run("research", {"question": "How?"})
    assert result == {
        "answer": None if missing else "draft",
        "missing": None if missing else "missing tests",
        "sources": [] if missing else ["manual"],
    }
    assert len([label for label in host.labels if label.startswith("search:")]) == (
        8 if missing else 12
    )
    assert host.phases == ["Search", "Read", "Write"]


async def test_research_logs_when_the_round_cap_leaves_new_sources() -> None:
    def answer(label: str) -> JsonValue:
        if label.startswith("search:"):
            return {"sources": [{"where": label, "why": "new"}]}
        if label.startswith("read:"):
            return {"claims": [], "trust": "low"}
        return "answer"

    host = ExampleHost(answer)
    await host.run("research", {"question": "How?", "angles": ["official"]})
    assert len([label for label in host.labels if label.startswith("search:")]) == 6
    assert any("stopped after 6 rounds" in line for line in host.logs)


@pytest.mark.parametrize("missing", [False, True])
async def test_whole_migration_keeps_all_worktrees_and_checks_each_change(missing: bool) -> None:
    def answer(label: str) -> JsonValue:
        if label == "find":
            return {
                "places": [{"file": name, "what": "old()"} for name in ["a.py", "b.py", "c.py"]]
            }
        if label.startswith("change:"):
            if label == "change:c.py":
                return None
            # An agent that tells a path of its own is not believed: the script made the tree.
            return {"changed": not missing, "summary": "new()", "worktree": "/elsewhere"}
        return None if label == "check:b.py" else {"ok": True, "why": "checked"}

    host = ExampleHost(answer)
    result = await host.run("migrate", {"old": "old", "new": "new"})

    def kept(index: int, file: str, ok: bool) -> JsonValue:
        changed = not missing and index != 3
        one: dict[str, JsonValue] = {
            "file": file,
            "summary": "new()" if index != 3 else "No change report",
            "worktree": f"/trees/m-{index}",
            "branch": f"clavilux/m-{index}",
            "changed": changed,
            "ok": ok and changed,
        }
        if changed:
            one["next"] = (
                "Review and commit the working copy at this path before merging its branch."
            )
        return one

    assert result == [kept(1, "a.py", True), kept(2, "b.py", False), kept(3, "c.py", False)]
    assert sorted(host.trees) == ["m-1", "m-2", "m-3"]
    # Each change and its check work in the one worktree that the script made for the place.
    worked = {
        label: cast(dict[str, JsonValue], options["cwd"])["path"]
        for label, options in zip(host.labels, host.options, strict=True)
        if label != "find"
    }
    files = ["a.py", "b.py", "c.py"]
    expected = {f"change:{file}": f"/trees/m-{index}" for index, file in enumerate(files, 1)}
    if not missing:
        checked = enumerate(files[:2], 1)
        expected |= {f"check:{file}": f"/trees/m-{index}" for index, file in checked}
    assert worked == expected
    assert all("isolation" not in options for options in host.options)


async def test_migration_empty_and_explicit_cap() -> None:
    empty = ExampleHost(lambda label: None)
    assert await empty.run("migrate", {"old": "old", "new": "new"}) == []

    def answer(label: str) -> JsonValue:
        if label == "find":
            return {"places": [{"file": str(index), "what": "old"} for index in range(43)]}
        return None

    capped = ExampleHost(answer)
    result = await capped.run("migrate", {"old": "old", "new": "new"})
    assert result == [
        {
            "file": str(i),
            "worktree": f"/trees/m-{i + 1}",
            "branch": f"clavilux/m-{i + 1}",
            "changed": False,
            "ok": False,
            "summary": "No change report",
        }
        for i in range(40)
    ]
    assert len(capped.labels) == 41
    assert any("3 places are left" in line for line in capped.logs)

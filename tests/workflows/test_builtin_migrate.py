"""The built-in migrate through a real run and real Git: each place is changed and checked in a
worktree that the script made, and nothing depends on a path that an agent names.

Bounds of this file, guessed and not measured:

| bound | value | why |
|-------|-------|-----|
| none  |       | the run waits by the guard of test_worktree_primitives |
"""

from __future__ import annotations

from collections.abc import AsyncIterator
from dataclasses import replace
from pathlib import Path
from typing import cast

import pytest
from pydantic import JsonValue

from clavilux import worktrees
from clavilux.kernel import Context
from clavilux.places import Root
from clavilux.workflows.isolation import Isolation, IsolationUsage
from clavilux.workflows.run import Run
from clavilux.workflows.saved import BUILTIN, scan, script_of
from clavilux.workflows.types import AgentOrder, AgentResult
from support.git_repos import GIT, apart, git, needs_git
from support.workflows import result
from workflows.test_run import Factory
from workflows.test_worktree_primitives import CHAIN, SHORT, Checkouts, aim, ended, place

pytestmark = needs_git

_IDENTITY = ("GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL")


@pytest.fixture
def project(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> Path:
    apart(monkeypatch, tmp_path)
    for variable in (*_IDENTITY, "EMAIL"):
        monkeypatch.delenv(variable, raising=False)
    top = tmp_path / "project"
    top.mkdir()
    git(top, "init", "--quiet")
    for n in range(1, 4):
        (top / f"f{n}.py").write_text("old()\n", encoding="utf-8")
    git(top, "add", "--all")
    git(top, "commit", "--quiet", "-m", "first")
    return top.resolve()


@pytest.fixture
async def factory(ctx: Context, tmp_path: Path, project: Path) -> AsyncIterator[Factory]:
    made = Factory(ctx, tmp_path)
    aim(made, project)
    yield made
    await made.dispose()


def migrate() -> str:
    found = scan(Root(BUILTIN, "builtin", own=True)).workflows
    (workflow,) = [one for one in found if one.name == "migrate"]
    return script_of(workflow).source


def answering(values: dict[str, JsonValue]) -> Checkouts:
    """Answer each agent by its label. A changer that answers changes its file where it works."""

    def work(order: AgentOrder) -> None:
        if order.label.startswith("change:") and values.get(order.label) is not None:
            assert order.cwd is not None
            (Path(order.cwd) / order.label.removeprefix("change:")).write_text(
                "new()\n", encoding="utf-8"
            )

    runner = Checkouts(work)

    def answer(order: AgentOrder) -> AgentResult:
        return replace(result(), value=values.get(order.label))

    runner.answer = answer
    return runner


def migrating(factory: Factory, runner: Checkouts, args: JsonValue) -> Run:
    run = factory.make(migrate(), runner=runner, chain=CHAIN, args=args)
    config = factory.config.model_copy(update={"min_free_bytes": 0})
    runner.isolation = Isolation(lambda cwd: GIT).for_run(
        run.id, config, usage=IsolationUsage(), changed=run.isolation_changed
    )
    run.begin()
    return run


def by_label(runner: Checkouts) -> dict[str, AgentOrder]:
    return {order.label: order for order in runner.orders}


async def test_migrate_changes_each_place_in_a_worktree_and_checks_it(
    factory: Factory, project: Path
) -> None:
    runner = answering(
        {
            "find": {"places": [{"file": f"f{n}.py", "what": "a call"} for n in range(1, 4)]},
            "change:f1.py": {"changed": True, "summary": "renamed"},
            "change:f2.py": {"changed": False, "summary": "nothing to do"},
            "check:f1.py": {"ok": True, "why": "fine"},
        }
    )
    run = migrating(factory, runner, {"old": "old()", "new": "new()", "how": "Rename.", "most": 2})

    end = await ended(run)

    assert end.status == "completed"
    first, second = place(project, "m-1"), place(project, "m-2")
    assert cast(list[dict[str, JsonValue]], end.result) == [
        {
            "file": "f1.py",
            "summary": "renamed",
            "worktree": str(first),
            "branch": f"clavilux/{SHORT}-m-1",
            "changed": True,
            "next": "Review and commit the working copy at this path before merging its branch.",
            "ok": True,
        },
        {
            "file": "f2.py",
            "summary": "nothing to do",
            "worktree": str(second),
            "branch": f"clavilux/{SHORT}-m-2",
            "changed": False,
            "ok": False,
        },
    ]
    assert "1 places are left for a later run: only the first 2 are changed" in (
        run.record.log_tail
    )
    orders = by_label(runner)
    assert set(orders) == {"find", "change:f1.py", "change:f2.py", "check:f1.py"}
    # The changer and the checker of a place work in the one worktree that the script made.
    assert Path(cast(str, orders["change:f1.py"].cwd)) == first
    assert Path(cast(str, orders["check:f1.py"].cwd)) == first
    assert Path(cast(str, orders["change:f2.py"].cwd)) == second
    assert orders["find"].cwd is None
    assert all(order.isolation is None for order in runner.orders)
    assert "Rename." in orders["change:f1.py"].prompt
    assert "worktree" not in orders["change:f1.py"].prompt
    assert f"clavilux/{SHORT}-m-1" in orders["check:f1.py"].prompt
    # The change stays in its worktree for a person to merge; the parent checkout is as it was.
    assert (first / "f1.py").read_text(encoding="utf-8") == "new()\n"
    assert (project / "f1.py").read_text(encoding="utf-8") == "old()\n"
    assert worktrees.registered(first)
    assert worktrees.registered(second)
    assert sorted(one.name for one in run.record.isolation.kept) == [f"{SHORT}-m-1", f"{SHORT}-m-2"]


async def test_migrate_marks_a_change_whose_check_gave_nothing_as_not_ok(
    factory: Factory, project: Path
) -> None:
    runner = answering(
        {
            "find": {"places": [{"file": "f1.py", "what": "a call"}]},
            "change:f1.py": {"changed": True, "summary": "renamed"},
        }
    )
    run = migrating(factory, runner, {"old": "old()", "new": "new()"})

    end = await ended(run)

    assert end.status == "completed"
    assert end.result == [
        {
            "file": "f1.py",
            "summary": "renamed",
            "worktree": str(place(project, "m-1")),
            "branch": f"clavilux/{SHORT}-m-1",
            "changed": True,
            "next": "Review and commit the working copy at this path before merging its branch.",
            "ok": False,
        }
    ]
    assert Path(cast(str, by_label(runner)["check:f1.py"].cwd)) == place(project, "m-1")

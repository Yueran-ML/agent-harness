"""worktree(), merge() and agent(cwd=) through a real run, real Git and the real journal.

Guessed bounds of this file (none is a measurement):

| name | value | what it bounds |
| --- | --- | --- |
| GUARD_SECONDS | 60 | a broken test; a run here starts about a hundred git processes, which a slow
  Windows machine under load may take tens of seconds for. It is not a speed requirement. |
"""

from __future__ import annotations

import asyncio
from collections.abc import AsyncIterator, Callable
from dataclasses import replace
from pathlib import Path
from typing import cast

import pytest
from pydantic import JsonValue

from columbina import worktrees
from columbina.agent import Agent, ContextSource
from columbina.kernel import Context
from columbina.llm.adapters.scripted import Reply
from columbina.sandbox import SANDBOX
from columbina.session import UserMessageEvent
from columbina.workflows.config import Config
from columbina.workflows.isolation import Isolation, IsolationError, IsolationUsage
from columbina.workflows.journal import Replay, read_journal
from columbina.workflows.keys import (
    KEY_VERSION,
    CallContent,
    Keys,
    MergeContent,
    WorktreeContent,
    digest,
)
from columbina.workflows.run import Run
from columbina.workflows.script import parsed
from columbina.workflows.script.syntax import GLOBALS
from columbina.workflows.types import AgentOrder, AgentResult, RunContext, RunEnd, WorktreeNote
from support.git_repos import GIT, apart, git, needs_git
from support.loop import Harness
from workflows.test_agents import bench
from workflows.test_primitives import Answers
from workflows.test_run import Factory
from workflows.test_scheduler import parent

pytestmark = needs_git

GUARD_SECONDS = 60
CHAIN = "wr-20261130T000000-c0ffee01"
SHORT = "c0ffee01"
_IDENTITY = ("GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL")
_HOOKS = (
    "pre-commit",
    "commit-msg",
    "post-commit",
    "pre-merge-commit",
    "post-merge",
    "post-checkout",
    "reference-transaction",
)


@pytest.fixture
def project(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> Path:
    apart(monkeypatch, tmp_path)
    for variable in (*_IDENTITY, "EMAIL"):
        monkeypatch.delenv(variable, raising=False)
    top = tmp_path / "project"
    (top / "src").mkdir(parents=True)
    git(top, "init", "--quiet")
    (top / "src" / "one.py").write_text("old\n", encoding="utf-8")
    git(top, "add", "--all")
    git(top, "commit", "--quiet", "-m", "first")
    return top.resolve()


def aim(factory: Factory, cwd: Path, top: Path | None = None) -> None:
    """Make the run's parent a real checkout: its cwd, its top, and its HEAD as the base."""
    top = cwd if top is None else top
    factory.path = cwd
    factory.parent = replace(
        parent(cwd), cwd=cwd, top=top, common_top=top, base=git(top, "rev-parse", "HEAD")
    )


@pytest.fixture
async def factory(ctx: Context, tmp_path: Path, project: Path) -> AsyncIterator[Factory]:
    made = Factory(ctx, tmp_path)
    aim(made, project)
    yield made
    await made.dispose()


class Checkouts(Answers):
    """Answer every agent at once, after doing its piece of work on disk."""

    def __init__(self, work: Callable[[AgentOrder], None] | None = None) -> None:
        super().__init__()
        self.isolation: Isolation | None = None
        self.work = work

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        if self.work is not None:
            await asyncio.to_thread(self.work, order)
        return await super().run(ctx, order)


def started(
    factory: Factory,
    body: str,
    runner: Checkouts,
    *,
    usage: IsolationUsage | None = None,
    replay: Replay | None = None,
    kept: int = 64,
) -> Run:
    run = factory.make(body, runner=runner, replay=replay, chain=CHAIN)
    config = factory.config.model_copy(update={"min_free_bytes": 0, "kept_worktrees": kept})
    runner.isolation = Isolation(lambda cwd: GIT).for_run(
        run.id, config, usage=usage or IsolationUsage(), changed=run.isolation_changed
    )
    run.begin()
    return run


async def ended(run: Run) -> RunEnd:
    end = await asyncio.wait_for(run.ended(), GUARD_SECONDS)
    await asyncio.wait_for(run.cleaned(), GUARD_SECONDS)
    return end


async def finished(factory: Factory, body: str, runner: Checkouts | None = None) -> RunEnd:
    return await ended(started(factory, body, runner or Checkouts()))


def journal(factory: Factory, run: Run) -> Replay:
    return read_journal(factory.files(run).journal, run.id)


def usage_of(run: Run) -> IsolationUsage:
    record = run.record.isolation
    return IsolationUsage(
        record.calls, record.copied_bytes, tuple(one.runtime() for one in record.kept)
    )


def place(project: Path, name: str) -> Path:
    return project / worktrees.PLACE / f"{SHORT}-{name}"


def writes(name: str, text: str = "new\n") -> Callable[[AgentOrder], None]:
    def work(order: AgentOrder) -> None:
        assert order.cwd is not None
        (Path(order.cwd) / name).write_text(text, encoding="utf-8")

    return work


def parents_of(checkout: Path) -> list[str]:
    return git(checkout, "rev-list", "--parents", "-n", "1", "HEAD").split()[1:]


# Keys and the validator


def test_worktree_and_merge_keys_are_versioned_by_kind_and_hash_what_the_script_asked() -> None:
    made = WorktreeContent("pkg", None)
    joined = MergeContent("c0ffee01-pkg", None)
    assert made.canonical() == '{"base":null,"name":"pkg"}'
    assert joined.canonical() == '{"into":null,"worktree":"c0ffee01-pkg"}'
    assert digest(made).startswith(f"{KEY_VERSION}w:")
    assert digest(joined).startswith(f"{KEY_VERSION}m:")
    assert digest(replace(made, base="main")) != digest(made)
    assert digest(replace(joined, into="c0ffee01-integration")) != digest(joined)
    # The same canonical text as an agent's call can never share a key with it.
    agent = CallContent("p", None, None, None, None, None, (), None)
    assert digest(agent).startswith(f"{KEY_VERSION}:")
    keys = Keys()
    assert keys.key(made) == digest(made) + "#0"
    assert keys.preview(made) == digest(made) + "#1"
    assert keys.key(joined) == digest(joined) + "#0"


def test_the_validator_accepts_worktree_and_merge_as_primitives() -> None:
    assert {"worktree", "merge"} <= GLOBALS
    checked = parsed(
        'META = {"name": "integrate", "description": "Merge each package."}\n'
        "integration = await worktree('integration')\n"
        "package = await worktree('pkg', base='main')\n"
        "await agent('work', cwd=package)\n"
        "return await merge(package, into=integration)\n"
    )
    assert checked.meta.name == "integrate"


# Making worktrees


async def test_the_same_name_and_base_gives_the_same_journaled_worktree_which_stays(
    factory: Factory, project: Path
) -> None:
    run = started(
        factory, "a = await worktree('pkg')\nreturn [a, await worktree('pkg')]", Checkouts()
    )
    end = await ended(run)
    assert end.status == "completed"
    first, second = cast(list[dict[str, JsonValue]], end.result)
    base = factory.parent.base
    assert first == second
    assert first["name"] == f"{SHORT}-pkg"
    assert first["branch"] == f"columbina/{SHORT}-pkg"
    assert first["base"] == first["head"] == base
    path = Path(cast(str, first["path"]))
    assert path == place(project, "pkg")
    # The script owns it: the run's end leaves it where it is, registered and counted.
    assert worktrees.registered(path)
    assert [(one.name, one.kept) for one in run.record.isolation.kept] == [(f"{SHORT}-pkg", True)]
    assert run.rows() == ()
    recorded = journal(factory, run)
    identity = digest(WorktreeContent("pkg", None))
    assert recorded.order == (identity + "#0", identity + "#1")
    for key in recorded.order:
        call = recorded.calls[key]
        assert call.label == "worktree:pkg"
        assert call.ended is not None
        assert (call.ended.outcome, call.ended.value) == ("done", first)


async def test_a_name_already_made_from_another_base_is_refused_and_another_name_is_not(
    factory: Factory, project: Path
) -> None:
    git(project, "commit", "--allow-empty", "--quiet", "-m", "second")
    later = git(project, "rev-parse", "HEAD")
    body = (
        "await worktree('pkg')\n"
        "other = await worktree('other', base='main')\n"
        "try:\n    await worktree('pkg', base='main')\nexcept WorkflowError:\n"
        "    return other\nreturn None"
    )
    run = started(factory, body, Checkouts())
    end = await ended(run)
    assert cast(dict[str, JsonValue], end.result)["base"] == later
    refused = journal(factory, run).calls[digest(WorktreeContent("pkg", "main")) + "#0"]
    assert refused.ended is not None
    assert refused.ended.outcome == "failed"
    assert "give the other base another name" in (refused.ended.reason or "")


@pytest.mark.parametrize(
    ("call", "kind", "message"),
    [
        ("worktree()", "TypeError", "required"),
        ("worktree(1)", "TypeError", "name must be str"),
        ("worktree('')", "WorkflowError", "1 to 31 characters"),
        ("worktree('Big')", "WorkflowError", "1 to 31 characters"),
        ("worktree('x' * 32)", "WorkflowError", "1 to 31 characters"),
        ("worktree('-x')", "WorkflowError", "1 to 31 characters"),
        ("worktree('123')", "WorkflowError", "digits alone"),
        ("worktree('ok', base=1)", "TypeError", "base must be str"),
        ("worktree('ok', base='')", "WorkflowError", "a base is a Git ref"),
        ("worktree('ok', base='-x')", "WorkflowError", "a base is a Git ref"),
        ("worktree('ok', base='a b')", "WorkflowError", "a base is a Git ref"),
        ("worktree('ok', base='r' * 201)", "WorkflowError", "a base is a Git ref"),
        ("worktree('ok', base='no-such-ref')", "WorkflowError", "names no commit"),
        ("merge('pkg')", "WorkflowError", "merge takes a value that worktree() gave, not str"),
        ("merge({'name': 1})", "WorkflowError", "it has no name"),
        ("merge({'name': 'Not A Name'})", "WorkflowError", "it has no name"),
        ("merge({'path': 'x'})", "WorkflowError", "it has no name"),
        ("merge({'name': 'c0ffee01-ghost'})", "WorkflowError", "no worktree that this run"),
        ("agent('x', cwd='.')", "WorkflowError", "cwd= takes a value that worktree() gave"),
        ("agent('x', cwd={'name': 'c0ffee01-001'})", "WorkflowError", "no worktree that this run"),
    ],
)
async def test_bad_worktree_values_and_options_are_script_errors(
    factory: Factory, call: str, kind: str, message: str
) -> None:
    runner = Checkouts()
    end = await finished(factory, f"return await {call}", runner)
    assert end.status == "failed"
    assert kind in (end.detail or "")
    assert message in (end.detail or "")
    assert runner.orders == []


@pytest.mark.parametrize(
    ("call", "message"),
    [
        ("merge(w, into=w)", "into itself"),
        ("merge(w, into='x')", "into= takes a value that worktree() gave"),
        ("agent('x', cwd=w, isolation='worktree')", "leave isolation= out"),
    ],
)
async def test_values_of_worktree_are_checked_where_they_are_used(
    factory: Factory, call: str, message: str
) -> None:
    runner = Checkouts()
    end = await finished(factory, f"w = await worktree('pkg')\nreturn await {call}", runner)
    assert end.status == "failed"
    assert message in (end.detail or "")
    assert runner.orders == []


@pytest.mark.parametrize(
    "call",
    ["worktree('pkg')", "merge({'name': 'c0ffee01-pkg'})", "agent('x', cwd={'name': 'c-p'})"],
)
async def test_a_parent_without_git_has_no_worktrees(factory: Factory, call: str) -> None:
    factory.parent = replace(factory.parent, top=None, base=None)
    runner = Checkouts()
    end = await finished(factory, f"return await {call}", runner)
    assert end.status == "failed"
    assert "no repository of git, so the script cannot have a worktree" in (end.detail or "")
    assert runner.orders == []


@pytest.mark.parametrize("bound", [False, True])
async def test_a_run_without_durable_checkout_records_makes_no_worktree(
    factory: Factory, project: Path, bound: bool
) -> None:
    # A plain runner has no manager; an unbound manager keeps nothing for a resume.
    runner = Checkouts()
    run = factory.make("return await worktree('pkg')", runner=runner, chain=CHAIN)
    if bound:
        runner.isolation = Isolation(lambda cwd: GIT)
    run.begin()
    end = await ended(run)
    assert end.status == "failed"
    assert "keeps no record of worktrees" in (end.detail or "")
    assert not place(project, "pkg").exists()


# Agents in a worktree, and merging


async def test_an_agent_works_in_the_mapped_subdirectory_and_merge_goes_into_the_parent(
    factory: Factory, project: Path
) -> None:
    aim(factory, project / "src", top=project)
    before = git(project, "rev-parse", "HEAD")
    runner = Checkouts(writes("two.py"))
    body = (
        "w = await worktree('pkg')\n"
        "answer = await agent('write the file', cwd=w)\n"
        "return {'answer': answer, 'merged': await merge(w)}"
    )
    run = started(factory, body, runner)
    end = await ended(run)
    assert end.status == "completed"
    path = place(project, "pkg")
    (order,) = runner.orders
    assert order.cwd == str(path / "src")
    assert order.isolation is None
    content = CallContent("write the file", None, None, None, None, None, (), f"{SHORT}-pkg")
    assert order.key == digest(content) + "#0"
    head = git(project, "rev-parse", "HEAD")
    assert end.result == {
        "answer": "write the file",
        "merged": {"merged": True, "head": head, "conflicts": []},
    }
    assert git(project, "show", "HEAD:src/two.py") == "new"
    assert parents_of(project)[0] == before
    assert len(parents_of(project)) == 2
    assert git(project, "log", "-1", "--format=%an %s") == (
        f"Test {SHORT}-pkg: the work of the workflow {run.name} ({run.id})"
    )
    assert git(project, "branch", "--show-current") == "main"
    # The worktree stays with its work committed; the script, not the merge, owns it.
    assert worktrees.registered(path)
    assert git(path, "status", "--porcelain") == ""
    assert run.rows()[0].worktree is None


async def test_a_linked_parent_checkout_receives_the_merge_and_the_main_checkout_does_not(
    factory: Factory, project: Path, tmp_path: Path
) -> None:
    linked = tmp_path / "linked"
    git(project, "worktree", "add", "--quiet", "-b", "linked", str(linked))
    linked = linked.resolve()
    aim(factory, linked)
    factory.parent = replace(factory.parent, common_top=project)
    main = git(project, "rev-parse", "HEAD")
    end = await finished(
        factory,
        "w = await worktree('pkg')\nawait agent('write', cwd=w)\nreturn await merge(w)",
        Checkouts(writes("two.py")),
    )
    assert end.result == {
        "merged": True,
        "head": git(linked, "rev-parse", "HEAD"),
        "conflicts": [],
    }
    assert place(project, "pkg").is_dir()
    assert git(linked, "show", "HEAD:two.py") == "new"
    assert git(project, "rev-parse", "HEAD") == main
    assert git(project, "status", "--porcelain") == ""


async def test_packages_merge_into_an_integration_worktree_which_then_merges_into_the_parent(
    factory: Factory, project: Path
) -> None:
    def work(order: AgentOrder) -> None:
        assert order.cwd is not None
        (Path(order.cwd) / f"{order.label}.txt").write_text(order.label, encoding="utf-8")

    body = (
        "integration = await worktree('integration')\n"
        "results = []\n"
        "for name in ['pkg-a', 'pkg-b']:\n"
        "    package = await worktree(name)\n"
        "    await agent('write ' + name, label=name, cwd=package)\n"
        "    results.append(await merge(package, into=integration))\n"
        "    await agent('check the seam', label='seam-' + name, cwd=integration)\n"
        "results.append(await merge(integration))\n"
        "return results"
    )
    before = git(project, "rev-parse", "HEAD")
    end = await finished(factory, body, Checkouts(work))
    assert end.status == "completed"
    results = cast(list[dict[str, JsonValue]], end.result)
    assert [one["merged"] for one in results] == [True, True, True]
    integration = place(project, "integration")
    log = git(integration, "log", "--format=%s", f"{before}..HEAD").splitlines()
    # The seam check of pkg-a was committed in the integration worktree before pkg-b came in.
    assert f"{SHORT}-integration: the work there before merging {SHORT}-pkg-b" in log
    # The last merge committed the seam check of pkg-b on top of the merge of pkg-b.
    assert results[1]["head"] == git(integration, "rev-parse", "HEAD~1")
    for name in ("pkg-a", "pkg-b", "seam-pkg-a", "seam-pkg-b"):
        assert git(project, "show", f"HEAD:{name}.txt") == name
    assert results[2]["head"] == git(project, "rev-parse", "HEAD")
    assert parents_of(project)[0] == before


async def test_a_conflict_aborts_the_merge_lists_the_files_and_raises_nothing(
    factory: Factory, project: Path
) -> None:
    def work(order: AgentOrder) -> None:
        assert order.cwd is not None
        (Path(order.cwd) / "src" / "one.py").write_text("theirs\n", encoding="utf-8")
        (Path(order.cwd) / "free.py").write_text("free\n", encoding="utf-8")
        # Meanwhile the parent moves on along its branch: allowed, and conflicting.
        (project / "src" / "one.py").write_text("ours\n", encoding="utf-8")
        git(project, "commit", "--quiet", "-am", "ours")

    body = "w = await worktree('pkg')\nawait agent('edit', cwd=w)\nreturn await merge(w)"
    run = started(factory, body, Checkouts(work))
    end = await ended(run)
    assert end.status == "completed"
    assert end.result == {"merged": False, "head": None, "conflicts": ["src/one.py"]}
    ours = git(project, "log", "-1", "--format=%s")
    assert ours == "ours"
    assert git(project, "status", "--porcelain") == ""
    assert not (project / ".git" / "MERGE_HEAD").exists()
    assert not (project / "free.py").exists()
    # The worktree keeps its work, committed, for another try.
    assert git(place(project, "pkg"), "show", "HEAD:src/one.py") == "theirs"
    key = digest(MergeContent(f"{SHORT}-pkg", None)) + "#0"
    ended_line = journal(factory, run).calls[key].ended
    assert ended_line is not None
    assert ended_line.outcome == "done"


@pytest.mark.parametrize(
    ("change", "message"),
    [
        ("branch", "lineage of the parent checkout"),
        ("rewritten", "lineage of the parent checkout"),
        ("dirty", "has uncommitted changes"),
    ],
)
async def test_a_parent_whose_branch_head_or_files_changed_is_not_merged_into(
    factory: Factory, project: Path, change: str, message: str
) -> None:
    def work(order: AgentOrder) -> None:
        writes("two.py")(order)
        if change == "branch":
            git(project, "checkout", "--quiet", "-b", "elsewhere")
        elif change == "rewritten":
            git(project, "commit", "--amend", "--quiet", "-m", "rewritten")
        else:
            (project / "src" / "one.py").write_text("unsaved\n", encoding="utf-8")

    body = "w = await worktree('pkg')\nawait agent('edit', cwd=w)\nreturn await merge(w)"
    end = await finished(factory, body, Checkouts(work))
    assert end.status == "failed"
    assert message in (end.detail or "")
    assert "[merge:" in (end.detail or "")
    assert not (project / "two.py").exists()
    assert not (project / ".git" / "MERGE_HEAD").exists()
    assert place(project, "pkg").is_dir()


@pytest.mark.parametrize(("sandbox", "plan"), [("read-only", False), ("workspace-write", True)])
async def test_a_read_only_or_plan_run_may_make_a_worktree_but_never_merge(
    factory: Factory, project: Path, sandbox: str, plan: bool
) -> None:
    factory.parent = replace(factory.parent, sandbox=sandbox, plan=plan)
    before = git(project, "rev-parse", "HEAD")
    body = (
        "w = await worktree('pkg')\n"
        "try:\n    await merge(w)\nexcept WorkflowError:\n    return 'refused'\nreturn 'merged'"
    )
    run = started(factory, body, Checkouts())
    end = await ended(run)
    assert end.result == "refused"
    assert git(project, "rev-parse", "HEAD") == before
    # Refused before it was issued: nothing of a merge is in the journal.
    assert all(not key.startswith("v1m:") for key in journal(factory, run).calls)


async def test_an_agent_in_a_scripts_worktree_is_told_so_and_keeps_the_parents_ceiling(
    harness: Harness,
) -> None:
    made = await bench(harness, policies=True)
    made.run.parent = replace(made.run.parent, plan=True)
    modes: list[str] = []

    async def inspect(agent: Agent) -> str:
        modes.append(harness.ctx.use(SANDBOX).mode(agent.session))
        return "checked"

    harness.agents.context.add(harness.ctx, "inspect-mode", ContextSource(inspect, 10, "append"))
    shared = harness.cwd / "shared"
    shared.mkdir()
    harness.model.add(Reply(text="answer"))
    result = await made.result(replace(made.order(), cwd=str(shared)))
    assert result.outcome == "done"
    assert result.worktree is None
    assert set(modes) == {"read-only"}
    child = made.run.children[0]
    assert child.spec.cwd == shared.resolve()
    frame = next(
        event.data.message.content[0].text
        for event in child.session.events
        if isinstance(event.data, UserMessageEvent)
        and event.data.source == "context/workflow-agent"
    )
    assert f"a worktree that the script made, at {shared}" in frame
    assert "worktree of your own" not in frame
    # Nothing of the run's isolation finished or removed the script's worktree.
    assert shared.is_dir()


# What Git may run


def hooked(project: Path, marker: Path) -> None:
    hooks = project / ".git" / "hooks"
    hooks.mkdir(exist_ok=True)
    for name in _HOOKS:
        hook = hooks / name
        hook.write_bytes(f"#!/bin/sh\necho {name} >> '{marker.as_posix()}'\n".encode())
        hook.chmod(0o755)


async def test_no_hook_of_the_repository_runs_for_worktree_agents_or_merge(
    factory: Factory, project: Path, tmp_path: Path
) -> None:
    marker = tmp_path / "hooks-ran.txt"
    hooked(project, marker)
    body = "w = await worktree('pkg')\nawait agent('write', cwd=w)\nreturn await merge(w)"
    end = await finished(factory, body, Checkouts(writes("two.py")))
    assert cast(dict[str, JsonValue], end.result)["merged"] is True
    assert not marker.exists()
    # The same hooks do run for an ordinary commit, so their silence above means something.
    git(project, "commit", "--allow-empty", "--quiet", "-m", "control")
    assert "pre-commit" in marker.read_text(encoding="utf-8")


@pytest.mark.parametrize(
    ("setting", "when"),
    [
        ("filter.evil.clean", "worktree"),
        ("filter.evil.smudge", "worktree"),
        ("merge.evil.driver", "merge"),
        ("gpg.program", "merge"),
        ("diff.external", "merge"),
    ],
)
async def test_a_setting_that_would_run_a_host_program_is_refused_before_git_acts(
    factory: Factory, project: Path, tmp_path: Path, setting: str, when: str
) -> None:
    marker = tmp_path / "program-ran.txt"
    command = f"sh -c 'echo ran >> {marker.as_posix()}'"

    def work(order: AgentOrder) -> None:
        writes("two.py")(order)
        git(project, "config", setting, command)

    if when == "worktree":
        git(project, "config", setting, command)
    before = git(project, "rev-parse", "HEAD")
    body = "w = await worktree('pkg')\nawait agent('write', cwd=w)\nreturn await merge(w)"
    end = await finished(factory, body, Checkouts(work))
    assert end.status == "failed"
    assert setting in (end.detail or "")
    assert f"[{when}:" in (end.detail or "")
    assert not marker.exists()
    assert git(project, "rev-parse", "HEAD") == before
    assert place(project, "pkg").exists() is (when == "merge")


async def test_without_a_git_identity_merge_names_git_config_and_changes_nothing(
    factory: Factory, project: Path, tmp_path: Path
) -> None:
    (tmp_path / "gitconfig").write_text("[init]\n\tdefaultBranch = main\n", encoding="utf-8")
    before = git(project, "rev-parse", "HEAD")
    body = "w = await worktree('pkg')\nawait agent('write', cwd=w)\nreturn await merge(w)"
    end = await finished(factory, body, Checkouts(writes("two.py")))
    assert end.status == "failed"
    assert "git config user.name" in (end.detail or "")
    assert git(project, "rev-parse", "HEAD") == before
    path = place(project, "pkg")
    # Nothing was committed with an invented identity: the work is still uncommitted.
    assert git(path, "status", "--porcelain") == "?? two.py"
    assert git(path, "rev-parse", "HEAD") == before


# Resume


async def test_a_resume_reuses_recorded_worktree_and_merge_values_without_acting_again(
    factory: Factory, project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    body = "w = await worktree('pkg')\nawait agent('write', cwd=w)\nreturn [w, await merge(w)]"
    first = started(factory, body, Checkouts(writes("two.py")))
    before = await ended(first)
    assert before.status == "completed"

    def refused(*args: object, **kwargs: object) -> object:
        raise AssertionError("a recorded worktree operation was done again")

    monkeypatch.setattr(worktrees, "made", refused)
    monkeypatch.setattr(worktrees, "merged_into", refused)
    runner = Checkouts()
    second = started(factory, body, runner, usage=usage_of(first), replay=journal(factory, first))
    after = await ended(second)
    assert after.result == before.result
    assert runner.orders == []
    recorded = journal(factory, second)
    assert all(call.ended is not None for call in recorded.calls.values())
    assert {call.ended.taken_from for call in recorded.calls.values() if call.ended} == {first.id}


async def test_a_diverged_resume_gives_the_same_worktree_by_its_name_and_base(
    factory: Factory, project: Path
) -> None:
    first = started(factory, "return await worktree('pkg')", Checkouts())
    made = cast(dict[str, JsonValue], (await ended(first)).result)
    runner = Checkouts(writes("two.py"))
    # A new agent first: the prefix ends, so worktree() runs live and finds its own.
    body = "await agent('new first', cwd=await worktree('scratch'))\nreturn await worktree('pkg')"
    second = started(factory, body, runner, usage=usage_of(first), replay=journal(factory, first))
    again = cast(dict[str, JsonValue], (await ended(second)).result)
    assert again == made
    names = sorted(one.name for one in second.record.isolation.kept)
    assert names == [f"{SHORT}-pkg", f"{SHORT}-scratch"]


async def test_a_failed_merge_ends_reuse_and_runs_again_on_resume(
    factory: Factory, project: Path
) -> None:
    def dirty(order: AgentOrder) -> None:
        writes("two.py")(order)
        (project / "src" / "one.py").write_text("unsaved\n", encoding="utf-8")

    body = (
        "w = await worktree('pkg')\nawait agent('write', cwd=w)\n"
        "try:\n    return await merge(w)\nexcept WorkflowError:\n    return 'refused'"
    )
    first = started(factory, body, Checkouts(dirty))
    assert (await ended(first)).result == "refused"
    git(project, "checkout", "--quiet", "--", "src/one.py")
    second = started(
        factory, body, Checkouts(), usage=usage_of(first), replay=journal(factory, first)
    )
    end = await ended(second)
    assert cast(dict[str, JsonValue], end.result)["merged"] is True
    assert git(project, "show", "HEAD:two.py") == "new"
    recorded = journal(factory, second)
    merge_key = digest(MergeContent(f"{SHORT}-pkg", None)) + "#0"
    merged = recorded.calls[merge_key].ended
    assert merged is not None
    assert merged.taken_from is None


# The manager and Git functions underneath


def manager(
    tmp_path: Path, *, changed: Callable[[IsolationUsage], None] | None = None, kept: int = 64
) -> Isolation:
    config = Config(home=tmp_path / "home", min_free_bytes=0, kept_worktrees=kept)
    return Isolation(lambda cwd: GIT).for_run(
        CHAIN, config, changed=changed or (lambda usage: None)
    )


async def test_the_manager_refuses_unrecorded_broken_full_or_unregistered_worktrees(
    project: Path, tmp_path: Path
) -> None:
    base = git(project, "rev-parse", "HEAD")
    with pytest.raises(IsolationError, match="records its checkouts"):
        await Isolation(lambda cwd: GIT).opened(project, f"{SHORT}-pkg", base)
    full = manager(tmp_path, kept=1)
    note = await full.opened(project, f"{SHORT}-pkg", base)
    assert note.kept
    assert note.head == base
    with pytest.raises(IsolationError, match="already retains 1 worktrees"):
        await full.opened(project, f"{SHORT}-other", base)
    with pytest.raises(IsolationError, match="names no commit"):
        await full.opened(project, f"{SHORT}-pkg", "no-such-ref")
    # A worktree that Git no longer registers is not given again.
    git(project, "worktree", "remove", "--force", note.path)
    with pytest.raises(IsolationError, match="not the registered worktree"):
        await full.opened(project, f"{SHORT}-pkg", base)

    def failing(usage: IsolationUsage) -> None:
        raise OSError("the disk is full")

    broken = manager(tmp_path, changed=failing)
    with pytest.raises(IsolationError, match="could not be recorded"):
        await broken.opened(project, f"{SHORT}-new", base)
    with pytest.raises(IsolationError, match="no worktree can be made"):
        await broken.opened(project, f"{SHORT}-new", base)


async def test_only_a_scripts_own_named_worktrees_count_as_owned(tmp_path: Path) -> None:
    agent = WorktreeNote(f"{SHORT}-001", f"columbina/{SHORT}-001", "/a", "b", None, True)
    running = WorktreeNote(f"{SHORT}-pkg", f"columbina/{SHORT}-pkg", "/p", "b", None, False)
    owned = WorktreeNote(f"{SHORT}-ok", f"columbina/{SHORT}-ok", "/o", "b", "b", True)
    isolation = Isolation(lambda cwd: GIT).for_run(
        CHAIN,
        Config(home=tmp_path),
        usage=IsolationUsage(kept=(agent, running, owned)),
        changed=lambda usage: None,
    )
    assert isolation.durable
    assert not Isolation(lambda cwd: GIT).durable
    assert isolation.owned(f"{SHORT}-ok") == owned
    for name in (f"{SHORT}-001", f"{SHORT}-pkg", "nodash", f"{SHORT}-ghost"):
        with pytest.raises(IsolationError, match="no worktree that this run's script made"):
            isolation.owned(name)


async def test_the_manager_turns_git_refusals_of_a_merge_into_isolation_errors(
    project: Path, tmp_path: Path
) -> None:
    isolation = manager(tmp_path)
    base = git(project, "rev-parse", "HEAD")
    note = await isolation.opened(project, f"{SHORT}-pkg", base)
    (project / "dirty.txt").write_text("x", encoding="utf-8")
    with pytest.raises(IsolationError, match="has uncommitted changes"):
        await isolation.merged(note.name, None, project, message="m")
    with pytest.raises(IsolationError, match="no worktree that this run's script made"):
        await isolation.merged(f"{SHORT}-ghost", None, project, message="m")
    with pytest.raises(IsolationError, match="no worktree that this run's script made"):
        await isolation.merged(note.name, f"{SHORT}-ghost", project, message="m")


def test_commit_of_refuses_what_is_no_ref_of_a_commit(project: Path) -> None:
    assert GIT is not None
    assert worktrees.commit_of(GIT, project / "src", "main") == git(project, "rev-parse", "HEAD")
    for ref in ("", "-x", "a b", "no-such-ref"):
        with pytest.raises(worktrees.WorktreeError):
            worktrees.commit_of(GIT, project, ref)


def test_identity_is_what_the_user_set_and_never_an_invented_one(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    assert GIT is not None
    assert worktrees.identified(GIT, project)
    (tmp_path / "gitconfig").write_text("[user]\n\tname = Only A Name\n", encoding="utf-8")
    assert not worktrees.identified(GIT, project)
    monkeypatch.setenv("GIT_AUTHOR_NAME", "Env")
    monkeypatch.setenv("GIT_AUTHOR_EMAIL", "env@example.com")
    monkeypatch.setenv("GIT_COMMITTER_NAME", "Env")
    monkeypatch.setenv("GIT_COMMITTER_EMAIL", "env@example.com")
    assert worktrees.identified(GIT, project)


def made(project: Path, name: str) -> Path:
    assert GIT is not None
    return worktrees.made(GIT, project, f"{SHORT}-{name}").path


def merge_of(source: Path, target: Path | None, project: Path) -> worktrees.Merge:
    assert GIT is not None
    return worktrees.merged_into(GIT, source, target, parent=project, message="merge it")


def test_merged_into_refuses_checkouts_that_are_not_the_recorded_or_owned_ones(
    project: Path, tmp_path: Path
) -> None:
    source, other = made(project, "a"), made(project, "b")
    with pytest.raises(worktrees.WorktreeError, match="not a registered task worktree"):
        merge_of(project, None, project)
    for target in (project, source):
        with pytest.raises(worktrees.WorktreeError, match="not another registered task worktree"):
            merge_of(source, target, project)
    linked = tmp_path / "linked"
    git(project, "worktree", "add", "--quiet", "-b", "linked", str(linked))
    with pytest.raises(worktrees.WorktreeError, match="is not this run's checkout"):
        merge_of(source, None, linked.resolve())
    git(other, "checkout", "--quiet", "-b", "moved")
    with pytest.raises(worktrees.WorktreeError, match="no longer on its branch"):
        merge_of(source, other, project)
    git(source, "checkout", "--quiet", "--detach")
    with pytest.raises(worktrees.WorktreeError, match="on no branch of its own"):
        merge_of(source, None, project)
    member = Path(git(project, "rev-parse", "--git-common-dir"))
    record = (project / member if not member.is_absolute() else member) / "worktrees"
    (record / source.name / "columbina-parent.json").unlink()
    with pytest.raises(worktrees.WorktreeError, match="parent record of"):
        merge_of(source, None, project)


def test_merged_into_refuses_a_target_that_moves_while_the_merge_is_prepared(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    source = made(project, "a")
    (source / "two.py").write_text("two\n", encoding="utf-8")
    committed = worktrees.committed

    def racing(program: str, path: Path, message: str) -> str | None:
        done = committed(program, path, message)
        if path == source:
            git(project, "commit", "--allow-empty", "--quiet", "-m", "meanwhile")
        return done

    monkeypatch.setattr(worktrees, "committed", racing)
    with pytest.raises(worktrees.WorktreeError, match="changed while the merge was prepared"):
        merge_of(source, None, project)
    assert git(project, "log", "-1", "--format=%s") == "meanwhile"


TriedFunction = Callable[..., tuple[bool, str, str]]


@pytest.mark.parametrize(
    ("failing", "message"),
    [
        (("merge", "--no-ff"), "was not merged into"),
        (("merge", "--abort"), "could not be aborted"),
    ],
)
def test_merged_into_reports_a_merge_or_an_abort_that_git_refuses(
    project: Path, monkeypatch: pytest.MonkeyPatch, failing: tuple[str, str], message: str
) -> None:
    source = made(project, "a")
    (source / "src" / "one.py").write_text("theirs\n", encoding="utf-8")
    if failing[1] == "--abort":
        (project / "src" / "one.py").write_text("ours\n", encoding="utf-8")
        git(project, "commit", "--quiet", "-am", "ours")
    tried = cast(TriedFunction, vars(worktrees)["_tried"])

    def refusing(program: str, where: Path, *arguments: str) -> tuple[bool, str, str]:
        if arguments[:2] == failing:
            return False, "", "refused for the test"
        return tried(program, where, *arguments)

    monkeypatch.setattr(worktrees, "_tried", refusing)
    with pytest.raises(worktrees.WorktreeError, match=message):
        merge_of(source, None, project)

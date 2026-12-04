"""The workflows plugin, loaded for real among the services it binds, through real turns."""

from __future__ import annotations

import asyncio
import contextlib
import json
import os
import sys
from collections.abc import Callable
from pathlib import Path
from types import ModuleType
from typing import Any

import pytest

import columbina.approval
import columbina.fs
import columbina.lsp
import columbina.permissions
import columbina.sandbox
import columbina.skills
import columbina.subagents
import columbina.workflows
import columbina.workflows.service
from columbina.agent import AGENTS, Agent, CancelCause, ContextSource
from columbina.builtin_tools import read, write
from columbina.fs import FS
from columbina.kernel import Fiber, FiberState
from columbina.llm import LLM, ToolCallBlock, Usage
from columbina.llm.adapters.scripted import Call, Reply
from columbina.lsp import LSP
from columbina.permissions import PERMISSIONS
from columbina.prices import SpentElsewhereEvent
from columbina.session import (
    SESSION_EVENT,
    SESSIONS,
    AsideEvent,
    Committed,
    Session,
    ToolResultEvent,
    TurnEndEvent,
    UserMessageEvent,
)
from columbina.skills import SKILLS
from columbina.subagents import SUBAGENTS
from columbina.tools import TOOLS, ToolOutcome, ToolRun
from columbina.workflows import (
    OPTIONAL,
    WORKFLOW_EVENTS,
    WORKFLOWS,
    RunError,
    StartRequest,
    Workflows,
    git_program,
)
from columbina.workflows.agents import WorkflowAgents
from columbina.workflows.events import WorkflowEndedEvent, WorkflowStartedEvent
from columbina.workflows.isolation import IsolationUsage
from columbina.workflows.mode import SKILL_DIRECTORY
from columbina.workflows.records import RunFiles, RunStore
from columbina.workflows.run import Run
from columbina.workflows.types import AgentOrder, AgentResult, AgentRunner, RunContext, RunSource
from support.links import link_directory, unlink_directory
from support.loop import Harness, idle
from support.workflows import FakeRunner, script
from workflows.test_records import sample

# Guessed bounds, not product requirements.
GUARD_SECONDS = 5  # guess: how long a broken test may wait for a rendezvous before it fails

SECURITY: tuple[ModuleType, ...] = (
    columbina.fs,
    columbina.sandbox,
    columbina.approval,
    columbina.permissions,
)
OPTIONAL_PLUGINS: tuple[ModuleType, ...] = (
    *SECURITY,
    columbina.skills,
    columbina.subagents,
    columbina.lsp,
)
SOURCE = 'META = {"name": "review", "description": "Review a change."}\nreturn args\n'
ASKING = (
    'META = {"name": "review", "description": "Review a change."}\n'
    'return await agent("Find the answer", schema={"type": "object", '
    '"properties": {"answer": {"type": "integer"}}, "required": ["answer"]})\n'
)
DELEGATING = (
    'META = {"name": "find", "description": "Find something."}\n'
    'return await agent("Find", label="finder")\n'
)
FIXED_RUN = "wr-20261204T000000-c0ffee00"
USED = Usage(input_tokens=20, output_tokens=5)
WINDOWS = sys.platform == "win32"


def config(harness: Harness, **changes: object) -> dict[str, object]:
    return {
        "home": harness.cwd.parent / "runs",
        "background": False,
        "consent": False,
        "approvals": "never",
        **changes,
    }


async def loaded(harness: Harness, **changes: object) -> tuple[Fiber, Workflows]:
    fiber = harness.ctx.plugin(columbina.workflows, config(harness, **changes))
    await fiber
    return fiber, harness.ctx.use(WORKFLOWS)


async def plugins(harness: Harness, *modules: ModuleType) -> None:
    for module in modules:
        await harness.ctx.plugin(module)


async def call(harness: Harness, session: Session, name: str, **arguments: object) -> ToolOutcome:
    call_id = f"call-{len(session.events)}"
    return await harness.tools.run(
        harness.ctx,
        ToolCallBlock(call_id=call_id, name=name, arguments=json.dumps(arguments)),
        ToolRun(call_id, harness.cwd, session),
    )


async def code_of(harness: Harness, session: Session, name: str, **arguments: object) -> str | None:
    outcome = await call(harness, session, name, **arguments)
    return None if outcome.error is None else outcome.error.code


def artifact(store: RunStore, cwd: Path, parent: str, *, suffix: str = "12345678") -> RunFiles:
    record = sample(cwd, suffix).model_copy(update={"parent_session": parent})
    return store.create(record, SOURCE, {"answer": 42})


async def until(predicate: Callable[[], bool]) -> None:
    async with asyncio.timeout(GUARD_SECONDS):
        while not predicate():  # noqa: ASYNC110 - real tasks and threads move on their own
            await asyncio.sleep(0)


def runner_for_every_run(monkeypatch: pytest.MonkeyPatch, runner: AgentRunner) -> None:
    def for_run(
        self: WorkflowAgents,
        run_id: str,
        *,
        usage: IsolationUsage,
        changed: Callable[[IsolationUsage], None],
        name: str | None = None,
    ) -> AgentRunner:
        return runner

    monkeypatch.setattr(WorkflowAgents, "for_run", for_run)


def bindings(harness: Harness) -> dict[str, bool]:
    """Which entries of this plugin each optional service holds."""
    fs = harness.ctx.use(FS)
    permissions = harness.ctx.use(PERMISSIONS)
    return {
        "artifact grant": "workflows" in fs.grants,
        "child read grant": "workflow-agent-reads" in fs.grants,
        "child read roots": "workflow-read-roots" in fs.restrictions,
        "consent": "workflows" in permissions.consents,
        "captured read grant": "workflows" in permissions.lease_read_grants,
        "read roots adapter": "workflow-read-roots" in permissions.lease_adapters,
        "packaged skill": harness.ctx.use(SKILLS).packaged.get("workflows") == SKILL_DIRECTORY,
        "framer": "workflows" in harness.ctx.use(SUBAGENTS).framers,
        "withheld servers": "workflows" in harness.ctx.use(LSP).withheld,
    }


def ended_turns(agent: Agent) -> int:
    return sum(isinstance(event.data, TurnEndEvent) for event in agent.session.events)


def said_by(agent: Agent, source: str) -> list[str]:
    return [
        event.data.message.content[0].text
        for event in agent.session.events
        if isinstance(event.data, UserMessageEvent) and event.data.source == source
    ]


def program_in(directory: Path) -> Path:
    directory.mkdir(parents=True, exist_ok=True)
    program = directory / ("git.exe" if WINDOWS else "git")
    program.write_bytes(b"")
    program.chmod(0o755)
    return program


class Lingering:
    """A runner whose one agent ends only when the test lets it, once it has been stopped."""

    def __init__(self) -> None:
        self.entered = asyncio.Event()
        self.stopping = asyncio.Event()
        self.let_go = asyncio.Event()

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        await ctx.gate(order.key)
        ctx.started(order.key, "child-0", ctx.parent.cwd, None, "fake")
        self.entered.set()
        try:
            await asyncio.Event().wait()
        except asyncio.CancelledError:
            self.stopping.set()
            await self.let_go.wait()
        usage, money, unpriced = ctx.spent_of(order.key)
        return AgentResult(
            "stopped",
            None,
            usage,
            money,
            unpriced,
            0,
            "stopped",
            "child-0",
            str(ctx.parent.cwd),
            None,
            (),
        )


# What the plugin needs, and what it adds


async def test_the_plugin_waits_for_the_core_services_alone(harness: Harness) -> None:
    fiber, service = await loaded(harness)

    assert columbina.workflows.inject == (AGENTS, SESSIONS, TOOLS, LLM)
    assert fiber.state is FiberState.ACTIVE
    assert harness.ctx.get(FS) is None
    assert harness.ctx.get(PERMISSIONS) is None
    assert harness.ctx.get(SKILLS) is None
    assert harness.ctx.get(SUBAGENTS) is None
    assert harness.ctx.get(LSP) is None
    assert service.config.background is False
    assert harness.tools.visible() == frozenset({"workflow"})
    assert harness.tools.registry["structured_output"].hidden
    context = harness.agents.context
    assert [(context[name].order, context[name].kind) for name in (OPTIONAL, "workflow-agent")] == [
        (0, "note"),
        (110, "append"),
    ]
    assert (context["ultracode"].order, context["ultracode"].kind) == (165, "append")
    assert {kind.event_type for kind in WORKFLOW_EVENTS} <= set(harness.sessions.kinds)
    assert {kind.event_type for kind in WORKFLOW_EVENTS} == {
        "workflow/started",
        "workflow/ended",
        "workflow/agent",
        "workflow/usage",
    }


@pytest.mark.parametrize("reverse", [False, True], ids=["in-order", "reversed"])
@pytest.mark.parametrize("position", [0, 4, 7], ids=["first", "between", "last"])
async def test_every_optional_service_holds_its_entries_before_the_first_context_of_a_turn(
    harness: Harness, position: int, reverse: bool
) -> None:
    order: list[ModuleType] = list(OPTIONAL_PLUGINS)
    if reverse:
        order.reverse()
    order.insert(position, columbina.workflows)
    for module in order:
        harness.ctx.plugin(module, config(harness) if module is columbina.workflows else None)
    await harness.ctx.settled()
    assert all(fiber.state is FiberState.ACTIVE for fiber in harness.ctx.fibers())
    seen: list[dict[str, bool]] = []

    async def look(agent: Agent) -> str | None:
        seen.append(bindings(harness))
        return None

    harness.agents.context.add(harness.ctx, "look", ContextSource(look, 1, "note"))
    parent = await harness.agent(Reply(text="Ready."))
    parent.followup("Hello.")
    await idle(parent)

    assert seen
    assert seen[0] == dict.fromkeys(seen[0], True)
    (skills,) = said_by(parent, "context/skills")
    assert "- workflow-authoring: How to write a script for the tool workflow" in skills
    # Binding again changes nothing: every entry of this instance is there once already.
    service = harness.ctx.use(WORKFLOWS)
    for _ in range(3):
        service.bind_optional()
    assert bindings(harness) == seen[0]


async def test_a_service_loaded_again_gets_the_entries_of_the_running_instance_by_the_next_turn(
    harness: Harness,
) -> None:
    await loaded(harness)
    first = harness.ctx.plugin(columbina.skills)
    await first
    old = harness.ctx.use(SKILLS)
    # Nothing binds while a plugin merely loads: the next turn does, before it reads skills.
    assert "workflows" not in old.packaged
    parent = await harness.agent(Reply(text="One."), Reply(text="Two."))
    parent.followup("One.")
    await idle(parent)
    assert old.packaged["workflows"] == SKILL_DIRECTORY
    await first.dispose()
    second = harness.ctx.plugin(columbina.skills)
    await second
    current = harness.ctx.use(SKILLS)
    assert current is not old
    assert "workflows" not in current.packaged

    parent.followup("Two.")
    await idle(parent)

    assert current.packaged["workflows"] == SKILL_DIRECTORY
    assert all("workflow-authoring" in told for told in said_by(parent, "context/skills"))


async def test_unloading_removes_every_entry_and_loading_again_binds_a_new_instance(
    harness: Harness,
) -> None:
    await plugins(harness, *OPTIONAL_PLUGINS)
    fiber, service = await loaded(harness)
    assert set(bindings(harness).values()) == {True}

    await fiber.dispose()

    assert harness.ctx.get(WORKFLOWS) is None
    assert set(bindings(harness).values()) == {False}
    assert {"workflow", "structured_output"}.isdisjoint(harness.tools.registry)
    assert {OPTIONAL, "workflow-agent", "ultracode"}.isdisjoint(harness.agents.context)
    assert {kind.event_type for kind in WORKFLOW_EVENTS}.isdisjoint(harness.sessions.kinds)
    _, replacement = await loaded(harness)
    assert replacement is not service
    assert set(bindings(harness).values()) == {True}


# What needs a service that is not there


@pytest.mark.parametrize("present", [(), SECURITY[:3]], ids=["nothing", "no-permissions"])
async def test_without_the_permissions_a_start_is_refused_by_name_and_nothing_waits(
    harness: Harness, present: tuple[ModuleType, ...]
) -> None:
    await plugins(harness, *present)
    fiber, service = await loaded(harness)
    parent = await harness.agent()
    service.adopted(parent)

    outcome = await call(harness, parent.session, "workflow", script=SOURCE)
    with pytest.raises(RunError) as refused:
        await service.start(
            parent, StartRequest(script(SOURCE), RunSource("inline", None, None, True), None)
        )

    assert fiber.state is FiberState.ACTIVE
    assert outcome.error is not None
    assert outcome.error.code == "WORKFLOW_UNAVAILABLE"
    assert refused.value.tool_code == "WORKFLOW_UNAVAILABLE"
    assert service.live() == ()


# Runs through the plugin


async def test_a_parent_turn_runs_a_structured_child_without_skills_or_subagents(
    harness: Harness,
) -> None:
    await plugins(harness, *SECURITY)
    _, service = await loaded(harness)
    parent = await harness.agent(
        Reply(calls=(Call(name="workflow", arguments={"script": ASKING}, call_id="start"),)),
        Reply(calls=(Call(name="structured_output", arguments={"answer": 42}, call_id="answer"),)),
        Reply(text="The answer is 42."),
    )
    service.adopted(parent)

    parent.followup("Use a workflow to find the answer.")
    await idle(parent)

    events = [event.data for event in parent.session.events]
    (result,) = (data for data in events if isinstance(data, ToolResultEvent))
    assert result.error is None
    # The value is told as escaped data inside the notice, never as words of the user.
    assert '\\"answer\\":42' in result.message.content[0].text
    assert sum(isinstance(data, WorkflowStartedEvent) for data in events) == 1
    assert sum(isinstance(data, WorkflowEndedEvent) for data in events) == 1
    assert sum(isinstance(data, AsideEvent) and data.purpose == "workflow" for data in events) == 1
    # Without the prices nothing declares what money was spent elsewhere.
    assert not any(isinstance(data, SpentElsewhereEvent) for data in events)
    # A foreground run answers in the tool's result alone: nothing more is said to the parent.
    assert said_by(parent, "workflow") == []
    assert list(harness.agents.live) == [parent.id]
    assert service.live() == ()
    assert harness.model.remaining == 0


async def test_a_background_run_of_the_fake_runner_is_told_to_its_parent_when_it_ends(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    fake = FakeRunner()
    runner_for_every_run(monkeypatch, fake)
    await plugins(harness, *SECURITY)
    _, service = await loaded(harness, background=True)
    parent = await harness.agent(
        Reply(calls=(Call(name="workflow", arguments={"script": DELEGATING}, call_id="start"),)),
        Reply(text="It runs."),
        Reply(text="It found what it was to find."),
    )
    service.adopted(parent)
    parent.followup("Start a workflow.")
    await idle(parent)
    (run,) = service.live()
    (started,) = (
        event.data for event in parent.session.events if isinstance(event.data, ToolResultEvent)
    )
    assert run.id in started.message.content[0].text
    order = await asyncio.wait_for(fake.entered.get(), GUARD_SECONDS)

    fake.release(order.key)
    await until(lambda: ended_turns(parent) == 2)
    await idle(parent)

    assert (order.prompt, order.label) == ("Find", "finder")
    (notice,) = said_by(parent, "workflow")
    assert run.id in notice
    assert "untrusted" in notice.lower()
    kinds = [type(event.data) for event in parent.session.events]
    assert kinds.count(WorkflowStartedEvent) == kinds.count(WorkflowEndedEvent) == 1
    told = next(
        index
        for index, event in enumerate(parent.session.events)
        if isinstance(event.data, UserMessageEvent) and event.data.source == "workflow"
    )
    # What the run cost is in the log before the parent reads of its end.
    assert kinds.index(WorkflowEndedEvent) < told
    assert service.live() == ()
    assert harness.model.remaining == 0


async def test_unloading_stops_a_live_run_and_waits_until_its_agent_has_let_go(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    lingering = Lingering()
    runner_for_every_run(monkeypatch, lingering)
    await plugins(harness, *OPTIONAL_PLUGINS)
    fiber, service = await loaded(harness, background=True)
    parent = await harness.agent(
        Reply(calls=(Call(name="workflow", arguments={"script": DELEGATING}, call_id="start"),)),
        Reply(text="It runs."),
    )
    service.adopted(parent)
    parent.followup("Start a workflow.")
    await idle(parent)
    await asyncio.wait_for(lingering.entered.wait(), GUARD_SECONDS)
    (run,) = service.live()
    files = RunStore(service.config.home).files(harness.cwd, run.id)

    closing = asyncio.create_task(fiber.dispose())
    await asyncio.wait_for(lingering.stopping.wait(), GUARD_SECONDS)
    await asyncio.sleep(0)

    # The run is being cleaned up: what it was started with is all still there.
    assert not closing.done()
    assert "workflow" in harness.tools.registry
    assert set(bindings(harness).values()) == {True}
    lingering.let_go.set()
    await asyncio.wait_for(closing, GUARD_SECONDS)
    record = RunStore(service.config.home).read(files)
    assert (record.status, record.stop_cause) == ("stopped", "process")
    assert record.notice is not None
    assert record.notice.delivered
    assert set(bindings(harness).values()) == {False}
    assert "workflow" not in harness.tools.registry
    # A run that the program stopped opens no new turn of its parent.
    assert ended_turns(parent) == 1


async def test_one_agent_that_cannot_be_set_up_fails_alone_and_its_run_goes_on(
    harness: Harness,
) -> None:
    await plugins(harness, *SECURITY)
    _, service = await loaded(harness)
    two = (
        'META = {"name": "two", "description": "Ask two agents."}\n'
        'first = await agent("Read the notes", label="reader", read=["missing-notes.txt"])\n'
        'second = await agent("Answer", label="answerer")\n'
        "return [first, second]\n"
    )
    parent = await harness.agent(
        Reply(calls=(Call(name="workflow", arguments={"script": two}, call_id="start"),)),
        Reply(text="the answer"),
        Reply(text="One agent could not start."),
        session_id="parent",
    )
    service.adopted(parent)

    parent.followup("Use a workflow.")
    await idle(parent)

    events = [event.data for event in parent.session.events]
    (started,) = (data for data in events if isinstance(data, WorkflowStartedEvent))
    store = RunStore(service.config.home)
    files = store.files(harness.cwd, started.run_id)
    record = store.read(files)
    assert record.status == "completed-with-failures"
    assert [(row.label, row.state) for row in record.agents] == [
        ("reader", "failed"),
        ("answerer", "done"),
    ]
    assert "does not exist" in (record.agents[0].why or "")
    assert json.loads(files.result.read_text(encoding="utf-8")) == [None, "the answer"]
    assert harness.model.remaining == 0


# A person's words to an agent at work


STEERED = "Look at the tests as well."


def say(service: Workflows, run_id: str, key: str) -> RunError | None:
    """Tell an agent of a run what a person says, and return why it was refused, if it was."""
    try:
        service.steer(run_id, key, STEERED)
    except RunError as error:
        return error
    return None


def done_with(refusal: RunError | None) -> None:
    assert refusal is not None
    assert refusal.code == "RUN_STATE"
    assert str(refusal) == (
        "[finder] has no live agent in this process, or its agent has done its work"
    )


async def test_a_person_reaches_a_working_agent_and_not_one_whose_turns_are_over(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    await plugins(harness, *SECURITY)
    _, service = await loaded(harness)
    parent = await harness.agent(
        Reply(calls=(Call(name="workflow", arguments={"script": DELEGATING}, call_id="start"),)),
        # Usage is told, or the run would hold its agent before a second request of one chain.
        Reply(text="Half of it.", usage=USED, hold=True),
        Reply(text="All of it, with the tests.", usage=USED, when=STEERED),
        Reply(text="It found it."),
    )
    service.adopted(parent)
    turns = WorkflowAgents._turns  # pyright: ignore[reportPrivateUsage]
    late: list[RunError | None] = []

    async def over(self: WorkflowAgents, active: Any) -> None:
        await turns(self, active)
        # Its turns are over and its row still runs: the run has not taken its result yet.
        (run,) = service.live()
        late.append(say(service, run.id, run.rows()[0].key))

    monkeypatch.setattr(WorkflowAgents, "_turns", over)
    parent.followup("Start a workflow.")
    await asyncio.wait_for(harness.model.held(), GUARD_SECONDS)
    (run,) = service.live()
    (row,) = run.rows()
    assert say(service, run.id, row.key) is None
    harness.model.release()
    await idle(parent)

    (refusal,) = late
    done_with(refusal)
    files = RunStore(service.config.home).files(harness.cwd, run.id)
    assert json.loads(files.result.read_text(encoding="utf-8")) == "All of it, with the tests."
    assert [line for line in run.log_lines() if "the user said" in line] == [
        f"[finder] the user said: {STEERED}"
    ]
    # The words that came too late asked the model nothing.
    assert len(harness.model.requests) == 4
    assert harness.model.remaining == 0


@pytest.mark.parametrize(("how", "cause"), [("skipped", "parent"), ("out of time", "budget")])
async def test_a_person_does_not_reach_an_agent_whose_turn_its_run_cancels(
    harness: Harness, monkeypatch: pytest.MonkeyPatch, how: str, cause: CancelCause
) -> None:
    await plugins(harness, *SECURITY)
    # A working time this short only makes the run give its agent up; nothing waits for it.
    _, service = await loaded(harness, **({"agent_seconds": 0.02} if how == "out of time" else {}))
    parent = await harness.agent(
        Reply(calls=(Call(name="workflow", arguments={"script": DELEGATING}, call_id="start"),)),
        Reply(text="Half of it.", hold=True),
        Reply(text="It did not find it."),
    )
    service.adopted(parent)
    kind = type(parent)
    cancel = kind.cancel
    late: list[RunError | None] = []
    runs: list[Run] = []

    def cancelled(self: Agent, why: CancelCause = "user", *, keep_inbox: bool = False) -> None:
        if self is not parent and why == cause and not late:
            # The run has given the agent up, and its turn is cancelled right after this.
            (run,) = service.live()
            runs.append(run)
            late.append(say(service, run.id, run.rows()[0].key))
        cancel(self, why, keep_inbox=keep_inbox)

    monkeypatch.setattr(kind, "cancel", cancelled)
    parent.followup("Start a workflow.")
    if how == "skipped":
        await asyncio.wait_for(harness.model.held(), GUARD_SECONDS)
        (run,) = service.live()
        service.skip(run.id, run.rows()[0].key)
    await idle(parent)

    (refusal,) = late
    done_with(refusal)
    (run,) = runs
    assert not any("the user said" in line for line in run.log_lines())
    assert len(harness.model.requests) == 3
    assert harness.model.remaining == 0


class BreaksWhenStopped:
    """A runner whose one agent fails inside the runner itself once the run is stopped."""

    def __init__(self) -> None:
        self.entered = asyncio.Event()

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        await ctx.gate(order.key)
        ctx.started(order.key, "child-0", ctx.parent.cwd, None, "fake")
        self.entered.set()
        with contextlib.suppress(asyncio.CancelledError):
            await asyncio.Event().wait()
        raise RuntimeError("the runner broke while it stopped")


@pytest.mark.parametrize("cause", ["user", "process"])
async def test_a_stop_whose_cleanup_a_crash_cut_short_is_not_resumed_by_the_model(
    harness: Harness, cause: str
) -> None:
    await plugins(harness, *SECURITY)
    _, service = await loaded(harness)
    parent = await harness.agent(session_id="parent")
    service.adopted(parent)
    store = RunStore(service.config.home)
    record = sample(harness.cwd).model_copy(
        update={"status": "stopping", "stop_cause": cause, "parent_session": parent.id}
    )
    files = store.create(record, SOURCE, {"answer": 42})

    listed = await service.listed(harness.cwd)
    outcome = await call(harness, parent.session, "workflow", resume=record.id)

    assert [(one.run_id, one.status) for one in listed] == [(record.id, "interrupted")]
    assert store.read(files).stop_cause == cause
    assert outcome.error is not None
    assert outcome.error.code == "WORKFLOW_RUN_STATE"
    assert store.read(files).resumed_by is None
    assert service.live() == ()


async def test_a_user_stop_that_meets_a_fault_is_not_resumed_by_the_model(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    breaking = BreaksWhenStopped()
    runner_for_every_run(monkeypatch, breaking)
    await plugins(harness, *SECURITY)
    _, service = await loaded(harness, background=True)
    parent = await harness.agent(
        Reply(calls=(Call(name="workflow", arguments={"script": DELEGATING}, call_id="start"),)),
        Reply(text="It runs."),
        session_id="parent",
    )
    service.adopted(parent)
    parent.followup("Start a workflow.")
    await idle(parent)
    await asyncio.wait_for(breaking.entered.wait(), GUARD_SECONDS)
    (run,) = service.live()
    files = RunStore(service.config.home).files(harness.cwd, run.id)

    service.stop(run.id)
    await asyncio.wait_for(service.wait_cleaned(run.id), GUARD_SECONDS)
    record = RunStore(service.config.home).read(files)
    outcome = await call(harness, parent.session, "workflow", resume=run.id)

    assert (record.status, record.stop_cause) == ("failed", "user")
    assert outcome.error is not None
    assert outcome.error.code == "WORKFLOW_RUN_STATE"
    assert RunStore(service.config.home).read(files).resumed_by is None
    # The notice of a run that the user stopped opens no new turn of its parent.
    assert ended_turns(parent) == 1
    assert harness.model.remaining == 0


# The files of runs


async def test_a_conversation_reads_the_files_of_its_own_runs_and_of_no_other_run(
    harness: Harness, tmp_path: Path
) -> None:
    await plugins(harness, *SECURITY, read, write)
    _, service = await loaded(harness)
    own = await harness.agent(session_id="parent")
    other = await harness.agent(session_id="other")
    store = RunStore(service.config.home)
    files = artifact(store, harness.cwd, own.id)
    rival = artifact(store, harness.cwd, other.id, suffix="87654321")
    elsewhere = harness.cwd.parent / "elsewhere"
    elsewhere.mkdir()
    moved = artifact(store, elsewhere, own.id, suffix="11111111")
    stray = store.home / "stray.txt"
    stray.write_text("stray", encoding="utf-8")
    loose = store.workspace(harness.cwd) / "notes" / "script.py"
    loose.parent.mkdir()
    loose.write_text("loose", encoding="utf-8")
    private = tmp_path / "private"
    private.mkdir()
    (private / "script.py").write_text("private", encoding="utf-8")
    link_directory(files.directory / "out", private)
    link_directory(files.directory / "across", rival.directory)

    try:
        for target in (files.script, files.args, files.record):
            assert await code_of(harness, own.session, "read", path=str(target)) is None
            assert await code_of(harness, other.session, "read", path=str(target)) == (
                "OUTSIDE_WORKING_DIRECTORY"
            )
        refused = (
            rival.script,
            moved.script,
            stray,
            loose,
            files.directory / "out" / "script.py",
            files.directory / "across" / "script.py",
        )
        for target in refused:
            assert await code_of(harness, own.session, "read", path=str(target)) == (
                "OUTSIDE_WORKING_DIRECTORY"
            )
        before = files.script.read_bytes()
        written = await code_of(
            harness, own.session, "write", path=str(files.script), content="changed"
        )
        assert written == "OUTSIDE_WORKING_DIRECTORY"
        assert files.script.read_bytes() == before
    finally:
        unlink_directory(files.directory / "out")
        unlink_directory(files.directory / "across")


@pytest.mark.parametrize("rule", [None, "deny"])
async def test_a_workflow_agent_reads_the_files_of_its_own_run_within_the_captured_rules(
    harness: Harness, monkeypatch: pytest.MonkeyPatch, rule: str | None
) -> None:

    def fixed_id(now_ms: int) -> str:
        return FIXED_RUN

    monkeypatch.setattr(columbina.workflows.service, "new_run_id", fixed_id)
    if rule is not None:
        (harness.cwd / ".columbina").mkdir()
        (harness.cwd / ".columbina" / "permissions.yml").write_text(
            f"{rule}: [read]\n", encoding="utf-8"
        )
    await plugins(harness, *SECURITY, read)
    _, service = await loaded(harness)
    store = RunStore(service.config.home)
    own = store.files(harness.cwd, FIXED_RUN).script
    rival = artifact(store, harness.cwd, "someone-else", suffix="87654321").script
    results: dict[str, str | None] = {}

    def heard(committed: Committed) -> None:
        data = committed.event.data
        if committed.session.delegation_depth == 1 and isinstance(data, ToolResultEvent):
            results[data.message.call_id] = None if data.error is None else data.error.code

    harness.ctx.on(SESSION_EVENT, heard)
    reading = (
        'META = {"name": "read", "description": "Read the run."}\nreturn await agent("Read")\n'
    )
    parent = await harness.agent(
        Reply(calls=(Call(name="workflow", arguments={"script": reading}, call_id="start"),)),
        # The agent's replies say what they used: a reply of unknown usage holds the next
        # request of the run, and a foreground run that is held stops.
        Reply(calls=(Call(name="read", arguments={"path": str(own)}, call_id="own"),), usage=USED),
        Reply(
            calls=(Call(name="read", arguments={"path": str(rival)}, call_id="rival"),),
            usage=USED,
        ),
        Reply(text="Read.", usage=USED),
        Reply(text="Done."),
        session_id="parent",
    )
    service.adopted(parent)

    parent.followup("Read with a workflow.")
    await idle(parent)

    # What the run did is told when the agent did not make both reads.
    ran = store.read(store.files(harness.cwd, FIXED_RUN))
    assert results == {"own": None if rule is None else "DENIED", "rival": "DENIED"}, ran
    assert harness.model.remaining == 0


# Where git comes from


def test_isolated_agents_take_git_from_the_search_path_and_never_from_the_project(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    root = Path(os.path.realpath(tmp_path))
    (root / "project" / ".git").mkdir(parents=True)
    work = root / "project" / "src"
    work.mkdir()
    program_in(root / "project" / "bin")
    tools = program_in(root / "tools")
    planted = os.pathsep.join([str(root / "project" / "bin"), str(root / "tools")])

    monkeypatch.setenv("PATH", planted)
    found = git_program(work)
    monkeypatch.setenv("PATH", str(root / "project" / "bin"))

    assert found == str(tools)
    assert git_program(work) is None

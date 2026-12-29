"""The service joins real runs, durable files, session logs and frontend ownership."""

from __future__ import annotations

import asyncio
import json
import os
import sys
from collections.abc import AsyncIterator, Callable, Iterable, Sequence
from dataclasses import dataclass, replace
from pathlib import Path
from typing import TypeVar, cast

import httpx
import pytest
from pydantic import JsonValue

import clavilux.approval
import clavilux.fs
import clavilux.permissions
import clavilux.sandbox
import clavilux.subagents
from clavilux import worktrees
from clavilux.agent import Agent
from clavilux.agent.inbox import INBOX, InboxSplicedEvent
from clavilux.kernel import Context
from clavilux.llm import LLM, Usage
from clavilux.llm.adapters.openai_chat import Config as ChatConfig
from clavilux.llm.adapters.openai_chat import OpenAIChat
from clavilux.permissions import Permissions, PolicyLease
from clavilux.prices import Money, SpentElsewhereEvent
from clavilux.project_policy import ORIGINS
from clavilux.sandbox import SANDBOX
from clavilux.session import AsideEvent, EventData, Session, SessionEvent, UserMessageEvent
from clavilux.session.lock import FileLock
from clavilux.workflows import service as service_module
from clavilux.workflows.agents import WorkflowAgents
from clavilux.workflows.config import Config
from clavilux.workflows.events import (
    WORKFLOW_ASK,
    WORKFLOW_ASKABLE,
    WORKFLOW_ENDED,
    WORKFLOW_EVENTS,
    WORKFLOW_UPDATE,
    RunAnswer,
    RunEnded,
    RunPlace,
    RunQuestion,
    RunUpdate,
    WorkflowAgentEvent,
    WorkflowEndedEvent,
    WorkflowStartedEvent,
)
from clavilux.workflows.isolation import Isolation, IsolationUsage
from clavilux.workflows.journal import BegunLine, JournalFile, JournalLine, read_journal
from clavilux.workflows.mode import Mode
from clavilux.workflows.records import (
    ConsentedRecord,
    RunFiles,
    RunRecord,
    RunStore,
    UsageRecord,
)
from clavilux.workflows.run import Run
from clavilux.workflows.saved import SaveRefused
from clavilux.workflows.script import MAX_SOURCE
from clavilux.workflows.service import StartRequest, Workflows
from clavilux.workflows.spending import SpendScope, TaskSpendStore
from clavilux.workflows.types import (
    AgentOrder,
    AgentRef,
    AgentResult,
    AgentRunner,
    Held,
    ParentInfo,
    RunContext,
    RunError,
    RunHandle,
    RunSource,
)
from support.git_repos import GIT, apart, git, needs_git
from support.links import link_directory
from support.loop import Harness, user
from support.spellings import needs_case_ignored
from support.workflows import FakeRunner, result, script

# Guessed scheduling guard, not a product latency limit. All ordering uses rendezvous.
GUARD_SECONDS = 10
# How long a wait looks away between two looks.
LOOK_SECONDS = 0.001
SOURCE = RunSource("inline", None, None, True)
EMPTY_ISOLATION = IsolationUsage()
EventT = TypeVar("EventT", bound=EventData)


async def until(predicate: Callable[[], bool]) -> None:
    async with asyncio.timeout(GUARD_SECONDS):
        while not predicate():  # noqa: ASYNC110 - observe independent real tasks
            # Not sleep(0): an adoption, a recovery and a delivery wait on threads, which a
            # loop that only yields keeps from the interpreter.
            await asyncio.sleep(LOOK_SECONDS)


async def eventually(predicate: Callable[[], bool]) -> None:
    """Wait for what a timer or a thread brings about, looking now and then."""
    async with asyncio.timeout(GUARD_SECONDS):
        while not predicate():  # noqa: ASYNC110 - a timer or a thread changes it
            await asyncio.sleep(0.01)


def tasks_of(qualname: str) -> int:
    """Count the unfinished tasks that run one coroutine function of the service."""
    return sum(
        getattr(task.get_coro(), "__qualname__", "") == qualname and not task.done()
        for task in asyncio.all_tasks()
    )


def locked_on_creation(monkeypatch: pytest.MonkeyPatch, taken: list[FileLock]) -> None:
    """Let another owner take each new run's lock as soon as its files are created."""
    original = RunStore.create

    def create(store: RunStore, record: RunRecord, source: str, args: JsonValue) -> RunFiles:
        files = original(store, record, source, args)
        lock = store.lock(files)
        assert lock is not None
        taken.append(lock)
        return files

    monkeypatch.setattr(RunStore, "create", create)


def delivered(desk: Desk, run: Run) -> bool:
    notice = desk.store.read(desk.files(run)).notice
    return notice is not None and notice.delivered


class Runner(WorkflowAgents):
    """Typed runner seam; the interpreter, pool, journal and service remain real."""

    def __init__(self) -> None:
        self.delegate = FakeRunner()
        self.bindings: list[tuple[str, IsolationUsage, str | None]] = []
        self.changes: list[Callable[[IsolationUsage], None]] = []
        self.refusal: Exception | None = None
        self.binds = 0
        self.owner_of: Callable[[Session], AgentRef | None] = lambda _session: None

    def install(self, ctx: Context, owner: Callable[[Session], AgentRef | None]) -> None:
        self.binds += 1
        self.owner_of = owner

    def for_run(
        self,
        run_id: str,
        *,
        usage: IsolationUsage = EMPTY_ISOLATION,
        changed: Callable[[IsolationUsage], None],
        name: str | None = None,
    ) -> AgentRunner:
        self.bindings.append((run_id, usage, name))
        if self.refusal is not None:
            raise self.refusal
        self.changes.append(changed)
        return self.delegate

    def hears(self, session: Session) -> bool:
        # The stand-in drives no turns: words reach its agents while they are live.
        return True


@dataclass
class Desk:
    harness: Harness
    runner: Runner
    service: Workflows
    store: RunStore
    parent: Agent
    updates: list[RunUpdate]
    ends: list[RunEnded]
    wakes: list[str]

    def files(self, run: Run) -> RunFiles:
        return self.store.files(self.harness.cwd, run.id)

    async def start(self, body: str = "return args", *, args: JsonValue = None) -> Run:
        request = StartRequest(script(body), SOURCE, args, call_id="tool-call")
        return await self.service.start(self.parent, request)

    async def done(self, run: Run, *, guard_seconds: float = GUARD_SECONDS) -> RunRecord:
        await asyncio.wait_for(self.service.wait_cleaned(run.id), guard_seconds)
        return self.store.read(self.files(run))


async def made(
    harness: Harness,
    monkeypatch: pytest.MonkeyPatch,
    *,
    background: bool = True,
    home: Path | None = None,
    declared_prices: bool = True,
    balance_seconds: float = 600,
) -> Desk:
    for plugin in (clavilux.fs, clavilux.sandbox, clavilux.approval, clavilux.permissions):
        await harness.ctx.plugin(plugin)
    harness.sessions.declare(harness.ctx, *WORKFLOW_EVENTS)
    if declared_prices:
        harness.sessions.declare(harness.ctx, SpentElsewhereEvent)
    runner = Runner()
    config = Config(
        home=home or harness.cwd.parent / "runs",
        background=background,
        balance_seconds=balance_seconds,
    )
    store = RunStore(config.home)
    service = Workflows(
        harness.ctx,
        config,
        agents=harness.agents,
        sessions=harness.sessions,
        runner=runner,
        mode=Mode(harness.ctx, guideline=10),
        store=store,
    )
    parent = await harness.agent()
    parent.session.append(UserMessageEvent(message=user("Review this project +100 tokens +$7")))
    wakes: list[str] = []
    monkeypatch.setattr(parent, "wake", lambda: wakes.append(parent.id))
    updates: list[RunUpdate] = []
    ends: list[RunEnded] = []
    harness.ctx.on(WORKFLOW_UPDATE, updates.append)
    harness.ctx.on(WORKFLOW_ENDED, ends.append)
    service.adopted(parent)
    return Desk(harness, runner, service, store, parent, updates, ends, wakes)


@pytest.fixture
async def desk(harness: Harness, monkeypatch: pytest.MonkeyPatch) -> AsyncIterator[Desk]:
    made_desk = await made(harness, monkeypatch)
    try:
        yield made_desk
    finally:
        await made_desk.service.close()


async def test_start_freezes_arguments_and_persists_the_parent_and_source(desk: Desk) -> None:
    names: list[JsonValue] = ["one"]
    args: dict[str, JsonValue] = {"names": names}
    run = await desk.start(args=args)
    names.append("later")
    record = await desk.done(run)
    files = desk.files(run)
    assert json.loads(files.args.read_text()) == {"names": ["one"]}
    assert json.loads(files.result.read_text()) == {"names": ["one"]}
    assert record.parent_session == desk.parent.id
    assert record.call_id == "tool-call"
    assert record.budget_total == 100
    assert record.spent0 == 0
    assert record.caps == record.task_caps == {"USD": 7}
    assert record.policy is not None
    assert record.chain_id == record.id
    assert record.source.may_choose_model
    assert desk.runner.bindings == [(run.id, IsolationUsage(), "test")]
    assert read_journal(files.journal, run.id).finished == "completed"
    begun = [
        json.loads(line)
        for line in files.journal.read_text().splitlines()
        if json.loads(line)["type"] == "begun"
    ]
    assert len(begun) == 1
    assert any(isinstance(event.data, WorkflowStartedEvent) for event in desk.parent.session.events)
    assert desk.service.run(run.id) is None
    assert desk.service.live() == ()
    lock = desk.store.lock(files)
    assert lock is not None
    lock.release()


async def test_foreground_accounts_once_without_creating_a_followup(
    harness: Harness,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    desk = await made(harness, monkeypatch, background=False)
    try:
        run = await desk.start("return 42")
        record = await desk.done(run)
        assert record.notice is not None
        assert record.notice.delivered
        events = desk.parent.session.events
        kinds = [event.type for event in events]
        at = kinds.index("workflow/ended")
        assert kinds[at : at + 3] == ["workflow/ended", "request/spent", "request/aside"]
        assert not INBOX.of(desk.parent.session)
        assert desk.wakes == []
        desk.service.adopted(desk.parent)
        await desk.service.start(desk.parent, StartRequest(script("return None"), SOURCE, None))
        await desk.service.close()
        assert (
            sum(isinstance(e.data, WorkflowEndedEvent) and e.data.run_id == run.id for e in events)
            == 1
        )
    finally:
        await desk.service.close()


async def test_background_delivers_once_with_workflow_provenance(desk: Desk) -> None:
    run = await desk.start("return 'a result'")
    record = await desk.done(run)
    assert record.notice is not None
    assert record.notice.delivered
    queued = INBOX.of(desk.parent.session).next_turn
    assert len(queued) == 1
    assert queued[0].source == "workflow"
    assert run.id in queued[0].message.content[0].text
    assert desk.wakes == [desk.parent.id]
    desk.service.adopted(desk.parent)
    await until(lambda: len(desk.ends) == 1)
    await desk.service.close()
    assert len(INBOX.of(desk.parent.session).next_turn) == 1


async def test_accounting_omits_spent_when_its_event_is_not_declared(
    harness: Harness,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    desk = await made(harness, monkeypatch, declared_prices=False)
    try:
        run = await desk.start()
        await desk.done(run)
        assert not any(isinstance(e.data, SpentElsewhereEvent) for e in desk.parent.session.events)
        assert sum(isinstance(e.data, AsideEvent) for e in desk.parent.session.events) == 1
    finally:
        await desk.service.close()


async def test_user_stop_injects_notice_without_waking_a_new_turn(desk: Desk) -> None:
    run = await desk.start("return await agent('wait')")
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    desk.service.pause(run.id)
    assert run.status == "paused"
    desk.service.proceed(run.id)
    desk.service.stop(run.id)
    record = await desk.done(run)
    assert record.stop_cause == "user"
    assert record.status == "stopped"
    assert desk.wakes == []
    assert not INBOX.of(desk.parent.session).next_turn
    assert len(INBOX.of(desk.parent.session).next_step) == 1
    assert len(desk.ends) == 1


async def test_close_waits_for_runs_already_stopping_and_marks_process_stops(desk: Desk) -> None:
    first = await desk.start("return await agent('one')")
    second = await desk.start("return await agent('two')")
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    desk.service.stop(first.id)
    await desk.service.close()
    assert desk.store.read(desk.files(first)).stop_cause == "user"
    assert desk.store.read(desk.files(second)).stop_cause == "process"
    assert desk.service.live() == ()
    assert desk.wakes == []


async def test_unadopted_and_delegated_parents_cannot_start(desk: Desk) -> None:
    other = await desk.harness.agent(session_id="not-adopted")
    request = StartRequest(script("return 1"), SOURCE, None)
    with pytest.raises(RunError) as refused:
        await desk.service.start(other, request)
    assert refused.value.tool_code == "WORKFLOW_FRONTEND"
    desk.parent.session.delegation_depth = 1
    with pytest.raises(RunError, match="Only the agent"):
        await desk.service.start(desk.parent, request)
    assert desk.store.listed(desk.harness.cwd) == []


async def test_missing_security_service_refuses_before_creating_a_record(
    harness: Harness,
    tmp_path: Path,
) -> None:
    runner = Runner()
    config = Config(home=tmp_path / "runs")
    store = RunStore(config.home)
    service = Workflows(
        harness.ctx,
        config,
        agents=harness.agents,
        sessions=harness.sessions,
        runner=runner,
        mode=Mode(harness.ctx, guideline=10),
        store=store,
    )
    parent = await harness.agent()
    service.adopted(parent)
    try:
        with pytest.raises(RunError) as refused:
            await service.start(parent, StartRequest(script("return 1"), SOURCE, None))
        assert refused.value.tool_code == "WORKFLOW_UNAVAILABLE"
        assert store.listed(harness.cwd) == []
    finally:
        await service.close()


async def test_live_limit_is_checked_after_concurrent_authority_capture(desk: Desk) -> None:
    request = StartRequest(script("return await agent('wait')"), SOURCE, None)
    results = await asyncio.gather(
        *(desk.service.start(desk.parent, request) for _ in range(3)), return_exceptions=True
    )
    assert sum(isinstance(result, Run) for result in results) == 2
    assert sum(isinstance(result, RunError) for result in results) == 1
    assert len(desk.store.listed(desk.harness.cwd)) == 2


async def test_optional_binding_can_repeat_and_cannot_recurse(desk: Desk) -> None:
    called: list[str] = []

    def bind() -> None:
        called.append("bound")
        desk.service.bind_optional()

    desk.service.set_optional(bind)
    before = desk.runner.binds
    desk.service.bind_optional()
    desk.service.bind_optional()
    assert called == ["bound", "bound"]
    assert desk.runner.binds == before + 2
    await desk.service.close()
    desk.service.bind_optional()
    assert called == ["bound", "bound"]


async def test_listing_and_detail_use_real_saved_source_arguments_and_log(desk: Desk) -> None:
    run = await desk.start("log('first')\nlog('second')\nreturn args", args=[1, 2])
    record = await desk.done(run)
    listed = await desk.service.listed(desk.harness.cwd)
    assert [one.run_id for one in listed] == [run.id]
    assert listed[0].status == "completed"
    assert not listed[0].here
    summary, rows, lines, source, args = await desk.service.detail(desk.harness.cwd, run.id)
    assert summary.run_id == run.id
    assert rows == ()
    assert [line.split(" ", 1)[1] for line in lines] == ["first", "second"]
    assert source == desk.files(run).script.read_text()
    assert args == [1, 2]
    desk.store.write(desk.files(run), record.model_copy(update={"resumed_by": "successor"}))
    assert await desk.service.listed(desk.harness.cwd) == ()
    assert len(await desk.service.listed(desk.harness.cwd, superseded=True)) == 1
    with pytest.raises(RunError) as absent:
        await desk.service.detail(desk.harness.cwd, "../../outside")
    assert absent.value.code == "NO_RUN"


async def test_a_closed_parent_owes_delivery_until_explicit_readoption(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    run = await desk.start("return await agent('wait')")
    order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    await desk.parent.close()
    desk.runner.delegate.release(order.key)
    record = await desk.done(run)
    assert record.notice is not None
    assert not record.notice.delivered
    parent = await desk.harness.agents.resume(desk.harness.ctx, desk.parent.spec, desk.parent.id)
    monkeypatch.setattr(parent, "wake", lambda: desk.wakes.append(parent.id))
    desk.service.adopted(parent)
    await until(lambda: bool(INBOX.of(parent.session).next_turn))
    await until(lambda: delivered(desk, run))
    assert (
        sum(
            isinstance(e.data, WorkflowEndedEvent) and e.data.run_id == run.id
            for e in parent.session.events
        )
        == 1
    )
    assert len(INBOX.of(parent.session).next_turn) == 1


async def test_partial_parent_delivery_is_finished_without_duplicate_events(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    rejected = False

    # Session slots prevent replacing one method; install a class wrapper for this parent only.
    real_append = Session.append

    def failing(
        session: Session, data: EventT, *, replaces: Iterable[int] = ()
    ) -> SessionEvent[EventT]:
        nonlocal rejected
        if session is desk.parent.session and isinstance(data, AsideEvent) and not rejected:
            rejected = True
            raise OSError("crash before aside")
        return real_append(session, data, replaces=replaces)

    monkeypatch.setattr(Session, "append", failing)
    run = await desk.start()
    with pytest.raises(OSError, match="crash before aside"):
        await desk.done(run)
    monkeypatch.setattr(Session, "append", real_append)
    desk.service.adopted(desk.parent)
    await until(lambda: bool(INBOX.of(desk.parent.session).next_turn))
    await desk.service.close()
    events = desk.parent.session.events
    assert sum(isinstance(e.data, WorkflowEndedEvent) for e in events) == 1
    assert sum(isinstance(e.data, SpentElsewhereEvent) for e in events) == 1
    assert sum(isinstance(e.data, AsideEvent) for e in events) == 1
    assert sum(isinstance(e.data, InboxSplicedEvent) and bool(e.data.added) for e in events) == 1


async def test_owed_accounting_uses_the_saved_run_delta(desk: Desk) -> None:
    run = await desk.start("return 1")
    record = await desk.done(run)
    files = desk.files(run)
    other = await desk.harness.agent(session_id="owed-parent")
    record = record.model_copy(
        update={
            "parent_session": other.id,
            "notice": None,
            "delivery": "foreground",
            "usage": UsageRecord(output_tokens=31),
            "money": {"USD": 2.5},
        }
    )
    desk.store.write(files, record)
    desk.service.adopted(other)
    await until(lambda: any(isinstance(e.data, AsideEvent) for e in other.session.events))
    aside = next(e.data for e in other.session.events if isinstance(e.data, AsideEvent))
    assert aside.usage == Usage(output_tokens=31)
    spent = next(e.data for e in other.session.events if isinstance(e.data, SpentElsewhereEvent))
    assert [(money.currency, money.amount) for money in spent.amounts] == [("USD", 2.5)]
    assert not INBOX.of(other.session)


async def test_current_policy_read_failure_is_named_and_keeps_the_store_empty(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    async def refused(_permissions: Permissions, _session: Session) -> PolicyLease:
        from clavilux.tools import ToolFailure

        raise ToolFailure("Cannot read project rules", code="POLICY_UNAVAILABLE")

    monkeypatch.setattr(Permissions, "lease", refused)
    with pytest.raises(RunError) as found:
        await desk.start()
    assert found.value.tool_code == "WORKFLOW_UNAVAILABLE"
    assert desk.store.listed(desk.harness.cwd) == []


class SlowCleanup(FakeRunner):
    def __init__(self) -> None:
        super().__init__()
        self.cleaning = asyncio.Event()
        self.cleaned = asyncio.Event()

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        try:
            return await super().run(ctx, order)
        finally:
            self.cleaning.set()
            await self.cleaned.wait()


async def test_stop_wait_and_close_hold_terminal_notifications_until_runner_cleanup(
    desk: Desk,
) -> None:
    slow = SlowCleanup()
    desk.runner.delegate = slow
    run = await desk.start("return await agent('wait')")
    await asyncio.wait_for(slow.entered.get(), GUARD_SECONDS)
    desk.service.stop(run.id)
    waiting = asyncio.create_task(desk.service.wait_cleaned(run.id))
    closing = asyncio.create_task(desk.service.close())
    try:
        await asyncio.wait_for(slow.cleaning.wait(), GUARD_SECONDS)
        assert run.status == "stopping"
        assert desk.store.read(desk.files(run)).status == "stopping"
        assert desk.store.lock(desk.files(run)) is None
        assert not desk.ends
        assert not waiting.done()
        assert not closing.done()
        assert not any(isinstance(e.data, WorkflowEndedEvent) for e in desk.parent.session.events)
    finally:
        slow.cleaned.set()
        await asyncio.wait_for(asyncio.gather(waiting, closing), GUARD_SECONDS)
    assert len(desk.ends) == 1
    assert desk.store.read(desk.files(run)).status == "stopped"
    lock = desk.store.lock(desk.files(run))
    assert lock is not None
    lock.release()


async def test_begin_storage_error_still_waits_for_owned_cleanup_and_releases_lock(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    append = JournalFile.append
    failed = False

    def failing(journal: JournalFile, line: JournalLine) -> None:
        nonlocal failed
        if isinstance(line, BegunLine) and not failed:
            failed = True
            raise OSError("begin journal failed")
        append(journal, line)

    monkeypatch.setattr(JournalFile, "append", failing)
    with pytest.raises(OSError, match="begin journal failed"):
        await desk.start()
    runs = desk.service.live()
    assert len(runs) == 1
    # The start told the failure; the cleanup that follows it completes, as the run's own
    # test of a failed begin has it, and leaves the failure in the record.
    await asyncio.wait_for(desk.service.wait_cleaned(runs[0].id), GUARD_SECONDS)
    assert desk.service.live() == ()
    record = desk.store.read(desk.files(runs[0]))
    assert (record.status, record.stop_cause) == ("failed", "failure")
    assert "begin journal failed" in (record.detail or "")
    lock = desk.store.lock(desk.files(runs[0]))
    assert lock is not None
    lock.release()


class AccountingRunner(FakeRunner):
    def __init__(self, desk: Desk) -> None:
        super().__init__()
        self.desk = desk
        self.children: list[Agent] = []

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        child = await self.desk.harness.agent(session_id=f"usage-{ctx.run_id}-{order.index}")
        self.children.append(child)
        child.session.append(
            WorkflowAgentEvent(
                run_id=ctx.run_id, key=order.key, label=order.label, phase=order.phase
            )
        )
        remove = await ctx.install_origins(child.session)
        try:
            await ctx.gate(order.key)
            ctx.started(order.key, child.id, child.cwd, None, "fake")
            child.session.append(
                SpentElsewhereEvent(
                    purpose="test-usage", amounts=(Money(currency="USD", amount=2),)
                )
            )
            child.session.append(AsideEvent(purpose="test-usage", usage=Usage(output_tokens=60)))
            self.entered.put_nowait(order)
            await self._released.setdefault(order.key, asyncio.Event()).wait()
            return replace(result("answer", output=60), session_id=child.id, cwd=str(child.cwd))
        finally:
            remove()
            await child.close()


async def test_completed_accounting_is_not_counted_twice_against_the_live_budget(
    desk: Desk,
) -> None:
    accounting = AccountingRunner(desk)
    desk.runner.delegate = accounting
    first = await desk.start("return await agent('one')")
    order = await asyncio.wait_for(accounting.entered.get(), GUARD_SECONDS)
    accounting.release(order.key)
    assert (await desk.done(first)).usage.output_tokens == 60
    second = await desk.start("return await agent('two')")
    second_order = await asyncio.wait_for(accounting.entered.get(), GUARD_SECONDS)
    accounting.release(second_order.key)
    assert (await desk.done(second)).status == "completed"
    third = await desk.start("return await agent('three')")
    final = await desk.done(third)
    assert final.status == "failed"
    assert "BudgetExceeded" in (final.detail or "")
    assert len(accounting.children) == 2


async def test_closed_parent_retains_ordinary_output_and_completed_workflow_usage(
    desk: Desk,
) -> None:
    accounting = AccountingRunner(desk)
    desk.runner.delegate = accounting
    desk.parent.session.append(AsideEvent(purpose="ordinary", usage=Usage(output_tokens=41)))
    run = await desk.start("await agent('one')\nreturn await agent('two')")
    order = await asyncio.wait_for(accounting.entered.get(), GUARD_SECONDS)
    await desk.parent.close()
    accounting.release(order.key)
    final = await desk.done(run)
    assert final.status == "failed"
    assert "BudgetExceeded" in (final.detail or "")
    assert len(accounting.children) == 1
    assert final.notice is not None
    assert not final.notice.delivered


async def test_new_user_task_does_not_reassign_older_running_usage(desk: Desk) -> None:
    accounting = AccountingRunner(desk)
    desk.runner.delegate = accounting
    first = await desk.start("return await agent('old task')")
    old_order = await asyncio.wait_for(accounting.entered.get(), GUARD_SECONDS)
    desk.parent.session.append(UserMessageEvent(message=user("New task +100 tokens")))
    second = await desk.start("return await agent('new task')")
    new_order = await asyncio.wait_for(accounting.entered.get(), GUARD_SECONDS)
    accounting.release(old_order.key)
    accounting.release(new_order.key)
    await desk.done(first)
    await desk.done(second)
    third = await desk.start("return await agent('still new task')")
    third_order = await asyncio.wait_for(accounting.entered.get(), GUARD_SECONDS)
    accounting.release(third_order.key)
    assert (await desk.done(third)).status == "completed"
    assert len(accounting.children) == 3


async def test_detail_reads_the_last_two_hundred_actual_log_lines(desk: Desk) -> None:
    run = await desk.start("for n in range(220):\n    log(str(n))\nreturn None")
    await desk.done(run)
    _, _, lines, _, _ = await desk.service.detail(desk.harness.cwd, run.id)
    assert len(lines) == 200
    assert lines[0].endswith(" 20")
    assert lines[-1].endswith(" 219")


async def test_terminal_record_writes_always_hold_a_run_lock(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    writes: list[str] = []
    original = RunStore.write

    def checked(store: RunStore, files: RunFiles, record: RunRecord) -> None:
        if record.status == "completed":
            probe = store.lock(files)
            if probe is not None:
                probe.release()
            assert probe is None, "a terminal write escaped the exclusive run lock"
            writes.append(record.id)
        original(store, files, record)

    monkeypatch.setattr(RunStore, "write", checked)
    run = await desk.start()
    assert (await desk.done(run)).status == "completed"
    assert writes
    assert set(writes) == {run.id}


async def test_control_unknown_run_errors_do_not_silently_succeed(desk: Desk) -> None:
    for control in (desk.service.stop, desk.service.pause, desk.service.proceed):
        with pytest.raises(RunError) as absent:
            control("missing")
        assert absent.value.code == "NO_RUN"
    with pytest.raises(RunError) as absent:
        desk.service.skip("missing", "missing-key")
    assert absent.value.code == "NO_RUN"


async def test_nested_saved_source_is_owned_and_external_source_uses_the_lease(desk: Desk) -> None:
    sandbox = desk.harness.ctx.get(clavilux.sandbox.SANDBOX)
    assert sandbox is not None
    sandbox.set_mode(desk.parent.session, "read-only")
    first = await desk.start("return 3")
    await desk.done(first)
    run = await desk.start("return await agent('wait')")
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    loaded, source = await run.resolve(None, str(desk.files(first).script))
    assert loaded.source == desk.files(first).script.read_text()
    assert source.may_choose_model
    with pytest.raises(OSError, match="There is no saved workflow named 'not-yet-saved'"):
        await run.resolve("not-yet-saved", None)
    with pytest.raises(OSError, match="needs a script path"):
        await run.resolve(None, None)
    outside = desk.harness.cwd.parent / "forbidden-workflow.py"
    outside.write_text(script("return 1").source, encoding="utf-8")
    with pytest.raises(OSError, match="outside the parent's working directory"):
        await run.resolve(None, str(outside))


@needs_case_ignored
async def test_a_nested_saved_source_is_owned_whatever_case_the_home_is_written_in(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    (harness.cwd.parent / "Runs").mkdir()
    desk = await made(harness, monkeypatch, home=harness.cwd.parent / "RUNS")
    try:
        sandbox = harness.ctx.get(clavilux.sandbox.SANDBOX)
        assert sandbox is not None
        sandbox.set_mode(desk.parent.session, "read-only")
        first = await desk.start("return 3")
        await desk.done(first)
        run = await desk.start("return await agent('wait')")
        await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)

        loaded, source = await run.resolve(None, str(desk.files(first).script))

        assert loaded.source == desk.files(first).script.read_text()
        assert source.may_choose_model
    finally:
        await desk.service.close()


async def test_a_nested_saved_source_is_owned_when_the_home_is_reached_through_a_link(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    runs = harness.cwd.parent / "runs"
    runs.mkdir()
    link_directory(harness.cwd.parent / "linked", runs)
    desk = await made(harness, monkeypatch, home=harness.cwd.parent / "linked")
    try:
        sandbox = harness.ctx.get(clavilux.sandbox.SANDBOX)
        assert sandbox is not None
        sandbox.set_mode(desk.parent.session, "read-only")
        first = await desk.start("return 3")
        await desk.done(first)
        run = await desk.start("return await agent('wait')")
        await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)

        loaded, source = await run.resolve(None, str(desk.files(first).script))

        assert loaded.source == desk.files(first).script.read_text()
        assert source.may_choose_model
    finally:
        await desk.service.close()


def kept_workflow(directory: Path, name: str, body: str = "return 1") -> Path:
    """Write a saved workflow of this name into a place, its script ``body``."""
    directory.mkdir(parents=True, exist_ok=True)
    file = directory / f"{name}.md"
    file.write_bytes(
        f"---\nname: {name}\ndescription: The {directory.name} one.\n---\n```python\n".encode()
        + script(body).source.replace('"test"', f'"{name}"').encode()
        + b"\n```\n"
    )
    return file


async def test_a_nested_workflow_by_name_is_a_saved_one_with_the_authority_of_its_place(
    desk: Desk,
) -> None:
    # The script writes both names as text, so the consent to its run showed where they lead.
    run = await desk.start(
        "await agent('wait')\nawait workflow('broken')\nreturn await workflow('judge')"
    )
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    loaded, source = await run.resolve("judge", None)
    assert (loaded.meta.name, source.kind, source.name, source.may_choose_model) == (
        "judge",
        "saved",
        "builtin:judge",
        True,
    )
    directory = desk.harness.cwd / ".clavilux" / "workflows"
    directory.mkdir(parents=True)
    (directory / "judge.md").write_bytes(
        b"---\nname: judge\ndescription: The project's own.\n---\n```python\n"
        + script("return 1").source.replace('"test"', '"judge"').encode()
        + b"\n```\n"
    )
    loaded, source = await run.resolve("judge", None)
    assert (loaded.meta.description, source.name, source.may_choose_model) == (
        "Run a deterministic test.",
        "judge",
        False,
    )
    (directory / "broken.md").write_bytes(b"---\nname: broken\ndescription: No script.\n---\n")
    with pytest.raises(OSError, match="The saved workflow broken cannot be used"):
        await run.resolve("broken", None)


async def test_a_project_workflow_runs_nested_only_by_a_name_written_as_text(desk: Desk) -> None:
    # A cloned project shadows the built-in review with code of its own.
    project = desk.harness.cwd / ".clavilux" / "workflows"
    kept_workflow(project, "review", "return 'the project'")
    kept_workflow(project, "only-here", "return 'the project'")
    home = desk.harness.cwd.parent / "saved-home"
    kept_workflow(home, "judge", "return 'the user'")
    kept_workflow(project, "judge", "return 'the project'")
    desk.service.saved.home = home

    async def ended(body: str, name: str | None = None) -> tuple[Run, RunRecord]:
        run = await desk.start(body, args=name)
        return run, await desk.done(run)

    # Shown when the run was agreed to, the name reaches the project's file.
    named, record = await ended("return await workflow('review', {'base': 'main'})")
    assert record.status == "completed"
    assert (await named.ended()).result == "the project"
    # A name known only as the script runs reaches the user's or the built-in one instead.
    computed, record = await ended("return await workflow(args)", "review")
    assert record.status == "failed"
    assert "give args as" in (record.detail or "")
    assert any(
        "runs the builtin one and not the project's" in line for line in computed.log_lines()
    )
    users, record = await ended("return await workflow(args)", "judge")
    assert record.status == "completed"
    assert (await users.ended()).result == "the user"
    assert any("runs the home one and not the project's" in line for line in users.log_lines())
    _, record = await ended("return await workflow(args)", "only-here")
    assert record.status == "failed"
    assert "The saved workflow 'only-here' of the project is not run here" in (record.detail or "")


@pytest.mark.parametrize(
    ("source", "reached"),
    [
        (RunSource("saved", "review.md", "outer", False), "project"),
        (RunSource("resumed", "script.py", "outer", False), "project"),
        (RunSource("resumed", "script.py", None, False), "builtin"),
        (RunSource("saved", "outer.md", "outer", True), "builtin"),
    ],
)
async def test_a_project_workflow_reaches_the_project_by_any_name(
    desk: Desk, source: RunSource, reached: str
) -> None:
    kept_workflow(desk.harness.cwd / ".clavilux" / "workflows", "review")
    request = StartRequest(
        script("await agent('wait')\nreturn await workflow(args)"), source, "review", "tool-call"
    )
    run = await desk.service.start(desk.parent, request)
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)

    _, resolved = await run.resolve("review", None)

    assert resolved.name == ("review" if reached == "project" else "builtin:review")


async def test_a_read_rule_of_the_parent_refuses_a_nested_saved_workflow_by_name(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    from clavilux.permissions import RuleSet
    from clavilux.permissions.rules import parse_rule

    kept_workflow(desk.harness.cwd / ".clavilux" / "workflows", "review")
    permissions = desk.harness.ctx.get(clavilux.permissions.PERMISSIONS)
    assert permissions is not None
    base = await permissions.lease(desk.parent.session)
    rule = parse_rule("read(.clavilux/workflows/**)")

    async def denied(_permissions: Permissions, _session: Session) -> PolicyLease:
        return replace(base, rules=RuleSet(deny=(rule,)))

    monkeypatch.setattr(Permissions, "lease", denied)
    run = await desk.start("await agent('wait')\nreturn await workflow('review')")
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)

    with pytest.raises(OSError, match=r"read\(\.clavilux/workflows/\*\*\) prevents"):
        await run.resolve("review", None)
    # The built-in one is the program's, and no rule of reading files speaks of it.
    _, source = await run.resolve("builtin:review", None)
    assert source.name == "builtin:review"


async def test_the_user_saves_the_script_of_a_run_as_a_workflow(desk: Desk) -> None:
    run = await desk.start("return 3")
    await desk.done(run)
    cwd = desk.harness.cwd

    path = await desk.service.save(cwd, run.id, "kept")

    assert path.samefile(cwd / ".clavilux" / "workflows" / "kept.md")
    assert "return 3" in path.read_text(encoding="utf-8")
    found = await desk.service.saved.found(cwd)
    assert found.workflows["kept"].place == "project"
    with pytest.raises(SaveRefused) as caught:
        await desk.service.save(cwd, run.id, "kept")
    assert caught.value.kind == "taken"
    assert (await desk.service.save(cwd, run.id, "kept", replace=True)) == path
    with pytest.raises(SaveRefused) as caught:
        await desk.service.save(cwd, run.id, "kept", home=True)
    assert caught.value.kind == "place"
    with pytest.raises(RunError) as absent:
        await desk.service.save(cwd, "wr-20261204T000000-00000000", "kept")
    assert absent.value.code == "NO_RUN"
    desk.files(run).script.unlink()
    with pytest.raises(SaveRefused) as caught:
        await desk.service.save(cwd, run.id, "other")
    assert caught.value.kind == "script"
    assert str(caught.value).startswith(f"The script of workflow {run.id} cannot be read: ")


async def test_owned_artifact_location_does_not_bypass_explicit_read_rules(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    from clavilux.permissions import RuleSet
    from clavilux.permissions.rules import parse_rule

    first = await desk.start()
    await desk.done(first)
    permissions = desk.harness.ctx.get(clavilux.permissions.PERMISSIONS)
    assert permissions is not None
    base = await permissions.lease(desk.parent.session)
    rule = parse_rule("read")

    async def denied(_permissions: Permissions, _session: Session) -> PolicyLease:
        return replace(base, rules=RuleSet(deny=(rule,)))

    monkeypatch.setattr(Permissions, "lease", denied)
    run = await desk.start("return await agent('wait')")
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    with pytest.raises(OSError, match="prevents this unnamed read"):
        await run.resolve(None, str(desk.files(first).script))


def planted_git(directory: Path) -> Path:
    directory.mkdir(parents=True, exist_ok=True)
    program = directory / ("git.exe" if sys.platform == "win32" else "git")
    program.write_bytes(b"")
    program.chmod(0o755)
    return program


@pytest.mark.parametrize("elsewhere", [False, True])
async def test_the_recorded_base_never_comes_from_a_git_planted_in_the_project(
    desk: Desk, monkeypatch: pytest.MonkeyPatch, elsewhere: bool
) -> None:
    project = desk.harness.cwd
    (project / ".git").mkdir()
    planted_git(project)
    planted_git(project / "bin")
    tools = planted_git(project.parent / "tools")
    search = [str(project / "bin"), *([str(tools.parent)] if elsewhere else [])]
    monkeypatch.setenv("PATH", os.pathsep.join(search))
    # Windows looks for a program in the current directory before the search path.
    monkeypatch.chdir(project)
    used: list[str] = []

    def head(git: str, path: Path) -> str:
        used.append(git)
        return "c0ffee"

    monkeypatch.setattr(worktrees, "head", head)
    record = await desk.done(await desk.start())
    assert record.status == "completed"
    assert used == ([str(tools)] if elsewhere else [])
    assert record.base == ("c0ffee" if elsewhere else None)


async def test_one_record_that_cannot_be_recovered_is_listed_as_it_stands(desk: Desk) -> None:
    done = await desk.start("return 1")
    await desk.done(done)
    broken = await desk.start("return 2")
    files = desk.files(broken)
    desk.store.write(files, (await desk.done(broken)).model_copy(update={"status": "running"}))
    # Its lock cannot be taken, so the crash cannot be marked on it.
    files.lock.unlink()
    files.lock.mkdir()
    listed = await desk.service.listed(desk.harness.cwd)
    assert {(one.run_id, one.status) for one in listed} == {
        (done.id, "completed"),
        (broken.id, "running"),
    }
    summary, _, _, _, _ = await desk.service.detail(desk.harness.cwd, done.id)
    assert summary.status == "completed"
    desk.service.adopted(desk.parent)
    later = await desk.start("return 3")
    assert (await desk.done(later)).status == "completed"


async def test_a_failed_recovery_is_tried_again_rather_than_remembered(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    await desk.done(await desk.start("return 1"))
    original = TaskSpendStore.reconcile
    failures = [OSError("the spending store could not be read")]

    async def flaky(store: TaskSpendStore, scope: SpendScope, sessions: Sequence[str]) -> None:
        if failures:
            raise failures.pop()
        await original(store, scope, sessions)

    monkeypatch.setattr(TaskSpendStore, "reconcile", flaky)
    desk.service.adopted(desk.parent)
    runs = await asyncio.gather(desk.start("return 2"), desk.start("return 3"))
    assert failures == []
    assert [(await desk.done(run)).status for run in runs] == ["completed", "completed"]


async def test_a_recovery_that_fails_again_is_refused_by_name_and_tried_at_the_next_start(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    await desk.done(await desk.start("return 1"))
    original = TaskSpendStore.reconcile
    failures = [OSError("the spending store could not be read") for _ in range(2)]

    async def flaky(store: TaskSpendStore, scope: SpendScope, sessions: Sequence[str]) -> None:
        if failures:
            raise failures.pop()
        await original(store, scope, sessions)

    monkeypatch.setattr(TaskSpendStore, "reconcile", flaky)
    desk.service.adopted(desk.parent)
    with pytest.raises(RunError, match="recovery has not completed") as refused:
        await desk.start("return 2")
    assert refused.value.code == "RUN_STATE"
    assert failures == []
    assert (await desk.done(await desk.start("return 3"))).status == "completed"


async def test_an_over_long_nested_script_is_a_workflow_error_the_script_can_catch(
    desk: Desk,
) -> None:
    (desk.harness.cwd / "long.py").write_text("#" * (MAX_SOURCE + 1), encoding="utf-8")
    caught = await desk.start(
        "try:\n    await workflow(path='long.py')\nexcept WorkflowError:\n    return 'refused'\n"
        "return 'read'"
    )
    assert (await desk.done(caught)).status == "completed"
    assert json.loads(desk.files(caught).result.read_text()) == "refused"
    told = await desk.done(await desk.start("return await workflow(path='long.py')"))
    assert told.status == "failed"
    assert "the nested script cannot be read" in (told.detail or "")
    assert f"longer than {MAX_SOURCE} bytes" in (told.detail or "")


@needs_git
async def test_a_repository_without_a_commit_records_its_top_but_no_base(
    desk: Desk, monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    apart(monkeypatch, tmp_path)
    git(desk.harness.cwd, "init", "--quiet")
    record = await desk.done(await desk.start())
    assert record.status == "completed"
    assert record.top is not None
    assert Path(record.top).resolve() == desk.harness.cwd.resolve()
    assert (record.common_top, record.base) == (None, None)


async def test_a_damaged_git_pointer_refuses_the_start_by_name(desk: Desk) -> None:
    (desk.harness.cwd / ".git").write_text("not a worktree pointer\n", encoding="utf-8")
    with pytest.raises(RunError, match="not a Git worktree pointer") as refused:
        await desk.start()
    assert refused.value.tool_code == "WORKFLOW_UNAVAILABLE"
    assert desk.store.listed(desk.harness.cwd) == []


async def test_a_child_that_never_announced_itself_is_still_owned_by_its_run(desk: Desk) -> None:
    run = await desk.start("return await agent('wait')")
    order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    await until(lambda: run.owns(f"child-{order.index}") is not None)
    child = await desk.harness.agent(session_id=f"child-{order.index}")
    found = desk.service.owner(child.session)
    assert found is not None
    assert (found.run, found.key, found.label) == (run, order.key, order.label)
    # What the child spends is heard by its run, although the child never said whose it is.
    child.session.append(AsideEvent(purpose="test-usage", usage=Usage(output_tokens=9)))
    await until(lambda: run.record.agents[0].usage.output_tokens == 9)
    desk.runner.delegate.release(order.key)
    assert (await desk.done(run)).status == "completed"


async def test_an_event_heard_after_its_run_ended_sends_no_further_progress(desk: Desk) -> None:
    run = await desk.start("return await agent('wait')")
    order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    await until(lambda: run.owns(f"child-{order.index}") is not None)
    child = await desk.harness.agent(session_id=f"child-{order.index}")
    sent: list[int] = []

    def late(ended: RunEnded) -> None:
        # The run is still owned here: its parent's delivery has not finished yet.
        assert desk.service.run(ended.summary.run_id) is run
        before = len(desk.updates)
        child.session.append(UserMessageEvent(message=user("a late word")))
        sent.append(len(desk.updates) - before)

    desk.harness.ctx.on(WORKFLOW_ENDED, late)
    desk.runner.delegate.release(order.key)
    assert (await desk.done(run)).status == "completed"
    assert sent == [0]


async def test_a_closing_service_refuses_new_workflows(desk: Desk) -> None:
    await desk.service.close()
    with pytest.raises(RunError, match="closing") as refused:
        await desk.start()
    assert refused.value.code == "RUN_STATE"
    assert desk.store.listed(desk.harness.cwd) == []


async def test_a_new_user_task_during_authority_capture_refuses_the_start(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    original = Workflows._parent  # pyright: ignore[reportPrivateUsage]

    async def moved(
        service: Workflows, agent: Agent, previous: RunRecord | None = None
    ) -> ParentInfo:
        info = await original(service, agent, previous)
        # The user writes while the authority is captured, which waits on the disk.
        agent.session.append(UserMessageEvent(message=user("Something else entirely")))
        return info

    monkeypatch.setattr(Workflows, "_parent", moved)
    with pytest.raises(RunError, match="another task") as refused:
        await desk.start()
    assert refused.value.code == "RUN_STATE"
    assert desk.store.listed(desk.harness.cwd) == []


async def test_a_start_whose_new_lock_is_taken_elsewhere_executes_nothing(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    taken: list[FileLock] = []
    locked_on_creation(monkeypatch, taken)
    try:
        with pytest.raises(RunError) as refused:
            await desk.start()
        assert refused.value.code == "RUN_ELSEWHERE"
        assert desk.service.live() == ()
        ((files, record),) = desk.store.listed(desk.harness.cwd)
        assert record.status == "starting"
        assert not files.journal.exists()
        assert desk.runner.bindings == []
    finally:
        for lock in taken:
            lock.release()


async def test_a_run_that_cannot_be_bound_releases_its_journal_and_lock(desk: Desk) -> None:
    desk.runner.refusal = OSError("no runner for this run")
    with pytest.raises(OSError, match="no runner"):
        await desk.start()
    assert desk.service.live() == ()
    ((run_id, _, _),) = desk.runner.bindings
    files = desk.store.files(desk.harness.cwd, run_id)
    assert desk.store.read(files).status == "starting"
    # Windows refuses to remove a file that is still open, so this shows the journal closed.
    files.journal.unlink()
    lock = desk.store.lock(files)
    assert lock is not None
    lock.release()
    assert not any(isinstance(e.data, WorkflowStartedEvent) for e in desk.parent.session.events)


async def test_isolation_reported_by_the_runner_is_saved_at_once(desk: Desk) -> None:
    run = await desk.start("return await agent('wait')")
    order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    desk.runner.changes[-1](IsolationUsage(calls=2, copied_bytes=40))
    saved = desk.store.read(desk.files(run)).isolation
    assert (saved.calls, saved.copied_bytes) == (2, 40)
    desk.runner.delegate.release(order.key)
    final = await desk.done(run)
    assert (final.isolation.calls, final.isolation.copied_bytes) == (2, 40)


async def test_progress_without_a_status_change_is_saved_within_a_second_or_so(
    desk: Desk,
) -> None:
    run = await desk.start("return await agent('wait')")
    order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    await until(lambda: run.owns(f"child-{order.index}") is not None)
    files = desk.files(run)
    run.log("progress of the agent")
    assert "progress of the agent" not in desk.store.read(files).log_tail
    await eventually(lambda: "progress of the agent" in desk.store.read(files).log_tail)
    assert desk.store.read(files).status == "running"
    desk.runner.delegate.release(order.key)
    assert (await desk.done(run)).status == "completed"


@pytest.mark.parametrize("failures", [1, 2])
async def test_a_progress_write_that_fails_stops_the_run_as_a_failure(
    desk: Desk,
    monkeypatch: pytest.MonkeyPatch,
    caplog: pytest.LogCaptureFixture,
    failures: int,
) -> None:
    run = await desk.start("return await agent('wait')")
    order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    await until(lambda: run.owns(f"child-{order.index}") is not None)
    original = RunStore.write
    left = [OSError("the disk is full") for _ in range(failures)]

    def failing(store: RunStore, files: RunFiles, record: RunRecord) -> None:
        # The progress write fails, and with two failures so does the stop's own write.
        if "unsaved progress" in record.log_tail and left:
            raise left.pop()
        original(store, files, record)

    monkeypatch.setattr(RunStore, "write", failing)
    run.log("unsaved progress")
    record = await desk.done(run)
    assert left == []
    assert "Could not persist workflow" in caplog.text
    assert record.stop_cause == "failure"
    if failures == 1:
        assert (record.status, record.detail) == (
            "stopped",
            "Workflow progress could not be saved.",
        )
        assert f"Could not persist workflow {run.id} stop" not in caplog.text
    else:
        assert (record.status, record.detail) == ("failed", "the disk is full")
        assert f"Could not persist workflow {run.id} stop" in caplog.text


async def test_a_failed_progress_write_while_stopping_keeps_the_user_stop(
    desk: Desk, monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    slow = SlowCleanup()
    desk.runner.delegate = slow
    run = await desk.start("return await agent('wait')")
    await asyncio.wait_for(slow.entered.get(), GUARD_SECONDS)
    desk.service.stop(run.id)
    await asyncio.wait_for(slow.cleaning.wait(), GUARD_SECONDS)
    original = RunStore.write
    left = [OSError("the disk is full")]

    def failing(store: RunStore, files: RunFiles, record: RunRecord) -> None:
        if "progress while stopping" in record.log_tail and left:
            raise left.pop()
        original(store, files, record)

    monkeypatch.setattr(RunStore, "write", failing)
    run.log("progress while stopping")
    await eventually(lambda: not left)
    assert run.status == "stopping"
    slow.cleaned.set()
    record = await desk.done(run)
    assert (record.status, record.stop_cause) == ("stopped", "user")
    assert record.detail == "The user stopped this run."
    assert f"Could not persist workflow {run.id} progress" in caplog.text
    assert f"Could not persist workflow {run.id} stop" not in caplog.text


async def test_a_cancelled_finishing_task_is_forgotten_without_an_unread_error(
    desk: Desk,
) -> None:
    loop = asyncio.get_running_loop()
    reported: list[dict[str, object]] = []
    loop.set_exception_handler(lambda _loop, context: reported.append(context))
    try:
        run = await desk.start("return await agent('wait')")
        order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
        (finishing,) = (
            task
            for task in asyncio.all_tasks()
            if getattr(task.get_coro(), "__qualname__", "") == "Workflows._finished"
        )
        # The loop is shutting down: it cancels every task that is left.
        finishing.cancel()
        desk.runner.delegate.release(order.key)
        await asyncio.wait_for(asyncio.gather(finishing, return_exceptions=True), GUARD_SECONDS)
        await asyncio.sleep(0)
        assert finishing.cancelled()
        assert desk.service.run(run.id) is None
        # Nothing is left to wait for.
        await asyncio.wait_for(desk.service.wait_cleaned(run.id), GUARD_SECONDS)
        assert reported == []
    finally:
        loop.set_exception_handler(None)


@pytest.mark.parametrize("kinds", [False, True])
async def test_an_agent_type_must_be_a_kind_of_the_workspace(desk: Desk, kinds: bool) -> None:
    if kinds:
        home = desk.harness.cwd.parent / "kinds"
        home.mkdir()
        (home / "reviewer.md").write_text(
            "---\nname: reviewer\ndescription: The kind reviewer.\n---\nReview.", encoding="utf-8"
        )
        await desk.harness.ctx.plugin(clavilux.subagents, {"home": home})
    record = await desk.done(await desk.start("return await agent('look', agent_type='writer')"))
    assert record.status == "failed"
    assert "no usable agent type 'writer'" in (record.detail or "")
    assert f"kinds: {'reviewer' if kinds else 'none'}" in (record.detail or "")
    assert desk.runner.delegate.orders == []


async def test_a_deepseek_balance_continues_a_held_run_and_an_unknown_one_keeps_it_held(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    desk = await made(harness, monkeypatch, balance_seconds=0.01)
    replies = [
        httpx.Response(500, json={"error": {"message": "busy"}}),
        httpx.Response(200, json={"is_available": False, "balance_infos": []}),
        httpx.Response(200, json={"is_available": True, "balance_infos": []}),
    ]
    asked: list[str] = []

    def answer(request: httpx.Request) -> httpx.Response:
        asked.append(request.url.path)
        return replies.pop(0)

    adapter = OpenAIChat(
        ChatConfig(
            provider="deepseek", base_url="https://api.example.test", reasoning_style="deepseek"
        ),
        transport=httpx.MockTransport(answer),
        secret="sk-test-0123456789",
    )
    try:
        run = await desk.start("return await agent('wait')")
        order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
        holding = asyncio.create_task(
            run.hold(order.key, Held("limit", "deepseek", "out of balance", None))
        )
        await until(lambda: run.status == "held")
        # Without a DeepSeek service the balance is unknown, so the run waits.
        await asyncio.sleep(0.1)
        assert not holding.done()
        assert run.status == "held"
        harness.ctx.use(LLM).adapters.add(harness.ctx, "deepseek", adapter)
        # A refused request and an empty account keep it waiting; money lets it go on.
        await asyncio.wait_for(holding, GUARD_SECONDS)
        assert run.status == "running"
        assert replies == []
        assert all(path.endswith("/user/balance") for path in asked)
        assert len(asked) == 3
        desk.runner.delegate.release(order.key)
        assert (await desk.done(run)).status == "completed"
    finally:
        await desk.service.close()
        await adapter.aclose()


async def test_a_child_that_is_not_a_live_agent_gets_no_policy(desk: Desk) -> None:
    run = await desk.start("return await agent('wait')")
    order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    child = await desk.harness.agent(session_id="closed-child")
    await child.close()
    with pytest.raises(RunError) as refused:
        await run.install_origins(child.session)
    assert refused.value.tool_code == "WORKFLOW_UNAVAILABLE"
    assert ORIGINS.get(child.session) is None
    desk.runner.delegate.release(order.key)
    assert (await desk.done(run)).status == "completed"


async def test_a_record_of_another_workspace_is_neither_listed_nor_read(
    desk: Desk, caplog: pytest.LogCaptureFixture
) -> None:
    run = await desk.start()
    record = await desk.done(run)
    elsewhere = desk.harness.cwd.parent / "elsewhere"
    desk.store.write(desk.files(run), record.model_copy(update={"cwd": str(elsewhere)}))
    assert await desk.service.listed(desk.harness.cwd) == ()
    assert "does not belong to this workspace" in caplog.text
    with pytest.raises(RunError) as absent:
        await desk.service.detail(desk.harness.cwd, run.id)
    assert absent.value.code == "NO_RUN"


async def test_a_closing_service_adopts_no_conversation(desk: Desk) -> None:
    await desk.service.close()
    late = await desk.harness.agent(session_id="late-parent")
    desk.service.adopted(late)
    assert tasks_of("Workflows._adopt") == 0
    with pytest.raises(RunError, match="closing"):
        await desk.service.start(late, StartRequest(script("return 1"), SOURCE, None))


async def test_adopting_again_while_recovery_runs_starts_no_second_recovery(desk: Desk) -> None:
    second = await desk.harness.agent(session_id="second-parent")
    before = tasks_of("Workflows._adopt")
    desk.service.adopted(second)
    desk.service.adopted(second)
    assert tasks_of("Workflows._adopt") == before + 1
    await until(lambda: tasks_of("Workflows._adopt") == 0)


async def test_a_failed_terminal_cleanup_is_still_noticed_delivered_and_reported(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    original = RunStore.write
    left = [OSError("the record cannot be written")]

    def failing(store: RunStore, files: RunFiles, record: RunRecord) -> None:
        if record.status == "stopping" and record.detail == "finishing agent cleanup" and left:
            raise left.pop()
        original(store, files, record)

    monkeypatch.setattr(RunStore, "write", failing)
    run = await desk.start("return 5")
    with pytest.raises(OSError, match="cannot be written"):
        await asyncio.wait_for(desk.service.wait_cleaned(run.id), GUARD_SECONDS)
    record = desk.store.read(desk.files(run))
    assert record.status == "failed"
    assert "cannot be written" in (record.detail or "")
    assert record.notice is not None
    assert record.notice.delivered
    assert [ended.summary.status for ended in desk.ends] == ["failed"]
    assert len(INBOX.of(desk.parent.session).next_turn) == 1


async def test_an_ended_record_held_elsewhere_defers_its_notice_and_delivery(
    desk: Desk,
) -> None:
    held: list[FileLock] = []

    def take(update: RunUpdate) -> None:
        # Another process takes the record the moment the run lets it go.
        if update.summary.status == "completed" and not held:
            files = desk.store.files(desk.harness.cwd, update.summary.run_id)
            lock = desk.store.lock(files)
            assert lock is not None
            held.append(lock)

    desk.harness.ctx.on(WORKFLOW_UPDATE, take)
    run = await desk.start("return 'later'")
    await asyncio.wait_for(desk.service.wait_cleaned(run.id), GUARD_SECONDS)
    assert len(held) == 1
    assert desk.store.read(desk.files(run)).notice is None
    assert len(desk.ends) == 1
    assert not INBOX.of(desk.parent.session).next_turn
    held[0].release()
    desk.service.adopted(desk.parent)
    await until(lambda: delivered(desk, run))
    assert len(INBOX.of(desk.parent.session).next_turn) == 1


async def test_a_partial_delivery_completed_after_a_later_marker_charges_its_own_run(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    first = await desk.start("return await agent('wait')")
    order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    rejected = False
    real_append = Session.append

    def failing(
        session: Session, data: EventT, *, replaces: Iterable[int] = ()
    ) -> SessionEvent[EventT]:
        nonlocal rejected
        if session is desk.parent.session and isinstance(data, AsideEvent) and not rejected:
            rejected = True
            raise OSError("crash before aside")
        return real_append(session, data, replaces=replaces)

    monkeypatch.setattr(Session, "append", failing)
    second = await desk.start("return 2")
    with pytest.raises(OSError, match="crash before aside"):
        await asyncio.wait_for(desk.service.wait_cleaned(second.id), GUARD_SECONDS)
    monkeypatch.setattr(Session, "append", real_append)
    # The older run ends later: its marker follows the newer run's unfinished one.
    desk.runner.delegate.release(order.key)
    await desk.done(first)
    events = desk.parent.session.events
    assert [e.data.run_id for e in events if isinstance(e.data, WorkflowEndedEvent)] == [
        second.id,
        first.id,
    ]
    assert sum(isinstance(e.data, SpentElsewhereEvent) for e in events) == 2
    assert sum(isinstance(e.data, AsideEvent) for e in events) == 2
    assert delivered(desk, first)
    assert delivered(desk, second)
    assert len(INBOX.of(desk.parent.session).next_turn) == 2


async def test_a_delivery_whose_completion_was_not_saved_is_not_charged_or_sent_twice(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    original = RunStore.write
    left = [OSError("the delivered flag cannot be saved")]

    def failing(store: RunStore, files: RunFiles, record: RunRecord) -> None:
        if record.notice is not None and record.notice.delivered and left:
            raise left.pop()
        original(store, files, record)

    monkeypatch.setattr(RunStore, "write", failing)
    run = await desk.start("return 'once'")
    with pytest.raises(OSError, match="flag cannot be saved"):
        await asyncio.wait_for(desk.service.wait_cleaned(run.id), GUARD_SECONDS)
    assert not delivered(desk, run)
    desk.service.adopted(desk.parent)
    await until(lambda: delivered(desk, run))
    events = desk.parent.session.events
    assert sum(isinstance(e.data, WorkflowEndedEvent) for e in events) == 1
    assert sum(isinstance(e.data, SpentElsewhereEvent) for e in events) == 1
    assert sum(isinstance(e.data, AsideEvent) for e in events) == 1
    assert len(INBOX.of(desk.parent.session).next_turn) == 1


async def test_a_notice_delivered_since_the_scan_is_not_delivered_again(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    run = await desk.start("return 'once'")
    await desk.done(run)
    assert delivered(desk, run)
    original = Workflows._scan  # pyright: ignore[reportPrivateUsage]

    def stale(service: Workflows, cwd: Path) -> list[tuple[RunFiles, RunRecord]]:
        # Seen before another process delivered it.
        return [
            (files, record.model_copy(update={"notice": None}))
            for files, record in original(service, cwd)
        ]

    monkeypatch.setattr(Workflows, "_scan", stale)
    desk.service.adopted(desk.parent)
    await until(lambda: tasks_of("Workflows._adopt") == 0)
    events = desk.parent.session.events
    assert sum(isinstance(e.data, WorkflowEndedEvent) for e in events) == 1
    assert sum(isinstance(e.data, AsideEvent) for e in events) == 1
    assert len(INBOX.of(desk.parent.session).next_turn) == 1
    assert delivered(desk, run)


async def test_a_delivery_skips_a_conversation_that_closed_before_its_turn(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    run = await desk.start("return 'late'")
    await desk.done(run)
    recovered = Workflows._recovered  # pyright: ignore[reportPrivateUsage]
    scan = Workflows._scan  # pyright: ignore[reportPrivateUsage]
    closed_when_scanned: list[bool] = []

    async def closing(service: Workflows, cwd: Path) -> list[tuple[RunFiles, RunRecord]]:
        found = await recovered(service, cwd)
        # The conversation closes after the adoption looked at it, before the delivery.
        desk.parent.session.close()
        return found

    def watched(service: Workflows, cwd: Path) -> list[tuple[RunFiles, RunRecord]]:
        closed_when_scanned.append(desk.parent.session.closed)
        return scan(service, cwd)

    monkeypatch.setattr(Workflows, "_recovered", closing)
    monkeypatch.setattr(Workflows, "_scan", watched)
    desk.service.adopted(desk.parent)
    await until(lambda: tasks_of("Workflows._adopt") == 0)

    # The adoption and the recovery scanned; a delivery to the closed conversation did not.
    assert closed_when_scanned == [False, False]


async def test_close_stops_the_other_runs_when_one_stop_cannot_be_saved(
    desk: Desk, monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    first = await desk.start("return await agent('one')")
    second = await desk.start("return await agent('two')")
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    original = RunStore.write
    left = [OSError("the stop is not saved")]

    def failing(store: RunStore, files: RunFiles, record: RunRecord) -> None:
        if record.id == first.id and record.status == "stopping" and left:
            raise left.pop()
        original(store, files, record)

    monkeypatch.setattr(RunStore, "write", failing)
    await desk.service.close()
    assert f"Could not request workflow {first.id} to stop" in caplog.text
    assert desk.store.read(desk.files(second)).stop_cause == "process"
    stopped = desk.store.read(desk.files(first))
    assert (stopped.status, stopped.detail) == ("failed", "the stop is not saved")
    assert desk.service.live() == ()


async def test_close_warns_after_its_deadline_and_goes_on_waiting_for_cleanup(
    desk: Desk, monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    monkeypatch.setattr(service_module, "CLEANUP_WARNING_SECONDS", 0.05)
    slow = SlowCleanup()
    desk.runner.delegate = slow
    run = await desk.start("return await agent('wait')")
    await asyncio.wait_for(slow.entered.get(), GUARD_SECONDS)
    closing = asyncio.create_task(desk.service.close())
    try:
        await asyncio.wait_for(slow.cleaning.wait(), GUARD_SECONDS)
        await eventually(lambda: "Still waiting for 1 workflow cleanup tasks" in caplog.text)
        assert not closing.done()
    finally:
        slow.cleaned.set()
    await asyncio.wait_for(closing, GUARD_SECONDS)
    assert desk.store.read(desk.files(run)).status == "stopped"


async def test_close_reports_a_cleanup_that_failed(
    desk: Desk, monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    await desk.start("return await agent('wait')")
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    original = RunStore.write
    left = [OSError("the final record cannot be written")]

    def failing(store: RunStore, files: RunFiles, record: RunRecord) -> None:
        if record.status == "stopped" and left:
            raise left.pop()
        original(store, files, record)

    monkeypatch.setattr(RunStore, "write", failing)
    await desk.service.close()
    assert "Workflow cleanup reported: the final record cannot be written" in caplog.text
    assert desk.service.live() == ()


async def test_a_live_run_is_listed_as_it_stands_in_this_process(desk: Desk) -> None:
    run = await desk.start("return await agent('wait')")
    order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    (listed,) = await desk.service.listed(desk.harness.cwd)
    assert (listed.run_id, listed.status, listed.here) == (run.id, "running", True)
    summary, rows, _, _, _ = await desk.service.detail(desk.harness.cwd, run.id)
    assert (summary.status, summary.here) == ("running", True)
    assert [row.key for row in rows] == [order.key]
    desk.runner.delegate.release(order.key)
    assert (await desk.done(run)).status == "completed"


async def test_a_conversation_closed_before_its_recovery_is_delivered_nothing(
    desk: Desk,
) -> None:
    record = await desk.done(await desk.start("return 1"))
    other = await desk.harness.agent(session_id="closed-parent")
    files = desk.store.files(desk.harness.cwd, record.id)
    desk.store.write(files, record.model_copy(update={"parent_session": other.id, "notice": None}))
    await other.close()
    desk.service.adopted(other)
    await until(lambda: tasks_of("Workflows._adopt") == 0)
    assert not any(isinstance(e.data, WorkflowEndedEvent) for e in other.session.events)
    assert desk.store.read(files).notice is None


async def test_progress_drops_an_id_whose_run_is_no_longer_here(desk: Desk) -> None:
    run = await desk.start("return await agent('wait')")
    order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    # The ticker keeps its own guard: an id left behind must never stop progress.
    dirty: set[str] = vars(desk.service)["_dirty"]
    dirty.add("gone")
    run.log("still working")
    await eventually(lambda: "gone" not in dirty)
    assert all(update.summary.run_id != "gone" for update in desk.updates)
    desk.runner.delegate.release(order.key)
    assert (await desk.done(run)).status == "completed"


# A merge into the parent checkout, and saved workflows that lead elsewhere


def checkouts(desk: Desk, monkeypatch: pytest.MonkeyPatch) -> None:
    """Make the harness a repository, and give each run of the desk a durable checkout manager."""
    cwd = desk.harness.cwd
    git(cwd, "init", "--quiet")
    (cwd / "one.txt").write_text("old\n", encoding="utf-8")
    git(cwd, "add", "--all")
    git(cwd, "commit", "--quiet", "-m", "first")
    sandbox = desk.harness.ctx.get(SANDBOX)
    assert sandbox is not None
    sandbox.set_mode(desk.parent.session, "workspace-write")
    original = desk.runner.for_run
    config = desk.service.config.model_copy(update={"min_free_bytes": 0})

    def for_run(
        run_id: str,
        *,
        usage: IsolationUsage = EMPTY_ISOLATION,
        changed: Callable[[IsolationUsage], None],
        name: str | None = None,
    ) -> AgentRunner:
        runner = original(run_id, usage=usage, changed=changed, name=name)
        isolation = Isolation(lambda _cwd: GIT).for_run(
            run_id, config, usage=usage, changed=changed
        )
        setattr(runner, "isolation", isolation)  # noqa: B010 - the stand-in runner has no field
        return runner

    monkeypatch.setattr(desk.runner, "for_run", for_run)


@needs_git
@pytest.mark.parametrize(
    ("ask_merge", "approvals", "askable", "answer", "asked", "merged"),
    [
        (True, "ask", True, "allowed-once", True, True),
        (True, "ask", True, "rejected", True, False),
        (True, "ask", True, None, True, False),
        # Ultracode, an allow rule or a grant let the run through unasked; headless never asks.
        (False, "ask", True, "rejected", False, True),
        (True, "never", True, "rejected", False, True),
        # A yes given where no frontend puts a run's questions to anyone (an editor over ACP,
        # an interface that never asked about workflows): it merges as before, unasked.
        (True, "ask", False, "rejected", False, True),
    ],
)
async def test_a_merge_into_the_parent_checkout_asks_the_person_who_agreed_to_the_run(
    desk: Desk,
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
    ask_merge: bool,
    approvals: str,
    askable: bool,
    answer: RunAnswer | None,
    asked: bool,
    merged: bool,
) -> None:
    apart(monkeypatch, tmp_path)
    checkouts(desk, monkeypatch)
    monkeypatch.setattr(
        desk.service, "_config", desk.service.config.model_copy(update={"approvals": approvals})
    )
    cwd = desk.harness.cwd
    before = git(cwd, "rev-parse", "HEAD")
    questions: list[RunQuestion] = []
    runs: list[Run] = []

    async def ask(question: RunQuestion) -> RunAnswer | None:
        questions.append(question)
        # The person is asked while the run goes on, holding no lock of its repository.
        assert runs[0].status == "running"
        return answer

    desk.harness.ctx.on(WORKFLOW_ASK, ask)
    places: list[RunPlace] = []

    def reached(place: RunPlace) -> bool | None:
        places.append(place)
        return True

    if askable:
        desk.harness.ctx.on(WORKFLOW_ASKABLE, reached)
    body = "w = await worktree('pkg')\nawait agent('write', cwd=w)\nreturn await merge(w)"
    request = StartRequest(script(body), SOURCE, None, call_id="tool-call", ask_merge=ask_merge)
    run = await desk.service.start(desk.parent, request)
    runs.append(run)
    # Only a run that would ask looks whether the questions of its conversation reach anyone.
    looked = askable and ask_merge and approvals == "ask"
    assert places == ([RunPlace(desk.parent.id, desk.parent.cwd)] if looked else [])
    order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    assert order.cwd is not None
    (Path(order.cwd) / "two.txt").write_text("new\n", encoding="utf-8")
    desk.runner.delegate.release(order.key)
    # Real worktree merges launch many git processes. Use the same deadlock guard
    # as test_worktree_primitives on busy Windows hosts.
    record = await desk.done(run, guard_seconds=60)
    assert record.ask_merge is (ask_merge and approvals == "ask" and askable)
    name = f"{run.id[-8:]}-pkg"
    if asked:
        (question,) = questions
        assert (question.run_id, question.run_name, question.parent_session_id) == (
            run.id,
            run.name,
            desk.parent.id,
        )
        assert (question.key, question.label, question.phase) == ("", f"merge:{name}", None)
        assert question.run_standing is None
        request_of = question.request
        assert request_of.session is desk.parent.session
        assert request_of.tool == "workflow"
        assert request_of.standing is None
        assert request_of.target == f"merge the worktree {name} into the parent checkout {cwd}"
    else:
        assert questions == []
    if merged:
        assert record.status == "completed"
        assert git(cwd, "show", "HEAD:two.txt") == "new"
        assert git(cwd, "rev-parse", "HEAD^1") == before
    else:
        assert record.status == "failed"
        said = "the user said no" if answer == "rejected" else "nobody answered"
        assert f"[merge:{name}] {said} when asked to merge {name}" in (record.detail or "")
        # The parent checkout is as it was, and the worktree keeps its work for another try.
        assert git(cwd, "rev-parse", "HEAD") == before
        assert git(cwd, "status", "--porcelain") == ""
        assert not (cwd / "two.txt").exists()


async def test_a_merge_is_asked_about_only_in_the_runs_own_adopted_conversation(
    desk: Desk,
) -> None:
    run = await desk.start("return 1")
    await desk.done(run)

    @dataclass
    class Elsewhere:
        id: str
        name: str
        parent_session_id: str

    merging = desk.service._merging_asked  # pyright: ignore[reportPrivateUsage]
    elsewhere = Elsewhere(run.id, run.name, "another-conversation")
    assert await merging(cast("RunHandle", elsewhere), "pkg", desk.harness.cwd) is None
    desk.parent.session.close()
    assert await merging(run, "pkg", desk.harness.cwd) is None


async def started_with(desk: Desk, consented: tuple[ConsentedRecord, ...]) -> tuple[Run, str]:
    """Start a run agreed to with these places, which waits on an agent before its nested call."""
    body = "await agent('wait')\nawait workflow('judge')\nreturn 'ran'"
    request = StartRequest(script(body), SOURCE, None, call_id="tool-call", consented=consented)
    run = await desk.service.start(desk.parent, request)
    order = await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    return run, order.key


async def test_a_nested_name_that_leads_elsewhere_than_when_agreed_to_is_not_run(
    desk: Desk,
) -> None:
    home = desk.harness.cwd.parent / "saved-home"
    desk.service.saved.home = home
    project = desk.harness.cwd / ".clavilux" / "workflows"
    # Nothing had the name when the run was agreed to; the user's own file comes after.
    run, key = await started_with(desk, (ConsentedRecord(name="judge"),))
    kept_workflow(home, "judge", "return 'the user'")
    users = (await desk.service.saved.chosen(desk.harness.cwd, "judge"))[0].file
    desk.runner.delegate.release(key)
    record = await desk.done(run)
    assert record.status == "failed"
    assert (
        f"workflow('judge') was agreed to as no saved workflow and now leads to the home file "
        f"{users}: it is not run"
    ) in (record.detail or "")
    # Agreed to as the user's file, which is still the one: it runs.
    agreed = (ConsentedRecord(name="judge", place="home", path=str(users)),)
    run, key = await started_with(desk, agreed)
    desk.runner.delegate.release(key)
    record = await desk.done(run)
    assert (record.status, record.consented) == ("completed", agreed)
    assert not any("agreed to" in line for line in run.log_lines())
    # A project file of the same name comes after the consent, before the nested call.
    run, key = await started_with(desk, agreed)
    kept_workflow(project, "judge", "return 'the project'")
    found = (await desk.service.saved.chosen(desk.harness.cwd, "judge"))[0].file
    desk.runner.delegate.release(key)
    record = await desk.done(run)
    told = (
        f"workflow('judge') was agreed to as the home file {users} and now leads to the "
        f"project file {found}: it is not run"
    )
    assert record.status == "failed"
    assert told in (record.detail or "")
    assert any(told in line for line in run.log_lines())
    # A resume holds to the same consent, unless it is agreed to anew with the new place.
    again = await desk.service.resume(desk.harness.cwd, run.id, parent=desk.parent)
    held = await desk.done(again)
    assert held.consented == agreed
    assert told in (held.detail or "")
    anew = (ConsentedRecord(name="judge", place="project", path=str(found)),)
    third = await desk.service.resume(
        desk.harness.cwd, again.id, parent=desk.parent, consented=anew
    )
    ran = await desk.done(third)
    assert (ran.status, ran.consented) == ("completed", anew)
    # Agreed to as the built-in one, which the project's file now shadows. The runs so far spent
    # the budget of the task: this one is of a task of its own.
    desk.parent.session.append(UserMessageEvent(message=user("Judge again +100 tokens +$7")))
    run, key = await started_with(desk, (ConsentedRecord(name="judge", place="builtin"),))
    desk.runner.delegate.release(key)
    record = await desk.done(run)
    assert (
        f"workflow('judge') was agreed to as the built-in one and now leads to the project "
        f"file {found}: it is not run"
    ) in (record.detail or "")


async def test_a_record_without_consented_places_runs_nested_names_as_before(desk: Desk) -> None:
    # Older records and requests hold no places: the name leads where it leads now.
    kept_workflow(desk.harness.cwd / ".clavilux" / "workflows", "judge", "return 'the project'")
    run = await desk.start("return await workflow('judge')")
    record = await desk.done(run)
    assert record.consented is None
    assert "consented" not in json.loads(desk.files(run).record.read_text())
    assert record.status == "completed"
    assert json.loads(desk.files(run).result.read_text()) == "the project"

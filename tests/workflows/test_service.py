"""The service joins real runs, durable files, session logs and frontend ownership."""

from __future__ import annotations

import asyncio
import json
import os
import sys
from collections.abc import AsyncIterator, Callable, Iterable, Sequence
from dataclasses import dataclass, replace
from pathlib import Path
from typing import TypeVar

import pytest
from pydantic import JsonValue

import columbina.approval
import columbina.fs
import columbina.permissions
import columbina.sandbox
from columbina import worktrees
from columbina.agent import Agent
from columbina.agent.inbox import INBOX, InboxSplicedEvent
from columbina.kernel import Context
from columbina.llm import Usage
from columbina.permissions import Permissions, PolicyLease
from columbina.prices import Money, SpentElsewhereEvent
from columbina.session import AsideEvent, EventData, Session, SessionEvent, UserMessageEvent
from columbina.workflows.agents import WorkflowAgents
from columbina.workflows.config import Config
from columbina.workflows.events import (
    WORKFLOW_ENDED,
    WORKFLOW_EVENTS,
    WORKFLOW_UPDATE,
    RunEnded,
    RunUpdate,
    WorkflowAgentEvent,
    WorkflowEndedEvent,
    WorkflowStartedEvent,
)
from columbina.workflows.isolation import IsolationUsage
from columbina.workflows.journal import BegunLine, JournalFile, JournalLine, read_journal
from columbina.workflows.mode import Mode
from columbina.workflows.records import RunFiles, RunRecord, RunStore, UsageRecord
from columbina.workflows.run import Run
from columbina.workflows.service import StartRequest, Workflows
from columbina.workflows.spending import SpendScope, TaskSpendStore
from columbina.workflows.types import (
    AgentOrder,
    AgentRef,
    AgentResult,
    AgentRunner,
    RunContext,
    RunError,
    RunSource,
)
from support.loop import Harness, user
from support.workflows import FakeRunner, result, script

# Guessed scheduling guard, not a product latency limit. All ordering uses rendezvous.
GUARD_SECONDS = 10
SOURCE = RunSource("inline", None, None, True)
EMPTY_ISOLATION = IsolationUsage()
EventT = TypeVar("EventT", bound=EventData)


async def until(predicate: Callable[[], bool]) -> None:
    async with asyncio.timeout(GUARD_SECONDS):
        while not predicate():  # noqa: ASYNC110 - observe independent real tasks
            await asyncio.sleep(0)


def delivered(desk: Desk, run: Run) -> bool:
    notice = desk.store.read(desk.files(run)).notice
    return notice is not None and notice.delivered


class Runner(WorkflowAgents):
    """Typed runner seam; the interpreter, pool, journal and service remain real."""

    def __init__(self) -> None:
        self.delegate = FakeRunner()
        self.bindings: list[tuple[str, IsolationUsage, str | None]] = []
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
        return self.delegate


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

    async def done(self, run: Run) -> RunRecord:
        await asyncio.wait_for(self.service.wait_cleaned(run.id), GUARD_SECONDS)
        return self.store.read(self.files(run))


async def made(
    harness: Harness,
    monkeypatch: pytest.MonkeyPatch,
    *,
    background: bool = True,
    home: Path | None = None,
    declared_prices: bool = True,
) -> Desk:
    for plugin in (columbina.fs, columbina.sandbox, columbina.approval, columbina.permissions):
        await harness.ctx.plugin(plugin)
    harness.sessions.declare(harness.ctx, *WORKFLOW_EVENTS)
    if declared_prices:
        harness.sessions.declare(harness.ctx, SpentElsewhereEvent)
    runner = Runner()
    config = Config(home=home or harness.cwd.parent / "runs", background=background)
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
        from columbina.tools import ToolFailure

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
    sandbox = desk.harness.ctx.get(columbina.sandbox.SANDBOX)
    assert sandbox is not None
    sandbox.set_mode(desk.parent.session, "read-only")
    first = await desk.start("return 3")
    await desk.done(first)
    run = await desk.start("return await agent('wait')")
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    loaded, source = await run.resolve(None, str(desk.files(first).script))
    assert loaded.source == desk.files(first).script.read_text()
    assert source.may_choose_model
    with pytest.raises(OSError, match="Saved workflows are not there yet"):
        await run.resolve("not-yet-saved", None)
    with pytest.raises(OSError, match="needs a script path"):
        await run.resolve(None, None)
    outside = desk.harness.cwd.parent / "forbidden-workflow.py"
    outside.write_text(script("return 1").source, encoding="utf-8")
    with pytest.raises(OSError, match="outside the parent's working directory"):
        await run.resolve(None, str(outside))


async def test_owned_artifact_location_does_not_bypass_explicit_read_rules(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    from columbina.permissions import RuleSet
    from columbina.permissions.rules import parse_rule

    first = await desk.start()
    await desk.done(first)
    permissions = desk.harness.ctx.get(columbina.permissions.PERMISSIONS)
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

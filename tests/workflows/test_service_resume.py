"""Resume claims, crash preparation and current authority against real saved runs."""

from __future__ import annotations

import asyncio
import json
from collections.abc import AsyncIterator, Sequence
from dataclasses import replace
from pathlib import Path
from typing import Literal

import pytest

from columbina.permissions import PERMISSIONS, Permissions, PolicyLease, RuleSet
from columbina.plan import PlanModeEvent
from columbina.sandbox import SANDBOX
from columbina.session import Session, UserMessageEvent
from columbina.session.lock import FileLock
from columbina.workflows.config import SWITCHED_OFF, Config
from columbina.workflows.directives import TASK, TaskState
from columbina.workflows.events import WorkflowStartedEvent
from columbina.workflows.journal import BegunLine, IssuedLine, JournalLine, read_journal
from columbina.workflows.records import (
    AgentRecord,
    CountsRecord,
    IsolationRecord,
    RunFiles,
    RunRecord,
    RunStore,
    RunStoreError,
    new_run_id,
)
from columbina.workflows.run import Run
from columbina.workflows.script import MAX_SOURCE, ScriptInvalid
from columbina.workflows.service import Workflows, ceilings
from columbina.workflows.spending import SpendScope, TaskSpendStore
from columbina.workflows.types import Edit, EditsInvalid, RunError, RunSource
from support.loop import Harness, user
from support.workflows import script
from workflows.test_records import sample
from workflows.test_service import (
    GUARD_SECONDS,
    AccountingRunner,
    Desk,
    locked_on_creation,
    made,
    until,
)


@pytest.fixture
async def desk(harness: Harness, monkeypatch: pytest.MonkeyPatch) -> AsyncIterator[Desk]:
    value = await made(harness, monkeypatch, background=False)
    try:
        yield value
    finally:
        await value.service.close()


async def failed(desk: Desk, *, body: str = "return 1 / 0") -> Run:
    run = await desk.start(body, args={"previous": True})
    record = await desk.done(run)
    assert record.status == "failed"
    return run


def prepared(desk: Desk, previous: Run, *, linked: bool) -> tuple[RunFiles, RunRecord]:
    old_files = desk.files(previous)
    old = desk.store.read(old_files)
    successor = old.model_copy(
        update={
            "id": new_run_id(old.created_at + 1),
            "status": "starting",
            "created_at": old.created_at + 1,
            "started_at": None,
            "ended_at": None,
            "resumed_from": old.id,
            "resumed_by": None,
            "stop_cause": None,
            "notice": None,
            "returned": False,
            "detail": None,
        }
    )
    files = desk.store.create(successor, script("return args").source, {"prepared": True})
    if linked:
        desk.store.write(old_files, old.model_copy(update={"resumed_by": successor.id}))
    return files, successor


async def test_resume_claim_is_unique_and_link_is_durable_before_begin(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    old = await failed(desk)
    started: list[str] = []
    original = Run.begin

    def checked(run: Run) -> None:
        ancestor = desk.store.read(desk.files(old))
        assert ancestor.resumed_by == run.id
        assert desk.store.read(desk.files(run)).started_at is None
        started.append(run.id)
        original(run)

    monkeypatch.setattr(Run, "begin", checked)
    results = await asyncio.gather(
        *(desk.service.resume(desk.harness.cwd, old.id, parent=desk.parent) for _ in range(2)),
        return_exceptions=True,
    )
    resumed = [value for value in results if isinstance(value, Run)]
    errors = [value for value in results if isinstance(value, RunError)]
    assert len(resumed) == len(errors) == 1
    assert errors[0].code == "RUN_STATE"
    assert resumed[0].id in str(errors[0])
    await desk.done(resumed[0])
    assert started == [resumed[0].id]
    assert len(desk.store.listed(desk.harness.cwd)) == 2


@pytest.mark.parametrize("call_id", [None, "resume-call"])
async def test_a_resume_is_shown_under_the_call_that_asked_for_it(
    desk: Desk, call_id: str | None
) -> None:
    old = await failed(desk)
    if call_id is None:
        resumed = await desk.service.resume(desk.harness.cwd, old.id, parent=desk.parent)
    else:
        resumed = await desk.service.resume(
            desk.harness.cwd, old.id, parent=desk.parent, call_id=call_id
        )
    saved = await desk.done(resumed)
    started = [
        event.data
        for event in desk.parent.session.events
        if isinstance(event.data, WorkflowStartedEvent) and event.data.run_id == resumed.id
    ]
    assert saved.call_id == call_id
    assert [event.call_id for event in started] == [call_id]
    assert resumed.summary().call_id == call_id


async def test_resume_cannot_take_a_locked_record(desk: Desk) -> None:
    old = await failed(desk)
    lock = desk.store.lock(desk.files(old))
    assert lock is not None
    try:
        with pytest.raises(RunError) as refused:
            await desk.service.resume(desk.harness.cwd, old.id, parent=desk.parent)
        assert refused.value.code == "RUN_ELSEWHERE"
        assert desk.store.read(desk.files(old)).resumed_by is None
        assert len(desk.store.listed(desk.harness.cwd)) == 1
    finally:
        lock.release()


async def test_resume_requires_the_original_live_adopted_parent(desk: Desk) -> None:
    old = await failed(desk)
    with pytest.raises(RunError, match="Adopt the original"):
        await desk.service.resume(desk.harness.cwd, old.id)
    other = await desk.harness.agent(session_id="other-parent")
    desk.service.adopted(other)
    with pytest.raises(RunError, match="original conversation"):
        await desk.service.resume(desk.harness.cwd, old.id, parent=other)
    await desk.parent.close()
    with pytest.raises(RunError, match="Adopt this conversation"):
        await desk.service.resume(desk.harness.cwd, old.id, parent=desk.parent)
    assert desk.store.read(desk.files(old)).resumed_by is None


async def test_user_stop_needs_an_explicit_frontend_resume(desk: Desk) -> None:
    old = await desk.start("return await agent('waiting')")
    await asyncio.wait_for(desk.runner.delegate.entered.get(), GUARD_SECONDS)
    desk.service.stop(old.id)
    await desk.done(old)
    with pytest.raises(RunError, match="explicit frontend"):
        await desk.service.resume(desk.harness.cwd, old.id, parent=desk.parent)
    resumed = await desk.service.resume(
        desk.harness.cwd,
        old.id,
        parent=desk.parent,
        user_requested=True,
        script=script("return 7"),
    )
    assert (await desk.done(resumed)).status == "completed"
    assert json.loads(desk.files(resumed).result.read_text()) == 7


@pytest.mark.parametrize("cause", ["user", "process"])
async def test_a_stop_cut_short_by_a_crash_still_needs_an_explicit_frontend_resume(
    desk: Desk, cause: Literal["user", "process"]
) -> None:
    old = await failed(desk)
    files = desk.files(old)
    # The process died while it was cleaning up the stop: the record is still live on disk.
    desk.store.write(
        files,
        desk.store.read(files).model_copy(update={"status": "stopping", "stop_cause": cause}),
    )
    with pytest.raises(RunError, match="explicit frontend"):
        await desk.service.resume(desk.harness.cwd, old.id, parent=desk.parent)
    repaired = desk.store.read(files)
    assert (repaired.status, repaired.stop_cause) == ("interrupted", cause)
    assert repaired.resumed_by is None
    assert len(desk.store.listed(desk.harness.cwd)) == 1


@pytest.mark.parametrize("old_text", ["", "missing", "1"])
async def test_edits_require_one_exact_nonempty_match(desk: Desk, old_text: str) -> None:
    old = await failed(desk, body="x = 1\nreturn 1 / 0")
    original = desk.files(old).script.read_bytes()
    with pytest.raises(EditsInvalid) as refused:
        await desk.service.resume(
            desk.harness.cwd, old.id, parent=desk.parent, edits=(Edit(old_text, "replacement"),)
        )
    assert refused.value.index == 1
    assert desk.files(old).script.read_bytes() == original
    assert desk.store.read(desk.files(old)).resumed_by is None
    assert len(desk.store.listed(desk.harness.cwd)) == 1


async def test_invalid_edited_source_does_not_claim_the_old_run(desk: Desk) -> None:
    old = await failed(desk)
    with pytest.raises(ScriptInvalid):
        await desk.service.resume(
            desk.harness.cwd,
            old.id,
            parent=desk.parent,
            edits=(Edit("return 1 / 0", "import os"),),
        )
    with pytest.raises(EditsInvalid, match="replacement script"):
        await desk.service.resume(
            desk.harness.cwd,
            old.id,
            parent=desk.parent,
            script=script("return 1"),
            edits=(Edit("return", "return"),),
        )
    assert desk.store.read(desk.files(old)).resumed_by is None


@pytest.mark.parametrize("args_given", [False, True])
async def test_resume_edits_freeze_source_and_distinguish_explicit_null_args(
    desk: Desk, args_given: bool
) -> None:
    old = await failed(desk)
    resumed = await desk.service.resume(
        desk.harness.cwd,
        old.id,
        parent=desk.parent,
        edits=(Edit("return 1 / 0", "return args"),),
        args=None,
        args_given=args_given,
    )
    await desk.done(resumed)
    files = desk.files(resumed)
    expected = None if args_given else {"previous": True}
    assert json.loads(files.args.read_text()) == expected
    assert json.loads(files.result.read_text()) == expected
    assert "return 1 / 0" in desk.files(old).script.read_text()
    assert "return args" in files.script.read_text()
    assert resumed.record.source.kind == "resumed"


async def test_prepared_tool_source_is_used_without_rereading_the_saved_script(desk: Desk) -> None:
    old = await failed(desk)
    frozen = script("return args")
    source = RunSource("file", str(desk.harness.cwd / "explicit.py"), None, False)
    desk.files(old).script.write_text("import os", encoding="utf-8")
    resumed = await desk.service.resume(
        desk.harness.cwd,
        old.id,
        parent=desk.parent,
        script=frozen,
        source=source,
        args={"frozen": True},
        args_given=True,
    )
    assert (await desk.done(resumed)).status == "completed"
    assert desk.files(resumed).script.read_text() == frozen.source
    assert not resumed.record.source.may_choose_model


async def test_resume_keeps_replay_budget_chain_and_isolation_but_uses_current_task(
    desk: Desk,
) -> None:
    old = await failed(desk)
    record = desk.store.read(desk.files(old)).model_copy(
        update={
            "spent0": 23,
            "budget_total": 100,
            "isolation": IsolationRecord(calls=2, copied_bytes=47),
        }
    )
    desk.store.write(desk.files(old), record)
    desk.parent.session.append(UserMessageEvent(message=user("Continue carefully +500 tokens +$3")))
    current = TASK.of(desk.parent.session)
    resumed = await desk.service.resume(
        desk.harness.cwd,
        old.id,
        parent=desk.parent,
        script=script("return [budget.total, budget.spent()]"),
    )
    saved = await desk.done(resumed)
    assert (saved.budget_total, saved.spent0) == (100, 23)
    assert json.loads(desk.files(resumed).result.read_text()) == [100, 23]
    assert saved.chain_id == record.chain_id
    assert saved.task_seq == current.begun_at != record.task_seq
    assert saved.task_caps == {"USD": 3}
    assert saved.caps == record.caps == {"USD": 7}
    assert saved.isolation.calls == 2
    assert saved.isolation.copied_bytes == 47
    assert desk.runner.bindings[-1][1].calls == 2


async def test_resume_intersects_sandbox_plan_and_visible_tools(desk: Desk) -> None:
    desk.harness.sessions.declare(desk.harness.ctx, PlanModeEvent)
    sandbox = desk.harness.ctx.get(SANDBOX)
    assert sandbox is not None
    sandbox.set_mode(desk.parent.session, "danger-full-access")
    old = await failed(desk)
    record = desk.store.read(desk.files(old)).model_copy(update={"tools": ("read", "write")})
    desk.store.write(desk.files(old), record)
    sandbox.set_mode(desk.parent.session, "read-only")
    desk.parent.session.append(PlanModeEvent(on=True))
    resumed = await desk.service.resume(
        desk.harness.cwd, old.id, parent=desk.parent, script=script("return 1")
    )
    saved = await desk.done(resumed)
    assert saved.sandbox == "read-only"
    assert saved.plan
    assert set(saved.tools or ()) <= {"read", "write"}
    assert saved.policy is not None
    assert saved.policy.sandbox == "read-only"
    assert saved.policy.plan


async def test_missing_recorded_lease_still_requires_fresh_policy(desk: Desk) -> None:
    old = await failed(desk)
    record = desk.store.read(desk.files(old)).model_copy(
        update={"policy": None, "sandbox": "read-only"}
    )
    desk.store.write(desk.files(old), record)
    resumed = await desk.service.resume(
        desk.harness.cwd, old.id, parent=desk.parent, script=script("return 1")
    )
    saved = await desk.done(resumed)
    assert saved.policy is not None
    assert saved.policy.parent_session_id == desk.parent.id
    assert saved.sandbox == "read-only"


async def test_old_and_current_rule_denials_both_survive_resume(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    from columbina.permissions.rules import parse_rule

    permissions = desk.harness.ctx.get(PERMISSIONS)
    assert permissions is not None
    base = await permissions.lease(desk.parent.session)
    old_deny = parse_rule("read(secret.txt)")
    new_deny = parse_rule("read(current.txt)")
    leases = [
        replace(base, rules=RuleSet(deny=(old_deny,))),
        replace(base, rules=RuleSet(deny=(new_deny,))),
    ]

    async def chosen(_permissions: Permissions, _session: Session) -> PolicyLease:
        return leases.pop(0)

    monkeypatch.setattr(Permissions, "lease", chosen)
    old = await failed(desk)
    resumed = await desk.service.resume(
        desk.harness.cwd, old.id, parent=desk.parent, script=script("return 1")
    )
    saved = await desk.done(resumed)
    assert saved.policy is not None
    assert saved.policy.runtime().rules.deny == (old_deny, new_deny)


async def test_failed_link_discards_only_its_unstarted_successor(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    old = await failed(desk)
    original = RunStore.write

    def fail_link(store: RunStore, files: RunFiles, record: RunRecord) -> None:
        if record.id == old.id and record.resumed_by is not None:
            raise OSError("link write failed")
        original(store, files, record)

    monkeypatch.setattr(RunStore, "write", fail_link)
    with pytest.raises(OSError, match="link write failed"):
        await desk.service.resume(desk.harness.cwd, old.id, parent=desk.parent)
    assert desk.store.read(desk.files(old)).resumed_by is None
    assert len(desk.store.listed(desk.harness.cwd)) == 1
    lock = desk.store.lock(desk.files(old))
    assert lock is not None
    lock.release()


async def test_unlinked_preparation_is_removed_without_execution(desk: Desk) -> None:
    old = await failed(desk)
    files, successor = prepared(desk, old, linked=False)
    listed = await desk.service.listed(desk.harness.cwd, superseded=True)
    assert [item.run_id for item in listed] == [old.id]
    assert not files.directory.exists()
    assert not any(id == successor.id for id, _, _ in desk.runner.bindings)


async def test_linked_preparation_runs_once_and_keeps_its_id(desk: Desk) -> None:
    old = await failed(desk)
    files, successor = prepared(desk, old, linked=True)
    desk.parent.session.append(
        WorkflowStartedEvent(
            call_id=None,
            run_id=successor.id,
            name=successor.name,
            description=successor.description,
            script=str(files.script),
            resumed_from=old.id,
        )
    )
    await desk.service.listed(desk.harness.cwd)
    await desk.service.wait_cleaned(successor.id)
    await desk.service.listed(desk.harness.cwd)
    assert desk.store.read(files).status == "completed"
    assert json.loads(files.result.read_text()) == {"prepared": True}
    assert sum(id == successor.id for id, _, _ in desk.runner.bindings) == 1
    assert (
        sum(
            isinstance(event.data, WorkflowStartedEvent) and event.data.run_id == successor.id
            for event in desk.parent.session.events
        )
        == 1
    )


async def test_linked_preparation_waits_for_live_parent_readoption(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    old = await failed(desk)
    await desk.parent.close()
    files, successor = prepared(desk, old, linked=True)
    listed = await desk.service.listed(desk.harness.cwd)
    assert len(listed) == 1
    assert listed[0].status == "starting"
    assert not any(id == successor.id for id, _, _ in desk.runner.bindings)
    parent = await desk.harness.agents.resume(desk.harness.ctx, desk.parent.spec, desk.parent.id)
    monkeypatch.setattr(parent, "wake", lambda: None)
    desk.service.adopted(parent)
    await until(lambda: any(id == successor.id for id, _, _ in desk.runner.bindings))
    await desk.service.wait_cleaned(successor.id)
    assert desk.store.read(files).status == "completed"


async def test_switched_off_a_prepared_successor_waits_and_begins_once_switched_on(
    desk: Desk, caplog: pytest.LogCaptureFixture
) -> None:
    old = await failed(desk)
    files, successor = prepared(desk, old, linked=True)
    desk.service.config.enabled = False
    listed = await desk.service.listed(desk.harness.cwd)
    assert [(item.run_id, item.status) for item in listed if item.run_id == successor.id] == [
        (successor.id, "starting")
    ]
    assert not any(id == successor.id for id, _, _ in desk.runner.bindings)
    assert desk.store.read(files).status == "starting"
    # It was kept back, and not refused by a start that the recovery logged and passed over.
    assert "Could not recover" not in caplog.text
    # The next start of the program reads the settings anew: switched on, it begins.
    desk.service.config.enabled = True
    await desk.service.listed(desk.harness.cwd)
    await desk.service.wait_cleaned(successor.id)
    assert desk.store.read(files).status == "completed"
    assert sum(id == successor.id for id, _, _ in desk.runner.bindings) == 1


async def test_switched_off_no_frontend_resumes_or_starts_a_run(desk: Desk) -> None:
    old = await failed(desk)
    desk.service.config.enabled = False
    with pytest.raises(RunError, match="switched off in the settings") as resumed:
        await desk.service.resume(desk.harness.cwd, old.id, parent=desk.parent, user_requested=True)
    with pytest.raises(RunError, match="switched off in the settings") as started:
        await desk.start()
    assert resumed.value.code == started.value.code == "RUN_STATE"
    assert str(resumed.value) == SWITCHED_OFF
    assert desk.store.read(desk.files(old)).resumed_by is None
    assert len(desk.store.listed(desk.harness.cwd)) == 1
    assert desk.service.live() == ()


async def test_started_crash_successor_is_interrupted_without_automatic_fork(desk: Desk) -> None:
    old = await failed(desk)
    files, successor = prepared(desk, old, linked=True)
    desk.store.write(files, successor.model_copy(update={"status": "running", "started_at": 1}))
    listed = await desk.service.listed(desk.harness.cwd)
    assert len(listed) == 1
    assert listed[0].status == "interrupted"
    assert desk.store.read(files).stop_cause == "crash"
    assert not any(id == successor.id for id, _, _ in desk.runner.bindings)
    assert len(desk.store.listed(desk.harness.cwd)) == 2


async def test_unlinked_preparation_with_unknown_files_is_retained(desk: Desk) -> None:
    old = await failed(desk)
    files, successor = prepared(desk, old, linked=False)
    extra = files.directory / "keep-this.txt"
    extra.write_text("work that must survive", encoding="utf-8")
    # The retained preparation is listed as it stands, beside the run it came from.
    listed = await desk.service.listed(desk.harness.cwd, superseded=True)
    assert {(item.run_id, item.status) for item in listed} == {
        (old.id, "failed"),
        (successor.id, "starting"),
    }
    assert extra.read_text() == "work that must survive"
    assert files.record.exists()
    assert not any(id == successor.id for id, _, _ in desk.runner.bindings)


async def test_resume_at_a_different_workspace_never_searches_for_the_record(
    desk: Desk, tmp_path: Path
) -> None:
    old = await failed(desk)
    with pytest.raises(RunError, match="own workspace"):
        await desk.service.resume(tmp_path / "elsewhere", old.id, parent=desk.parent)
    assert desk.store.read(desk.files(old)).resumed_by is None


async def test_resume_preserves_a_frontend_changed_chain_cap_and_durable_chain_spend(
    desk: Desk,
) -> None:
    accounting = AccountingRunner(desk)
    desk.runner.delegate = accounting
    old = await desk.start("return await agent('one')")
    order = await asyncio.wait_for(accounting.entered.get(), GUARD_SECONDS)
    permit = await old.request_permit(order.key)
    await permit.release()
    desk.service.pause(old.id)
    desk.service.proceed(old.id, {"USD": 9})
    accounting.release(order.key)
    before = await desk.done(old)
    assert before.caps == {"USD": 9}
    assert before.chain_spent == {"USD": 2}
    desk.parent.session.append(UserMessageEvent(message=user("New task +500 tokens +$3")))
    resumed = await desk.service.resume(
        desk.harness.cwd, old.id, parent=desk.parent, script=script("return 1")
    )
    after = await desk.done(resumed)
    assert after.caps == {"USD": 9}
    assert after.task_caps == {"USD": 3}
    assert after.chain_spent == {"USD": 2}
    assert after.task_spent == {}
    assert after.money == {}


async def test_a_task_cap_raised_by_continuing_is_kept_by_a_resume_in_the_same_task(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    # In the background a hold waits for the person, who continues the run with a higher cap.
    desk = await made(harness, monkeypatch)
    try:
        accounting = AccountingRunner(desk)
        desk.runner.delegate = accounting
        desk.parent.session.append(UserMessageEvent(message=user("Look closer +$2")))
        old = await desk.start("await agent('one')\nreturn await agent('two')")
        order = await asyncio.wait_for(accounting.entered.get(), GUARD_SECONDS)
        # The first agent has spent the task's $2 already: its first request is held.
        asking = asyncio.ensure_future(old.request_permit(order.key))
        await until(lambda: old.status == "held")
        assert old.record.task_caps == {"USD": 2}
        assert old.record.raised_task_caps == {}
        desk.service.proceed(old.id, {"USD": 7})
        # Recorded apart, and on disk at once: a crash from here on keeps it too.
        assert desk.store.read(desk.files(old)).raised_task_caps == {"USD": 7}
        permit = await asyncio.wait_for(asking, GUARD_SECONDS)
        await permit.release()
        accounting.release(order.key)
        second = await asyncio.wait_for(accounting.entered.get(), GUARD_SECONDS)
        permit = await asyncio.wait_for(old.request_permit(second.key), GUARD_SECONDS)
        await permit.release()
        # The run stops before its second agent ends, as a crash or the user would stop it.
        desk.service.stop(old.id)
        before = await desk.done(old)
        assert before.task_caps == before.raised_task_caps == {"USD": 7}
        assert before.task_spent == {"USD": 4}
        resumed = await desk.service.resume(
            desk.harness.cwd, old.id, parent=desk.parent, user_requested=True
        )
        # The raised ceiling of the task still applies to the successor.
        assert resumed.record.task_caps == {"USD": 7}
        again = await asyncio.wait_for(accounting.entered.get(), GUARD_SECONDS)
        assert again.prompt == "two"
        # Not held: $6 spent are under the raised $7.
        permit = await asyncio.wait_for(resumed.request_permit(again.key), GUARD_SECONDS)
        assert resumed.status == "running"
        await permit.release()
        accounting.release(again.key)
        after = await desk.done(resumed)
        assert after.status == "completed"
        # The successor keeps what was raised, for a resume of its own in this task.
        assert after.task_caps == after.raised_task_caps == {"USD": 7}
        # What was spent stays spent, once: the cached first agent is not charged again.
        assert after.task_spent == after.chain_spent == {"USD": 6}
        assert after.money == {"USD": 2}
        assert len(accounting.children) == 3
    finally:
        await desk.service.close()


def test_a_resume_in_the_same_task_keeps_over_the_present_task_caps_only_what_was_raised(
    tmp_path: Path,
) -> None:
    lowered = Config(home=tmp_path, task_caps={"USD": 3})
    task = TaskState(begun_at=7)
    # The run recorded the higher ceiling of an older configuration, and nobody raised it.
    previous = sample(tmp_path).model_copy(update={"status": "stopped", "task_caps": {"USD": 20}})
    assert previous.task_seq == task.begun_at
    assert ceilings(lowered, task, previous)[1] == {"USD": 3}
    # A cap raised by continuing stays where it is higher than the present one.
    raised = previous.model_copy(update={"raised_task_caps": {"USD": 5, "EUR": 2}})
    assert ceilings(lowered, task, raised)[1] == {"USD": 5, "EUR": 2}
    higher = Config(home=tmp_path, task_caps={"USD": 9})
    assert ceilings(higher, task, raised)[1] == {"USD": 9, "EUR": 2}
    # Another task starts afresh.
    assert ceilings(lowered, TaskState(begun_at=8), raised)[1] == {"USD": 3}
    # Written only where something was raised: an older record reads as nothing raised.
    assert "raised_task_caps" not in previous.model_dump_json()
    kept = RunRecord.model_validate_json(raised.model_dump_json())
    assert kept.raised_task_caps == {"USD": 5, "EUR": 2}


def journal_with(files: RunFiles, record: RunRecord, *, calls: bool) -> bytes:
    """Write what a crash leaves: the begun line, and with calls one issued agent."""
    lines: list[JournalLine] = [BegunLine(run=record.id, resumed_from=record.resumed_from, at=1)]
    if calls:
        lines.append(IssuedLine(key="k", index=0, label="earlier", phase=None, cached=False, at=1))
    content = "".join(line.model_dump_json() + "\n" for line in lines).encode("utf-8")
    files.journal.write_bytes(content)
    return content


def executed(desk: Desk, record: RunRecord) -> bool:
    return any(id == record.id for id, _, _ in desk.runner.bindings)


async def test_a_linked_preparation_whose_journal_holds_no_call_runs_from_a_fresh_one(
    desk: Desk,
) -> None:
    old = await failed(desk)
    files, successor = prepared(desk, old, linked=True)
    # The crash came after the journal's first line and before the record said so.
    journal_with(files, successor, calls=False)
    await desk.service.listed(desk.harness.cwd)
    await desk.service.wait_cleaned(successor.id)
    assert desk.store.read(files).status == "completed"
    assert read_journal(files.journal, successor.id).finished == "completed"
    begun = [line for line in files.journal.read_text().splitlines() if '"begun"' in line]
    assert len(begun) == 1


async def test_a_linked_preparation_whose_journal_holds_a_call_is_retained_unexecuted(
    desk: Desk, caplog: pytest.LogCaptureFixture
) -> None:
    old = await failed(desk)
    files, successor = prepared(desk, old, linked=True)
    journal = journal_with(files, successor, calls=True)
    listed = await desk.service.listed(desk.harness.cwd)
    assert [(item.run_id, item.status) for item in listed] == [(successor.id, "starting")]
    assert "already executed" in caplog.text
    assert files.journal.read_bytes() == journal
    assert not executed(desk, successor)
    lock = desk.store.lock(files)
    assert lock is not None
    lock.release()


async def test_an_unlinked_preparation_that_issued_work_is_retained(
    desk: Desk, caplog: pytest.LogCaptureFixture
) -> None:
    old = await failed(desk)
    files, successor = prepared(desk, old, linked=False)
    journal = journal_with(files, successor, calls=True)
    listed = await desk.service.listed(desk.harness.cwd, superseded=True)
    assert {(item.run_id, item.status) for item in listed} == {
        (old.id, "failed"),
        (successor.id, "starting"),
    }
    assert "already issued work" in caplog.text
    assert files.journal.read_bytes() == journal
    assert not executed(desk, successor)


async def test_a_preparation_whose_ancestor_cannot_be_read_is_retained_unexecuted(
    desk: Desk, caplog: pytest.LogCaptureFixture
) -> None:
    old = await failed(desk)
    files, successor = prepared(desk, old, linked=True)
    desk.files(old).record.write_text("{broken", encoding="utf-8")
    listed = await desk.service.listed(desk.harness.cwd, superseded=True)
    assert [(item.run_id, item.status) for item in listed] == [(successor.id, "starting")]
    assert "has no readable ancestor" in caplog.text
    assert files.record.exists()
    assert not executed(desk, successor)


@pytest.mark.parametrize("held", ["ancestor", "successor"])
async def test_a_preparation_held_by_another_process_is_left_to_it_until_free(
    desk: Desk, held: str
) -> None:
    old = await failed(desk)
    files, successor = prepared(desk, old, linked=True)
    lock = desk.store.lock(desk.files(old) if held == "ancestor" else files)
    assert lock is not None
    try:
        listed = await desk.service.listed(desk.harness.cwd, superseded=True)
        assert {(item.run_id, item.status) for item in listed} == {
            (old.id, "failed"),
            (successor.id, "starting"),
        }
        assert not executed(desk, successor)
    finally:
        lock.release()
    await desk.service.listed(desk.harness.cwd)
    await desk.service.wait_cleaned(successor.id)
    assert desk.store.read(files).status == "completed"


async def test_a_preparation_started_elsewhere_after_the_scan_is_left_as_it_stands(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    old = await failed(desk)
    files, successor = prepared(desk, old, linked=True)
    original = Workflows._scan  # pyright: ignore[reportPrivateUsage]

    def started_elsewhere(service: Workflows, cwd: Path) -> list[tuple[RunFiles, RunRecord]]:
        found = original(service, cwd)
        # Another process starts it between this look and the lock, then dies.
        desk.store.write(files, successor.model_copy(update={"status": "running", "started_at": 1}))
        return found

    monkeypatch.setattr(Workflows, "_scan", started_elsewhere)
    listed = await desk.service.listed(desk.harness.cwd)
    assert [(item.run_id, item.status) for item in listed] == [(successor.id, "running")]
    assert not executed(desk, successor)
    monkeypatch.undo()
    listed = await desk.service.listed(desk.harness.cwd)
    assert [(item.run_id, item.status) for item in listed] == [(successor.id, "interrupted")]
    assert not executed(desk, successor)


async def test_a_linked_preparation_without_a_tool_list_runs_with_the_current_tools(
    desk: Desk,
) -> None:
    old = await failed(desk)
    current = desk.store.read(desk.files(old)).tools
    assert current is not None
    files, successor = prepared(desk, old, linked=True)
    desk.store.write(files, successor.model_copy(update={"tools": None}))
    await desk.service.listed(desk.harness.cwd)
    await desk.service.wait_cleaned(successor.id)
    saved = desk.store.read(files)
    assert saved.status == "completed"
    assert saved.tools == current


async def test_a_resume_of_a_run_without_a_tool_list_keeps_the_current_tools(desk: Desk) -> None:
    old = await failed(desk)
    record = desk.store.read(desk.files(old))
    current = record.tools
    assert current is not None
    desk.store.write(desk.files(old), record.model_copy(update={"tools": None}))
    resumed = await desk.service.resume(
        desk.harness.cwd, old.id, parent=desk.parent, script=script("return 1")
    )
    saved = await desk.done(resumed)
    assert saved.tools == current


async def test_a_crashed_run_has_its_live_agents_marked_interrupted_before_resume(
    desk: Desk,
) -> None:
    old = await failed(desk)
    files = desk.files(old)
    rows = (
        AgentRecord(key="a", index=0, label="working", state="running", queued_at=1),
        AgentRecord(key="b", index=1, label="finished", state="done", queued_at=1),
    )
    desk.store.write(
        files,
        desk.store.read(files).model_copy(
            update={"status": "running", "stop_cause": None, "agents": rows}
        ),
    )
    resumed = await desk.service.resume(
        desk.harness.cwd, old.id, parent=desk.parent, script=script("return 1")
    )
    assert (await desk.done(resumed)).status == "completed"
    repaired = desk.store.read(files)
    assert (repaired.status, repaired.stop_cause) == ("interrupted", "crash")
    assert [row.state for row in repaired.agents] == ["interrupted", "done"]
    assert repaired.counts == CountsRecord(interrupted=1, done=1)
    assert repaired.resumed_by == resumed.id


async def test_a_resume_whose_successor_is_locked_elsewhere_does_not_link_it(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    old = await failed(desk)
    taken: list[FileLock] = []
    locked_on_creation(monkeypatch, taken)
    try:
        with pytest.raises(RunError) as refused:
            await desk.service.resume(desk.harness.cwd, old.id, parent=desk.parent)
        assert refused.value.code == "RUN_ELSEWHERE"
        assert desk.store.read(desk.files(old)).resumed_by is None
        assert len(taken) == 1
    finally:
        for lock in taken:
            lock.release()
    # The unlinked preparation is cleared away by the next listing.
    listed = await desk.service.listed(desk.harness.cwd, superseded=True)
    assert [item.run_id for item in listed] == [old.id]
    assert len(desk.store.listed(desk.harness.cwd)) == 1


async def test_an_over_long_saved_script_is_refused_without_claiming_the_run(desk: Desk) -> None:
    old = await failed(desk)
    desk.files(old).script.write_text("#" * (MAX_SOURCE + 1), encoding="utf-8")
    with pytest.raises(RunStoreError, match=f"longer than {MAX_SOURCE} bytes"):
        await desk.service.resume(desk.harness.cwd, old.id, parent=desk.parent)
    assert desk.store.read(desk.files(old)).resumed_by is None
    assert len(desk.store.listed(desk.harness.cwd)) == 1


async def test_a_record_that_repair_leaves_unended_is_never_resumed(
    desk: Desk, monkeypatch: pytest.MonkeyPatch
) -> None:
    old = await failed(desk)

    def unrepaired(files: RunFiles, record: RunRecord) -> RunRecord:
        return record.model_copy(update={"status": "running"})

    monkeypatch.setattr(desk.service, "_abandoned", unrepaired)
    with pytest.raises(RunError, match="cannot be resumed"):
        await desk.service.resume(desk.harness.cwd, old.id, parent=desk.parent, user_requested=True)
    assert desk.store.read(desk.files(old)).resumed_by is None
    assert len(desk.store.listed(desk.harness.cwd)) == 1


async def test_a_resume_reconciles_each_agent_under_the_place_where_its_session_was_kept(
    desk: Desk, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    old = await failed(desk)
    files = desk.files(old)
    worktree = tmp_path / "worktree"
    rows = (
        AgentRecord(
            key="a",
            index=0,
            label="apart",
            state="done",
            queued_at=1,
            session_id="s-a",
            cwd=str(worktree),
        ),
        AgentRecord(key="b", index=1, label="here", state="done", queued_at=1, session_id="s-b"),
    )
    desk.store.write(files, desk.store.read(files).model_copy(update={"agents": rows}))
    asked: list[tuple[object, ...]] = []
    original = TaskSpendStore.reconcile

    async def seen(
        store: TaskSpendStore, scope: SpendScope, sessions: Sequence[str | tuple[str, Path]]
    ) -> None:
        asked.append(tuple(sessions))
        await original(store, scope, sessions)

    monkeypatch.setattr(TaskSpendStore, "reconcile", seen)
    resumed = await desk.service.resume(
        desk.harness.cwd, old.id, parent=desk.parent, script=script("return 1")
    )
    await desk.done(resumed)

    assert (("s-a", worktree), ("s-b", Path(desk.store.read(files).cwd))) in asked

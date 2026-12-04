"""Workflows over the protocol of the service process.

Most tests go through the real wire, the real service, its interpreter and its durable
records, with only the model's runner faked. A fake shaped like the service pins what the
server itself does with each answer and failure of the service.
"""

from __future__ import annotations

import asyncio
import logging
from collections.abc import AsyncIterator, Sequence
from dataclasses import dataclass, field, replace
from pathlib import Path
from typing import Any, cast

import pytest
from pydantic import JsonValue

import columbina.approval
import columbina.fs
import columbina.permissions
import columbina.sandbox
from columbina.agent import Agent
from columbina.approval import APPROVAL, ApprovalRequest
from columbina.apps.serve.rpc import (
    INTERNAL_ERROR,
    INVALID_PARAMS,
    METHOD_NOT_FOUND,
    NO_RUN,
    RUN_ELSEWHERE,
    RUN_STATE,
)
from columbina.llm.adapters.scripted import Reply
from columbina.session import EventData, SessionEvent, UserMessageEvent
from columbina.workflows.config import Config
from columbina.workflows.events import (
    WORKFLOW_ASK,
    WORKFLOW_ASKABLE,
    WORKFLOW_ENDED,
    WORKFLOW_EVENTS,
    WORKFLOW_UPDATE,
    RunEnded,
    RunPlace,
    RunQuestion,
    RunUpdate,
)
from columbina.workflows.mode import Mode
from columbina.workflows.primitives import PROMPT_CHARACTERS
from columbina.workflows.records import RunStore, new_run_id
from columbina.workflows.run import Run
from columbina.workflows.script import Script, ScriptInvalid
from columbina.workflows.service import WORKFLOWS, StartRequest, Workflows
from columbina.workflows.types import (
    Edit,
    EditsInvalid,
    RunError,
    RunErrorCode,
    RunSource,
    RunStatus,
)
from columbina.workflows.views import AgentRow, RunSummary, summary_of
from support.loop import Harness, user
from support.served import Served, loaded
from support.wires import Far
from support.workflows import script
from workflows.test_records import sample
from workflows.test_service import SOURCE, Runner, SlowCleanup

# Guessed scheduling guard, not a product timing requirement; ordering uses rendezvous.
GUARD_SECONDS = 10
LOGGER = "columbina.apps.serve.server"
INSIDE = "Something went wrong inside the service process. Its log says what."
MISSING = "wr-20261202T120000-01234567"
NEW = "wr-20261202T120000-89abcdef"
CODES: dict[RunErrorCode, int] = {
    "NO_RUN": NO_RUN,
    "RUN_STATE": RUN_STATE,
    "RUN_ELSEWHERE": RUN_ELSEWHERE,
}
METHODS = (
    "workflow/list",
    "workflow/get",
    "workflow/watch",
    "workflow/stop",
    "workflow/pause",
    "workflow/continue",
    "workflow/resume",
    "workflow/skip",
    "workflow/steer",
    "workflow/reprompt",
    "workflow/agent_events",
    "workflow/save",
    "workflow/saved",
)


async def installed(harness: Harness) -> tuple[Workflows, Runner]:
    """Use published services directly; plugin load-order tests belong to W2-03c."""
    for plugin in (columbina.fs, columbina.sandbox, columbina.approval, columbina.permissions):
        await harness.ctx.plugin(plugin)
    harness.sessions.declare(harness.ctx, *WORKFLOW_EVENTS)
    runner = Runner()
    config = Config(home=harness.cwd.parent / "workflow-runs", background=False)
    workflows = Workflows(
        harness.ctx,
        config,
        agents=harness.agents,
        sessions=harness.sessions,
        runner=runner,
        mode=Mode(harness.ctx, guideline=10),
        store=RunStore(config.home),
    )
    harness.ctx.provide(WORKFLOWS, workflows)
    return workflows, runner


@dataclass
class Rig:
    served: Served
    workflows: Workflows
    runner: Runner
    parent: Agent

    async def start(self, body: str = "return await agent('waiting')") -> Run:
        return await self.workflows.start(
            self.parent, StartRequest(script(body), SOURCE, {"input": [1, 2]}, "call-start")
        )

    async def waiting(self) -> Run:
        run = await self.start()
        await asyncio.wait_for(self.runner.delegate.entered.get(), GUARD_SECONDS)
        return run

    async def done(self, run: Run) -> None:
        await asyncio.wait_for(self.workflows.wait_cleaned(run.id), GUARD_SECONDS)


@pytest.fixture
async def rig(harness: Harness) -> AsyncIterator[Rig]:
    workflows, runner = await installed(harness)
    far = Far()
    running = await loaded(harness, far)
    served = Served(harness, far, running)
    # As the desktop does: it lists the runs as soon as it is greeted, before it opens a task.
    await served.greeted()
    await far.result("workflow/list")
    await served.opened("parent")
    parent = harness.agents.live["parent"]
    parent.session.append(UserMessageEvent(message=user("Inspect this project +100 tokens")))
    try:
        yield Rig(served, workflows, runner, parent)
    finally:
        if not running.done():
            far.hang_up()
        await asyncio.wait_for(running, GUARD_SECONDS)
        assert far.answered_too_often() == []


async def test_initialize_discovers_workflows_loaded_after_the_server(harness: Harness) -> None:
    far = Far()
    running = await loaded(harness, far)
    workflows, _ = await installed(harness)
    try:
        hello = await far.result("initialize", {"protocol": 99})
        assert hello["protocol"] == 1
        assert hello["features"] == ["workflows"]
        assert await far.result("workflow/list") == {"runs": []}
        assert await far.result("workflow/watch", {"run_ids": []}) == {}
    finally:
        far.hang_up()
        await asyncio.wait_for(running, GUARD_SECONDS)
        await workflows.close()


@pytest.mark.parametrize("method", METHODS)
async def test_without_workflows_the_optional_methods_are_unavailable(
    served: Served, method: str
) -> None:
    hello = await served.greeted()
    assert "features" not in hello
    asked: dict[str, Any] = {"run_id": MISSING, "run_ids": [], "key": "missing", "name": "kept"}
    said: dict[str, Any] = {"text": "Look.", "prompt": "Other.", "from": 0}
    code, _ = await served.far.refusal(method, {**asked, **said})
    assert code == METHOD_NOT_FOUND


async def test_list_get_and_watch_return_the_exact_saved_run_shapes(rig: Rig) -> None:
    run = await rig.start("log('first')\nreturn args")
    await rig.done(run)
    far = rig.served.far
    summary, rows, lines, source, args = await rig.workflows.detail(rig.parent.cwd, run.id)
    assert await far.result("workflow/list") == {"runs": [summary.to_json()]}
    assert await far.result("workflow/get", {"run_id": run.id}) == {
        "run": summary.to_json(),
        "agents": [row.to_json() for row in rows],
        "log": list(lines),
        "script": source,
        "args": args,
    }
    assert args == {"input": [1, 2]}
    assert lines[-1].endswith(" first")
    assert await far.result("workflow/watch", {"run_ids": [run.id]}) == {}


@pytest.mark.parametrize(
    ("method", "params"),
    [
        ("workflow/list", {"all": "true"}),
        ("workflow/get", {}),
        ("workflow/get", {"run_id": "../secret"}),
        ("workflow/get", {"run_id": MISSING + "\n"}),
        ("workflow/get", {"run_id": 1}),
        ("workflow/watch", {"run_ids": "all"}),
        ("workflow/watch", {"run_ids": [MISSING, "wrong"]}),
        ("workflow/continue", {"run_id": MISSING, "caps": {"USD": "3"}}),
        ("workflow/continue", {"run_id": MISSING, "caps": {"USD": True}}),
        ("workflow/resume", {"run_id": MISSING, "edits": [{"old": 1, "new": "x"}]}),
        ("workflow/resume", {"run_id": MISSING, "edits": {}}),
        ("workflow/skip", {"run_id": MISSING}),
        ("workflow/resume", {"run_id": MISSING, "reuse": "some"}),
        ("workflow/steer", {"run_id": MISSING, "key": "k"}),
        ("workflow/steer", {"run_id": MISSING, "key": "k", "text": " \n"}),
        ("workflow/reprompt", {"run_id": MISSING, "key": "k", "prompt": ""}),
        ("workflow/agent_events", {"run_id": MISSING, "key": "k"}),
        ("workflow/agent_events", {"run_id": MISSING, "key": "k", "from": -1}),
        ("workflow/agent_events", {"run_id": MISSING, "key": "k", "from": 0, "limit": 0}),
        ("workflow/save", {"run_id": MISSING}),
        ("workflow/save", {"run_id": MISSING, "name": 1}),
        ("workflow/save", {"run_id": MISSING, "name": "kept", "home": "yes"}),
        ("workflow/save", {"run_id": MISSING, "name": "kept", "replace": 1}),
    ],
)
async def test_workflow_params_are_strict_before_any_work_begins(
    rig: Rig, method: str, params: dict[str, Any]
) -> None:
    code, message = await rig.served.far.refusal(method, params)
    assert code == INVALID_PARAMS
    assert message.startswith(f"The params of {method} are not right:")
    assert rig.workflows.live() == ()


@pytest.mark.parametrize(
    "method",
    ["workflow/get", "workflow/stop", "workflow/pause", "workflow/continue", "workflow/skip"],
)
async def test_unknown_runs_keep_the_documented_no_run_error(rig: Rig, method: str) -> None:
    code, _ = await rig.served.far.refusal(method, {"run_id": MISSING, "key": "missing"})
    assert code == NO_RUN == 1006


async def test_controls_reach_the_real_run_and_an_ended_run_reports_state(rig: Rig) -> None:
    run = await rig.waiting()
    far = rig.served.far
    assert await far.result("workflow/pause", {"run_id": run.id}) == {}
    assert run.status == "paused"
    assert await far.result("workflow/continue", {"run_id": run.id, "caps": {"USD": 30}}) == {}
    assert run.status == "running"
    assert run.record.caps == {"USD": 30}
    assert await far.result("workflow/stop", {"run_id": run.id}) == {}
    assert run.status == "stopped"
    assert rig.workflows.run(run.id) is None
    code, _ = await far.refusal("workflow/pause", {"run_id": run.id})
    assert code == RUN_STATE == 1007
    assert await far.result("session/list")


async def test_skip_reaches_the_selected_call_and_rejects_an_unknown_key(rig: Rig) -> None:
    run = await rig.start()
    order = await asyncio.wait_for(rig.runner.delegate.entered.get(), GUARD_SECONDS)
    far = rig.served.far
    code, _ = await far.refusal("workflow/skip", {"run_id": run.id, "key": "missing"})
    assert code == RUN_STATE
    assert await far.result("workflow/skip", {"run_id": run.id, "key": order.key}) == {}
    await rig.done(run)
    result = await far.result("workflow/get", {"run_id": run.id})
    assert result["agents"][0]["state"] == "skipped"
    assert result["run"]["counts"]["skipped"] == 1


async def test_the_interface_saves_a_run_as_a_workflow_and_lists_the_saved_ones(rig: Rig) -> None:
    run = await rig.start("return args")
    await rig.done(run)
    far = rig.served.far
    before = await far.result("workflow/saved")
    assert [one["name"] for one in before["workflows"]] == [
        "judge",
        "migrate",
        "research",
        "review",
    ]
    assert {one["place"] for one in before["workflows"]} == {"builtin"}

    answer = await far.result("workflow/save", {"run_id": run.id, "name": "review"})

    path = Path(answer["path"])
    assert path.samefile(rig.parent.cwd / ".columbina" / "workflows" / "review.md")
    listed = (await far.result("workflow/saved"))["workflows"]
    assert {
        "name": "review",
        "description": "Run a deterministic test.",
        "when_to_use": None,
        "place": "project",
    } in listed
    (shadowed,) = [one for one in listed if one.get("shadowed")]
    assert (shadowed["name"], shadowed["place"]) == ("review", "builtin")
    code, message = await far.refusal("workflow/save", {"run_id": run.id, "name": "review"})
    assert code == INVALID_PARAMS
    assert "is there already" in message
    assert (
        await far.result("workflow/save", {"run_id": run.id, "name": "review", "replace": True})
        == answer
    )
    code, message = await far.refusal("workflow/save", {"run_id": run.id, "name": "Review"})
    assert (code, message.split(":")[0]) == (
        INVALID_PARAMS,
        "'Review' cannot be the name of a workflow",
    )
    code, message = await far.refusal(
        "workflow/save", {"run_id": run.id, "name": "mine", "home": True}
    )
    assert (code, message) == (
        INVALID_PARAMS,
        "This program has no directory for workflows of the user.",
    )
    code, _ = await far.refusal("workflow/save", {"run_id": MISSING, "name": "kept"})
    assert code == NO_RUN


async def test_a_locked_stored_run_reports_elsewhere_instead_of_no_run(rig: Rig) -> None:
    run = await rig.start("return 1")
    await rig.done(run)
    store = RunStore(rig.workflows.config.home)
    files = store.files(rig.parent.cwd, run.id)
    record = store.read(files).model_copy(update={"status": "running", "ended_at": None})
    store.write(files, record)
    lock = store.lock(files)
    assert lock is not None
    try:
        code, _ = await rig.served.far.refusal("workflow/stop", {"run_id": run.id})
        assert code == RUN_ELSEWHERE == 1008
        # The protocol gives a skip no such error: it cannot be done in that state.
        code, message = await rig.served.far.refusal(
            "workflow/skip", {"run_id": run.id, "key": "one"}
        )
        assert (code, message) == (RUN_STATE, "Another window holds this workflow.")
    finally:
        lock.release()


async def test_stop_response_waits_for_cleanup_while_other_requests_continue(rig: Rig) -> None:
    slow = SlowCleanup()
    rig.runner.delegate = slow
    run = await rig.waiting()
    far = rig.served.far
    request = far.ask("workflow/stop", {"run_id": run.id})
    try:
        await asyncio.wait_for(slow.cleaning.wait(), GUARD_SECONDS)
        assert far.answers(request) == []
        assert not far.told("workflow.done")
        listed = await far.result("workflow/list")
        assert listed["runs"][0]["status"] == "stopping"
        assert await far.result("session/list")
    finally:
        slow.cleaned.set()
    assert (await far.answer(request))["result"] == {}
    assert len(far.told("workflow.done")) == 1


async def test_a_second_stop_of_a_stopping_run_waits_for_the_same_cleanup(rig: Rig) -> None:
    slow = SlowCleanup()
    rig.runner.delegate = slow
    run = await rig.waiting()
    far = rig.served.far
    first = far.ask("workflow/stop", {"run_id": run.id})
    await asyncio.wait_for(slow.cleaning.wait(), GUARD_SECONDS)
    # As the desktop does when it leaves: it stops every run that is still live.
    second = far.ask("workflow/stop", {"run_id": run.id})
    try:
        # A request answered after the second stop came shows that the stop was taken.
        assert (await far.result("workflow/list"))["runs"][0]["status"] == "stopping"
        assert far.answers(first) == []
        assert far.answers(second) == []
    finally:
        slow.cleaned.set()
    assert (await far.answer(first))["result"] == {}
    assert (await far.answer(second))["result"] == {}
    assert run.record.stop_cause == "user"
    assert len(far.told("workflow.done")) == 1


async def test_shutdown_also_waits_for_real_workflow_cleanup(rig: Rig) -> None:
    slow = SlowCleanup()
    rig.runner.delegate = slow
    run = await rig.waiting()
    far = rig.served.far
    request = far.ask("shutdown")
    try:
        await asyncio.wait_for(slow.cleaning.wait(), GUARD_SECONDS)
        assert far.answers(request) == []
        assert not rig.served.running.done()
        assert run.status == "stopping"
    finally:
        slow.cleaned.set()
    assert (await far.answer(request))["result"] == {}
    assert await rig.served.left() == 0
    assert run.record.stop_cause == "process"


async def test_workflow_listing_does_not_block_the_conversation_wire(
    rig: Rig, monkeypatch: pytest.MonkeyPatch
) -> None:
    began, release = asyncio.Event(), asyncio.Event()
    original = Workflows.listed

    async def delayed(
        self: Workflows, cwd: Path, *, superseded: bool = False
    ) -> tuple[RunSummary, ...]:
        began.set()
        await release.wait()
        return await original(self, cwd, superseded=superseded)

    monkeypatch.setattr(Workflows, "listed", delayed)
    request = rig.served.far.ask("workflow/list")
    try:
        await asyncio.wait_for(began.wait(), GUARD_SECONDS)
        assert await rig.served.far.result("session/list")
        assert rig.served.far.answers(request) == []
    finally:
        release.set()
    assert (await rig.served.far.answer(request))["result"] == {"runs": []}


async def test_watch_replaces_the_set_and_only_selects_agent_rows(rig: Rig) -> None:
    first, second = await rig.waiting(), await rig.waiting()
    far = rig.served.far
    assert await far.result("workflow/watch", {"run_ids": [first.id]}) == {}
    before = len(far.told("workflow.update"))
    rig.served.harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(first.summary(), first.rows()))
    rig.served.harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(second.summary(), second.rows()))
    one, two = far.told("workflow.update")[before:]
    assert one == {
        "run": first.summary().to_json(),
        "agents": [row.to_json() for row in first.rows()],
    }
    assert two == {"run": second.summary().to_json()}
    await far.result("workflow/watch", {"run_ids": [second.id]})
    before = len(far.told("workflow.update"))
    rig.served.harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(first.summary(), first.rows()))
    rig.served.harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(second.summary(), second.rows()))
    one, two = far.told("workflow.update")[before:]
    assert "agents" not in one
    assert two["agents"] == [row.to_json() for row in second.rows()]
    await far.result("workflow/watch", {"run_ids": []})
    rig.served.harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(second.summary(), second.rows()))
    assert "agents" not in far.told("workflow.update")[-1]


async def test_newer_unknown_fields_do_not_change_workflow_results(rig: Rig) -> None:
    run = await rig.start("return 1")
    await rig.done(run)
    far = rig.served.far
    assert await far.result("workflow/list", {"all": False, "new_field": [1]}) == await far.result(
        "workflow/list"
    )
    assert await far.result(
        "workflow/get", {"run_id": run.id, "new_field": {}}
    ) == await far.result("workflow/get", {"run_id": run.id})


async def test_done_is_sent_after_cleanup_with_the_parent_identity(rig: Rig) -> None:
    run = await rig.start("return 1")
    await rig.done(run)
    assert rig.served.far.told("workflow.done") == [
        {
            "run_id": run.id,
            "session_id": rig.parent.id,
            "name": "test",
            "status": "completed",
            "detail": None,
        }
    ]


async def test_resume_is_explicit_after_user_stop_and_returns_a_new_id(rig: Rig) -> None:
    run = await rig.waiting()
    far = rig.served.far
    await far.result("workflow/stop", {"run_id": run.id})
    resumed = await far.result(
        "workflow/resume",
        {
            "run_id": run.id,
            "edits": [{"old": "return await agent('waiting')", "new": "return 42"}],
        },
    )
    assert resumed["run_id"] != run.id
    await rig.workflows.wait_cleaned(resumed["run_id"])
    listed = await far.result("workflow/list")
    assert [item["run_id"] for item in listed["runs"]] == [resumed["run_id"]]
    history = await far.result("workflow/list", {"all": True})
    assert {item["run_id"] for item in history["runs"]} == {run.id, resumed["run_id"]}
    again, message = await far.refusal("workflow/resume", {"run_id": run.id})
    assert again == RUN_STATE
    assert resumed["run_id"] in message


@pytest.mark.parametrize("new", ["missing match", "import os"])
async def test_resume_edit_and_script_failures_are_invalid_params(rig: Rig, new: str) -> None:
    run = await rig.start("return 1 / 0")
    await rig.done(run)
    edit = {"old": "missing" if new == "missing match" else "return 1 / 0", "new": new}
    code, message = await rig.served.far.refusal(
        "workflow/resume", {"run_id": run.id, "edits": [edit]}
    )
    assert code == INVALID_PARAMS
    assert "edit 1" in message if new == "missing match" else "import" in message
    assert len((await rig.served.far.result("workflow/list"))["runs"]) == 1


async def test_resume_in_another_conversation_requires_opening_the_original(rig: Rig) -> None:
    run = await rig.start("return 1")
    await rig.done(run)
    far = rig.served.far
    await far.result("session/open", {"session_id": "other"})
    code, message = await far.refusal("workflow/resume", {"run_id": run.id})
    assert code == RUN_STATE
    assert "original conversation" in message
    await far.result("session/open", {"session_id": rig.parent.id})
    resumed = await far.result("workflow/resume", {"run_id": run.id})
    assert resumed["run_id"] != run.id


async def test_resume_without_an_open_session_reports_state_not_no_session(
    harness: Harness,
) -> None:
    workflows, _ = await installed(harness)
    far = Far()
    running = await loaded(harness, far)
    try:
        await far.result("initialize", {"protocol": 1})
        code, message = await far.refusal("workflow/resume", {"run_id": MISSING})
        assert code == RUN_STATE
        assert "original conversation" in message
    finally:
        far.hang_up()
        await asyncio.wait_for(running, GUARD_SECONDS)
        await workflows.close()


async def question_of(rig: Rig, run: Run, *, standing: str | None = "this command") -> RunQuestion:
    return await question_in(rig.served.harness, run, rig.parent.id, standing=standing)


async def question_in(
    harness: Harness, run: Run, parent_id: str, *, standing: str | None = "this command"
) -> RunQuestion:
    child = await harness.agent(session_id="question-child")
    request = ApprovalRequest(
        session=child.session,
        call_id="child-call",
        tool="shell",
        summary="shell: inspect",
        reason="The command requires permission.",
        target="inspect",
        standing="session grant",
    )
    return RunQuestion(
        request, run.id, run.name, parent_id, "call-key", "Inspect", "Review", standing
    )


@pytest.mark.parametrize(
    ("answer", "standing", "outcome"),
    [
        ({"outcome": "allowed-once", "remember": "run"}, "this command", "allowed-for-run"),
        ({"outcome": "allowed-once", "remember": "run"}, None, "allowed-once"),
        ({"outcome": "allowed-once", "remember": True}, "this command", "allowed-once"),
        ({"outcome": "allowed-once"}, "this command", "allowed-once"),
        ({"outcome": "allowed"}, "this command", "rejected"),
        ({"outcome": "cancelled"}, "this command", "rejected"),
        (None, "this command", "rejected"),
    ],
)
async def test_workflow_questions_use_the_child_identity_and_only_explicit_run_remember(
    rig: Rig, answer: object, standing: str | None, outcome: str
) -> None:
    run = await rig.waiting()
    question = await question_of(rig, run, standing=standing)
    # Leave the original task. Workflow questions still reach the same workspace's window.
    await rig.served.far.result("session/open", {"session_id": "another"})
    answering = asyncio.create_task(rig.served.harness.ctx.serial(WORKFLOW_ASK, question))
    await rig.served.far.until(lambda: bool(rig.served.far.asked()))
    wire = rig.served.far.asked()[0]
    assert wire["params"] == {
        "session_id": "question-child",
        "call_id": "child-call",
        "tool": "shell",
        "summary": "shell: inspect",
        "reason": "The command requires permission.",
        "target": "inspect",
        "standing": None,
        "run_id": run.id,
        "run_name": "test",
        "parent_session_id": rig.parent.id,
        "agent": {"key": "call-key", "label": "Inspect", "phase": "Review"},
        "run_standing": standing,
    }
    rig.served.far.reply(wire["id"], answer)
    assert await asyncio.wait_for(answering, GUARD_SECONDS) == outcome


async def test_a_question_of_the_run_itself_names_no_agent(rig: Rig) -> None:
    run = await rig.waiting()
    asked = await question_of(rig, run, standing=None)
    # A merge into the parent checkout: the run asks, with no agent's key.
    question = replace(asked, key="", label="merge:c0ffee01-pkg", phase=None)
    answering = asyncio.create_task(rig.served.harness.ctx.serial(WORKFLOW_ASK, question))
    await rig.served.far.until(lambda: bool(rig.served.far.asked()))
    wire = rig.served.far.asked()[0]
    assert "agent" not in wire["params"]
    assert list(wire["params"])[-2:] == ["parent_session_id", "run_standing"]
    rig.served.far.reply(wire["id"], {"outcome": "allowed-once"})
    assert await asyncio.wait_for(answering, GUARD_SECONDS) == "allowed-once"


@pytest.mark.parametrize("workflow", [False, True])
async def test_cancelled_questions_emit_withdrawal_and_ignore_late_answers(
    rig: Rig, workflow: bool
) -> None:
    far = rig.served.far
    if workflow:
        run = await rig.waiting()
        question = await question_of(rig, run)
        answering = asyncio.create_task(rig.served.harness.ctx.serial(WORKFLOW_ASK, question))
    else:
        approval = rig.served.harness.ctx.use(APPROVAL)
        question = ApprovalRequest(
            session=rig.parent.session,
            call_id="parent-call",
            tool="shell",
            summary="shell: inspect",
            reason="Ask the user.",
        )
        answering = asyncio.create_task(approval.ask(rig.parent.ctx, question))
    await far.until(lambda: bool(far.asked()))
    id = far.asked()[0]["id"]
    answering.cancel()
    with pytest.raises(asyncio.CancelledError):
        await answering
    assert far.told("approval.withdrawn") == [{"request_id": id}]
    far.reply(id, {"outcome": "allowed-once", "remember": "run"})
    assert await far.result("session/list")
    assert len(far.told("approval.withdrawn")) == 1


async def test_workflow_question_rpc_failure_is_a_rejection(rig: Rig) -> None:
    run = await rig.waiting()
    question = await question_of(rig, run)
    answering = asyncio.create_task(rig.served.harness.ctx.serial(WORKFLOW_ASK, question))
    await rig.served.far.until(lambda: bool(rig.served.far.asked()))
    rig.served.far.fail(rig.served.far.asked()[0]["id"])
    assert await asyncio.wait_for(answering, GUARD_SECONDS) == "rejected"


async def test_unknown_run_notifications_and_questions_are_not_forwarded(rig: Rig) -> None:
    run = await rig.waiting()
    summary = replace(run.summary(), run_id=new_run_id(1_796_200_000_000))
    far = rig.served.far
    before = len(far.heard)
    rig.served.harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(summary, ()))
    rig.served.harness.ctx.emit(WORKFLOW_ENDED, RunEnded(summary, "ignored"))
    question = replace(await question_of(rig, run), run_id=summary.run_id)
    assert await rig.served.harness.ctx.serial(WORKFLOW_ASK, question) is None
    assert len(far.heard) == before


async def test_workflows_remain_controllable_while_the_conversation_is_generating(rig: Rig) -> None:
    run = await rig.waiting()
    reply = Reply(text="The conversation is still working.", hold=True)
    rig.served.harness.model.add(reply)
    far = rig.served.far
    await far.result("session/prompt", {"text": "Keep working."})
    try:
        await far.until(lambda: far.told("session.status")[-1]["status"] == "running")
        assert (await far.result("workflow/list"))["runs"][0]["run_id"] == run.id
        assert (await far.result("workflow/get", {"run_id": run.id}))["run"]["run_id"] == run.id
        assert await far.result("workflow/watch", {"run_ids": [run.id]}) == {}
        assert await far.result("workflow/pause", {"run_id": run.id}) == {}
        assert run.status == "paused"
        assert await far.result("workflow/continue", {"run_id": run.id}) == {}
        assert run.status == "running"
        code, _ = await far.refusal("workflow/skip", {"run_id": run.id, "key": "missing"})
        assert code == RUN_STATE
        assert await far.result("workflow/stop", {"run_id": run.id}) == {}
        edit = {"old": "return await agent('waiting')", "new": "return 42"}
        resumed = await far.result("workflow/resume", {"run_id": run.id, "edits": [edit]})
        assert resumed["run_id"] != run.id
        await asyncio.wait_for(rig.workflows.wait_cleaned(resumed["run_id"]), GUARD_SECONDS)
        # The turn was never held up by any of it.
        assert far.told("session.status")[-1]["status"] == "running"
    finally:
        await far.result("session/cancel")


async def test_workspace_filter_applies_to_notifications_questions_and_controls(rig: Rig) -> None:
    harness = rig.served.harness
    foreign_cwd = harness.cwd.parent / "another-workspace"
    foreign_cwd.mkdir()
    foreign_parent = await harness.agent(session_id="foreign", cwd=foreign_cwd)
    rig.workflows.adopted(foreign_parent)
    foreign = await rig.workflows.start(
        foreign_parent, StartRequest(script("return await agent('foreign')"), SOURCE, None)
    )
    await asyncio.wait_for(rig.runner.delegate.entered.get(), GUARD_SECONDS)
    before = len(rig.served.far.heard)
    harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(foreign.summary(), foreign.rows()))
    harness.ctx.emit(WORKFLOW_ENDED, RunEnded(foreign.summary(), "foreign notice"))
    question = await question_of(rig, foreign)
    assert await harness.ctx.serial(WORKFLOW_ASK, question) is None
    assert len(rig.served.far.heard) == before
    assert await rig.served.far.result("workflow/list") == {"runs": []}
    for method in (
        "workflow/get",
        "workflow/stop",
        "workflow/pause",
        "workflow/continue",
        "workflow/skip",
    ):
        code, _ = await rig.served.far.refusal(method, {"run_id": foreign.id, "key": "one"})
        assert code == NO_RUN
    assert foreign.status == "running"


async def test_read_and_control_methods_work_without_an_open_conversation(harness: Harness) -> None:
    workflows, runner = await installed(harness)
    parent = await harness.agent(session_id="kept-parent")
    workflows.adopted(parent)
    run = await workflows.start(
        parent, StartRequest(script("return await agent('wait')"), SOURCE, None)
    )
    await asyncio.wait_for(runner.delegate.entered.get(), GUARD_SECONDS)
    far = Far()
    running = await loaded(harness, far)
    try:
        await far.result("initialize", {"protocol": 1})
        assert [item["run_id"] for item in (await far.result("workflow/list"))["runs"]] == [run.id]
        assert (await far.result("workflow/get", {"run_id": run.id}))["run"]["run_id"] == run.id
        assert await far.result("workflow/pause", {"run_id": run.id}) == {}
        assert await far.result("workflow/continue", {"run_id": run.id}) == {}
        assert await far.result("workflow/stop", {"run_id": run.id}) == {}
    finally:
        far.hang_up()
        await asyncio.wait_for(running, GUARD_SECONDS)


async def test_notifications_wait_until_the_optional_feature_handshake(harness: Harness) -> None:
    workflows, _ = await installed(harness)
    parent = await harness.agent(session_id="outside-open")
    workflows.adopted(parent)
    far = Far()
    running = await loaded(harness, far)
    try:
        run = await workflows.start(parent, StartRequest(script("return 1"), SOURCE, None))
        await workflows.wait_cleaned(run.id)
        assert far.heard == []
        assert (await far.result("initialize", {"protocol": 1}))["features"] == ["workflows"]
        assert len((await far.result("workflow/list"))["runs"]) == 1
    finally:
        far.hang_up()
        await asyncio.wait_for(running, GUARD_SECONDS)


async def test_progress_burst_is_coalesced_before_it_reaches_the_wire(rig: Rig) -> None:
    run = await rig.waiting()
    far = rig.served.far
    before = len(far.told("workflow.update"))
    for n in range(25):
        run.log(f"burst {n}")
    # No event-loop turn has passed, so progress must not send one event per log line.
    assert len(far.told("workflow.update")) == before
    await far.until(
        lambda: any(
            "burst 24" in line
            for update in far.told("workflow.update")[before:]
            for line in update["run"]["log"]
        )
    )
    progress = far.told("workflow.update")[before:]
    assert len(progress) == 1
    assert progress[0]["run"]["log"][-1].endswith("burst 24")


# An interface that knows nothing of workflows


async def test_an_interface_that_never_asks_about_workflows_hears_what_it_heard_before(
    harness: Harness,
) -> None:
    workflows, runner = await installed(harness)
    far = Far()
    running = await loaded(harness, far)
    try:
        # The one addition it sees: a field of the greeting that it passes over.
        assert (await far.result("initialize", {"protocol": 1}))["features"] == ["workflows"]
        await far.result("session/open", {"session_id": "older"})
        parent = harness.agents.live["older"]
        run = await workflows.start(
            parent, StartRequest(script("return await agent('ask')"), SOURCE, None)
        )
        order = await asyncio.wait_for(runner.delegate.entered.get(), GUARD_SECONDS)
        # The question of an agent of the run is put to nobody here.
        question = await question_in(harness, run, parent.id)
        assert await harness.ctx.serial(WORKFLOW_ASK, question) is None
        # A question of the conversation is withdrawn without a word, as before.
        approval = harness.ctx.use(APPROVAL)
        asking = asyncio.create_task(
            approval.ask(
                parent.ctx,
                ApprovalRequest(
                    session=parent.session,
                    call_id="older-call",
                    tool="shell",
                    summary="shell: inspect",
                    reason="Ask the user.",
                ),
            )
        )
        await far.until(lambda: bool(far.asked()))
        asking.cancel()
        with pytest.raises(asyncio.CancelledError):
            await asking
        runner.delegate.release(order.key)
        await asyncio.wait_for(workflows.wait_cleaned(run.id), GUARD_SECONDS)
        assert run.status == "completed"
        heard = {message.get("method") for message in far.heard}
        assert heard & {"workflow.update", "workflow.done", "approval.withdrawn"} == set()
        assert [message["params"].get("run_id") for message in far.asked()] == [None]
    finally:
        far.hang_up()
        await asyncio.wait_for(running, GUARD_SECONDS)
    assert far.answered_too_often() == []


async def test_a_run_asks_about_a_merge_only_where_the_interface_takes_the_questions_of_runs(
    harness: Harness,
) -> None:
    workflows, _ = await installed(harness)
    far = Far()
    running = await loaded(harness, far)
    try:
        await far.result("initialize", {"protocol": 1})
        await far.result("session/open", {"session_id": "older"})
        parent = harness.agents.live["older"]
        here = RunPlace(parent.id, parent.cwd)
        elsewhere = RunPlace(parent.id, harness.cwd.parent / "another-workspace")
        request = StartRequest(script("return 1"), SOURCE, None, ask_merge=True)
        # An interface that never asked about workflows is put no question of a run: a yes
        # to the run leaves its merges as the preview says, unasked, rather than unanswered.
        assert harness.ctx.bail(WORKFLOW_ASKABLE, here) is None
        before = await workflows.start(parent, request)
        await asyncio.wait_for(workflows.wait_cleaned(before.id), GUARD_SECONDS)
        assert before.record.ask_merge is False
        await far.result("workflow/list")
        assert harness.ctx.bail(WORKFLOW_ASKABLE, here) is True
        assert harness.ctx.bail(WORKFLOW_ASKABLE, elsewhere) is None
        after = await workflows.start(parent, request)
        await asyncio.wait_for(workflows.wait_cleaned(after.id), GUARD_SECONDS)
        assert after.record.ask_merge is True
    finally:
        far.hang_up()
        await asyncio.wait_for(running, GUARD_SECONDS)


async def test_without_the_service_nothing_of_workflows_is_told_even_after_asking(
    served: Served,
) -> None:
    await served.greeted()
    code, _ = await served.far.refusal("workflow/list")
    assert code == METHOD_NOT_FOUND
    await served.opened("plain")
    summary = summary_of(sample(served.harness.cwd), here=True)
    before = len(served.far.heard)
    served.harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(summary, ()))
    served.harness.ctx.emit(WORKFLOW_ENDED, RunEnded(summary, "notice"))
    request = ApprovalRequest(
        session=served.agent().session,
        call_id="plain-call",
        tool="shell",
        summary="shell: inspect",
        reason="Ask the user.",
    )
    question = RunQuestion(request, summary.run_id, "review", "plain", "k", "Inspect", None, None)
    assert await served.harness.ctx.serial(WORKFLOW_ASK, question) is None
    assert len(served.far.heard) == before


# What the server does with each answer of the service, over a fake of its shape


@dataclass
class FakeParent:
    cwd: Path


@dataclass
class FakeRun:
    id: str
    parent: FakeParent
    status: RunStatus = "running"


@dataclass
class Resumed:
    cwd: Path
    run_id: str
    parent: Agent | None
    edits: tuple[Edit, ...]
    script: Script | None
    source: RunSource | None
    args: JsonValue
    args_given: bool
    user_requested: bool
    reuse_all: bool = False


class FakeWorkflows:
    """The service as the server uses it: every call is kept, and any can be made to fail."""

    def __init__(self, cwd: Path) -> None:
        self.runs: dict[str, FakeRun] = {}
        self.calls: list[tuple[str, tuple[object, ...]]] = []
        self.failures: dict[str, Exception] = {}
        self.adoptions: list[Agent] = []
        self.resumed: list[Resumed] = []
        self.cleaned = asyncio.Event()
        self.cleaned.set()
        # Set once the server waits for a run to be cleaned up: no message tells of that.
        self.waiting = asyncio.Event()
        self.summary = summary_of(sample(cwd), here=True)
        self.events: tuple[SessionEvent[EventData], ...] = ()

    def _called(self, name: str, *args: object) -> None:
        self.calls.append((name, args))
        failure = self.failures.get(name)
        if failure is not None:
            raise failure

    def run(self, run_id: str) -> FakeRun | None:
        return self.runs.get(run_id)

    async def listed(self, cwd: Path, *, superseded: bool = False) -> tuple[RunSummary, ...]:
        self._called("listed", cwd, superseded)
        return (self.summary,)

    async def detail(
        self, cwd: Path, run_id: str
    ) -> tuple[RunSummary, tuple[AgentRow, ...], tuple[str, ...], str, JsonValue]:
        self._called("detail", cwd, run_id)
        return self.summary, (), ("12:00:00 one line",), "return 1", {"input": [1]}

    def stop(self, run_id: str) -> None:
        self._called("stop", run_id)

    async def wait_cleaned(self, run_id: str) -> None:
        self._called("wait_cleaned", run_id)
        self.waiting.set()
        await self.cleaned.wait()

    def pause(self, run_id: str) -> None:
        self._called("pause", run_id)

    def proceed(self, run_id: str, caps: dict[str, float] | None = None) -> None:
        self._called("proceed", run_id, caps)

    def skip(self, run_id: str, key: str) -> None:
        self._called("skip", run_id, key)

    def steer(self, run_id: str, key: str, text: str) -> None:
        self._called("steer", run_id, key, text)

    def reprompt(self, run_id: str, key: str, prompt: str) -> None:
        self._called("reprompt", run_id, key, prompt)

    async def agent_events(
        self, cwd: Path, run_id: str, key: str
    ) -> tuple[SessionEvent[EventData], ...]:
        self._called("agent_events", cwd, run_id, key)
        return self.events

    async def resume(
        self,
        cwd: Path,
        run_id: str,
        *,
        parent: Agent | None = None,
        edits: Sequence[Edit] = (),
        script: Script | None = None,
        source: RunSource | None = None,
        args: JsonValue = None,
        args_given: bool = False,
        user_requested: bool = False,
        reuse_all: bool = False,
    ) -> FakeRun:
        self._called("resume", run_id)
        self.resumed.append(
            Resumed(
                cwd,
                run_id,
                parent,
                tuple(edits),
                script,
                source,
                args,
                args_given,
                user_requested,
                reuse_all,
            )
        )
        return FakeRun(NEW, FakeParent(cwd))

    def adopted(self, agent: Agent) -> None:
        self.adoptions.append(agent)

    async def close(self) -> None:
        self._called("close")


@dataclass
class Faked:
    served: Served
    fake: FakeWorkflows
    run: FakeRun = field(init=False)

    def __post_init__(self) -> None:
        self.run = FakeRun(self.fake.summary.run_id, FakeParent(self.served.harness.cwd))
        self.fake.runs[self.run.id] = self.run

    @property
    def far(self) -> Far:
        return self.served.far


@pytest.fixture
async def faked(harness: Harness) -> AsyncIterator[Faked]:
    fake = FakeWorkflows(harness.cwd)
    harness.ctx.provide(WORKFLOWS, cast("Workflows", fake))
    far = Far()
    running = await loaded(harness, far)
    served = Served(harness, far, running)
    await served.greeted()
    await far.result("workflow/list")
    await served.opened("faked")
    try:
        yield Faked(served, fake)
    finally:
        if not running.done():
            far.hang_up()
        await asyncio.wait_for(running, GUARD_SECONDS)
        assert far.answered_too_often() == []


async def test_each_method_gives_the_service_what_was_asked_and_answers_its_shape(
    faked: Faked,
) -> None:
    far, fake, cwd, id = faked.far, faked.fake, faked.served.harness.cwd, faked.run.id
    fake.calls.clear()
    assert await far.result("workflow/list", {"all": True}) == {"runs": [fake.summary.to_json()]}
    assert await far.result("workflow/get", {"run_id": id}) == {
        "run": fake.summary.to_json(),
        "agents": [],
        "log": ["12:00:00 one line"],
        "script": "return 1",
        "args": {"input": [1]},
    }
    assert await far.result("workflow/watch", {"run_ids": [id, MISSING]}) == {}
    assert await far.result("workflow/pause", {"run_id": id}) == {}
    assert await far.result("workflow/continue", {"run_id": id, "caps": {"USD": 5}}) == {}
    assert await far.result("workflow/continue", {"run_id": id}) == {}
    assert await far.result("workflow/skip", {"run_id": id, "key": "v1:a#1"}) == {}
    assert await far.result("workflow/stop", {"run_id": id}) == {}
    assert fake.calls == [
        ("listed", (cwd, True)),
        ("detail", (cwd, id)),
        ("pause", (id,)),
        ("proceed", (id, {"USD": 5.0})),
        ("proceed", (id, None)),
        ("skip", (id, "v1:a#1")),
        ("stop", (id,)),
        ("wait_cleaned", (id,)),
    ]


async def test_a_resume_from_the_interface_is_the_users_in_the_open_conversation(
    faked: Faked,
) -> None:
    edits = [{"old": "a", "new": "b"}, {"old": "c", "new": ""}]
    assert await faked.far.result("workflow/resume", {"run_id": MISSING, "edits": edits}) == {
        "run_id": NEW
    }
    assert await faked.far.result("workflow/resume", {"run_id": MISSING}) == {"run_id": NEW}
    first, second = faked.fake.resumed
    assert first == Resumed(
        faked.served.harness.cwd,
        MISSING,
        faked.served.agent(),
        (Edit("a", "b"), Edit("c", "")),
        None,
        None,
        None,
        False,
        True,
    )
    assert second.edits == ()
    assert second.user_requested is True


METHODS_AND_CALLS = [
    ("workflow/list", "listed"),
    ("workflow/get", "detail"),
    ("workflow/stop", "stop"),
    ("workflow/stop", "wait_cleaned"),
    ("workflow/pause", "pause"),
    ("workflow/continue", "proceed"),
    ("workflow/skip", "skip"),
    ("workflow/resume", "resume"),
]


@pytest.mark.parametrize("code", ["NO_RUN", "RUN_STATE", "RUN_ELSEWHERE"])
@pytest.mark.parametrize(("method", "call"), METHODS_AND_CALLS)
async def test_a_run_error_of_the_service_is_answered_with_its_own_code_and_message(
    faked: Faked, method: str, call: str, code: RunErrorCode
) -> None:
    faked.fake.failures[call] = RunError(code, f"The run says {code}.")
    params = {"run_id": faked.run.id, "key": "v1:a#1"}
    assert await faked.far.refusal(method, params) == (CODES[code], f"The run says {code}.")
    assert await faked.far.result("workflow/watch", {"run_ids": []}) == {}


@pytest.mark.parametrize(("method", "call"), METHODS_AND_CALLS)
async def test_any_other_failure_of_the_service_is_answered_and_the_server_goes_on(
    faked: Faked, method: str, call: str, caplog: pytest.LogCaptureFixture
) -> None:
    faked.fake.failures[call] = OSError("the disk is gone")
    params = {"run_id": faked.run.id, "key": "v1:a#1"}
    with caplog.at_level(logging.ERROR, logger=LOGGER):
        assert await faked.far.refusal(method, params) == (INTERNAL_ERROR, INSIDE)
    assert f"the request {method} failed" in caplog.messages
    assert await faked.far.result("workflow/watch", {"run_ids": []}) == {}


async def test_edits_and_scripts_that_do_not_apply_are_invalid_params(faked: Faked) -> None:
    fake = faked.fake
    fake.failures["resume"] = EditsInvalid(2, "the old text stands 0 times in the script")
    assert await faked.far.refusal("workflow/resume", {"run_id": MISSING}) == (
        INVALID_PARAMS,
        "edit 2: the old text stands 0 times in the script",
    )
    with pytest.raises(ScriptInvalid) as caught:
        script("import os")
    fake.failures["resume"] = caught.value
    assert await faked.far.refusal("workflow/resume", {"run_id": MISSING}) == (
        INVALID_PARAMS,
        str(caught.value),
    )
    assert "import" in str(caught.value)


@pytest.mark.parametrize(
    ("status", "stopped"), [("running", True), ("stopping", False), ("completed", False)]
)
async def test_a_stop_answers_after_cleanup_and_asks_only_a_run_that_can_stop(
    faked: Faked, status: RunStatus, stopped: bool
) -> None:
    fake, id = faked.fake, faked.run.id
    faked.run.status = status
    fake.calls.clear()
    fake.cleaned.clear()
    fake.waiting.clear()
    request = faked.far.ask("workflow/stop", {"run_id": id})
    try:
        # The server sends nothing while it waits, so the wait is told by the service itself.
        await asyncio.wait_for(fake.waiting.wait(), GUARD_SECONDS)
        assert ("wait_cleaned", (id,)) in fake.calls
        assert await faked.far.result("workflow/watch", {"run_ids": []}) == {}
        assert faked.far.answers(request) == []
    finally:
        fake.cleaned.set()
    assert (await faked.far.answer(request))["result"] == {}
    assert (("stop", (id,)) in fake.calls) is stopped


@pytest.mark.parametrize(
    ("method", "status", "code"),
    [
        ("workflow/stop", "running", RUN_ELSEWHERE),
        ("workflow/pause", "paused", RUN_ELSEWHERE),
        ("workflow/continue", "held", RUN_ELSEWHERE),
        ("workflow/skip", "running", RUN_STATE),
        ("workflow/stop", "completed", RUN_STATE),
        ("workflow/pause", "stopped", RUN_STATE),
        ("workflow/skip", "interrupted", RUN_STATE),
    ],
)
async def test_a_run_this_process_does_not_run_is_refused_by_where_it_is(
    faked: Faked, method: str, status: RunStatus, code: int
) -> None:
    fake = faked.fake
    fake.runs.clear()
    fake.summary = replace(fake.summary, status=status)
    fake.calls.clear()
    refused, _ = await faked.far.refusal(method, {"run_id": faked.run.id, "key": "v1:a#1"})
    assert refused == code
    assert [name for name, _ in fake.calls] == ["detail"]


@pytest.mark.parametrize(
    "method", ["workflow/stop", "workflow/pause", "workflow/continue", "workflow/skip"]
)
async def test_a_live_run_of_another_workspace_is_no_run_here(faked: Faked, method: str) -> None:
    faked.run.parent = FakeParent(faked.served.harness.cwd.parent / "elsewhere")
    faked.fake.calls.clear()
    code, _ = await faked.far.refusal(method, {"run_id": faked.run.id, "key": "v1:a#1"})
    assert code == NO_RUN
    assert faked.fake.calls == []


async def test_every_conversation_that_is_opened_is_handed_to_the_workflows(
    faked: Faked,
) -> None:
    first = faked.served.agent()
    await faked.far.result("session/open", {"session_id": "second"})
    second = faked.served.harness.agents.live["second"]
    assert [agent.id for agent in faked.fake.adoptions] == ["faked", "second"]
    assert faked.fake.adoptions[0] is first
    assert faked.fake.adoptions[1] is second


async def test_leaving_closes_the_workflows_and_a_failure_to_close_is_only_logged(
    faked: Faked, caplog: pytest.LogCaptureFixture
) -> None:
    faked.fake.failures["close"] = RuntimeError("a run could not be written")
    with caplog.at_level(logging.ERROR, logger=LOGGER):
        assert await faked.far.result("shutdown") == {}
        assert await faked.served.left() == 0
    assert ("close", ()) in faked.fake.calls
    assert "the workflows could not be closed cleanly" in caplog.messages


# Control at run time: a person steers an agent, prompts a queued one anew, reads one


async def test_steer_reprompt_and_an_agents_events_give_the_service_what_was_asked(
    faked: Faked,
) -> None:
    far, fake, cwd, id = faked.far, faked.fake, faked.served.harness.cwd, faked.run.id
    conversation = faked.served.agent()
    for said in ("one", "two", "three"):
        conversation.session.append(UserMessageEvent(message=user(said)))
    fake.events = tuple(conversation.session.events)
    fake.calls.clear()
    told = {"run_id": id, "key": "v1:a#1", "text": " Look at the tests. "}
    assert await far.result("workflow/steer", told) == {}
    given = {"run_id": id, "key": "v1:b#1", "prompt": "Review only the docs."}
    assert await far.result("workflow/reprompt", given) == {}
    whole = await far.result("session/events", {"from": 0})
    asked = {"run_id": id, "key": "v1:a#1", "from": 0}
    assert await far.result("workflow/agent_events", asked) == whole
    page = await far.result("workflow/agent_events", {**asked, "from": 1, "limit": 1})
    assert page == {"events": whole["events"][1:2], "next": 2}
    assert fake.calls == [
        ("steer", (id, "v1:a#1", " Look at the tests. ")),
        ("reprompt", (id, "v1:b#1", "Review only the docs.")),
        ("agent_events", (cwd, id, "v1:a#1")),
        ("agent_events", (cwd, id, "v1:a#1")),
    ]


async def test_a_resume_that_reuses_all_says_so_to_the_service(faked: Faked) -> None:
    resumed = {"run_id": NEW}
    assert await faked.far.result("workflow/resume", {"run_id": MISSING, "reuse": "all"}) == resumed
    assert await faked.far.result("workflow/resume", {"run_id": MISSING, "reuse": None}) == resumed
    assert [one.reuse_all for one in faked.fake.resumed] == [True, False]


@pytest.mark.parametrize(("status", "code"), [("running", RUN_ELSEWHERE), ("completed", RUN_STATE)])
@pytest.mark.parametrize(
    ("method", "said"), [("workflow/steer", "text"), ("workflow/reprompt", "prompt")]
)
async def test_only_the_process_that_runs_a_run_steers_or_prompts_its_agents(
    faked: Faked, status: RunStatus, code: int, method: str, said: str
) -> None:
    fake = faked.fake
    fake.runs.clear()
    fake.summary = replace(fake.summary, status=status)
    fake.calls.clear()
    refused, _ = await faked.far.refusal(
        method, {"run_id": faked.run.id, "key": "v1:a#1", said: "Go on."}
    )
    assert refused == code
    assert [name for name, _ in fake.calls] == ["detail"]


async def test_a_person_steers_a_running_agent_and_reads_its_session_over_the_wire(
    rig: Rig, harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    run = await rig.waiting()
    far = rig.served.far
    async with asyncio.timeout(GUARD_SECONDS):
        while run.rows()[0].session_id is None:  # noqa: ASYNC110 - the runner starts it
            await asyncio.sleep(0)
    row = run.rows()[0]
    assert row.session_id is not None
    child = await harness.agents.create(
        harness.ctx,
        harness.spec(cwd=rig.parent.cwd),
        session_id=row.session_id,
        parent=rig.parent.id,
        delegation_depth=1,
    )
    child.session.append(UserMessageEvent(message=user("Read the docs.")))
    heard: list[tuple[object, str]] = []

    def steer(content: object, *, source: str = "steer", now: bool = False) -> None:
        heard.append((content, source))

    monkeypatch.setattr(child, "steer", steer)
    told = {"run_id": run.id, "key": row.key, "text": "Look at the tests."}
    assert await far.result("workflow/steer", told) == {}
    assert heard == [("Look at the tests.", "user")]
    assert run.log_lines()[-1] == f"[{row.label}] the user said: Look at the tests."
    begun = {"run_id": run.id, "key": row.key, "prompt": "Other."}
    assert (await far.refusal("workflow/reprompt", begun))[0] == RUN_STATE
    asked = {"run_id": run.id, "key": row.key, "from": 0}
    live = await far.result("workflow/agent_events", asked)
    assert len(live["events"]) == len(child.session.events)
    assert live["next"] is None
    unknown = {**asked, "key": "missing"}
    assert (await far.refusal("workflow/agent_events", unknown))[0] == RUN_STATE
    assert (await far.refusal("workflow/agent_events", {**asked, "run_id": MISSING}))[0] == NO_RUN
    assert await far.result("workflow/stop", {"run_id": run.id}) == {}
    assert (await far.refusal("workflow/steer", told))[0] == RUN_STATE
    assert await far.result("workflow/agent_events", asked) == live


async def test_a_person_says_and_prompts_over_the_wire_no_more_than_a_script_may_prompt(
    rig: Rig, harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    one_at_a_time = rig.workflows.config.model_copy(update={"concurrent": 1})
    monkeypatch.setattr(rig.workflows, "_config", one_at_a_time)
    run = await rig.start("return await parallel([agent('working'), agent('queued')])")
    await asyncio.wait_for(rig.runner.delegate.entered.get(), GUARD_SECONDS)
    async with asyncio.timeout(GUARD_SECONDS):
        while len(run.rows()) < 2 or run.rows()[0].session_id is None:  # noqa: ASYNC110
            await asyncio.sleep(0)
    working, queued = run.rows()
    assert working.session_id is not None
    child = await harness.agents.create(
        harness.ctx,
        harness.spec(cwd=rig.parent.cwd),
        session_id=working.session_id,
        parent=rig.parent.id,
        delegation_depth=1,
    )
    heard: list[object] = []

    def steer(content: object, *, source: str = "steer", now: bool = False) -> None:
        heard.append(content)

    monkeypatch.setattr(child, "steer", steer)
    far = rig.served.far
    longer = "x" * (PROMPT_CHARACTERS + 1)
    told = {"run_id": run.id, "key": working.key, "text": longer}
    assert await far.refusal("workflow/steer", told) == (
        RUN_STATE,
        f"an agent is told at most {PROMPT_CHARACTERS} characters at once",
    )
    given = {"run_id": run.id, "key": queued.key, "prompt": longer}
    assert await far.refusal("workflow/reprompt", given) == (
        RUN_STATE,
        f"an agent prompt takes at most {PROMPT_CHARACTERS} characters",
    )
    assert heard == []
    assert not any("the user said" in line or "another prompt" in line for line in run.log_lines())
    # As long as a script may prompt an agent, a person may say and prompt.
    longest = longer[1:]
    assert await far.result("workflow/steer", {**told, "text": longest}) == {}
    assert await far.result("workflow/reprompt", {**given, "prompt": longest}) == {}
    assert heard == [longest]
    assert await far.result("workflow/stop", {"run_id": run.id}) == {}
    await rig.done(run)
    await child.close()

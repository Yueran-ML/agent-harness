"""The headless frontend: what happens around the one task that it runs."""

import asyncio
import contextlib
import io
import json
import subprocess
import sys
from collections.abc import AsyncGenerator, AsyncIterator
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import pytest
from pydantic import BaseModel

import columbina
import columbina.approval
import columbina.apps.headless
import columbina.fs
import columbina.permissions
import columbina.sandbox
from columbina.agent import PRE_STEP, Reject, StepDecision, StepInfo
from columbina.apps import FRONTEND
from columbina.kernel import Next
from columbina.llm import LlmFailure, TextBlock, Usage
from columbina.llm.adapters.scripted import Call, Reply
from columbina.permissions import PERMISSIONS
from columbina.prices import Money
from columbina.session import ToolResultEvent, TurnEndEvent, UserMessageEvent
from columbina.session.store import SESSION_FILE
from columbina.tools import Tool, ToolRun
from columbina.workflows.config import Config as WorkflowsConfig
from columbina.workflows.directives import TASK
from columbina.workflows.events import WORKFLOW_EVENTS, WORKFLOW_UPDATE, RunUpdate
from columbina.workflows.mode import Mode
from columbina.workflows.records import RunRecord, RunStore
from columbina.workflows.service import WORKFLOWS, Workflows
from columbina.workflows.spending import SpendScope, TaskSpendStore
from columbina.workflows.tool import WorkflowTool
from columbina.workflows.types import AgentOrder, AgentResult, Held, RunContext, RunStatus
from columbina.workflows.views import BudgetView, Counts, FallbackView, RunSummary
from support.loop import MODEL, Harness
from support.workflows import FakeRunner
from workflows.test_service import Runner

# Guessed bounds, never run yet: a guard against a test that hangs, not a limit of the product.
GUARD_SECONDS = 10


async def frontend(harness: Harness, **config: object) -> columbina.apps.Frontend:
    """Load the headless frontend on top of the loop of the harness."""
    await harness.ctx.plugin(
        columbina.apps.headless,
        {"model": MODEL.model_dump(), "cwd": harness.cwd, "task": "Do it.", **config},
    )
    return harness.ctx.use(FRONTEND)


async def test_a_run_that_is_interrupted_ends_its_turn_before_it_goes(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    harness.model.add(Reply(text="thinking", hold=True))
    runner = await frontend(harness, session_id="s-1")

    running = asyncio.ensure_future(runner.run())
    await asyncio.wait_for(harness.model.held(), timeout=5)
    running.cancel()
    with pytest.raises(asyncio.CancelledError):
        await asyncio.wait_for(running, timeout=5)

    stored = harness.sessions.read(harness.cwd, "s-1")
    assert stored.events[-1].data == TurnEndEvent(turn=1, reason="aborted", detail="user")
    assert list(harness.agents.live) == []
    assert capsys.readouterr().out == ""


async def test_a_run_whose_log_cannot_be_written_says_so(
    harness: Harness, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    def full(event: object) -> str:
        raise OSError(28, "No space left on device")

    harness.model.add(Reply(text="thinking", hold=True))
    runner = await frontend(harness, session_id="s-1")
    running = asyncio.ensure_future(runner.run())
    await asyncio.wait_for(harness.model.held(), timeout=5)
    monkeypatch.setattr("columbina.session.store.encode_event", full)

    harness.model.release()
    code = await asyncio.wait_for(running, timeout=5)
    monkeypatch.undo()

    captured = capsys.readouterr()
    assert code == 1
    assert captured.out == ""
    assert captured.err.startswith("columbina: the agent has stopped: ")
    assert "No space left on device" in captured.err


async def test_an_id_that_cannot_name_a_session_stops_the_run(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    runner = await frontend(harness, session_id="../escape")

    code = await runner.run()

    captured = capsys.readouterr()
    assert code == 1
    assert captured.err.startswith("columbina: '../escape' is not a usable session id")
    assert harness.model.requests == []


async def test_a_stored_session_that_cannot_be_read_stops_the_run(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    directory = harness.sessions.directory(harness.cwd, "s-1")
    directory.mkdir(parents=True)
    (directory / SESSION_FILE).write_text("not a session\n", encoding="utf-8")
    runner = await frontend(harness, session_id="s-1")

    code = await runner.run()

    captured = capsys.readouterr()
    assert code == 1
    assert "line 1: the first line is not a session header" in captured.err
    assert harness.model.requests == []


async def test_without_a_store_a_session_id_names_a_new_session(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    harness.sessions.root = None
    harness.model.add(Reply(text="Done."))
    runner = await frontend(harness, session_id="s-1")

    code = await runner.run()

    assert code == 0
    assert capsys.readouterr().out == "Done.\n"


async def test_a_turn_that_was_blocked_is_reported_with_its_reason(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    async def spent(info: StepInfo, proceed: Next[StepInfo, StepDecision]) -> StepDecision:
        return Reject(reason="the budget is spent")

    harness.ctx.on(PRE_STEP, spent)
    runner = await frontend(harness)

    code = await runner.run()

    captured = capsys.readouterr()
    assert code == 1
    assert captured.out == ""
    assert captured.err == "columbina: the turn ended early: blocked (the budget is spent)\n"


# What is printed


ESC = chr(0x1B)
STAND_IN = chr(0xFFFD)
OVERRIDE = chr(0x202E)
CSI = chr(0x9B)
HOSTILE = f"Done.{ESC}[2J{ESC}]52;c;aGk={chr(7)} {OVERRIDE}txt.exe {CSI}2J"
SHOWN = f"Done.{STAND_IN}[2J{STAND_IN}]52;c;aGk={STAND_IN} {STAND_IN}txt.exe {STAND_IN}2J"


class Screen(io.StringIO):
    """A standard output that is a terminal."""

    def isatty(self) -> bool:
        return True


async def test_an_answer_that_goes_to_a_terminal_cannot_steer_it(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    harness.model.add(Reply(text=HOSTILE))
    runner = await frontend(harness)
    screen = Screen()
    monkeypatch.setattr(sys, "stdout", screen)

    code = await runner.run()

    assert code == 0
    assert screen.getvalue() == SHOWN + "\n"


async def test_an_answer_that_goes_to_a_file_or_a_program_is_what_the_model_wrote(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    harness.model.add(Reply(text=HOSTILE))
    runner = await frontend(harness)

    code = await runner.run()

    assert code == 0
    assert capsys.readouterr().out == HOSTILE + "\n"


async def test_what_is_said_about_a_run_cannot_steer_a_terminal(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    failed = LlmFailure(message=f"no{ESC}[2Jthing", code="SERVER", status=500)
    harness.model.add(Reply(failure=failed))
    runner = await frontend(harness)

    code = await runner.run()

    captured = capsys.readouterr()
    assert code == 1
    assert ESC not in captured.err
    assert (
        captured.err == f"columbina: the turn ended with an error: SERVER: no{STAND_IN}[2Jthing\n"
    )


async def test_the_lines_of_json_write_such_characters_by_their_numbers(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    said = f"{chr(0x5B8C)}{chr(0x6210)} {OVERRIDE}txt.exe {CSI}2J{chr(0x7F)}"
    harness.model.add(Reply(text=said))
    runner = await frontend(harness, json_lines=True)

    code = await runner.run()

    lines = capsys.readouterr().out.splitlines()
    assert code == 0
    # Other languages stay readable. What a terminal would act on is written by its number.
    wanted = f'"text": "{chr(0x5B8C)}{chr(0x6210)} \\u202etxt.exe \\u009b2J\\u007f"'
    assert wanted in lines[-1]
    assert not any(mark in line for line in lines for mark in (OVERRIDE, CSI, chr(0x7F)))
    assert json.loads(lines[-1])["text"] == said


class NoArgs(BaseModel):
    pass


async def three_lines(args: NoArgs, run: ToolRun) -> str:
    return "one\ntwo\nthree"


async def test_a_result_that_is_replaced_later_is_reported_once(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    harness.tools.add(
        harness.ctx,
        Tool(name="lines", description="Gives lines.", parameters=NoArgs, execute=three_lines),
    )
    harness.model.add(Reply(calls=(Call(name="lines"),)), Reply(text="Done."))

    async def shorten(info: StepInfo, proceed: Next[StepInfo, StepDecision]) -> StepDecision:
        if info.step == 2:
            # What makes a conversation shorter cuts a result down where it stands.
            session = info.agent.session
            whole = session.events[session.surface[-1]]
            assert isinstance(whole.data, ToolResultEvent)
            message = whole.data.message.model_copy(update={"content": (TextBlock(text="o"),)})
            shorter = whole.data.model_copy(update={"message": message})
            session.append(shorter, replaces=[whole.seq])
        return await proceed(info)

    harness.ctx.on(PRE_STEP, shorten)
    runner = await frontend(harness, json_lines=True)

    code = await runner.run()

    lines = [json.loads(line) for line in capsys.readouterr().out.splitlines()]
    assert code == 0
    assert [line["text"] for line in lines if line["type"] == "tool_result"] == ["one\ntwo\nthree"]


def test_the_package_can_be_run_as_a_module() -> None:
    done = subprocess.run(
        [sys.executable, "-m", "columbina", "--version"],
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )

    assert done.returncode == 0
    assert done.stdout == f"columbina {columbina.__version__}\n"
    assert done.stderr == ""


# Workflows


@dataclass
class Workshop:
    """The workflows as ``headless.yml`` loads them, composed here with that config by hand."""

    service: Workflows
    store: RunStore
    runner: Runner
    home: Path

    async def records(self, cwd: Path) -> list[RunRecord]:
        """Return the records of the runs of a working directory, the newest first."""
        listed = await self.service.listed(cwd, superseded=True)
        return [self.store.read(self.store.files(cwd, one.run_id)) for one in listed]

    async def record(self, cwd: Path) -> RunRecord:
        """Return the record of the one run of a working directory."""
        (only,) = await self.records(cwd)
        return only


@contextlib.asynccontextmanager
async def composed(harness: Harness, **rules: tuple[str, ...]) -> AsyncGenerator[Workshop]:
    """Load what the workflows need, and the workflows with the config of ``headless.yml``.

    The runs are kept in the working directory, where the rules let a saved script be read.
    """
    for plugin in (columbina.fs, columbina.sandbox, columbina.approval):
        await harness.ctx.plugin(plugin)
    await harness.ctx.plugin(columbina.permissions, dict(rules))
    harness.sessions.declare(harness.ctx, *WORKFLOW_EVENTS)
    home = harness.cwd / "runs"
    config = WorkflowsConfig(home=home, background=False, approvals="never", consent=False)
    store = RunStore(home)
    runner = Runner()
    service = Workflows(
        harness.ctx,
        config,
        agents=harness.agents,
        sessions=harness.sessions,
        runner=runner,
        mode=Mode(harness.ctx, guideline=config.guideline),
        store=store,
    )
    harness.ctx.provide(WORKFLOWS, service)
    tool = WorkflowTool(harness.ctx, service, harness.agents, store)
    harness.tools.add(harness.ctx, tool.tool)
    harness.ctx.use(PERMISSIONS).consents.add(harness.ctx, "workflows", tool.consent)
    try:
        yield Workshop(service, store, runner, home)
    finally:
        await service.close()


@pytest.fixture
async def shop(harness: Harness) -> AsyncIterator[Workshop]:
    async with composed(harness) as made:
        yield made


META = 'META = {"name": "check", "description": "Check the work in parts."}\n'


def started(body: str, call_id: str = "w1") -> Call:
    """Return the call of the tool that runs a workflow with this body."""
    return Call(name="workflow", arguments={"script": META + body}, call_id=call_id)


def results(harness: Harness, session_id: str) -> list[ToolResultEvent]:
    stored = harness.sessions.read(harness.cwd, session_id)
    return [event.data for event in stored.events if isinstance(event.data, ToolResultEvent)]


def ends(harness: Harness, session_id: str) -> list[TurnEndEvent]:
    stored = harness.sessions.read(harness.cwd, session_id)
    return [event.data for event in stored.events if isinstance(event.data, TurnEndEvent)]


async def test_a_workflow_runs_while_its_call_waits_and_the_answer_is_the_agents(
    harness: Harness, shop: Workshop, capsys: pytest.CaptureFixture[str]
) -> None:
    harness.model.add(Reply(calls=(started("return 'checked'"),)), Reply(text="Done."))
    runner = await frontend(harness, session_id="s-1")

    code = await runner.run()

    assert code == 0
    assert capsys.readouterr().out == "Done.\n"
    # The notice of the run is the result of its call; no turn is opened to tell it again.
    (result,) = results(harness, "s-1")
    assert result.error is None
    assert '"result":"checked"' in "".join(block.text for block in result.message.content)
    assert ends(harness, "s-1") == [TurnEndEvent(turn=1, reason="completed")]
    assert len(harness.model.requests) == 2
    stored = harness.sessions.read(harness.cwd, "s-1")
    sources = {
        event.data.source for event in stored.events if isinstance(event.data, UserMessageEvent)
    }
    assert "workflow" not in sources
    record = await shop.record(harness.cwd)
    assert record.status == "completed"
    assert (record.delivery, record.approvals) == ("foreground", "never")


async def test_a_workflow_that_nobody_was_asked_about_keeps_every_ceiling(
    harness: Harness, shop: Workshop
) -> None:
    harness.model.add(Reply(calls=(started("return 1"),)), Reply(text="Done."))
    runner = await frontend(harness, task="Check it +$5")

    assert await runner.run() == 0

    record = await shop.record(harness.cwd)
    assert record.caps == record.task_caps == {"USD": 5.0}
    assert record.fallback_tokens == 1_000_000


async def test_a_rule_that_refuses_workflows_holds_without_a_question(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    async with composed(harness, deny=("workflow",)) as made:
        harness.model.add(Reply(calls=(started("return 1"),)), Reply(text="Refused."))
        runner = await frontend(harness, session_id="s-1")

        code = await runner.run()

        assert code == 0
        assert capsys.readouterr().out == "Refused.\n"
        (result,) = results(harness, "s-1")
        assert result.error is not None
        assert result.error.code == "DENIED"
        assert await made.records(harness.cwd) == []


async def test_the_lines_of_json_tell_when_a_workflow_begins_and_ends(
    harness: Harness,
    shop: Workshop,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    # The clock stands still: one line of progress and no more.
    monkeypatch.setattr(columbina.apps.headless, "_now", lambda: 100.0)
    harness.model.add(Reply(calls=(started("return 1"),)), Reply(text="Done."))
    runner = await frontend(harness, json_lines=True)

    code = await runner.run()

    lines = [json.loads(line) for line in capsys.readouterr().out.splitlines()]
    record = await shop.record(harness.cwd)
    assert code == 0
    told = [line for line in lines if line["type"] == "workflow"]
    assert told == [
        {
            "type": "workflow",
            "event": "started",
            "run_id": record.id,
            "name": "check",
            "script": record.script,
        },
        {
            "type": "workflow",
            "event": "progress",
            "run_id": record.id,
            "status": "running",
            "done": 0,
            "agents": 0,
            "running": 0,
        },
        {
            "type": "workflow",
            "event": "ended",
            "run_id": record.id,
            "status": "completed",
            "agents": 0,
            "done": 0,
            "failed": 0,
            "skipped": 0,
            "spent": {},
        },
    ]
    kinds = [line["type"] for line in lines]
    assert kinds.index("tool_call") < lines.index(told[0])
    assert lines.index(told[-1]) < kinds.index("tool_result")
    assert (lines[-1]["type"], lines[-1]["text"]) == ("final", "Done.")


def summary(
    run_id: str,
    session_id: str,
    *,
    status: RunStatus = "running",
    done: int = 0,
    running: int = 0,
    agents: int = 0,
    call_id: str | None = None,
) -> RunSummary:
    """Return the snapshot of a run, as the workflows tell of one."""
    return RunSummary(
        run_id=run_id,
        session_id=session_id,
        call_id=call_id,
        name="check",
        description="Check the work in parts.",
        status=status,
        held=None,
        detail=None,
        started_at=0,
        ended_at=None,
        phases=(),
        counts=Counts(done=done, running=running),
        agents=agents,
        usage=Usage(),
        spent=(),
        unpriced=(),
        caps=(),
        chain_spent=(),
        task_spent=(),
        task_caps=(),
        fallback=FallbackView(limit=1_000_000, chain_used=0, task_used=0, unknown=False),
        budget=BudgetView(total=None, spent=0),
        log=(),
        here=True,
        resumed_from=None,
        resumed_by=None,
        script="script.py",
    )


def progress(run_id: str, done: int) -> dict[str, Any]:
    return {
        "type": "workflow",
        "event": "progress",
        "run_id": run_id,
        "status": "running",
        "done": done,
        "agents": 5,
        "running": 2,
    }


async def test_progress_is_told_at_most_every_five_seconds_for_each_run(
    harness: Harness, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    clock = [100.0]
    monkeypatch.setattr(columbina.apps.headless, "_now", lambda: clock[0])
    harness.model.add(Reply(text="Done.", hold=True))
    runner = await frontend(harness, session_id="s-1", json_lines=True)
    running = asyncio.ensure_future(runner.run())
    await asyncio.wait_for(harness.model.held(), GUARD_SECONDS)
    capsys.readouterr()

    def tell(
        run_id: str,
        at: float,
        *,
        session: str = "s-1",
        status: RunStatus = "running",
        done: int = 0,
    ) -> None:
        clock[0] = at
        told = summary(run_id, session, status=status, done=done, running=2, agents=5)
        harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(told, ()))

    tell("wr-1", 100.0, done=1)
    tell("wr-1", 104.9, done=2)
    tell("wr-2", 104.9)
    tell("wr-1", 105.0, done=3)
    # An ended run is told of by the line of its end, and another conversation's not at all.
    tell("wr-1", 200.0, status="completed", done=5)
    tell("wr-3", 200.0, session="elsewhere")
    told = [json.loads(line) for line in capsys.readouterr().out.splitlines()]
    harness.model.release()

    assert await asyncio.wait_for(running, GUARD_SECONDS) == 0
    assert told == [progress("wr-1", 1), progress("wr-2", 0), progress("wr-1", 3)]


async def test_progress_is_spaced_out_by_the_clock_of_the_machine(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    harness.model.add(Reply(text="Done.", hold=True))
    runner = await frontend(harness, session_id="s-1", json_lines=True)
    running = asyncio.ensure_future(runner.run())
    await asyncio.wait_for(harness.model.held(), GUARD_SECONDS)
    capsys.readouterr()

    for done in (1, 2):
        told = summary("wr-1", "s-1", done=done, running=2, agents=5)
        harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(told, ()))
    told = [json.loads(line) for line in capsys.readouterr().out.splitlines()]
    harness.model.release()

    assert await asyncio.wait_for(running, GUARD_SECONDS) == 0
    # Far less than five seconds go by between the two updates.
    assert told == [progress("wr-1", 1)]


async def test_progress_is_not_told_without_lines_of_json(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    harness.model.add(Reply(text="Done.", hold=True))
    runner = await frontend(harness, session_id="s-1")
    running = asyncio.ensure_future(runner.run())
    await asyncio.wait_for(harness.model.held(), GUARD_SECONDS)

    harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(summary("wr-1", "s-1"), ()))
    harness.model.release()

    assert await asyncio.wait_for(running, GUARD_SECONDS) == 0
    assert capsys.readouterr().out == "Done.\n"


async def test_a_turn_that_a_notice_opens_does_not_take_the_place_of_the_answer(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    async def notice(info: StepInfo, proceed: Next[StepInfo, StepDecision]) -> StepDecision:
        if (info.turn, info.step) == (1, 1):
            # A run that ended while nobody held the conversation tells of it now.
            info.agent.followup("A workflow has ended.", source="workflow")
        return await proceed(info)

    harness.ctx.on(PRE_STEP, notice)
    harness.model.add(Reply(text="Done."), Reply(text="Noted."))
    runner = await frontend(harness, session_id="s-1")

    code = await runner.run()

    assert code == 0
    assert capsys.readouterr().out == "Done.\n"
    assert len(ends(harness, "s-1")) == 2


async def test_an_answer_that_has_to_fit_a_schema_is_sent_back_after_a_workflow_as_before(
    harness: Harness, shop: Workshop, tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    schema = tmp_path / "schema.json"
    schema.write_text(
        json.dumps({"type": "object", "required": ["n"], "properties": {"n": {"type": "integer"}}}),
        encoding="utf-8",
    )
    harness.model.add(
        Reply(calls=(started("return 2"),)), Reply(text="two"), Reply(text='{"n": 2}')
    )
    runner = await frontend(harness, output_schema=str(schema))

    code = await runner.run()

    assert code == 0
    assert capsys.readouterr().out == '{"n": 2}\n'
    assert len(harness.model.requests) == 3
    assert len(await shop.records(harness.cwd)) == 1


async def test_a_run_that_is_interrupted_stops_its_workflow_and_waits_for_it(
    harness: Harness, shop: Workshop
) -> None:
    harness.model.add(Reply(calls=(started("return await agent('look')"),)))
    runner = await frontend(harness, session_id="s-1")
    running = asyncio.ensure_future(runner.run())
    await asyncio.wait_for(shop.runner.delegate.entered.get(), GUARD_SECONDS)
    (live,) = shop.service.live()

    running.cancel()
    with pytest.raises(asyncio.CancelledError):
        await asyncio.wait_for(running, GUARD_SECONDS)

    # The run was stopped and let go before the program could go.
    assert shop.service.live() == ()
    record = shop.store.read(shop.store.files(harness.cwd, live.id))
    assert (record.status, record.stop_cause) == ("stopped", "user")
    assert ends(harness, "s-1") == [TurnEndEvent(turn=1, reason="aborted", detail="user")]


LIMIT = Held("limit", "scripted", "The plan is used up until tomorrow.", None, "USAGE_LIMIT")


class Limited(FakeRunner):
    """Agents that come to a usage limit before their first request."""

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        self.orders.append(order)
        with contextlib.suppress(asyncio.CancelledError):
            await ctx.hold(order.key, LIMIT)
        return AgentResult(
            "stopped", None, Usage(), (), (), 0, "held", None, str(ctx.parent.cwd), None, ()
        )


async def test_a_workflow_that_is_held_is_stopped_since_nobody_could_continue_it(
    harness: Harness, shop: Workshop, capsys: pytest.CaptureFixture[str]
) -> None:
    shop.runner.delegate = Limited()
    harness.model.add(
        Reply(calls=(started("return await agent('look')"),)), Reply(text="It stopped.")
    )
    runner = await frontend(harness)

    code = await runner.run()

    assert code == 0
    assert capsys.readouterr().out == "It stopped.\n"
    record = await shop.record(harness.cwd)
    assert (record.status, record.stop_cause) == ("stopped", "failure")
    assert record.held is not None
    assert record.held.code == "USAGE_LIMIT"


async def spend(
    home: Path,
    scope: SpendScope,
    usage: Usage,
    money: tuple[Money, ...] = (),
    unpriced: tuple[str, ...] = (),
) -> None:
    """Record what was spent elsewhere in a task or a chain of runs, as another run would."""
    await TaskSpendStore(home).fold(scope, "elsewhere", 0, usage, money, unpriced, False)


@pytest.mark.parametrize(
    ("usage", "money", "unpriced", "code"),
    [
        (Usage(output_tokens=10), (Money(currency="USD", amount=20.0),), (), "SPEND_HELD"),
        (Usage(input_tokens=999_990, output_tokens=10), (), ("ollama/qwen3:8b",), "SPEND_TOKENS"),
    ],
)
async def test_the_ceilings_of_the_task_hold_a_workflow_that_nobody_was_asked_about(
    harness: Harness,
    shop: Workshop,
    capsys: pytest.CaptureFixture[str],
    usage: Usage,
    money: tuple[Money, ...],
    unpriced: tuple[str, ...],
    code: str,
) -> None:
    async def spent(info: StepInfo, proceed: Next[StepInfo, StepDecision]) -> StepDecision:
        if info.step == 1:
            session = info.agent.session
            task = SpendScope(session.id, TASK.of(session).begun_at, "an earlier chain")
            await spend(shop.home, task, usage, money, unpriced)
        return await proceed(info)

    harness.ctx.on(PRE_STEP, spent)
    harness.model.add(Reply(calls=(started("return await agent('look')"),)), Reply(text="Held."))
    runner = await frontend(harness)

    assert await runner.run() == 0

    assert capsys.readouterr().out == "Held.\n"
    record = await shop.record(harness.cwd)
    assert (record.status, record.stop_cause) == ("stopped", "spend")
    assert record.held is not None
    assert record.held.code == code
    assert shop.runner.delegate.orders == []


async def test_a_resume_in_a_later_task_cannot_reset_the_cap_of_its_chain(
    harness: Harness, shop: Workshop, capsys: pytest.CaptureFixture[str]
) -> None:
    shop.runner.delegate = Limited()
    harness.model.add(
        Reply(calls=(started("return await agent('look')"),)), Reply(text="It stopped.")
    )
    runner = await frontend(harness, session_id="s-1")
    assert await runner.run() == 0
    first = await shop.record(harness.cwd)
    assert (first.status, first.stop_cause) == ("stopped", "failure")
    chain = SpendScope(first.parent_session, first.task_seq, first.chain_id)
    await spend(shop.home, chain, Usage(output_tokens=10), (Money(currency="USD", amount=20.0),))
    shop.runner.delegate = FakeRunner()
    resumed = Call(name="workflow", arguments={"resume": first.id}, call_id="w2")
    harness.model.add(Reply(calls=(resumed,)), Reply(text="Held."))

    # A new task, a new run, and a task cap that nothing has spent: the chain still holds.
    assert await runner.run() == 0

    assert capsys.readouterr().out == "It stopped.\nHeld.\n"
    second, earlier = await shop.records(harness.cwd)
    assert earlier.id == first.id
    assert (second.resumed_from, second.chain_id) == (first.id, first.chain_id)
    assert second.task_seq != first.task_seq
    assert second.caps == first.caps == {"USD": 20.0}
    assert (second.status, second.stop_cause) == ("stopped", "spend")
    assert shop.runner.delegate.orders == []


async def test_without_the_workflows_a_run_tells_what_it_told_before(
    harness: Harness, capsys: pytest.CaptureFixture[str]
) -> None:
    harness.model.add(Reply(text="Done."))
    runner = await frontend(harness, json_lines=True)

    assert await runner.run() == 0

    lines = [json.loads(line) for line in capsys.readouterr().out.splitlines()]
    assert [line["type"] for line in lines] == ["session", "status", "text", "final"]
    assert harness.ctx.get(WORKFLOWS) is None

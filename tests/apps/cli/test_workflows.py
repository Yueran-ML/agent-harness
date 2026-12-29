"""Workflows at the terminal: their lines, the status line, their questions, and leaving.

The keys travel the real path: the prompt, the frontend, the commands. Where
it does not matter how a run came to its state, a typed stand-in of the
service holds the runs; the last test runs the real service.

Bounds of this file, guessed and not measured:

| bound | value | why |
|-------|-------|-----|
| WAIT  | 10 s  | a guard against a test that hangs, never a promise of how long anything takes |
"""

import asyncio
import json
from collections.abc import Sequence
from dataclasses import replace
from pathlib import Path

import pytest
from rich.text import Text

import clavilux.apps.cli
import clavilux.commands
import clavilux.session
from apps.cli.workflow_support import (
    INLINE,
    RUN_ID,
    FrontendWorkflows,
    ShownRun,
    served,
    summary,
)
from clavilux.agent.inbox import INBOX
from clavilux.approval import ApprovalRequest
from clavilux.apps import FRONTEND
from clavilux.apps.cli import Cli
from clavilux.apps.cli.approval import RunResponder
from clavilux.apps.cli.prompt import Prompt
from clavilux.apps.cli.status import status
from clavilux.apps.cli.terminal import TERMINAL
from clavilux.apps.cli.transcript import Symbols, Transcript, on_screen
from clavilux.apps.effort import LEFT, SOURCE, ULTRA, EffortHolder
from clavilux.commands import workflows as workflow_commands
from clavilux.kernel import Context
from clavilux.llm import TextBlock, Usage, UserMessage
from clavilux.prices import Money
from clavilux.session import SESSIONS, Session, ToolCallEvent, UserMessageEvent
from clavilux.workflows.events import (
    WORKFLOW_ASK,
    WORKFLOW_ASKABLE,
    WORKFLOW_ENDED,
    WORKFLOW_EVENTS,
    WORKFLOW_UPDATE,
    RunEnded,
    RunPlace,
    RunQuestion,
    RunUpdate,
    WorkflowEndedEvent,
    WorkflowStartedEvent,
)
from clavilux.workflows.service import WORKFLOWS, StartRequest, Workflows
from clavilux.workflows.types import AgentOrder, AgentResult, RunContext, RunStatus
from clavilux.workflows.views import Counts
from support.loop import MODEL, Harness, user
from support.terminal import CTRL_C, CTRL_D, ESCAPE, Desk, desk, until
from support.workflows import FakeRunner, script

WAIT = 10
OTHER = "wr-20261202T020000-12345678"


async def frontend(harness: Harness, at: Desk, service: Workflows | None = None) -> Cli:
    harness.ctx.provide(TERMINAL, at.terminal)
    if service is not None:
        harness.ctx.provide(WORKFLOWS, service)
    await harness.ctx.plugin(clavilux.commands)
    await harness.ctx.plugin(workflow_commands)
    await harness.ctx.plugin(clavilux.apps.cli, {"model": MODEL.model_dump(), "cwd": harness.cwd})
    cli = harness.ctx.use(FRONTEND)
    assert isinstance(cli, Cli)
    return cli


def question(
    session: Session, *, longer: str | None = "this exact command", label: str = "reader"
) -> RunQuestion:
    request = ApprovalRequest(
        session=session,
        call_id="call",
        tool="bash",
        summary="Run a command.",
        target="git status\nline\x1b[2A",
        reason="No rule allows it.",
    )
    return RunQuestion(request, RUN_ID, "review", "parent", "key", label, None, longer)


@pytest.fixture
async def log(ctx: Context) -> Session:
    await ctx.plugin(clavilux.session)
    sessions = ctx.use(SESSIONS)
    sessions.declare(ctx, *WORKFLOW_EVENTS)
    return sessions.create(ctx, ".", session_id="parent")


def started() -> WorkflowStartedEvent:
    return WorkflowStartedEvent(
        call_id="call",
        run_id=RUN_ID,
        name="review",
        description="Review.",
        script="/saved/script.py",
    )


def ended(status: str = "completed") -> WorkflowEndedEvent:
    return WorkflowEndedEvent(
        run_id=RUN_ID,
        name="review",
        status=status,
        detail=None,
        agents=40,
        done=34,
        failed=2,
        skipped=1,
        cached=3,
        duration_ms=61_000,
        usage=Usage(),
        money=(Money(currency="USD", amount=1.25),),
        unpriced=(),
        result=None,
        kept=(),
    )


def test_workflow_events_match_the_terminal_snapshot_and_never_print_the_script(
    log: Session,
) -> None:
    transcript = Transcript(Symbols())
    data = [
        ToolCallEvent(
            call_id="call",
            name="workflow",
            arguments=json.dumps(
                {
                    "script": 'META = {"name": "review", "description": "Review."}\n'
                    'secret_body = "hidden"',
                }
            ),
        ),
        started(),
        ended(),
        UserMessageEvent(
            message=UserMessage(content=(TextBlock(text="untrusted result"),)), source="workflow"
        ),
        ToolCallEvent(call_id="next", name="workflow", arguments=json.dumps({"resume": RUN_ID})),
        ended("stopped"),
    ]
    shown = [line for event in data for line in transcript.event(log.append(event))]
    actual = on_screen(shown, colours=False)
    expected = Path(__file__).parents[1] / "snapshots" / "workflows.txt"
    assert actual == expected.read_text(encoding="utf-8")
    assert "secret_body" not in actual
    assert "untrusted result" not in actual
    assert shown[-1].style == "red"


@pytest.mark.parametrize(
    "arguments",
    [
        "not JSON",
        "[]",
        "{}",
        '{"script": 4}',
        '{"script":"name = secret"}',
        '{"script_path":"secret.py"}',
    ],
)
def test_an_unrecognized_workflow_call_never_falls_back_to_printing_its_arguments(
    log: Session, arguments: str
) -> None:
    transcript = Transcript(Symbols(call="*"))
    event = log.append(ToolCallEvent(call_id="call", name="workflow", arguments=arguments))
    assert [line.plain for line in transcript.event(event)] == ["* workflow"]


@pytest.mark.parametrize("state", ["failed", "interrupted", "completed", "completed-with-failures"])
def test_ends_keep_optional_counts_optional_and_mark_failures(log: Session, state: str) -> None:
    event = ended(state).model_copy(
        update={"failed": 0, "skipped": 0, "money": (), "duration_ms": 250}
    )
    (line,) = Transcript(Symbols()).event(log.append(event))
    assert line.plain == f"◆ the workflow review ended: {state}, 37 of 40 agents done, after 250 ms"
    assert line.style == ("red" if state in {"failed", "interrupted"} else "dim")


def test_workflow_names_are_plain_text_and_terminal_controls_cannot_escape(log: Session) -> None:
    event = started().model_copy(update={"name": "[bold]x\x1b[2A"})
    shown = Transcript(Symbols()).event(log.append(event))
    output = on_screen(shown, colours=False)
    assert "[bold]x�[2A" in output
    assert "\x1b" not in output


def test_an_ascii_terminal_uses_an_ascii_workflow_end_mark(log: Session) -> None:
    with desk(encoding="ascii") as at:
        transcript = Transcript(Symbols.of(at.terminal))
        assert transcript.event(log.append(ended()))[0].plain.startswith("* the workflow")


@pytest.mark.parametrize("state", ["running", "paused", "held", "stopping"])
def test_the_status_segment_reports_completed_work_including_cached_and_skipped(
    log: Session, state: RunStatus
) -> None:
    run = replace(summary(), status=state)
    tail = "" if state == "running" else f", {state}"
    assert (
        status(log, MODEL, None, busy=False, runs=(run,))
        == f"{MODEL.model} | workflow review 12/40, 4 running{tail}"
    )


def test_several_runs_get_one_short_status_segment(log: Session) -> None:
    assert (
        status(log, MODEL, None, busy=True, runs=(summary(), summary()))
        == f"working · esc stops | {MODEL.model} | 2 workflows running"
    )


async def test_progress_redraws_only_the_current_session_and_keeps_what_is_typed(
    harness: Harness,
) -> None:
    service = FrontendWorkflows()
    with desk(columns=180) as at:
        cli = await frontend(harness, at, service)
        # Before the conversation there is no line to draw.
        harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(summary(), ()))
        running = asyncio.ensure_future(cli.run())
        await at.sees("/help lists the commands.")
        agent = service.adoptions[0]
        own = ShownRun(summary(session=agent.id))
        other = ShownRun(summary(OTHER, session="other"))
        ended = ShownRun(
            replace(summary("wr-20261202T030000-00000001", session=agent.id), status="completed")
        )
        service.runs.extend((own, other, ended))
        at.type("unfinished")
        harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(own.value, ()))
        await until(lambda: "workflow review 12/40, 4 running" in at.window()[-1])
        # The run of another conversation and one that has ended are not counted.
        assert "workflows running" not in cli.status_line()
        own.value = replace(own.value, counts=Counts(done=20, running=2))
        harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(other.value, ()))
        harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(own.value, ()))
        await until(lambda: "20/40, 2 running" in at.window()[-1])
        assert any("> unfinished" in line for line in at.window())
        own.value = replace(own.value, status="completed")
        harness.ctx.emit(WORKFLOW_ENDED, RunEnded(own.value, "notice"))
        await until(lambda: "workflow review" not in at.window()[-1])
        # The run of the other conversation ends too: leaving asks about the live runs of
        # every conversation of the program.
        other.value = replace(other.value, status="completed")
        # Clear the unfinished line, then leave: no run is left, so nothing is asked.
        at.type(CTRL_C)
        at.type(CTRL_D)
        assert await asyncio.wait_for(running, WAIT) == 0
    assert service.calls == []


@pytest.mark.parametrize("leave", ["command", "eof"])
@pytest.mark.parametrize("answer", ["y", "n", ESCAPE])
async def test_leaving_asks_about_all_runs_of_the_program_and_no_keeps_the_conversation(
    harness: Harness,
    leave: str,
    answer: str,
) -> None:
    service = FrontendWorkflows((summary(), summary(OTHER, session="other")))
    with desk(columns=180) as at:
        cli = await frontend(harness, at, service)
        running = asyncio.ensure_future(cli.run())
        await at.sees("/help lists the commands.")
        await until(lambda: "esc stops" not in cli.status_line())
        if leave == "command":
            at.enter("/exit")
        else:
            at.type(CTRL_D)
        await at.sees(
            "2 workflows are running. Leave and stop them? "
            "They can be resumed with /workflows resume ID. [y/n]"
        )
        await at.draws("[y/n]")
        if answer == ESCAPE:
            at.type(answer)
        else:
            at.enter(answer)
        if answer != "y":
            # The question stays above the prompt; the keys that answer it leave the prompt.
            await until(lambda: not any(line.startswith("[y/n]") for line in at.window()))
            assert not running.done()
            assert service.calls == []
            # The runs end by themselves meanwhile: then nothing is asked.
            service.runs.clear()
            at.type(CTRL_D)
        assert await asyncio.wait_for(running, WAIT) == 0
        if answer == "y":
            assert service.calls == [
                ("stop", RUN_ID),
                ("stop", OTHER),
                ("wait", RUN_ID),
                ("wait", OTHER),
            ]
            assert "(stopping the workflows. They are putting their work away.)" in at.seen()
        else:
            assert service.calls == []
        assert harness.model.requests == []


async def test_one_run_is_asked_about_in_the_singular(harness: Harness) -> None:
    service = FrontendWorkflows((summary(),))
    with desk(columns=180) as at:
        cli = await frontend(harness, at, service)
        running = asyncio.ensure_future(cli.run())
        await at.sees("/help lists the commands.")
        at.enter("/exit")
        await at.sees(
            "1 workflow is running. Leave and stop it? "
            "It can be resumed with /workflows resume ID. [y/n]"
        )
        await at.draws("[y/n]")
        at.enter("y")
        assert await asyncio.wait_for(running, WAIT) == 0
    assert service.calls == [("stop", RUN_ID), ("wait", RUN_ID)]


async def test_leaving_waits_for_every_run_and_goes_past_one_that_does_not_end_properly(
    harness: Harness,
) -> None:
    stopping = replace(summary("wr-20261202T030000-00000002"), status="stopping")
    told = replace(summary("wr-20261202T030000-00000003"), status="completed")
    unstoppable = summary("wr-20261202T030000-00000004")
    unclean = summary("wr-20261202T030000-00000005")
    service = FrontendWorkflows((summary(), stopping, told, unstoppable, unclean))
    service.unstoppable.add(unstoppable.run_id)
    service.unclean.add(unclean.run_id)
    with desk(columns=180) as at:
        cli = await frontend(harness, at, service)
        running = asyncio.ensure_future(cli.run())
        await at.sees("/help lists the commands.")
        at.enter("/exit")
        # A run that has ended and only tells its conversation is not running.
        await at.sees("4 workflows are running.")
        await at.draws("[y/n]")
        at.enter("y")
        assert await asyncio.wait_for(running, WAIT) == 0
        seen = at.seen()
    # A run that is stopping already is not stopped again; every run is waited for.
    assert [call for call in service.calls if call[0] == "stop"] == [
        ("stop", RUN_ID),
        ("stop", unstoppable.run_id),
        ("stop", unclean.run_id),
    ]
    assert [call[1] for call in service.calls if call[0] == "wait"] == [
        RUN_ID,
        stopping.run_id,
        told.run_id,
        unstoppable.run_id,
        unclean.run_id,
    ]
    assert f"clavilux: The workflow {unstoppable.run_id} could not be stopped" in seen
    assert (
        f"clavilux: The workflow {unclean.run_id} did not end properly: "
        "the journal could not be closed"
    ) in seen


async def test_a_disconnected_terminal_finishes_without_waiting_for_an_unanswerable_question(
    harness: Harness,
) -> None:
    service = FrontendWorkflows((summary(),))
    with desk() as at:
        cli = await frontend(harness, at, service)
        running = asyncio.ensure_future(cli.run())
        await at.sees("/help lists the commands.")
        at.hang_up()
        assert await asyncio.wait_for(running, WAIT) == 0
    # Nobody said to stop them: the program stops them as it ends, as a stop of the program.
    assert service.calls == []


@pytest.mark.parametrize(
    ("longer", "key", "answer"),
    [
        (None, "y", "allowed-once"),
        (None, "n", "rejected"),
        ("this command", "r", "allowed-for-run"),
        ("this command", "y", "allowed-once"),
        ("this command", "n", "rejected"),
        (None, ESCAPE, "rejected"),
    ],
)
async def test_run_questions_are_answered_at_the_terminal_with_only_the_offered_scope(
    log: Session,
    longer: str | None,
    key: str,
    answer: str,
) -> None:
    with desk() as at:
        prompt = Prompt(at.terminal)
        waiting = asyncio.ensure_future(prompt.line())
        answering = asyncio.ensure_future(RunResponder(prompt)(question(log, longer=longer)))
        offered = "[y/n]" if longer is None else "[y/r/n]"
        await at.draws(offered)
        assert "[review · reader] bash asks for a yes:" in at.seen()
        assert "    git status\n    line<U+001B>[2A\nNo rule allows it." in at.seen()
        assert ("every agent of this run" in at.seen()) == (longer is not None)
        if key == ESCAPE:
            at.type(key)
        else:
            at.enter(key)
        assert await asyncio.wait_for(answering, WAIT) == answer
        prompt.put_away()
        await waiting


async def test_questions_wait_in_turn_and_withdrawing_one_releases_the_next(log: Session) -> None:
    with desk() as at:
        prompt = Prompt(at.terminal)
        waiting = asyncio.ensure_future(prompt.line())
        responder = RunResponder(prompt)
        first = asyncio.ensure_future(responder(question(log, label="first")))
        await at.draws("[y/r/n]")
        second = asyncio.ensure_future(responder(question(log, label="second", longer=None)))
        await asyncio.sleep(0)
        assert "review · second" not in at.seen()
        first.cancel()
        with pytest.raises(asyncio.CancelledError):
            await first
        await at.sees("(the workflow question was withdrawn)")
        await at.draws("[y/n]")
        at.enter("y")
        assert await asyncio.wait_for(second, WAIT) == "allowed-once"
        prompt.put_away()
        await waiting


async def test_withdrawing_a_queued_question_does_not_answer_the_question_on_screen(
    log: Session,
) -> None:
    with desk() as at:
        prompt = Prompt(at.terminal)
        waiting = asyncio.ensure_future(prompt.line())
        responder = RunResponder(prompt)
        first = asyncio.ensure_future(responder(question(log, label="first")))
        await at.draws("[y/r/n]")
        queued = asyncio.ensure_future(responder(question(log, label="queued")))
        await asyncio.sleep(0)
        queued.cancel()
        with pytest.raises(asyncio.CancelledError):
            await queued
        assert not first.done()
        assert "review · queued" not in at.seen()
        at.enter("r")
        assert await asyncio.wait_for(first, WAIT) == "allowed-for-run"
        prompt.put_away()
        await waiting


async def test_the_root_listener_answers_questions_of_runs_after_a_session_switch(
    harness: Harness,
) -> None:
    service = FrontendWorkflows()
    with desk() as at:
        cli = await frontend(harness, at, service)
        before = await harness.agent()
        here = RunPlace(before.id, harness.cwd)
        # Whether a run asks about its merges at all goes by whether its questions are put.
        assert harness.ctx.bail(WORKFLOW_ASKABLE, here) is None
        assert await harness.ctx.serial(WORKFLOW_ASK, question(before.session)) is None
        running = asyncio.ensure_future(cli.run())
        await at.sees("/help lists the commands.")
        assert harness.ctx.bail(WORKFLOW_ASKABLE, here) is True
        original = service.adoptions[0]
        await until(lambda: "esc stops" not in cli.status_line())
        at.enter("/new")
        await until(lambda: len(service.adoptions) == 2)
        asking = asyncio.ensure_future(harness.ctx.serial(WORKFLOW_ASK, question(original.session)))
        await at.draws("[y/r/n]")
        at.enter("n")
        assert await asyncio.wait_for(asking, WAIT) == "rejected"
        at.type(CTRL_D)
        await asyncio.wait_for(running, WAIT)
        assert await harness.ctx.serial(WORKFLOW_ASK, question(original.session)) is None
        assert harness.ctx.bail(WORKFLOW_ASKABLE, here) is None


async def test_ultra_is_exposed_only_for_the_adopted_agent_and_the_old_team_source_withdraws(
    harness: Harness,
) -> None:
    service = FrontendWorkflows()
    with desk() as at:
        cli = await frontend(harness, at, service)
        assert isinstance(cli, EffortHolder)
        unrelated = await harness.agent()
        assert cli.effort_for(unrelated) is None
        running = asyncio.ensure_future(cli.run())
        await at.sees("/help lists the commands.")
        agent = service.adoptions[0]
        await cli.effort(agent, "ultracode")
        assert cli.effort_for(agent) == "ultra"
        assert await cli.how_to_work(agent) is None
        assert await cli.how_to_work(unrelated) is None
        agent.session.append(
            UserMessageEvent(
                message=UserMessage(content=(TextBlock(text=ULTRA),)), source=f"context/{SOURCE}"
            )
        )
        assert await cli.how_to_work(agent) == LEFT
        await cli.effort(agent, "default")
        assert cli.effort_for(agent) == "default"
        # With the workflows there and no run of them, leaving asks nothing.
        at.enter("/exit")
        assert await asyncio.wait_for(running, WAIT) == 0
    assert service.calls == []


async def test_ultra_is_the_team_where_the_workflows_are_switched_off_in_the_settings(
    harness: Harness,
) -> None:
    service = FrontendWorkflows(enabled=False)
    with desk() as at:
        cli = await frontend(harness, at, service)
        running = asyncio.ensure_future(cli.run())
        await at.sees("/help lists the commands.")
        agent = service.adoptions[0]
        await cli.effort(agent, "ultra")
        assert cli.effort_for(agent) == "ultra"
        assert await cli.how_to_work(agent) == ULTRA
        at.enter("/exit")
        assert await asyncio.wait_for(running, WAIT) == 0


async def test_the_public_refresh_redraws_without_a_keystroke() -> None:
    text = "before"
    with desk() as at:
        prompt = Prompt(at.terminal, status=lambda: text)
        prompt.refresh()
        waiting = asyncio.ensure_future(prompt.line())
        await at.draws("before")
        text = "after"
        prompt.refresh()
        await until(lambda: at.window()[-1] == "after")
        prompt.put_away()
        await waiting


@pytest.mark.parametrize("key", ["r", "unexpected", ""])
async def test_even_an_unoffered_answer_from_the_prompt_cannot_grant_a_run(
    log: Session,
    monkeypatch: pytest.MonkeyPatch,
    key: str,
) -> None:
    async def answer(self: Prompt, keys: str, choices: str, about: Sequence[Text] = ()) -> str:
        return key

    monkeypatch.setattr(Prompt, "ask", answer)
    with desk() as at:
        assert await RunResponder(Prompt(at.terminal))(question(log, longer=None)) == "rejected"


async def test_a_question_without_a_target_says_only_who_asks_and_why(log: Session) -> None:
    asked = question(log, longer=None)
    asked = replace(asked, request=replace(asked.request, target=None))
    with desk() as at:
        prompt = Prompt(at.terminal)
        waiting = asyncio.ensure_future(prompt.line())
        answering = asyncio.ensure_future(RunResponder(prompt)(asked))
        await at.draws("[y/n]")
        assert "bash asks for a yes:\nNo rule allows it.\n" in at.seen()
        at.enter("y")
        assert await asyncio.wait_for(answering, WAIT) == "allowed-once"
        prompt.put_away()
        await waiting


class KeptSessions(FakeRunner):
    """The stand-in for the model, whose agents write their sessions as real agents do.

    A resume reads what the agents of the earlier run spent from their sessions, and
    holds the run while one of them cannot be read: nobody knows what it spent. An agent
    that is taken up again goes on in the session that it had.
    """

    def __init__(self, harness: Harness) -> None:
        super().__init__()
        self._harness = harness

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        if order.resumption is None:
            sessions = self._harness.sessions
            child = sessions.create(
                self._harness.ctx, ctx.parent.cwd, session_id=f"child-{order.index}"
            )
            child.append(UserMessageEvent(message=user(order.prompt)))
            await child.flush()
        return await super().run(ctx, order)


async def test_explicit_stop_and_resume_travel_from_keys_to_real_journal_without_auto_waking(
    harness: Harness,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    real = await served(harness)
    runner = real.runner.delegate = KeptSessions(harness)
    service, store = real.service, real.store
    wakes: list[str] = []
    with desk(columns=180) as at:
        cli = await frontend(harness, at, service)
        running = asyncio.ensure_future(cli.run())
        try:
            await at.sees("/help lists the commands.")
            (agent,) = harness.agents.live.values()
            monkeypatch.setattr(agent, "wake", lambda: wakes.append(agent.id))
            agent.session.append(UserMessageEvent(message=user("Review this project.")))
            run = await service.start(
                agent, StartRequest(script("return await agent('wait')"), INLINE, None)
            )
            await asyncio.wait_for(runner.entered.get(), WAIT)
            await at.sees(f"runs in the background as {run.id}")
            await until(lambda: "0/1, 1 running" in cli.status_line())
            await until(lambda: "esc stops" not in cli.status_line())
            at.enter(f"/workflows stop {run.id[-8:]}")
            await at.sees(f"Stopping workflow {run.id}.")
            await asyncio.wait_for(service.wait_cleaned(run.id), WAIT)
            await at.sees("ended: stopped")
            old = store.read(store.files(agent.cwd, run.id))
            assert old.status == "stopped"
            assert old.stop_cause == "user"
            # The notice of a run that the user stopped waits for the next turn, and opens none.
            assert not INBOX.of(agent.session).next_turn
            assert wakes == []
            assert harness.model.requests == []
            await until(lambda: "workflow" not in cli.status_line())
            await until(lambda: "esc stops" not in cli.status_line())
            at.enter(f"/workflows resume {run.id}")
            await at.sees(f"Workflow {run.id} resumed as ")
            await asyncio.wait_for(runner.entered.get(), WAIT)
            (successor,) = service.live()
            assert successor.id != run.id
            assert successor.record.resumed_from == run.id
            assert store.read(store.files(agent.cwd, run.id)).resumed_by == successor.id
            assert wakes == []
            at.type(CTRL_D)
            await at.sees("1 workflow is running. Leave and stop it?")
            await at.draws("[y/n]")
            at.enter("y")
            assert await asyncio.wait_for(running, WAIT) == 0
            # Leaving waited until the run had put its work away and told its conversation.
            final = store.read(store.files(agent.cwd, successor.id))
            assert final.status == "stopped"
            assert final.stop_cause == "user"
            assert final.notice is not None
            assert final.notice.delivered
            assert service.live() == ()
            assert wakes == []
            assert harness.model.requests == []
        finally:
            if not running.done():
                running.cancel()
            await asyncio.gather(running, return_exceptions=True)
            await service.close()

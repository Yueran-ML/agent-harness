"""A person controls a run while it runs: steer, a new prompt, reuse of all, an agent's events.

The runs are real: interpreter, scheduler, journal, pool and service. Only the model's
runner is faked, and the agent that a steer reaches records what it is told.
"""

from __future__ import annotations

import json
from collections.abc import AsyncIterator, Callable, Set
from dataclasses import replace
from pathlib import Path

import pytest
from pydantic import JsonValue

from columbina.kernel import Context
from columbina.session import UserMessageEvent
from columbina.workflows.events import WorkflowAgentEvent
from columbina.workflows.journal import BegunLine, JournalFile, RepromptedLine, read_journal
from columbina.workflows.primitives import PROMPT_CHARACTERS
from columbina.workflows.run import Run
from columbina.workflows.scheduler import Decision, Scheduler
from columbina.workflows.script.values import Limits
from columbina.workflows.types import (
    AgentOrder,
    AgentResult,
    Edit,
    RunContext,
    RunError,
    RunLimits,
)
from support.loop import Harness, user
from support.workflows import FakeClock, FakeRunner, journal_of, result
from workflows.test_journal import issued
from workflows.test_primitives import Answers
from workflows.test_run import Factory, until
from workflows.test_scheduler import old, replay
from workflows.test_service import Desk, made
from workflows.test_service_resume import prepared
from workflows.test_tool import SOURCE, bench, data_of

LIMITS = RunLimits(1, 10, 30, 20, 60, 120, Limits())
"""One agent at a time, so that the second call of a run stays queued."""
BOTH = "return await parallel([agent('first'), agent('second')])"
MISSING = "wr-20261202T120000-01234567"


def failed(done: AgentResult) -> AgentResult:
    return replace(done, outcome="failed", value=None, reason="it broke")


class Children(FakeRunner):
    """Agents with child sessions of their own, from which the service accounts their work."""

    def __init__(self, desk: Desk, *, failing: Set[str] = frozenset()) -> None:
        super().__init__()
        self.desk = desk
        self.failing = failing

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        self.orders.append(order)
        child = await self.desk.harness.agent(session_id=f"child-{ctx.run_id}-{order.index}")
        child.session.append(
            WorkflowAgentEvent(
                run_id=ctx.run_id, key=order.key, label=order.label, phase=order.phase
            )
        )
        remove = await ctx.install_origins(child.session)
        try:
            await ctx.gate(order.key)
            ctx.started(order.key, child.id, child.cwd, None, "fake")
            done = replace(result(order.prompt), session_id=child.id, cwd=str(child.cwd))
            return failed(done) if order.prompt in self.failing else done
        finally:
            remove()
            await child.close()


class Heard:
    """What a live agent of a run is told, in place of its next step."""

    def __init__(self) -> None:
        self.said: list[tuple[object, str]] = []

    def steer(self, content: object, *, source: str = "steer", now: bool = False) -> None:
        self.said.append((content, source))


@pytest.fixture
async def factory(ctx: Context, tmp_path: Path) -> AsyncIterator[Factory]:
    made_factory = Factory(ctx, tmp_path)
    yield made_factory
    await made_factory.dispose()


async def begun(factory: Factory, runner: FakeRunner, body: str = BOTH) -> tuple[Run, str, str]:
    """Begin a run of two calls of which the first works and the second waits its turn."""
    run = factory.make(body, runner=runner, limits=LIMITS)
    run.begin()
    await until(lambda: len(run.rows()) == 2 and run.rows()[0].session_id is not None)
    first, second = run.rows()
    return run, first.key, second.key


def refused(control: Callable[[], None], said: str) -> None:
    with pytest.raises(RunError, match=said) as caught:
        control()
    assert caught.value.code == "RUN_STATE"


# Steer


async def test_a_person_steers_only_a_running_agent_of_a_live_run(factory: Factory) -> None:
    runner = FakeRunner()
    run, first, second = await begun(factory, runner)
    with pytest.raises(ValueError, match="nothing to say"):
        run.steer(first, " \n ")
    refused(lambda: run.steer("v1:missing#0", "Look."), "no agent")
    refused(lambda: run.steer(second, "Look."), "not running")
    refused(lambda: run.steer(first, "Look."), "no live agent")
    factory.listening.add("child-0")
    run.steer(first, "Look at\n  the tests.")
    assert factory.steered == [("child-0", "Look."), ("child-0", "Look at\n  the tests.")]
    assert run.log_lines()[-1] == "[first] the user said: Look at the tests."
    runner.release(first)
    await until(lambda: run.rows()[0].state == "done")
    refused(lambda: run.steer(first, "Again."), "not running")
    runner.release(second)
    await factory.finish(run)
    refused(lambda: run.steer(first, "Late."), "cannot reach")
    assert len(factory.steered) == 2


async def test_a_person_says_and_prompts_no_more_than_a_script_may_prompt(
    factory: Factory,
) -> None:
    runner = FakeRunner()
    run, first, second = await begun(factory, runner)
    factory.listening.add("child-0")
    longest = "x" * PROMPT_CHARACTERS
    refused(lambda: run.steer(first, longest + "x"), f"at most {PROMPT_CHARACTERS} characters")
    refused(lambda: run.reprompt(second, longest + "x"), f"at most {PROMPT_CHARACTERS} characters")
    # Nothing of what was refused reached the agent, the log or the journal.
    assert factory.steered == []
    assert not any("the user said" in line or "another prompt" in line for line in run.log_lines())
    run.steer(first, longest)
    run.reprompt(second, longest)
    assert factory.steered == [("child-0", longest)]
    runner.release(first)
    await until(lambda: len(runner.orders) == 2)
    runner.release(second)
    await factory.finish(run)
    assert runner.orders[1].prompt == longest
    assert read_journal(factory.files(run).journal, run.id).calls[second].prompt == longest


# A new prompt for a queued call


async def test_a_queued_call_runs_with_the_prompt_a_person_gave_it_under_its_own_key(
    factory: Factory,
) -> None:
    runner = FakeRunner()
    run, first, second = await begun(factory, runner)
    with pytest.raises(ValueError, match="empty"):
        run.reprompt(second, "  ")
    refused(lambda: run.reprompt("v1:missing#0", "Other."), "no agent")
    refused(lambda: run.reprompt(first, "Other."), "not queued")
    run.reprompt(second, "Review only the docs.")
    run.reprompt(second, "changed")
    assert run.log_lines()[-1] == "[second] was given another prompt before it began"
    runner.release(first)
    await until(lambda: len(runner.orders) == 2)
    runner.release(second)
    assert (await factory.finish(run)).result == ["first", "changed"]
    assert runner.orders[1].key == second
    assert runner.orders[1].prompt == "changed"
    assert run.rows()[1].label == "second"
    recorded = read_journal(factory.files(run).journal, run.id)
    assert recorded.calls[second].prompt == "changed"
    assert recorded.calls[first].prompt is None
    refused(lambda: run.reprompt(second, "Late."), "cannot change")


async def reprompted(factory: Factory, *, finish: bool) -> tuple[Run, str, str]:
    """A run whose queued second call was given the prompt 'changed', finished or stopped."""
    runner = FakeRunner()
    run, first, second = await begun(factory, runner)
    run.reprompt(second, "changed")
    if finish:
        runner.release(first)
        await until(lambda: len(runner.orders) == 2)
        runner.release(second)
    else:
        run.stop("user stop")
    await factory.finish(run)
    return run, first, second


async def test_a_resume_takes_the_result_of_a_reprompted_call_from_the_record(
    factory: Factory,
) -> None:
    previous, _, _ = await reprompted(factory, finish=True)
    runner = Answers()
    resumed = factory.make(
        BOTH,
        runner=runner,
        limits=LIMITS,
        replay=read_journal(factory.files(previous).journal, previous.id),
    )
    resumed.begin()
    assert (await factory.finish(resumed)).result == ["first", "changed"]
    assert runner.orders == []
    assert resumed.record.counts.cached == 2


async def test_a_reprompted_call_that_never_began_runs_again_with_its_given_prompt(
    factory: Factory,
) -> None:
    previous, first, second = await reprompted(factory, finish=False)
    runner = Answers()
    resumed = factory.make(
        BOTH,
        runner=runner,
        limits=LIMITS,
        replay=read_journal(factory.files(previous).journal, previous.id),
    )
    resumed.begin()
    assert (await factory.finish(resumed)).result == ["first", "changed"]
    taken_up, queued = runner.orders
    assert taken_up.resumption is not None
    assert taken_up.prompt == "first"
    assert (queued.key, queued.prompt, queued.resumption) == (second, "changed", None)
    assert "[second] runs with the prompt that a person gave it before" in resumed.log_lines()
    # The new journal says it again, so that a resume of the resumed run needs no other.
    again = read_journal(factory.files(resumed).journal, resumed.id)
    assert again.calls[second].prompt == "changed"
    assert again.calls[first].prompt is None


async def test_a_reprompted_call_keeps_its_prompt_after_an_earlier_change_ends_reuse(
    factory: Factory,
) -> None:
    previous, _, _ = await reprompted(factory, finish=False)
    runner = Answers()
    resumed = factory.make(
        "await agent('new')\n" + BOTH,
        runner=runner,
        limits=LIMITS,
        replay=read_journal(factory.files(previous).journal, previous.id),
    )
    resumed.begin()
    assert (await factory.finish(resumed)).result == ["first", "changed"]
    assert [order.prompt for order in runner.orders] == ["new", "first", "changed"]
    assert [order.resumption for order in runner.orders] == [None, None, None]


async def test_a_call_from_the_record_or_one_taking_up_its_session_keeps_its_prompt(
    factory: Factory,
) -> None:
    runner = FakeRunner()
    previous, first, second = await begun(factory, runner)
    runner.release(first)
    await until(lambda: previous.rows()[1].session_id is not None)
    previous.stop("user stop")
    await factory.finish(previous)
    again = FakeRunner()
    resumed = factory.make(
        BOTH,
        runner=again,
        limits=LIMITS,
        replay=read_journal(factory.files(previous).journal, previous.id),
    )
    resumed.begin()
    await until(lambda: len(again.orders) == 1)
    refused(lambda: resumed.reprompt(first, "Other."), "not queued")
    refused(lambda: resumed.reprompt(second, "Other."), "earlier session")
    again.release(second)
    assert (await factory.finish(resumed)).result == ["first", "second"]


async def test_a_new_prompt_is_read_back_with_its_call_and_never_before_it(
    tmp_path: Path,
) -> None:
    path = tmp_path / "journal.jsonl"
    journal = JournalFile.create(path)
    for line in (
        BegunLine(run="run", resumed_from=None, at=0),
        issued("k"),
        RepromptedLine(key="k", prompt="first", at=1),
        RepromptedLine(key="k", prompt="second", at=2),
        RepromptedLine(key="later", prompt="lost", at=3),
        issued("later", 1),
    ):
        journal.append(line)
    await journal.sync()
    journal.close()
    recorded = read_journal(path, "run")
    assert recorded.calls["k"].prompt == "second"
    assert "later" not in recorded.calls


# Reuse of all


def test_the_scheduler_gives_a_new_prompt_wherever_the_call_is_run_again() -> None:
    given = replace(old("queued", finished=False), started=None, prompt="given")
    stopped = replace(old("stopped", outcome="stopped"), prompt="taken up")
    done = replace(old("done"), prompt="done before")
    scheduler = Scheduler(journal_of(), replay(stopped, done, given), clock=FakeClock())
    assert scheduler.decide("stopped").prompt == "taken up"
    assert scheduler.decide("done") == Decision(done, None, False)
    assert scheduler.decide("missing") == Decision(None, None, True)
    assert scheduler.decide("queued") == Decision(None, None, False, "given")
    assert Scheduler(journal_of(), None, clock=FakeClock()).decide("queued") == Decision(
        None, None, False
    )


def test_reuse_of_all_takes_every_finished_call_and_never_ends_the_reuse() -> None:
    records = (
        old("failed", outcome="failed"),
        old("done"),
        old("skipped", outcome="skipped"),
        old("v1w:tree"),
        old("v1m:merge"),
        old("stopped", outcome="stopped"),
    )
    scheduler = Scheduler(journal_of(), replay(*records), clock=FakeClock(), reuse_all=True)
    assert scheduler.decide("new") == Decision(None, None, False)
    assert scheduler.decide("failed") == Decision(None, None, False)
    # A merge is done again: work committed since in its worktrees would be lost otherwise.
    assert scheduler.decide("v1m:merge") == Decision(None, None, False)
    assert not scheduler.diverged
    for key in ("done", "skipped", "v1w:tree"):
        assert scheduler.decide(key).cached is not None
    taken_up = scheduler.decide("stopped").resumption
    assert taken_up is not None
    assert taken_up.session_id == "s"
    assert not scheduler.diverged


SEQUENCE = "a = await agent('a')\nb = await agent('b')\nc = await agent('c')\n"


@pytest.mark.parametrize("reuse_all", [False, True])
async def test_reuse_of_all_runs_only_the_new_and_failed_calls(
    factory: Factory, reuse_all: bool
) -> None:
    first = factory.make(SEQUENCE + "return [a, b, c]", runner=Answers({"b": failed(result("b"))}))
    first.begin()
    assert (await factory.finish(first)).result == ["a", None, "c"]
    runner = Answers()
    resumed = factory.make(
        "n = await agent('new')\n" + SEQUENCE + "return [n, a, b, c]",
        runner=runner,
        replay=read_journal(factory.files(first).journal, first.id),
        reuse_all=reuse_all,
    )
    resumed.begin()
    assert (await factory.finish(resumed)).result == ["new", "a", "b", "c"]
    ran = [order.prompt for order in runner.orders]
    assert ran == (["new", "b"] if reuse_all else ["new", "a", "b", "c"])
    assert resumed.record.counts.cached == (2 if reuse_all else 0)
    saved = json.loads(factory.files(resumed).record.read_text(encoding="utf-8"))
    assert saved.get("reuse_all") == (True if reuse_all else None)
    assert resumed.record.reuse_all is reuse_all


async def test_reuse_of_all_delivers_cached_calls_among_new_ones_in_parallel(
    factory: Factory,
) -> None:
    first = factory.make("return await parallel([agent('a'), agent('b'), agent('c')])")
    first.begin()
    await factory.finish(first)
    runner = Answers()
    resumed = factory.make(
        "return await parallel([agent('new'), agent('c'), agent('a'), agent('b')])",
        runner=runner,
        replay=read_journal(factory.files(first).journal, first.id),
        reuse_all=True,
    )
    resumed.begin()
    assert (await factory.finish(resumed)).result == ["new", "c", "a", "b"]
    assert [order.prompt for order in runner.orders] == ["new"]
    assert resumed.record.counts.cached == 3


# The service: only its own runs, only their own agents


@pytest.fixture
async def desk(harness: Harness, monkeypatch: pytest.MonkeyPatch) -> AsyncIterator[Desk]:
    value = await made(harness, monkeypatch, background=False)
    one_at_a_time = value.service.config.model_copy(update={"concurrent": 1})
    monkeypatch.setattr(value.service, "_config", one_at_a_time)
    try:
        yield value
    finally:
        await value.service.close()


async def started(desk: Desk, body: str = BOTH) -> tuple[Run, list[str]]:
    run = await desk.start(body)
    await until(lambda: len(run.rows()) > 1 and run.rows()[0].session_id is not None)
    return run, [row.key for row in run.rows()]


async def test_the_service_steers_and_prompts_the_agents_of_its_own_runs(
    desk: Desk, harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    run, (first, second) = await started(desk)
    service = desk.service
    refused(lambda: service.steer(run.id, first, "Look."), "no live agent")
    child = await harness.agents.create(
        harness.ctx, harness.spec(), session_id="child-0", parent=desk.parent.id, delegation_depth=1
    )
    heard = Heard()
    monkeypatch.setattr(child, "steer", heard.steer)
    service.steer(run.id, first, "Look.")
    assert heard.said == [("Look.", "user")]
    service.reprompt(run.id, second, "changed")
    for control in (
        lambda: service.steer(MISSING, first, "Look."),
        lambda: service.reprompt(MISSING, second, "Other."),
    ):
        with pytest.raises(RunError) as caught:
            control()
        assert caught.value.code == "NO_RUN"
    delegate = desk.runner.delegate
    delegate.release(first)
    await until(lambda: len(delegate.orders) == 2)
    delegate.release(second)
    await desk.done(run)
    assert json.loads(desk.files(run).result.read_text(encoding="utf-8")) == ["first", "changed"]
    with pytest.raises(RunError) as caught:
        service.steer(run.id, first, "Late.")
    assert caught.value.code == "NO_RUN"
    await child.close()


async def test_an_agents_events_are_read_live_or_stored_and_only_from_the_runs_own_agents(
    desk: Desk, harness: Harness
) -> None:
    body = "return await parallel([agent('one'), agent('two'), agent('three'), agent('four')])"
    runner = desk.runner.delegate = Answers(auto=False)
    runner.answer = lambda order: replace(
        result(order.prompt), session_id=f"child-{order.index}", cwd=str(harness.cwd)
    )
    run, _ = await started(desk, body)
    service, cwd = desk.service, harness.cwd
    await until(lambda: len(run.rows()) == 4)
    keys = [row.key for row in run.rows()]
    assert await service.agent_events(cwd, run.id, keys[1]) == ()
    with pytest.raises(RunError, match="no agent") as caught:
        await service.agent_events(cwd, run.id, "v1:missing#0")
    assert caught.value.code == "RUN_STATE"
    with pytest.raises(RunError) as caught:
        await service.agent_events(cwd, MISSING, keys[0])
    assert caught.value.code == "NO_RUN"
    one = await harness.agents.create(
        harness.ctx, harness.spec(), session_id="child-0", parent=desk.parent.id, delegation_depth=1
    )
    one.session.append(UserMessageEvent(message=user("Read the docs.")))
    assert await service.agent_events(cwd, run.id, keys[0]) == tuple(one.session.events)
    # A conversation of its own, and an agent of another conversation, under the ids that
    # the runner gives the second and third agents; the fourth has no session at all.
    alone = await harness.agents.create(harness.ctx, harness.spec(), session_id="child-1")
    other = await harness.agents.create(
        harness.ctx, harness.spec(), session_id="child-2", parent="someone", delegation_depth=1
    )
    for agent in (alone, other):
        # A session is written to its file with its first event.
        agent.session.append(UserMessageEvent(message=user("Hello.")))
    for key in keys:
        runner.release(key)
    await desk.done(run)
    stored = await service.agent_events(cwd, run.id, keys[0])
    assert [event.type for event in stored] == [event.type for event in one.session.events]
    assert stored[-1].data == UserMessageEvent(message=user("Read the docs."))
    for key, said in ((keys[1], "is no agent"), (keys[2], "is no agent"), (keys[3], "cannot")):
        with pytest.raises(RunError, match=said) as caught:
            await service.agent_events(cwd, run.id, key)
        assert caught.value.code == "RUN_STATE"
    for agent in (one, alone, other):
        await agent.close()


async def test_a_resume_that_reuses_all_runs_only_the_failed_call_and_keeps_it_in_its_record(
    desk: Desk,
) -> None:
    desk.runner.delegate = Children(desk, failing={"b"})
    previous = await desk.start(SEQUENCE + "return [a, b, c, 1 / 0]")
    assert (await desk.done(previous)).status == "failed"
    fresh = desk.runner.delegate = Children(desk)
    resumed = await desk.service.resume(
        desk.harness.cwd,
        previous.id,
        parent=desk.parent,
        edits=(Edit("1 / 0", "0"),),
        reuse_all=True,
    )
    record = await desk.done(resumed)
    assert [order.prompt for order in fresh.orders] == ["b"]
    assert json.loads(desk.files(resumed).result.read_text(encoding="utf-8")) == ["a", "b", "c", 0]
    assert record.reuse_all
    saved = desk.files(resumed).record.read_text(encoding="utf-8")
    assert json.loads(saved)["reuse_all"] is True
    assert "reuse_all" not in json.loads(desk.files(previous).record.read_text(encoding="utf-8"))


async def test_a_prepared_successor_that_reuses_all_keeps_it_when_it_is_taken_up(
    desk: Desk,
) -> None:
    previous = await desk.start("return 1 / 0")
    assert (await desk.done(previous)).status == "failed"
    files, successor = prepared(desk, previous, linked=True)
    desk.store.write(files, successor.model_copy(update={"reuse_all": True}))
    await desk.service.listed(desk.harness.cwd)
    await desk.service.wait_cleaned(successor.id)
    after = desk.store.read(files)
    assert after.status == "completed"
    assert after.reuse_all


# The tool


async def test_reuse_of_all_is_given_only_with_a_resume_and_shown_before_it_is_asked(
    harness: Harness,
) -> None:
    at = await bench(harness)
    alone = await at.call(script=SOURCE, reuse_all=True)
    assert alone.error is not None
    assert alone.error.code == "WORKFLOW_ARGS"
    assert at.questions == []
    record = at.previous()
    # Changed arguments make each resume a question, so its preview is shown.
    changed: dict[str, JsonValue] = {"before": 4}
    assert (await at.call(resume=record.id, args=changed, reuse_all=True)).error is None
    assert data_of(at.questions[-1].target)["reuse_all"] is True
    assert at.service.resumes[-1]["reuse_all"] is True
    assert (await at.call(resume=record.id, args=changed)).error is None
    assert "reuse_all" not in data_of(at.questions[-1].target)
    assert at.service.resumes[-1]["reuse_all"] is False

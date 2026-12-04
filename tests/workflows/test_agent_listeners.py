"""Workflow listeners at the real loop, approval and persisted-session boundaries."""

from __future__ import annotations

import asyncio
from collections.abc import Callable
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Literal

import pytest
from pydantic import BaseModel

import columbina.approval
import columbina.fs
import columbina.workflows.agents as agents_module
from columbina.agent import (
    REQUEST,
    REQUEST_ERROR,
    STREAM,
    ErrorDecision,
    RequestDraft,
    RequestFailure,
    Retry,
    StreamFrame,
)
from columbina.approval import (
    APPROVAL,
    APPROVAL_ASK,
    ApprovalAskedEvent,
    ApprovalDecidedEvent,
    ApprovalRequest,
    Outcome,
)
from columbina.fs import FS
from columbina.kernel import Next
from columbina.llm import CallConfig, Finish, LlmFailure, Usage, UsageChunk
from columbina.llm.adapters.scripted import Call, Reply
from columbina.llm.throttle import THROTTLE, Throttle
from columbina.llm.throttle import Config as ThrottleConfig
from columbina.lsp import LSP, Servers
from columbina.lsp import Config as LspConfig
from columbina.permissions import PERMISSIONS, Rule, RuleSet
from columbina.retry import RetryEvent
from columbina.session import (
    SESSION_EVENT,
    AssistantAttemptEvent,
    AssistantMessageEvent,
    Committed,
    Session,
    ToolResultEvent,
)
from columbina.tools import Tool, ToolRun
from columbina.workflows.config import Config
from columbina.workflows.events import WORKFLOW_ASK, RunAnswer, RunQuestion, WorkflowUsageEvent
from columbina.workflows.spending import SpendHeld, SpendPermit
from columbina.workflows.types import Held
from support.loop import Harness, idle
from workflows.test_agents import GUARD_SECONDS, Bench, CheckoutIsolation, NoArgs, bench
from workflows.test_run import Factory


@dataclass
class WorkingClock:
    """Only the runner's work clock moves; asyncio and provider clocks stay real."""

    now: float = 0

    def monotonic(self) -> float:
        return self.now


def work_clock(monkeypatch: pytest.MonkeyPatch, made: Bench) -> WorkingClock:
    clock = WorkingClock()
    monkeypatch.setattr(agents_module, "time", clock)
    made.run.limits = replace(made.run.limits, agent_seconds=1)
    return clock


def notice_holds(monkeypatch: pytest.MonkeyPatch, made: Bench) -> asyncio.Queue[Held]:
    held: asyncio.Queue[Held] = asyncio.Queue()
    original = made.run.hold

    async def hold(key: str, reason: Held) -> None:
        held.put_nowait(reason)
        await original(key, reason)

    monkeypatch.setattr(made.run, "hold", hold)
    return held


def accounting(made: Bench) -> list[tuple[bool, Usage, int]]:
    """A ledger observer registered after the runner must see a held reservation."""
    reported: set[Session] = set()
    seen: list[tuple[bool, Usage, int]] = []

    def heard(committed: Committed) -> None:
        if made.run.owner(committed.session) is None:
            return
        data = committed.event.data
        if isinstance(data, WorkflowUsageEvent):
            reported.add(committed.session)
        elif isinstance(data, AssistantMessageEvent | AssistantAttemptEvent):
            seen.append((committed.session in reported, data.usage, made.run.permits))
            reported.discard(committed.session)
            made.run.spending["key-1"] = data.usage, (), ()

    made.harness.ctx.on(SESSION_EVENT, heard)
    return seen


def saved_markers(made: Bench) -> int:
    child = made.run.children[-1]
    saved = made.harness.sessions.read(child.spec.cwd, child.id)
    assert saved.events == child.session.events
    return sum(isinstance(event.data, WorkflowUsageEvent) for event in saved.events)


@pytest.mark.parametrize("usage", [None, Usage(), Usage(input_tokens=3, output_tokens=2)])
@pytest.mark.parametrize("finish", ["reply", "error", "empty-max"])
async def test_reported_usage_marker_survives_real_loop_and_disk(
    harness: Harness, usage: Usage | None, finish: str
) -> None:
    made = await bench(harness)
    seen = accounting(made)
    if finish == "reply":
        harness.model.add(Reply(text="answer", usage=usage))
    elif finish == "error":
        harness.model.add(
            Reply(text="partial", usage=usage, failure=LlmFailure(code="BROKEN", message="broken"))
        )
    else:
        harness.model.add(
            Reply(usage=usage, finish="max-tokens"), Reply(text="continued", usage=Usage())
        )
    result = await made.result()
    assert seen[0] == (usage is not None, usage or Usage(), 1)
    assert all(held == 1 for _, _, held in seen)
    expected_requests = 2 if finish == "empty-max" else 1
    assert len(seen) == expected_requests
    assert made.run.releases == expected_requests
    assert made.run.permits == 0
    assert saved_markers(made) == int(usage is not None) + int(finish == "empty-max")
    assert result.usage == seen[-1][1]
    assert result.outcome == ("failed" if finish == "error" else "done")
    if finish == "empty-max":
        assert seen[1] == (True, Usage(), 1)


@pytest.mark.parametrize("after_usage", [False, True])
async def test_cancel_consumes_only_usage_already_received(
    harness: Harness, after_usage: bool
) -> None:
    made = await bench(harness)
    seen = accounting(made)
    usage = Usage(output_tokens=4)

    def cancel(frame: StreamFrame) -> None:
        if after_usage and isinstance(frame.chunk, UsageChunk):
            frame.agent.cancel("parent")

    harness.ctx.on(STREAM, cancel)
    harness.model.add(Reply(text="partial", usage=usage, hold=not after_usage))
    task = asyncio.create_task(made.result())
    if not after_usage:
        await asyncio.wait_for(harness.model.held(), GUARD_SECONDS)
        made.run.children[0].cancel("parent")
    result = await asyncio.wait_for(task, GUARD_SECONDS)
    assert result.outcome == "stopped"
    assert result.value is None
    assert seen == [(after_usage, usage if after_usage else Usage(), 1)]
    assert saved_markers(made) == int(after_usage)
    assert made.run.permits == 0
    assert made.run.releases == 1


async def test_multiple_usage_chunks_write_once_and_next_request_resets(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = await bench(harness)
    seen = accounting(made)
    harness.model.add(
        (
            UsageChunk(usage=Usage(input_tokens=2)),
            UsageChunk(usage=Usage(input_tokens=4)),
            Finish(reason="error", failure=LlmFailure(code="QUOTA", message="limit")),
        ),
        Reply(text="retried without usage"),
    )
    original = made.run.hold

    async def immediately_resume(key: str, reason: Held) -> None:
        # The test user resumes only after the held request has been recorded.
        task = asyncio.create_task(original(key, reason))
        await asyncio.sleep(0)
        made.run.unblock(key)
        await task

    monkeypatch.setattr(made.run, "hold", immediately_resume)
    result = await made.result()
    assert result.value == "retried without usage"
    assert [reported for reported, _, _ in seen] == [True, False]
    assert saved_markers(made) == 1
    assert made.run.releases == 2


async def test_ordinary_agent_payload_and_log_have_no_workflow_marker(harness: Harness) -> None:
    made = await bench(harness)
    agent = await harness.agent(Reply(text="ordinary", usage=Usage()))
    agent.followup("hello")
    await idle(agent)
    await agent.close()
    saved = harness.sessions.read(agent.spec.cwd, agent.id)
    assert not any(isinstance(event.data, WorkflowUsageEvent) for event in saved.events)
    messages = [
        event.data for event in saved.events if isinstance(event.data, AssistantMessageEvent)
    ]
    assert len(messages) == 1
    assert "usage_known" not in messages[0].model_dump()
    assert made.run.releases == 0


@pytest.mark.parametrize("code", ["QUOTA", "USAGE_LIMIT"])
async def test_limit_hold_releases_then_resumes_and_excludes_waiting_time(
    harness: Harness, monkeypatch: pytest.MonkeyPatch, code: str
) -> None:
    made = await bench(harness)
    clock = work_clock(monkeypatch, made)
    held = notice_holds(monkeypatch, made)
    harness.model.add(
        Reply(failure=LlmFailure(code=code, message="account limit", resets_at_ms=1234)),
        Reply(text="after resume"),
    )
    task = asyncio.create_task(made.result())
    reason = await asyncio.wait_for(held.get(), GUARD_SECONDS)
    assert reason == Held("limit", "scripted", "account limit", 1234, code)
    assert len(harness.model.requests) == 1
    assert made.run.permits == 0
    assert made.run.releases == 1
    clock.now += 100
    made.run.unblock("key-1")
    result = await asyncio.wait_for(task, GUARD_SECONDS)
    assert result.value == "after resume"
    assert result.outcome == "done"
    assert made.run.releases == 2


async def test_cancel_during_limit_hold_does_not_retry(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = await bench(harness)
    held = notice_holds(monkeypatch, made)
    harness.model.add(Reply(failure=LlmFailure(code="QUOTA", message="account limit")))
    task = asyncio.create_task(made.bound.run(made.run, made.order()))
    await asyncio.wait_for(held.get(), GUARD_SECONDS)
    task.cancel()
    result = await asyncio.wait_for(task, GUARD_SECONDS)
    assert result.outcome == "stopped"
    assert len(harness.model.requests) == 1
    assert made.run.permits == 0
    assert made.run.releases == 1


async def test_pre_step_gate_prevents_next_request_and_does_not_spend_work_time(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = await bench(harness)
    clock = work_clock(monkeypatch, made)
    entered = asyncio.Event()
    original = made.run.gate
    visits = 0

    async def gate(key: str) -> None:
        nonlocal visits
        visits += 1
        if visits == 3:  # admission, first step, second step
            made.run.block(key)
            entered.set()
        await original(key)

    monkeypatch.setattr(made.run, "gate", gate)

    async def execute(args: NoArgs, run: ToolRun) -> str:
        return "continue"

    harness.tools.add(
        harness.ctx,
        Tool(name="continue", description="Continue", parameters=NoArgs, execute=execute),
    )
    harness.model.add(Reply(calls=(Call(name="continue"),)), Reply(text="done"))
    task = asyncio.create_task(made.result())
    await asyncio.wait_for(entered.wait(), GUARD_SECONDS)
    assert len(harness.model.requests) == 1
    clock.now += 100
    made.run.unblock("key-1")
    result = await asyncio.wait_for(task, GUARD_SECONDS)
    assert result.outcome == "done"
    assert result.steps == 2


async def test_allowance_wait_acquires_one_permit_after_resume(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = await bench(harness)
    clock = work_clock(monkeypatch, made)
    held = notice_holds(monkeypatch, made)
    original = made.run.request_permit
    requests = 0

    async def permit(key: str) -> SpendPermit:
        nonlocal requests
        requests += 1
        if requests == 1:
            raise SpendHeld(Held("spend", None, "allowance exhausted", None))
        return await original(key)

    monkeypatch.setattr(made.run, "request_permit", permit)
    harness.model.add(Reply(text="allowed"))
    task = asyncio.create_task(made.result())
    reason = await asyncio.wait_for(held.get(), GUARD_SECONDS)
    assert reason.why == "spend"
    assert not harness.model.requests
    assert made.run.permits == 0
    clock.now += 100
    made.run.unblock("key-1")
    result = await asyncio.wait_for(task, GUARD_SECONDS)
    assert result.value == "allowed"
    assert requests == 2
    assert made.run.releases == 1


async def test_request_listener_exception_releases_reservation(harness: Harness) -> None:
    made = await bench(harness)

    async def fail(draft: RequestDraft, proceed: Next[RequestDraft, CallConfig]) -> CallConfig:
        assert made.run.permits == 1
        raise RuntimeError("request hook broke")

    harness.ctx.on(REQUEST, fail)
    result = await made.result()
    assert result.outcome == "failed"
    assert result.reason is not None
    assert "request hook broke" in result.reason
    assert not harness.model.requests
    assert made.run.permits == 0
    assert made.run.releases == 1


async def test_rate_delay_respects_retry_after_and_total_wait_cap(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = await bench(harness, config=Config(home=harness.cwd / "home", rate_wait_seconds=3))
    harness.sessions.declare(harness.ctx, RetryEvent)
    clock = work_clock(monkeypatch, made)
    held = notice_holds(monkeypatch, made)
    delays: list[tuple[str, float]] = []

    async def cool(provider: str, seconds: float) -> None:
        delays.append((provider, seconds))
        assert made.run.permits == 0
        clock.now += seconds

    monkeypatch.setattr(made.runner, "_cool", cool)
    harness.model.add(
        Reply(failure=LlmFailure(code="RATE_LIMIT", message="slow", retry_after_ms=1500)),
        Reply(failure=LlmFailure(code="RATE_LIMIT", message="still slow")),
        Reply(text="cooled"),
    )
    task = asyncio.create_task(made.result())
    reason = await asyncio.wait_for(held.get(), GUARD_SECONDS)
    assert reason.why == "rate"
    assert reason.service == "scripted"
    assert delays == [("scripted", 1.5), ("scripted", 2)]
    assert len(harness.model.requests) == 2
    clock.now += 100
    made.run.unblock("key-1")
    result = await asyncio.wait_for(task, GUARD_SECONDS)
    assert result.value == "cooled"
    assert made.run.releases == 3
    retries = [
        event.data
        for event in made.run.children[0].session.events
        if isinstance(event.data, RetryEvent)
    ]
    assert [event.delay_ms for event in retries] == [1500, 1500]
    assert [event.attempt for event in retries] == [1, 2]


async def test_a_step_with_no_rate_wait_left_is_held_without_waiting_again(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = await bench(harness, config=Config(home=harness.cwd / "home", rate_wait_seconds=3))
    harness.sessions.declare(harness.ctx, RetryEvent)
    clock = work_clock(monkeypatch, made)
    held = notice_holds(monkeypatch, made)
    delays: list[float] = []

    def shorter() -> None:
        # The step has already waited longer than the wait it is now allowed.
        monkeypatch.setattr(
            made.runner, "_config", Config(home=harness.cwd / "home", rate_wait_seconds=1)
        )

    async def cool(provider: str, seconds: float) -> None:
        delays.append(seconds)
        clock.now += seconds
        asyncio.get_running_loop().call_soon(shorter)

    monkeypatch.setattr(made.runner, "_cool", cool)
    harness.model.add(
        Reply(failure=LlmFailure(code="RATE_LIMIT", message="slow", retry_after_ms=1500)),
        Reply(failure=LlmFailure(code="RATE_LIMIT", message="still slow")),
        Reply(text="cooled"),
    )
    task = asyncio.create_task(made.result())
    reason = await asyncio.wait_for(held.get(), GUARD_SECONDS)
    assert reason.why == "rate"
    assert delays == [1.5]
    assert len(harness.model.requests) == 2
    clock.now += 100
    made.run.unblock("key-1")
    assert (await asyncio.wait_for(task, GUARD_SECONDS)).value == "cooled"
    retries = [
        event.data
        for event in made.run.children[0].session.events
        if isinstance(event.data, RetryEvent)
    ]
    assert [event.delay_ms for event in retries] == [1500]


def approval_tool(harness: Harness, *, standing: str | None = "this target") -> list[Outcome]:
    outcomes: list[Outcome] = []

    async def execute(args: NoArgs, run: ToolRun) -> str:
        request = ApprovalRequest(
            run.session, run.call_id, "danger", "do it", "ask first", "target", standing
        )
        outcome = await harness.ctx.use(APPROVAL).ask(harness.ctx, request)
        outcomes.append(outcome)
        return outcome

    harness.tools.add(
        harness.ctx, Tool(name="danger", description="Ask", parameters=NoArgs, execute=execute)
    )
    return outcomes


async def approval_bench(harness: Harness) -> Bench:
    await harness.ctx.plugin(columbina.approval)
    return await bench(harness)


@pytest.mark.parametrize("answer", ["allowed-once", "allowed-for-run"])
async def test_equal_approval_questions_serialize_and_only_standing_grant_reuses(
    harness: Harness, monkeypatch: pytest.MonkeyPatch, answer: RunAnswer
) -> None:
    made = await approval_bench(harness)
    clock = work_clock(monkeypatch, made)
    outcomes = approval_tool(harness)
    questions: asyncio.Queue[RunQuestion] = asyncio.Queue()
    answers: asyncio.Queue[RunAnswer] = asyncio.Queue()
    ordinary: list[ApprovalRequest] = []
    both_waiting = asyncio.Event()
    asked = 0

    def heard(committed: Committed) -> None:
        nonlocal asked
        if isinstance(committed.event.data, ApprovalAskedEvent):
            asked += 1
            if asked == 2:
                both_waiting.set()

    async def ask(question: RunQuestion) -> RunAnswer:
        questions.put_nowait(question)
        return await answers.get()

    harness.ctx.on(WORKFLOW_ASK, ask)
    harness.ctx.on(SESSION_EVENT, heard)
    harness.ctx.on(APPROVAL_ASK, lambda request: ordinary.append(request))
    harness.model.add(
        Reply(calls=(Call(name="danger"),), when="first"),
        Reply(calls=(Call(name="danger"),), when="second"),
        Reply(text="first done", when="first"),
        Reply(text="second done", when="second"),
    )
    first = asyncio.create_task(made.bound.run(made.run, replace(made.order(), prompt="first")))
    second = asyncio.create_task(
        made.bound.run(made.run, replace(made.order(index=2), prompt="second"))
    )
    question = await asyncio.wait_for(questions.get(), GUARD_SECONDS)
    assert question.run_id == made.run.id
    assert question.run_name == made.run.name
    assert question.parent_session_id == made.run.parent_session_id
    assert question.label == "Review"
    assert question.phase == "Check"
    assert question.run_standing == "this target"
    await asyncio.wait_for(both_waiting.wait(), GUARD_SECONDS)
    assert questions.empty()
    clock.now += 100
    answers.put_nowait(answer)
    if answer == "allowed-once":
        again = await asyncio.wait_for(questions.get(), GUARD_SECONDS)
        assert again.key != question.key
        answers.put_nowait("allowed-once")
    results = await asyncio.wait_for(asyncio.gather(first, second), GUARD_SECONDS)
    assert [result.outcome for result in results] == ["done", "done"]
    assert outcomes == ["allowed-once", "allowed-once"]
    assert made.run.granted("danger", "target") == (answer == "allowed-for-run")
    assert questions.empty()
    assert not ordinary


class Aimed(BaseModel):
    target: str


async def test_a_yes_for_the_run_covers_every_call_of_a_tool_that_asks_first(
    harness: Harness,
) -> None:
    made = await approval_bench(harness)
    outcomes: list[Outcome] = []

    async def execute(args: Aimed, run: ToolRun) -> str:
        # The question that the permissions ask of such a tool: a yes covers any call of it.
        request = ApprovalRequest(
            run.session,
            run.call_id,
            "outside",
            "send",
            "asks first",
            args.target,
            "any call of outside",
        )
        outcome = await harness.ctx.use(APPROVAL).ask(harness.ctx, request)
        outcomes.append(outcome)
        return outcome

    harness.tools.add(
        harness.ctx,
        Tool(
            name="outside",
            description="Send",
            parameters=Aimed,
            execute=execute,
            asks_first="It sends things elsewhere.",
        ),
    )
    questions: list[RunQuestion] = []

    def ask(question: RunQuestion) -> RunAnswer:
        questions.append(question)
        return "allowed-for-run"

    harness.ctx.on(WORKFLOW_ASK, ask)
    harness.model.add(
        Reply(calls=(Call(name="outside", arguments={"target": "first"}),)),
        Reply(calls=(Call(name="outside", arguments={"target": "second"}),)),
        Reply(text="sent"),
    )
    assert (await made.result()).outcome == "done"
    assert len(questions) == 1
    assert questions[0].run_standing == "any call of outside"
    assert outcomes == ["allowed-once", "allowed-once"]
    assert made.run.granted("outside", None)
    assert not made.run.granted("outside", "first")


@pytest.mark.parametrize("existing", [False, True])
async def test_no_standing_always_asks_even_if_callback_returns_for_run(
    harness: Harness, existing: bool
) -> None:
    made = await approval_bench(harness)
    outcomes = approval_tool(harness, standing=None)
    if existing:
        made.run.grant("danger", "target")
    questions: list[RunQuestion] = []

    def ask(question: RunQuestion) -> RunAnswer:
        questions.append(question)
        return "allowed-for-run"

    harness.ctx.on(WORKFLOW_ASK, ask)
    harness.model.add(
        Reply(calls=(Call(name="danger"),)), Reply(calls=(Call(name="danger"),)), Reply(text="done")
    )
    assert (await made.result()).outcome == "done"
    assert len(questions) == 2
    assert outcomes == ["allowed-once", "allowed-once"]
    assert made.run.granted("danger", "target") is existing


@pytest.mark.parametrize(
    ("standing", "answer", "asked", "grants"),
    [
        ("this target", "allowed-for-run", 1, [("danger", "target")]),
        ("this target", "allowed-once", 2, []),
        ("this target", "rejected", 2, []),
        (None, "allowed-for-run", 2, []),
    ],
)
async def test_a_real_run_keeps_a_yes_for_the_run_once_and_never_a_once_only_answer(
    harness: Harness,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    standing: str | None,
    answer: RunAnswer,
    asked: int,
    grants: list[tuple[str, str | None]],
) -> None:
    made = await approval_bench(harness)
    outcomes = approval_tool(harness, standing=standing)
    factory = Factory(harness.ctx, tmp_path / "real")
    real = factory.make("return 1")
    kept: list[tuple[str, str | None]] = []
    grant = real.grant

    def counted(tool: str, target: str | None) -> None:
        kept.append((tool, target))
        grant(tool, target)

    monkeypatch.setattr(real, "grant", counted)
    # The questions of this agent go through the approval plugin to a real run, which
    # alone keeps and looks up what was granted for the run.
    monkeypatch.setattr(made.run, "asked", real.asked)
    monkeypatch.setattr(made.run, "granted", real.granted)
    monkeypatch.setattr(made.run, "grant", real.grant)
    questions: list[RunQuestion] = []

    def ask(question: RunQuestion) -> RunAnswer:
        questions.append(question)
        return answer

    harness.ctx.on(WORKFLOW_ASK, ask)
    harness.model.add(
        Reply(calls=(Call(name="danger"),)), Reply(calls=(Call(name="danger"),)), Reply(text="done")
    )
    try:
        assert (await made.result()).outcome == "done"
    finally:
        await factory.dispose()
    assert len(questions) == asked
    once = "rejected" if answer == "rejected" else "allowed-once"
    assert outcomes == [once, once]
    assert kept == grants
    assert real.granted("danger", "target") is bool(grants)


@pytest.mark.parametrize("answer", [None, "rejected"])
async def test_unanswered_or_denied_approval_is_recorded(
    harness: Harness, answer: Literal["rejected"] | None
) -> None:
    made = await approval_bench(harness)
    outcomes = approval_tool(harness)
    harness.ctx.on(WORKFLOW_ASK, lambda question: answer)
    harness.model.add(Reply(calls=(Call(name="danger"),)), Reply(text="handled"))
    await made.result()
    expected = answer or "unavailable"
    assert outcomes == [expected]
    child = made.run.children[0]
    decisions = [
        event.data.outcome
        for event in child.session.events
        if isinstance(event.data, ApprovalDecidedEvent)
    ]
    assert decisions == [expected]
    assert not made.run.granted("danger", "target")


async def test_cancel_approval_writes_withdrawal_and_releases_question_lock(
    harness: Harness,
) -> None:
    made = await approval_bench(harness)
    approval_tool(harness)
    entered = asyncio.Event()

    async def ask(question: RunQuestion) -> RunAnswer:
        entered.set()
        await asyncio.Event().wait()
        return "allowed-once"

    harness.ctx.on(WORKFLOW_ASK, ask)
    harness.model.add(Reply(calls=(Call(name="danger"),)))
    task = asyncio.create_task(made.bound.run(made.run, made.order()))
    await asyncio.wait_for(entered.wait(), GUARD_SECONDS)
    task.cancel()
    result = await asyncio.wait_for(task, GUARD_SECONDS)
    assert result.outcome == "stopped"
    child = made.run.children[0]
    saved = harness.sessions.read(child.spec.cwd, child.id)
    decisions = [
        event.data.outcome for event in saved.events if isinstance(event.data, ApprovalDecidedEvent)
    ]
    assert decisions == ["cancelled"]

    async def allow() -> RunAnswer:
        return "allowed-once"

    assert (
        await asyncio.wait_for(made.run.asked("danger", "target", allow), GUARD_SECONDS)
        == "allowed-once"
    )
    assert made.run.permits == 0


async def test_never_policy_does_not_ask_workflow_ui(harness: Harness) -> None:
    made = await approval_bench(harness)
    made.run.approvals = "never"
    outcomes = approval_tool(harness)
    questions: list[RunQuestion] = []
    harness.ctx.on(WORKFLOW_ASK, lambda question: questions.append(question))
    harness.model.add(Reply(calls=(Call(name="danger"),)), Reply(text="refused"))
    await made.result()
    assert outcomes == ["rejected"]
    assert not questions


async def test_non_workflow_approval_reaches_ordinary_listener(harness: Harness) -> None:
    await approval_bench(harness)
    outcomes = approval_tool(harness)
    questions: list[RunQuestion] = []
    ordinary: list[ApprovalRequest] = []
    harness.ctx.on(WORKFLOW_ASK, lambda question: questions.append(question))

    def ask(request: ApprovalRequest) -> Outcome:
        ordinary.append(request)
        return "allowed-once"

    harness.ctx.on(APPROVAL_ASK, ask)
    agent = await harness.agent(Reply(calls=(Call(name="danger"),)), Reply(text="ordinary"))
    agent.followup("do it")
    await idle(agent)
    assert outcomes == ["allowed-once"]
    assert len(ordinary) == 1
    assert not questions


async def test_optional_service_install_is_repeatable_and_preserves_artifact_binder(
    harness: Harness,
) -> None:
    made = await bench(harness)
    await harness.ctx.plugin(columbina.fs)
    await harness.ctx.plugin(columbina.approval)
    fs = harness.ctx.use(FS)
    fs.grants.add(harness.ctx, "workflows", lambda access: False)
    servers = Servers(LspConfig())
    harness.ctx.provide(LSP, servers)
    made.runner.install(harness.ctx, made.run.owner)
    made.runner.install(harness.ctx, made.run.owner)
    assert "workflows" in fs.grants
    assert "workflow-agent-reads" in fs.grants
    harness.model.add(Reply(text="done"))
    await made.result()
    assert made.run.releases == 1
    assert servers.withholds(made.run.children[0].session)


async def test_checkout_lsp_stops_before_isolation_finishes(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    isolation = CheckoutIsolation(harness.cwd.parent / "checkouts")
    ended: list[Path] = []
    isolation.close_seen = lambda: bool(ended)
    made = await bench(
        harness, isolation=isolation, config=Config(home=harness.cwd / "home", lsp=True)
    )
    servers = Servers(LspConfig())

    async def release(root: Path) -> None:
        assert made.run.children[0].session.closed
        ended.append(root)

    monkeypatch.setattr(servers, "release", release)
    harness.ctx.provide(LSP, servers)
    made.runner.install(harness.ctx, made.run.owner)
    harness.model.add(Reply(text="done"))
    result = await made.result(replace(made.order(), isolation="worktree"))
    assert result.outcome == "done"
    assert result.worktree is not None
    assert ended == [Path(result.worktree.path)]
    assert not servers.withholds(made.run.children[0].session)


async def test_rate_retry_waits_for_shared_throttle_to_cool(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = await bench(harness)
    clock = work_clock(monkeypatch, made)
    throttle = Throttle(ThrottleConfig())
    entered = asyncio.Event()
    resume = asyncio.Event()

    async def cooled(provider: str) -> None:
        assert provider == "scripted"
        entered.set()
        await resume.wait()

    monkeypatch.setattr(throttle, "cooled", cooled)
    harness.ctx.provide(THROTTLE, throttle)
    harness.model.add(
        Reply(failure=LlmFailure(code="RATE_LIMIT", message="wait")), Reply(text="cooled")
    )
    task = asyncio.create_task(made.result())
    await asyncio.wait_for(entered.wait(), GUARD_SECONDS)
    assert len(harness.model.requests) == 1
    assert made.run.permits == 0
    clock.now += 100
    resume.set()
    result = await asyncio.wait_for(task, GUARD_SECONDS)
    assert result.outcome == "done"
    assert result.value == "cooled"
    assert not made.run.holds


async def test_rate_cooling_timeout_becomes_a_hold(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    # This deliberately short configured cap tests the timeout branch, not speed.
    made = await bench(harness, config=Config(home=harness.cwd / "home", rate_wait_seconds=0.01))
    clock = work_clock(monkeypatch, made)
    held = notice_holds(monkeypatch, made)

    async def cool(provider: str, seconds: float) -> None:
        await asyncio.Event().wait()

    monkeypatch.setattr(made.runner, "_cool", cool)
    harness.model.add(
        Reply(failure=LlmFailure(code="RATE_LIMIT", message="wait")), Reply(text="resumed")
    )
    task = asyncio.create_task(made.result())
    reason = await asyncio.wait_for(held.get(), GUARD_SECONDS)
    assert reason.why == "rate"
    assert made.run.permits == 0
    assert len(harness.model.requests) == 1
    clock.now += 100
    made.run.unblock("key-1")
    assert (await asyncio.wait_for(task, GUARD_SECONDS)).value == "resumed"


async def test_cancel_while_waiting_for_a_reservation_acquires_nothing(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = await bench(harness)
    entered = asyncio.Event()

    async def permit(key: str) -> SpendPermit:
        entered.set()
        await asyncio.Event().wait()
        raise AssertionError("the blocked reservation cannot be granted")

    monkeypatch.setattr(made.run, "request_permit", permit)
    task = asyncio.create_task(made.bound.run(made.run, made.order()))
    await asyncio.wait_for(entered.wait(), GUARD_SECONDS)
    task.cancel()
    result = await asyncio.wait_for(task, GUARD_SECONDS)
    assert result.outcome == "stopped"
    assert not harness.model.requests
    assert made.run.permits == 0
    assert made.run.releases == 0
    assert made.run.children[0].session.closed


async def test_other_request_failures_are_passed_to_existing_retry_listener(
    harness: Harness,
) -> None:
    made = await bench(harness)
    heard: list[str] = []

    async def retry(
        failed: RequestFailure, proceed: Next[RequestFailure, ErrorDecision]
    ) -> ErrorDecision:
        assert made.run.permits == 0
        heard.append(failed.failure.code)
        return Retry()

    harness.ctx.on(REQUEST_ERROR, retry)
    harness.model.add(
        Reply(failure=LlmFailure(code="TEMPORARY", message="try again")), Reply(text="retried")
    )
    result = await made.result()
    assert result.value == "retried"
    assert heard == ["TEMPORARY"]
    assert not made.run.holds
    assert made.run.releases == 2


async def test_a_request_failure_of_an_ordinary_agent_is_left_to_the_other_listeners(
    harness: Harness,
) -> None:
    made = await bench(harness)
    heard: list[str] = []

    async def retry(
        failed: RequestFailure, proceed: Next[RequestFailure, ErrorDecision]
    ) -> ErrorDecision:
        heard.append(failed.failure.code)
        return Retry()

    harness.ctx.on(REQUEST_ERROR, retry)
    agent = await harness.agent(
        Reply(failure=LlmFailure(code="RATE_LIMIT", message="wait")), Reply(text="ordinary")
    )
    agent.followup("hello")
    await idle(agent)
    await agent.close()
    assert heard == ["RATE_LIMIT"]
    assert not made.run.holds
    assert made.run.releases == 0


async def test_registered_workflow_restriction_does_not_block_parent_lease(
    harness: Harness,
) -> None:
    made = await bench(harness, policies=True)
    parent = await harness.agent(session_id="parent")
    permissions = harness.ctx.use(PERMISSIONS)
    made.runner.install(harness.ctx, made.run.owner)
    made.runner.install(harness.ctx, made.run.owner)
    lease = await permissions.lease(parent.session)
    assert lease.parent_session_id == parent.id
    await parent.close()
    assert permissions.lease_readable(lease, harness.cwd, "ordinary.txt") is None


async def test_run_grant_cannot_bypass_installed_captured_deny(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = await bench(harness, policies=True)
    outcomes = approval_tool(harness)
    made.run.grant("danger", "target")
    made.run.parent = replace(
        made.run.parent,
        policy=replace(made.run.parent.policy, rules=RuleSet(deny=(Rule("danger"),))),
    )
    permissions = harness.ctx.use(PERMISSIONS)
    original = made.run.install_origins

    async def install(session: Session) -> Callable[[], None]:
        remove_origins = await original(session)
        remove_lease = permissions.install_lease(session, made.run.parent.policy)

        def remove() -> None:
            remove_lease()
            remove_origins()

        return remove

    monkeypatch.setattr(made.run, "install_origins", install)
    harness.model.add(Reply(calls=(Call(name="danger"),)), Reply(text="refused"))
    result = await made.result()
    assert result.outcome == "done"
    assert not outcomes
    failed = [
        event.data
        for event in made.run.children[0].session.events
        if isinstance(event.data, ToolResultEvent)
    ]
    assert len(failed) == 1
    assert failed[0].error is not None
    assert failed[0].error.code == "DENIED"


async def test_two_questions_of_one_agent_at_once_keep_its_work_clock_still(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = await approval_bench(harness)
    clock = work_clock(monkeypatch, made)
    outcomes: list[Outcome] = []

    async def execute(args: NoArgs, run: ToolRun) -> str:
        request = ApprovalRequest(
            run.session, run.call_id, "danger", "do it", "ask first", "target", "this target"
        )
        outcome = await harness.ctx.use(APPROVAL).ask(harness.ctx, request)
        outcomes.append(outcome)
        return outcome

    harness.tools.add(
        harness.ctx,
        Tool(
            name="danger",
            description="Ask",
            parameters=NoArgs,
            execute=execute,
            concurrency_safe=True,
        ),
    )
    questions: asyncio.Queue[RunQuestion] = asyncio.Queue()
    answers: asyncio.Queue[RunAnswer] = asyncio.Queue()
    both_waiting = asyncio.Event()
    asked = 0

    def heard(committed: Committed) -> None:
        nonlocal asked
        if isinstance(committed.event.data, ApprovalAskedEvent):
            asked += 1
            if asked == 2:
                both_waiting.set()

    async def ask(question: RunQuestion) -> RunAnswer:
        questions.put_nowait(question)
        return await answers.get()

    harness.ctx.on(WORKFLOW_ASK, ask)
    harness.ctx.on(SESSION_EVENT, heard)
    harness.model.add(
        Reply(calls=(Call(name="danger"), Call(name="danger"))), Reply(text="both done")
    )
    task = asyncio.create_task(made.result())
    await asyncio.wait_for(questions.get(), GUARD_SECONDS)
    # Both calls run beside each other, and both wait for an answer.
    await asyncio.wait_for(both_waiting.wait(), GUARD_SECONDS)
    clock.now += 100
    answers.put_nowait("allowed-once")
    await asyncio.wait_for(questions.get(), GUARD_SECONDS)
    # One question is answered, the other still waits: the clock still stands.
    clock.now += 100
    answers.put_nowait("allowed-once")
    result = await asyncio.wait_for(task, GUARD_SECONDS)
    assert result.outcome == "done"
    assert result.value == "both done"
    assert outcomes == ["allowed-once", "allowed-once"]


async def test_work_time_spent_before_a_wait_ends_the_agent_once_the_wait_is_over(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = await bench(harness)
    clock = work_clock(monkeypatch, made)

    async def execute(args: NoArgs, run: ToolRun) -> str:
        # The tool works for longer than the agent may, and the agent waits at its next step.
        clock.now += 2
        return "worked"

    harness.tools.add(
        harness.ctx,
        Tool(name="work", description="Work", parameters=NoArgs, execute=execute),
    )
    harness.model.add(Reply(calls=(Call(name="work"),)), Reply(text="partial", hold=True))
    result = await made.result()
    assert result.outcome == "failed"
    assert result.value is None
    assert "it worked for 1 s" in (result.reason or "")
    assert made.run.permits == 0


async def test_without_a_shared_throttle_a_rate_limit_waits_out_its_own_delay(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    # This deliberately short configured cap cuts the one-second delay short.
    made = await bench(harness, config=Config(home=harness.cwd / "home", rate_wait_seconds=0.01))
    clock = work_clock(monkeypatch, made)
    held = notice_holds(monkeypatch, made)
    assert harness.ctx.get(THROTTLE) is None
    harness.model.add(
        Reply(failure=LlmFailure(code="RATE_LIMIT", message="wait")), Reply(text="resumed")
    )
    task = asyncio.create_task(made.result())
    reason = await asyncio.wait_for(held.get(), GUARD_SECONDS)
    assert reason.why == "rate"
    assert len(harness.model.requests) == 1
    clock.now += 100
    made.run.unblock("key-1")
    assert (await asyncio.wait_for(task, GUARD_SECONDS)).value == "resumed"

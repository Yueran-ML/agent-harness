"""Workflow runner behavior through real Agents, session logs and Scripted requests."""

from __future__ import annotations

import asyncio
from collections.abc import Callable
from dataclasses import dataclass, replace
from pathlib import Path

import pytest
from pydantic import BaseModel, JsonValue

import columbina.approval
import columbina.fs
import columbina.guard.budget
import columbina.permissions
import columbina.sandbox
import columbina.subagents
from columbina.agent import Agent, ContextSource
from columbina.approval import APPROVAL
from columbina.builtin_tools.read import read_tool
from columbina.fs import FS, Access, locate
from columbina.llm import LLM, CallConfig, LlmFailure, Usage
from columbina.llm.adapters.scripted import Call, Reply, Scripted
from columbina.llm.throttle import LANE
from columbina.permissions import Permissions, PolicyLease, RuleSet
from columbina.permissions.rules import Rule
from columbina.places import Root
from columbina.prices import Money
from columbina.project_policy import ORIGINS, ProjectOrigins
from columbina.sandbox import SANDBOX
from columbina.session import Session, ToolResultEvent, TurnStartEvent, UserMessageEvent
from columbina.subagents import SUBAGENTS, Subagents
from columbina.subagents.types import Found, SubagentType
from columbina.tools import Tool, ToolFailure, ToolRun
from columbina.workflows.agents import FRAME, GO_ON, REMIND, WorkflowAgents
from columbina.workflows.config import Config
from columbina.workflows.events import WORKFLOW_EVENTS, WorkflowAgentEvent
from columbina.workflows.isolation import Isolation, IsolationError, IsolationUsage
from columbina.workflows.spending import SpendPermit
from columbina.workflows.structured import STRUCTURED, STRUCTURED_NOTE, StructuredAnswers
from columbina.workflows.types import (
    AgentOrder,
    AgentRef,
    AgentResult,
    AgentRunner,
    Effort,
    ParentInfo,
    Resumption,
    RunError,
    WorktreeNote,
)
from support.links import link_directory, unlink_directory
from support.loop import Harness, idle, lingering
from support.workflows import FakeRunHandle
from workflows.test_records import sample

# Guards bound a broken test, not product performance. The working-time limit
# below is a deliberately short input; no exact elapsed duration is asserted. It is long
# enough for the agent's request to be under way and to have written something when it ends:
# 0.02 s could end before the first word of the reply.
GUARD_SECONDS = 5
WORK_SECONDS = 1.0
EMPTY_ISOLATION = IsolationUsage()


class TrackingRun(FakeRunHandle):
    def __init__(self, harness: Harness) -> None:
        origins = ProjectOrigins(harness.cwd, harness.cwd, harness.cwd, harness.cwd)
        parent = ParentInfo(
            "parent",
            harness.cwd,
            CallConfig(provider="scripted", model="script"),
            "Parent prompt",
            None,
            "default",
            "workspace-write",
            False,
            "Review this.\nKeep the tests.",
            7,
            harness.cwd,
            harness.cwd,
            PolicyLease("parent", origins, "workspace-write", False, RuleSet()),
            "base",
        )
        super().__init__(
            harness.ctx.scope("run"), parent, sample(harness.cwd), harness.cwd / "artifacts"
        )
        self.harness = harness
        self.children: list[Agent] = []
        self.starting = asyncio.Event()
        self.origin_removed: list[str] = []

    async def install_origins(self, child: Session) -> Callable[[], None]:
        assert isinstance(child.events[-1].data, WorkflowAgentEvent) or any(
            isinstance(event.data, WorkflowAgentEvent) for event in child.events
        )
        agent = self.harness.agents.live[child.id]
        self.children.append(agent)
        self.installed.append(child)
        remove = ORIGINS.install(
            child, replace(self.parent.policy.origins, mapped_cwd=agent.spec.cwd)
        )

        def dispose() -> None:
            remove()
            if child.id not in self.origin_removed:
                self.origin_removed.append(child.id)

        return dispose

    def started(
        self, key: str, session_id: str, cwd: Path, worktree: WorktreeNote | None, model: str
    ) -> None:
        assert any(child.id == session_id for child in self.installed)
        assert (
            ORIGINS.get(next(child for child in self.installed if child.id == session_id))
            is not None
        )
        super().started(key, session_id, cwd, worktree, model)
        self.starting.set()

    def owner(self, session: Session) -> AgentRef | None:
        for event in reversed(session.events):
            data = event.data
            if isinstance(data, WorkflowAgentEvent) and data.run_id == self.id:
                return AgentRef(self, data.key, data.label, data.phase)
        return None


@dataclass
class Bench:
    harness: Harness
    run: TrackingRun
    runner: WorkflowAgents
    answers: StructuredAnswers
    config: Config
    bound: AgentRunner

    def order(self, *, index: int = 1) -> AgentOrder:
        return AgentOrder(
            self.run.id,
            f"key-{index}",
            index,
            "find the answer",
            "Review",
            "Check",
            None,
            None,
            None,
            None,
            None,
            (),
            None,
            True,
            None,
        )

    async def result(self, order: AgentOrder | None = None) -> AgentResult:
        return await asyncio.wait_for(
            self.bound.run(self.run, order or self.order()), GUARD_SECONDS
        )


async def bench(
    harness: Harness,
    *,
    config: Config | None = None,
    isolation: Isolation | None = None,
    policies: bool = False,
) -> Bench:
    if policies:
        await harness.ctx.plugin(columbina.fs)
        await harness.ctx.plugin(columbina.sandbox)
        await harness.ctx.plugin(columbina.approval)
        await harness.ctx.plugin(columbina.permissions)
    harness.sessions.declare(harness.ctx, *WORKFLOW_EVENTS)
    answers = StructuredAnswers()
    harness.tools.add(harness.ctx, answers.tool())
    chosen = config or Config(home=harness.cwd / "workflow-home")
    run = TrackingRun(harness)
    runner = WorkflowAgents(
        harness.ctx,
        agents=harness.agents,
        subagents=None,
        tools=harness.tools,
        isolation=isolation or Isolation(lambda cwd: None),
        structured=answers,
        config=chosen,
    )
    runner.install(harness.ctx, run.owner)
    saved: list[IsolationUsage] = []
    bound = runner.for_run(run.id, usage=EMPTY_ISOLATION, changed=saved.append, name=run.name)
    return Bench(harness, run, runner, answers, chosen, bound)


class NoArgs(BaseModel):
    pass


def add_tool(harness: Harness, name: str, *, hidden: bool = False) -> None:
    async def execute(args: NoArgs, run: ToolRun) -> str:
        return name

    harness.tools.add(
        harness.ctx,
        Tool(name=name, description=name, parameters=NoArgs, execute=execute, hidden=hidden),
    )


def shape() -> dict[str, JsonValue]:
    return {"type": "object", "properties": {"n": {"type": "integer"}}, "required": ["n"]}


async def test_real_loop_installs_identity_origins_and_policy_before_context(
    harness: Harness,
) -> None:
    made = await bench(harness, policies=True)
    made.run.parent = replace(made.run.parent, plan=True)
    inspected: list[str] = []

    async def inspect(agent: Agent) -> str:
        assert made.run.starts
        assert made.run.starts[0][1] == agent.id
        assert ORIGINS.get(agent.session) == made.run.parent.policy.origins
        assert harness.ctx.use(SANDBOX).mode(agent.session) == "read-only"
        assert harness.ctx.use(APPROVAL).policy(agent.session) == "ask"
        assert agent.session.parent == "parent"
        assert agent.session.delegation_depth == 1
        assert LANE.get() == "workflow"
        inspected.append(agent.id)
        return "origins ready"

    harness.agents.context.add(harness.ctx, "inspect-origins", ContextSource(inspect, 10, "append"))
    actual = Usage(input_tokens=9, output_tokens=2)
    made.run.spending["key-1"] = actual, (Money(currency="USD", amount=0.02),), ("unknown/m",)
    harness.model.add(Reply(text="answer", usage=Usage(input_tokens=900)))
    result = await made.result()
    assert result.outcome == "done"
    assert result.value == "answer"
    assert result.usage == actual
    assert result.money[0].amount == 0.02
    assert result.unpriced == ("unknown/m",)
    assert inspected == [result.session_id] == made.run.origin_removed
    child = made.run.children[0]
    assert child.session.closed
    assert child.id not in harness.agents.live
    assert ORIGINS.get(child.session) is None
    assert made.run.permits == 0
    assert made.run.releases == 1
    events = [
        event.data for event in child.session.events if isinstance(event.data, UserMessageEvent)
    ]
    assert any(
        event.source == "user" and event.message.content[0].text == made.order().prompt
        for event in events
    )
    frame = next(
        event.message.content[0].text
        for event in events
        if event.source == "context/workflow-agent"
    )
    assert FRAME in frame
    assert "> Review this.\n> Keep the tests." in frame
    assert "A call that needs a yes waits until the user answers it" in frame


async def test_initial_gate_creates_nothing_until_open(harness: Harness) -> None:
    made = await bench(harness)
    made.run.block("key-1")
    harness.model.add(Reply(text="ready"))
    task = asyncio.create_task(made.result())
    await asyncio.sleep(0)
    assert not made.run.starts
    assert not made.run.children
    assert not harness.model.requests
    made.run.unblock("key-1")
    assert (await task).value == "ready"


async def test_tools_narrow_patterns_case_and_hidden_tools(harness: Harness) -> None:
    for name in (
        "read",
        "write",
        "subagent",
        "workflow",
        "lsp",
        "computer",
        "video_cut",
        "photo_crop",
        "Photo_keep",
    ):
        add_tool(harness, name)
    add_tool(harness, "private", hidden=True)
    made = await bench(harness)
    harness.model.add(Reply(text="answer"))
    await made.result()
    spec = made.run.children[-1].spec
    assert spec.tools == frozenset({"read", "write", "Photo_keep"})
    assert spec.system_prompt == "Parent prompt"
    assert not spec.strangers
    assert spec.max_steps == made.run.limits.agent_steps
    assert spec.loop == "default"
    assert spec.tool_schemas is None
    made.run.parent = replace(made.run.parent, tools=frozenset({"read"}))
    harness.model.add(Reply(text="narrow"))
    await made.result(made.order(index=2))
    assert made.run.children[-1].spec.tools == frozenset({"read"})


@pytest.mark.parametrize("own", [False, True])
async def test_kind_narrows_steps_prompt_tools_and_model(
    harness: Harness, monkeypatch: pytest.MonkeyPatch, own: bool
) -> None:
    for name in ("read", "write", "computer"):
        add_tool(harness, name)
    await harness.ctx.plugin(columbina.subagents, {"home": harness.cwd / "kinds"})
    named = SubagentType(
        "reviewer",
        "review",
        "Kind prompt",
        ("read", "computer"),
        3,
        "kind-model",
        harness.cwd / "kinds" / "reviewer.md",
        Root(harness.cwd / "kinds", "kinds", own),
    )
    visited: list[Path] = []

    async def found(self: Subagents, cwd: Path) -> Found:
        visited.append(cwd)
        return Found({named.name: named})

    monkeypatch.setattr(Subagents, "found", found)
    made = await bench(harness)
    made.run.parent = replace(
        made.run.parent, call=made.run.parent.call.model_copy(update={"context_window": 10000})
    )
    harness.model.add(Reply(calls=(Call(name=STRUCTURED, arguments={"n": 4}),)))
    result = await made.result(replace(made.order(), agent_type="reviewer", schema=shape()))
    spec = made.run.children[0].spec
    assert result.value == {"n": 4}
    assert result.outcome == "done"
    assert spec.tools == frozenset({"read", STRUCTURED})
    assert spec.max_steps == 3
    assert spec.system_prompt == "Kind prompt\n\n" + STRUCTURED_NOTE
    assert spec.model.model == ("kind-model" if own else "script")
    assert spec.model.context_window == (None if own else 10000)
    assert visited == [harness.cwd]
    assert len(made.run.logs) == (0 if own else 1)
    framer = harness.ctx.use(SUBAGENTS).framers["workflows"]
    assert framer(made.run.children[0])


async def test_named_kind_requires_service_and_existing_name(harness: Harness) -> None:
    made = await bench(harness)
    with pytest.raises(RunError, match="unavailable"):
        await made.result(replace(made.order(), agent_type="missing"))
    assert not made.run.children
    await harness.ctx.plugin(columbina.subagents, {"home": harness.cwd / "empty-kinds"})
    made.runner.install(harness.ctx, made.run.owner)
    with pytest.raises(RunError, match="no agent kind"):
        await made.result(replace(made.order(), agent_type="missing"))


async def test_project_model_is_ignored_once_per_run_and_model(harness: Harness) -> None:
    made = await bench(harness)
    made.run.parent = replace(
        made.run.parent, call=made.run.parent.call.model_copy(update={"context_window": 10000})
    )
    for index in (1, 2):
        harness.model.add(Reply(text="answer"))
        await made.result(
            replace(made.order(index=index), model="expensive", may_choose_model=False)
        )
    assert made.run.logs == [
        "[Review] the model expensive named by a script of the project is not used: "
        "a project does not choose the model"
    ]
    assert all(child.spec.model.model == "script" for child in made.run.children)
    harness.model.add(Reply(text="chosen"))
    await made.result(replace(made.order(index=3), model="chosen"))
    assert made.run.children[-1].spec.model.model == "chosen"
    assert made.run.children[-1].spec.model.context_window is None


class DeepSeekScripted(Scripted):
    reasoning_style = "deepseek"


class AnthropicScripted(Scripted):
    reasoning_style = "anthropic"


class OpenAIScripted(Scripted):
    reasoning_style = "openai"


@pytest.mark.parametrize(
    ("effort", "mapped"),
    [
        ("off", "off"),
        ("low", "low"),
        ("medium", "high"),
        ("high", "high"),
        ("xhigh", "max"),
        ("max", "max"),
    ],
)
async def test_effort_mapping_for_deepseek(harness: Harness, effort: Effort, mapped: str) -> None:
    model = DeepSeekScripted([Reply(text="answer")])
    harness.ctx.use(LLM).adapters.add(harness.ctx, "reasoning", model)
    made = await bench(harness)
    made.run.parent = replace(made.run.parent, call=CallConfig(provider="reasoning", model="m"))
    order = replace(made.order(), effort=effort)
    assert (await made.result(order)).outcome == "done"
    assert made.run.children[0].spec.model.reasoning == mapped
    assert not made.run.logs


@pytest.mark.parametrize("adapter", [AnthropicScripted, OpenAIScripted, Scripted])
async def test_effort_off_is_service_specific(harness: Harness, adapter: type[Scripted]) -> None:
    model = adapter([Reply(text="one"), Reply(text="two")])
    harness.ctx.use(LLM).adapters.add(harness.ctx, "reasoning", model)
    made = await bench(harness)
    made.run.parent = replace(
        made.run.parent, call=CallConfig(provider="reasoning", model="m", reasoning="high")
    )
    for index in (1, 2):
        await made.result(replace(made.order(index=index), effort="off"))
    expected = "low" if adapter is AnthropicScripted else "high"
    assert all(child.spec.model.reasoning == expected for child in made.run.children)
    assert made.run.logs == (
        []
        if adapter is AnthropicScripted
        else [
            "[Review] effort=off is not applied: the service reasoning is not asked per call "
            "how much to reason"
        ]
    )


@pytest.mark.parametrize("replies", [0, 1, 2, 3])
async def test_structured_answer_reminded_at_most_twice_and_forgotten(
    harness: Harness, replies: int
) -> None:
    made = await bench(harness)
    harness.model.add(*(Reply(text="not structured") for _ in range(min(replies, 3))))
    if replies < 3:
        harness.model.add(Reply(calls=(Call(name=STRUCTURED, arguments={"n": 7}),)))
    result = await made.result(replace(made.order(), schema=shape()))
    assert result.outcome == ("failed" if replies == 3 else "done")
    assert result.value == (None if replies == 3 else {"n": 7})
    if replies == 3:
        assert result.reason is not None
        assert "it ended without calling structured_output" in result.reason
    child = made.run.children[0]
    reminders = [
        event.data
        for event in child.session.events
        if isinstance(event.data, UserMessageEvent) and event.data.source == "workflow"
    ]
    assert len(reminders) == min(replies, 2)
    assert all(event.message.content[0].text == REMIND for event in reminders)
    assert made.answers.schema_of(child.id) is None
    assert made.answers.answer(child.id) == (
        False,
        None,
    )
    assert child.spec.tool_schemas == {STRUCTURED: shape()}
    assert child.spec.system_prompt == "Parent prompt"


async def test_wrong_shape_can_be_corrected_in_real_loop(harness: Harness) -> None:
    made = await bench(harness)
    harness.model.add(
        Reply(calls=(Call(name=STRUCTURED, arguments={"n": "wrong"}),)),
        Reply(calls=(Call(name=STRUCTURED, arguments={"n": 3}),)),
    )
    result = await made.result(replace(made.order(), schema=shape()))
    assert result.outcome == "done"
    assert result.value == {"n": 3}
    assert result.steps == 2
    assert made.run.releases == 2


@pytest.mark.parametrize(
    ("reply", "reason"),
    [
        # An empty reply is the provider's failure (EMPTY_RESPONSE); a reply of
        # nothing but blanks is a turn that ended with no answer.
        (Reply(text="  "), "it ended its turn without an answer"),
        (
            Reply(text="partial", failure=LlmFailure(code="BROKEN", message="provider failed")),
            "provider failed",
        ),
    ],
)
async def test_incomplete_output_never_becomes_a_value(
    harness: Harness, reply: Reply, reason: str
) -> None:
    made = await bench(harness)
    harness.model.add(reply)
    result = await made.result()
    assert result.outcome == "failed"
    assert result.value is None
    assert result.reason is not None
    assert reason in result.reason
    if reply.text.strip():
        assert reply.text in result.reason
    assert made.run.permits == 0
    assert made.run.releases == 1


async def test_step_budget_result_and_no_extra_request(harness: Harness) -> None:
    await harness.ctx.plugin(columbina.guard.budget)
    add_tool(harness, "noop")
    made = await bench(harness)
    made.run.limits = replace(made.run.limits, agent_steps=1)
    harness.model.add(Reply(calls=(Call(name="noop"),)), Reply(text="unreachable"))
    result = await made.result()
    assert result.outcome == "failed"
    assert result.value is None
    assert result.reason == "it took its 1 steps, the most an agent of this run may"
    assert len(harness.model.requests) == 1


async def test_time_budget_stops_live_stream_and_releases_permit(harness: Harness) -> None:
    made = await bench(harness)
    made.run.limits = replace(made.run.limits, agent_seconds=WORK_SECONDS)
    harness.model.add(Reply(text="partial", hold=True))
    task = asyncio.create_task(made.result())
    await asyncio.wait_for(harness.model.held(), GUARD_SECONDS)
    result = await task
    assert result.outcome == "failed"
    assert result.value is None
    assert result.reason is not None
    assert "it worked for 1 s" in result.reason
    assert "partial" in result.reason
    assert made.run.permits == 0
    assert made.run.children[0].session.closed


async def test_cancelled_stream_returns_final_identity_usage_and_forgets_shape(
    harness: Harness,
) -> None:
    made = await bench(harness)
    harness.model.add(Reply(text="unfinished", hold=True))
    task = asyncio.create_task(made.runner.run(made.run, replace(made.order(), schema=shape())))
    await asyncio.wait_for(harness.model.held(), 5)
    assert made.run.permits == 1
    made.run.spending["key-1"] = Usage(output_tokens=5), (), ("scripted/script",)
    task.cancel()
    result = await asyncio.wait_for(task, 5)
    child = made.run.children[0]
    assert result.outcome == "stopped"
    assert result.value is None
    assert result.session_id == child.id
    assert result.usage.output_tokens == 5
    assert result.cwd == str(harness.cwd)
    assert child.session.closed
    assert made.run.permits == 0
    assert made.run.releases == 1
    assert made.answers.schema_of(child.id) is None
    assert ORIGINS.get(child.session) is None


async def test_second_cancellation_keeps_waiting_for_complete_cleanup(harness: Harness) -> None:
    made = await bench(harness)
    harness.model.add(Reply(text="partial", hold=True))
    task = asyncio.create_task(made.runner.run(made.run, made.order()))
    await asyncio.wait_for(harness.model.held(), 5)
    child = made.run.children[0]
    with lingering(child) as held:
        task.cancel()
        await asyncio.wait_for(held.reached.wait(), 5)
        task.cancel()
        await asyncio.sleep(0)
        assert not task.done()
    result = await asyncio.wait_for(task, 5)
    assert result.outcome == "stopped"
    assert result.session_id == child.id
    assert child.session.closed
    assert made.run.permits == 0


async def test_resumes_actual_session_with_workflow_input_and_delta_usage(harness: Harness) -> None:
    made = await bench(harness)
    first = await harness.agent(Reply(text="old answer"), session_id="earlier")
    first.followup("old task")
    await idle(first)
    await first.close()
    harness.model.add(Reply(text="new answer", usage=Usage(output_tokens=100)))
    made.run.spending["key-1"] = Usage(output_tokens=2), (), ()
    result = await made.result(
        replace(made.order(), resumption=Resumption("earlier", str(harness.cwd), None))
    )
    assert result.session_id == "earlier"
    assert result.value == "new answer"
    assert result.usage.output_tokens == 2
    sources = [
        event.data
        for event in made.run.children[0].session.events
        if isinstance(event.data, UserMessageEvent)
    ]
    assert any(
        event.source == "workflow" and event.message.content[0].text == GO_ON for event in sources
    )
    assert not made.run.logs


@pytest.mark.parametrize("missing", ["session", "cwd", "corrupt"])
async def test_unreadable_resume_starts_fresh_with_original_prompt(
    harness: Harness, missing: str
) -> None:
    made = await bench(harness)
    if missing == "corrupt":
        # A session is put on the disk with its first event.
        previous = await harness.agent(Reply(text="old answer"), session_id="earlier")
        previous.followup("old task")
        await idle(previous)
        await previous.close()
        directory = harness.sessions.directory(harness.cwd, "earlier")
        (directory / "session.v1.jsonl").write_text("broken\n", encoding="utf-8")
    cwd = harness.cwd / "missing" if missing == "cwd" else harness.cwd
    harness.model.add(Reply(text="fresh"))
    result = await made.result(
        replace(made.order(), resumption=Resumption("earlier", str(cwd), None))
    )
    assert result.value == "fresh"
    assert result.session_id != "earlier"
    assert len(made.run.logs) == 1
    assert "starts again: its earlier session cannot be taken up" in made.run.logs[0]
    assert any(
        isinstance(event.data, UserMessageEvent)
        and event.data.source == "user"
        and event.data.message.content[0].text == made.order().prompt
        for event in made.run.children[0].session.events
    )


@pytest.mark.parametrize("live", [False, True])
async def test_busy_or_locked_session_never_creates_another_writer(
    harness: Harness, live: bool
) -> None:
    made = await bench(harness)
    if live:
        other = await harness.agent(session_id="occupied")
        session = other.session
    else:
        session = harness.sessions.create(harness.ctx, harness.cwd, session_id="occupied")
        # Its file and its lock are taken with its first event.
        session.append(TurnStartEvent(turn=1))
    result = await made.result(
        replace(made.order(), resumption=Resumption(session.id, str(harness.cwd), None))
    )
    # Only this agent fails: its run goes on with the others.
    assert result.outcome == "failed"
    assert result.reason is not None
    assert ("busy" if live else "locked") in result.reason
    assert not made.run.children
    assert not harness.model.requests
    assert not session.closed


@pytest.mark.parametrize("problem", ["read path", "working directory", "loop"])
async def test_a_setup_problem_of_one_agent_fails_that_agent_alone(
    harness: Harness, problem: str
) -> None:
    made = await bench(harness)
    order = made.order()
    if problem == "read path":
        order = replace(order, read=(str(harness.cwd / "missing.txt"),))
    elif problem == "working directory":
        order = replace(order, cwd=str(harness.cwd / "missing"))
    else:
        made.run.parent = replace(made.run.parent, loop="missing-loop")
        order = replace(order, resumption=Resumption("earlier", str(harness.cwd), None))
    result = await made.result(order)
    assert result.outcome == "failed"
    assert result.value is None
    expected = {
        "read path": "the read path",
        "working directory": "the working directory",
        "loop": "its earlier session cannot start",
    }[problem]
    assert expected in (result.reason or "")
    assert "[Review]" in (result.reason or "")
    assert not harness.model.requests
    assert all(child.session.closed for child in made.run.children)
    assert made.run.permits == 0


async def test_read_roots_recheck_parent_lease_for_each_descendant(harness: Harness) -> None:
    made = await bench(harness, policies=True)
    source = harness.cwd / "source"
    source.mkdir()
    (source / "ok.txt").write_text("ok", encoding="utf-8")
    (source / "secret.txt").write_text("secret", encoding="utf-8")
    child_cwd = harness.cwd / "child"
    child_cwd.mkdir()
    made.run.parent = replace(
        made.run.parent,
        policy=replace(
            made.run.parent.policy, rules=RuleSet(deny=(Rule("read", "source/secret.txt"),))
        ),
    )
    harness.model.add(Reply(text="ready", hold=True))
    task = asyncio.create_task(
        made.runner.run(made.run, replace(made.order(), cwd=str(child_cwd), read=(str(source),)))
    )
    await asyncio.wait_for(harness.model.held(), 5)
    child = made.run.children[0]
    fs = harness.ctx.use(FS)
    allowed = Access(
        child.session, child_cwd, locate(child_cwd, str(source / "ok.txt")), "read", "read"
    )
    denied = replace(allowed, where=locate(child_cwd, str(source / "secret.txt")))
    assert fs.judge(allowed) is None
    refusal = fs.judge(denied)
    assert refusal is not None
    assert "Review" in refusal.reason
    assert "secret.txt" in refusal.reason
    assert fs.judge(replace(allowed, kind="write")) is not None
    harness.model.release()
    await task
    assert fs.grants["workflow-agent-reads"](allowed) is False


async def test_read_root_denied_before_first_request(harness: Harness) -> None:
    made = await bench(harness)
    secret = harness.cwd / "secret"
    secret.write_text("private", encoding="utf-8")
    made.run.parent = replace(
        made.run.parent,
        policy=replace(made.run.parent.policy, rules=RuleSet(deny=(Rule("read", "secret"),))),
    )
    with pytest.raises(ToolFailure, match=r"Review.*secret") as caught:
        await made.result(replace(made.order(), read=(str(secret),)))
    assert caught.value.code == "WORKFLOW_READ_DENIED"
    assert not harness.model.requests
    assert made.run.children[0].session.closed
    assert ORIGINS.get(made.run.children[0].session) is None


class CheckoutIsolation(Isolation):
    """A temporary checkout seam; production runner and agent lifetime stay real."""

    def __init__(self, root: Path) -> None:
        super().__init__(lambda cwd: "git")
        self.root = root
        self.managers: list[CheckoutIsolation] = []
        self.saved = IsolationUsage()
        self.save: Callable[[IsolationUsage], None] = lambda usage: None
        self.finished_names: list[str] = []
        self.close_seen: Callable[[], bool] = lambda: True
        self.keep = False
        self.failure: str | None = None

    def for_run(
        self,
        run_id: str,
        config: Config,
        *,
        usage: IsolationUsage = EMPTY_ISOLATION,
        changed: Callable[[IsolationUsage], None],
    ) -> Isolation:
        child = CheckoutIsolation(self.root)
        child.saved, child.save, child.keep = usage, changed, self.keep
        child.close_seen, child.failure = self.close_seen, self.failure
        self.managers.append(child)
        return child

    @property
    def usage(self) -> IsolationUsage:
        return self.saved

    def reserve(self) -> int:
        self.saved = replace(self.saved, calls=self.saved.calls + 1)
        self.save(self.saved)
        return self.saved.calls

    async def made(self, top: Path, name: str, base: str) -> WorktreeNote:
        path = self.root / name
        path.mkdir(parents=True)
        note = WorktreeNote(name, "worktree/" + name, str(path), base, None, False)
        self.saved = replace(self.saved, kept=(*self.saved.kept, note))
        self.save(self.saved)
        if self.failure == "cancel-create":
            raise asyncio.CancelledError
        return note

    def cwd_in(self, note: WorktreeNote, top: Path, cwd: Path) -> Path:
        mapped = Path(note.path) / cwd.relative_to(top)
        mapped.mkdir(parents=True, exist_ok=True)
        return mapped

    async def finished(self, note: WorktreeNote, *, message: str) -> WorktreeNote:
        assert self.close_seen()
        assert message.startswith("Review: the work of the workflow ")
        self.finished_names.append(note.name)
        if self.failure == "finish":
            raise IsolationError("commit failed", note=replace(note, kept=True))
        ended = replace(note, head="new-head" if self.keep else None, kept=self.keep)
        if not self.keep:
            Path(note.path).rmdir()
        self.saved = replace(
            self.saved,
            kept=tuple(item for item in self.saved.kept if item.name != note.name)
            + ((ended,) if self.keep else ()),
        )
        self.save(self.saved)
        return ended


async def test_per_run_isolation_restores_counter_and_finishes_after_close(
    harness: Harness,
) -> None:
    isolation = CheckoutIsolation(harness.cwd.parent / "checkouts")
    made = await bench(harness, isolation=isolation)
    isolation.close_seen = lambda: all(child.session.closed for child in made.run.children)
    saved: list[IsolationUsage] = []
    bound = made.runner.for_run(
        made.run.id, usage=IsolationUsage(calls=4, copied_bytes=20), changed=saved.append
    )
    harness.model.add(Reply(text="normal"), Reply(text="isolated"))
    await bound.run(made.run, made.order(index=99))
    result = await bound.run(made.run, replace(made.order(index=100), isolation="worktree"))
    assert result.outcome == "done"
    assert result.worktree is not None
    assert result.worktree.name == "12345678-005"
    assert not result.worktree.kept
    assert not Path(result.worktree.path).exists()
    assert saved[-1] == IsolationUsage(calls=5, copied_bytes=20)
    assert isolation.managers[-1].finished_names == ["12345678-005"]
    assert made.run.children[-1].spec.cwd == Path(result.worktree.path)


@pytest.mark.parametrize("failure", ["cancel-create", "finish"])
async def test_worktree_creation_cancel_and_cleanup_failure_keep_final_identity(
    harness: Harness, failure: str
) -> None:
    isolation = CheckoutIsolation(harness.cwd.parent / "checkouts")
    isolation.failure = failure
    made = await bench(harness, isolation=isolation)
    harness.model.add(Reply(text="answer"))
    result = await made.result(replace(made.order(), isolation="worktree"))
    assert result.worktree is not None
    if failure == "cancel-create":
        assert result.outcome == "stopped"
        assert result.session_id is None
        assert not Path(result.worktree.path).exists()
    else:
        assert result.outcome == "failed"
        assert result.worktree.kept
        assert result.value is None
        assert result.reason is not None
        assert "commit failed" in result.reason
        assert made.run.children[0].session.closed


async def test_original_rules_shared_even_when_child_checkout_has_different_policy(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    isolation = CheckoutIsolation(harness.cwd.parent / "checkouts")
    made = await bench(harness, isolation=isolation, policies=True)
    shared: list[tuple[str, Path, ProjectOrigins | None]] = []
    original = Permissions.share

    async def share(self: Permissions, child: Session, cwd: Path) -> RuleSet | None:
        shared.append((child.id, cwd, ORIGINS.get(child)))
        return await original(self, child, cwd)

    monkeypatch.setattr(Permissions, "share", share)
    harness.model.add(Reply(text="answer"))
    result = await made.result(replace(made.order(), isolation="worktree"))
    assert shared[0][0] == result.session_id
    assert shared[0][1] == harness.cwd
    origins = shared[0][2]
    assert origins is not None
    assert origins.parent_cwd == harness.cwd
    assert result.worktree is not None
    assert origins.mapped_cwd == Path(result.worktree.path)


async def test_unbound_isolation_refuses_before_creating_a_child(harness: Harness) -> None:
    made = await bench(harness)
    with pytest.raises(RunError, match="for_run"):
        await made.runner.run(made.run, replace(made.order(), isolation="worktree"))
    assert not made.run.children
    assert not harness.model.requests


async def test_retained_checkout_with_deleted_subdirectory_is_left_untouched(
    harness: Harness,
) -> None:
    isolation = CheckoutIsolation(harness.cwd.parent / "checkouts")
    made = await bench(harness, isolation=isolation)
    path = isolation.root / "earlier-001"
    path.mkdir(parents=True)
    content = path / "valuable.txt"
    content.write_text("previous work", encoding="utf-8")
    missing = path / "deleted"
    note = WorktreeNote(
        path.name, "columbina/" + path.name, str(path), "old-base", "old-head", True
    )
    saved: list[IsolationUsage] = []
    bound = made.runner.for_run(
        made.run.id, usage=IsolationUsage(calls=4, kept=(note,)), changed=saved.append
    )
    result = await bound.run(
        made.run, replace(made.order(), resumption=Resumption("earlier", str(missing), note))
    )
    assert result.outcome == "failed"
    assert result.worktree == note
    assert result.reason is not None
    assert "restore the missing working directory" in result.reason
    assert content.read_text(encoding="utf-8") == "previous work"
    assert not missing.exists()
    assert not saved
    assert not isolation.managers[-1].finished_names
    assert not made.run.children
    assert not harness.model.requests


async def test_missing_retained_checkout_starts_fresh_without_erasing_old_reservation(
    harness: Harness,
) -> None:
    isolation = CheckoutIsolation(harness.cwd.parent / "checkouts")
    made = await bench(harness, isolation=isolation)
    path = isolation.root / "earlier-001"
    note = WorktreeNote(
        path.name, "columbina/" + path.name, str(path), "old-base", "old-head", True
    )
    saved: list[IsolationUsage] = []
    bound = made.runner.for_run(
        made.run.id,
        usage=IsolationUsage(calls=4, copied_bytes=30, kept=(note,)),
        changed=saved.append,
    )
    harness.model.add(Reply(text="fresh"))
    result = await bound.run(
        made.run, replace(made.order(), resumption=Resumption("earlier", str(path), note))
    )
    assert result.value == "fresh"
    assert result.session_id != "earlier"
    assert result.worktree is not None
    assert result.worktree.name == "12345678-005"
    assert result.worktree.base == made.run.parent.base
    assert saved[-1] == IsolationUsage(calls=5, copied_bytes=30, kept=(note,))
    assert not path.exists()
    assert len(made.run.logs) == 1
    assert "earlier files cannot be recovered" in made.run.logs[0]
    assert isolation.managers[-1].finished_names == ["12345678-005"]


async def test_locked_retained_checkout_never_runs_cleanup(harness: Harness) -> None:
    isolation = CheckoutIsolation(harness.cwd.parent / "checkouts")
    made = await bench(harness, isolation=isolation)
    path = isolation.root / "earlier-001"
    path.mkdir(parents=True)
    note = WorktreeNote(
        path.name, "columbina/" + path.name, str(path), "old-base", "old-head", True
    )
    session = harness.sessions.create(harness.ctx, path, session_id="locked")
    # Its file and its lock are taken with its first event.
    session.append(TurnStartEvent(turn=1))
    saved: list[IsolationUsage] = []
    bound = made.runner.for_run(
        made.run.id, usage=IsolationUsage(calls=1, kept=(note,)), changed=saved.append
    )
    result = await bound.run(
        made.run, replace(made.order(), resumption=Resumption(session.id, str(path), note))
    )
    assert result.outcome == "failed"
    assert "locked" in (result.reason or "")
    assert result.worktree == note
    assert path.is_dir()
    assert not session.closed
    assert not saved
    assert not isolation.managers[-1].finished_names
    assert not made.run.children


async def test_real_read_tool_uses_closed_parents_captured_lease(harness: Harness) -> None:
    made = await bench(harness, policies=True)
    parent = await harness.agent(session_id="parent")
    await parent.close()
    source = harness.cwd / "source"
    source.mkdir()
    (source / "ok.txt").write_text("visible", encoding="utf-8")
    (source / "secret.txt").write_text("secret contents", encoding="utf-8")
    child_cwd = harness.cwd / "child"
    child_cwd.mkdir()
    made.run.parent = replace(
        made.run.parent,
        policy=replace(
            made.run.parent.policy, rules=RuleSet(deny=(Rule("read", "source/secret.txt"),))
        ),
    )
    harness.tools.add(harness.ctx, read_tool(harness.ctx.use(FS)))
    harness.model.add(
        Reply(
            calls=(
                Call(name="read", arguments={"path": str(source / "ok.txt")}),
                Call(name="read", arguments={"path": str(source / "secret.txt")}),
            )
        ),
        Reply(text="done"),
    )
    result = await made.result(replace(made.order(), cwd=str(child_cwd), read=(str(source),)))
    assert result.outcome == "done"
    events = [
        event.data
        for event in made.run.children[0].session.events
        if isinstance(event.data, ToolResultEvent)
    ]
    assert len(events) == 2
    assert events[0].error is None
    assert "visible" in str(events[0].message)
    assert events[1].error is not None
    assert "secret contents" not in str(events[1].message)
    assert "secret.txt" in events[1].error.reason
    assert parent.session.closed


async def test_read_grant_relocates_a_retargeted_link_at_access_time(harness: Harness) -> None:
    made = await bench(harness, policies=True)
    source = harness.cwd / "source"
    source.mkdir()
    secret = harness.cwd / "secret"
    secret.mkdir()
    (source / "file.txt").write_text("allowed", encoding="utf-8")
    (secret / "file.txt").write_text("secret", encoding="utf-8")
    link = harness.cwd / "linked"
    link_directory(link, source)
    child_cwd = harness.cwd / "child"
    child_cwd.mkdir()
    harness.model.add(Reply(text="waiting", hold=True))
    task = asyncio.create_task(
        made.bound.run(made.run, replace(made.order(), cwd=str(child_cwd), read=(str(link),)))
    )
    await asyncio.wait_for(harness.model.held(), GUARD_SECONDS)
    child = made.run.children[0]
    access = Access(
        child.session, child_cwd, locate(child_cwd, str(link / "file.txt")), "read", "read"
    )
    fs = harness.ctx.use(FS)
    assert fs.grants["workflow-agent-reads"](access)
    # Removing the link itself does not recurse into either target.
    unlink_directory(link)
    link_directory(link, secret)
    assert not fs.grants["workflow-agent-reads"](access)
    assert fs.judge(access) is not None
    assert (source / "file.txt").read_text(encoding="utf-8") == "allowed"
    assert (secret / "file.txt").read_text(encoding="utf-8") == "secret"
    harness.model.release()
    await asyncio.wait_for(task, GUARD_SECONDS)


async def test_isolated_names_are_reserved_in_issue_order_before_gate_waits(
    harness: Harness,
) -> None:
    isolation = CheckoutIsolation(harness.cwd.parent / "checkouts")
    made = await bench(harness, isolation=isolation)
    saved: list[IsolationUsage] = []
    bound = made.runner.for_run(made.run.id, usage=EMPTY_ISOLATION, changed=saved.append)
    made.run.block("key-1")
    harness.model.add(
        Reply(text="first done", when="first"), Reply(text="second done", when="second")
    )
    first = asyncio.create_task(
        bound.run(made.run, replace(made.order(), prompt="first", isolation="worktree"))
    )
    await asyncio.sleep(0)
    assert saved[-1].calls == 1
    second = await asyncio.wait_for(
        bound.run(made.run, replace(made.order(index=2), prompt="second", isolation="worktree")),
        GUARD_SECONDS,
    )
    assert second.worktree is not None
    assert second.worktree.name == "12345678-002"
    assert saved[-1].calls == 2
    made.run.unblock("key-1")
    result = await asyncio.wait_for(first, GUARD_SECONDS)
    assert result.worktree is not None
    assert result.worktree.name == "12345678-001"
    assert saved[-1].calls == 2
    assert isolation.managers[-1].finished_names == ["12345678-002", "12345678-001"]


async def test_an_isolated_agent_beyond_the_runs_allowance_fails_before_it_starts(
    harness: Harness,
) -> None:
    made = await bench(harness)
    saved: list[IsolationUsage] = []
    bound = made.runner.for_run(
        made.run.id,
        usage=IsolationUsage(calls=made.config.isolated_calls),
        changed=saved.append,
    )
    made.run.spending["key-1"] = Usage(output_tokens=4), (), ()
    result = await asyncio.wait_for(
        bound.run(made.run, replace(made.order(), isolation="worktree")), GUARD_SECONDS
    )
    assert result.outcome == "failed"
    assert result.value is None
    assert f"reached {made.config.isolated_calls} isolated calls" in (result.reason or "")
    assert result.usage.output_tokens == 4
    assert result.session_id is None
    assert not saved
    assert not made.run.children
    assert not harness.model.requests


async def test_a_relative_working_directory_is_found_below_the_parents(harness: Harness) -> None:
    made = await bench(harness)
    (harness.cwd / "sub").mkdir()
    harness.model.add(Reply(text="below"))
    result = await made.result(replace(made.order(), cwd="sub"))
    assert result.value == "below"
    assert result.cwd == str((harness.cwd / "sub").resolve())
    assert made.run.children[0].spec.cwd == (harness.cwd / "sub").resolve()


@pytest.mark.parametrize("resumed", [False, True])
async def test_an_isolated_agent_needs_the_parents_repository_and_base(
    harness: Harness, resumed: bool
) -> None:
    made = await bench(harness)
    kept = harness.cwd.parent / "checkouts" / "earlier-001"
    kept.mkdir(parents=True)
    note = WorktreeNote(kept.name, "columbina/" + kept.name, str(kept), "base", "head", True)
    if resumed:
        made.run.parent = replace(made.run.parent, top=None)
        order = replace(made.order(), resumption=Resumption("earlier", str(kept), note))
    else:
        made.run.parent = replace(made.run.parent, base=None)
        order = replace(made.order(), isolation="worktree")
    result = await made.result(order)
    assert result.outcome == "failed"
    assert result.value is None
    expected = (
        "The earlier worktree has no parent repository."
        if resumed
        else "An isolated agent needs a Git repository and a recorded base."
    )
    assert result.reason == expected
    # A retained checkout stays as it was for a later resume.
    assert result.worktree == (note if resumed else None)
    assert kept.is_dir()
    assert not made.run.children
    assert not harness.model.requests


@pytest.mark.parametrize("message", ["the origins could not be installed", ""])
async def test_an_unexpected_setup_fault_fails_that_agent_by_its_message_or_kind(
    harness: Harness, monkeypatch: pytest.MonkeyPatch, message: str
) -> None:
    made = await bench(harness)

    async def install_origins(child: Session) -> Callable[[], None]:
        raise RuntimeError(message)

    monkeypatch.setattr(made.run, "install_origins", install_origins)
    harness.model.add(Reply(text="unreachable"))
    result = await made.result()
    assert result.outcome == "failed"
    assert result.value is None
    assert result.reason == (message or "RuntimeError")
    assert not harness.model.requests
    assert made.run.permits == 0


@pytest.mark.parametrize(
    ("part", "said"),
    [
        ("when_idle", "waiting for the agent to stop"),
        ("close", "closing the agent"),
        ("release", "releasing the request reservation"),
    ],
)
async def test_a_failing_cleanup_step_fails_the_agent_and_the_rest_of_cleanup_goes_on(
    harness: Harness, monkeypatch: pytest.MonkeyPatch, part: str, said: str
) -> None:
    made = await bench(harness)
    install = made.run.install_origins

    async def install_origins(child: Session) -> Callable[[], None]:
        agent = harness.agents.live[child.id]
        if part == "when_idle":
            when_idle = agent.when_idle
            calls = 0

            async def broken_idle() -> None:
                nonlocal calls
                calls += 1
                await when_idle()
                # The first wait belongs to the turn; the second one to the cleanup.
                if calls == 2:
                    raise RuntimeError("broken")

            monkeypatch.setattr(agent, "when_idle", broken_idle)
        elif part == "close":
            close = agent.close

            async def broken_close() -> None:
                await close()
                raise RuntimeError("broken")

            monkeypatch.setattr(agent, "close", broken_close)
        return await install(child)

    monkeypatch.setattr(made.run, "install_origins", install_origins)
    if part == "release":

        async def request_permit(key: str) -> SpendPermit:
            made.run.permits += 1

            async def release() -> None:
                made.run.permits -= 1
                raise RuntimeError("broken")

            return SpendPermit(release)

        monkeypatch.setattr(made.run, "request_permit", request_permit)
    harness.model.add(Reply(text="answer"))
    result = await made.result()
    assert result.outcome == "failed"
    assert result.value is None
    assert f"{said}: broken" in (result.reason or "")
    child = made.run.children[0]
    assert child.session.closed
    assert ORIGINS.get(child.session) is None
    assert made.run.permits == 0


class Cancels(list[str]):
    """Origins whose removal, in the agent's cleanup, cancels whoever waits for the agent."""

    def __init__(self) -> None:
        super().__init__()
        self.waiter: asyncio.Task[AgentResult] | None = None

    def append(self, item: str) -> None:
        super().append(item)
        if self.waiter is not None:
            self.waiter.cancel()


async def test_a_cancellation_during_cleanup_lets_the_cleanup_finish(harness: Harness) -> None:
    made = await bench(harness)
    removed = Cancels()
    made.run.origin_removed = removed
    harness.model.add(Reply(text="answer"))
    task = asyncio.create_task(made.bound.run(made.run, made.order()))
    removed.waiter = task
    result = await asyncio.wait_for(task, GUARD_SECONDS)
    assert result.outcome == "stopped"
    assert result.value is None
    assert result.reason == "the agent was cancelled"
    child = made.run.children[0]
    assert result.session_id == child.id
    assert child.session.closed
    assert made.run.permits == 0
    assert removed == [child.id]


async def test_a_cancellation_after_the_agent_finished_returns_its_result(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = await bench(harness)
    spent_of = made.run.spent_of
    waiter: list[asyncio.Task[AgentResult]] = []
    calls = 0

    def spent(key: str) -> tuple[Usage, tuple[Money, ...], tuple[str, ...]]:
        nonlocal calls
        calls += 1
        # The second reading is the last thing the agent does before it returns.
        if calls == 2:
            waiter[0].cancel()
        return spent_of(key)

    monkeypatch.setattr(made.run, "spent_of", spent)
    harness.model.add(Reply(text="answer"))
    waiter.append(asyncio.create_task(made.bound.run(made.run, made.order())))
    result = await asyncio.wait_for(waiter[0], GUARD_SECONDS)
    assert calls == 2
    assert result.outcome == "done"
    assert result.value == "answer"


async def test_unisolated_calls_of_one_run_go_one_after_another_through_one_binding(
    harness: Harness,
) -> None:
    made = await bench(harness)
    harness.model.add(Reply(text="first"), Reply(text="second"))
    first = await asyncio.wait_for(made.runner.run(made.run, made.order()), GUARD_SECONDS)
    second = await asyncio.wait_for(made.runner.run(made.run, made.order(index=2)), GUARD_SECONDS)
    assert (first.value, second.value) == ("first", "second")
    assert first.session_id != second.session_id


async def test_a_finished_agent_taken_up_again_is_framed_without_what_its_run_gave_it(
    harness: Harness,
) -> None:
    made = await bench(harness)
    notes = harness.cwd / "notes.txt"
    notes.write_text("notes", encoding="utf-8")
    harness.model.add(Reply(text="answer"))
    result = await made.result(replace(made.order(), read=(str(notes),)))
    assert result.session_id is not None
    again = await harness.agents.resume(harness.ctx, harness.spec(), result.session_id)
    harness.model.add(Reply(text="more"))
    again.followup("Tell me more.")
    await idle(again)
    frames = [
        event.data.message.content[0].text
        for event in again.session.events
        if isinstance(event.data, UserMessageEvent)
        and event.data.source == "context/workflow-agent"
    ]
    assert "may be read" in frames[0]
    # The run still owns the session, but it no longer gives this agent its reads.
    assert FRAME in frames[-1]
    assert "may be read" not in frames[-1]
    await again.close()

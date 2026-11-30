"""Tools prepared before policy checks, and explicitly named hidden tools."""

import asyncio
from dataclasses import replace
from typing import cast

import pytest
from pydantic import BaseModel, JsonValue, PrivateAttr

from columbina.kernel import Context, Next
from columbina.llm import ToolCallBlock
from columbina.tools import (
    PRE_EXECUTE,
    RESULT,
    Decision,
    Deny,
    Invocation,
    Tool,
    ToolFailure,
    ToolOutcome,
    ToolRun,
    Tools,
)


class Args(BaseModel):
    text: str = "written"
    _snapshot: str = PrivateAttr(default="")

    @property
    def snapshot(self) -> str:
        return self._snapshot

    def freeze(self, text: str) -> None:
        self._snapshot = text


async def echo(args: Args, run: ToolRun) -> str:
    return args.snapshot or args.text


def call(name: str = "prepared") -> ToolCallBlock:
    return ToolCallBlock(call_id="call-1", name=name, arguments="{}")


def test_hidden_tools_need_an_explicit_name(ctx: Context, tools: Tools, run: ToolRun) -> None:
    plain = Tool("plain", "Plain", Args, echo)
    hidden = Tool("hidden", "Hidden", Args, echo, hidden=True)
    tools.add(ctx, plain, hidden)
    assert tools.visible() == frozenset({"plain"})
    assert [schema.name for schema in tools.schemas()] == ["plain"]
    assert [schema.name for schema in tools.schemas(frozenset({"hidden"}))] == ["hidden"]
    assert tools.schemas(frozenset()) == ()
    refused = tools.begin(ctx, call("hidden"), run).outcome
    assert refused is not None
    assert refused.error is not None
    assert refused.error.code == "UNKNOWN_TOOL"
    assert "hidden" not in refused.text.split("The tools are:")[-1]
    assert tools.begin(ctx, call("hidden"), run, frozenset({"hidden"})).outcome is None


def test_schema_overrides_are_deep_copies(ctx: Context, tools: Tools) -> None:
    tool = Tool("plain", "Plain", Args, echo)
    tools.add(ctx, tool)
    own: dict[str, dict[str, JsonValue]] = {"plain": {"type": "object", "required": ["x"]}}
    schema = tools.schemas(own=own)[0]
    own["plain"]["required"] = ["y"]
    assert schema.parameters == {"type": "object", "required": ["x"]}
    schema.parameters["required"] = ["z"]
    assert tools.schemas()[0] == tool.schema
    assert tools.schemas(frozenset(), own) == ()


async def test_preparation_precedes_hooks_and_guards_once(
    ctx: Context, tools: Tools, run: ToolRun
) -> None:
    seen: list[str] = []

    async def prepare(args: Args, run: ToolRun) -> str:
        seen.append("prepare")
        args.freeze("frozen")
        return "prepared target"

    async def hook(invocation: Invocation, proceed: Next[Invocation, Decision]) -> Decision:
        assert invocation.target == invocation.run.target == "prepared target"
        assert invocation.call.call_id == invocation.run.call_id == "call-1"
        seen.append("hook")
        return await proceed(invocation)

    async def guard(ctx: Context, invocation: Invocation) -> None:
        assert invocation.target == invocation.run.target == "prepared target"
        seen.append("guard")

    ctx.on(PRE_EXECUTE, hook)
    tools.guards.add(ctx, "guard", guard)
    tools.add(ctx, Tool("prepared", "Prepared", Args, echo, prepare_target=prepare))
    pending = tools.begin(ctx, call(), run)
    assert seen == []
    await pending.authorize()
    await pending.authorize()
    outcome = await pending.execute()
    assert outcome.text == "frozen"
    assert seen == ["prepare", "hook", "guard"]


@pytest.mark.parametrize(
    "failure", [ToolFailure("no source", code="MISSING"), ValueError("bad source")]
)
async def test_preparation_failure_keeps_hooks_and_execution_out(
    ctx: Context, tools: Tools, run: ToolRun, failure: Exception
) -> None:
    seen: list[ToolOutcome] = []

    async def prepare(args: Args, run: ToolRun) -> str:
        raise failure

    async def hook(invocation: Invocation, proceed: Next[Invocation, Decision]) -> Decision:
        pytest.fail("a failed preparation reached hooks")

    ctx.on(PRE_EXECUTE, hook)
    ctx.on(RESULT, seen.append)
    tools.add(ctx, Tool("prepared", "Prepared", Args, echo, prepare_target=prepare))
    pending = tools.begin(ctx, call(), run)
    outcome = await pending.execute()
    assert outcome.error is not None
    assert outcome.error.code == ("MISSING" if isinstance(failure, ToolFailure) else "CHECK_FAILED")
    if isinstance(failure, ToolFailure):
        assert outcome.text == "no source"
    assert seen == [outcome]
    assert await pending.execute() is outcome


async def test_preparation_cancellation_propagates(
    ctx: Context, tools: Tools, run: ToolRun
) -> None:
    started = asyncio.Event()
    stopped = asyncio.Event()

    async def prepare(args: Args, run: ToolRun) -> str:
        started.set()
        try:
            await asyncio.Event().wait()
        finally:
            stopped.set()
        return "never"

    tools.add(ctx, Tool("prepared", "Prepared", Args, echo, prepare_target=prepare))
    pending = tools.begin(ctx, call(), run)
    task = asyncio.create_task(pending.execute())
    await started.wait()
    task.cancel()
    with pytest.raises(asyncio.CancelledError):
        await task
    assert stopped.is_set()
    assert pending.outcome is None


@pytest.mark.parametrize("when", ["before", "prepare", "hook"])
async def test_argument_mutation_never_executes(
    ctx: Context, tools: Tools, run: ToolRun, when: str
) -> None:
    kept: list[Args] = []

    def target(args: Args, run: ToolRun) -> str:
        kept.append(args)
        return "original"

    async def prepare(args: Args, run: ToolRun) -> str:
        if when == "prepare":
            args.text = "changed"
        return "prepared"

    async def hook(invocation: Invocation, proceed: Next[Invocation, Decision]) -> Decision:
        if when == "hook":
            assert isinstance(invocation.args, Args)
            invocation.args.text = "changed"
        return await proceed(invocation)

    ctx.on(PRE_EXECUTE, hook)
    tools.add(ctx, Tool("prepared", "Prepared", Args, echo, target=target, prepare_target=prepare))
    pending = tools.begin(ctx, call(), run)
    if when == "before":
        kept[0].text = "changed"
    outcome = await pending.execute()
    assert outcome.error is not None
    assert outcome.error.code == "CHECK_FAILED"


async def test_rejected_prepared_call_stays_observable(
    ctx: Context, tools: Tools, run: ToolRun
) -> None:
    invocations: list[Invocation] = []

    async def prepare(args: Args, run: ToolRun) -> str:
        return "prepared"

    async def reject(invocation: Invocation, proceed: Next[Invocation, Decision]) -> Decision:
        invocations.append(invocation)
        return Deny("refused")

    ctx.on(PRE_EXECUTE, reject)
    tools.add(ctx, Tool("prepared", "Prepared", Args, echo, effect="read", prepare_target=prepare))
    pending = tools.begin(ctx, call(), run)
    await pending.authorize()
    assert pending.only_reads
    assert invocations[0].target == "prepared"
    assert (await pending.execute()).error is not None


async def test_ordinary_tools_keep_their_target(ctx: Context, tools: Tools, run: ToolRun) -> None:
    seen: list[str | None] = []

    async def hook(invocation: Invocation, proceed: Next[Invocation, Decision]) -> Decision:
        seen.append(invocation.run.target)
        return await proceed(invocation)

    ctx.on(PRE_EXECUTE, hook)
    tool = Tool("prepared", "Prepared", Args, echo, target=lambda args, run: "sync")
    tools.add(ctx, replace(tool, hidden=False))
    assert (await tools.run(ctx, call(), run)).text == "written"
    assert seen == ["sync"]


async def test_bad_prepared_target_is_a_check_failure(
    ctx: Context, tools: Tools, run: ToolRun
) -> None:
    async def prepare(args: Args, run: ToolRun) -> str:
        return cast("str", None)

    tools.add(ctx, Tool("prepared", "Prepared", Args, echo, prepare_target=prepare))
    outcome = await tools.run(ctx, call(), run)
    assert outcome.error is not None
    assert outcome.error.code == "CHECK_FAILED"


async def test_prepared_target_preserves_run_flags(
    ctx: Context, tools: Tools, run: ToolRun
) -> None:
    async def prepare(args: Args, run: ToolRun) -> str:
        run.conclude_turn()
        return "prepared"

    tools.add(ctx, Tool("prepared", "Prepared", Args, echo, prepare_target=prepare))
    assert (await tools.run(ctx, call(), run)).concludes_turn

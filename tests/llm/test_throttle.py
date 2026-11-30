"""Request admission, service feedback and complete stream ownership."""

import asyncio
from collections.abc import AsyncIterator

import pytest
from pydantic import ValidationError

import columbina.llm
import columbina.llm.throttle
from columbina.kernel import Context
from columbina.llm import LLM, BlockEnd, BlockStart, Chunk, Finish, Llm, LlmFailure, TextDelta
from columbina.llm.throttle import LANE, THROTTLE, Config, Limit, ServiceState, Throttle, lane
from columbina.llm.types import CallConfig, LlmRequest

REQUEST = LlmRequest(config=CallConfig(provider="fake", model="tiny"), messages=())
RATE = LlmFailure(message="slow", code="RATE_LIMIT", retry_after_ms=2000)


class Clock:
    def __init__(self) -> None:
        self.now = 100.0

    def __call__(self) -> float:
        return self.now


class Stream:
    def __init__(self, failure: LlmFailure | None = None, *, wait: bool = False) -> None:
        self.failure = failure
        self.wait = wait
        self.opened = asyncio.Event()
        self.closed = False

    async def stream(self, request: LlmRequest) -> AsyncIterator[Chunk]:
        self.opened.set()
        try:
            yield BlockStart(index=0, kind="text")
            yield TextDelta(index=0, text="hello")
            if self.wait:
                await asyncio.Event().wait()
            yield BlockEnd(index=0)
            yield Finish(reason="error" if self.failure else "stop", failure=self.failure)
        finally:
            self.closed = True


async def turns() -> None:
    for _ in range(4):
        await asyncio.sleep(0)


async def test_lane_is_inherited_and_restored_even_on_error() -> None:
    async def read() -> str:
        await asyncio.sleep(0)
        return LANE.get()

    assert LANE.get() == "conversation"
    tasks: list[asyncio.Task[str]] = []

    def enter() -> None:
        with lane("workflow"):
            tasks.append(asyncio.create_task(read()))
            with lane("conversation"):
                assert LANE.get() == "conversation"
            assert LANE.get() == "workflow"
            raise ValueError("test")

    with pytest.raises(ValueError, match="test"):
        enter()
    assert LANE.get() == "conversation"
    assert await tasks[0] == "workflow"


@pytest.mark.parametrize("fields", [{"start": 0, "most": 1}, {"start": 2, "most": 1}])
def test_invalid_limits_are_refused(fields: dict[str, int]) -> None:
    with pytest.raises(ValidationError):
        Limit.model_validate(fields)


def test_defaults_and_limits_are_detached_per_instance() -> None:
    one, two = Config(), Config()
    one.services.clear()
    assert two.services["google"] == Limit(start=4, most=8)
    throttle = Throttle(two)
    assert throttle.state("ollama").limit == 1
    assert throttle.state("unknown").limit == 4


async def test_conversation_passes_while_workflows_queue_fifo_and_release_on_cancel() -> None:
    gate = Throttle(Config(default=Limit(start=1, most=2)))
    entered: list[int] = []
    release = asyncio.Event()

    async def workflow(index: int) -> None:
        with lane("workflow"):
            async with gate.slot(REQUEST):
                entered.append(index)
                await release.wait()

    async with gate.slot(REQUEST):
        first = asyncio.create_task(workflow(1))
        second = asyncio.create_task(workflow(2))
        third = asyncio.create_task(workflow(3))
        await turns()
        assert gate.state("fake").waiting == 3
        second.cancel()
        with pytest.raises(asyncio.CancelledError):
            await second
        assert gate.state("fake").waiting == 2
        async with gate.slot(REQUEST):
            assert gate.state("fake").in_flight == 2
        assert entered == []
    await turns()
    assert entered == [1]
    first.cancel()
    with pytest.raises(asyncio.CancelledError):
        await first
    await turns()
    assert entered == [1, 3]
    release.set()
    await third
    assert gate.state("fake").in_flight == 0
    assert gate.state("fake").waiting == 0


async def test_rate_pause_is_shared_extended_and_does_not_block_conversation() -> None:
    clock = Clock()
    gate = Throttle(Config(default=Limit(start=8, most=9)), clock=clock)
    gate.observed(REQUEST, RATE)
    assert gate.state("fake") == ServiceState("fake", 4, 0, 0, 102.0)
    entered = asyncio.Event()

    async def queued() -> None:
        with lane("workflow"):
            async with gate.slot(REQUEST):
                entered.set()

    task = asyncio.create_task(queued())
    cooled = asyncio.create_task(gate.cooled("fake"))
    await turns()
    assert not entered.is_set()
    async with gate.slot(REQUEST):
        assert gate.state("fake").in_flight == 1
    clock.now = 101
    gate.observed(REQUEST, RATE)
    assert gate.state("fake").paused_until == 103
    clock.now = 102
    gate.observed(REQUEST, LlmFailure(message="busy", code="SERVER"))
    await turns()
    assert not cooled.done()
    assert not entered.is_set()
    clock.now = 103
    gate.observed(REQUEST, None)
    await task
    await cooled
    assert gate.state("fake").paused_until is None
    await gate.cooled("fake")


async def test_pause_timer_expires_without_another_observation() -> None:
    gate = Throttle(Config(least_pause_seconds=0.001))
    gate.observed(REQUEST, LlmFailure(message="wait", code="RATE_LIMIT"))
    await gate.cooled("fake")
    with lane("workflow"):
        async with gate.slot(REQUEST):
            assert gate.state("fake").in_flight == 1


def test_growth_waits_since_both_refusal_and_growth_and_never_exceeds_most() -> None:
    clock = Clock()
    gate = Throttle(Config(default=Limit(start=2, most=3)), clock=clock)
    gate.observed(REQUEST, None)
    clock.now = 160
    gate.observed(REQUEST, None)
    assert gate.state("fake").limit == 3
    clock.now = 220
    gate.observed(REQUEST, None)
    assert gate.state("fake").limit == 3
    gate.observed(REQUEST, RATE)
    gate.observed(REQUEST, RATE)
    assert gate.state("fake").limit == 1
    clock.now = 279.999
    gate.observed(REQUEST, None)
    assert gate.state("fake").limit == 1
    clock.now = 280
    gate.observed(REQUEST, None)
    assert gate.state("fake").limit == 2
    gate.observed(REQUEST, None)
    assert gate.state("fake").limit == 2
    other = REQUEST.model_copy(update={"config": CallConfig(provider="other", model="tiny")})
    gate.observed(other, None)
    assert gate.state("other").limit == 2


@pytest.mark.parametrize("failure", [None, RATE])
async def test_gate_is_held_until_after_finish_and_observes_once(
    ctx: Context, failure: LlmFailure | None
) -> None:
    llm = Llm(1)
    gate = Throttle(Config(default=Limit(start=8, most=8)))
    llm.gate = gate
    adapter = Stream(failure)
    llm.adapters.add(ctx, "fake", adapter)
    call = llm.call(REQUEST)
    async with call:
        async for chunk in call:
            assert gate.state("fake").in_flight == 1
            if isinstance(chunk, Finish):
                assert adapter.closed
                assert gate.state("fake").limit == (4 if failure else 8)
    assert gate.state("fake").in_flight == 0
    assert call.failure == failure
    await call.aclose()
    assert gate.state("fake").limit == (4 if failure else 8)


async def test_gate_releases_an_early_close_and_cancellation(ctx: Context) -> None:
    for cancelled in (False, True):
        llm = Llm(1)
        gate = Throttle(Config())
        llm.gate = gate
        adapter = Stream(wait=True)
        scope = ctx.scope(object())
        llm.adapters.add(scope, "fake", adapter)
        call = llm.call(REQUEST)
        iterator = aiter(call)
        await anext(iterator)
        assert gate.state("fake").in_flight == 1
        if cancelled:
            await anext(iterator)
            reading = asyncio.ensure_future(anext(iterator))
            await turns()
            reading.cancel()
            with pytest.raises(asyncio.CancelledError):
                await reading
        await call.aclose()
        assert adapter.closed
        assert gate.state("fake").in_flight == 0
        assert call.finish is None


async def test_a_waiting_call_does_not_open_the_adapter_and_cancellation_removes_it(
    ctx: Context,
) -> None:
    llm = Llm(1)
    gate = Throttle(Config(default=Limit(start=1, most=1)))
    llm.gate = gate
    adapter = Stream()
    llm.adapters.add(ctx, "fake", adapter)
    async with gate.slot(REQUEST):
        with lane("workflow"):
            call = llm.call(REQUEST)
            reading = asyncio.ensure_future(anext(aiter(call)))
        await turns()
        assert not adapter.opened.is_set()
        reading.cancel()
        with pytest.raises(asyncio.CancelledError):
            await reading
        assert gate.state("fake").waiting == 0
    await call.aclose()


async def test_gate_observes_missing_adapter_and_ungated_call_keeps_its_finish(
    ctx: Context,
) -> None:
    llm = Llm(1)
    gate = Throttle(Config())
    llm.gate = gate
    call = llm.call(REQUEST)
    assert len([chunk async for chunk in call]) == 1
    assert call.failure is not None
    assert call.failure.code == "INVALID_REQUEST"
    assert gate.state("fake").in_flight == 0
    llm.gate = None
    llm.adapters.add(ctx, "fake", Stream())
    plain = llm.call(REQUEST)
    chunks = [chunk async for chunk in plain]
    assert chunks[-1] == Finish(reason="stop")


async def test_plugin_installs_and_removes_the_gate(ctx: Context) -> None:
    await ctx.plugin(columbina.llm)
    llm = ctx.use(LLM)
    assert llm.gate is None
    plugin = await ctx.plugin(columbina.llm.throttle)
    assert llm.gate is ctx.get(THROTTLE)
    await plugin.dispose()
    assert llm.gate is None
    assert ctx.get(THROTTLE) is None


def test_unset_reset_time_keeps_old_failure_json_byte_for_byte() -> None:
    failure = LlmFailure(message="busy", code="SERVER")
    assert failure.model_dump_json() == (
        '{"message":"busy","code":"SERVER","status":null,"retry_after_ms":null,"request_id":null}'
    )
    assert "resets_at_ms" not in failure.model_dump()
    assert failure.model_copy(update={"resets_at_ms": 0}).model_dump()["resets_at_ms"] == 0

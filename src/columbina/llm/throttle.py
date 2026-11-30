"""Per-service admission for workflows; conversations pass and count in flight.

Starting and maximum limits are configurable estimates, not provider entitlements:
deepseek 16/64, openai 8/32, anthropic 4/16, google 4/8, local 1/1,
other services 4/16. Growth waits 60 seconds; a rate refusal pauses at least 1.
"""

from __future__ import annotations

import asyncio
import contextlib
import time
from collections import deque
from collections.abc import AsyncGenerator, Callable, Generator
from contextvars import ContextVar
from dataclasses import dataclass, field
from typing import Literal, Self

from pydantic import BaseModel, Field, model_validator

from columbina.kernel import Context, ServiceKey
from columbina.llm.runtime import LLM
from columbina.llm.types import LlmFailure, LlmRequest

__all__ = [
    "LANE",
    "THROTTLE",
    "Config",
    "Lane",
    "Limit",
    "ServiceState",
    "Throttle",
    "apply",
    "inject",
    "lane",
    "name",
]

Lane = Literal["conversation", "workflow"]
LANE: ContextVar[Lane] = ContextVar("columbina_lane", default="conversation")


@contextlib.contextmanager
def lane(name: Lane) -> Generator[None, None, None]:
    """Choose the lane for tasks created in this context, restoring it on exit."""
    token = LANE.set(name)
    try:
        yield
    finally:
        LANE.reset(token)


class Limit(BaseModel):
    """Initial and maximum concurrent requests to one service."""

    start: int = Field(ge=1)
    most: int = Field(ge=1)

    @model_validator(mode="after")
    def ordered(self) -> Self:
        """An initial limit must fit under its maximum."""
        if self.start > self.most:
            raise ValueError("start must not exceed most")
        return self


class Config(BaseModel):
    """Limits, growth interval and minimum shared pause."""

    services: dict[str, Limit] = {
        "deepseek": Limit(start=16, most=64),
        "openai": Limit(start=8, most=32),
        "anthropic": Limit(start=4, most=16),
        "google": Limit(start=4, most=8),
        "ollama": Limit(start=1, most=1),
        "lmstudio": Limit(start=1, most=1),
    }
    default: Limit = Limit(start=4, most=16)
    grow_seconds: float = Field(default=60.0, gt=0)
    least_pause_seconds: float = Field(default=1.0, ge=0)


@dataclass(frozen=True, slots=True)
class ServiceState:
    """A service's current admission state, with a monotonic pause deadline."""

    provider: str
    limit: int
    in_flight: int
    waiting: int
    paused_until: float | None


@dataclass(slots=True)
class _Service:
    limit: int
    most: int
    grown: float
    refused: float
    in_flight: int = 0
    paused_until: float = 0.0
    waiting: deque[object] = field(default_factory=deque[object])
    changed: asyncio.Event = field(default_factory=asyncio.Event)

    def wake(self) -> None:
        self.changed.set()
        self.changed = asyncio.Event()


class Throttle:
    """A FIFO gate with additive growth and multiplicative decrease per provider.

    All admission decisions happen without suspension on one event loop. A
    waiting workflow owns a queue entry; an admitted request owns one counter.
    Cancelling either releases exactly that ownership and wakes the next waiter.
    """

    def __init__(self, config: Config, *, clock: Callable[[], float] = time.monotonic) -> None:
        self._config = config
        self._clock = clock
        self._services: dict[str, _Service] = {}

    def _service(self, provider: str) -> _Service:
        if provider not in self._services:
            limits = self._config.services.get(provider, self._config.default)
            now = self._clock()
            self._services[provider] = _Service(limits.start, limits.most, now, now)
        return self._services[provider]

    async def _wait(self, service: _Service) -> None:
        remaining = service.paused_until - self._clock()
        if remaining <= 0:
            await service.changed.wait()
        else:
            try:
                async with asyncio.timeout(remaining):
                    await service.changed.wait()
            except TimeoutError:
                pass

    @contextlib.asynccontextmanager
    async def slot(self, request: LlmRequest) -> AsyncGenerator[None, None]:
        """Hold admission through stream consumption, including its finish."""
        service = self._service(request.config.provider)
        ticket = object()
        queued = LANE.get() == "workflow"
        acquired = False
        if queued:
            service.waiting.append(ticket)
        try:
            if queued:
                while (
                    service.waiting[0] is not ticket
                    or service.in_flight >= service.limit
                    or self._clock() < service.paused_until
                ):
                    await self._wait(service)
                service.waiting.popleft()
            service.in_flight += 1
            acquired = True
            service.wake()
            yield
        finally:
            if acquired:
                service.in_flight -= 1
            else:
                service.waiting.remove(ticket)
            service.wake()

    def observed(self, request: LlmRequest, failure: LlmFailure | None) -> None:
        """Share rate refusals and cautiously grow after quiet service time."""
        service = self._service(request.config.provider)
        now = self._clock()
        if failure is not None and failure.code == "RATE_LIMIT":
            service.limit = max(1, service.limit // 2)
            service.refused = now
            pause = max(self._config.least_pause_seconds, (failure.retry_after_ms or 0) / 1000)
            service.paused_until = max(service.paused_until, now + pause)
        elif now - max(service.refused, service.grown) >= self._config.grow_seconds:
            service.limit = min(service.most, service.limit + 1)
            service.grown = now
        service.wake()

    async def cooled(self, provider: str) -> None:
        """Wait until the shared service pause has passed, following extensions."""
        service = self._service(provider)
        while self._clock() < service.paused_until:
            await self._wait(service)

    def state(self, provider: str) -> ServiceState:
        """Return a detached view; expired pauses are absent."""
        service = self._service(provider)
        pause = service.paused_until if service.paused_until > self._clock() else None
        return ServiceState(provider, service.limit, service.in_flight, len(service.waiting), pause)


THROTTLE = ServiceKey[Throttle]("llm-throttle")
name = "llm-throttle"
inject = (LLM,)


def apply(ctx: Context, config: Config) -> None:
    """Install a gate and remove it when the plugin unloads."""
    llm = ctx.use(LLM)
    throttle = Throttle(config)

    def install() -> Callable[[], None]:
        llm.gate = throttle

        def remove() -> None:
            llm.gate = None

        return remove

    ctx.effect(install)
    ctx.provide(THROTTLE, throttle)

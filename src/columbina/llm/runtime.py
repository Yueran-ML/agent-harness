"""The model service: adapters are registered here, and every call goes through here."""

from __future__ import annotations

import asyncio
import contextlib
import logging
import sys
import time
from collections.abc import AsyncGenerator, AsyncIterator, Callable
from typing import Protocol, Self

from columbina import cancellation
from columbina.kernel import Registry, ServiceKey
from columbina.llm.assembler import Assembler, MalformedStreamError
from columbina.llm.types import (
    AssistantMessage,
    Chunk,
    Finish,
    LlmFailure,
    LlmRequest,
    Usage,
)

logger = logging.getLogger("columbina.llm")


class LlmError(Exception):
    """Raised by an adapter to report that a call failed."""

    def __init__(self, failure: LlmFailure) -> None:
        super().__init__(failure.message)
        self.failure = failure


class LlmAdapter(Protocol):
    """Talks to one provider.

    One call to ``stream`` is one attempt. An adapter does not retry. It
    reports a failure either by raising :class:`LlmError` or by ending the
    stream with an error finish.
    """

    def stream(self, request: LlmRequest) -> AsyncIterator[Chunk]:
        """Yield the chunks of the reply to ``request``, ending with a finish."""
        ...


class Gate(Protocol):
    """Admission and feedback for a model request's whole stream lifetime."""

    def slot(self, request: LlmRequest) -> contextlib.AbstractAsyncContextManager[None]:
        """Wait for admission and release it when the call ends."""
        ...

    def observed(self, request: LlmRequest, failure: LlmFailure | None) -> None:
        """Observe the settled finish of an admitted request."""
        ...


def _failed(code: str, message: str) -> Finish:
    return Finish(reason="error", failure=LlmFailure(message=message, code=code))


def _describe(error: BaseException) -> str:
    text = str(error)
    return f"{type(error).__name__}: {text}" if text else type(error).__name__


_LOOK_SECONDS = 5.0
"""How often a wait for a chunk is looked at on macOS, in seconds that the Mac is awake."""


def _time_with_sleep() -> float:  # pragma: macos only
    """Return the seconds of a clock that goes on while the Mac sleeps.

    The clock of the loop, which is that of :func:`time.monotonic`, stands still then. Only
    macOS reads this clock. Windows has no such clock, and there the one of the loop is given.
    """
    read = getattr(time, "clock_gettime", None)
    which = getattr(time, "CLOCK_MONOTONIC", None)
    if read is None or which is None:
        return time.monotonic()
    return read(which)


class _SleepWatch:
    """Ends a wait that has lasted the idle timeout, counting the time that the Mac slept.

    The watchdog of a wait keeps its time on the clock of the loop, and on macOS that clock
    stands still while the Mac sleeps. A stream that went quiet before the Mac slept would then
    be waited for after the Mac wakes as if no time had gone by while it slept. So while a wait
    goes on, it is looked at every few seconds on a clock that went on while the Mac slept. Once
    it has lasted the idle timeout, its watchdog is made to expire at once, and the call fails as
    it does when the watchdog expires by itself.

    A look is planned only while a wait goes on, so a stream whose chunks come quickly costs a
    reading of the clock for each chunk, and a look every few seconds.
    """

    __slots__ = ("_clock", "_look", "_seconds", "_since", "_watchdog")

    def __init__(self, seconds: float, clock: Callable[[], float]) -> None:
        self._seconds = seconds
        self._clock = clock
        self._watchdog: asyncio.Timeout | None = None
        self._since = 0.0
        self._look: asyncio.TimerHandle | None = None

    def begin(self, watchdog: asyncio.Timeout) -> None:
        """Watch a wait for a chunk, whose watchdog has been entered."""
        self._watchdog = watchdog
        self._since = self._clock()
        if self._look is None:
            self._look = asyncio.get_running_loop().call_later(_LOOK_SECONDS, self._looked)

    def end(self) -> None:
        """Stop watching the wait, which is over."""
        self._watchdog = None

    def close(self) -> None:
        """Look no more, for the stream is over."""
        if self._look is not None:
            self._look.cancel()
            self._look = None

    def _looked(self) -> None:
        """Look at the wait, and end it if it has lasted the idle timeout."""
        self._look = None
        watchdog = self._watchdog
        if watchdog is None or watchdog.expired():
            return
        loop = asyncio.get_running_loop()
        if self._clock() - self._since >= self._seconds:
            watchdog.reschedule(loop.time())
        else:
            self._look = loop.call_later(_LOOK_SECONDS, self._looked)


def _sleep_watch(seconds: float) -> _SleepWatch | None:
    """Return a watch for the waits of a stream on macOS, and ``None`` on other systems."""
    if sys.platform == "darwin":  # pragma: macos only
        return _SleepWatch(seconds, _time_with_sleep)
    return None


class LlmCall:
    """One call to a model.

    Iterate the call to receive the chunks as they arrive. Whatever the adapter
    does, the stream ends with exactly one finish chunk, and that finish agrees
    with what arrived:

    * A failure of any kind is a finish whose reason is ``error``.
    * Any other finish comes with a reply that has content.
    * The reason ``tool-calls`` means that the reply holds tool calls, and the
      reason ``stop`` means that it holds none, whatever the provider said.

    The adapter's stream is closed before the finish is delivered. It is also
    closed when the reader is cancelled, and when the call is closed early,
    for which the call is an asynchronous context manager::

        async with llm.call(request) as call:
            async for chunk in call:
                ...

    A failure to close is logged and changes nothing else. A cancellation of
    the reader always gets through. One that arrives while the stream is
    closing cuts the closing short, as it does with any awaited cleanup, and
    :meth:`aclose` then tries again. An adapter whose cleanup must not be cut
    short has to shield it.

    While and after iterating, the attributes describe what has been delivered
    so far. They stay readable after a cancellation or an early close, in
    which case there is no finish.

    Attributes:
        chunks: Every chunk delivered so far.
    """

    __slots__ = (
        "_adapter",
        "_assembler",
        "_finish",
        "_gate",
        "_idle_timeout",
        "_request",
        "_seen",
        "_source",
        "_stream",
        "chunks",
    )

    def __init__(
        self,
        adapter: LlmAdapter | None,
        request: LlmRequest,
        idle_timeout: float,
        gate: Gate | None = None,
    ) -> None:
        self._adapter = adapter
        self._gate = gate
        self._request = request
        self._idle_timeout = idle_timeout
        self._assembler = Assembler()
        self._finish: Finish | None = None
        self._source: AsyncIterator[Chunk] | None = None
        self._stream: AsyncGenerator[Chunk] | None = None
        self._seen = -1
        self.chunks: list[Chunk] = []

    @property
    def message(self) -> AssistantMessage:
        """The reply as assembled from the chunks so far."""
        return self._assembler.message()

    @property
    def unfinished(self) -> tuple[str, ...]:
        """The names of the tool calls that were begun and are not in the message."""
        return self._assembler.unfinished()

    @property
    def usage(self) -> Usage:
        """The most recent token counts."""
        return self._assembler.usage

    @property
    def finish(self) -> Finish | None:
        """The finish chunk, or ``None`` if it has not been delivered."""
        return self._finish

    @property
    def failure(self) -> LlmFailure | None:
        """Why the call failed, if it did."""
        return None if self._finish is None else self._finish.failure

    def __aiter__(self) -> AsyncIterator[Chunk]:
        if self._stream is not None:
            raise RuntimeError("a call can be iterated only once")
        self._stream = self._run()
        return self._stream

    async def aclose(self) -> None:
        """Stop reading and close the adapter's stream.

        Closing a second time does nothing, unless closing the adapter's
        stream was cut short by a cancellation before: then it is tried again.
        """
        if self._stream is not None:
            await self._stream.aclose()
        await self._close_source()

    async def __aenter__(self) -> Self:
        return self

    async def __aexit__(self, *exc_info: object) -> None:
        await self.aclose()

    async def _run(self) -> AsyncGenerator[Chunk]:
        slot = (
            self._gate.slot(self._request) if self._gate is not None else contextlib.nullcontext()
        )
        async with slot, contextlib.aclosing(self._produce()) as stream:
            async for chunk in stream:
                yield chunk

    async def _produce(self) -> AsyncGenerator[Chunk]:
        opened = self._open()
        if isinstance(opened, Finish):
            ending = opened
        else:
            self._source = opened
            watch = _sleep_watch(self._idle_timeout)
            try:
                while True:
                    chunk = await self._next(opened, watch)
                    if isinstance(chunk, Finish):
                        break
                    self.chunks.append(chunk)
                    yield chunk
            finally:
                if watch is not None:
                    watch.close()
                await self._close_source()
            ending = chunk
        # Only now does the finish count: a reader that was cancelled while the
        # stream was closing has not seen it, and neither has the reply.
        finish = self._settle(ending)
        self._finish = finish
        self.chunks.append(finish)
        if self._gate is not None:
            self._gate.observed(self._request, finish.failure)
        yield finish

    def _open(self) -> AsyncIterator[Chunk] | Finish:
        """Ask the adapter for its stream. A finish is returned if there is none to read."""
        if self._adapter is None:
            provider = self._request.config.provider
            return _failed(
                "INVALID_REQUEST", f"no adapter is registered for the provider {provider!r}"
            )
        try:
            return aiter(self._adapter.stream(self._request))
        except Exception as error:
            return self._failure(error, timed_out=False)

    async def _next(self, source: AsyncIterator[Chunk], watch: _SleepWatch | None) -> Chunk:
        """Read one chunk. A finish is returned when the stream is over, however it ended.

        The wait is watched with ``watch`` too, if there is one.
        """
        before = cancellation.requests()
        if before != self._seen:
            # The reader was asked to cancel since the last chunk, perhaps while it was
            # running. A request that is on its way has to arrive before the count is taken.
            before = await cancellation.settled_requests()
        self._seen = before
        watchdog = asyncio.timeout(self._idle_timeout)
        try:
            async with watchdog:
                if watch is None:
                    chunk = await anext(source)
                else:
                    watch.begin(watchdog)
                    try:
                        chunk = await anext(source)
                    finally:
                        watch.end()
        except asyncio.CancelledError:
            if cancellation.requested_since(before):
                raise
            return _failed("INTERNAL", "the adapter's stream was cancelled from inside")
        except Exception as error:
            if cancellation.replaced(error, before):
                logger.error(
                    "an adapter failed while its stream was being cancelled", exc_info=error
                )
                raise asyncio.CancelledError from error
            return self._failure(error, timed_out=watchdog.expired())
        # An adapter that caught the cancellation of the reader and went on does not keep
        # the reader going. The watchdog has taken its own request back by now.
        await cancellation.kept_back(before)
        if isinstance(chunk, Finish):
            return chunk
        try:
            self._assembler.push(chunk)
        except MalformedStreamError as error:
            return _failed("MALFORMED_RESPONSE", str(error))
        return chunk

    async def _close_source(self) -> None:
        """Close the adapter's stream, unless that has been done.

        A failure to close is logged, not raised. Only a cancellation of the
        current task gets through. If it cut the closing short, the stream
        counts as open, and the next call tries again.
        """
        source = self._source
        if source is None:
            return
        close = getattr(source, "aclose", None)
        if close is not None:
            before = await cancellation.settled_requests()
            try:
                await close()
            except asyncio.CancelledError:
                if cancellation.requested_since(before):
                    raise
                logger.error("an adapter cancelled the closing of its stream from inside")
            except Exception as error:
                logger.error("an adapter failed to close its stream", exc_info=error)
                if cancellation.replaced(error, before):
                    self._source = None
                    raise asyncio.CancelledError from error
        self._source = None

    def _failure(self, error: Exception, *, timed_out: bool) -> Finish:
        """Turn what reading a chunk raised into an error finish."""
        if timed_out:
            if not isinstance(error, TimeoutError):
                logger.error(
                    "an adapter failed while its stream was being cancelled", exc_info=error
                )
            return _failed("TIMEOUT", f"no chunk arrived for {self._idle_timeout:g} seconds")
        if isinstance(error, StopAsyncIteration):
            return _failed("STREAM_CLOSED", "the stream ended without a finish")
        if isinstance(error, LlmError):
            return Finish(reason="error", failure=error.failure)
        if isinstance(error, TimeoutError):
            return _failed("TIMEOUT", _describe(error))
        return _failed("INTERNAL", _describe(error))

    def _settle(self, finish: Finish) -> Finish:
        """Take in the finish that ended the stream and make it agree with what arrived."""
        self._assembler.push(finish)
        if finish.reason == "error":
            return finish
        message = self._assembler.message()
        if finish.reason == "max-tokens":
            # Cut off, with or without anything in it. Asked again as it was, the
            # model would be cut off at the same place, so this is no failure to retry.
            return finish
        if not message.content:
            return _failed(
                "EMPTY_RESPONSE", f"the reply ended ({finish.reason}) without any content"
            )
        return Finish(reason="tool-calls" if message.tool_calls else "stop")


class Llm:
    """The model service.

    Attributes:
        adapters: The adapters, by the name of the provider each one answers for.
    """

    __slots__ = ("_idle_timeout", "adapters", "gate")

    def __init__(self, idle_timeout_seconds: float) -> None:
        self.adapters: Registry[LlmAdapter] = Registry("model provider")
        self._idle_timeout = idle_timeout_seconds
        self.gate: Gate | None = None

    def call(self, request: LlmRequest) -> LlmCall:
        """Prepare a call. Nothing is sent until the returned call is iterated."""
        adapter = self.adapters.get(request.config.provider)
        return LlmCall(adapter, request, self._idle_timeout, self.gate)


LLM = ServiceKey[Llm]("llm")
"""The model service."""

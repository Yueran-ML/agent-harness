"""An adapter for services that speak the OpenAI Chat Completions protocol with streaming.

DeepSeek speaks it, and so do the ``/v1`` endpoint of Ollama, vLLM and many
others. This module is a plugin: loading it registers one adapter under the
provider name of its config. To talk to two services, load it twice.

The API key is looked for when a request is made: first in an environment
variable, then among the keys that the user stored, under the name of the
provider. The file of keys says which there are, and a key lies in the
keyring of the system or in that file, see :mod:`clavilux.llm.credentials`.
A stored key is one that was typed in for an address, and it is used only
for requests to the place that this address leads to: the address of an
adapter may come from a variable of the environment, and a key does not
follow it there. A stored key is in the memory of this process and nowhere
else: a command that an agent runs does not find it in its environment.

The key is never part of the config, and it is cut out of the text of every
failure that leaves the adapter, whether the service or the connection wrote
that text. It is looked for as it is and in the spellings in which a text
commonly repeats it: as JSON writes it, as an address writes it, as a page
of HTML writes it. A service that shows a part of the key, with the rest
blotted out, is shown as it wrote that. The error that was caught is not
passed on with the failure.

Besides replies, a service is asked for the list of its models, with the key
and in the same care for it. That is how ``clavilux doctor`` sees that a
service answers, and how ``clavilux setup --check`` sees that it takes a key
that was typed and is not stored: such a key is handed to the adapter itself.

Where no variable of the environment names a proxy, the requests go through
the proxy of the system, see :mod:`clavilux.net`.

Blanks and line breaks around the key are not sent. A key with anything in it
that a header cannot carry is refused before a request is made. The library
that sends the request would refuse it too, and would say so with the key in
its words, written in a form that is not found when the key is looked for.

One thing is not in the hands of the adapter. The HTTP library has a logger of
its own, ``httpx``, which at the level INFO writes the status line of every
response as the service sent it.
"""

import os
import uuid
from collections.abc import AsyncIterator, Callable, Iterator, Sequence
from dataclasses import dataclass, field
from pathlib import Path
from typing import Literal, TypeVar

import httpx
from pydantic import BaseModel, ConfigDict, Field, JsonValue, ValidationError

from clavilux.kernel import Context
from clavilux.llm.adapters.common import (
    billing_error,
    error_body,
    events,
    failure_of,
    over_window,
    retry_after_ms,
    secret_of,
)
from clavilux.llm.credentials import trimmed
from clavilux.llm.runtime import LLM, LlmError
from clavilux.llm.types import (
    AssistantMessage,
    BlockEnd,
    BlockKind,
    BlockStart,
    Chunk,
    Finish,
    LlmFailure,
    LlmRequest,
    Message,
    ReasoningBlock,
    ReasoningDelta,
    SystemMessage,
    TextBlock,
    TextDelta,
    ToolCallBlock,
    ToolCallDelta,
    ToolMessage,
    Usage,
    UsageChunk,
    UserMessage,
)
from clavilux.net import http_options

__all__ = ["Config", "OpenAIChat", "apply", "build_body", "inject", "name"]

name = "llm-openai-chat"
inject = (LLM,)

_FINISH_REASONS: dict[str, Literal["stop", "tool-calls", "max-tokens"]] = {
    "stop": "stop",
    "tool_calls": "tool-calls",
    "function_call": "tool-calls",
    "length": "max-tokens",
}
_STATUS_CODES = {
    400: "INVALID_REQUEST",
    401: "AUTH",
    402: "QUOTA",
    403: "AUTH",
    404: "INVALID_REQUEST",
    408: "TIMEOUT",
    422: "INVALID_REQUEST",
    429: "RATE_LIMIT",
}
_EFFORT = {"low": "low", "high": "high", "max": "high"}
_T = TypeVar("_T")
_LIST_SECONDS = 30.0
"""How long the list of the models of a service, or its balance, may take to arrive."""


class Config(BaseModel):
    """The config of one adapter.

    Attributes:
        provider: The provider name under which the adapter is registered.
        base_url: The address of the service, up to but without
            ``/chat/completions``.
        api_key_env: The environment variable that holds the API key, or
            ``None`` if no variable does.
        api_key_file: The file of keys that the user stored, as
            ``clavilux setup`` writes it, or ``None`` if there is none. The
            key that it knows of for ``provider`` is used when the variable
            holds none.
        api_key_required: Whether a request is made only with a key. A
            service on the machine of the user asks for none, and is sent
            one only if one is found. Where neither a variable nor a file is
            named there is no key to look for, and none is sent.
        reasoning_style: How the service is told how much to reason.
            ``deepseek`` sends ``thinking``, and with it ``reasoning_effort``
            where the thinking is on. ``openai`` sends ``reasoning_effort``,
            which it takes as ``low`` or ``high``, and ``none`` sends nothing.
            What a call asks for is sent over what its options say of either.
        include_usage: Whether to ask for token counts at the end of the
            stream. Switch it off for a service that rejects the option.
        max_tokens_field: The name under which the limit on the length of a
            reply is sent. The models of OpenAI that reason take it only as
            ``max_completion_tokens``.
        connect_timeout_seconds: How long connecting may take. Silence after
            that is the business of the model service, not of the adapter.
        headers: Further headers for every request. Do not put a key here.
        pictures: Whether the model takes pictures. A tool can give back
            no picture in this protocol, so the pictures of the results of a
            reply go to the model in a message of the user after them. Where
            the model takes none, it is told so in their place.
        pictures_only: The models that take pictures, where a service has
            some that do and some that do not. Empty where all of them do,
            which is to say where ``pictures`` alone decides.
        tool_call_fields: Whether what the service writes into a tool call
            besides its index, id, type and function goes back with that call
            in the next request, as it came. Gemini puts the signature of its
            thinking there, and refuses a request that leaves it out of a
            call of the turn in progress.
        listed_prefix: What the service may write before the id of a model in
            its list, where a request takes the id alone. It is taken off the
            ids that are listed. Gemini may write ``models/``, the way its
            own protocol names a model.
    """

    provider: str
    base_url: str
    api_key_env: str | None = None
    api_key_file: Path | None = None
    api_key_required: bool = True
    reasoning_style: Literal["deepseek", "openai", "none"] = "none"
    include_usage: bool = True
    max_tokens_field: Literal["max_tokens", "max_completion_tokens"] = "max_tokens"
    connect_timeout_seconds: float = Field(default=10.0, gt=0)
    headers: dict[str, str] = Field(default_factory=dict[str, str])
    pictures: bool = False
    pictures_only: tuple[str, ...] = ()
    tool_call_fields: bool = False
    listed_prefix: str = ""


class _Function(BaseModel):
    name: str | None = None
    arguments: str | None = None


class _ToolCall(BaseModel):
    # What a service writes besides these is kept, for a service whose calls go back with it.
    model_config = ConfigDict(extra="allow")

    index: int = 0
    id: str | None = None
    type: str | None = None
    function: _Function = _Function()


class _Delta(BaseModel):
    content: str | None = None
    reasoning_content: str | None = None
    reasoning: str | None = None
    tool_calls: list[_ToolCall] | None = None


class _Choice(BaseModel):
    index: int = 0
    delta: _Delta = _Delta()
    finish_reason: str | None = None


class _CachedTokens(BaseModel):
    cached_tokens: int | None = None


class _Usage(BaseModel):
    prompt_tokens: int = 0
    completion_tokens: int = 0
    total_tokens: int | None = None
    prompt_cache_hit_tokens: int | None = None
    prompt_tokens_details: _CachedTokens | None = None


class _Error(BaseModel):
    message: str = "the service reported an error"
    code: str | int | None = None


class _Event(BaseModel):
    choices: list[_Choice] = Field(default_factory=list[_Choice])
    usage: _Usage | None = None
    error: _Error | None = None


class _ErrorBody(BaseModel):
    error: _Error


class _Listed(BaseModel):
    id: str


class _Listing(BaseModel):
    data: list[_Listed]


class _Amount(BaseModel):
    currency: str
    total_balance: str
    granted_balance: str = "0"
    topped_up_balance: str = "0"


class _Balance(BaseModel):
    is_available: bool
    balance_infos: list[_Amount] = Field(default_factory=list[_Amount])


@dataclass(frozen=True, slots=True)
class Amount:
    """What an account has in one currency, as the service wrote the numbers.

    Attributes:
        currency: The currency, such as ``CNY``.
        total: All of it.
        granted: What was given to the account and has not expired.
        topped_up: What was paid in.
    """

    currency: str
    total: str
    granted: str
    topped_up: str


@dataclass(frozen=True, slots=True)
class Balance:
    """How much money the account of a key has left.

    Attributes:
        available: Whether the account can pay for calls.
        amounts: What it has, in each currency.
    """

    available: bool
    amounts: tuple[Amount, ...]


def _balance(content: bytes) -> Balance:
    """Return the balance that a service of DeepSeek sent.

    Raises:
        LlmError: What it sent is no balance.
    """
    try:
        sent = _Balance.model_validate_json(content)
    except ValidationError as error:
        problem = error.errors()[0]["msg"]
        raise LlmError(
            LlmFailure(
                message=f"the service sent a balance that cannot be read: {problem}",
                code="MALFORMED_RESPONSE",
            )
        ) from None
    amounts = tuple(
        Amount(one.currency, one.total_balance, one.granted_balance, one.topped_up_balance)
        for one in sent.balance_infos
    )
    return Balance(available=sent.is_available, amounts=amounts)


def _joined(content: tuple[TextBlock, ...]) -> str:
    return "\n\n".join(block.text for block in content)


def _wire(message: Message, adapter: str) -> dict[str, JsonValue]:
    """Return one message in the shape of the protocol."""
    if isinstance(message, SystemMessage):
        return {"role": "system", "content": _joined(message.content)}
    if isinstance(message, UserMessage):
        return {"role": "user", "content": _joined(message.content)}
    if isinstance(message, ToolMessage):
        return {
            "role": "tool",
            "tool_call_id": message.call_id,
            "content": _joined(message.content),
        }
    return _wire_assistant(message, adapter)


_NO_PICTURES = "(A picture was given back here, and this model takes no pictures.)"


def _sees(config: Config, model: str) -> bool:
    """Whether a model of the service takes pictures."""
    return config.pictures and (not config.pictures_only or model in config.pictures_only)


def _wired(messages: Sequence[Message], config: Config, model: str) -> list[JsonValue]:
    """Return the messages in the shape of the protocol, with the pictures of results after them."""
    sees = _sees(config, model)
    wired: list[JsonValue] = []
    shown: list[JsonValue] = []
    for message in messages:
        if not isinstance(message, ToolMessage) and shown:
            wired.append({"role": "user", "content": shown})
            shown = []
        one = _wire(message, config.provider)
        if isinstance(message, ToolMessage) and message.pictures:
            if sees:
                shown.append(
                    {
                        "type": "text",
                        "text": f"The pictures that the call {message.call_id} gave back:",
                    }
                )
                for picture in message.pictures:
                    url: dict[str, JsonValue] = {
                        "url": f"data:{picture.media_type};base64,{picture.data}"
                    }
                    shown.append({"type": "image_url", "image_url": url})
            else:
                one["content"] = f"{one['content']}\n{_NO_PICTURES}"
        wired.append(one)
    if shown:
        wired.append({"role": "user", "content": shown})
    return wired


def _wire_assistant(message: AssistantMessage, adapter: str) -> dict[str, JsonValue]:
    # A reply without a tool call has its content, if only an empty one: one that was cut short
    # in its reasoning has no text.
    content = message.text or (None if message.tool_calls else "")
    wire: dict[str, JsonValue] = {"role": "assistant", "content": content}
    # Reasoning goes back only to the adapter that it came from, which marked it.
    reasoning = "".join(
        block.text
        for block in message.content
        if isinstance(block, ReasoningBlock)
        and block.replay_state is not None
        and block.replay_state.get("adapter") == adapter
    )
    if reasoning:
        wire["reasoning_content"] = reasoning
    if message.tool_calls:
        wire["tool_calls"] = [_wire_call(call, adapter) for call in message.tool_calls]
    return wire


def _wire_call(call: ToolCallBlock, adapter: str) -> dict[str, JsonValue]:
    """Return one tool call in the shape of the protocol, with what its service wrote into it.

    What the service wrote besides the fields of the protocol goes back only to the adapter
    that it came from, which marked it.
    """
    wire: dict[str, JsonValue] = {}
    state = call.replay_state
    if state is not None and state.get("adapter") == adapter:
        fields = state.get("fields")
        if isinstance(fields, dict):
            wire.update(fields)
    wire.update(
        {
            "id": call.call_id,
            "type": "function",
            "function": {"name": call.name, "arguments": call.arguments or "{}"},
        }
    )
    return wire


def build_body(request: LlmRequest, config: Config) -> dict[str, JsonValue]:
    """Return the JSON body of the request to the service.

    A setting that the call config leaves open is not sent, so that the
    default of the service applies. The ``options`` of the call config are put
    in last and as they are.
    """
    call = request.config
    body: dict[str, JsonValue] = {
        "model": call.model,
        "messages": _wired(request.messages, config, call.model),
        "stream": True,
    }
    if config.include_usage:
        body["stream_options"] = {"include_usage": True}
    if request.tools:
        body["tools"] = [
            {
                "type": "function",
                "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                },
            }
            for tool in request.tools
        ]
    if call.max_output_tokens is not None:
        body[config.max_tokens_field] = call.max_output_tokens
    if call.temperature is not None:
        body["temperature"] = call.temperature
    if call.top_p is not None:
        body["top_p"] = call.top_p
    if call.seed is not None:
        body["seed"] = call.seed
    body.update(call.options)
    # What the call asks of the reasoning is written last, over what the options say of it.
    if call.reasoning is not None:
        if config.reasoning_style == "deepseek":
            if call.reasoning == "off":
                body["thinking"] = {"type": "disabled"}
                body.pop("reasoning_effort", None)
            else:
                body["thinking"] = {"type": "enabled"}
                body["reasoning_effort"] = call.reasoning
        elif config.reasoning_style == "openai" and call.reasoning != "off":
            body["reasoning_effort"] = _EFFORT[call.reasoning]
    return body


@dataclass(slots=True)
class _Call:
    """A tool call of a streamed reply.

    Attributes:
        id: What has arrived of its id.
        name: What has arrived of its name.
        waiting: The arguments that arrived before its block began.
        block: The index of its block, or -1 as long as the block has not begun.
        fields: What the service wrote into it besides the fields of the protocol, where they
            are kept: a field that comes again takes the place of what came before.
    """

    id: str = ""
    name: str = ""
    waiting: str = ""
    block: int = -1
    fields: dict[str, JsonValue] = field(default_factory=dict[str, JsonValue])


def _grown(so_far: str, piece: str | None) -> str:
    """Return a name or an id with one more piece of it.

    Services differ: one sends it whole and once, one in pieces, and one whole
    again with every event.
    """
    if not piece or piece == so_far:
        return so_far
    return so_far + piece


class _Translator:
    """Turns the events of one streamed reply into chunks."""

    __slots__ = ("_adapter", "_calls", "_keeps", "_next", "_open", "_reason", "_usage")

    def __init__(self, adapter: str, *, keeps_call_fields: bool = False) -> None:
        self._adapter = adapter
        self._keeps = keeps_call_fields
        self._next = 0
        self._open: tuple[int, BlockKind] | None = None
        self._calls: dict[int, _Call] = {}
        self._reason: str | None = None
        self._usage: Usage | None = None

    def feed(self, data: str) -> Iterator[Chunk]:
        """Take in the data of one event."""
        try:
            event = _Event.model_validate_json(data)
        except ValidationError as error:
            problem = error.errors()[0]["msg"]
            raise LlmError(
                LlmFailure(
                    message=f"the service sent an event that cannot be read: {problem}",
                    code="MALFORMED_RESPONSE",
                )
            ) from error
        if event.error is not None:
            code = "SERVER"
            if billing_error(event.error.code, event.error.message):
                code = "QUOTA"
            elif str(event.error.code) in {"401", "invalid_api_key", "authentication_error"}:
                code = "AUTH"
            elif str(event.error.code) in {"429", "rate_limit_exceeded"}:
                code = "RATE_LIMIT"
            elif over_window(event.error.code, event.error.message):
                code = "CONTEXT_WINDOW_EXCEEDED"
            raise LlmError(LlmFailure(message=event.error.message, code=code))
        if event.usage is not None:
            self._usage = _usage(event.usage, google=self._adapter == "google")
        for choice in event.choices:
            if choice.index != 0:
                # A request may ask for several replies. Only the first one is read.
                continue
            delta = choice.delta
            reasoning = delta.reasoning_content or delta.reasoning
            if reasoning:
                yield from self._text("reasoning", reasoning)
            if delta.content:
                yield from self._text("text", delta.content)
            for call in delta.tool_calls or ():
                yield from self._tool(call)
            if choice.finish_reason:
                self._reason = choice.finish_reason

    def finish(self) -> Iterator[Chunk]:
        """End the reply. Without a finish reason nothing is said: the stream just stopped."""
        yield from self._close()
        reason = self._reason
        if reason is None:
            return
        if reason != "length":
            yield from self._begin_waiting()
            for call in sorted(self._calls.values(), key=lambda call: call.block):
                state: dict[str, JsonValue] | None = None
                if call.fields:
                    state = {"adapter": self._adapter, "fields": call.fields}
                yield BlockEnd(index=call.block, replay_state=state)
        if self._usage is not None:
            yield UsageChunk(usage=self._usage)
        if reason == "content_filter":
            failure = LlmFailure(message="the provider withheld the reply", code="CONTENT_FILTER")
            yield Finish(reason="error", failure=failure)
        else:
            yield Finish(reason=_FINISH_REASONS.get(reason, "stop"))

    def _text(self, kind: Literal["reasoning", "text"], piece: str) -> Iterator[Chunk]:
        if self._open is None or self._open[1] != kind:
            yield from self._close()
            self._open = (self._next, kind)
            self._next += 1
            # Reasoning goes back as far as it arrived, also where the reply was cut short.
            state: dict[str, JsonValue] | None = None
            if kind == "reasoning":
                state = {"adapter": self._adapter}
            yield BlockStart(index=self._open[0], kind=kind, replay_state=state)
        index = self._open[0]
        if kind == "reasoning":
            yield ReasoningDelta(index=index, text=piece)
        else:
            yield TextDelta(index=index, text=piece)

    def _tool(self, fragment: _ToolCall) -> Iterator[Chunk]:
        """Take in one fragment of a tool call.

        The block of a call begins once its name and its id are known in full,
        because a block says both when it begins. That is the case when a
        fragment of the call comes without either, or when the reply ends.
        Arguments that arrive before then wait. Nothing else shows that a name
        is complete: fragments of another call, or text, may come in between.
        """
        if fragment.index not in self._calls:
            yield from self._close()
        call = self._calls.setdefault(fragment.index, _Call())
        if self._keeps and fragment.model_extra:
            call.fields.update(fragment.model_extra)
        function = fragment.function
        if call.block < 0:
            if fragment.id or function.name or not call.name:
                call.id = _grown(call.id, fragment.id)
                call.name = _grown(call.name, function.name)
                call.waiting += function.arguments or ""
                return
            yield from self._begin(call)
        if function.arguments:
            yield ToolCallDelta(index=call.block, arguments=function.arguments)

    def _begin(self, call: _Call) -> Iterator[Chunk]:
        """Begin the block of a tool call and pass on the arguments that waited."""
        if not call.name:
            raise LlmError(
                LlmFailure(message="a tool call began without a name", code="MALFORMED_RESPONSE")
            )
        call.block = self._next
        self._next += 1
        yield BlockStart(
            index=call.block,
            kind="tool-call",
            call_id=call.id or f"call_{uuid.uuid4().hex[:12]}",
            name=call.name,
        )
        if call.waiting:
            yield ToolCallDelta(index=call.block, arguments=call.waiting)
            call.waiting = ""

    def _begin_waiting(self) -> Iterator[Chunk]:
        """Begin the block of every tool call that has none yet."""
        for _, call in sorted(self._calls.items()):
            if call.block < 0:
                yield from self._begin(call)

    def _close(self) -> Iterator[Chunk]:
        """End the block of text or reasoning that is open, if any."""
        if self._open is None:
            return
        index, kind = self._open
        self._open = None
        state: dict[str, JsonValue] | None = None
        if kind == "reasoning":
            state = {"adapter": self._adapter}
        yield BlockEnd(index=index, replay_state=state)


def _usage(raw: _Usage, *, google: bool = False) -> Usage:
    cached = raw.prompt_cache_hit_tokens
    if cached is None and raw.prompt_tokens_details is not None:
        cached = raw.prompt_tokens_details.cached_tokens
    cached = cached or 0
    output = raw.completion_tokens
    if google and raw.total_tokens is not None and raw.prompt_tokens > 0:
        # A Gemini total may include thinking absent from completion_tokens.
        # Prompt tokens already include cache hits.
        output = max(output, raw.total_tokens - raw.prompt_tokens)
    return Usage(
        input_tokens=max(raw.prompt_tokens - cached, 0),
        output_tokens=output,
        cache_read_tokens=cached,
    )


def _refusal(response: httpx.Response) -> LlmFailure:
    """Turn a response that is not a stream into a failure."""
    status = response.status_code
    code = _STATUS_CODES.get(status) or ("SERVER" if status >= 500 else f"HTTP_{status}")
    text = response.text
    message = text or f"HTTP {status} {response.reason_phrase}"
    try:
        error = _ErrorBody.model_validate_json(error_body(text)).error
    except ValidationError:
        pass
    else:
        message = error.message
        lowered = message.lower()
        if billing_error(error.code, message):
            code = "QUOTA"
        elif "api key not valid" in lowered or "invalid api key" in lowered:
            code = "AUTH"
        elif over_window(error.code, message):
            code = "CONTEXT_WINDOW_EXCEEDED"
    if status == 429 and billing_error(None, message):
        code = "QUOTA"
    if status == 413 or (code != "QUOTA" and over_window(None, message)):
        code = "CONTEXT_WINDOW_EXCEEDED"
    return LlmFailure(
        message=message,
        code=code,
        status=status,
        retry_after_ms=retry_after_ms(response),
        request_id=response.headers.get("x-request-id"),
    )


def _listed(content: bytes) -> list[str]:
    """Return the ids of the models in a list that a service sent.

    Raises:
        LlmError: What it sent is no list of models.
    """
    try:
        listing = _Listing.model_validate_json(content)
    except ValidationError as error:
        problem = error.errors()[0]["msg"]
        raise LlmError(
            LlmFailure(
                message=f"the service sent a list of models that cannot be read: {problem}",
                code="MALFORMED_RESPONSE",
            )
        ) from None
    return [model.id for model in listing.data]


class OpenAIChat:
    """Talks to one service that speaks the Chat Completions protocol.

    Args:
        config: Where the service is and how to talk to it.
        transport: The transport of the HTTP client, for tests. A request that
            goes to it goes through no proxy.
        secret: A key to send instead of the one that would be looked for: one
            that is checked before it is stored. It is held by this object and
            nowhere else.
    """

    __slots__ = ("_client", "_config", "_given")

    def __init__(
        self,
        config: Config,
        *,
        transport: httpx.AsyncBaseTransport | None = None,
        secret: str | None = None,
    ) -> None:
        self._config = config
        self._given = trimmed(secret or "") or None
        self._client = httpx.AsyncClient(
            base_url=config.base_url,
            headers=config.headers,
            timeout=httpx.Timeout(config.connect_timeout_seconds, read=None),
            transport=transport,
            **http_options(config.base_url, os.environ, transport),
        )

    @property
    def reasoning_style(self) -> Literal["deepseek", "openai", "none"]:
        """How the service is told how much to reason."""
        return self._config.reasoning_style

    async def aclose(self) -> None:
        """Close the connections to the service."""
        await self._client.aclose()

    def takes_pictures(self, model: str) -> bool:
        """Whether this model accepts images as input."""
        return _sees(self._config, model)

    async def stream(self, request: LlmRequest) -> AsyncIterator[Chunk]:
        """Yield the chunks of the reply to ``request``.

        Raises:
            LlmError: The key is missing, the service could not be reached or
                refused, or its reply cannot be read.
        """
        secret = await secret_of(self._config, self._given)
        headers = {} if secret is None else {"Authorization": f"Bearer {secret}"}
        body = build_body(request, self._config)
        translator = _Translator(
            self._config.provider, keeps_call_fields=self._config.tool_call_fields
        )
        failure: LlmFailure | None = None
        try:
            async with self._client.stream(
                "POST", "chat/completions", json=body, headers=headers
            ) as response:
                if response.status_code != 200:
                    await response.aread()
                    raise LlmError(_refusal(response))
                async for data in events(response.aiter_lines()):
                    if data == "[DONE]":
                        break
                    for chunk in translator.feed(data):
                        yield chunk
            for chunk in translator.finish():
                yield chunk
        except (httpx.RequestError, LlmError) as error:
            failure = failure_of(error, secret)
        if failure is not None:
            # Raised out here, so that the error that was caught is not held on to. Its text
            # may hold the key, and so may that of its cause.
            raise LlmError(failure)

    async def models(self) -> list[str]:
        """Return the ids of the models that the service lists, as a request takes them.

        The list is asked for with the key, as a reply is. So an answer says
        that the service is there, and that it takes the key if it is one
        that shows its list to nobody else.

        Raises:
            LlmError: The key is missing, the service could not be reached or
                refused, or what it answered is no list of models.
        """
        ids = await self._got("models", _listed)
        return [id.removeprefix(self._config.listed_prefix) for id in ids]

    async def balance(self) -> Balance:
        """Return how much money the account of the key has left, as a service of DeepSeek says.

        Raises:
            LlmError: The key is missing, the service could not be reached or
                refused, or what it answered is no balance.
        """
        return await self._got("user/balance", _balance)

    async def _got(self, path: str, read: Callable[[bytes], _T]) -> _T:
        """Return what the service answers to a GET of a path, asked with the key, as read.

        Raises:
            LlmError: The key is missing, the service could not be reached or
                refused, or what it answered cannot be read.
        """
        secret = await secret_of(self._config, self._given)
        headers = {} if secret is None else {"Authorization": f"Bearer {secret}"}
        timeout = httpx.Timeout(self._config.connect_timeout_seconds, read=_LIST_SECONDS)
        try:
            response = await self._client.get(path, headers=headers, timeout=timeout)
            if response.status_code != 200:
                raise LlmError(_refusal(response))
            return read(response.content)
        except (httpx.RequestError, LlmError) as error:
            failure = failure_of(error, secret)
        # Raised out here, as a failure of a reply is.
        raise LlmError(failure)


def apply(ctx: Context, config: Config) -> None:
    """Register an adapter for the service of ``config``."""
    adapter = OpenAIChat(config)
    ctx.effect(lambda: adapter.aclose)
    ctx.use(LLM).adapters.add(ctx, config.provider, adapter)

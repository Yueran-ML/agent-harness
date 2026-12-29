"""Values of the script language and metered copies and textual representations.

Allocation estimates are a deterministic budget, not measured Python heap/RSS sizes:
None/bool 8; int 32 plus its magnitude bytes; float 24; str 64 plus 4 per character;
list/tuple 64 plus 8 per slot; dict 64 plus 16 per pair; language wrappers 64.
Containers count only their slots. Conversion expands and charges each occurrence,
including repeated references; the active path identifies cycles without recursion.
"""

from __future__ import annotations

import ast
import asyncio
import math
from collections.abc import Awaitable, Callable, Iterator, Mapping, Sequence
from dataclasses import dataclass
from typing import Protocol, cast

from pydantic import JsonValue

from .errors import ScriptError, ScriptLimit, Where


@dataclass(frozen=True, slots=True)
class Limits:
    """Deterministic limits shared by every script of one run."""

    steps: int = 20_000_000
    yield_every: int = 10_000
    depth: int = 32
    string: int = 4 * 1024 * 1024
    items: int = 200_000
    digits: int = 4300
    allocation: int = 512 * 1024 * 1024


class Caller(Protocol):
    """What a builtin, method or primitive may ask of its interpreter."""

    @property
    def limits(self) -> Limits:
        """The bounds of this run."""
        ...

    async def call(
        self,
        function: object,
        args: Sequence[object],
        kwargs: Mapping[str, object],
        where: Where,
    ) -> object:
        """Call a script function or one of the language's native wrappers."""
        ...

    def charge(self, size: int, where: Where) -> None:
        """Reserve allocation before creating or growing a value."""
        ...

    def checked(self, value: object, where: Where) -> object:
        """Check immediate sizes without recursively traversing the value."""
        ...

    async def work(self, units: int, where: Where) -> None:
        """Reserve work and yield at the interpreter's deterministic intervals."""
        ...

    def log(self, text: str) -> None:
        """Append text to the run's log."""
        ...


Native = Callable[[Caller, tuple[object, ...], dict[str, object], Where], Awaitable[object]]


@dataclass(frozen=True, slots=True, eq=False)
class Builtin:
    """A named operation that the language deliberately makes callable."""

    name: str
    call: Native


@dataclass(frozen=True, slots=True, eq=False)
class TypeValue:
    """One of the seven constructors, also accepted by isinstance."""

    name: str
    python: type
    call: Native


@dataclass(frozen=True, slots=True, eq=False)
class BoundMethod:
    """A table-selected method whose call receives the receiver first."""

    receiver: object
    name: str
    call: Native


@dataclass(eq=False, slots=True)
class Function:
    """A def, async def or lambda; the interpreter owns its opaque closure."""

    name: str
    node: ast.FunctionDef | ast.AsyncFunctionDef | ast.Lambda
    is_async: bool
    defaults: tuple[object, ...]
    kw_defaults: dict[str, object]
    closure: object
    snapshot: dict[str, object]
    where: Where

    def positional(self) -> int:
        """Count positional parameters, or three for a variadic stage callback."""
        args = self.node.args
        return 3 if args.vararg is not None else len(args.posonlyargs) + len(args.args)


@dataclass(eq=False, slots=True)
class Pending:
    """An async call that its interpreter or scheduler may begin exactly once."""

    label: str
    begin: Callable[[], Awaitable[object]]
    where: Where
    started: bool = False


@dataclass(eq=False, slots=True)
class TaskValue:
    """A started call with an opaque, repeatedly joinable scheduler handle."""

    label: str
    handle: object


@dataclass(eq=False, slots=True)
class BudgetValue:
    """The recorded total and a callback for the script's delivered spending."""

    total: int | None
    spent_now: Callable[[], int]


_NAMES: Mapping[type, str] = {
    type(None): "NoneType",
    bool: "bool",
    int: "int",
    float: "float",
    str: "str",
    list: "list",
    tuple: "tuple",
    dict: "dict",
    Function: "function",
    Builtin: "builtin",
    TypeValue: "type",
    BoundMethod: "method",
    Pending: "pending",
    TaskValue: "task",
    BudgetValue: "budget",
}


def type_name(value: object) -> str:
    """Name a value without invoking any value-supplied conversion method."""
    kind = type(value)
    return _NAMES.get(kind, kind.__name__)


def is_callable(value: object) -> bool:
    """Recognize the four callable language values, never arbitrary Python objects."""
    return type(value) in (Function, Builtin, TypeValue, BoundMethod)


def size_of(value: object) -> int:
    """Estimate immediate allocation in O(1), never visiting children."""
    kind = type(value)
    if value is None or kind is bool:
        return 8
    if kind is int:
        return 32 + (cast(int, value).bit_length() + 7) // 8
    if kind is float:
        return 24
    if kind is str:
        return 64 + 4 * len(cast(str, value))
    if kind in (list, tuple):
        return 64 + 8 * len(cast(Sequence[object], value))
    if kind is dict:
        return 64 + 16 * len(cast(dict[object, object], value))
    return 64


async def _string_work(caller: Caller, text: str, where: Where) -> None:
    for start in range(0, len(text), 4096):
        await caller.work((min(4096, len(text) - start) + 255) // 256, where)


def require_result(value: object, where: Where) -> None:
    """A pending call must be awaited before its result is used."""
    if isinstance(value, Pending | TaskValue):
        raise ScriptError(
            "TypeError",
            f"{value.label} is a {type_name(value)} call. Use await to get its result.",
            value.where if isinstance(value, Pending) else where,
        )


def _not_data(value: object, where: Where) -> ScriptError:
    require_result(value, where)
    return ScriptError("TypeError", f"{type_name(value)} is not data that JSON can hold", where)


@dataclass(slots=True)
class _CopyFrame:
    source: object
    entries: Iterator[tuple[object, object]]
    target: list[JsonValue] | dict[str, JsonValue]


async def _put(
    caller: Caller,
    target: list[JsonValue] | dict[str, JsonValue],
    key: str | None,
    value: JsonValue,
    where: Where,
    *,
    root: bool,
) -> None:
    if isinstance(target, dict):
        # Imported at call time because operators use the conversion helpers in this module.
        from .operators import mapping_set

        await mapping_set(caller, cast(dict[object, object], target), key, value, where)
        return
    if not root:
        # Charge slots as they are stored: a source list can grow while work yields.
        if len(target) >= caller.limits.items:
            raise ScriptLimit("items", str(caller.limits.items), where)
        caller.charge(8, where)
    target.append(value)


def _next(entries: Iterator[tuple[object, object]], where: Where) -> tuple[object, object] | None:
    try:
        return next(entries, None)
    except RuntimeError as error:
        # Another script task can mutate a dict while metered traversal yields.
        raise ScriptError("ValueError", str(error), where) from error


async def _data(caller: Caller, value: object, where: Where) -> JsonValue:
    root: list[JsonValue] = []
    target: list[JsonValue] | dict[str, JsonValue] = root
    key: str | None = None
    frames: list[_CopyFrame] = []
    active: set[int] = set()
    while True:
        await caller.work(1, where)  # The value; edges are charged by the frame below.
        caller.checked(value, where)
        kind = type(value)
        if kind in (list, tuple, dict):
            identity = id(value)  # Active-path identity detects cycles, not shared DAG nodes.
            if identity in active:
                raise ScriptError("TypeError", "a cycle is not data that JSON can hold", where)
            caller.charge(64, where)  # Empty container; _put owns each destination slot.
            active.add(identity)
            if kind is dict:
                copied: dict[str, JsonValue] = {}
                await _put(caller, target, key, copied, where, root=target is root)
                frames.append(
                    _CopyFrame(value, iter(cast(dict[object, object], value).items()), copied)
                )
            else:
                copied_list: list[JsonValue] = []
                await _put(caller, target, key, copied_list, where, root=target is root)
                frames.append(
                    _CopyFrame(value, iter(enumerate(cast(Sequence[object], value))), copied_list)
                )
        else:
            if value is None or kind in (bool, int, str):
                scalar = cast(JsonValue, value)
            elif kind is float and math.isfinite(cast(float, value)):
                scalar = cast(float, value)
            else:
                raise _not_data(value, where)
            caller.charge(size_of(value), where)
            if kind is str:
                await _string_work(caller, cast(str, value), where)
            await _put(caller, target, key, scalar, where, root=target is root)

        while frames:
            frame = frames[-1]
            entry = _next(frame.entries, where)
            if entry is None:
                await caller.work(1, where)
                active.remove(id(frame.source))
                frames.pop()
                continue
            await caller.work(1, where)
            item_key, value = entry
            target = frame.target
            key = None
            if isinstance(target, dict):
                await caller.work(1, where)
                if type(item_key) is not str:
                    raise ScriptError(
                        "TypeError",
                        f"JSON object keys must be strings, got {type_name(item_key)}",
                        where,
                    )
                key = item_key
                caller.checked(key, where)
                caller.charge(size_of(key), where)
                await _string_work(caller, key, where)
            break
        else:
            return root[0]


async def to_data(caller: Caller, value: object, where: Where) -> JsonValue:
    """Copy JSON data with tuples as lists, metering every expanded occurrence."""
    return await _data(caller, value, where)


async def from_data(caller: Caller, value: JsonValue, where: Where) -> object:
    """Give a script its own containers, independent of the caller's input."""
    return await _data(caller, value, where)


class _Text:
    """A bounded, incrementally charged string whose pieces are all small."""

    def __init__(self, caller: Caller, where: Where) -> None:
        self.caller = caller
        self.where = where
        self.parts: list[str] = []
        self.length = 0
        caller.charge(size_of(""), where)

    async def append(self, text: str) -> None:
        length = self.length + len(text)
        if length > self.caller.limits.string:
            raise ScriptLimit("string", str(self.caller.limits.string), self.where)
        # Check the whole growth before allocating even the first slice.
        self.caller.charge(4 * len(text), self.where)
        self.length = length
        for start in range(0, len(text), 4096):
            count = min(4096, len(text) - start)
            await self.caller.work((count + 255) // 256, self.where)
            self.parts.append(text[start : start + count])

    async def finish(self) -> str:
        # Final materialization is bounded and already reserved. A cancelled worker can
        # finish this copy, but owns only these text pieces and no script containers.
        if self.length > 4096:
            return await asyncio.to_thread("".join, self.parts)
        return "".join(self.parts)


async def _quoted(output: _Text, text: str) -> None:
    single = False
    double = False
    for start in range(0, len(text), 4096):
        count = min(4096, len(text) - start)
        await output.caller.work((count + 255) // 256, output.where)
        chunk = text[start : start + count]
        single = single or "'" in chunk
        double = double or '"' in chunk
    quote = '"' if single and not double else "'"
    await output.append(quote)
    for start in range(0, len(text), 256):
        await output.caller.work(1, output.where)
        escaped: list[str] = []
        for char in text[start : start + 256]:
            if char == quote or char == "\\":
                escaped.append("\\" + char)
            elif char == "\t":
                escaped.append("\\t")
            elif char == "\n":
                escaped.append("\\n")
            elif char == "\r":
                escaped.append("\\r")
            elif char.isprintable():
                escaped.append(char)
            else:
                code = ord(char)
                if code < 256:
                    escaped.append(f"\\x{code:02x}")
                elif code < 65536:
                    escaped.append(f"\\u{code:04x}")
                else:
                    escaped.append(f"\\U{code:08x}")
        await output.append("".join(escaped))
    await output.append(quote)


async def _integer(output: _Text, value: int) -> None:
    # A conservative decimal digit-product reservation precedes magnitude/division work.
    digits = value.bit_length() * 30103 // 100000 + 1
    await output.caller.work(digits * digits, output.where)
    if value < 0:
        await output.append("-")
        value = -value
    parts: list[str] = []
    base = 10**256
    while value >= base:
        await output.caller.work(1, output.where)
        value, tail = divmod(value, base)
        parts.append(f"{tail:0256d}")
    await output.append(str(value))
    for part in reversed(parts):
        await output.append(part)


async def _symbol(output: _Text, value: object) -> None:
    require_result(value, output.where)
    if isinstance(value, Function):
        prefix, name = "<function ", value.name
    elif isinstance(value, Builtin):
        prefix, name = "<builtin ", value.name
    elif isinstance(value, TypeValue):
        prefix, name = "<type ", value.name
    elif isinstance(value, BoundMethod):
        prefix, name = "<bound method ", value.name
    elif isinstance(value, BudgetValue):
        await output.append("<budget>")
        return
    else:
        raise ScriptError("TypeError", f"{type_name(value)} is not a script value", output.where)
    await output.append(prefix)
    await output.append(name)
    await output.append(">")


@dataclass(slots=True)
class _ReprFrame:
    source: object
    entries: Iterator[tuple[object, object]]
    closing: str
    mapping: bool
    first: bool = True
    value: object = None
    after_key: bool = False


async def _representation(caller: Caller, value: object, where: Where, *, plain: bool) -> str:
    output = _Text(caller, where)
    frames: list[_ReprFrame] = []
    active: set[int] = set()
    while True:
        await caller.work(1, where)
        caller.checked(value, where)
        kind = type(value)
        if kind in (list, tuple, dict):
            identity = id(value)
            if identity in active:
                raise ScriptError("TypeError", "a cycle has no script representation", where)
            active.add(identity)
            if kind is dict:
                await output.append("{")
                entries = iter(cast(dict[object, object], value).items())
                frame = _ReprFrame(value, entries, "}", True)
            else:
                sequence = cast(Sequence[object], value)
                await output.append("[" if kind is list else "(")
                closing = "]" if kind is list else (",)" if len(sequence) == 1 else ")")
                frame = _ReprFrame(value, iter(enumerate(sequence)), closing, False)
            frames.append(frame)
        elif kind is str:
            if plain and not frames:
                await output.append(cast(str, value))
            else:
                await _quoted(output, cast(str, value))
        elif kind is int:
            await _integer(output, cast(int, value))
        elif value is None or kind in (bool, float):
            await output.append(str(value))
        else:
            await _symbol(output, value)

        while frames:
            frame = frames[-1]
            if frame.after_key:
                frame.after_key = False
                await output.append(": ")
                await caller.work(1, where)
                value = frame.value
                break
            entry = _next(frame.entries, where)
            if entry is None:
                await caller.work(1, where)
                await output.append(frame.closing)
                active.remove(id(frame.source))
                frames.pop()
                continue
            await caller.work(1, where)
            if not frame.first:
                await output.append(", ")
            frame.first = False
            item_key, item_value = entry
            if frame.mapping:
                frame.value = item_value
                frame.after_key = True
                value = item_key
            else:
                value = item_value
            break
        else:
            return await output.finish()


async def text_of(caller: Caller, value: object, where: Where) -> str:
    """Render str(value) without native recursive container/string expansion."""
    return await _representation(caller, value, where, plain=True)


async def repr_of(caller: Caller, value: object, where: Where) -> str:
    """Render repr(value), rejecting cycles and metering every expanded edge."""
    return await _representation(caller, value, where, plain=False)

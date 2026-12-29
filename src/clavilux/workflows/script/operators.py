"""Metered script operators, comparisons, formatting and dictionary key access.

The spec's native batches are 4096 characters and 1024 entries. Python dict cannot
split one key's hash or a collision chain, so those indivisible operations have
the same additional bound. Native hashes here measure collision work only; they
are neither script values nor persistent identities. No script dict is mutated
from a worker that could outlive cancellation.

Reservation estimates (allocation budgets, not measured RSS):
    integer digits    bit_length * 30103 // 100000 + 1
    integer storage   32 + ceil(predicted bits / 8)
    format output     preview at precision <=128 + precision growth + one carry
    general format    precision + 8 when precision >128 (fixed/exponent switch)
    grouping padding  one extra separator past the requested width

The batch rule concerns script-controlled traversal/comparison. CPython allocator
resizes and tombstone scans are additionally bounded by items/allocation limits,
but cannot be split while preserving the public native list/dict representation.
Large immutable joins/format results run in a worker after reservation; cancellation
can leave that bounded worker finishing its own output, never changing a script value.
"""

from __future__ import annotations

import ast
import asyncio
import contextlib
import math
import operator
from collections.abc import AsyncGenerator, Callable, Generator, Iterator, Mapping, Sequence
from dataclasses import dataclass
from typing import Any, Literal, cast

from .errors import ErrorKind, ScriptError, ScriptLimit, Where
from .values import (
    BoundMethod,
    BudgetValue,
    Builtin,
    Caller,
    Function,
    Pending,
    TaskValue,
    TypeValue,
    repr_of,
    size_of,
    text_of,
    type_name,
)

_NUMBERS = (int, bool, float)
_VALUES = (
    type(None),
    bool,
    int,
    float,
    str,
    list,
    tuple,
    dict,
    Function,
    Builtin,
    TypeValue,
    BoundMethod,
    Pending,
    TaskValue,
    BudgetValue,
)
_BINARY: Mapping[type[ast.operator], Callable[[Any, Any], Any]] = {
    ast.Add: operator.add,
    ast.Sub: operator.sub,
    ast.Mult: operator.mul,
    ast.Div: lambda a, b: a / b,
    ast.FloorDiv: lambda a, b: a // b,
    ast.Mod: operator.mod,
    ast.Pow: lambda a, b: a**b,
    ast.LShift: lambda a, b: a << b,
    ast.RShift: lambda a, b: a >> b,
    ast.BitAnd: lambda a, b: a & b,
    ast.BitOr: lambda a, b: a | b,
    ast.BitXor: lambda a, b: a ^ b,
}
_ORDER: Mapping[type[ast.cmpop], Callable[[Any, Any], bool]] = {
    ast.Lt: operator.lt,
    ast.LtE: operator.le,
    ast.Gt: operator.gt,
    ast.GtE: operator.ge,
}


@contextlib.contextmanager
def _errors(where: Where) -> Generator[None]:
    try:
        yield
    except (TypeError, ValueError, KeyError, IndexError, ZeroDivisionError, OverflowError) as error:
        raise ScriptError(cast(ErrorKind, type(error).__name__), str(error), where) from error
    except RecursionError as error:
        raise ScriptLimit("depth", "native recursion", where) from error
    except MemoryError as error:
        raise ScriptLimit("allocation", "native allocation", where) from error


def _known(value: object, where: Where) -> None:
    if type(value) not in _VALUES:
        raise ScriptError("TypeError", f"{type_name(value)} is not a script value", where)


def _bound(caller: Caller, amount: int, kind: Literal["string", "items"], where: Where) -> None:
    maximum = caller.limits.string if kind == "string" else caller.limits.items
    if amount > maximum:
        raise ScriptLimit(kind, str(maximum), where)


def _digits(value: int) -> int:
    return value.bit_length() * 30103 // 100000 + 1


async def _numeric_work(caller: Caller, left: object, right: object, where: Where) -> None:
    a = _digits(cast(int, left)) if type(left) in (int, bool) else 1
    b = _digits(cast(int, right)) if type(right) in (int, bool) else 1
    await caller.work(a * b, where)


def _integer_room(caller: Caller, bits: int, where: Where) -> None:
    if bits > math.ceil(caller.limits.digits * math.log2(10)) + 1:
        raise ScriptLimit("digits", str(caller.limits.digits), where)
    caller.charge(32 + (bits + 7) // 8, where)


class _Output:
    def __init__(self, caller: Caller, where: Where) -> None:
        self.caller, self.where = caller, where
        self.parts: list[str] = []
        self.length = 0
        caller.charge(size_of(""), where)

    async def add(self, value: str) -> None:
        _bound(self.caller, self.length + len(value), "string", self.where)
        self.caller.charge(4 * len(value), self.where)
        self.length += len(value)
        for start in range(0, len(value), 4096):
            size = min(4096, len(value) - start)
            await self.caller.work((size + 255) // 256, self.where)
            self.parts.append(value[start : start + size])

    async def finish(self) -> str:
        if self.length > 4096:
            return await asyncio.to_thread("".join, self.parts)
        return "".join(self.parts)


async def _text_equal(caller: Caller, a: str, b: str, where: Where) -> bool:
    if len(a) != len(b):
        return False
    for start in range(0, len(a), 4096):
        size = min(4096, len(a) - start)
        await caller.work((size + 255) // 256, where)
        if a[start : start + size] != b[start : start + size]:
            return False
    return True


@dataclass(slots=True)
class _Pairs:
    a: object
    b: object
    entries: Iterator[tuple[object, object]]
    mapping: bool


async def _equal(
    caller: Caller, a: object, b: object, where: Where, *, member: bool = False
) -> bool:
    frames: list[_Pairs] = []
    active_a: set[int] = set()
    active_b: set[int] = set()
    while True:
        await caller.work(1, where)
        _known(a, where)
        _known(b, where)
        caller.checked(a, where)
        caller.checked(b, where)
        ta, tb = type(a), type(b)
        container = ta in (list, tuple, dict)
        if container and ta is tb:
            if id(a) in active_a or id(b) in active_b:
                raise ScriptError("TypeError", "a cycle cannot be compared", where)
            aa, bb = cast(Sequence[object], a), cast(Sequence[object], b)
            if len(aa) != len(bb):
                return False
            active_a.add(id(a))
            active_b.add(id(b))
            if ta is dict:
                entries = iter(cast(dict[object, object], a).items())
            else:
                entries = iter(zip(aa, bb, strict=False))
            frames.append(_Pairs(a, b, entries, ta is dict))
        elif member and a is b:
            pass  # Python containers use identity before equality for scalar members (NaN).
        elif ta is str and tb is str:
            if not await _text_equal(caller, cast(str, a), cast(str, b), where):
                return False
        elif ta in _NUMBERS and tb in _NUMBERS:
            await _numeric_work(caller, a, b, where)
            if a != b:
                return False
        elif a is not b:
            return False

        while frames:
            frame = frames[-1]
            try:
                pair = next(frame.entries, None)
            except RuntimeError as error:
                raise ScriptError("ValueError", str(error), where) from error
            await caller.work(1, where)
            if pair is None:
                active_a.remove(id(frame.a))
                active_b.remove(id(frame.b))
                frames.pop()
                continue
            a, b = pair
            if frame.mapping:
                found, _, other = await _find(caller, cast(dict[object, object], frame.b), a, where)
                if not found:
                    return False
                a, b = b, other
            member = True
            break
        else:
            return True


@dataclass(frozen=True, slots=True)
class _KeyCost:
    entries: int
    characters: int


async def _key(caller: Caller, key: object, where: Where) -> _KeyCost:
    pending: list[object] = [key]
    entries = characters = 0
    while pending:
        value = pending.pop()
        entries += 1
        await caller.work(1, where)
        caller.checked(value, where)
        kind = type(value)
        if kind is tuple:
            values = cast(tuple[object, ...], value)
            if entries + len(values) + len(pending) > 1024:
                raise ScriptLimit(
                    "steps", "dictionary key exceeds one native batch (1024 entries)", where
                )
            pending.extend(reversed(values))
        elif kind is str:
            characters += len(cast(str, value))
            await caller.work((len(cast(str, value)) + 255) // 256, where)
        elif kind in (int, bool):
            characters += (cast(int, value).bit_length() + 7) // 8
            await caller.work(_digits(cast(int, value)), where)
        elif value is not None and kind is not float:
            raise ScriptError("TypeError", f"{type_name(value)} is not a dictionary key", where)
        if characters > 4096:
            raise ScriptLimit(
                "steps", "dictionary key exceeds one native batch (4096 characters)", where
            )
    return _KeyCost(entries, characters)


async def keyed(caller: Caller, key: object, where: Where) -> object:
    """Check a key before any indivisible Python hash or dict collision operation."""
    await _key(caller, key, where)
    return key


def _items(mapping: dict[object, object], where: Where) -> Iterator[tuple[object, object]]:
    try:
        yield from mapping.items()
    except RuntimeError as error:
        raise ScriptError("ValueError", str(error), where) from error


def _scalar_key(key: object) -> bool:
    # Only exact native strings and small integers take this path. Large numbers
    # with adversarial collisions and composite keys stay on the metered path.
    return type(key) is str or (type(key) is int and key.bit_length() <= 53)


async def _find(
    caller: Caller, mapping: dict[object, object], key: object, where: Where
) -> tuple[bool, object, object]:
    await keyed(caller, key, where)
    if _scalar_key(key):
        try:
            return True, key, mapping[key]
        except KeyError:
            return False, None, None
    for old, value in _items(mapping, where):
        await caller.work(1, where)
        if await _equal(caller, old, key, where, member=True):
            return True, old, value
    return False, None, None


async def _native_key(
    caller: Caller, mapping: dict[object, object], key: object, where: Where
) -> None:
    cost = await _key(caller, key, where)
    if _scalar_key(key):
        return
    code = hash(key)
    entries, characters = cost.entries, cost.characters
    for old, _ in _items(mapping, where):
        old_cost = await _key(caller, old, where)
        if hash(old) == code and old is not key:
            entries += cost.entries + old_cost.entries
            characters += cost.characters + old_cost.characters
            await caller.work(
                cost.entries
                + old_cost.entries
                + (cost.characters + old_cost.characters + 255) // 256,
                where,
            )
            if entries > 1024 or characters > 4096:
                raise ScriptLimit("steps", "dictionary collisions exceed one native batch", where)


@dataclass(slots=True)
class _Writer:
    mapping: dict[object, object]
    lock: asyncio.Lock
    users: int = 0


_WRITERS: dict[int, _Writer] = {}


@contextlib.asynccontextmanager
async def _writing(mapping: dict[object, object]) -> AsyncGenerator[None]:
    identity = id(mapping)
    held = _WRITERS.get(identity)
    if held is None:
        held = _Writer(mapping, asyncio.Lock())
        _WRITERS[identity] = held
    held.users += 1
    try:
        async with held.lock:
            yield
    finally:
        held.users -= 1
        if held.users == 0:
            del _WRITERS[identity]


async def mapping_get(
    caller: Caller, mapping: dict[object, object], key: object, where: Where
) -> object:
    """Find a dictionary item without native recursive tuple equality."""
    with _errors(where):
        found, _, value = await _find(caller, mapping, key, where)
        if found:
            return value
        raise ScriptError("KeyError", await repr_of(caller, key, where), where)


async def mapping_set(
    caller: Caller, mapping: dict[object, object], key: object, value: object, where: Where
) -> None:
    """Store an item after bounded key work; own only a newly inserted slot."""
    with _errors(where):
        async with _writing(mapping):
            found, existing, _ = await _find(caller, mapping, key, where)
            target = existing if found else key
            await _native_key(caller, mapping, target, where)
            if not found:
                _bound(caller, len(mapping) + 1, "items", where)
                caller.charge(16, where)
            mapping[target] = value


async def mapping_setdefault(
    caller: Caller, mapping: dict[object, object], key: object, default: object, where: Where
) -> object:
    """Return or insert one item while holding the same lease as every dictionary writer."""
    with _errors(where):
        async with _writing(mapping):
            found, _, value = await _find(caller, mapping, key, where)
            if found:
                return value
            await _native_key(caller, mapping, key, where)
            _bound(caller, len(mapping) + 1, "items", where)
            caller.charge(16, where)
            mapping[key] = default
            return default


async def mapping_delete(
    caller: Caller, mapping: dict[object, object], key: object, where: Where
) -> object:
    """Delete and return a dictionary item after bounded lookup and collision work."""
    with _errors(where):
        async with _writing(mapping):
            found, existing, value = await _find(caller, mapping, key, where)
            if not found:
                raise ScriptError("KeyError", await repr_of(caller, key, where), where)
            await _native_key(caller, mapping, existing, where)
            del mapping[existing]
            return value


async def mapping_clear(caller: Caller, mapping: dict[object, object], where: Where) -> None:
    """Clear a dictionary in bounded batches serialized with all other script writes."""
    with _errors(where):
        async with _writing(mapping):
            while mapping:
                await caller.work(1, where)
                mapping.popitem()


async def mapping_popitem(
    caller: Caller, mapping: dict[object, object], where: Where
) -> tuple[object, object]:
    """Pop the last pair under the same write lease used by set and delete."""
    with _errors(where):
        async with _writing(mapping):
            await caller.work(1, where)
            if not mapping:
                raise ScriptError("KeyError", "popitem(): dictionary is empty", where)
            caller.charge(80, where)  # The returned two-slot tuple.
            return mapping.popitem()


async def unary(caller: Caller, op: ast.unaryop, value: object, where: Where) -> object:
    """Apply a unary operator with immediate size and work reservations."""
    with _errors(where):
        _known(value, where)
        caller.checked(value, where)
        await caller.work(1, where)
        if isinstance(op, ast.Not):
            caller.charge(8, where)
            return not value
        if type(value) not in _NUMBERS:
            raise ScriptError(
                "TypeError", f"unary {type(op).__name__} does not take {type_name(value)}", where
            )
        await _numeric_work(caller, value, value, where)
        if type(value) in (int, bool):
            _integer_room(caller, cast(int, value).bit_length() + 1, where)
        else:
            caller.charge(24, where)
        operations: Mapping[type[ast.unaryop], Callable[[Any], object]] = {
            ast.UAdd: operator.pos,
            ast.USub: operator.neg,
            ast.Invert: operator.invert,
        }
        operation = operations.get(type(op))
        if operation is None:
            raise ScriptError("TypeError", "unknown unary operator", where)
        if type(value) is bool:
            # A script reads ~True as Python 3.11 does, as ~1; 3.12 deprecates ~ on a bool.
            value = int(value)
        return caller.checked(operation(cast(Any, value)), where)


async def _number(caller: Caller, op: ast.operator, a: object, b: object, where: Where) -> object:
    if type(a) not in _NUMBERS or type(b) not in _NUMBERS:
        raise ScriptError(
            "TypeError",
            f"{type(op).__name__} does not take {type_name(a)} and {type_name(b)}",
            where,
        )
    await _numeric_work(caller, a, b, where)
    operation = _BINARY.get(type(op))
    if operation is None:
        raise ScriptError("TypeError", "unknown binary operator", where)
    integers = type(a) in (int, bool) and type(b) in (int, bool)
    floating = (
        not integers or isinstance(op, ast.Div) or (isinstance(op, ast.Pow) and cast(Any, b) < 0)
    )
    if floating:
        caller.charge(24, where)
    elif (
        type(a) is bool and type(b) is bool and isinstance(op, ast.BitAnd | ast.BitOr | ast.BitXor)
    ):
        caller.charge(8, where)
    else:
        x, y = cast(int, a), cast(int, b)
        bits = max(x.bit_length(), y.bit_length()) + 1
        if isinstance(op, ast.Mult):
            bits = x.bit_length() + y.bit_length()
        elif isinstance(op, ast.Pow):
            if abs(x) < 2:
                bits = 1
            else:
                maximum = math.ceil(caller.limits.digits * math.log2(10)) + 1
                if y > maximum:
                    raise ScriptLimit("digits", str(caller.limits.digits), where)
                bits = math.ceil(math.log2(abs(x)) * max(0, y)) + 1
        elif isinstance(op, ast.LShift):
            bits = x.bit_length() + max(0, y) if x else 0
        elif isinstance(op, ast.RShift):
            bits = x.bit_length()
        _integer_room(caller, bits, where)
    result: object = operation(a, b)
    if type(result) is complex:
        raise ScriptError("TypeError", "complex numbers are not script values", where)
    return caller.checked(result, where)


async def _joined(caller: Caller, a: object, b: object, where: Where) -> object:
    if type(a) is str:
        left, right = a, cast(str, b)
        _bound(caller, len(left) + len(right), "string", where)
        output = _Output(caller, where)
        await output.add(left)
        await output.add(right)
        return await output.finish()
    left_seq, right_seq = cast(Sequence[object], a), cast(Sequence[object], b)
    _bound(caller, len(left_seq) + len(right_seq), "items", where)
    caller.charge(64, where)
    result: list[object] = []
    for source in (left_seq, right_seq):
        length = len(source)
        for start in range(0, length, 1024):
            count = min(1024, length - start)
            await caller.work(count, where)
            chunk = source[start : start + count]
            _bound(caller, len(result) + len(chunk), "items", where)
            caller.charge(8 * len(chunk), where)
            result.extend(chunk)
    return await _sequence_result(result, type(a) is tuple)


async def _sequence_result(value: list[object], as_tuple: bool) -> object:
    if not as_tuple:
        return value
    if len(value) > 1024:
        return await asyncio.to_thread(tuple, value)
    return tuple(value)


async def _repeated(caller: Caller, value: object, count: int, where: Where) -> object:
    source = cast(Sequence[object], value)
    source_length = len(source)
    length = source_length * max(0, count)
    kind: Literal["string", "items"] = "string" if type(value) is str else "items"
    _bound(caller, length, kind, where)
    if type(value) is str:
        output = _Output(caller, where)
        if not length:
            return await output.finish()
        if source_length > 4096:
            for _ in range(count):
                for offset in range(0, source_length, 4096):
                    await output.add(value[offset : offset + 4096])
        else:
            # Keep the per-copy step charge, but reserve and materialize up to 4096
            # characters together. work() yields at each scheduler boundary.
            batch = 4096 // source_length
            per_copy = (source_length + 255) // 256
            for start in range(0, count, batch):
                copies = min(batch, count - start)
                size = source_length * copies
                caller.charge(4 * size, where)
                await caller.work(copies * per_copy, where)
                output.parts.append(value * copies)
                output.length += size
        return await output.finish()
    caller.charge(64 + 8 * length, where)
    result: list[object] = []
    for index in range(length):
        await caller.work(1, where)
        result.append(source[index % source_length])
    return await _sequence_result(result, type(value) is tuple)


async def binary(
    caller: Caller, op: ast.operator, left: object, right: object, where: Where
) -> object:
    """Apply a numeric, sequence, dictionary or percent-format operation."""
    with _errors(where):
        _known(left, where)
        _known(right, where)
        caller.checked(left, where)
        caller.checked(right, where)
        await caller.work(1, where)
        if (
            isinstance(op, ast.Add)
            and type(left) is type(right)
            and type(left) in (str, list, tuple)
        ):
            return await _joined(caller, left, right, where)
        if isinstance(op, ast.Mult):
            if type(left) in (str, list, tuple) and type(right) in (int, bool):
                return await _repeated(caller, left, cast(int, right), where)
            if type(right) in (str, list, tuple) and type(left) in (int, bool):
                return await _repeated(caller, right, cast(int, left), where)
        left_kind, right_kind = type(left), type(right)
        if isinstance(op, ast.BitOr) and left_kind is dict and right_kind is dict:
            caller.charge(64, where)
            result: dict[object, object] = {}
            for mapping in (cast(dict[object, object], left), cast(dict[object, object], right)):
                for key, value in _items(mapping, where):
                    await mapping_set(caller, result, key, value, where)
            return result
        if isinstance(op, ast.Mod) and type(left) is str:
            return await _percent(caller, left, right, where)
        return await _number(caller, op, left, right, where)


async def _ordered(caller: Caller, op: ast.cmpop, a: object, b: object, where: Where) -> bool:
    operation = _ORDER[type(op)]
    while type(a) is type(b) and type(a) in (list, tuple):
        aa, bb = cast(Sequence[object], a), cast(Sequence[object], b)
        for x, y in zip(aa, bb, strict=False):
            await caller.work(1, where)
            if not await _equal(caller, x, y, where, member=True):
                a, b = x, y
                break
        else:
            return operation(len(aa), len(bb))
    if type(a) is str and type(b) is str:
        sa, sb = a, b
        for start in range(0, min(len(sa), len(sb)), 4096):
            count = min(4096, min(len(sa), len(sb)) - start)
            await caller.work((count + 255) // 256, where)
            x, y = sa[start : start + count], sb[start : start + count]
            if x != y:
                return operation(x, y)
        return operation(len(sa), len(sb))
    if type(a) not in _NUMBERS or type(b) not in _NUMBERS:
        raise ScriptError(
            "TypeError", f"{type_name(a)} and {type_name(b)} cannot be ordered", where
        )
    await _numeric_work(caller, a, b, where)
    return operation(a, b)


async def _contains(caller: Caller, needle: object, value: object, where: Where) -> bool:
    if type(value) is str:
        if type(needle) is not str:
            raise ScriptError("TypeError", "a string can contain only a string", where)
        small, large = needle, value
        for index in range(len(large) - len(small) + 1):
            await caller.work(1, where)
            matched = True
            for start in range(0, len(small), 4096):
                size = min(4096, len(small) - start)
                await caller.work((size + 255) // 256, where)
                if small[start : start + size] != large[index + start : index + start + size]:
                    matched = False
                    break
            if matched:
                return True
        return False
    if type(value) is dict:
        return (await _find(caller, cast(dict[object, object], value), needle, where))[0]
    if type(value) not in (list, tuple):
        raise ScriptError("TypeError", f"{type_name(value)} cannot contain an item", where)
    for item in cast(Sequence[object], value):
        await caller.work(1, where)
        if await _equal(caller, item, needle, where, member=True):
            return True
    return False


async def compare(caller: Caller, op: ast.cmpop, left: object, right: object, where: Where) -> bool:
    """Compare values with explicit container traversal and bounded scalar batches."""
    with _errors(where):
        _known(left, where)
        _known(right, where)
        caller.checked(left, where)
        caller.checked(right, where)
        await caller.work(1, where)
        caller.charge(size_of(False), where)
        if isinstance(op, ast.Is | ast.IsNot):
            if not any(value is None or value is True or value is False for value in (left, right)):
                raise ScriptError("TypeError", "is compares only with None, True or False", where)
            return (left is right) if isinstance(op, ast.Is) else (left is not right)
        if isinstance(op, ast.In | ast.NotIn):
            result = await _contains(caller, left, right, where)
            return result if isinstance(op, ast.In) else not result
        if isinstance(op, ast.Eq | ast.NotEq):
            result = await _equal(caller, left, right, where)
            return result if isinstance(op, ast.Eq) else not result
        if type(op) in _ORDER:
            return await _ordered(caller, op, left, right, where)
        raise ScriptError("TypeError", "unknown comparison operator", where)


async def _ascii(caller: Caller, text: str, where: Where) -> str:
    output = _Output(caller, where)
    for start in range(0, len(text), 256):
        await caller.work(1, where)
        parts = [
            char if ord(char) < 128 else ascii(char)[1:-1] for char in text[start : start + 256]
        ]
        await output.add("".join(parts))
    return await output.finish()


async def _converted(caller: Caller, value: object, conversion: int, where: Where) -> object:
    if conversion == -1:
        return value
    if conversion == ord("s"):
        return await text_of(caller, value, where)
    if conversion in (ord("r"), ord("a")):
        text = await repr_of(caller, value, where)
        return await _ascii(caller, text, where) if conversion == ord("a") else text
    raise ScriptError("ValueError", "format conversion must be !s, !r or !a", where)


async def _decimal(
    caller: Caller, text: str, start: int, where: Where, *, unicode: bool = False
) -> tuple[int, int]:
    number = 0
    at = start
    while at < len(text) and (text[at].isdecimal() if unicode else "0" <= text[at] <= "9"):
        await caller.work(1, where)
        number = number * 10 + (int(text[at]) if unicode else ord(text[at]) - 48)
        _bound(caller, number, "string", where)
        at += 1
    return number, at


@dataclass(frozen=True, slots=True)
class _Format:
    prefix: str
    width: int
    grouping: str
    precision: int | None
    kind: str
    width_given: bool

    def text(self, *, width: bool = True, precision: int | None = None) -> str:
        given = self.precision if precision is None else precision
        return (
            self.prefix
            + (str(self.width) if width and (self.width or self.width_given) else "")
            + self.grouping
            + (f".{given}" if given is not None else "")
            + self.kind
        )


async def _format_spec(caller: Caller, spec: str, where: Where) -> _Format:
    # Parse the short grammar directly. Million-digit widths are stopped before int()
    # or a native parser sees them; leading zeroes are metered and normalized away.
    at = 0
    prefix = ""
    if len(spec) > 1 and spec[1] in "<>=^":
        prefix, at = spec[:2], 2
    elif spec[:1] and spec[0] in "<>=^":
        prefix, at = spec[0], 1
    for choices in ("+- ", "z", "#", "0"):
        if at < len(spec) and spec[at] in choices:
            prefix += spec[at]
            at += 1
    beginning = at
    width, at = await _decimal(caller, spec, at, where, unicode=True)
    width_given = at > beginning
    grouping = ""
    if at < len(spec) and spec[at] in "_,":
        grouping, at = spec[at], at + 1
    precision: int | None = None
    if at < len(spec) and spec[at] == ".":
        at += 1
        beginning = at
        precision, at = await _decimal(caller, spec, at, where, unicode=True)
        if at == beginning:
            raise ScriptError("ValueError", "format precision needs a number", where)
    if len(spec) - at > 1:
        raise ScriptError("ValueError", "invalid format specifier", where)
    return _Format(prefix, width, grouping, precision, spec[at:], width_given)


async def _native_format(caller: Caller, value: object, spec: _Format, where: Where) -> str:
    if type(value) is str:
        text = value
        length = len(text) if spec.precision is None else min(len(text), spec.precision)
        bound = max(length, spec.width)
        # Check invalid flags with a tiny string before reserving the real result.
        format("", spec.text(width=False, precision=0 if spec.precision is not None else None))
    elif type(value) in _NUMBERS:
        await _numeric_work(caller, value, value, where)
        digits = _digits(cast(int, value)) if type(value) in (int, bool) else 310
        await caller.work((digits + 255) // 256, where)
        preview_spec = spec.text(
            width=False, precision=min(128, spec.precision) if spec.precision is not None else None
        )
        if digits * 4 > 4096:
            preview = await asyncio.to_thread(format, value, preview_spec)
        else:
            preview = format(value, preview_spec)
        extra = max(0, (spec.precision or 0) - 128)
        bound = max(len(preview) + extra + (1 if extra else 0), spec.width)
        if extra and spec.kind in ("g", "G", "n", ""):
            # A larger precision can switch general notation from exponent to fixed.
            bound = max(bound, cast(int, spec.precision) + 8)
        if spec.grouping and spec.width:
            bound += 1  # Zero padding can insert a grouping separator past the width.
    else:
        raise ScriptError("TypeError", f"{type_name(value)} takes no format specifier", where)
    _bound(caller, bound, "string", where)
    await caller.work((bound + 255) // 256, where)
    caller.charge(64 + 4 * bound, where)
    if bound > 4096:
        result = await asyncio.to_thread(format, value, spec.text())
    else:
        result = format(value, spec.text())
    caller.checked(result, where)
    if len(result) > bound:
        caller.charge(4 * (len(result) - bound), where)
    return result


async def formatted(caller: Caller, value: object, conversion: int, spec: str, where: Where) -> str:
    """Apply an f-string conversion and a bounded Python format specification."""
    with _errors(where):
        _known(value, where)
        caller.checked(value, where)
        caller.checked(spec, where)
        await caller.work(1, where)
        value = await _converted(caller, value, conversion, where)
        if not spec:
            if conversion != -1:
                return cast(str, value)  # The conversion helper already owns this allocation.
            return await text_of(caller, value, where)
        parsed = await _format_spec(caller, spec, where)
        return await _native_format(caller, value, parsed, where)


@dataclass(slots=True)
class _Arguments:
    values: tuple[object, ...]
    at: int = 0

    def take(self, where: Where) -> object:
        if self.at >= len(self.values):
            raise ScriptError("TypeError", "not enough arguments for format string", where)
        result = self.values[self.at]
        self.at += 1
        return result


async def _percent_piece(
    caller: Caller,
    value: object,
    flags: str,
    width: int,
    precision: int | None,
    kind: str,
    where: Where,
) -> str:
    _known(value, where)
    if kind in "sra":
        value = await _converted(caller, value, ord(kind), where)
        kind = "s"
    elif kind == "c":
        if type(value) not in (int, bool, str):
            raise ScriptError("TypeError", "%c requires int or char", where)
    elif kind in "diouxXeEfFgG":
        if type(value) not in _NUMBERS:
            raise ScriptError("TypeError", f"%{kind} requires a number", where)
        await _numeric_work(caller, value, value, where)
    else:
        raise ScriptError("ValueError", f"unsupported format character {kind!r}", where)
    short_precision = min(128, precision) if precision is not None else None
    prefix = "%" + flags
    preview_format = prefix + (f".{short_precision}" if short_precision is not None else "") + kind
    # For strings the preview truncation is exact only when precision itself was small.
    if kind == "s":
        text = cast(str, value)
        bound = len(text) if precision is None else min(len(text), precision)
        _ = preview_format % ""  # Invalid flag combinations fail before large work.
    else:
        estimate = _digits(cast(int, value)) * 4 if type(value) in (int, bool) else 400
        await caller.work((estimate + 255) // 256, where)
        if estimate > 4096:
            preview = await asyncio.to_thread(operator.mod, preview_format, value)
        else:
            preview = preview_format % value
        extra = max(0, (precision or 0) - 128)
        bound = len(preview) + extra + (1 if extra else 0)
        if extra and kind in "gG":
            bound = max(bound, cast(int, precision) + 8)
    bound = max(bound, width)
    _bound(caller, bound, "string", where)
    await caller.work((bound + 255) // 256, where)
    caller.charge(64 + 4 * bound, where)
    token = (
        prefix
        + (str(width) if width else "")
        + (f".{precision}" if precision is not None else "")
        + kind
    )
    if bound > 4096:
        result = await asyncio.to_thread(operator.mod, token, value)
    else:
        result = token % value
    caller.checked(result, where)
    return result


async def _percent(caller: Caller, text: str, right: object, where: Where) -> str:
    right_kind = type(right)
    arguments = _Arguments(cast(tuple[object, ...], right) if right_kind is tuple else (right,))
    output = _Output(caller, where)
    at = 0
    while at < len(text):
        await caller.work(1, where)
        if text[at] != "%":
            end = min(len(text), at + 4096)
            await caller.work((end - at + 255) // 256, where)
            percent = text.find("%", at, end)
            end = end if percent < 0 else percent
            await output.add(text[at:end])
            at = end
            continue
        at += 1
        if at < len(text) and text[at] == "%":
            await output.add("%")
            at += 1
            continue
        if at < len(text) and text[at] == "(":
            if right_kind is not dict:
                raise ScriptError("TypeError", "format requires a mapping", where)
            at += 1
            begin, depth = at, 1
            while at < len(text) and depth:
                await caller.work(1, where)
                depth += 1 if text[at] == "(" else -1 if text[at] == ")" else 0
                at += 1
                if at - begin - (1 if depth == 0 else 0) > 4096:
                    raise ScriptLimit("steps", "dictionary key exceeds one native batch", where)
            if depth:
                raise ScriptError("ValueError", "incomplete format key", where)
            key = text[begin : at - 1]
            value = await mapping_get(caller, cast(dict[object, object], right), key, where)
            # Mapping conversion resets the current single argument, including star widths.
            arguments = _Arguments((value,))
        flags = ""
        while at < len(text) and text[at] in "-+ #0":
            await caller.work(1, where)
            if text[at] not in flags:
                flags += text[at]
            at += 1
        if at < len(text) and text[at] == "*":
            width_value = arguments.take(where)
            if type(width_value) not in (int, bool):
                raise ScriptError("TypeError", "* wants int", where)
            await _numeric_work(caller, width_value, 1, where)
            width = abs(cast(int, width_value))
            if cast(int, width_value) < 0 and "-" not in flags:
                flags += "-"
            _bound(caller, width, "string", where)
            at += 1
        else:
            width, at = await _decimal(caller, text, at, where)
        precision: int | None = None
        if at < len(text) and text[at] == ".":
            at += 1
            if at < len(text) and text[at] == "*":
                precision_value = arguments.take(where)
                if type(precision_value) not in (int, bool):
                    raise ScriptError("TypeError", "* wants int", where)
                precision = max(0, cast(int, precision_value))
                _bound(caller, precision, "string", where)
                at += 1
            else:
                precision, at = await _decimal(caller, text, at, where)
        if at < len(text) and text[at] in "hLl":
            at += 1
        if at >= len(text):
            raise ScriptError("ValueError", "incomplete format", where)
        kind = text[at]
        at += 1
        value = arguments.take(where)
        await output.add(await _percent_piece(caller, value, flags, width, precision, kind, where))
    if arguments.at < len(arguments.values) and right_kind not in (dict, list):
        raise ScriptError(
            "TypeError", "not all arguments converted during string formatting", where
        )
    return await output.finish()

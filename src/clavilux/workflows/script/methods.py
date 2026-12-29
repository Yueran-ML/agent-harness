"""The script's explicit method table and bounded collection/string algorithms.

Allocation uses values.size_of's deterministic estimates, not process RSS. Native
allocator moves are bounded by item/allocation limits; script-controlled scans,
comparisons and copies yield in batches. Mutable receivers are never sent to a
worker. Private snapshots allow sort/key callbacks and cancellation before commit.
"""

from __future__ import annotations

import ast
import asyncio
import contextlib
from collections.abc import Callable, Generator, Mapping, Sequence
from typing import cast

from .errors import ErrorKind, ScriptError, ScriptLimit, Where
from .operators import (
    binary,
    compare,
    mapping_clear,
    mapping_delete,
    mapping_get,
    mapping_popitem,
    mapping_set,
    mapping_setdefault,
)
from .values import BoundMethod, BudgetValue, Caller, Native, repr_of, size_of, type_name

MISSING = object()


@contextlib.contextmanager
def errors(where: Where) -> Generator[None]:
    """Locate native value errors while leaving cancellation and faults untouched."""
    try:
        yield
    except (TypeError, ValueError, KeyError, IndexError, ZeroDivisionError, OverflowError) as error:
        raise ScriptError(cast(ErrorKind, type(error).__name__), str(error), where) from error
    except RecursionError as error:
        raise ScriptLimit("depth", "native recursion", where) from error
    except MemoryError as error:
        raise ScriptLimit("allocation", "native allocation", where) from error


def bind(
    args: tuple[object, ...],
    kwargs: dict[str, object],
    names: tuple[str, ...],
    defaults: tuple[object, ...] = (),
    *,
    positional: int | None = None,
    keywords: bool = False,
) -> list[object]:
    """Bind a small published signature without accepting extra arguments."""
    maximum = len(names) if positional is None else positional
    if len(args) > maximum:
        raise TypeError(f"expected at most {maximum} positional arguments, got {len(args)}")
    values = [MISSING] * (len(names) - len(defaults)) + list(defaults)
    for index, value in enumerate(args):
        values[index] = value
    for name, value in kwargs.items():
        if not keywords or name not in names:
            raise TypeError(f"unexpected keyword argument {name[:80]!r}")
        index = names.index(name)
        if index < len(args):
            raise TypeError(f"multiple values for {name}")
        values[index] = value
    if any(value is MISSING for value in values):
        raise TypeError("missing a required argument")
    return values


def integer(value: object) -> int:
    """Accept the language's integer/index values, including bool."""
    if type(value) not in (int, bool):
        raise TypeError(f"{type_name(value)} cannot be interpreted as an integer")
    return cast(int, value)


def string(value: object) -> str:
    """Require a native script string without invoking host conversion hooks."""
    if type(value) is not str:
        raise TypeError(f"expected str, got {type_name(value)}")
    return value


def sequence(value: object) -> Sequence[object]:
    """Select an allowed eager sequence."""
    if type(value) not in (str, list, tuple):
        raise TypeError(f"{type_name(value)} is not iterable")
    return cast(Sequence[object], value)


def limit(caller: Caller, length: int, where: Where, *, text: bool = False) -> None:
    """Check a predicted container or string length before growth."""
    maximum = caller.limits.string if text else caller.limits.items
    if length > maximum:
        raise ScriptLimit("string" if text else "items", str(maximum), where)


def made(caller: Caller, value: object, where: Where) -> object:
    """Charge a bounded scalar result whose creation cannot grow with input size."""
    caller.checked(value, where)
    caller.charge(size_of(value), where)
    return value


async def scan(caller: Caller, text: str, where: Where) -> None:
    """Reserve string traversal in bounded character batches."""
    caller.checked(text, where)
    for start in range(0, len(text), 4096):
        await caller.work((min(4096, len(text) - start) + 255) // 256, where)


async def copied(caller: Caller, value: object, where: Where) -> list[object]:
    """An eager iterable snapshot, charging its header and each reference slot once."""
    caller.checked(value, where)
    characters = type(value) is str
    if type(value) is dict:
        iterator = iter(cast(dict[object, object], value))
    else:
        iterator = iter(sequence(value))
    result: list[object] = []
    caller.charge(64, where)
    while True:
        try:
            item = next(iterator, MISSING)
        except RuntimeError as error:
            raise ScriptError("ValueError", str(error), where) from error
        if item is MISSING:
            return result
        await caller.work(1, where)
        limit(caller, len(result) + 1, where)
        caller.charge(8, where)
        if characters:
            caller.charge(size_of(item), where)
        result.append(item)


class Text:
    """Incrementally reserved output with bounded immutable pieces."""

    def __init__(self, caller: Caller, where: Where) -> None:
        self.caller, self.where = caller, where
        self.parts: list[str] = []
        self.length = 0
        caller.charge(64, where)

    async def add(self, text: str) -> None:
        """Reserve and append a complete piece in character batches."""
        limit(self.caller, self.length + len(text), self.where, text=True)
        self.caller.charge(4 * len(text), self.where)
        self.length += len(text)
        for start in range(0, len(text), 4096):
            count = min(4096, len(text) - start)
            await self.caller.work((count + 255) // 256, self.where)
            self.parts.append(text[start : start + count])

    async def span(self, text: str, start: int, stop: int) -> None:
        """Copy a substring without first materializing a large native slice."""
        limit(self.caller, self.length + max(0, stop - start), self.where, text=True)
        for at in range(start, stop, 4096):
            await self.add(text[at : min(at + 4096, stop)])

    async def repeat(self, text: str, count: int) -> None:
        """Reserve the full repetition before appending any of it."""
        limit(self.caller, self.length + len(text) * count, self.where, text=True)
        if not text:
            return
        for _ in range(count):
            await self.add(text)

    async def finish(self) -> str:
        """Materialize an already reserved immutable result."""
        if self.length > 4096:
            return await asyncio.to_thread("".join, self.parts)
        return "".join(self.parts)


async def sliced(caller: Caller, text: str, start: int, stop: int, where: Where) -> str:
    """Make one charged substring through bounded copying."""
    output = Text(caller, where)
    await output.span(text, start, stop)
    return await output.finish()


async def match(caller: Caller, text: str, needle: str, at: int, where: Where) -> bool:
    """Compare a substring in chunks, never one unbounded native comparison."""
    if at < 0 or at + len(needle) > len(text):
        return False
    for start in range(0, len(needle), 4096):
        count = min(4096, len(needle) - start)
        await caller.work((count + 255) // 256, where)
        if text[at + start : at + start + count] != needle[start : start + count]:
            return False
    return True


async def find(
    caller: Caller,
    text: str,
    needle: str,
    start: int,
    stop: int,
    where: Where,
    *,
    reverse: bool = False,
) -> int:
    """Search candidate offsets with cancellable, metered comparisons."""
    if start > len(text) or start > stop or len(needle) > stop - start:
        return -1
    positions = (
        range(stop - len(needle), start - 1, -1)
        if reverse
        else range(start, stop - len(needle) + 1)
    )
    for at in positions:
        await caller.work(1, where)
        if await match(caller, text, needle, at, where):
            return at
    return -1


def bounds(text: str, start: object, stop: object) -> tuple[int, int]:
    """Normalize string search bounds, retaining a start beyond the string."""
    a = 0 if start is None else integer(start)
    b = len(text) if stop is None else integer(stop)
    if a < 0:
        a = max(0, len(text) + a)
    b = min(len(text), b) if b >= 0 else max(0, len(text) + b)
    return a, b


async def sorted_values(
    caller: Caller,
    value: object,
    key: object,
    reverse: object,
    where: Where,
) -> list[object]:
    """Sort a snapshot with stable iterative merges and script key callbacks."""
    # CPython accepts an integer truth value for reverse, not arbitrary truthiness.
    descending = bool(integer(reverse))
    values = await copied(caller, value, where)
    caller.charge(64 + 88 * len(values), where)
    pairs: list[tuple[object, object]] = []
    for item in values:
        await caller.work(1, where)
        pairs.append((item if key is None else await caller.call(key, (item,), {}, where), item))
    width = 1
    while width < len(pairs):
        caller.charge(64 + 8 * len(pairs), where)
        merged: list[tuple[object, object]] = []
        for base in range(0, len(pairs), 2 * width):
            left, middle, right = (
                base,
                min(base + width, len(pairs)),
                min(base + 2 * width, len(pairs)),
            )
            a, b = left, middle
            while a < middle or b < right:
                await caller.work(1, where)
                use_right = a >= middle
                if a < middle and b < right:
                    # Strict comparison keeps equal keys in their input order, in both directions.
                    use_right = await compare(
                        caller,
                        ast.Gt() if descending else ast.Lt(),
                        pairs[b][0],
                        pairs[a][0],
                        where,
                    )
                if use_right and b < right:
                    merged.append(pairs[b])
                    b += 1
                else:
                    merged.append(pairs[a])
                    a += 1
        pairs = merged
        width *= 2
    for index, pair in enumerate(pairs):
        await caller.work(1, where)
        values[index] = pair[1]
    return values


async def update(
    caller: Caller,
    target: dict[object, object],
    source: object,
    where: Where,
    *,
    extra: Mapping[str, object] | None = None,
) -> None:
    """Preflight growth, then apply ordinary update's valid prefix through helpers.

    The helpers serialize each write. Another script can change the target between
    those writes; a new limit then stops this update with its committed prefix intact.
    """
    if type(source) is dict:
        source_map = cast(dict[object, object], source)
        keys = await copied(caller, source_map, where)
        pairs: list[object] = []
        caller.charge(64, where)
        for key in keys:
            await caller.work(1, where)
            caller.charge(88, where)
            pairs.append((key, await mapping_get(caller, source_map, key, where)))
    else:
        pairs = await copied(caller, source, where)
    if extra:
        for key, value in extra.items():
            await caller.work(1, where)
            caller.charge(88, where)
            pairs.append((key, value))
    planned: dict[object, object] = {}
    prepared: list[tuple[object, object]] = []
    caller.charge(128, where)
    for key in await copied(caller, target, where):
        await mapping_set(caller, planned, key, None, where)
    error: Exception | None = None
    for index, pair in enumerate(pairs):
        try:
            await caller.work(1, where)
            entries = await copied(caller, pair, where)
            if len(entries) != 2:
                raise ValueError(
                    f"dictionary update sequence element #{index} has length {len(entries)}; "
                    "2 is required"
                )
            await mapping_set(caller, planned, entries[0], None, where)
        except (ScriptError, TypeError, ValueError) as failure:
            error = failure
            break
        caller.charge(88, where)
        prepared.append((entries[0], entries[1]))
    for key, value in prepared:
        await mapping_set(caller, target, key, value, where)
    if error is not None:
        raise error


async def _collection(
    caller: Caller,
    receiver: object,
    name: str,
    args: tuple[object, ...],
    kwargs: dict[str, object],
    where: Where,
) -> object:
    kind = type(receiver)
    if name in ("append", "clear", "extend", "insert", "remove", "reverse", "sort", "update"):
        caller.charge(size_of(None), where)
    if kind is dict:
        mapping = cast(dict[object, object], receiver)
        if name == "update":
            if len(args) > 1:
                raise TypeError("update expected at most one argument")
            if args or kwargs:
                await update(caller, mapping, args[0] if args else (), where, extra=kwargs)
            return None
        if name in ("get", "pop", "setdefault"):
            if name == "pop":
                if kwargs or not 1 <= len(args) <= 2:
                    raise TypeError("pop expects one or two positional arguments")
                key, default = args[0], args[1] if len(args) == 2 else MISSING
                # CPython pop checks emptiness before hashing. This read-only decision
                # has no yield; nonempty mappings still use the bounded delete helper.
                if not mapping:
                    if default is not MISSING:
                        return default
                    raise ScriptError("KeyError", await repr_of(caller, key, where), where)
            else:
                key, default = bind(args, kwargs, ("key", "default"), (None,))
            if name == "setdefault":
                return await mapping_setdefault(caller, mapping, key, default, where)
            try:
                if name == "pop":
                    return await mapping_delete(caller, mapping, key, where)
                return await mapping_get(caller, mapping, key, where)
            except ScriptError as error:
                if error.kind != "KeyError":
                    raise
                if default is MISSING:
                    raise
                return default
        bind(args, kwargs, ())
        if name == "clear":
            await mapping_clear(caller, mapping, where)
            return None
        if name == "popitem":
            return await mapping_popitem(caller, mapping, where)
        if name == "copy":
            copy_map: dict[object, object] = {}
            caller.charge(64, where)
            iterator = iter(mapping)
            while True:
                try:
                    key = next(iterator, MISSING)
                except RuntimeError as error:
                    raise ScriptError("ValueError", str(error), where) from error
                if key is MISSING:
                    return copy_map
                await mapping_set(
                    caller, copy_map, key, await mapping_get(caller, mapping, key, where), where
                )
        keys = await copied(caller, mapping, where)
        if name == "keys":
            return keys
        for index, key in enumerate(keys):
            await caller.work(1, where)
            value = await mapping_get(caller, mapping, key, where)
            if name == "items":
                caller.charge(80, where)
                keys[index] = (key, value)
            else:
                keys[index] = value
        return keys

    values = cast(list[object], receiver)
    if name in ("count", "index", "remove"):
        names = ("value", "start", "stop") if name == "index" else ("value",)
        given = bind(args, kwargs, names, (0, len(values)) if name == "index" else ())
        item = given[0]
        start, stop = (
            slice(integer(given[1]), integer(given[2])).indices(len(values))[:2]
            if name == "index"
            else (0, len(values))
        )
        count = 0
        for index in range(start, stop):
            await caller.work(1, where)
            # A scalar identity (not a container cycle) follows Python membership's NaN rule.
            old = values[index]
            equal = old is item and type(old) not in (list, tuple, dict)
            if equal or await compare(caller, ast.Eq(), old, item, where):
                if name == "index":
                    return made(caller, index, where)
                if name == "remove":
                    length = len(values)
                    await caller.work(max(0, length - index - 1), where)
                    if len(values) != length or index >= len(values) or values[index] is not old:
                        raise ValueError("list changed during remove")
                    del values[index]
                    return None
                count += 1
        if name != "count":
            raise ValueError("value is not in sequence")
        return made(caller, count, where)
    if name == "sort":
        key, reverse = bind(
            args, kwargs, ("key", "reverse"), (None, False), positional=0, keywords=True
        )
        integer(reverse)
        original = await copied(caller, values, where)
        caller.charge(8 * len(original), where)
        await caller.work(len(values), where)
        values.clear()
        result = original
        try:
            result = await sorted_values(caller, original, key, reverse, where)
            if values:
                raise ValueError("list modified during sort")
        finally:
            # Like CPython, callbacks see an empty receiver during sort. Mutating or
            # inspecting a sorting list has undefined behavior; observed writes are
            # reported. No callback/yield can occur between restoration and commit.
            values[:] = result
        return None
    if name in ("append", "extend"):
        (item,) = bind(args, kwargs, ("object",))
        additions = await copied(caller, item, where) if name == "extend" else [item]
        limit(caller, len(values) + len(additions), where)
        caller.charge(8 * len(additions), where)
        await caller.work(len(additions), where)
        limit(caller, len(values) + len(additions), where)
        values.extend(additions)
    elif name == "insert":
        index, item = bind(args, kwargs, ("index", "object"))
        at = integer(index)
        limit(caller, len(values) + 1, where)
        caller.charge(8, where)
        length = len(values)
        await caller.work(length + 1, where)
        if len(values) != length:
            raise ValueError("list changed during insert")
        limit(caller, len(values) + 1, where)
        values.insert(at, item)
    elif name == "pop":
        (index,) = bind(args, kwargs, ("index",), (-1,))
        length = len(values)
        await caller.work(length, where)
        if len(values) != length:
            raise ValueError("list changed during pop")
        return values.pop(integer(index))
    else:
        bind(args, kwargs, ())
        if name == "copy":
            return await copied(caller, values, where)
        if name == "clear":
            while values:
                await caller.work(1, where)
                values.pop()
        else:  # reverse is the only remaining method in the public list table.
            assert name == "reverse", f"missing list method {name}"
            for index in range(len(values) // 2):
                await caller.work(1, where)
                other = len(values) - index - 1
                values[index], values[other] = values[other], values[index]
    return None


def _cased(char: str) -> bool:
    return char.islower() or char.isupper() or char.istitle()


def _ignorable(char: str) -> bool:
    # These four-character probes use CPython's own Unicode Case_Ignorable table,
    # including modifier letters that are both Cased and Case_Ignorable. No copied
    # Unicode table or locale dependency is needed, and every native call is tiny.
    return ("AΣ" + char + "A").lower()[1] == "\u03c3" and ("AΣ" + char + " ").lower()[1] == "ς"


async def _lower_at(caller: Caller, text: str, at: int, where: Where) -> str:
    char = text[at]
    if char != "Σ":
        return char.lower()
    before, after = at - 1, at + 1
    while before >= 0:
        await caller.work(1, where)
        if not _ignorable(text[before]):
            break
        before -= 1
    while after < len(text):
        await caller.work(1, where)
        if not _ignorable(text[after]):
            break
        after += 1
    final = before >= 0 and _cased(text[before]) and (after == len(text) or not _cased(text[after]))
    return "ς" if final else "\u03c3"


async def _case(caller: Caller, text: str, name: str, where: Where) -> str:
    output = Text(caller, where)
    previous = False
    for start in range(0, len(text), 256):
        await caller.work(1, where)
        pieces: list[str] = []
        for at in range(start, min(start + 256, len(text))):
            char = text[at]
            if name == "lower" or (name == "capitalize" and at > 0):
                converted = await _lower_at(caller, text, at, where)
            elif name == "title":
                converted = await _lower_at(caller, text, at, where) if previous else char.title()
            elif name == "swapcase":
                converted = (
                    await _lower_at(caller, text, at, where)
                    if char.isupper()
                    else char.upper()
                    if char.islower()
                    else char
                )
            else:
                converted = cast(str, getattr(char, "title" if name == "capitalize" else name)())
            pieces.append(converted)
            previous = _cased(char)
        await output.add("".join(pieces))
    return await output.finish()


async def _predicate(caller: Caller, text: str, name: str, where: Where) -> bool:
    previous = seen = False
    for start in range(0, len(text), 256):
        await caller.work(1, where)
        for char in text[start : start + 256]:
            if name in ("islower", "isupper", "istitle"):
                cased = _cased(char)
                if cased:
                    seen = True
                    valid = (
                        char.islower()
                        if name == "islower" or (name == "istitle" and previous)
                        else char.isupper()
                        if name == "isupper"
                        else char.isupper() or char.istitle()
                    )
                    if not valid:
                        return False
                previous = cased
            elif not getattr(char, name)():
                return False
    return seen if name in ("islower", "isupper", "istitle") else bool(text)


async def _strip(caller: Caller, text: str, chars: object, name: str, where: Where) -> str:
    choices = None if chars is None else string(chars)

    async def accepted(char: str) -> bool:
        await caller.work(1, where)
        return (
            char.isspace()
            if choices is None
            else await find(caller, choices, char, 0, len(choices), where) >= 0
        )

    start, stop = 0, len(text)
    if name != "rstrip":
        while start < stop and await accepted(text[start]):
            start += 1
    if name != "lstrip":
        while stop > start and await accepted(text[stop - 1]):
            stop -= 1
    return await sliced(caller, text, start, stop, where)


async def _pieces(
    caller: Caller,
    text: str,
    spans: Sequence[tuple[int, int]],
    where: Where,
) -> list[object]:
    limit(caller, len(spans), where)
    caller.charge(64 + 8 * len(spans), where)
    result: list[object] = []
    for start, stop in spans:
        await caller.work(1, where)
        result.append(await sliced(caller, text, start, stop, where))
    return result


def _span(
    caller: Caller, spans: list[tuple[int, int]], start: int, stop: int, where: Where
) -> None:
    limit(caller, len(spans) + 1, where)
    caller.charge(88, where)
    spans.append((start, stop))


async def _split(
    caller: Caller,
    text: str,
    separator: object,
    maximum: int,
    reverse: bool,
    where: Where,
) -> list[object]:
    sep = None if separator is None else string(separator)
    if sep == "":
        raise ValueError("empty separator")
    spans: list[tuple[int, int]] = []
    caller.charge(64, where)
    remaining = maximum if maximum >= 0 else len(text) + 1
    start, stop = 0, len(text)
    while True:
        await caller.work(1, where)
        if sep is None:
            if reverse:
                while stop > start and text[stop - 1].isspace():
                    await caller.work(1, where)
                    stop -= 1
            else:
                while start < stop and text[start].isspace():
                    await caller.work(1, where)
                    start += 1
            if start == stop:
                break
        if remaining == 0:
            _span(caller, spans, start, stop, where)
            break
        if sep is not None:
            at = await find(caller, text, sep, start, stop, where, reverse=reverse)
            size = len(sep)
        elif reverse:
            at = stop - 1
            while at >= start and not text[at].isspace():
                await caller.work(1, where)
                at -= 1
            size = 1
        else:
            at = start
            while at < stop and not text[at].isspace():
                await caller.work(1, where)
                at += 1
            at = -1 if at == stop else at
            size = 1
        if at < 0:
            _span(caller, spans, start, stop, where)
            break
        _span(caller, spans, at + size if reverse else start, stop if reverse else at, where)
        if reverse:
            stop = at
        else:
            start = at + size
        remaining -= 1
    if reverse:
        for at in range(len(spans) // 2):
            await caller.work(1, where)
            spans[at], spans[-at - 1] = spans[-at - 1], spans[at]
    return await _pieces(caller, text, spans, where)


async def _splitlines(caller: Caller, text: str, keep: bool, where: Where) -> list[object]:
    spans: list[tuple[int, int]] = []
    caller.charge(64, where)
    start = at = 0
    while at < len(text):
        await caller.work(1, where)
        if text[at] in "\n\r\v\f\x1c\x1d\x1e\x85\u2028\u2029":
            end = at + 1
            if text[at] == "\r" and end < len(text) and text[end] == "\n":
                end += 1
            _span(caller, spans, start, end if keep else at, where)
            start = at = end
        else:
            at += 1
    if start < len(text):
        _span(caller, spans, start, len(text), where)
    return await _pieces(caller, text, spans, where)


async def joined(caller: Caller, text: str, values: object, where: Where) -> str:
    """Validate and bound the complete join before producing its output."""
    caller.checked(values, where)
    items: Sequence[object] = values if type(values) is str else await copied(caller, values, where)
    length = max(0, len(items) - 1) * len(text)
    for item in items:
        await caller.work(1, where)
        length += len(string(item))
        limit(caller, length, where, text=True)
    output = Text(caller, where)
    for index, item in enumerate(items):
        if index:
            await output.add(text)
        await output.add(cast(str, item))
    return await output.finish()


async def _replace(caller: Caller, text: str, old: str, new: str, count: int, where: Where) -> str:
    positions: list[int] = []
    caller.charge(64, where)
    at = 0
    maximum = count if count >= 0 else len(text) + 1
    while len(positions) < maximum:
        found = await find(caller, text, old, at, len(text), where)
        if found < 0:
            break
        caller.charge(8 + size_of(found), where)
        positions.append(found)
        at = found + max(1, len(old))
    length = len(text) + len(positions) * (len(new) - len(old))
    limit(caller, length, where, text=True)
    output = Text(caller, where)
    at = 0
    for found in positions:
        await caller.work(1, where)
        await output.span(text, at, found)
        await output.add(new)
        at = found + len(old)
    await output.span(text, at, len(text))
    return await output.finish()


async def _strings(
    caller: Caller,
    text: str,
    name: str,
    args: tuple[object, ...],
    kwargs: dict[str, object],
    where: Where,
) -> object:
    if name in ("capitalize", "casefold", "lower", "swapcase", "title", "upper"):
        bind(args, kwargs, ())
        return await _case(caller, text, name, where)
    if name.startswith("is"):
        bind(args, kwargs, ())
        return made(caller, await _predicate(caller, text, name, where), where)
    if name in ("strip", "lstrip", "rstrip"):
        (chars,) = bind(args, kwargs, ("chars",), (None,))
        return await _strip(caller, text, chars, name, where)
    if name in ("split", "rsplit"):
        separator, maximum = bind(args, kwargs, ("sep", "maxsplit"), (None, -1), keywords=True)
        return await _split(caller, text, separator, integer(maximum), name == "rsplit", where)
    if name == "splitlines":
        (keep,) = bind(args, kwargs, ("keepends",), (False,), keywords=True)
        return await _splitlines(caller, text, bool(integer(keep)), where)
    if name == "join":
        (values,) = bind(args, kwargs, ("iterable",))
        return await joined(caller, text, values, where)
    if name == "replace":
        old, new, count = bind(args, kwargs, ("old", "new", "count"), (-1,))
        return await _replace(caller, text, string(old), string(new), integer(count), where)
    if name in ("center", "ljust", "rjust", "zfill"):
        given = bind(
            args,
            kwargs,
            ("width",) if name == "zfill" else ("width", "fillchar"),
            () if name == "zfill" else (" ",),
        )
        width = integer(given[0])
        fill = "0" if name == "zfill" else string(given[1])
        if len(fill) != 1:
            raise TypeError("fill character must be exactly one character long")
        padding = max(0, width - len(text))
        limit(caller, max(width, len(text)), where, text=True)
        output = Text(caller, where)
        left = (
            padding
            if name in ("rjust", "zfill")
            else (padding // 2 + (padding & width & 1) if name == "center" else 0)
        )
        start = 0
        if name == "zfill" and text[:1] in ("+", "-"):
            await output.add(text[0])
            start = 1
        await output.repeat(fill, left)
        await output.span(text, start, len(text))
        await output.repeat(fill, padding - left)
        return await output.finish()
    if name in ("partition", "rpartition"):
        (separator,) = bind(args, kwargs, ("sep",))
        sep = string(separator)
        if not sep:
            raise ValueError("empty separator")
        at = await find(caller, text, sep, 0, len(text), where, reverse=name == "rpartition")
        caller.charge(88, where)
        if at < 0:
            result = ("", "", text) if name == "rpartition" else (text, "", "")
            return result
        return (
            await sliced(caller, text, 0, at, where),
            sep,
            await sliced(caller, text, at + len(sep), len(text), where),
        )
    if name in ("removeprefix", "removesuffix"):
        (value,) = bind(args, kwargs, ("affix",))
        affix = string(value)
        at = 0 if name == "removeprefix" else len(text) - len(affix)
        found = await match(caller, text, affix, at, where)
        start = len(affix) if found and name == "removeprefix" else 0
        stop = len(text) - len(affix) if found and name == "removesuffix" else len(text)
        return await sliced(caller, text, start, stop, where)
    needle, begin, end = bind(args, kwargs, ("sub", "start", "end"), (0, None))
    start, stop = bounds(text, begin, end)
    if name in ("startswith", "endswith"):
        needles = cast(tuple[object, ...], needle) if type(needle) is tuple else (needle,)
        for value in needles:
            await caller.work(1, where)
            part = string(value)
            at = stop - len(part) if name == "endswith" else start
            if (
                at >= start
                and start <= len(text)
                and at + len(part) <= stop
                and await match(caller, text, part, at, where)
            ):
                return made(caller, True, where)
        return made(caller, False, where)
    part = string(needle)
    at = await find(caller, text, part, start, stop, where, reverse=name in ("rfind", "rindex"))
    if name == "count":
        count = 0
        while at >= 0:
            count += 1
            at = await find(caller, text, part, at + max(1, len(part)), stop, where)
        return made(caller, count, where)
    if at < 0 and name in ("index", "rindex"):
        raise ValueError("substring not found")
    return made(caller, at, where)


def _native(name: str) -> Native:
    async def call(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        with errors(where):
            if len(args) == 0:
                raise TypeError("a method needs its receiver")
            if len(args) > 4:
                raise TypeError("too many method arguments")
            receiver, arguments = args[0], args[1:]
            caller.checked(receiver, where)
            await caller.work(1, where)
            if type(receiver) is str:
                return await _strings(caller, receiver, name, arguments, kwargs, where)
            if type(receiver) is BudgetValue:
                bind(arguments, kwargs, ())
                budget = receiver
                if name == "spent":
                    return made(caller, budget.spent_now(), where)
                if budget.total is None:
                    return made(caller, float("inf"), where)
                remaining = await binary(caller, ast.Sub(), budget.total, budget.spent_now(), where)
                if await compare(caller, ast.Lt(), remaining, 0, where):
                    return made(caller, 0, where)
                return remaining
            return await _collection(caller, receiver, name, arguments, kwargs, where)

    return call


_NAMES: Mapping[type, str] = {
    str: "capitalize casefold center count endswith find index isalnum isalpha isdecimal isdigit "
    "islower isspace istitle isupper join ljust lower lstrip partition removeprefix removesuffix "
    "replace rfind rindex rjust rpartition rsplit rstrip split splitlines startswith strip "
    "swapcase title upper zfill",
    list: "append clear copy count extend index insert pop remove reverse sort",
    dict: "clear copy get items keys pop popitem setdefault update values",
    tuple: "count index",
    BudgetValue: "spent remaining",
}
METHODS: Mapping[type, Mapping[str, Native]] = {
    kind: {name: _native(name) for name in names.split()} for kind, names in _NAMES.items()
}
ATTRIBUTES: Mapping[type, Mapping[str, Callable[[object], object]]] = {
    BudgetValue: {"total": lambda value: cast(BudgetValue, value).total}
}


def attribute(value: object, name: str, where: Where) -> object:
    """Resolve only the published table; Python's object attributes stay unreachable."""
    kind = type(value)
    methods = METHODS.get(kind, {})
    attributes = ATTRIBUTES.get(kind, {})
    # Attribute names come from AST syntax. Bound their table lookup/error text even
    # when a source contains an unusually long identifier; this API has no Caller.
    if len(name) <= 16:
        if name in attributes:
            return attributes[name](value)
        if name in methods:
            return BoundMethod(value, name, methods[name])
    available = ", ".join(sorted((*methods, *attributes))) or "none"
    raise ScriptError(
        "AttributeError",
        f"{type_name(value)} has no method {name[:64]}. It has: {available}. "
        f'Use value["{name[:64]}"] for a dict key.',
        where,
    )

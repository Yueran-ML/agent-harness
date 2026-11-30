"""Eager, metered builtins exposed to scripts through explicit wrappers.

Reservations are deterministic budget estimates, not RSS measurements. JSON's raw
decoder tree is reserved separately from its script containers; numeric parsing
reserves a decimal digit-product before immutable native conversion. Long native
scalar parsing runs in a worker after those checks and never writes script values.

Reservation bounds:
    JSON raw tree       128 * source characters (headers, pair slots and scalars)
    finite float -> int 160 bytes (32-byte header and at most 1024 magnitude bits)
    rounded integer     input magnitude bits + 1 (possible rounding carry)
    parsed integer      first significant digit, with one reserved boundary digit
"""

from __future__ import annotations

import ast
import asyncio
import json
import math
from collections.abc import Iterator, Mapping, Sequence
from dataclasses import dataclass
from typing import Any, cast

from .errors import ScriptError, ScriptLimit, Where
from .methods import (
    MISSING,
    Text,
    bind,
    copied,
    errors,
    integer,
    joined,
    limit,
    made,
    scan,
    sorted_values,
    string,
    update,
)
from .operators import binary, compare, keyed, mapping_get, mapping_set
from .values import Builtin, Caller, Native, TypeValue, size_of, text_of, to_data, type_name

_ABSENT = object()


def _int_space(char: str) -> bool:
    return char in " \t\r\n\v\f" or (ord(char) > 127 and char.isspace())


def _prefix(text: str, at: int) -> int:
    if at + 1 >= len(text) or not text[at].isdecimal() or int(text[at]) != 0:
        return 0
    marker = text[at + 1]
    return 16 if marker in "xX" else 8 if marker in "oO" else 2 if marker in "bB" else 0


def _int_value(text: str, radix: int) -> int:
    """Parse preflighted text with bounded native chunks, independently of sys limits."""
    start, stop = 0, len(text)
    while start < stop and _int_space(text[start]):
        start += 1
    while start < stop and _int_space(text[stop - 1]):
        stop -= 1
    negative = start < stop and text[start] == "-"
    if start < stop and text[start] in "+-":
        start += 1
    prefix = _prefix(text, start)
    prefixed = prefix != 0 and radix in (0, prefix)
    base = prefix if prefixed else radix or 10
    zero_only = (
        radix == 0
        and not prefixed
        and start < stop
        and text[start].isdecimal()
        and int(text[start]) == 0
    )
    if prefixed:
        start += 2
        if start < stop and text[start] == "_":
            start += 1
    result = digits = 0
    previous = False
    chunk: list[str] = []
    alphabet = "0123456789abcdefghijklmnopqrstuvwxyz"
    for at in range(start, stop):
        char = text[at]
        if char == "_":
            if not previous:
                raise ValueError("invalid literal for int")
            previous = False
            continue
        digit = (
            int(char)
            if char.isdecimal()
            else ord(char) - ord("a") + 10
            if "a" <= char <= "z"
            else ord(char) - ord("A") + 10
            if "A" <= char <= "Z"
            else -1
        )
        if digit < 0 or digit >= base or (zero_only and digit != 0):
            raise ValueError("invalid literal for int")
        digits += 1
        previous = True
        chunk.append(alphabet[digit])
        if len(chunk) == 256:
            result = result * base**256 + int("".join(chunk), base)
            chunk.clear()
    if not digits or not previous:
        raise ValueError("invalid literal for int")
    if chunk:
        result = result * base ** len(chunk) + int("".join(chunk), base)
    return -result if negative else result


async def _number_work(caller: Caller, value: object, where: Where) -> None:
    caller.checked(value, where)
    digits = (
        cast(int, value).bit_length() * 30103 // 100000 + 1 if type(value) in (int, bool) else 1
    )
    await caller.work(digits * digits, where)


async def _constructor(
    caller: Caller,
    name: str,
    args: tuple[object, ...],
    kwargs: dict[str, object],
    where: Where,
) -> object:
    if name == "str":
        value, encoding, handling = bind(
            args,
            kwargs,
            ("object", "encoding", "errors"),
            (_ABSENT, _ABSENT, _ABSENT),
            keywords=True,
        )
        for option in (encoding, handling):
            if option is not _ABSENT:
                text = string(option)
                for start in range(0, len(text), 4096):
                    await caller.work((min(4096, len(text) - start) + 255) // 256, where)
                    if "\x00" in text[start : start + 4096]:
                        raise ValueError("embedded null character")
        if value is _ABSENT:
            return await text_of(caller, "", where)
        if encoding is not _ABSENT or handling is not _ABSENT:
            raise TypeError("decoding requires bytes; script values do not expose a buffer")
        return await text_of(caller, value, where)
    if name == "dict":
        if len(args) > 1:
            raise TypeError("dict expected at most one positional argument")
        mapping: dict[object, object] = {}
        caller.charge(64, where)
        if args or kwargs:
            await update(caller, mapping, args[0] if args else (), where, extra=kwargs)
        return mapping
    if name in ("list", "tuple"):
        if not args and not kwargs:
            caller.charge(64, where)
            return [] if name == "list" else ()
        (source,) = bind(args, kwargs, ("iterable",))
        values = await copied(caller, source, where)
        if name == "list":
            return values
        if len(values) > 1024:
            return await asyncio.to_thread(tuple, values)
        return tuple(values)
    if name == "int":
        if len(args) > 2 or len(kwargs) > 1 or set(kwargs) - {"base"}:
            raise TypeError("int takes a value and an optional base")
        if len(args) == 2 and "base" in kwargs:
            raise TypeError("multiple values for base")
        base = args[1] if len(args) == 2 else kwargs.get("base", MISSING)
        value = args[0] if args else 0
        if base is not MISSING and type(value) is not str:
            raise TypeError("int with an explicit base requires a string")
        if type(value) not in (str, int, bool, float):
            raise TypeError("int takes a string or number")
        if type(value) is str:
            radix = 10 if base is MISSING else integer(base)
            if radix != 0 and not 2 <= radix <= 36:
                raise ValueError("int base must be >= 2 and <= 36, or 0")
            text = cast(str, value)
            await scan(caller, text, where)
            at = 0
            while at < len(text) and _int_space(text[at]):
                if at % 256 == 0:
                    await caller.work(1, where)
                at += 1
            if at < len(text) and text[at] in "+-":
                at += 1
            prefix = _prefix(text, at)
            prefixed = prefix != 0 and radix in (0, prefix)
            effective = prefix if prefixed else radix or 10
            if prefixed:
                at += 2
            # Prefixes and leading zeroes do not enlarge the result. Every input
            # character is still scanned; the parser separately validates separators.
            digits = 0
            leading = 0
            significant = False
            for start in range(at, len(text), 256):
                await caller.work(1, where)
                for char in text[start : start + 256]:
                    if char.isdecimal():
                        digit = int(char)
                        if not significant and digit:
                            leading = digit
                        significant = significant or digit != 0
                        digits += significant
                    elif "a" <= char <= "z" or "A" <= char <= "Z":
                        if not significant:
                            leading = ord(char.lower()) - ord("a") + 10
                        significant = True
                        digits += 1
            estimate = max(
                1, math.ceil(math.log10(leading + 1) + max(0, digits - 1) * math.log10(effective))
            )
            # The first-digit bound can straddle one decimal boundary. Reserve that
            # bounded extra digit; checked() still rejects an actually oversized value.
            if estimate > caller.limits.digits + 1:
                raise ScriptLimit("digits", str(caller.limits.digits), where)
            await caller.work(max(1, estimate * estimate), where)
            caller.charge(32 + math.ceil(max(1, estimate) * math.log2(10) / 8), where)
            result = (
                await asyncio.to_thread(_int_value, text, radix)
                if len(text) > 4096
                else _int_value(text, radix)
            )
            return caller.checked(result, where)
        await _number_work(caller, value, where)
        caller.charge(
            32 + (cast(int, value).bit_length() + 7) // 8 if type(value) in (int, bool) else 160,
            where,
        )
        return caller.checked(int(cast(Any, value)), where)
    (value,) = bind(args, kwargs, ("value",), (False if name == "bool" else 0,))
    if name == "bool":
        return made(caller, bool(value), where)
    if type(value) not in (str, int, bool, float):
        raise TypeError("float takes a string or number")
    caller.charge(24, where)
    if type(value) is str:
        text = cast(str, value)
        await scan(caller, text, where)
        return await asyncio.to_thread(float, text) if len(text) > 4096 else float(text)
    await _number_work(caller, value, where)
    return float(cast(Any, value))


async def _range(
    caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
) -> object:
    if kwargs or not 1 <= len(args) <= 3:
        raise TypeError("range expects one to three positional integers")
    numbers = [integer(value) for value in args]
    for number in numbers:
        await _number_work(caller, number, where)
    start, stop, step = (
        (0, numbers[0], 1)
        if len(numbers) == 1
        else (numbers[0], numbers[1], numbers[2] if len(numbers) == 3 else 1)
    )
    if step == 0:
        raise ValueError("range() arg 3 must not be zero")
    length = max(0, (stop - start + step - (1 if step > 0 else -1)) // step)
    limit(caller, length, where)
    caller.charge(64 + 8 * length, where)
    result: list[object] = []
    for value in range(start, stop, step):
        await caller.work(1, where)
        caller.checked(value, where)
        caller.charge(size_of(value), where)
        result.append(value)
    return result


async def _extreme(
    caller: Caller,
    name: str,
    args: tuple[object, ...],
    kwargs: dict[str, object],
    where: Where,
) -> object:
    if not args or len(kwargs) > 2 or set(kwargs) - {"key", "default"}:
        raise TypeError(f"{name} expects values, key and optional default")
    if len(args) > 1 and "default" in kwargs:
        raise TypeError("default is allowed only with one iterable")
    characters = len(args) == 1 and type(args[0]) is str
    values: Sequence[object] = (
        cast(str, args[0])
        if characters
        else await copied(caller, args[0] if len(args) == 1 else args, where)
    )
    if not values:
        if "default" in kwargs:
            return kwargs["default"]
        raise ValueError(f"{name}() arg is an empty sequence")
    key = kwargs.get("key")
    best = values[0]
    if characters:
        caller.charge(size_of(best), where)
    best_key = best if key is None else await caller.call(key, (best,), {}, where)
    for index in range(1, len(values)):
        value = values[index]
        if characters:
            caller.charge(size_of(value), where)
        await caller.work(1, where)
        candidate = value if key is None else await caller.call(key, (value,), {}, where)
        if await compare(
            caller, ast.Lt() if name == "min" else ast.Gt(), candidate, best_key, where
        ):
            best, best_key = value, candidate
    return best


async def _isinstance(caller: Caller, value: object, types: object, where: Where) -> bool:
    pending = [types]
    while pending:
        await caller.work(1, where)
        target = pending.pop()
        if type(target) is tuple:
            for item in reversed(cast(tuple[object, ...], target)):
                await caller.work(1, where)
                pending.append(item)
        elif target is None:
            if value is None:
                return True
        elif type(target) is TypeValue and cast(TypeValue, target).python in (
            str,
            int,
            float,
            bool,
            list,
            tuple,
            dict,
        ):
            if isinstance(value, cast(TypeValue, target).python):
                return True
        else:
            raise TypeError("isinstance expects a script type, None or a tuple of them")
    return False


@dataclass(slots=True)
class _Object:
    pairs: list[tuple[str, object]]


async def _json_scan(caller: Caller, text: str, where: Where) -> None:
    """Bound nesting/items/numeric tokens before the native recursive decoder."""
    caller.checked(text, where)
    frames: list[tuple[str, int]] = []
    in_string = escaped = False
    token = 0
    fractional = False

    async def number() -> None:
        if token and not fractional:
            if token > caller.limits.digits:
                raise ScriptLimit("digits", str(caller.limits.digits), where)
            await caller.work(token * token, where)

    for at, char in enumerate(text):
        if at % 256 == 0:
            await caller.work(1, where)
        if in_string:
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
            continue
        if token and char not in "0123456789.eE+-":
            await number()
            token = 0
            fractional = False
        if frames and frames[-1][1] == 0 and char not in " \t\r\n]}":
            frames[-1] = frames[-1][0], 1
            limit(caller, 1, where)
        if char == '"':
            in_string = True
        elif char in "[{":
            if len(frames) >= caller.limits.depth:
                raise ScriptLimit("depth", "JSON decoding depth", where)
            frames.append((char, 0))
        elif char in "]}":
            if frames:
                frames.pop()
        elif char == "," and frames:
            kind, count = frames[-1]
            count += 1
            limit(caller, count, where)
            frames[-1] = kind, count
        if "0" <= char <= "9":
            token += 1
        elif char in ".eE" and token:
            fractional = True
    await number()
    # A JSON token needs at least one source character; 128 per source character
    # bounds headers, pair/list slots and scalar payloads of the temporary raw tree.
    caller.charge(128 * len(text), where)


@dataclass(slots=True)
class _DecodeFrame:
    entries: Iterator[tuple[object, object]]
    target: list[object] | dict[object, object]


async def _decoded(caller: Caller, root: object, where: Where) -> object:
    result: list[object] = []
    target: list[object] | dict[object, object] = result
    key: object = None
    value = root
    frames: list[_DecodeFrame] = []
    while True:
        await caller.work(1, where)
        if isinstance(value, _Object):
            copied_value: object = {}
            caller.charge(64, where)
            frame = _DecodeFrame(iter(value.pairs), cast(dict[object, object], copied_value))
        elif type(value) is list:
            copied_value = []
            caller.charge(64, where)
            frame = _DecodeFrame(
                iter(enumerate(cast(list[object], value))), cast(list[object], copied_value)
            )
        else:
            if type(value) is float and not math.isfinite(cast(float, value)):
                raise ValueError("JSON numbers must be finite")
            copied_value = made(caller, value, where)
            if type(value) is str:
                await scan(caller, cast(str, value), where)
            frame = None
        if type(target) is dict:
            await mapping_set(caller, cast(dict[object, object], target), key, copied_value, where)
        else:
            if target is not result:
                limit(caller, len(target) + 1, where)
                caller.charge(8, where)
            cast(list[object], target).append(copied_value)
        if frame is not None:
            frames.append(frame)
        while frames:
            parent = frames[-1]
            entry = next(parent.entries, None)
            await caller.work(1, where)
            if entry is None:
                frames.pop()
                continue
            key, value = entry
            target = parent.target
            if type(target) is dict:
                caller.charge(size_of(key), where)
                await scan(caller, cast(str, key), where)
            break
        else:
            return result[0]


def _constant(value: str) -> object:
    raise ValueError(f"{value} is not a JSON number")


def _json_integer(text: str) -> int:
    # Called only after the input scanner reserved the full digit-product work.
    negative = text.startswith("-")
    at = 1 if negative else 0
    result = 0
    while at < len(text):
        chunk = text[at : at + 256]
        result = result * 10 ** len(chunk) + int(chunk)
        at += len(chunk)
    return -result if negative else result


async def _parse_json(caller: Caller, text: str, where: Where) -> object:
    await _json_scan(caller, text, where)
    try:
        value: object = await asyncio.to_thread(
            json.loads,
            text,
            object_pairs_hook=_Object,
            parse_constant=_constant,
            parse_int=_json_integer,
        )
    except json.JSONDecodeError as error:
        raise ScriptError(
            "ValueError", f"text is not JSON: {error.msg} at character {error.pos}", where
        ) from error
    except ValueError as error:
        raise ScriptError("ValueError", f"text is not JSON: {error}", where) from error
    return await _decoded(caller, value, where)


async def _json_string(output: Text, value: str) -> None:
    await output.add('"')
    escapes = {
        '"': '\\"',
        "\\": "\\\\",
        "\b": "\\b",
        "\f": "\\f",
        "\n": "\\n",
        "\r": "\\r",
        "\t": "\\t",
    }
    for start in range(0, len(value), 256):
        await output.caller.work(1, output.where)
        parts = [
            escapes.get(char, f"\\u{ord(char):04x}" if ord(char) < 32 else char)
            for char in value[start : start + 256]
        ]
        await output.add("".join(parts))
    await output.add('"')


@dataclass(slots=True)
class _EncodeFrame:
    entries: Iterator[tuple[object, object]]
    mapping: bool
    first: bool = True


async def _to_json(caller: Caller, value: object, indent: object, where: Where) -> str:
    data = await to_data(caller, value, where)
    if indent is None:
        padding = None
    elif type(indent) is str:
        padding = cast(str, indent)
        caller.checked(padding, where)
    elif type(indent) in (int, bool):
        count = max(0, integer(indent))
        limit(caller, count, where, text=True)
        padding = cast(str, await binary(caller, ast.Mult(), " ", count, where))
    else:
        raise TypeError("indent must be an integer, string or None")
    output = Text(caller, where)
    frames: list[_EncodeFrame] = []
    current: object = data
    while True:
        await caller.work(1, where)
        if type(current) in (list, dict):
            mapping = type(current) is dict
            await output.add("{" if mapping else "[")
            entries = (
                iter(cast(dict[str, object], current).items())
                if mapping
                else iter(enumerate(cast(list[object], current)))
            )
            frames.append(_EncodeFrame(entries, mapping))
        elif type(current) is str:
            await _json_string(output, cast(str, current))
        elif current is None:
            await output.add("null")
        elif type(current) is bool:
            await output.add("true" if current else "false")
        else:
            await output.add(await text_of(caller, current, where))
        while frames:
            frame = frames[-1]
            pair = next(frame.entries, None)
            await caller.work(1, where)
            if pair is None:
                frames.pop()
                if padding is not None and not frame.first:
                    await output.add("\n")
                    await output.repeat(padding, len(frames))
                await output.add("}" if frame.mapping else "]")
                continue
            if not frame.first:
                await output.add(", " if padding is None else ",")
            if padding is not None:
                await output.add("\n")
                await output.repeat(padding, len(frames))
            frame.first = False
            key, current = pair
            if frame.mapping:
                await _json_string(output, cast(str, key))
                await output.add(": ")
            break
        else:
            return await output.finish()


async def _helpers(
    caller: Caller,
    name: str,
    args: tuple[object, ...],
    kwargs: dict[str, object],
    where: Where,
) -> object:
    if name == "unique":
        source, key = bind(args, kwargs, ("items", "key"), (None,), keywords=True)
        values: Sequence[object] = (
            cast(str, source) if type(source) is str else await copied(caller, source, where)
        )
        seen: dict[object, object] = {}
        result: list[object] = []
        caller.charge(128, where)
        for item in values:
            await caller.work(1, where)
            if type(source) is str:
                caller.charge(size_of(item), where)
            if type(key) is str:
                if type(item) is not dict:
                    raise TypeError("a field key requires dictionary items")
                chosen = await mapping_get(caller, cast(dict[object, object], item), key, where)
            else:
                chosen = item if key is None else await caller.call(key, (item,), {}, where)
            await keyed(caller, chosen, where)
            if not await compare(caller, ast.In(), chosen, seen, where):
                await mapping_set(caller, seen, chosen, True, where)
                caller.charge(8, where)
                result.append(item)
        return result
    if name == "chunks":
        source, number = bind(args, kwargs, ("items", "n"), keywords=True)
        size = integer(number)
        if size < 1:
            raise ValueError("chunks requires n >= 1")
        values = cast(str, source) if type(source) is str else await copied(caller, source, where)
        limit(caller, (len(values) - 1) // size + 1 if values else 0, where)
        result = []
        caller.charge(64, where)
        for start in range(0, len(values), size):
            await caller.work(1, where)
            limit(caller, min(size, len(values) - start), where)
            chunk: list[object] = []
            caller.charge(72, where)
            for index in range(start, min(start + size, len(values))):
                await caller.work(1, where)
                caller.charge(8, where)
                if type(source) is str:
                    caller.charge(size_of(values[index]), where)
                chunk.append(values[index])
            result.append(chunk)
        return result
    source, field = bind(args, kwargs, ("votes", "field"), keywords=True)
    values = cast(str, source) if type(source) is str else await copied(caller, source, where)
    total = yes = 0
    for vote in values:
        await caller.work(1, where)
        if vote is not None:
            if type(vote) is not dict:
                raise TypeError("majority requires dictionary votes or None")
            total += 1
            yes += bool(await mapping_get(caller, cast(dict[object, object], vote), field, where))
    return made(caller, yes * 2 > total, where)


async def _invoke(
    caller: Caller,
    name: str,
    args: tuple[object, ...],
    kwargs: dict[str, object],
    where: Where,
) -> object:
    if name in ("str", "int", "float", "bool", "list", "tuple", "dict"):
        return await _constructor(caller, name, args, kwargs, where)
    if name == "len":
        (value,) = bind(args, kwargs, ("object",))
        if type(value) not in (str, list, tuple, dict):
            raise TypeError(f"{type_name(value)} has no len()")
        return made(caller, len(cast(Any, value)), where)
    if name == "range":
        return await _range(caller, args, kwargs, where)
    if name in ("min", "max"):
        return await _extreme(caller, name, args, kwargs, where)
    if name == "sorted":
        if len(args) != 1:
            raise TypeError("sorted expects one iterable")
        key, reverse = bind(
            (), kwargs, ("key", "reverse"), (None, False), positional=0, keywords=True
        )
        return await sorted_values(caller, args[0], key, reverse, where)
    if name == "sum":
        if (
            not 1 <= len(args) <= 2
            or len(kwargs) > 1
            or set(kwargs) - {"start"}
            or (len(args) == 2 and "start" in kwargs)
        ):
            raise TypeError("sum expects iterable and optional start")
        result = args[1] if len(args) == 2 else kwargs.get("start", 0)
        if type(result) is str:
            raise TypeError("sum cannot sum strings; use join")
        if type(args[0]) is str:
            if args[0]:
                raise TypeError("sum cannot add string elements")
            return result
        for item in await copied(caller, args[0], where):
            result = await binary(caller, ast.Add(), result, item, where)
        return result
    if name == "reversed":
        (source,) = bind(args, kwargs, ("sequence",))
        values = await copied(caller, source, where)
        for at in range(len(values) // 2):
            await caller.work(1, where)
            values[at], values[-at - 1] = values[-at - 1], values[at]
        return values
    if name == "enumerate":
        source, start = bind(args, kwargs, ("iterable", "start"), (0,), keywords=True)
        begin = integer(start)
        values = await copied(caller, source, where)
        for index, item in enumerate(values):
            await caller.work(1, where)
            number = await binary(caller, ast.Add(), begin, index, where)
            caller.charge(80, where)
            values[index] = (number, item)
        return values
    if name == "zip":
        (strict,) = bind((), kwargs, ("strict",), (False,), positional=0, keywords=True)
        sources = [await copied(caller, arg, where) for arg in args]
        length = min((len(source) for source in sources), default=0)
        if strict and any(len(source) != length for source in sources):
            raise ValueError("zip() arguments have different lengths")
        caller.charge(64 + 8 * length, where)
        rows: list[object] = []
        for index in range(length):
            row: list[object] = []
            caller.charge(64 + 8 * len(sources), where)
            for source in sources:
                await caller.work(1, where)
                row.append(source[index])
            rows.append(await asyncio.to_thread(tuple, row) if len(row) > 1024 else tuple(row))
        return rows
    if name in ("any", "all"):
        (source,) = bind(args, kwargs, ("iterable",))
        if type(source) is str:
            if name == "all":
                await scan(caller, cast(str, source), where)
            else:
                await caller.work(1, where)
            return made(caller, True if name == "all" else bool(source), where)
        result = name == "all"
        for item in await copied(caller, source, where):
            await caller.work(1, where)
            if bool(item) != result:
                return made(caller, not result, where)
        return made(caller, result, where)
    if name == "isinstance":
        value, types = bind(args, kwargs, ("object", "classinfo"))
        return made(caller, await _isinstance(caller, value, types, where), where)
    if name in ("abs", "round"):
        given = bind(
            args,
            kwargs,
            ("number",) if name == "abs" else ("number", "ndigits"),
            () if name == "abs" else (None,),
            keywords=name == "round",
        )
        value = given[0]
        if type(value) not in (int, bool, float):
            raise TypeError(f"{name} requires a number")
        await _number_work(caller, value, where)
        reserve = (
            32 + (cast(int, value).bit_length() + (8 if name == "round" else 7)) // 8
            if type(value) in (int, bool)
            else 160
            if name == "round" and given[1] is None
            else 24
        )
        caller.charge(reserve, where)
        if name == "abs":
            return caller.checked(abs(cast(Any, value)), where)
        ndigits = None if given[1] is None else integer(given[1])
        if ndigits is not None:
            digits = (
                cast(int, value).bit_length() * 30103 // 100000 + 1
                if type(value) in (int, bool)
                else 0
            )
            if type(value) in (int, bool) and ndigits < -digits:
                return 0
            if type(value) is float:
                ndigits = min(400, max(-400, ndigits))
        return caller.checked(round(cast(Any, value), ndigits), where)
    if name == "parse_json":
        (text,) = bind(args, kwargs, ("text",), keywords=True)
        return await _parse_json(caller, string(text), where)
    if name == "to_json":
        value, indent = bind(args, kwargs, ("value", "indent"), (None,), keywords=True)
        return await _to_json(caller, value, indent, where)
    if name in ("unique", "chunks", "majority"):
        return await _helpers(caller, name, args, kwargs, where)
    if name == "print":
        (separator,) = bind((), kwargs, ("sep",), (" ",), positional=0, keywords=True)
        sep = " " if separator is None else string(separator)
        values: list[object] = []
        for value in args:
            values.append(await text_of(caller, value, where))
        caller.log(await joined(caller, sep, values, where))
        return made(caller, None, where)
    raise AssertionError(f"missing builtin {name}")


def _native(name: str) -> Native:
    async def call(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        with errors(where):
            await caller.work(1, where)
            for value in args:
                await caller.work(1, where)
                caller.checked(value, where)
            for value in kwargs.values():
                await caller.work(1, where)
                caller.checked(value, where)
            return await _invoke(caller, name, args, kwargs, where)

    return call


_TYPES = (str, int, float, bool, list, tuple, dict)
_NAMES = (
    "len range min max sum sorted reversed enumerate zip abs round any all isinstance "
    "parse_json to_json unique chunks majority print"
)
BUILTINS: Mapping[str, object] = {
    **{name: Builtin(name, _native(name)) for name in _NAMES.split()},
    **{kind.__name__: TypeValue(kind.__name__, kind, _native(kind.__name__)) for kind in _TYPES},
}

"""Operator semantics and metering, with no interpreter or scheduler dependency."""

from __future__ import annotations

import ast
import asyncio
import math
import operator
import sys
from collections.abc import Callable, Mapping, Sequence
from dataclasses import replace
from typing import Any, cast

import pytest

from clavilux.workflows.script import operators
from clavilux.workflows.script.errors import ScriptError, ScriptLimit, Where
from clavilux.workflows.script.operators import (
    binary,
    compare,
    formatted,
    keyed,
    mapping_clear,
    mapping_delete,
    mapping_get,
    mapping_popitem,
    mapping_set,
    mapping_setdefault,
    unary,
)
from clavilux.workflows.script.values import Builtin, Limits, size_of

HERE = Where(7, 9)
DEFAULT_LIMITS = Limits()


class Meter:
    """A shallow Caller whose work boundary is under each test's control."""

    def __init__(
        self,
        limits: Limits = DEFAULT_LIMITS,
        *,
        on_work: Callable[[int], None] | None = None,
        yielding: bool = False,
    ) -> None:
        self.limits = limits
        self.steps = 0
        self.allocated = 0
        self.calls = 0
        self.on_work = on_work
        self.yielding = yielding
        self.digit_bound = 10**limits.digits

    async def call(
        self, function: object, args: Sequence[object], kwargs: Mapping[str, object], where: Where
    ) -> object:
        raise AssertionError("an operator must not call a script function")

    def charge(self, size: int, where: Where) -> None:
        assert size >= 0
        self.allocated += size
        if self.allocated > self.limits.allocation:
            raise ScriptLimit("allocation", "test allocation", where)

    def checked(self, value: object, where: Where) -> object:
        if type(value) is str and len(value) > self.limits.string:
            raise ScriptLimit("string", "test string", where)
        if (
            type(value) in (list, tuple, dict)
            and len(cast(Sequence[object], value)) > self.limits.items
        ):
            raise ScriptLimit("items", "test items", where)
        if type(value) is int and abs(value) >= self.digit_bound:
            raise ScriptLimit("digits", "test digits", where)
        return value

    async def work(self, units: int, where: Where) -> None:
        assert units >= 0
        self.steps += units
        self.calls += 1
        if self.steps > self.limits.steps:
            raise ScriptLimit("steps", "test steps", where)
        if self.on_work is not None:
            self.on_work(self.calls)
        if self.yielding:
            await asyncio.sleep(0)

    def log(self, text: str) -> None:
        raise AssertionError("an operator must not log")


async def _native(
    caller: object, args: tuple[object, ...], kwargs: dict[str, object], where: Where
) -> object:
    return None


@pytest.mark.parametrize(
    ("node", "operation"),
    [
        (ast.UAdd(), operator.pos),
        (ast.USub(), operator.neg),
        (ast.Invert(), operator.invert),
        (ast.Not(), operator.not_),
    ],
)
@pytest.mark.parametrize("value", [None, False, True, -17, 0, 11, 1.25, "", "x", [], [1], (), {}])
async def test_unary_matches_python(
    node: ast.unaryop, operation: Callable[[Any], object], value: object
) -> None:
    # A script reads ~ on a bool as Python 3.11 does, as ~ on its int, which 3.12 deprecates.
    native = int(value) if isinstance(node, ast.Invert) and type(value) is bool else value
    try:
        expected = operation(native)
    except (TypeError, ValueError) as error:
        expected_kind = type(error).__name__
        with pytest.raises(ScriptError) as caught:
            await unary(Meter(), node, value, HERE)
        assert caught.value.kind == expected_kind
        assert caught.value.where == HERE
    else:
        result = await unary(Meter(), node, value, HERE)
        assert result == expected
        assert type(result) is type(expected)


BINARY: list[tuple[ast.operator, Callable[[Any, Any], object]]] = [
    (ast.Add(), operator.add),
    (ast.Sub(), operator.sub),
    (ast.Mult(), operator.mul),
    (ast.Div(), lambda a, b: a / b),
    (ast.FloorDiv(), lambda a, b: a // b),
    (ast.Mod(), operator.mod),
    (ast.Pow(), lambda a, b: a**b),
    (ast.LShift(), lambda a, b: a << b),
    (ast.RShift(), lambda a, b: a >> b),
    (ast.BitAnd(), lambda a, b: a & b),
    (ast.BitOr(), lambda a, b: a | b),
    (ast.BitXor(), lambda a, b: a ^ b),
]


@pytest.mark.parametrize(("node", "operation"), BINARY)
@pytest.mark.parametrize(("left", "right"), [(-7, 3), (12, -2), (0, 0), (True, False), (1.25, 2.0)])
async def test_numeric_matches_python(
    node: ast.operator, operation: Callable[[Any, Any], object], left: object, right: object
) -> None:
    try:
        expected = operation(left, right)
    except (TypeError, ValueError, ZeroDivisionError, OverflowError) as error:
        expected_kind = type(error).__name__
        with pytest.raises(ScriptError) as caught:
            await binary(Meter(), node, left, right, HERE)
        assert caught.value.kind == expected_kind
        assert caught.value.where == HERE
    else:
        assert await binary(Meter(), node, left, right, HERE) == expected


@pytest.mark.parametrize(
    ("node", "left", "right", "expected"),
    [
        (ast.Add(), "ab", "中", "ab中"),
        (ast.Add(), [1], [2], [1, 2]),
        (ast.Add(), (1,), (2,), (1, 2)),
        (ast.Mult(), "ab", 3, "ababab"),
        (ast.Mult(), 2, [1], [1, 1]),
        (ast.Mult(), (1, 2), -1, ()),
        (ast.Mult(), 2, (1,), (1, 1)),
        (ast.Mult(), "", 10**100, ""),
        (ast.Mult(), [], 0, []),
        (ast.BitOr(), {1: "a", 2: "b"}, {1: "c"}, {1: "c", 2: "b"}),
    ],
)
async def test_sequences_and_dict_union(
    node: ast.operator, left: object, right: object, expected: object
) -> None:
    assert await binary(Meter(), node, left, right, HERE) == expected


@pytest.mark.parametrize(
    ("node", "left", "right"),
    [
        (ast.Add(), [], ()),
        (ast.Mult(), "x", 1.5),
        (ast.MatMult(), 1, 2),
        (ast.Add(), None, 1),
        (ast.Pow(), -1, 0.5),
    ],
)
async def test_bad_binary_types(node: ast.operator, left: object, right: object) -> None:
    with pytest.raises(ScriptError, match="TypeError"):
        await binary(Meter(), node, left, right, HERE)


@pytest.mark.parametrize(
    ("node", "operation"),
    [
        (ast.Eq(), operator.eq),
        (ast.NotEq(), operator.ne),
        (ast.Lt(), operator.lt),
        (ast.LtE(), operator.le),
        (ast.Gt(), operator.gt),
        (ast.GtE(), operator.ge),
    ],
)
@pytest.mark.parametrize(
    ("left", "right"),
    [
        (1, 1.0),
        (False, 0),
        (None, None),
        ("a中", "a文"),
        ("a", "aa"),
        ("", ""),
        ([1, [2]], [1, [3]]),
        ([1], [1, 2]),
        ((1, 2), (1, 2)),
        ([], []),
        ({"x": [1]}, {"x": [1]}),
        ({"x": 1}, {"y": 1}),
        ([], ()),
        (None, 1),
    ],
)
async def test_comparisons_match_python(
    node: ast.cmpop, operation: Callable[[Any, Any], object], left: object, right: object
) -> None:
    try:
        expected = operation(left, right)
    except TypeError:
        with pytest.raises(ScriptError, match="TypeError"):
            await compare(Meter(), node, left, right, HERE)
    else:
        assert await compare(Meter(), node, left, right, HERE) is expected


@pytest.mark.parametrize(
    ("needle", "container"),
    [
        (2, [1, 2]),
        (4, (1, 2)),
        ("bc", "abcd"),
        ("ac", "abcd"),
        ("", ""),
        ("too long", "x"),
        ((1, 2), {(1, 2): "value"}),
        (None, {None: 1}),
        ("x", {}),
    ],
)
async def test_membership(needle: Any, container: Any) -> None:
    assert await compare(Meter(), ast.In(), needle, container, HERE) is (needle in container)
    assert await compare(Meter(), ast.NotIn(), needle, container, HERE) is (needle not in container)


@pytest.mark.parametrize(("needle", "container"), [(1, "123"), (1, 1), ([], {})])
async def test_membership_errors(needle: object, container: object) -> None:
    with pytest.raises(ScriptError, match="TypeError"):
        await compare(Meter(), ast.In(), needle, container, HERE)


@pytest.mark.parametrize(("left", "right"), [(None, None), (None, 1), (1, True), (False, 0)])
async def test_identity_constants(left: object, right: object) -> None:
    assert await compare(Meter(), ast.Is(), left, right, HERE) is (left is right)
    assert await compare(Meter(), ast.IsNot(), left, right, HERE) is (left is not right)


async def test_identity_and_unknown_operator_errors() -> None:
    for node in (ast.Is(), ast.IsNot(), ast.cmpop()):
        with pytest.raises(ScriptError, match="TypeError"):
            await compare(Meter(), node, 1, 1, HERE)
    with pytest.raises(ScriptError, match="unknown unary"):
        await unary(Meter(), ast.unaryop(), 1, HERE)


async def test_nan_member_identity_and_wrapper_identity() -> None:
    nan = float("nan")
    assert not await compare(Meter(), ast.Eq(), nan, nan, HERE)
    assert await compare(Meter(), ast.Eq(), [nan], [nan], HERE)
    assert await compare(Meter(), ast.In(), nan, [nan], HERE)
    native = Builtin("native", _native)
    assert await compare(Meter(), ast.Eq(), native, native, HERE)
    assert not await compare(Meter(), ast.Eq(), native, Builtin("native", _native), HERE)


async def test_deep_comparison_uses_explicit_stack() -> None:
    a: object = 1
    b: object = 1
    for _ in range(1600):
        a, b = [a], [b]
    meter = Meter()
    assert await compare(meter, ast.Eq(), a, b, HERE)
    assert meter.steps > 3200


@pytest.mark.parametrize("mode", ["list", "dict", "membership", "order"])
async def test_cycles_are_script_type_errors(mode: str) -> None:
    cycle: list[object] = []
    cycle.append(cycle)
    left: object = cycle
    right: object = cycle
    node: ast.cmpop = ast.Eq()
    if mode == "dict":
        mapping: dict[object, object] = {}
        mapping["self"] = mapping
        left = right = mapping
    elif mode == "membership":
        node, right = ast.In(), [cycle]
    elif mode == "order":
        node = ast.Lt()
    with pytest.raises(ScriptError, match="cycle"):
        await compare(Meter(), node, left, right, HERE)


async def test_shared_dag_expansions_are_charged() -> None:
    shared: object = [0]
    for _ in range(48):
        shared = [shared, shared]
    meter = Meter(replace(Limits(), steps=1000))
    with pytest.raises(ScriptLimit) as caught:
        await compare(meter, ast.Eq(), shared, shared, HERE)
    assert caught.value.kind == "steps"
    assert meter.steps <= 1002


@pytest.mark.parametrize(
    ("text", "count"),
    [("", 200000), ("x", -1), ("x", 200000), ("文" * 257, 37), ("z" * 4097, 2)],
)
async def test_text_repeat_batches_preserve_step_and_allocation_cost(text: str, count: int) -> None:
    meter = Meter()
    assert await binary(meter, ast.Mult(), text, count, HERE) == text * count
    assert meter.steps == 1 + ((len(text) + 255) // 256) * max(count, 0)
    assert meter.allocated == 64 + 4 * len(text) * max(count, 0)
    if len(text) == 1 and count == 200000:
        assert meter.calls == 1 + (count + 4095) // 4096


@pytest.mark.parametrize(
    "mode", ["equal", "order", "contains", "repeat", "text_repeat", "join", "format", "percent"]
)
async def test_long_work_can_be_cancelled(mode: str) -> None:
    def cancel(call: int) -> None:
        if call == 8:
            raise asyncio.CancelledError

    meter = Meter(on_work=cancel)
    text = "x" * 50000

    async def run() -> None:
        if mode == "equal":
            await compare(meter, ast.Eq(), text, text, HERE)
        elif mode == "order":
            await compare(meter, ast.Lt(), text, text, HERE)
        elif mode == "contains":
            await compare(meter, ast.In(), "xy", text, HERE)
        elif mode == "repeat":
            await binary(meter, ast.Mult(), [1], 100, HERE)
        elif mode == "text_repeat":
            await binary(meter, ast.Mult(), "x", 200000, HERE)
        elif mode == "join":
            await binary(meter, ast.Add(), [0] * 10000, [1], HERE)
        elif mode == "format":
            await formatted(meter, text, ord("r"), "", HERE)
        else:
            await binary(meter, ast.Mod(), "%s%s%s%s", (text, text, text, text), HERE)

    with pytest.raises(asyncio.CancelledError):
        await run()
    assert meter.calls == 8


@pytest.mark.parametrize(
    ("node", "left", "right", "limits", "kind"),
    [
        (ast.Pow(), 10, 10000, replace(Limits(), digits=10), "digits"),
        (ast.LShift(), 1, 100000, replace(Limits(), digits=10), "digits"),
        (ast.Mult(), 10**8, 10**8, replace(Limits(), digits=10), "digits"),
        (ast.Add(), "123", "456", replace(Limits(), string=5), "string"),
        (ast.Mult(), "x", 1000000, replace(Limits(), string=20), "string"),
        (ast.Add(), [1, 2], [3], replace(Limits(), items=2), "items"),
        (ast.Mult(), (1,), 1000000, replace(Limits(), items=10), "items"),
        (ast.Add(), "abc", "def", replace(Limits(), allocation=70), "allocation"),
    ],
)
async def test_growth_is_rejected_before_native_result(
    node: ast.operator, left: object, right: object, limits: Limits, kind: str
) -> None:
    meter = Meter(limits)
    with pytest.raises(ScriptLimit) as caught:
        await binary(meter, node, left, right, HERE)
    assert caught.value.kind == kind
    assert meter.steps < 1000


async def test_zero_base_and_negative_shifts() -> None:
    assert await binary(Meter(), ast.LShift(), 0, 10**100, HERE) == 0
    assert await binary(Meter(), ast.Pow(), -1, 10**100, HERE) == 1
    for node in (ast.LShift(), ast.RShift()):
        with pytest.raises(ScriptError, match="ValueError"):
            await binary(Meter(), node, 1, -1, HERE)


async def test_integer_work_is_reserved_before_operation() -> None:
    meter = Meter(replace(Limits(), steps=100))
    with pytest.raises(ScriptLimit) as caught:
        await binary(meter, ast.Mult(), 10**100, 10**100, HERE)
    assert caught.value.kind == "steps"
    assert meter.allocated == 0


async def test_sequence_allocation_and_aliasing() -> None:
    child: list[object] = []
    meter = Meter()
    result = await binary(meter, ast.Mult(), [child], 2, HERE)
    assert isinstance(result, list)
    assert result[0] is child
    assert result[1] is child
    assert meter.allocated == size_of(cast(list[object], result))
    meter = Meter()
    result = await binary(meter, ast.Add(), (1,), (2, 3), HERE)
    assert meter.allocated == size_of(result)


async def test_join_alias_growth_stays_bounded() -> None:
    left = [0]

    def grow(call: int) -> None:
        if call == 2:
            left.extend([1] * 2000)

    meter = Meter(replace(Limits(), items=3), on_work=grow)
    result = await binary(meter, ast.Add(), left, [2], HERE)
    assert result == [0, 2]
    assert meter.allocated == size_of(result)


async def test_repeat_alias_shrink_is_a_script_error() -> None:
    source = [1]

    def shrink(call: int) -> None:
        if call == 2:
            source.clear()

    with pytest.raises(ScriptError, match="IndexError"):
        await binary(Meter(on_work=shrink), ast.Mult(), source, 2, HERE)


@pytest.mark.parametrize(
    ("value", "conversion", "spec"),
    [
        (12, -1, ""),
        (1.25, -1, "+08.2f"),
        (-0.0, -1, "z.1f"),
        (1234567, -1, "_d"),
        (255, -1, "#08x"),
        (True, -1, "05d"),
        (1.2e40, -1, ".6g"),
        (math.inf, -1, "^.2f"),
        ("hello", -1, "*^12.3s"),
        ("中\n", ord("r"), ">12"),
        ("中文", ord("a"), ""),
        ([1, "x"], ord("s"), ""),
        ({"x": 1}, ord("r"), ""),
        (1.0, -1, "010,.2f"),
        (1234, -1, "010,d"),
        (12, -1, "0000000000005d"),
        (True, -1, "\u0660"),
        (12, -1, "\uff18d"),
        (1.25, -1, ".\u0663f"),
        (1e128, -1, ".129g"),
        (-1e-200, -1, "z.300f"),
    ],
)
async def test_formatted_matches_python(value: Any, conversion: int, spec: str) -> None:
    conversions: dict[int, Callable[[object], object]] = {
        -1: lambda x: x,
        ord("s"): str,
        ord("r"): repr,
        ord("a"): ascii,
    }
    converted = conversions[conversion](value)
    assert await formatted(Meter(), value, conversion, spec, HERE) == format(converted, spec)


@pytest.mark.parametrize(
    ("value", "conversion", "spec"),
    [
        (1, ord("x"), ""),
        ([], -1, "s"),
        ("x", -1, "+s"),
        (1, -1, ".f"),
        (1, -1, "dd"),
        (1, -1, ".3d"),
        (1.2, -1, "d"),
        (1, -1, "=+z#0,.2f"),
    ],
)
async def test_format_errors(value: object, conversion: int, spec: str) -> None:
    if conversion not in (-1, ord("s"), ord("r"), ord("a")):
        expected = "ValueError"
    else:
        try:
            format(value, spec)
        except (ValueError, TypeError) as error:
            expected = type(error).__name__
        else:
            assert await formatted(Meter(), value, conversion, spec, HERE) == format(value, spec)
            return
    with pytest.raises(ScriptError) as caught:
        await formatted(Meter(), value, conversion, spec, HERE)
    assert caught.value.kind == expected


@pytest.mark.parametrize(
    ("text", "value"),
    [
        ("%s", [1, "中"]),
        ("%r %a", ("中", "文")),
        ("%+08.3d", 12),
        ("%#x %#o", (255, 7)),
        ("%.2f/%e/%g", (1.25, 3.5, 10000)),
        ("%*.*f", (9, 3, 1.25)),
        ("%*.*s", (-8, -1, "abcdef")),
        ("%(x)s %(y)04d", {"x": "a", "y": 7}),
        ("%(a(b))s", {"a(b)": "yes"}),
        ("%%", ()),
        ("literal", {}),
        ("literal", []),
        ("%c/%c", (65, "中")),
        ("%ld %hd %Ld", (1, 2, 3)),
        ("%.s", "abcdef"),
        ("%00000000005d", 7),
        ("%--++##0012d", -7),
        ("%d", 2.5),
        ("%i", True),
        ("%u", -8),
        ("%.129g", 1e128),
    ],
)
async def test_percent_matches_python(text: str, value: Any) -> None:
    assert await binary(Meter(), ast.Mod(), text, value, HERE) == text % value


@pytest.mark.parametrize(
    ("text", "value"),
    [
        ("%", 1),
        ("%q", 1),
        ("%d", ()),
        ("%d", (1, 2)),
        ("%d", "x"),
        ("%x", 1.2),
        ("%c", "ab"),
        ("%c", -1),
        ("%c", 0x110000),
        ("%c", []),
        ("%*s", ("bad", "x")),
        ("%.*f", ("bad", 1.0)),
        ("%(missing)s", {}),
        ("%(x)s", []),
        ("%(x", {}),
        ("%(x)s %s", {"x": 1}),
        ("%(x)*s", {"x": 3}),
        ("literal", 1),
        ("%s%s", (1,)),
        ("%lld", 2),
    ],
)
async def test_percent_errors_match_python(text: str, value: Any) -> None:
    with pytest.raises((TypeError, ValueError, KeyError, OverflowError)) as native:
        _ = text % value
    with pytest.raises(ScriptError) as caught:
        await binary(Meter(), ast.Mod(), text, value, HERE)
    assert caught.value.kind == type(native.value).__name__


@pytest.mark.parametrize("spec", ["1000000s", ".1000000s", "9" * 1000, "0" * 5000 + "100000s"])
async def test_format_width_and_precision_preflight(spec: str) -> None:
    meter = Meter(replace(Limits(), string=10000))
    with pytest.raises(ScriptLimit) as caught:
        await formatted(meter, "x", -1, spec, HERE)
    assert caught.value.kind == "string"
    assert meter.allocated == 0


@pytest.mark.parametrize(
    ("text", "value"),
    [("%1000000s", "x"), ("%.*f", (1000000, 1.0)), ("%*s", (1000000, "x")), ("%.1000000f", 1.0)],
)
async def test_percent_width_preflight(text: str, value: object) -> None:
    with pytest.raises(ScriptLimit) as caught:
        await binary(Meter(replace(Limits(), string=100)), ast.Mod(), text, value, HERE)
    assert caught.value.kind == "string"


async def test_percent_long_mapping_key_rejected_before_lookup() -> None:
    with pytest.raises(ScriptLimit, match="dictionary key"):
        await binary(Meter(), ast.Mod(), "%(" + "x" * 4097 + ")s", {}, HERE)


@pytest.mark.parametrize(
    "mode", ["join", "tuple", "repeat", "format", "percent", "bigint", "percent_int"]
)
async def test_long_immutable_operations_use_worker(
    monkeypatch: pytest.MonkeyPatch, mode: str
) -> None:
    calls: list[Callable[..., Any]] = []

    async def threaded(function: Callable[..., Any], *args: Any, **kwargs: Any) -> Any:
        calls.append(function)
        return function(*args, **kwargs)

    monkeypatch.setattr(asyncio, "to_thread", threaded)
    if mode == "join":
        assert await binary(Meter(), ast.Add(), "x" * 4096, "y", HERE) == "x" * 4096 + "y"
    elif mode == "tuple":
        assert await binary(Meter(), ast.Add(), (1,) * 1024, (2,), HERE) == (1,) * 1024 + (2,)
    elif mode == "repeat":
        assert await binary(Meter(), ast.Mult(), (1,), 1025, HERE) == (1,) * 1025
    elif mode == "format":
        assert await formatted(Meter(), 1.25, -1, ".5000f", HERE) == format(1.25, ".5000f")
    elif mode == "percent":
        token = "%.5000f"
        assert await binary(Meter(), ast.Mod(), token, 1.25, HERE) == token % 1.25
    elif mode == "bigint":
        assert await formatted(Meter(), 10**1200, -1, "d", HERE) == str(10**1200)
    else:
        assert await binary(Meter(), ast.Mod(), "%d", 10**1200, HERE) == str(10**1200)
    assert calls


async def test_short_format_stays_on_loop(monkeypatch: pytest.MonkeyPatch) -> None:
    async def forbidden(*args: object, **kwargs: object) -> object:
        raise AssertionError("short native work must not require a thread")

    monkeypatch.setattr(asyncio, "to_thread", forbidden)
    assert await formatted(Meter(), "x", -1, ">3", HERE) == "  x"
    assert await binary(Meter(), ast.Mod(), "%3s", "x", HERE) == "  x"


async def test_cancel_worker_returns_no_result(monkeypatch: pytest.MonkeyPatch) -> None:
    async def cancelled(*args: object, **kwargs: object) -> object:
        raise asyncio.CancelledError

    monkeypatch.setattr(asyncio, "to_thread", cancelled)
    with pytest.raises(asyncio.CancelledError):
        await formatted(Meter(), 1, -1, "5000d", HERE)


async def test_mapping_slots_aliases_and_last_pair() -> None:
    meter = Meter()
    mapping: dict[object, object] = {}
    await mapping_set(meter, mapping, None, "nil", HERE)
    await mapping_set(meter, mapping, True, "bool", HERE)
    await mapping_set(meter, mapping, 1.0, "replacement", HERE)
    assert meter.allocated == 32
    assert await mapping_get(meter, mapping, 1, HERE) == "replacement"
    assert await mapping_get(meter, mapping, None, HERE) == "nil"
    assert await mapping_delete(meter, mapping, 1, HERE) == "replacement"
    assert await mapping_popitem(meter, mapping, HERE) == (None, "nil")
    assert meter.allocated == 112
    assert mapping == {}
    await mapping_clear(meter, mapping, HERE)


async def test_mapping_nan_keys_use_identity() -> None:
    a, b = float("nan"), float("nan")
    mapping: dict[object, object] = {}
    await mapping_set(Meter(), mapping, a, 1, HERE)
    await mapping_set(Meter(), mapping, b, 2, HERE)
    assert len(mapping) == 2
    assert await mapping_get(Meter(), mapping, a, HERE) == 1


@pytest.mark.parametrize("mode", ["get", "delete", "popitem"])
async def test_mapping_missing(mode: str) -> None:
    async def run() -> None:
        if mode == "get":
            await mapping_get(Meter(), {}, "missing", HERE)
        elif mode == "delete":
            await mapping_delete(Meter(), {}, "missing", HERE)
        else:
            await mapping_popitem(Meter(), {}, HERE)

    with pytest.raises(ScriptError) as caught:
        await run()
    assert caught.value.kind == "KeyError"
    assert caught.value.where == HERE


@pytest.mark.parametrize("key", ["x" * 4097, (0,) * 1024, [1], {1: 2}, object()])
async def test_mapping_refuses_invalid_or_indivisible_key(key: object) -> None:
    mapping: dict[object, object] = {"kept": 1}
    with pytest.raises((ScriptError, ScriptLimit)):
        await mapping_set(Meter(), mapping, key, 2, HERE)
    assert mapping == {"kept": 1}


async def test_dictionary_key_boundary_and_shared_tuple() -> None:
    assert await keyed(Meter(), "x" * 4096, HERE) == "x" * 4096
    assert await keyed(Meter(), (0,) * 1023, HERE) == (0,) * 1023
    dag: object = (0,)
    for _ in range(48):
        dag = (dag, dag)
    meter = Meter()
    with pytest.raises(ScriptLimit, match="native batch"):
        await keyed(meter, dag, HERE)
    assert meter.steps < 3000


async def test_hash_collision_work_rejected_before_mutation() -> None:
    # Multiples of this modulus are deliberate equal-hash integers. The hash is used
    # only to exercise the indivisible CPython collision-chain bound, never as an id.
    modulus = sys.hash_info.modulus
    mapping: dict[object, object] = {modulus * i: i for i in range(300)}
    before = mapping.copy()
    with pytest.raises(ScriptLimit, match="collisions"):
        await mapping_set(Meter(), mapping, modulus * 301, "new", HERE)
    assert mapping == before


async def test_mapping_limit_before_new_slot_but_not_replacement() -> None:
    meter = Meter(replace(Limits(), items=1))
    mapping: dict[object, object] = {1: 2}
    await mapping_set(meter, mapping, 1, 3, HERE)
    assert meter.allocated == 0
    with pytest.raises(ScriptLimit) as caught:
        await mapping_set(meter, mapping, 2, 4, HERE)
    assert caught.value.kind == "items"
    assert mapping == {1: 3}


@pytest.mark.parametrize("mode", ["set", "delete"])
async def test_mapping_cancellation_does_not_write(mode: str) -> None:
    mapping: dict[object, object] = {"a": 1, "b": 2}

    def stop(call: int) -> None:
        if call == 4:
            raise asyncio.CancelledError

    async def run() -> None:
        if mode == "set":
            await mapping_set(Meter(on_work=stop), mapping, "c", 3, HERE)
        else:
            await mapping_delete(Meter(on_work=stop), mapping, "b", HERE)

    with pytest.raises(asyncio.CancelledError):
        await run()
    assert mapping == {"a": 1, "b": 2}
    # A cancelled writer must release its lease so a later writer can finish.
    await mapping_set(Meter(), mapping, "c", 3, HERE)
    assert mapping["c"] == 3


async def test_two_alias_writers_serialize() -> None:
    mapping: dict[object, object] = {}
    await asyncio.gather(
        mapping_set(Meter(yielding=True), mapping, "same", 1, HERE),
        mapping_set(Meter(yielding=True), mapping, "same", 2, HERE),
    )
    assert mapping == {"same": 2}
    await mapping_clear(Meter(yielding=True), mapping, HERE)
    assert mapping == {}


async def test_concurrent_setdefault_returns_one_value_and_charges_one_slot() -> None:
    mapping: dict[object, object] = {}
    first, second = Meter(yielding=True), Meter(yielding=True)
    values = await asyncio.gather(
        mapping_setdefault(first, mapping, "same", 1, HERE),
        mapping_setdefault(second, mapping, "same", 2, HERE),
    )
    assert values == [1, 1]
    assert mapping == {"same": 1}
    assert first.allocated + second.allocated == 16


@pytest.mark.parametrize("budget", ["items", "allocation", "steps"])
async def test_setdefault_reserves_before_mutating(budget: str) -> None:
    mapping: dict[object, object] = {"old": None}
    meter = Meter(replace(Limits(), **{budget: 0 if budget != "items" else 1}))
    if budget != "steps":
        assert await mapping_setdefault(meter, mapping, "old", 3, HERE) is None
        assert meter.allocated == 0
    with pytest.raises(ScriptLimit) as caught:
        await mapping_setdefault(meter, mapping, "new", 2, HERE)
    assert caught.value.kind == budget
    assert mapping == {"old": None}
    assert await mapping_setdefault(Meter(), mapping, "new", 4, HERE) == 4


async def test_cancelled_setdefault_releases_the_writer_without_inserting() -> None:
    mapping: dict[object, object] = {}

    def stop(call: int) -> None:
        raise asyncio.CancelledError

    with pytest.raises(asyncio.CancelledError):
        await mapping_setdefault(Meter(on_work=stop), mapping, "key", 1, HERE)
    assert mapping == {}
    assert await mapping_setdefault(Meter(), mapping, "key", 2, HERE) == 2


async def test_cancelled_lock_waiter_does_not_remove_owners_lease() -> None:
    entered, release = asyncio.Event(), asyncio.Event()

    class Paused(Meter):
        async def work(self, units: int, where: Where) -> None:
            entered.set()
            await release.wait()
            await super().work(units, where)

    mapping: dict[object, object] = {}
    first = asyncio.create_task(mapping_set(Paused(), mapping, "a", 1, HERE))
    await entered.wait()
    second = asyncio.create_task(mapping_set(Meter(), mapping, "b", 2, HERE))
    await asyncio.sleep(0)
    second.cancel()
    with pytest.raises(asyncio.CancelledError):
        await second
    release.set()
    await first
    await mapping_set(Meter(), mapping, "c", 3, HERE)
    assert mapping == {"a": 1, "c": 3}


async def test_mutation_during_dictionary_read_is_located() -> None:
    mapping: dict[object, object] = {"a": 1, "b": 2}

    def mutate(call: int) -> None:
        if call == 4:
            mapping["c"] = 3

    with pytest.raises(ScriptError) as caught:
        await mapping_get(Meter(on_work=mutate), mapping, ("missing",), HERE)
    assert caught.value.kind == "ValueError"
    assert caught.value.where == HERE


@pytest.mark.parametrize(
    "failure", [MemoryError, RecursionError, RuntimeError, asyncio.CancelledError]
)
async def test_native_failures_and_program_faults(failure: type[BaseException]) -> None:
    def fail(call: int) -> None:
        raise failure("test failure")

    expected = ScriptLimit if failure in (MemoryError, RecursionError) else failure
    with pytest.raises(expected) as caught:
        await binary(Meter(on_work=fail), ast.Add(), 1, 2, HERE)
    if isinstance(caught.value, ScriptLimit):
        assert caught.value.kind == ("allocation" if failure is MemoryError else "depth")


async def test_host_object_methods_are_never_invoked() -> None:
    class Hostile:
        def __eq__(self, other: object) -> bool:
            raise AssertionError("host equality called")

        def __repr__(self) -> str:
            raise AssertionError("host repr called")

        def __bool__(self) -> bool:
            raise AssertionError("host truth called")

    value = Hostile()
    with pytest.raises(ScriptError, match="TypeError"):
        await unary(Meter(), ast.Not(), value, HERE)
    with pytest.raises(ScriptError, match="TypeError"):
        await compare(Meter(), ast.Eq(), value, value, HERE)
    with pytest.raises(ScriptError, match="TypeError"):
        await formatted(Meter(), value, -1, "", HERE)


async def test_bad_native_hash_is_not_exposed(monkeypatch: pytest.MonkeyPatch) -> None:
    def fail_hash(value: object) -> int:
        raise MemoryError

    monkeypatch.setattr(operators, "hash", fail_hash, raising=False)
    mapping: dict[object, object] = {}
    with pytest.raises(ScriptLimit) as caught:
        await mapping_set(Meter(), mapping, (1,), 2, HERE)
    assert caught.value.kind == "allocation"
    assert mapping == {}


@pytest.mark.parametrize("mode", ["formatted", "percent"])
async def test_formatting_shared_dag_hits_work_limit(mode: str) -> None:
    value: object = [0]
    for _ in range(48):
        value = [value, value]
    meter = Meter(replace(Limits(), steps=2000))

    async def run() -> object:
        if mode == "formatted":
            return await formatted(meter, value, ord("r"), "", HERE)
        return await binary(meter, ast.Mod(), "%s", value, HERE)

    with pytest.raises(ScriptLimit) as caught:
        await run()
    assert caught.value.kind == "steps"
    assert meter.steps <= 2010


async def test_general_format_notation_switch_is_preflighted(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    formats: list[str] = []

    def observed(value: object, spec: str) -> str:
        formats.append(spec)
        return format(value, spec)

    monkeypatch.setattr(operators, "format", observed, raising=False)
    precision_meter = Meter(replace(Limits(), string=120))
    with pytest.raises(ScriptLimit) as caught:
        await formatted(precision_meter, 1e128, -1, ".129g", HERE)
    assert caught.value.kind == "string"
    assert formats == []  # Precision itself exceeds this cap before a preview is needed.
    assert precision_meter.allocated == 0

    # Let precision parsing and the preview-based estimate fit, so only the
    # general-notation bound can reject the final formatting operation.
    preview_bound = max(129, len(format(1e128, ".128g")) + 2)
    assert preview_bound < 129 + 8
    output_meter = Meter(replace(Limits(), string=preview_bound))
    with pytest.raises(ScriptLimit) as caught:
        await formatted(output_meter, 1e128, -1, ".129g", HERE)
    assert caught.value.kind == "string"
    assert formats == [".128g"]
    assert output_meter.allocated == 0


async def test_comparison_owns_one_boolean_result_allocation() -> None:
    meter = Meter()
    assert await compare(meter, ast.Eq(), [[1, 2]], [[1, 2]], HERE)
    assert meter.allocated == size_of(True)


async def test_dictionary_comparison_locates_alias_mutation_during_iteration() -> None:
    left: dict[object, object] = {"a": 1, "b": 2}
    right = left.copy()

    def mutate(call: int) -> None:
        if call == 3:  # The first pair has been taken from the left dictionary iterator.
            left["c"] = 3

    with pytest.raises(ScriptError) as caught:
        await compare(Meter(on_work=mutate), ast.Eq(), left, right, HERE)
    assert caught.value.kind == "ValueError"
    assert caught.value.where == HERE
    assert left == {"a": 1, "b": 2, "c": 3}
    assert right == {"a": 1, "b": 2}


@pytest.mark.parametrize("fits", [False, True])
async def test_native_format_accounts_for_output_beyond_its_preview(
    fits: bool, monkeypatch: pytest.MonkeyPatch
) -> None:
    calls: list[tuple[object, str]] = []

    def longer_output(value: object, spec: str) -> str:
        calls.append((value, spec))
        # Inject a native formatter whose final output exceeds its preview, to
        # exercise the accounting boundary independently of CPython's estimates.
        return "1" if len(calls) == 1 else "123"

    monkeypatch.setattr(operators, "format", longer_output, raising=False)
    total = size_of("123")
    meter = Meter(replace(Limits(), allocation=total if fits else total - 1))
    if fits:
        assert await formatted(meter, 1, -1, "d", HERE) == "123"
    else:
        with pytest.raises(ScriptLimit) as caught:
            await formatted(meter, 1, -1, "d", HERE)
        assert caught.value.kind == "allocation"
        assert caught.value.where == HERE
    assert calls == [(1, "d"), (1, "d")]
    assert meter.allocated == total


async def test_clear_cancellation_keeps_remaining_items() -> None:
    mapping: dict[object, object] = {1: "first", 2: "last"}

    def stop(call: int) -> None:
        if call == 2:
            raise asyncio.CancelledError

    with pytest.raises(asyncio.CancelledError):
        await mapping_clear(Meter(on_work=stop), mapping, HERE)
    assert mapping == {1: "first"}
    await mapping_set(Meter(), mapping, 3, "next", HERE)
    assert mapping == {1: "first", 3: "next"}


async def test_numeric_overflow_keeps_native_error_kind() -> None:
    with pytest.raises(ScriptError) as caught:
        await binary(Meter(), ast.Pow(), 10.0, 1000, HERE)
    assert caught.value.kind == "OverflowError"


async def test_percent_width_rejects_non_ascii_digits() -> None:
    with pytest.raises(ScriptError) as caught:
        await binary(Meter(), ast.Mod(), "%\uff18d", 1, HERE)
    assert caught.value.kind == "ValueError"

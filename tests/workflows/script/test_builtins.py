"""Builtin equivalence and deterministic resource accounting."""

from __future__ import annotations

import asyncio
import builtins as python
import json
import math
from collections.abc import Callable
from dataclasses import replace
from typing import Any, cast

import pytest

from columbina.workflows.script.builtins import BUILTINS
from columbina.workflows.script.errors import ScriptError, ScriptLimit, Where
from columbina.workflows.script.values import Builtin, Caller, TypeValue, size_of
from workflows.script.test_methods import DEFAULTS, HERE, Meter


async def invoke(meter: Meter, name: str, *args: object, **kwargs: object) -> object:
    return await meter.call(BUILTINS[name], args, kwargs, HERE)


@pytest.mark.parametrize(
    ("name", "args", "kwargs"),
    [
        ("len", ([1, 2],), {}),
        ("len", ("中文",), {}),
        ("len", ({1: 2},), {}),
        ("range", (5,), {}),
        ("range", (-3, 9, 2), {}),
        ("range", (5, -2, -2), {}),
        ("range", (0, 8, -1), {}),
        ("min", ([3, 1, 2],), {}),
        ("max", (1, 3, 2), {}),
        ("min", (list[object](),), {"default": 8}),
        ("max", ("abcd",), {}),
        ("sum", ([1, 2, 3],), {}),
        ("sum", ([1, 2],), {"start": 4}),
        ("sum", ([[1], [2]], list[object]()), {}),
        ("sum", (list[object](), 3), {}),
        ("sum", ("",), {}),
        ("sum", ("", 7), {}),
        ("sorted", ([3, 1, 2],), {}),
        ("sorted", ([3, 1, 2],), {"reverse": True}),
        ("reversed", ([1, 2],), {}),
        ("reversed", ({"a": 1, "b": 2},), {}),
        ("enumerate", ("ab", -2), {}),
        ("enumerate", ([1, 2],), {"start": 8}),
        ("zip", ([1, 2], "abc"), {}),
        ("zip", ([1, 2], "ab"), {"strict": True}),
        ("zip", (), {}),
        ("abs", (-7,), {}),
        ("abs", (-0.0,), {}),
        ("abs", (True,), {}),
        ("round", (2.5,), {}),
        ("round", (2.675, 2), {}),
        ("round", (1234, -2), {}),
        ("round", (1, -100), {}),
        ("round", (-1.25, -(10**100)), {}),
        ("round", (1.25, 10**100), {}),
        ("any", ([0, None, 1],), {}),
        ("all", ([1, "x"],), {}),
        ("any", (list[object](),), {}),
        ("all", (list[object](),), {}),
    ],
)
async def test_core_builtins_match_python(
    name: str, args: tuple[object, ...], kwargs: dict[str, object]
) -> None:
    expected = getattr(python, name)(*args, **kwargs)
    if name in ("range", "reversed", "enumerate", "zip"):
        expected = list(expected)
    actual = await invoke(Meter(), name, *args, **kwargs)
    assert actual == expected
    assert type(actual) is type(expected)


@pytest.mark.parametrize(
    ("name", "args", "kwargs"),
    [
        ("str", (), {}),
        ("str", ([1, "x"],), {}),
        ("str", (None,), {}),
        ("str", (), {"object": [1, 2]}),
        ("str", (), {"encoding": "unknown-codec"}),
        ("str", (), {"errors": "strict"}),
        ("int", (), {}),
        ("int", (True,), {}),
        ("int", (2.9,), {}),
        ("int", (" -12 ",), {}),
        ("int", (" \t\n 42 ",), {}),
        ("int", ("1" * 256,), {}),
        ("int", ("0xff", 0), {}),
        ("int", ("ff",), {"base": 16}),
        ("int", ("١٢",), {}),
        ("int", ("1_234",), {}),
        ("int", ("0b_11", 0), {}),
        ("int", ("z", 36), {}),
        ("int", ("0_0", 0), {}),
        ("int", ("0000",), {}),
        ("int", ("\uff10x_FF", 0), {}),
        ("int", ("\u20031_000\u2003",), {}),
        ("int", ("0b1", 16), {}),
        ("float", (), {}),
        ("float", (" 1_234.5e-1 ",), {}),
        ("float", (True,), {}),
        ("float", ("inf",), {}),
        ("bool", (), {}),
        ("bool", (list[object](),), {}),
        ("bool", ([0],), {}),
        ("list", (), {}),
        ("list", ("abc",), {}),
        ("list", ({1: 2, 3: 4},), {}),
        ("tuple", ([1, 2],), {}),
        ("tuple", (), {}),
        ("dict", (), {}),
        ("dict", ([(1, 2), (1, 3)],), {}),
        ("dict", ({"a": 1},), {"b": 2}),
        ("dict", (), {"first": 1, "second": 2}),
    ],
)
async def test_constructors_match_python(
    name: str, args: tuple[object, ...], kwargs: dict[str, object]
) -> None:
    expected = getattr(python, name)(*args, **kwargs)
    actual = await invoke(Meter(), name, *args, **kwargs)
    assert actual == expected
    assert type(actual) is type(expected)
    assert isinstance(BUILTINS[name], TypeValue)


@pytest.mark.parametrize(
    ("name", "args", "kwargs"),
    [
        ("len", (1,), {}),
        ("len", (), {}),
        ("str", ("x", "utf-8"), {}),
        ("str", (), {"encoding": None}),
        ("str", (), {"errors": "bad\x00name"}),
        ("range", (1, 2, 0), {}),
        ("range", (1.5,), {}),
        ("range", (), {}),
        ("range", (3,), {"step": 1}),
        ("min", (list[object](),), {}),
        ("max", (), {}),
        ("min", (1, 2), {"default": 0}),
        ("sum", (["x"], ""), {}),
        ("sum", ([1], 0), {"start": 1}),
        ("sorted", ([1], True), {}),
        ("zip", ([1], [1, 2]), {"strict": True}),
        ("enumerate", (list[object](), 1.5), {}),
        ("abs", ("1",), {}),
        ("round", ("1",), {}),
        ("round", (1.2, 1.2), {}),
        ("round", (float("inf"),), {}),
        ("round", (float("nan"),), {}),
        ("int", ("x",), {}),
        ("int", ("2", 2), {}),
        ("int", ("1", 1), {}),
        ("int", (1, 10), {}),
        ("int", ("1", 10, 0), {}),
        ("int", ("1",), {"unknown": 10}),
        ("int", ("1",), {"base": 10, "unknown": 0}),
        ("int", ("1", 10), {"base": 10}),
        ("int", (list[object](),), {}),
        ("int", (), {"base": 2}),
        ("int", (float("inf"),), {}),
        ("int", ("_1",), {}),
        ("int", ("1__0",), {}),
        ("int", ("0x__1", 0), {}),
        ("int", ("1_",), {}),
        ("int", ("0123", 0), {}),
        ("int", ("\x1c1",), {}),
        ("int", ("+ 1",), {}),
        ("float", ("bad",), {}),
        ("float", (list[object](),), {}),
        ("bool", (1, 2), {}),
        ("list", (1,), {}),
        ("dict", ([(1, 2, 3)],), {}),
        ("dict", (dict[object, object](), dict[object, object]()), {}),
        ("tuple", (), {"iterable": []}),
    ],
)
async def test_error_kinds_match_python(
    name: str, args: tuple[object, ...], kwargs: dict[str, object]
) -> None:
    def native() -> None:
        value = getattr(python, name)(*args, **kwargs)
        if name == "zip":
            list(value)

    with pytest.raises((TypeError, ValueError, OverflowError)) as expected:
        native()
    with pytest.raises(ScriptError) as actual:
        await invoke(Meter(), name, *args, **kwargs)
    assert actual.value.kind == type(expected.value).__name__
    assert actual.value.where == HERE


async def test_sorted_takes_reverse_as_python_311_does_on_every_version() -> None:
    # Python 3.11 refuses a reverse that is no integer; 3.12 takes any truth value.
    with pytest.raises(ScriptError) as refused:
        await invoke(Meter(), "sorted", [1], reverse="yes")
    assert refused.value.kind == "TypeError"
    assert refused.value.where == HERE
    assert await invoke(Meter(), "sorted", [1, 2], reverse=1) == [2, 1]


async def test_key_callbacks_for_min_max_and_sorted() -> None:
    seen: list[object] = []

    async def key(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        seen.append(args[0])
        return cast(tuple[int, str], args[0])[0]

    values = [(2, "a"), (1, "b"), (1, "c")]
    wrapped = Builtin("key", key)
    assert await invoke(Meter(), "min", values, key=wrapped) == (1, "b")
    assert seen == values
    seen.clear()
    assert await invoke(Meter(), "max", values, key=wrapped) == (2, "a")
    assert seen == values
    assert await invoke(Meter(), "sorted", values, key=wrapped) == [(1, "b"), (1, "c"), (2, "a")]


@pytest.mark.parametrize(
    ("value", "types", "expected"),
    [
        (1, ("int",), True),
        (True, ("int",), True),
        (1, ("bool",), False),
        (None, (None,), True),
        (1, (None,), False),
        (1, (None, "int"), True),
        ("x", ("str", "int"), True),
        ([], ("tuple", "list"), True),
        ({}, (), False),
    ],
)
async def test_isinstance_uses_only_script_types(
    value: object, types: tuple[str | None, ...], expected: bool
) -> None:
    selected = tuple(None if name is None else BUILTINS[name] for name in types)
    assert await invoke(Meter(), "isinstance", value, selected) is expected


async def test_isinstance_nested_tuple_short_circuit_and_invalid_type() -> None:
    assert await invoke(Meter(), "isinstance", 1, ((BUILTINS["int"],), 123)) is True
    with pytest.raises(ScriptError, match="TypeError"):
        await invoke(Meter(), "isinstance", "x", (BUILTINS["int"], 123))
    assert await invoke(Meter(), "isinstance", None, None) is True


@pytest.mark.parametrize(
    "value", [None, True, 123, -0.0, '中\n\t"\\\x01', [1, {"x": [2, 3]}], {"a": 1, "b": []}, {}]
)
@pytest.mark.parametrize("indent", [None, 0, 2, -1, "\t"])
async def test_to_json_matches_python(value: object, indent: int | str | None) -> None:
    result = await invoke(Meter(), "to_json", value, indent)
    assert result == json.dumps(value, indent=indent, ensure_ascii=False, allow_nan=False)
    assert await invoke(Meter(), "parse_json", result) == value


@pytest.mark.parametrize(
    "text",
    [
        "null",
        "false",
        "123",
        "-12.5e2",
        '"\\ud83d\\ude42"',
        '{"x": 1, "x": 2}',
        '[true, false, null, {"x": "y"}]',
        " [ 1, 2 ] ",
    ],
)
async def test_parse_json_matches_python(text: str) -> None:
    assert await invoke(Meter(), "parse_json", text) == json.loads(text)


@pytest.mark.parametrize(
    "text", ["", "[", "]", "}", "{bad}", "[1,]", '"bad\n"', "NaN", "Infinity", "-Infinity", "1e400"]
)
async def test_json_errors_are_script_value_errors(text: str) -> None:
    with pytest.raises(ScriptError) as caught:
        await invoke(Meter(), "parse_json", text)
    assert caught.value.kind == "ValueError"


async def test_json_decoder_uses_pairs_before_script_dictionary_insertion(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    original = json.loads
    seen: list[object] = []

    def decoding(text: str, **kwargs: Any) -> object:
        seen.append(kwargs.get("object_pairs_hook"))
        return original(text, **kwargs)

    monkeypatch.setattr(json, "loads", decoding)
    assert await invoke(Meter(), "parse_json", '{"x": 1}') == {"x": 1}
    assert len(seen) == 1
    assert callable(seen[0])
    with pytest.raises(ScriptLimit, match="dictionary key"):
        await invoke(Meter(), "parse_json", '{"' + "x" * 4097 + '": 1}')


async def test_json_depth_items_digits_and_allocation_preflight(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    def forbidden(*args: object, **kwargs: object) -> object:
        raise AssertionError("decoder must not run past a preflight limit")

    monkeypatch.setattr(json, "loads", forbidden)
    cases = [
        (replace(DEFAULTS, depth=2), "[[[0]]]", "depth"),
        (replace(DEFAULTS, items=1), "[0, 1]", "items"),
        (replace(DEFAULTS, items=0), "[0]", "items"),
        (replace(DEFAULTS, digits=3), "[true,1234]", "digits"),
        (replace(DEFAULTS, allocation=1), "[0]", "allocation"),
    ]
    for limits, text, kind in cases:
        with pytest.raises(ScriptLimit) as caught:
            await invoke(Meter(limits), "parse_json", text)
        assert caught.value.kind == kind


async def test_json_long_fraction_is_not_an_integer_digit_limit() -> None:
    text = "0." + "1" * 5000
    assert await invoke(Meter(replace(DEFAULTS, digits=3)), "parse_json", text) == float(text)


async def test_json_integer_conversion_is_independent_of_process_digit_cap() -> None:
    text = "1" + "0" * 4400
    meter = Meter(replace(DEFAULTS, digits=4500, steps=30_000_000))
    result = await invoke(meter, "parse_json", text)
    assert result == 10**4400


async def test_int_conversion_respects_configured_digits_and_work_without_global_changes() -> None:
    text = "1" + "0" * 4499
    limits = replace(DEFAULTS, digits=4500, steps=30_000_000)
    assert await invoke(Meter(limits), "int", text) == 10**4499
    assert await invoke(Meter(limits), "int", text, 0) == 10**4499
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(replace(DEFAULTS, digits=4500)), "int", text)
    assert caught.value.kind == "steps"
    assert await invoke(Meter(replace(DEFAULTS, digits=1)), "int", "0" * 5000 + "1") == 1


async def test_integer_base_boundaries_use_actual_final_digits() -> None:
    assert await invoke(Meter(replace(DEFAULTS, digits=3)), "int", "100", 16) == 256
    assert await invoke(Meter(replace(DEFAULTS, digits=4)), "int", "10000000000000", 2) == 8192
    assert await invoke(Meter(replace(DEFAULTS, digits=2)), "int", "10", 36) == 36
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(replace(DEFAULTS, digits=3)), "int", "1000", 16)
    assert caught.value.kind == "digits"


async def test_scalar_and_nested_outputs_do_not_need_a_flat_string_list() -> None:
    meter = Meter(replace(DEFAULTS, items=1))
    assert await invoke(meter, "min", "caba") == "a"
    assert await invoke(meter, "max", "caba") == "c"
    assert await invoke(meter, "any", "aaaa") is True
    assert await invoke(meter, "all", "aaaa") is True
    assert await invoke(meter, "unique", "aaaa") == ["a"]
    with pytest.raises(ScriptError, match="TypeError"):
        await invoke(meter, "sum", "aaaa")
    assert await invoke(Meter(replace(DEFAULTS, items=2)), "chunks", "abcd", 2) == [
        ["a", "b"],
        ["c", "d"],
    ]


async def test_to_json_rejects_nondata_cycles_and_shared_dag() -> None:
    cycle: list[object] = []
    cycle.append(cycle)
    with pytest.raises(ScriptError, match="cycle"):
        await invoke(Meter(), "to_json", cycle)
    with pytest.raises(ScriptError, match="TypeError"):
        await invoke(Meter(), "to_json", {1: "not a JSON key"})
    with pytest.raises(ScriptError, match="TypeError"):
        await invoke(Meter(), "to_json", float("nan"))
    dag: object = [0]
    for _ in range(48):
        dag = [dag, dag]
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(replace(DEFAULTS, steps=1000)), "to_json", dag)
    assert caught.value.kind == "steps"


async def test_unique_default_field_and_callback_keys() -> None:
    assert await invoke(Meter(), "unique", [1, True, 2, 1]) == [1, 2]
    values = [{"k": 1, "v": "first"}, {"k": 1, "v": "second"}, {"k": 2}]
    assert await invoke(Meter(), "unique", values, "k") == [values[0], values[2]]

    async def key(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        return cast(int, args[0]) % 2

    assert await invoke(Meter(), "unique", [1, 3, 2, 4], Builtin("key", key)) == [1, 2]
    with pytest.raises(ScriptError, match="TypeError"):
        await invoke(Meter(), "unique", [[1]])
    with pytest.raises(ScriptError, match="TypeError"):
        await invoke(Meter(), "unique", [1], "field")
    with pytest.raises(ScriptError, match="KeyError"):
        await invoke(Meter(), "unique", [dict[object, object]()], "missing")
    with pytest.raises(ScriptLimit, match="dictionary key"):
        await invoke(Meter(), "unique", ["x" * 4097])


@pytest.mark.parametrize(
    ("values", "number", "expected"),
    [
        ([], 2, []),
        ([1, 2, 3], 2, [[1, 2], [3]]),
        ("abc", 1, [["a"], ["b"], ["c"]]),
        ([1], 100000, [[1]]),
    ],
)
async def test_chunks(values: object, number: int, expected: object) -> None:
    assert await invoke(Meter(), "chunks", values, number) == expected


@pytest.mark.parametrize("number", [0, -1, 1.5])
async def test_chunks_rejects_bad_size(number: object) -> None:
    with pytest.raises(ScriptError):
        await invoke(Meter(), "chunks", [], number)


@pytest.mark.parametrize(
    ("votes", "expected"),
    [
        ([], False),
        ([None], False),
        ([{"ok": True}, None], True),
        ([{"ok": True}, {"ok": False}], False),
        ([{"ok": 1}, {"ok": "yes"}, {"ok": 0}], True),
    ],
)
async def test_majority(votes: object, expected: bool) -> None:
    assert await invoke(Meter(), "majority", votes, "ok") is expected


async def test_majority_rejects_nonmapping_votes() -> None:
    with pytest.raises(ScriptError) as caught:
        await invoke(Meter(), "majority", [True], "ok")
    assert caught.value.kind == "TypeError"
    assert caught.value.where == HERE


async def test_to_json_rejects_noninteger_nonstring_indent() -> None:
    with pytest.raises(ScriptError) as caught:
        await invoke(Meter(), "to_json", [1], 1.5)
    assert caught.value.kind == "TypeError"
    assert caught.value.where == HERE


async def test_long_tuple_conversion_preserves_values_and_owns_one_allocation() -> None:
    source = list(range(1025))
    meter = Meter()
    result = await invoke(meter, "tuple", source)
    assert result == tuple(source)
    assert type(result) is tuple
    assert source == list(range(1025))
    assert meter.allocated == size_of(cast(object, result))


async def test_print_uses_caller_log_and_metered_values() -> None:
    meter = Meter()
    assert await invoke(meter, "print", "x", [1, 2], sep="|") is None
    assert meter.messages == ["x|[1, 2]"]
    await invoke(meter, "print")
    await invoke(meter, "print", 1, 2, sep=None)
    assert meter.messages == ["x|[1, 2]", "", "1 2"]
    with pytest.raises(ScriptError, match="TypeError"):
        await invoke(meter, "print", "x", end="")


async def test_growth_limits_precede_large_results() -> None:
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(replace(DEFAULTS, items=3)), "range", 10**100)
    assert caught.value.kind == "items"
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(replace(DEFAULTS, digits=3)), "int", "1" * 1000)
    assert caught.value.kind == "digits"
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(replace(DEFAULTS, string=20)), "to_json", [1], 1000)
    assert caught.value.kind == "string"


async def test_extreme_integer_round_uses_zero_without_constructing_a_power() -> None:
    # CPython 3.11 builds 10 ** -ndigits internally; do not run that unbounded
    # expression as an oracle. The mathematical result is already known here.
    assert await invoke(Meter(), "round", 1, -(10**100)) == 0
    assert await invoke(Meter(), "round", -1234, -(10**100)) == 0


@pytest.mark.parametrize(
    ("name", "args"),
    [
        ("range", (1000,)),
        ("sorted", (list(range(100, 0, -1)),)),
        ("parse_json", ('"' + "x" * 10000 + '"',)),
        ("to_json", (["x"] * 1000,)),
        ("unique", (list(range(1000)),)),
        ("chunks", (list(range(1000)), 2)),
    ],
)
async def test_long_operations_are_cancellable(name: str, args: tuple[object, ...]) -> None:
    with pytest.raises(asyncio.CancelledError):
        await invoke(Meter(stop=12), name, *args)


async def test_long_scalar_worker_and_cancellation(monkeypatch: pytest.MonkeyPatch) -> None:
    calls: list[Callable[..., Any]] = []

    async def threaded(function: Callable[..., Any], *args: Any, **kwargs: Any) -> Any:
        calls.append(function)
        return function(*args, **kwargs)

    monkeypatch.setattr(asyncio, "to_thread", threaded)
    assert await invoke(Meter(), "float", "0." + "0" * 5000 + "1") == 0.0
    assert calls == [float]

    async def cancelled(*args: object, **kwargs: object) -> object:
        raise asyncio.CancelledError

    monkeypatch.setattr(asyncio, "to_thread", cancelled)
    with pytest.raises(asyncio.CancelledError):
        await invoke(Meter(), "parse_json", "[1]")


async def test_small_result_allocation_is_not_charged_twice() -> None:
    meter = Meter()
    result = await invoke(meter, "list", [1, 2])
    assert meter.allocated == size_of(result)
    meter = Meter()
    result = await invoke(meter, "bool", 1)
    assert meter.allocated == size_of(result)
    meter = Meter()
    result = await invoke(meter, "int", True)
    assert meter.allocated == size_of(result)
    meter = Meter()
    result = await invoke(meter, "abs", True)
    assert meter.allocated == size_of(result)


async def test_native_nan_and_signed_zero() -> None:
    value = await invoke(Meter(), "float", "nan")
    assert math.isnan(cast(float, value))
    value = await invoke(Meter(), "abs", -0.0)
    assert math.copysign(1, cast(float, value)) == 1


def test_builtin_table_has_exact_documented_names() -> None:
    expected = {
        "len",
        "range",
        "min",
        "max",
        "sum",
        "sorted",
        "reversed",
        "enumerate",
        "zip",
        "list",
        "tuple",
        "dict",
        "str",
        "int",
        "float",
        "bool",
        "abs",
        "round",
        "any",
        "all",
        "isinstance",
        "parse_json",
        "to_json",
        "unique",
        "chunks",
        "majority",
        "print",
    }
    assert set(BUILTINS) == expected
    assert "WorkflowError" not in BUILTINS

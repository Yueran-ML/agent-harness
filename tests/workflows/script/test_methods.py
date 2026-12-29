"""Method-table semantics, growth reservations and cancellation boundaries."""

from __future__ import annotations

import asyncio
import copy
from collections.abc import Mapping, Sequence
from dataclasses import replace
from typing import Any, cast

import pytest

from clavilux.workflows.script import methods
from clavilux.workflows.script.errors import ScriptError, ScriptLimit, Where
from clavilux.workflows.script.methods import ATTRIBUTES, METHODS, attribute
from clavilux.workflows.script.operators import mapping_get, mapping_set
from clavilux.workflows.script.values import (
    BoundMethod,
    BudgetValue,
    Builtin,
    Caller,
    Limits,
    TypeValue,
    size_of,
)

HERE = Where(9, 4)
DEFAULTS = Limits()


class Meter:
    def __init__(self, limits: Limits = DEFAULTS, *, stop: int = 0) -> None:
        self.limits = limits
        self.steps = self.allocated = self.calls = 0
        self.stop = stop
        self.messages: list[str] = []
        self.digits = 10**limits.digits

    async def call(
        self, function: object, args: Sequence[object], kwargs: Mapping[str, object], where: Where
    ) -> object:
        if isinstance(function, BoundMethod):
            return await function.call(self, (function.receiver, *args), dict(kwargs), where)
        if isinstance(function, Builtin | TypeValue):
            return await function.call(self, tuple(args), dict(kwargs), where)
        raise ScriptError("TypeError", "not callable", where)

    def charge(self, size: int, where: Where) -> None:
        assert size >= 0
        self.allocated += size
        if self.allocated > self.limits.allocation:
            raise ScriptLimit("allocation", "allocation", where)

    def checked(self, value: object, where: Where) -> object:
        if type(value) is str and len(value) > self.limits.string:
            raise ScriptLimit("string", "string", where)
        if type(value) in (list, tuple, dict) and len(cast(Any, value)) > self.limits.items:
            raise ScriptLimit("items", "items", where)
        if type(value) is int and abs(value) >= self.digits:
            raise ScriptLimit("digits", "digits", where)
        return value

    async def work(self, units: int, where: Where) -> None:
        assert units >= 0
        self.steps += units
        self.calls += 1
        if self.steps > self.limits.steps:
            raise ScriptLimit("steps", "steps", where)
        if self.stop and self.calls >= self.stop:
            raise asyncio.CancelledError
        await asyncio.sleep(0)

    def log(self, text: str) -> None:
        self.messages.append(text)


async def invoke(
    meter: Meter, receiver: object, name: str, *args: object, **kwargs: object
) -> object:
    method = attribute(receiver, name, HERE)
    assert isinstance(method, BoundMethod)
    return await meter.call(method, args, kwargs, HERE)


@pytest.mark.parametrize("name", ["capitalize", "casefold", "lower", "upper", "swapcase", "title"])
@pytest.mark.parametrize(
    "text",
    [
        "",
        "Hello WORLD",
        "ßﬃİ",
        "ΟΣ",
        "Σ",
        "\u0301Σ",
        "AΣ'A",
        "AΣ' ",
        "a\u0345Σ",
        "ǅǆǄ",
        "A" * 4095 + "Σ\u0301 ",
        "AΣ\u02b0A",
    ],
)
async def test_case_methods_match_unicode_python(name: str, text: str) -> None:
    assert await invoke(Meter(), text, name) == getattr(text, name)()


@pytest.mark.parametrize(
    "name",
    ["isalnum", "isalpha", "isdecimal", "isdigit", "islower", "isspace", "istitle", "isupper"],
)
@pytest.mark.parametrize(
    "text",
    [
        "",
        "a",
        "A",
        "123",
        "١٢",
        "²",
        "ǅ",
        "Hello World",
        "hello WORLD",
        " \t\u2003",
        "a1",
        "A" * 5000,
    ],
)
async def test_predicates_match_python(name: str, text: str) -> None:
    assert await invoke(Meter(), text, name) is getattr(text, name)()


@pytest.mark.parametrize(
    "name", ["find", "rfind", "index", "rindex", "count", "startswith", "endswith"]
)
@pytest.mark.parametrize(
    ("text", "needle", "start", "stop"),
    [
        ("abab", "ab", 0, None),
        ("abab", "ab", 1, 3),
        ("abc", "", 4, None),
        ("abc", "", 3, 3),
        ("abc", "", -9, -1),
        ("abc", "z", None, None),
        ("a" * 5000 + "b", "a" * 4096 + "b", 0, None),
    ],
)
async def test_search_matches_python(
    name: str, text: str, needle: str, start: int | None, stop: int | None
) -> None:
    try:
        expected = getattr(text, name)(needle, start, stop)
    except ValueError:
        with pytest.raises(ScriptError, match="ValueError"):
            await invoke(Meter(), text, name, needle, start, stop)
    else:
        assert await invoke(Meter(), text, name, needle, start, stop) == expected


@pytest.mark.parametrize("name", ["startswith", "endswith"])
@pytest.mark.parametrize("needles", [("x", "ab"), (), ("ab", 1), ("x", 1)])
async def test_affix_tuple_short_circuit(name: str, needles: tuple[object, ...]) -> None:
    try:
        expected = getattr("ab", name)(needles)
    except TypeError:
        with pytest.raises(ScriptError, match="TypeError"):
            await invoke(Meter(), "ab", name, needles)
    else:
        assert await invoke(Meter(), "ab", name, needles) is expected


@pytest.mark.parametrize(
    ("name", "args", "kwargs"),
    [
        ("strip", (), {}),
        ("lstrip", ("xy",), {}),
        ("rstrip", ("xy",), {}),
        ("split", (), {}),
        ("rsplit", (), {}),
        ("split", (None, 0), {}),
        ("rsplit", (None, 0), {}),
        ("split", ("x", 1), {}),
        ("rsplit", ("x", 1), {}),
        ("split", (), {"sep": "x", "maxsplit": 2}),
        ("splitlines", (True,), {}),
        ("splitlines", (), {"keepends": False}),
        ("partition", ("x",), {}),
        ("rpartition", ("x",), {}),
        ("removeprefix", ("xy",), {}),
        ("removesuffix", ("xy",), {}),
        ("removesuffix", ("",), {}),
    ],
)
@pytest.mark.parametrize("text", ["", "xyhello xyworldxy", "  a\t b  ", "a\r\nb\v\u2028c\n", "xx"])
async def test_split_strip_and_partition_match_python(
    name: str, args: tuple[object, ...], kwargs: dict[str, object], text: str
) -> None:
    assert await invoke(Meter(), text, name, *args, **kwargs) == getattr(text, name)(
        *args, **kwargs
    )


@pytest.mark.parametrize("name", ["center", "ljust", "rjust", "zfill"])
@pytest.mark.parametrize("text", ["", "x", "ab", "-42", "+7"])
@pytest.mark.parametrize("width", [-1, 0, 2, 5, 6])
async def test_padding_matches_python(name: str, text: str, width: int) -> None:
    args: tuple[object, ...] = (width,) if name == "zfill" else (width, "中")
    assert await invoke(Meter(), text, name, *args) == getattr(text, name)(*args)


@pytest.mark.parametrize(
    ("text", "old", "new", "count"),
    [
        ("", "", "x", -1),
        ("abc", "", "xy", -1),
        ("abc", "", "x", 2),
        ("aaa", "aa", "b", -1),
        ("abc", "z", "x", -1),
        ("aaa", "a", "", 0),
        ("aaa", "a", "", 9),
        ("a" * 5000, "aa", "b", 100),
    ],
)
async def test_replace_matches_python(text: str, old: str, new: str, count: int) -> None:
    assert await invoke(Meter(), text, "replace", old, new, count) == text.replace(old, new, count)


async def test_replace_takes_count_only_by_position_as_in_python_311() -> None:
    # Python 3.13 added a keyword argument. The script language keeps the 3.11 signature.
    with pytest.raises(ScriptError) as refused:
        await invoke(Meter(), "abc", "replace", "a", "b", count=1)
    assert refused.value.kind == "TypeError"
    assert refused.value.where == HERE


@pytest.mark.parametrize(
    ("separator", "values"),
    [("-", []), ("/", ["a", "b"]), ("", "abc"), ("中", ("x", "y")), ("-", {"a": 1, "b": 2})],
)
async def test_join_matches_python(separator: str, values: Any) -> None:
    assert await invoke(Meter(), separator, "join", values) == separator.join(values)


@pytest.mark.parametrize(
    ("receiver", "name", "args", "kwargs"),
    [
        ("abc", "split", ("",), {}),
        ("abc", "partition", ("",), {}),
        ("abc", "center", (5, "ab"), {}),
        ("abc", "lower", (1,), {}),
        ("abc", "lower", (), {"x": 1}),
        ("abc", "find", (1,), {}),
        ("abc", "startswith", (["a"],), {}),
        ("abc", "split", (",",), {"sep": " "}),
        ("abc", "join", (["a", 2],), {}),
        ([], "append", (), {}),
        ([], "sort", (None,), {}),
        ([], "pop", (1,), {}),
        ([1], "index", (9,), {}),
        ([1], "remove", (9,), {}),
        ("abc", "count", ("a", 0, 1, 2), {}),
        ({}, "pop", (), {}),
        ({}, "pop", ("missing",), {}),
        ({"existing": 1}, "pop", ("missing",), {}),
        ({}, "get", (list[object](), 9), {}),
        ({"existing": 1}, "pop", (list[object](), 9), {}),
        ({}, "update", (dict[object, object](), dict[object, object]()), {}),
        ({}, "get", (), {}),
    ],
)
async def test_argument_errors_match_python(
    receiver: Any, name: str, args: tuple[object, ...], kwargs: dict[str, object]
) -> None:
    with pytest.raises((TypeError, ValueError, IndexError, KeyError)) as expected:
        getattr(receiver, name)(*args, **kwargs)
    with pytest.raises(ScriptError) as actual:
        await invoke(Meter(), receiver, name, *args, **kwargs)
    assert actual.value.kind == type(expected.value).__name__
    assert actual.value.where == HERE


@pytest.mark.parametrize(
    ("name", "args", "kwargs"),
    [
        ("append", (4,), {}),
        ("clear", (), {}),
        ("copy", (), {}),
        ("count", (2,), {}),
        ("extend", ((4, 5),), {}),
        ("index", (2, -3, 4), {}),
        ("insert", (-1, 9), {}),
        ("pop", (), {}),
        ("pop", (0,), {}),
        ("remove", (2,), {}),
        ("reverse", (), {}),
        ("sort", (), {}),
        ("sort", (), {"reverse": True}),
    ],
)
async def test_list_methods_match_python(
    name: str, args: tuple[object, ...], kwargs: dict[str, object]
) -> None:
    expected = [3, 2, 1, 2]
    actual = expected.copy()
    result = getattr(expected, name)(*args, **kwargs)
    assert await invoke(Meter(), actual, name, *args, **kwargs) == result
    assert actual == expected


@pytest.mark.parametrize("name", ["count", "index"])
async def test_tuple_methods_and_nan_identity(name: str) -> None:
    nan = float("nan")
    values = (nan, 2, nan)
    assert await invoke(Meter(), values, name, nan) == getattr(values, name)(nan)


@pytest.mark.parametrize(
    ("name", "args", "kwargs"),
    [
        ("clear", (), {}),
        ("copy", (), {}),
        ("get", ("x",), {}),
        ("get", ("z", 8), {}),
        ("items", (), {}),
        ("keys", (), {}),
        ("values", (), {}),
        ("pop", ("x",), {}),
        ("pop", ("z", 8), {}),
        ("popitem", (), {}),
        ("setdefault", ("x", 8), {}),
        ("setdefault", ("z", 8), {}),
        ("update", ({"x": 9, "z": 3},), {}),
        ("update", ([("z", 3)],), {"y": 4}),
        ("update", (), {"new": 7}),
        ("update", (), {}),
    ],
)
async def test_dictionary_methods_match_python(
    name: str, args: tuple[object, ...], kwargs: dict[str, object]
) -> None:
    expected: dict[object, object] = {"x": 1, "y": 2}
    actual: dict[object, object] = dict(expected)
    result = getattr(expected, name)(*args, **kwargs)
    if name in ("items", "keys", "values"):
        result = list(result)
    assert await invoke(Meter(), actual, name, *args, **kwargs) == result
    assert actual == expected


@pytest.mark.parametrize("key", [list[object](), dict[object, object](), (list[object](),)])
async def test_empty_dictionary_pop_skips_hashing_with_and_without_default(key: object) -> None:
    native: dict[object, object] = {}
    actual: dict[object, object] = {}
    default: list[object] = [9]
    assert native.pop(key, default) is default
    assert await invoke(Meter(), actual, "pop", key, default) is default
    with pytest.raises(KeyError) as expected:
        native.pop(key)
    with pytest.raises(ScriptError) as caught:
        await invoke(Meter(), actual, "pop", key)
    assert caught.value.kind == "KeyError"
    assert caught.value.where == HERE
    assert caught.value.message == str(expected.value)
    assert actual == native == {}


@pytest.mark.parametrize("key", [list[object](), dict[object, object](), (list[object](),)])
@pytest.mark.parametrize("defaults", [(), (9,)])
async def test_nonempty_dictionary_pop_still_rejects_unhashable_keys(
    key: object, defaults: tuple[object, ...]
) -> None:
    native: dict[object, object] = {"existing": 1}
    actual = native.copy()
    if defaults:
        with pytest.raises(TypeError):
            native.pop(key, defaults[0])
    else:
        with pytest.raises(TypeError):
            native.pop(key)
    with pytest.raises(ScriptError) as caught:
        await invoke(Meter(), actual, "pop", key, *defaults)
    assert caught.value.kind == "TypeError"
    assert caught.value.where == HERE
    assert actual == native == {"existing": 1}


async def test_empty_pop_does_no_key_work_but_nonempty_pop_keeps_key_limit() -> None:
    key = "x" * 4097
    empty: dict[object, object] = {}
    assert await invoke(Meter(), empty, "pop", key, 9) == 9
    with pytest.raises(ScriptLimit, match="dictionary key"):
        await invoke(Meter(), {"existing": 1}, "pop", key, 9)
    assert empty == {}


async def test_sort_calls_script_key_once_and_is_stable_both_ways() -> None:
    visited: list[object] = []

    async def key(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        visited.append(args[0])
        return cast(tuple[object, object], args[0])[0]

    original = [(1, "a"), (2, "b"), (1, "c"), (2, "d")]
    for reverse in (False, True):
        values = original.copy()
        visited.clear()
        await invoke(Meter(), values, "sort", key=Builtin("key", key), reverse=reverse)
        assert values == sorted(original, key=lambda item: item[0], reverse=reverse)
        assert visited == original


async def test_sort_cancellation_leaves_receiver_unchanged() -> None:
    values = list(range(100, 0, -1))
    original = values.copy()
    with pytest.raises(asyncio.CancelledError):
        await invoke(Meter(stop=40), values, "sort")
    assert values == original


@pytest.mark.parametrize(
    ("name", "args"), [("append", (3,)), ("insert", (0, 3)), ("extend", ([3, 4],))]
)
async def test_list_growth_is_checked_before_mutation(name: str, args: tuple[object, ...]) -> None:
    values = [1, 2]
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(replace(DEFAULTS, items=2)), values, name, *args)
    assert caught.value.kind == "items"
    assert values == [1, 2]


async def test_update_growth_is_checked_before_mutation() -> None:
    values = {"a": 1}
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(replace(DEFAULTS, items=2)), values, "update", [("b", 2), ("c", 3)])
    assert caught.value.kind == "items"
    assert values == {"a": 1}


async def test_alias_extend_and_update_have_finite_snapshots() -> None:
    values = [1, 2]
    await invoke(Meter(), values, "extend", values)
    assert values == [1, 2, 1, 2]
    mapping = {"a": 1}
    await invoke(Meter(), mapping, "update", mapping)
    assert mapping == {"a": 1}


@pytest.mark.parametrize(
    ("name", "args"),
    [("center", (10000,)), ("join", (["a" * 30, "b" * 30],)), ("replace", ("a", "x" * 30))],
)
async def test_string_growth_preflight(name: str, args: tuple[object, ...]) -> None:
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(replace(DEFAULTS, string=50)), "aaa", name, *args)
    assert caught.value.kind == "string"


@pytest.mark.parametrize("name", ["lower", "find", "replace", "split", "join"])
async def test_long_string_work_is_cancellable(name: str) -> None:
    text = "a" * 10000
    arguments: dict[str, tuple[object, ...]] = {
        "lower": (),
        "find": ("z",),
        "replace": ("a", "b"),
        "split": ("a",),
        "join": ([text, text],),
    }
    with pytest.raises(asyncio.CancelledError):
        await invoke(Meter(stop=8), text, name, *arguments[name])


async def test_dag_and_cycles_are_bounded_inside_count_and_index() -> None:
    dag: object = [0]
    for _ in range(48):
        dag = [dag, dag]
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(replace(DEFAULTS, steps=1000)), [dag], "count", dag)
    assert caught.value.kind == "steps"
    cycle: list[object] = []
    cycle.append(cycle)
    with pytest.raises(ScriptError, match="cycle"):
        await invoke(Meter(), [cycle], "index", cycle)


async def test_dictionary_methods_share_key_bounds() -> None:
    values: dict[object, object] = {}
    with pytest.raises(ScriptLimit, match="dictionary key"):
        await invoke(Meter(), values, "setdefault", "x" * 4097, 1)
    assert values == {}


async def test_method_result_allocation_has_one_owner() -> None:
    meter = Meter()
    values: list[object] = []
    await invoke(meter, values, "append", 1)
    assert meter.allocated == 8 + size_of(None)
    meter = Meter()
    assert await invoke(meter, [1, 2], "copy") == [1, 2]
    assert meter.allocated == size_of([1, 2])
    meter = Meter()
    assert await invoke(meter, {1: 2}, "popitem") == (1, 2)
    assert meter.allocated == size_of((1, 2))


async def test_budget_facade_and_attribute_surface() -> None:
    budget = BudgetValue(10, lambda: 12)
    assert attribute(budget, "total", HERE) == 10
    assert await invoke(Meter(), budget, "spent") == 12
    assert await invoke(Meter(), budget, "remaining") == 0
    assert await invoke(Meter(), BudgetValue(10, lambda: 3), "remaining") == 7
    assert await invoke(Meter(), BudgetValue(None, lambda: 0), "remaining") == float("inf")
    for value, name in [
        ("x", "format"),
        (budget, "spent_now"),
        (1, "real"),
        (list[object](), "__class__"),
        ("x", "a" * 10000),
    ]:
        with pytest.raises(ScriptError) as caught:
            attribute(value, name, HERE)
        assert caught.value.kind == "AttributeError"
        assert len(caught.value.message) < 700
    assert set(ATTRIBUTES[BudgetValue]) == {"total"}
    assert set(METHODS[tuple]) == {"count", "index"}


async def test_returned_copy_preserves_child_aliases() -> None:
    child: list[object] = []
    values = [child]
    result = await invoke(Meter(), values, "copy")
    assert result is not values
    assert cast(list[object], result)[0] is child


@pytest.mark.parametrize("name", ["copy", "count", "clear", "sort"])
async def test_list_error_paths_do_not_escape_native_exceptions(name: str) -> None:
    values = copy.deepcopy([1, 2])
    with pytest.raises(ScriptError) as caught:
        await invoke(Meter(), values, name, bad=True)
    assert caught.value.kind == "TypeError"


async def test_update_retains_the_valid_prefix_on_ordinary_input_error() -> None:
    values: dict[object, object] = {"a": 1}
    with pytest.raises(ScriptError, match="ValueError"):
        await invoke(Meter(), values, "update", [("b", 2), ("bad",)])
    assert values == {"a": 1, "b": 2}


async def test_update_checks_keywords_with_positional_growth() -> None:
    values = {"a": 1}
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(replace(DEFAULTS, items=2)), values, "update", {"b": 2}, c=3)
    assert caught.value.kind == "items"
    assert values == {"a": 1}


async def test_concurrent_update_cannot_exceed_size_limit(monkeypatch: pytest.MonkeyPatch) -> None:
    values: dict[object, object] = {"a": 1}
    limits = replace(DEFAULTS, items=3)
    first, other_done = asyncio.Event(), asyncio.Event()

    async def observed(
        caller: Caller, mapping: dict[object, object], key: object, value: object, where: Where
    ) -> None:
        await mapping_set(caller, mapping, key, value, where)
        if mapping is values and key == "b":
            first.set()
            await other_done.wait()

    async def other_writer() -> None:
        await first.wait()
        await mapping_set(Meter(limits), values, "other", 4, HERE)
        other_done.set()

    monkeypatch.setattr(methods, "mapping_set", observed)
    other = asyncio.create_task(other_writer())
    try:
        with pytest.raises(ScriptLimit) as caught:
            await invoke(Meter(limits), values, "update", [("b", 2), ("c", 3)])
        assert caught.value.kind == "items"
        assert values == {"a": 1, "b": 2, "other": 4}
    finally:
        other.cancel()
        await asyncio.gather(other, return_exceptions=True)


async def test_concurrent_setdefault_preserves_first_inserted_value() -> None:
    values: dict[object, object] = {}
    first, second = await asyncio.gather(
        invoke(Meter(), values, "setdefault", "key", 1),
        invoke(Meter(), values, "setdefault", "key", 2),
    )
    assert first == second == values["key"]
    assert len(values) == 1


@pytest.mark.parametrize(
    ("values", "name", "args"),
    [
        ([], "append", (1,)),
        ([1, 2], "clear", ()),
        ([2, 1], "sort", ()),
        ({"a": 1}, "clear", ()),
        ({"a": 1}, "update", ({"b": 2},)),
    ],
)
async def test_mutation_reserves_return_and_growth_before_change(
    values: Any,
    name: str,
    args: tuple[object, ...],
) -> None:
    original = copy.deepcopy(values)
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(replace(DEFAULTS, allocation=0)), values, name, *args)
    assert caught.value.kind == "allocation"
    assert values == original


async def test_remove_reserves_tail_movement_before_deletion() -> None:
    class StopAtMove(Meter):
        async def work(self, units: int, where: Where) -> None:
            if units == 2:
                raise asyncio.CancelledError
            await super().work(units, where)

    values = [1, 2, 3]
    with pytest.raises(asyncio.CancelledError):
        await invoke(StopAtMove(), values, "remove", 1)
    assert values == [1, 2, 3]


async def test_sort_key_observes_empty_receiver_and_modification_is_reported() -> None:
    values = [2, 1]
    seen: list[list[int]] = []

    async def key(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        seen.append(values.copy())
        if len(seen) == 1:
            values.append(99)
        return args[0]

    with pytest.raises(ScriptError, match="modified during sort"):
        await invoke(Meter(), values, "sort", key=Builtin("key", key))
    assert seen[0] == []
    assert values == [1, 2]


async def test_sort_key_cancellation_restores_the_snapshot() -> None:
    values = [2, 1]

    async def key(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        assert values == []
        raise asyncio.CancelledError

    with pytest.raises(asyncio.CancelledError):
        await invoke(Meter(), values, "sort", key=Builtin("key", key))
    assert values == [2, 1]


async def test_join_does_not_impose_a_list_limit_on_immutable_text() -> None:
    assert await invoke(Meter(replace(DEFAULTS, items=1)), "-", "join", "abc") == "a-b-c"


@pytest.mark.parametrize(
    ("failure", "kind"),
    [(MemoryError("native allocation"), "allocation"), (RecursionError("native depth"), "depth")],
)
async def test_native_resource_failure_becomes_uncatchable_limit(
    monkeypatch: pytest.MonkeyPatch, failure: Exception, kind: str
) -> None:
    async def failed_finish(self: methods.Text) -> str:
        raise failure

    monkeypatch.setattr(methods.Text, "finish", failed_finish)
    with pytest.raises(ScriptLimit) as caught:
        await invoke(Meter(), "abc", "upper")
    assert caught.value.kind == kind
    assert caught.value.where == HERE
    assert caught.value.__cause__ is failure
    assert not isinstance(caught.value, Exception)


async def test_native_method_contract_requires_a_receiver() -> None:
    with pytest.raises(ScriptError) as caught:
        await METHODS[str]["strip"](Meter(), (), {}, HERE)
    assert caught.value.kind == "TypeError"
    assert caught.value.where == HERE
    assert "receiver" in caught.value.message


async def test_dictionary_snapshot_reports_concurrent_size_change() -> None:
    source: dict[object, object] = {"a": 1, "b": 2}
    reached, resume = asyncio.Event(), asyncio.Event()

    class PausedSnapshot(Meter):
        async def work(self, units: int, where: Where) -> None:
            await super().work(units, where)
            reached.set()
            await resume.wait()

    snapshot = asyncio.create_task(methods.copied(PausedSnapshot(), source, HERE))
    try:
        await asyncio.wait_for(reached.wait(), 2)
        await mapping_set(Meter(), source, "other", 3, HERE)
        resume.set()
        with pytest.raises(ScriptError) as caught:
            await snapshot
        assert caught.value.kind == "ValueError"
        assert caught.value.where == HERE
        assert isinstance(caught.value.__cause__, RuntimeError)
        assert source == {"a": 1, "b": 2, "other": 3}
    finally:
        snapshot.cancel()
        await asyncio.gather(snapshot, return_exceptions=True)


async def test_dictionary_copy_reports_concurrent_size_change(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    source: dict[object, object] = {"a": 1, "b": 2}
    reached, resume = asyncio.Event(), asyncio.Event()

    async def observed_get(
        caller: Caller, mapping: dict[object, object], key: object, where: Where
    ) -> object:
        value = await mapping_get(caller, mapping, key, where)
        if mapping is source:
            reached.set()
            await resume.wait()
        return value

    monkeypatch.setattr(methods, "mapping_get", observed_get)
    copying = asyncio.create_task(invoke(Meter(), source, "copy"))
    try:
        await asyncio.wait_for(reached.wait(), 2)
        await mapping_set(Meter(), source, "other", 3, HERE)
        resume.set()
        with pytest.raises(ScriptError) as caught:
            await copying
        assert caught.value.kind == "ValueError"
        assert caught.value.where == HERE
        assert isinstance(caught.value.__cause__, RuntimeError)
        assert source == {"a": 1, "b": 2, "other": 3}
    finally:
        copying.cancel()
        await asyncio.gather(copying, return_exceptions=True)


@pytest.mark.parametrize(
    ("name", "args", "move_units"), [("remove", (1,), 2), ("insert", (0, 4), 4), ("pop", (0,), 3)]
)
async def test_list_relocation_rejects_size_change_while_yielding(
    name: str, args: tuple[object, ...], move_units: int
) -> None:
    values = [1, 2, 3]
    reached, resume = asyncio.Event(), asyncio.Event()

    class PausedMove(Meter):
        async def work(self, units: int, where: Where) -> None:
            await super().work(units, where)
            if units == move_units:
                reached.set()
                await resume.wait()

    moving = asyncio.create_task(invoke(PausedMove(), values, name, *args))
    try:
        await asyncio.wait_for(reached.wait(), 2)
        assert await invoke(Meter(), values, "append", 9) is None
        resume.set()
        with pytest.raises(ScriptError) as caught:
            await moving
        assert caught.value.kind == "ValueError"
        assert caught.value.where == HERE
        assert caught.value.message == f"list changed during {name}"
        assert values == [1, 2, 3, 9]
    finally:
        moving.cancel()
        await asyncio.gather(moving, return_exceptions=True)

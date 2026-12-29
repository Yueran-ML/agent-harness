"""The language's values and bounded conversions agree with their contracts."""

from __future__ import annotations

import ast
import asyncio
from collections.abc import Awaitable, Callable, Mapping, Sequence
from dataclasses import replace
from typing import cast

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st
from pydantic import JsonValue

from clavilux.workflows.script.errors import ScriptError, ScriptLimit, Where
from clavilux.workflows.script.values import (
    BoundMethod,
    BudgetValue,
    Builtin,
    Caller,
    Function,
    Limits,
    Pending,
    TaskValue,
    TypeValue,
    from_data,
    is_callable,
    repr_of,
    size_of,
    text_of,
    to_data,
    type_name,
)

# These are contract boundaries, not timing/RSS guesses. Small limits in individual
# cases deliberately force a failure; 48 DAG levels and 4096 characters are spec values.
HERE = Where(7, 3)


class Meter:
    def __init__(self, limits: Limits | None = None) -> None:
        self.limits = Limits() if limits is None else limits
        self.allocated = 0
        self.units = 0
        self.work_calls: list[int] = []
        self.cancel_after: int | None = None
        self.on_work: Callable[[], None] | None = None

    async def call(
        self,
        function: object,
        args: Sequence[object],
        kwargs: Mapping[str, object],
        where: Where,
    ) -> object:
        assert isinstance(function, Builtin | TypeValue | BoundMethod)
        return await function.call(self, tuple(args), dict(kwargs), where)

    def charge(self, size: int, where: Where) -> None:
        assert size >= 0
        if self.allocated + size > self.limits.allocation:
            raise ScriptLimit("allocation", str(self.limits.allocation), where)
        self.allocated += size

    def checked(self, value: object, where: Where) -> object:
        kind = type(value)
        if kind is str and len(cast(str, value)) > self.limits.string:
            raise ScriptLimit("string", str(self.limits.string), where)
        if kind in (list, tuple, dict) and len(cast(Sequence[object], value)) > self.limits.items:
            raise ScriptLimit("items", str(self.limits.items), where)
        if kind is int and abs(cast(int, value)) >= 10**self.limits.digits:
            raise ScriptLimit("digits", str(self.limits.digits), where)
        return value

    async def work(self, units: int, where: Where) -> None:
        assert units >= 0
        if self.units + units > self.limits.steps:
            raise ScriptLimit("steps", str(self.limits.steps), where)
        self.units += units
        self.work_calls.append(units)
        if self.on_work is not None:
            self.on_work()
        if self.cancel_after is not None and self.units >= self.cancel_after:
            raise asyncio.CancelledError
        await asyncio.sleep(0)

    def log(self, text: str) -> None:
        assert isinstance(text, str)


async def native(
    caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
) -> object:
    await caller.work(1, where)
    return args, kwargs


async def begun() -> object:
    return "begun"


def function(source: str = "def f(a, /, b=2, *, key=3): pass") -> Function:
    node = cast(ast.FunctionDef | ast.AsyncFunctionDef, ast.parse(source).body[0])
    return Function(
        "f", node, isinstance(node, ast.AsyncFunctionDef), (2,), {"key": 3}, {}, {}, HERE
    )


def wrappers() -> list[tuple[object, str, str, bool]]:
    return [
        (function(), "function", "<function f>", True),
        (Builtin("len", native), "builtin", "<builtin len>", True),
        (TypeValue("str", str, native), "type", "<type str>", True),
        (BoundMethod([], "append", native), "method", "<bound method append>", True),
        (Pending("agent(...)", begun, HERE), "pending", "<pending agent(...)>", False),
        (Pending("f", begun, HERE), "pending", "<pending f>", False),
        (TaskValue("find", object()), "task", "<task find>", False),
        (BudgetValue(None, lambda: 0), "budget", "<budget>", False),
    ]


def test_limits_have_the_published_defaults_and_can_be_replaced() -> None:
    assert Limits() == Limits(20_000_000, 10_000, 32, 4_194_304, 200_000, 4300, 536_870_912)
    assert replace(Limits(), steps=100).steps == 100
    assert Limits().steps == 20_000_000


@pytest.mark.parametrize(
    ("value", "name", "size"),
    [
        (None, "NoneType", 8),
        (True, "bool", 8),
        (False, "bool", 8),
        (0, "int", 32),
        (255, "int", 33),
        (-256, "int", 34),
        (2.5, "float", 24),
        ("", "str", 64),
        ("中😀", "str", 72),
        ([], "list", 64),
        ([1, 2], "list", 80),
        ((), "tuple", 64),
        ((1,), "tuple", 72),
        ({}, "dict", 64),
        ({"a": [1]}, "dict", 80),
        (b"x", "bytes", 64),
    ],
)
def test_type_names_and_sizes_are_shallow_and_deterministic(
    value: object, name: str, size: int
) -> None:
    assert type_name(value) == name
    assert size_of(value) == size
    assert not is_callable(value)


async def test_language_wrappers_have_only_the_documented_representations() -> None:
    for value, name, representation, callable_value in wrappers():
        assert type_name(value) == name
        assert size_of(value) == 64
        assert is_callable(value) is callable_value
        if isinstance(value, Pending | TaskValue):
            for convert in (text_of, repr_of, to_data):
                with pytest.raises(ScriptError, match="Use await to get its result") as caught:
                    await convert(Meter(), value, HERE)
                assert caught.value.kind == "TypeError"
            continue
        assert await text_of(Meter(), value, HERE) == representation
        assert await repr_of(Meter(), value, HERE) == representation
        with pytest.raises(ScriptError, match="not data that JSON can hold") as caught:
            await to_data(Meter(), value, HERE)
        assert caught.value.kind == "TypeError"


def test_native_python_callables_are_not_callable_script_values() -> None:
    assert not is_callable(native)
    assert not is_callable(str)


async def test_wrappers_hold_callbacks_without_executing_them_or_copying_the_receiver() -> None:
    receiver: list[object] = []
    method = BoundMethod(receiver, "append", native)
    receiver.append(1)
    assert method.receiver is receiver
    assert await method.call(Meter(), (receiver, 2), {}, HERE) == (([1], 2), {})
    assert await Builtin("f", native).call(Meter(), (), {"x": 2}, HERE) == ((), {"x": 2})
    assert await TypeValue("str", str, native).call(Meter(), (1,), {}, HERE) == ((1,), {})


@pytest.mark.parametrize(
    ("source", "count"),
    [
        ("def f(): pass", 0),
        ("def f(a, /, b, *, c): pass", 2),
        ("def f(*args, **kwargs): pass", 3),
        ("async def f(a, b, c, d, *args): pass", 3),
        ("async def f(a, b=1): pass", 2),
    ],
)
def test_function_positional_counts_match_stage_callback_arity(source: str, count: int) -> None:
    value = function(source)
    assert value.positional() == count
    assert value.is_async == source.startswith("async")
    assert value.defaults == (2,)
    assert value.kw_defaults == {"key": 3}
    assert value.where == HERE


def test_lambdas_keep_an_opaque_closure_and_their_loop_snapshot() -> None:
    node = cast(ast.Lambda, ast.parse("lambda a, /, b=2: a + b", mode="eval").body)
    closure = object()
    snapshot: dict[str, object] = {"item": 4}
    value = Function("<lambda>", node, False, (2,), {}, closure, snapshot, HERE)
    assert value.positional() == 2
    assert value.closure is closure
    assert value.snapshot is snapshot
    assert value != Function("<lambda>", node, False, (2,), {}, closure, snapshot, HERE)


async def test_pending_and_task_wrappers_leave_start_and_join_to_the_scheduler() -> None:
    pending = Pending("f", begun, HERE)
    assert not pending.started
    with pytest.raises(ScriptError, match="f is a pending call"):
        await repr_of(Meter(), pending, HERE)
    assert not pending.started
    pending.started = True
    assert await pending.begin() == "begun"
    handle = object()
    task = TaskValue("f", handle)
    assert task.handle is handle
    assert task != TaskValue("f", handle)


def test_budget_facade_keeps_the_recorded_total_and_reads_current_delivered_spend() -> None:
    delivered = [3]
    bounded = BudgetValue(20, lambda: delivered[0])
    unbounded = BudgetValue(None, lambda: delivered[0])
    assert bounded.total == 20
    assert unbounded.total is None
    assert bounded.spent_now() == unbounded.spent_now() == 3
    delivered[0] = 25
    assert bounded.total == 20
    assert bounded.spent_now() == unbounded.spent_now() == 25


@pytest.mark.parametrize(
    "value",
    [None, True, False, 0, -12, 2.5, "", "中😀", [], (), {}, [1, {"x": (2, None)}]],
)
async def test_data_copies_preserve_json_values_and_turn_tuples_into_lists(value: object) -> None:
    result = await to_data(Meter(), value, HERE)
    expected: object = [1, {"x": [2, None]}] if value == [1, {"x": (2, None)}] else value
    if value == ():
        expected = []
    assert result == expected
    assert await from_data(Meter(), result, HERE) == result


async def test_data_copies_expand_shared_occurrences_and_detach_every_mutable_container() -> None:
    shared: list[JsonValue] = [{"n": 1}]
    source: JsonValue = [shared, shared]
    result = cast(list[list[dict[str, JsonValue]]], await from_data(Meter(), source, HERE))
    result[0][0]["n"] = 2
    assert result == [[{"n": 2}], [{"n": 1}]]
    assert source == [[{"n": 1}], [{"n": 1}]]
    assert result[0] is not result[1]
    assert result[0][0] is not result[1][0]


async def test_conversion_allocations_charge_each_value_and_slot_once() -> None:
    source = {"a": ["b", (True, 2)], "c": None}
    meter = Meter()
    assert await to_data(meter, source, HERE) == {"a": ["b", [True, 2]], "c": None}
    assert meter.allocated == sum(
        size_of(value) for value in (source, "a", source["a"], "b", (True, 2), True, 2, "c", None)
    )


async def test_shared_data_is_charged_at_every_expansion() -> None:
    child: list[object] = [1]
    meter = Meter()
    assert await to_data(meter, [child, child], HERE) == [[1], [1]]
    assert meter.allocated == size_of([child, child]) + 2 * (size_of(child) + size_of(1))


@pytest.mark.parametrize("value", [float("inf"), float("-inf"), float("nan"), b"x", {1}, object()])
async def test_data_rejects_non_json_scalars_and_host_objects(value: object) -> None:
    with pytest.raises(ScriptError, match="not data that JSON can hold") as caught:
        await to_data(Meter(), value, HERE)
    assert caught.value.kind == "TypeError"
    assert caught.value.where == HERE


@pytest.mark.parametrize("key", [None, True, 1, 2.5, ("x",)])
async def test_data_rejects_non_string_dictionary_keys(key: object) -> None:
    with pytest.raises(ScriptError, match="JSON object keys must be strings") as caught:
        await to_data(Meter(), {key: 1}, HERE)
    assert caught.value.kind == "TypeError"


class ForeignString(str):
    def __str__(self) -> str:
        raise AssertionError("a host conversion must never be invoked")

    def __repr__(self) -> str:
        raise AssertionError("a host representation must never be invoked")


@pytest.mark.parametrize("convert", [to_data, text_of, repr_of])
async def test_conversion_never_invokes_arbitrary_python_methods(
    convert: Callable[[Caller, object, Where], Awaitable[object]],
) -> None:
    with pytest.raises(ScriptError, match="ForeignString"):
        await convert(Meter(), ForeignString("x"), HERE)


@pytest.mark.parametrize("convert", [to_data, text_of, repr_of])
async def test_direct_and_indirect_container_cycles_raise_a_located_script_error(
    convert: Callable[[Caller, object, Where], Awaitable[object]],
) -> None:
    direct: list[object] = []
    direct.append(direct)
    dictionary: dict[str, object] = {}
    indirect: list[object] = [(dictionary,)]
    dictionary["back"] = indirect
    for source in (direct, dictionary):
        with pytest.raises(ScriptError, match="cycle") as caught:
            await convert(Meter(), source, HERE)
        assert caught.value.kind == "TypeError"
        assert caught.value.where == HERE


@pytest.mark.parametrize("convert", [to_data, text_of, repr_of])
async def test_deeply_shared_dags_hit_work_limits_without_expanding_exponentially(
    convert: Callable[[Caller, object, Where], Awaitable[object]],
) -> None:
    value: object = "leaf"
    for _ in range(48):
        value = [value, value]
    meter = Meter(replace(Limits(), steps=1000))
    with pytest.raises(ScriptLimit) as caught:
        await convert(meter, value, HERE)
    assert caught.value.kind == "steps"
    assert meter.units <= 1000


@pytest.mark.parametrize("convert", [to_data, text_of, repr_of])
async def test_deep_traversal_uses_a_stack_instead_of_python_recursion(
    convert: Callable[[Caller, object, Where], Awaitable[object]],
) -> None:
    value: object = None
    for _ in range(1500):
        value = [value]
    result = await convert(Meter(), value, HERE)
    if isinstance(result, str):
        assert result == "[" * 1500 + "None" + "]" * 1500
    else:
        for _ in range(1500):
            assert isinstance(result, list)
            result = cast(list[object], result)[0]
        assert result is None


@pytest.mark.parametrize(
    ("value", "limits", "kind"),
    [
        ("abcd", replace(Limits(), string=3), "string"),
        ([1, 2], replace(Limits(), items=1), "items"),
        ((1, 2), replace(Limits(), items=1), "items"),
        ({"a": 1, "b": 2}, replace(Limits(), items=1), "items"),
        (100, replace(Limits(), digits=2), "digits"),
        (-100, replace(Limits(), digits=2), "digits"),
        ({"long": 1}, replace(Limits(), string=3), "string"),
        ([1], replace(Limits(), allocation=71), "allocation"),
    ],
)
async def test_data_checks_shallow_limits_before_copying(
    value: object, limits: Limits, kind: str
) -> None:
    with pytest.raises(ScriptLimit) as caught:
        await to_data(Meter(limits), value, HERE)
    assert caught.value.kind == kind
    assert caught.value.where == HERE


async def test_large_string_values_are_metered_and_keys_fit_one_native_batch() -> None:
    text = "x" * 9000
    meter = Meter()
    key = "k" * 4096
    assert await to_data(meter, {key: text}, HERE) == {key: text}
    assert max(meter.work_calls) <= 16  # 4096 / 256, exactly the native chunk contract.
    assert sum(meter.work_calls) >= (9000 + 255) // 256 + 16
    with pytest.raises(ScriptLimit, match="dictionary key exceeds one native batch"):
        await to_data(Meter(), {text: 1}, HERE)


@pytest.mark.parametrize(
    "value",
    [
        None,
        True,
        False,
        0,
        1,
        -33,
        2.5,
        -0.0,
        float("inf"),
        float("nan"),
        "",
        "simple",
        "'",
        '"',
        "both'\"",
        "\\\t\n\r\x00\x1f\x7f\x85\u2028\U0001ffff",
        "汉字 café 😀",
        [],
        (),
        {},
        ["a", (True, None), {"b": [1, 2]}],
        (1,),
        (1, 2),
        {(None, 2): ("x",), True: [3]},
    ],
)
async def test_text_and_representations_match_python_for_permitted_values(value: object) -> None:
    assert await text_of(Meter(), value, HERE) == str(value)
    assert await repr_of(Meter(), value, HERE) == repr(value)


@pytest.mark.parametrize("convert", [text_of, repr_of])
async def test_shared_containers_are_printed_each_time_without_being_mistaken_for_cycles(
    convert: Callable[[Caller, object, Where], Awaitable[object]],
) -> None:
    child: list[object] = [1, {"a": 2}]
    value = [child, child]
    assert await convert(Meter(), value, HERE) == repr(value)


@pytest.mark.parametrize("value", ["plain", "'\\\n中", [1, {"a": True}], BudgetValue(2, lambda: 1)])
async def test_representation_charges_only_the_output_string_once(value: object) -> None:
    meter = Meter()
    result = await repr_of(meter, value, HERE)
    assert meter.allocated == size_of(result)


async def test_large_strings_take_the_worker_materialization_path_without_changing_text() -> None:
    text = "a'\"\n中" * 1200
    assert await text_of(Meter(), text, HERE) == text
    assert await repr_of(Meter(), text, HERE) == repr(text)


async def test_large_integers_are_rendered_in_decimal_chunks_without_the_host_digit_limit() -> None:
    limits = replace(Limits(), digits=6000, steps=40_000_000)
    value = 10**5000 + 123
    assert await text_of(Meter(limits), value, HERE) == "1" + "0" * 4997 + "123"
    assert await repr_of(Meter(limits), -value, HERE) == "-1" + "0" * 4997 + "123"


async def test_bigint_work_is_reserved_before_decimal_conversion() -> None:
    meter = Meter(replace(Limits(), steps=100))
    with pytest.raises(ScriptLimit) as caught:
        await text_of(meter, 10**500, HERE)
    assert caught.value.kind == "steps"
    assert meter.allocated == size_of("")


@pytest.mark.parametrize("value", ["\n", [1, 2], Builtin("long-label", native)])
async def test_representation_growth_checks_escaped_text_and_symbol_names(value: object) -> None:
    with pytest.raises(ScriptLimit) as caught:
        await repr_of(Meter(replace(Limits(), string=3)), value, HERE)
    assert caught.value.kind == "string"


async def test_representation_can_exhaust_allocation_before_its_string_limit() -> None:
    with pytest.raises(ScriptLimit) as caught:
        await text_of(Meter(replace(Limits(), allocation=67)), "a", HERE)
    assert caught.value.kind == "allocation"


@pytest.mark.parametrize("convert", [to_data, text_of, repr_of])
async def test_cancellation_propagates_inside_conversions_without_modifying_the_input(
    convert: Callable[[Caller, object, Where], Awaitable[object]],
) -> None:
    value: dict[str, object] = {"items": ["x" * 9000] * 5}
    meter = Meter()
    meter.cancel_after = 35
    with pytest.raises(asyncio.CancelledError):
        await convert(meter, value, HERE)
    assert value == {"items": ["x" * 9000] * 5}


async def test_cancellation_during_final_materialization_does_not_own_script_containers(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    entered = asyncio.Event()
    received: list[str] = []

    async def held_join(join: Callable[[Sequence[str]], str], parts: Sequence[str]) -> str:
        received.extend(parts)
        entered.set()
        await asyncio.Future[None]()
        return join(parts)

    monkeypatch.setattr(asyncio, "to_thread", held_join)
    original = ["x" * 5000]
    task = asyncio.create_task(repr_of(Meter(), original, HERE))
    await entered.wait()
    task.cancel()
    with pytest.raises(asyncio.CancelledError):
        await task
    assert original == ["x" * 5000]
    assert "".join(received) == repr(original)


@pytest.mark.parametrize("convert", [to_data, text_of, repr_of])
async def test_dictionary_changes_while_yielded_are_script_errors(
    convert: Callable[[Caller, object, Where], Awaitable[object]],
) -> None:
    source: dict[str, object] = {"a": 1}
    meter = Meter()

    def change() -> None:
        # First value visit is before iterator creation. A later visit is inside it.
        if meter.units >= 3:
            source["b"] = 2

    meter.on_work = change
    with pytest.raises(ScriptError, match="dictionary changed size") as caught:
        await convert(meter, source, HERE)
    assert caught.value.kind == "ValueError"


async def test_a_list_growing_during_conversion_still_obeys_destination_item_limits() -> None:
    source: list[object] = [0]
    meter = Meter(replace(Limits(), items=3))

    def append() -> None:
        if meter.units > 1 and len(source) < 4:
            source.append(0)

    meter.on_work = append
    with pytest.raises(ScriptLimit) as caught:
        await to_data(meter, source, HERE)
    assert caught.value.kind == "items"


async def test_slots_added_to_a_growing_source_are_charged_as_they_are_copied() -> None:
    source: list[object] = [0]
    meter = Meter()

    def append() -> None:
        if meter.units > 1 and len(source) < 4:
            source.append(0)

    meter.on_work = append
    assert await to_data(meter, source, HERE) == [0, 0, 0, 0]
    assert meter.allocated == size_of(source) + 4 * size_of(0)


json_values = st.recursive(
    st.none()
    | st.booleans()
    | st.integers(min_value=-(10**50), max_value=10**50)
    | st.floats(allow_nan=False, allow_infinity=False)
    | st.text(max_size=100),
    lambda children: (
        st.lists(children, max_size=5) | st.dictionaries(st.text(max_size=20), children, max_size=5)
    ),
    max_leaves=30,
)


@settings(max_examples=100, deadline=None)
@given(json_values)
def test_generated_json_values_round_trip_and_render_like_python(value: JsonValue) -> None:
    async def compare() -> None:
        copied = await to_data(Meter(), value, HERE)
        assert copied == value
        assert await from_data(Meter(), copied, HERE) == value
        assert await text_of(Meter(), value, HERE) == str(value)
        assert await repr_of(Meter(), value, HERE) == repr(value)

    asyncio.run(compare())

"""Programs exercise control flow, evaluation order, containers and aliasing."""

from __future__ import annotations

import asyncio
from collections.abc import Callable, Mapping
from textwrap import dedent

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from columbina.workflows.script.errors import ScriptError, Where
from columbina.workflows.script.interpret import Counters, Interpreter
from columbina.workflows.script.validate import parsed
from columbina.workflows.script.values import BudgetValue, Limits, TaskValue

META = 'META = {"name": "test", "description": "Interpreter contract."}\n'

# The long values straddle the documented private-copy batches (1024 / 4096),
# not wall-clock thresholds. Property examples stay small to cover syntax, not load.


class FakeHost:
    def __init__(self) -> None:
        self.ticks = 0
        self.lines: list[str] = []
        self.joins: list[tuple[TaskValue, Where]] = []
        self.on_tick: Callable[[], None] = lambda: None

    async def tick(self) -> None:
        self.ticks += 1
        self.on_tick()
        await asyncio.sleep(0)

    async def join(self, task: TaskValue, where: Where) -> object:
        self.joins.append((task, where))
        return task.handle

    def log(self, text: str) -> None:
        self.lines.append(text)


def interpreter(
    body: str,
    *,
    values: Mapping[str, object] | None = None,
    limits: Limits | None = None,
    host: FakeHost | None = None,
    counters: Counters | None = None,
    nested: str | None = None,
) -> Interpreter:
    return Interpreter(
        parsed(META + dedent(body).lstrip("\n")),
        {} if values is None else values,
        FakeHost() if host is None else host,
        limits=Limits() if limits is None else limits,
        counters=counters,
        nested=nested,
    )


@pytest.mark.parametrize(
    ("source", "expected"),
    [
        ("pass", None),
        ("return", None),
        ("return META['name']", "test"),
        ("a = b = [1]\na[0] = 2\nreturn b", [2]),
        ("a, (b, *middle, c) = [1, [2, 3, 4, 5]]\nreturn a, b, middle, c", (1, 2, [3, 4], 5)),
        ("first, *rest = [1]\nreturn first, rest", (1, list[object]())),
        ("[] = []\nreturn True", True),
        ("if True:\n    result = 1\nelse:\n    result = 2\nreturn result", 1),
        (
            "if False:\n    result = 1\nelif False:\n    result = 2\n"
            "else:\n    result = 3\nreturn result",
            3,
        ),
        ("return 1 if True else 2", 1),
        ("return 1 if False else 2", 2),
        ("return [] and (1 / 0)", []),
        ("return 0 or 'value'", "value"),
        ("return 'value' or (1 / 0)", "value"),
        ("return 1 and 2 and 3", 3),
        ("return 0 or False or None", None),
        ("return 1 < 2 <= 2 != 3", True),
        ("return 3 < 2 < (1 / 0)", False),
        ("return -3, +2, ~1, not []", (-3, 2, -2, True)),
        (
            "return [0, *[1, 2]], (0, *(1, 2)), [*'ab'], [*[]]",
            ([0, 1, 2], (0, 1, 2), ["a", "b"], list[object]()),
        ),
        ("return {'a': 0, **{'b': 2, 'a': 1}, **{}}", {"a": 1, "b": 2}),
        ("return (chosen := 4), chosen", (4, 4)),
        ("return [x * y for x in [1, 2] if x for y in [0, 3] if y if y > 1]", [3, 6]),
        ("return {x: x + 1 for x in [0, 1, 1]}", {0: 1, 1: 2}),
        (
            "return [x for x in []], {x: x for x in []}",
            (list[object](), dict[object, object]()),
        ),
        ("return (x + 1 for x in [1, 2])", [2, 3]),
        ("return [x for x in [0, 1, 2] if x < 2 if x]", [1]),
        ("return 'abc'[True], (1, 2)[-1], [3, 4][0]", ("b", 2, 3)),
        ("return 'abc'[::-1], (1, 2, 3)[1:], [1, 2, 3][::2]", ("cba", (2, 3), [1, 3])),
        ("return 'abc'[3:1], [1][:0], (1,)[1:]", ("", list[object](), ())),
        ("a = [1, 2]\nb = a\na[1:] = [3, 4]\nreturn a, b", ([1, 3, 4], [1, 3, 4])),
        ("a = [0, 1, 2, 3]\na[::-2] = [8, 9]\nreturn a", [0, 9, 2, 8]),
        ("a = [1, 2, 3]\na[:] = a\ndel a[::2]\ndel a[0]\nreturn a", []),
        ("a = [1, 2, 3]\ndel a[1:]\nreturn a", [1]),
        ("a = [1]\na[True - 1] = 2\nreturn a", [2]),
        (
            "d = {(1, 'a'): 2}\nd[(1, 'a')] = 3\na = d[(1, 'a')]\ndel d[(1, 'a')]\nreturn a, d",
            (3, dict[object, object]()),
        ),
        ("a = 1\na += 2\na *= 3\nreturn a", 9),
        ("a = [1]\nb = a\na += [2]\na *= 2\nreturn a, b", ([1, 2, 1, 2], [1, 2, 1, 2])),
        ("d = {'a': 1}\ne = d\nd |= {'b': 2}\nreturn e", {"a": 1, "b": 2}),
        ("a = [[1]]\na[0] += [2]\na[0] *= 2\nreturn a", [[1, 2, 1, 2]]),
        ("return f'x={2}', f'{3!r}', f'{2.5:.1f}'", ("x=2", "3", "2.5")),
        ("assert True\nreturn 'ok'", "ok"),
    ],
)
async def test_statement_and_expression_results(source: str, expected: object) -> None:
    assert await interpreter(source).run() == expected


async def test_loop_control_and_else_follow_normal_exhaustion_only() -> None:
    run = interpreter(
        """
        result = []
        for x in [0, 1, 2, 3]:
            if x == 1:
                continue
            if x == 3:
                break
            result.append(x)
        else:
            result.append(99)
        for x in []:
            result.append(99)
        else:
            result.append(4)
        n = 0
        while n < 3:
            n += 1
            if n == 1:
                continue
            result.append(n)
        else:
            result.append(5)
        while True:
            break
        else:
            result.append(99)
        return result
        """
    )
    assert await run.run() == [0, 2, 4, 2, 3, 5]


async def test_subscript_augmented_assignment_evaluates_receiver_and_index_once() -> None:
    run = interpreter(
        """
        calls = []
        values = [2]
        def receiver():
            calls.append('receiver')
            return values
        def index():
            calls.append('index')
            return 0
        def right():
            calls.append('right')
            return 3
        receiver()[index()] += right()
        return calls, values
        """
    )
    assert await run.run() == (["receiver", "index", "right"], [5])


async def test_comprehensions_do_not_leak_targets_and_walrus_binds_the_enclosing_function() -> None:
    run = interpreter(
        """
        x = [1, 2]
        result = [x for x in x]
        def f():
            pairs = [[(saved := (a, b)) for b in [3, 4]] for a in [1, 2]]
            return pairs, saved
        return result, x, f()
        """
    )
    assert await run.run() == ([1, 2], [1, 2], ([[(1, 3), (1, 4)], [(2, 3), (2, 4)]], (2, 4)))


async def test_generator_expressions_are_eager_and_dict_keys_precede_values() -> None:
    run = interpreter(
        """
        seen = []
        def record(x):
            seen.append(x)
            return x
        all_values = (record(x) for x in [False, True])
        table = {record(1): record(2)}
        return all_values, table, seen
        """
    )
    assert await run.run() == ([False, True], {1: 2}, [False, True, 1, 2])


@pytest.mark.parametrize("source", ["return (*args,)", "return args[:]", "return args[::-1]"])
async def test_long_private_tuple_copy(source: str) -> None:
    value = tuple(range(1025))
    expected = value[::-1] if "-1" in source else value
    assert await interpreter(source, values={"args": value}).run() == expected


@pytest.mark.parametrize("source", ["return args[:]", "return f'{args}'", "return f'prefix{args}'"])
async def test_long_string_copy(source: str) -> None:
    value = "中" * 4097
    expected = "prefix" + value if "prefix" in source else value
    assert await interpreter(source, values={"args": value}).run() == expected


async def test_global_shadowing_and_log_forwarding() -> None:
    host = FakeHost()
    run = interpreter("len = 7\nreturn len, args", values={"args": 3}, host=host)
    run.log("line")
    assert await run.run() == (7, 3)
    assert host.lines == ["line"]


async def test_value_attributes_are_returned_without_becoming_methods() -> None:
    budget = BudgetValue(100, lambda: 3)
    assert await interpreter("return budget.total", values={"budget": budget}).run() == 100


@given(st.lists(st.integers(-20, 20), max_size=12), st.integers(-4, 4))
@settings(max_examples=60, deadline=None)
async def test_short_statement_programs_match_cpython(values: list[int], threshold: int) -> None:
    program = dedent(
        """
        result = []
        total = 0
        for x in args:
            if x < threshold:
                continue
            total += x
            result.append(total)
        else:
            result.append(total)
        index = 0
        while index < len(result):
            result[index] = result[index] * 2
            index += 1
        """
    )
    context: dict[str, object] = {"args": values, "threshold": threshold}
    exec(program, context)
    run = interpreter(
        f"threshold = {threshold}\n" + program + "\nreturn result", values={"args": values}
    )
    assert await run.run() == context["result"]


_ATOMS = st.integers(-20, 20).map(str)
_EXPRESSIONS = st.recursive(
    _ATOMS,
    lambda child: st.tuples(
        child, st.sampled_from(["+", "-", "*", "//", "%", "<", "=="]), child
    ).map(lambda parts: f"({parts[0]} {parts[1]} {parts[2]})"),
    max_leaves=10,
)


@given(_EXPRESSIONS)
@settings(max_examples=80, deadline=None)
async def test_random_expressions_match_cpython_including_error_kinds(expression: str) -> None:
    try:
        expected: object = eval(expression, {"__builtins__": {}})
    except ZeroDivisionError:
        with pytest.raises(ScriptError) as failure:
            await interpreter("return " + expression).run()
        assert failure.value.kind == "ZeroDivisionError"
    else:
        result = await interpreter("return " + expression).run()
        assert result == expected
        assert type(result) is type(expected)


async def test_slice_commit_preserves_aliases_and_never_exposes_partial_edits() -> None:
    original: list[object] = list(range(12))
    changed = [99, 100, 101]
    host = FakeHost()
    observed: list[list[object]] = []
    host.on_tick = lambda: observed.append(original.copy())
    run = interpreter(
        "args[:] = [99, 100, 101]\nreturn args",
        values={"args": original},
        host=host,
        limits=Limits(yield_every=1),
    )
    result = await run.run()
    assert result is original
    assert original == changed
    assert all(snapshot == list(range(12)) or snapshot == changed for snapshot in observed)


@pytest.mark.parametrize("delete", [False, True])
async def test_mutation_rechecks_size_after_another_script_changes_the_same_list(
    delete: bool,
) -> None:
    values: list[object] = [0, 1]
    host = FakeHost()
    run = interpreter("pass", host=host, limits=Limits(yield_every=1))
    changed = False

    def mutate_once() -> None:
        nonlocal changed
        if not changed:
            changed = True
            values.append(2)

    host.on_tick = mutate_once
    if delete:
        await run._delete(values, 0, Where(2, 1))  # pyright: ignore[reportPrivateUsage]
        assert values == [1, 2]
    else:
        await run._changed_slice(values, slice(1, 2), [9], Where(2, 1))  # pyright: ignore[reportPrivateUsage]
        assert values == [0, 9, 2]
    assert run.counters.steps >= 5


async def test_slice_read_reports_concurrent_removal_with_a_source_location() -> None:
    values: list[object] = [1, 2]
    host = FakeHost()
    host.on_tick = values.clear
    run = interpreter("pass", host=host, limits=Limits(yield_every=1))
    with pytest.raises(ScriptError) as failure:
        await run._get(values, slice(None), Where(3, 4))  # pyright: ignore[reportPrivateUsage]
    assert failure.value.kind == "IndexError"
    assert failure.value.where == Where(3, 4)

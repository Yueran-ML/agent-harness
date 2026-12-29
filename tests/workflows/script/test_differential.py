"""Trusted generated programs are evaluated by CPython only as a test oracle.

There is no eval/exec route in the production interpreter. The bounded grammar
below makes ordinary values, short expressions and finite statement lists; it
does not generate the language's intentional loop-closure or identity differences.
"""

from __future__ import annotations

import asyncio
import textwrap
from collections.abc import Sequence
from typing import Any

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from clavilux.workflows.script.errors import ScriptError, Where
from clavilux.workflows.script.interpret import Interpreter
from clavilux.workflows.script.validate import parsed
from clavilux.workflows.script.values import Limits, TaskValue

META = "META = {'name': 'differential', 'description': 'Generated local oracle.'}\n"


class Host:
    async def tick(self) -> None:
        await asyncio.sleep(0)

    async def join(self, task: TaskValue, where: Where) -> object:
        raise AssertionError("a generated pure program cannot await a task")

    def log(self, text: str) -> None:
        assert text.startswith("Caught line ")
        assert "ZeroDivisionError" in text


async def _assert_same(source: str) -> None:
    namespace: dict[str, Any] = {}
    try:
        # Only the test-owned grammar reaches this oracle, never user script input.
        exec("def oracle():\n" + textwrap.indent(source, "    ") + "\nresult = oracle()", namespace)
    except (
        TypeError,
        ValueError,
        KeyError,
        IndexError,
        ZeroDivisionError,
        OverflowError,
        AssertionError,
        NameError,
    ) as native:
        with pytest.raises(ScriptError) as caught:
            await Interpreter(parsed(source), {}, Host(), limits=Limits()).run()
        expected = "NameError" if isinstance(native, NameError) else type(native).__name__
        assert caught.value.kind == expected, source
    else:
        actual = await Interpreter(parsed(source), {}, Host(), limits=Limits()).run()
        assert actual == namespace["result"], source
        assert type(actual) is type(namespace["result"]), source


def _binary(parts: tuple[str, str, str]) -> str:
    left, operation, right = parts
    return f"({left} {operation} {right})"


def _unary(parts: tuple[str, str]) -> str:
    operation, value = parts
    return f"({operation} {value})"


def _power(parts: tuple[str, int]) -> str:
    value, exponent = parts
    return f"({value} ** {exponent})"


def _list(items: Sequence[str]) -> str:
    return "[" + ", ".join(items) + "]"


def _tuple(items: Sequence[str]) -> str:
    return "(" + ", ".join(items) + ("," if items else "") + ")"


def _mapping(items: Sequence[str]) -> str:
    return "{" + ", ".join(f"{index}: {item}" for index, item in enumerate(items)) + "}"


NUMBERS: st.SearchStrategy[str] = st.recursive(
    st.integers(-12, 12).map(repr),
    lambda children: st.one_of(
        st.tuples(
            children, st.sampled_from(["+", "-", "*", "//", "%", "&", "|", "^"]), children
        ).map(_binary),
        st.tuples(st.sampled_from(["+", "-", "~"]), children).map(_unary),
        st.tuples(children, st.integers(0, 3)).map(_power),
        st.tuples(children, st.sampled_from(["<<", ">>"]), st.integers(0, 5).map(str)).map(_binary),
    ),
    max_leaves=8,
)
TEXT: st.SearchStrategy[str] = st.text(alphabet="abc XYZ中🙂'\"\\\n", max_size=12).map(repr)
VALUES: st.SearchStrategy[str] = st.recursive(
    st.one_of(NUMBERS, TEXT, st.sampled_from(["None", "True", "False", "1.25", "-0.0"])),
    lambda children: st.one_of(
        st.lists(children, max_size=3).map(_list),
        st.lists(children, max_size=3).map(_tuple),
        st.lists(children, max_size=3).map(_mapping),
    ),
    max_leaves=7,
)
EXPRESSIONS: st.SearchStrategy[str] = st.one_of(
    NUMBERS,
    VALUES,
    st.tuples(
        VALUES, st.sampled_from(["==", "!=", "<", "<=", ">", ">=", "in", "not in"]), VALUES
    ).map(_binary),
    st.tuples(TEXT, st.just("+"), TEXT).map(_binary),
    st.tuples(TEXT, st.just("*"), st.integers(-2, 4).map(str)).map(_binary),
    st.tuples(
        st.sampled_from([repr("%s"), repr("%r"), repr("%a"), repr("%08d")]), st.just("%"), VALUES
    ).map(_binary),
    st.tuples(st.just("not"), VALUES).map(_unary),
)


@settings(max_examples=220, deadline=None)
@given(EXPRESSIONS)
def test_random_expressions_match_cpython(expression: str) -> None:
    asyncio.run(_assert_same(META + "return " + expression))


Action = tuple[str, int]


def _program(seed: int, actions: Sequence[Action], iterations: Sequence[int]) -> str:
    rows = [f"x = {seed}", "out = []"]
    for operation, number in actions:
        if operation == "add":
            rows.append(f"x += {number}")
        elif operation == "multiply":
            rows.append(f"x *= {number}")
        elif operation == "conditional":
            rows.extend([f"if x < {number}:", "    x = -x", "else:", f"    x = x + {number}"])
        elif operation == "recover":
            rows.extend(
                ["try:", f"    x = x // {number}", "except ZeroDivisionError:", "    x = 0"]
            )
        elif operation == "unpack":
            rows.extend([f"a, b = (x, {number})", "x = a - b"])
        else:
            rows.extend([f"items = [x, {number}]", "items[0] = items[1]", "x = items[0]"])
        rows.append("out = out + [x]")
    rows.extend(
        [
            f"for n in {tuple(iterations)!r}:",
            "    if n < 0:",
            "        continue",
            "    x += n",
            "    if x > 200:",
            "        break",
            "else:",
            "    out = out + [x]",
            "count = 0",
            "while count < 3:",
            "    count += 1",
            "    x -= 1",
            "else:",
            "    out = out + [count]",
            "return (x, out)",
        ]
    )
    return META + "\n".join(rows)


@settings(max_examples=140, deadline=None)
@given(
    seed=st.integers(-10, 10),
    actions=st.lists(
        st.tuples(
            st.sampled_from(["add", "multiply", "conditional", "recover", "unpack", "subscript"]),
            st.integers(-5, 5),
        ),
        max_size=6,
    ),
    iterations=st.lists(st.integers(-3, 6), max_size=5),
)
def test_random_short_statements_match_cpython(
    seed: int, actions: list[Action], iterations: list[int]
) -> None:
    asyncio.run(_assert_same(_program(seed, actions, iterations)))


@settings(max_examples=100, deadline=None)
@given(value=st.integers(-100000, 100000), width=st.integers(0, 24), precision=st.integers(0, 10))
def test_random_format_expressions_match_cpython(value: int, width: int, precision: int) -> None:
    source = (
        META
        + f'return (f"{{{value}:0{width}d}}", f"{{{value}:.{precision}f}}", '
        + f'"%*.*f" % ({width}, {precision}, {value}))'
    )
    asyncio.run(_assert_same(source))


@pytest.mark.parametrize(
    "body",
    [
        "return [1, 2] < [1, 3]",
        "return {'x': [1, 2]} == {'x': [1, 2]}",
        "return {'x': 1} | {'x': 2, 'y': 3}",
        "return (True & False, True | False, True ^ True)",
        "return ((1, 'x') in {(1, 'x'): 2}, 'bc' in 'abcd')",
        "return [n * n for n in [1, 2, 3, 4] if n % 2]",
        "return {n: n + 1 for n in (1, 2, 3)}",
        "x = 1\ntry:\n    x = 2 // 0\nexcept ZeroDivisionError:\n    x = 3\n"
        "else:\n    x += 4\nreturn x",
        "def twice(x):\n    return x * 2\nreturn twice(4)",
        "def outer(x):\n    def inner(y):\n        return x + y\n"
        "    return inner(3)\nreturn outer(4)",
        "a = [1, 2, 3]\na[1:2] = [4, 5]\ndel a[0]\nreturn a",
        "a = {'x': 1}\na['x'] += 2\ndel a['x']\nreturn a",
        "return 1 // 0",
        "return {'x': 1}['missing']",
        "return [1][4]",
        "return 1 + 'x'",
        "assert False, 'test'\nreturn 1",
    ],
)
async def test_regression_programs_match_cpython(body: str) -> None:
    await _assert_same(META + body)

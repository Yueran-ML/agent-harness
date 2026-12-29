"""Binding, closures and asynchronous values obey the language's call contract."""

from __future__ import annotations

import asyncio
from collections.abc import Callable
from typing import cast

import pytest

from clavilux.workflows.script.errors import ScriptError, ScriptLimit, Where
from clavilux.workflows.script.values import (
    BoundMethod,
    Builtin,
    Caller,
    Function,
    Limits,
    Pending,
    TaskValue,
    TypeValue,
)
from workflows.script.test_interpret_statements import FakeHost, interpreter

HERE = Where(3, 5)


@pytest.mark.parametrize(
    ("source", "expected"),
    [
        ("def f():\n    pass\nreturn f()", None),
        ("def f():\n    return\nreturn f()", None),
        (
            "def f(a, /, b=2, *rest, c=3, **kw):\n    return a, b, rest, c, kw\n"
            "return f(1, 4, 5, 6, c=7, a=8, other=9)",
            (1, 4, (5, 6), 7, {"a": 8, "other": 9}),
        ),
        (
            "def f(a=1, *, b=2):\n    return a, b\nreturn f(), f(b=4), f(a=3)",
            ((1, 2), (1, 4), (3, 2)),
        ),
        (
            "def f(*rest, **named):\n    return rest, named\nreturn f()",
            ((), dict[str, object]()),
        ),
        ("def f(a, *, required):\n    return a + required\nreturn f(*[2], **{'required': 3})", 5),
        ("return (lambda x=3: x)(), (lambda x: x)(4)", (3, 4)),
        (
            "def f(*items, **kw):\n    return items, kw\nreturn f(*[], *[1, 2], **{}, **{'a': 3})",
            ((1, 2), {"a": 3}),
        ),
        ("def f(a, /, **kw):\n    return a, kw\nreturn f(1, a=2)", (1, {"a": 2})),
    ],
)
async def test_parameter_binding(source: str, expected: object) -> None:
    assert await interpreter(source).run() == expected


@pytest.mark.parametrize(
    ("definition", "call"),
    [
        ("def f(a): pass", "f()"),
        ("def f(): pass", "f(1)"),
        ("def f(a): pass", "f(1, a=2)"),
        ("def f(a, /): pass", "f(a=1)"),
        ("def f(*, a): pass", "f()"),
        ("def f(): pass", "f(other=1)"),
        ("def f(**kw): pass", "f(a=1, **{'a': 2})"),
        ("def f(**kw): pass", "f(**{1: 2})"),
        ("def f(**kw): pass", "f(**[])"),
        ("def f(*args): pass", "f(*1)"),
        ("async def f(a): pass", "await f()"),
    ],
)
async def test_bad_arguments_fail_at_call_time(definition: str, call: str) -> None:
    run = interpreter(definition + "\nreturn " + call)
    with pytest.raises(ScriptError) as failure:
        await run.run()
    assert failure.value.kind == "TypeError"
    assert failure.value.where.line == 3
    assert run.counters.made == 0


async def test_defaults_are_evaluated_once_and_keep_their_mutable_value() -> None:
    run = interpreter(
        """
        count = []
        def default():
            count.append(1)
            return []
        def f(values=default(), *, extra=default()):
            values.append(2)
            extra.append(3)
            return len(values), len(extra)
        return f(), f(), count
        """
    )
    assert await run.run() == ((1, 1), (2, 2), [1, 1])


async def test_loop_functions_capture_only_loop_targets_by_value() -> None:
    run = interpreter(
        """
        calls = []
        other = 1
        for x in [2, 3]:
            def f():
                def nested():
                    return x, other
                return nested
            calls.append(f())
        other = 9
        return [f() for f in calls], [(lambda x=x: x)() for x in [4, 5]]
        """
    )
    assert await run.run() == ([(2, 9), (3, 9)], [4, 5])


async def test_loop_capture_works_for_lambdas_async_defs_and_nested_comprehensions() -> None:
    run = interpreter(
        """
        functions = [lambda: (x, y) for x in [1, 2] for y in [3, 4]]
        asyncs = []
        for x in [5, 6]:
            async def f():
                return x
            asyncs.append(f)
        return [f() for f in functions], [await f() for f in asyncs]
        """
    )
    assert await run.run() == ([(1, 3), (1, 4), (2, 3), (2, 4)], [5, 6])
    assert run.counters.made == run.counters.begun == 2


async def test_non_loop_closure_reads_the_latest_cell_value() -> None:
    run = interpreter(
        """
        def outer():
            value = 1
            read = lambda: value
            value = 7
            return read
        value = 100
        read = outer()
        return read()
        """
    )
    assert await run.run() == 7


@pytest.mark.parametrize(
    "source",
    [
        "x = 1\ndef f():\n    result = x\n    x = 2\n    return result\nreturn f()",
        "x = 1\ndef f():\n    x += 1\nreturn f()",
        "def f():\n    return x\nfor x in []:\n    pass\nreturn f()",
        "def outer():\n    def inner():\n        return x\n    value = inner()\n"
        "    x = 1\n    return value\nreturn outer()",
        "[x for x in [1]]\nreturn x",
    ],
)
async def test_missing_locals_or_globals_raise_script_name_error(source: str) -> None:
    with pytest.raises(ScriptError) as failure:
        await interpreter(source).run()
    assert failure.value.kind == "NameError"


async def test_pending_is_cold_binds_now_and_can_be_awaited_only_once() -> None:
    run = interpreter(
        """
        seen = []
        async def f(value=seen):
            value.append('ran')
            return value
        pending = f()
        cold = len(seen)
        result = await pending
        second = False
        try:
            await pending
        except TypeError:
            second = True
        unused = f()
        return cold, result, second
        """
    )
    assert await run.run() == (0, ["ran"], True)
    assert run.counters.made == 2
    assert run.counters.begun == 1


async def test_async_function_returned_pending_can_be_started_by_the_host() -> None:
    run = interpreter("async def f():\n    return 9\nreturn f")
    pending = await run.call(await run.run(), (), {}, HERE)
    assert isinstance(pending, Pending)
    assert pending.label == "f"
    assert not pending.started
    assert await pending.begin() == 9


async def test_task_results_are_reusable_and_join_is_delegated_to_host() -> None:
    task = TaskValue("child", {"answer": 42})
    host = FakeHost()
    run = interpreter("return await args, await args", values={"args": task}, host=host)
    result = await run.run()
    assert result == ({"answer": 42}, {"answer": 42})
    assert [entry[0] for entry in host.joins] == [task, task]
    assert all(entry[1].line == 2 for entry in host.joins)
    assert run.counters.made == run.counters.begun == 0


async def test_builtin_type_and_method_receive_only_the_declared_arguments() -> None:
    calls: list[tuple[tuple[object, ...], dict[str, object], Where]] = []

    async def native(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        calls.append((args, kwargs, where))
        return args

    run = interpreter("pass")
    receiver: list[object] = []
    assert await run.call(Builtin("f", native), (1,), {"x": 2}, HERE) == (1,)
    assert await run.call(TypeValue("str", str, native), [], {}, HERE) == ()
    result = await run.call(BoundMethod(receiver, "f", native), (3,), {}, HERE)
    assert result == (receiver, 3)
    assert calls == [((1,), {"x": 2}, HERE), ((), {}, HERE), ((receiver, 3), {}, HERE)]


async def test_native_result_allocation_is_not_charged_again_by_call() -> None:
    increments: list[int] = []
    run = interpreter("pass")

    async def native(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        caller.charge(64 + 4 * 100, where)
        increments.append(run.counters.allocated)
        return "x" * 100

    assert await run.call(Builtin("f", native), (), {}, HERE) == "x" * 100
    assert run.counters.allocated == increments[0]


async def test_pending_returned_by_native_counts_as_made_and_begun() -> None:
    async def begin() -> object:
        return 12

    async def native(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        caller.charge(64, where)
        return Pending("agent", begin, where)

    run = interpreter("return await agent('x')", values={"agent": Builtin("agent", native)})
    assert await run.run() == 12
    assert run.counters.made == run.counters.begun == 1


async def test_returning_the_same_pending_from_containers_does_not_count_a_new_call() -> None:
    run = interpreter(
        """
        async def f():
            return 9
        pending = f()
        a = [pending, pending]
        d = {'p': pending}
        first = a.pop()
        second = d.get('p')
        third = min([pending])
        result = await first
        repeated = 0
        for value in [second, third, a.pop()]:
            try:
                await value
            except TypeError:
                repeated += 1
        return result, repeated
        """
    )
    assert await run.run() == (9, 3)
    assert run.counters.made == run.counters.begun == 1


async def test_native_repeatedly_returning_one_cold_pending_registers_it_once() -> None:
    async def begin() -> object:
        pytest.fail("registering a pending must not run its body")

    value = Pending("native", begin, HERE)

    async def native(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        return value

    run = interpreter("pass")
    function = Builtin("native", native)
    assert await run.call(function, (), {}, HERE) is value
    assert await run.call(function, (), {}, HERE) is value
    assert run.counters.made == 1
    assert run.counters.begun == 0


async def test_native_return_size_still_gets_a_shallow_check() -> None:
    async def native(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        return "too long"

    run = interpreter("pass", limits=Limits(string=2))
    with pytest.raises(ScriptLimit) as failure:
        await run.call(Builtin("f", native), (), {}, HERE)
    assert failure.value.kind == "string"


@pytest.mark.parametrize("value", [None, 1, [], {}])
async def test_noncallable_values_are_rejected(value: object) -> None:
    run = interpreter("pass")
    with pytest.raises(ScriptError) as failure:
        await run.call(value, (), {}, HERE)
    assert failure.value.kind == "TypeError"
    assert failure.value.where == HERE


async def test_function_depth_is_restored_after_return_and_exception() -> None:
    run = interpreter(
        """
        def f(n):
            if n:
                return f(n - 1)
            return 7
        def bad():
            raise WorkflowError('failed')
        try:
            bad()
        except WorkflowError:
            pass
        return f(2), f(2)
        """,
        limits=Limits(depth=3),
    )
    assert await run.run() == (7, 7)


async def test_concurrent_script_tasks_have_independent_call_depth() -> None:
    run = interpreter(
        """
        async def f(n):
            if n:
                return await f(n - 1)
            return n
        return f(2), f(2)
        """,
        limits=Limits(depth=3, yield_every=1),
    )
    result = cast(tuple[Pending, Pending], await run.run())
    assert await asyncio.gather(result[0].begin(), result[1].begin()) == [0, 0]


async def test_a_new_task_does_not_inherit_its_creating_functions_depth() -> None:
    async def in_new_task(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        pending = args[0]
        assert isinstance(pending, Pending)

        async def started() -> object:
            return await pending.begin()

        return await asyncio.create_task(started())

    run = interpreter(
        """
        async def child():
            return 1
        def parent():
            return start(child())
        return parent()
        """,
        values={"start": Builtin("start", in_new_task)},
        limits=Limits(depth=1),
    )
    assert await run.run() == 1


async def test_long_variadic_arguments_use_bounded_copy() -> None:
    value = list(range(1025))
    run = interpreter("def f(*args):\n    return args\nreturn f(*args)", values={"args": value})
    assert await run.run() == tuple(value)


async def test_malformed_external_function_does_not_become_a_catchable_script_error() -> None:
    run = interpreter("def f(): pass\nreturn f")
    value = await run.run()
    assert isinstance(value, Function)
    malformed = Function(value.name, value.node, False, (), {}, object(), {}, value.where)
    with pytest.raises(RuntimeError, match="interpreter environment"):
        await run.call(malformed, (), {}, HERE)


@pytest.mark.parametrize("error", [RecursionError, MemoryError])
async def test_async_body_native_exhaustion_is_a_limit_even_when_started_by_host(
    error: Callable[[], Exception],
) -> None:
    async def native(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        raise error()

    run = interpreter(
        "async def f():\n    return len([])\nreturn f", values={"len": Builtin("len", native)}
    )
    result = await run.call(await run.run(), (), {}, HERE)
    assert isinstance(result, Pending)
    with pytest.raises(ScriptLimit):
        await result.begin()

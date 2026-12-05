"""Script errors, resource limits and cancellation keep their different meanings."""

from __future__ import annotations

import asyncio
from collections.abc import Callable
from dataclasses import replace
from typing import cast

import pytest

from columbina.workflows.script import interpret as interpret_module
from columbina.workflows.script.errors import (
    NOWHERE,
    ErrorKind,
    LimitKind,
    ScriptError,
    ScriptLimit,
    Where,
)
from columbina.workflows.script.interpret import Counters
from columbina.workflows.script.values import Builtin, Caller, Function, Limits, Pending, size_of
from workflows.script.test_interpret_statements import FakeHost, interpreter

HERE = Where(8, 2)


async def test_host_globals_reach_the_script_without_charging_replaced_slots_twice() -> None:
    run = interpreter("return args['item']")
    before = run.counters.allocated
    run.install_globals({})
    assert run.counters.allocated == before
    run.install_globals({"args": {"item": 3}})
    assert run.counters.allocated == before + 16
    run.install_globals({"args": {"item": 7}})
    assert run.counters.allocated == before + 16
    assert await run.run() == 7


async def test_a_global_slot_over_budget_is_refused_before_it_reaches_the_script() -> None:
    run = interpreter("return args")
    run.charge(run.limits.allocation - run.counters.allocated, NOWHERE)
    with pytest.raises(ScriptLimit) as failure:
        run.install_globals({"args": None})
    assert failure.value.kind == "allocation"
    assert "args" not in run.global_env.values


@pytest.mark.parametrize(
    ("source", "kind"),
    [
        ("return [1]['x']", "TypeError"),
        ("return [1][9]", "IndexError"),
        ("return [1][10**100]", "IndexError"),
        ("return (1)[0]", "TypeError"),
        ("return {}['missing']", "KeyError"),
        ("return [1][::0]", "ValueError"),
        ("return [1][1.5:]", "TypeError"),
        ("a = [1]\na['x'] = 2", "TypeError"),
        ("a = [1]\na[9] = 2", "IndexError"),
        ("a = [1]\na[10**100] = 2", "IndexError"),
        ("a = (1,)\na[0] = 2", "TypeError"),
        ("a = [1, 2]\na[::2] = []", "ValueError"),
        ("a = [1, 2]\na[::0] = []", "ValueError"),
        ("a = [1]\na[:] = 2", "TypeError"),
        ("a = [1]\ndel a['x']", "TypeError"),
        ("a = [1]\ndel a[9]", "IndexError"),
        ("a = [1]\ndel a[10**100]", "IndexError"),
        ("a = (1,)\ndel a[0]", "TypeError"),
        ("a = [1]\ndel a[::0]", "ValueError"),
        ("a = {}\ndel a[0]", "KeyError"),
        ("a, b = [1]", "ValueError"),
        ("a, b = [1, 2, 3]", "ValueError"),
        ("a, *b, c = [1]", "ValueError"),
        ("a, b = 1", "TypeError"),
        ("return [*1]", "TypeError"),
        ("return {**[]}", "TypeError"),
        ("return {[]: 1}", "TypeError"),
        ("for x in 1:\n    pass", "TypeError"),
        ("return [x for x in 1]", "TypeError"),
        ("return await 1", "TypeError"),
        ("return (1)()", "TypeError"),
        ("assert False", "AssertionError"),
        ("assert False, [1, 2]", "AssertionError"),
        ("raise WorkflowError({'reason': 3})", "WorkflowError"),
    ],
)
async def test_errors_from_language_operations_have_kind_and_location(
    source: str, kind: ErrorKind
) -> None:
    with pytest.raises(ScriptError) as failure:
        await interpreter(source).run()
    assert failure.value.kind == kind
    assert failure.value.where.line >= 2
    assert failure.value.where.column >= 1


async def test_dictionary_size_change_during_iteration_is_a_value_error() -> None:
    run = interpreter("d = {'a': 1, 'b': 2}\nfor key in d:\n    del d[key]")
    with pytest.raises(ScriptError) as failure:
        await run.run()
    assert failure.value.kind == "ValueError"
    assert failure.value.where == Where(3, 1)


async def test_try_else_handler_order_and_reraise_keep_the_original_error() -> None:
    run = interpreter(
        """
        seen = []
        try:
            seen.append('try')
        except Exception:
            seen.append('wrong')
        else:
            seen.append('else')
        try:
            try:
                raise WorkflowError('original')
            except KeyError:
                seen.append('wrong')
            except (TypeError, WorkflowError):
                seen.append('handled')
                raise
            else:
                seen.append('wrong')
        except Exception:
            seen.append('outer')
        return seen
        """
    )
    assert await run.run() == ["try", "else", "handled", "outer"]


async def test_unmatched_except_reraises_and_else_errors_do_not_enter_handlers() -> None:
    with pytest.raises(ScriptError, match="original") as failure:
        await interpreter(
            "try:\n    raise WorkflowError('original')\nexcept KeyError:\n    pass"
        ).run()
    assert failure.value.where == Where(3, 5)
    with pytest.raises(ScriptError, match="else"):
        await interpreter(
            "try:\n    pass\nexcept Exception:\n    return 1\n"
            "else:\n    raise WorkflowError('else')"
        ).run()


async def test_nested_handlers_restore_the_outer_error_for_a_bare_raise() -> None:
    source = """
    try:
        raise WorkflowError('outer')
    except WorkflowError:
        try:
            assert False, 'inner'
        except AssertionError:
            pass
        raise
    """
    with pytest.raises(ScriptError, match="outer") as failure:
        await interpreter(source).run()
    assert failure.value.kind == "WorkflowError"
    assert failure.value.where == Where(3, 5)


@pytest.mark.parametrize(
    ("factory", "kind"),
    [
        (KeyError, "KeyError"),
        (IndexError, "IndexError"),
        (TypeError, "TypeError"),
        (ZeroDivisionError, "ZeroDivisionError"),
        (OverflowError, "OverflowError"),
        (AttributeError, "AttributeError"),
        (NameError, "NameError"),
        (AssertionError, "AssertionError"),
        (ValueError, "ValueError"),
    ],
)
async def test_registered_native_value_errors_are_located(
    factory: Callable[[str], Exception],
    kind: ErrorKind,
) -> None:
    async def native(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        raise factory("value problem")

    run = interpreter("pass")
    with pytest.raises(ScriptError) as failure:
        await run.call(Builtin("native", native), (), {}, HERE)
    assert failure.value.kind == kind
    assert failure.value.where == HERE
    assert "value problem" in failure.value.message


@pytest.mark.parametrize("kind", ["BudgetExceeded", "WorkflowError", "KeyError", "ValueError"])
async def test_script_error_kind_handlers_work_without_exposing_exception_objects(
    kind: ErrorKind,
) -> None:
    async def native(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        raise ScriptError(kind, "failure")

    run = interpreter(
        f"try:\n    return len([])\nexcept {kind}:\n    return 'caught'",
        values={"len": Builtin("len", native)},
    )
    assert await run.run() == "caught"


@pytest.mark.parametrize("located", [False, True])
async def test_native_script_error_location_is_added_once(located: bool) -> None:
    original = Where(7, 9) if located else NOWHERE

    async def native(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        raise ScriptError("ValueError", "bad", original)

    run = interpreter("return len([])", values={"len": Builtin("len", native)})
    with pytest.raises(ScriptError) as failure:
        await run.run()
    assert failure.value.where == (original if located else Where(2, 8))


async def test_nested_workflow_error_prefix_keeps_kind_message_and_location() -> None:
    with pytest.raises(ScriptError) as failure:
        await interpreter("raise WorkflowError('bad')", nested="child").run()
    assert failure.value.kind == "WorkflowError"
    assert failure.value.message == "bad"
    assert str(failure.value) == "in workflow child, line 2, column 1: WorkflowError: bad"


@pytest.mark.parametrize(
    "problem",
    [
        asyncio.CancelledError(),
        ScriptLimit("steps", "stop", HERE),
        SystemExit(3),
        RuntimeError("program fault"),
    ],
)
async def test_try_except_does_not_swallow_cancellation_limits_or_program_faults(
    problem: BaseException,
) -> None:
    async def native(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        raise problem

    run = interpreter(
        "try:\n    return len([])\nexcept Exception:\n    return 'wrong'",
        values={"len": Builtin("len", native)},
    )
    with pytest.raises(type(problem)) as failure:
        await run.run()
    assert failure.value is problem


@pytest.mark.parametrize("problem", [RecursionError(), MemoryError()])
async def test_native_exhaustion_is_a_noncatchable_limit(problem: Exception) -> None:
    async def native(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        raise problem

    run = interpreter(
        "try:\n    return len([])\nexcept Exception:\n    return 'wrong'",
        values={"len": Builtin("len", native)},
    )
    with pytest.raises(ScriptLimit) as failure:
        await run.run()
    assert failure.value.kind == ("depth" if isinstance(problem, RecursionError) else "allocation")


@pytest.mark.parametrize("problem", [RecursionError(), MemoryError()])
async def test_host_exhaustion_at_a_statement_tick_is_translated_by_run(problem: Exception) -> None:
    def fail() -> None:
        raise problem

    host = FakeHost()
    host.on_tick = fail
    run = interpreter("pass", host=host, limits=Limits(yield_every=1))
    with pytest.raises(ScriptLimit) as failure:
        await run.run()
    assert failure.value.kind == ("depth" if isinstance(problem, RecursionError) else "allocation")
    assert failure.value.where == NOWHERE


async def test_ticks_follow_shared_work_counter_boundaries() -> None:
    host = FakeHost()
    counters = Counters()
    run = interpreter("pass", host=host, counters=counters, limits=Limits(yield_every=3))
    other = interpreter("pass", host=host, counters=counters, limits=Limits(yield_every=3))
    await run.work(0, HERE)
    await run.work(2, HERE)
    assert host.ticks == 0
    await other.work(5, HERE)
    assert counters.steps == 7
    assert host.ticks == 2
    assert run.counters is other.counters
    assert run.limits.yield_every == 3


async def test_every_expression_and_statement_consumes_work() -> None:
    run = interpreter("return 1")
    await run.run()
    # Compare to the same META and a pass, so dictionary-key accounting is shared.
    baseline = interpreter("pass")
    await baseline.run()
    assert run.counters.steps == baseline.counters.steps + 1


async def test_work_rechecks_the_shared_counter_after_each_yield() -> None:
    counters = Counters()
    host = FakeHost()
    run = interpreter("pass", counters=counters, host=host, limits=Limits(steps=5, yield_every=2))
    changed = False

    def another_task() -> None:
        nonlocal changed
        if not changed:
            changed = True
            counters.steps += 2

    host.on_tick = another_task
    with pytest.raises(ScriptLimit) as failure:
        await run.work(4, HERE)
    assert failure.value.kind == "steps"
    assert counters.steps <= 5


async def test_work_and_allocation_reject_invalid_requests_without_changing_counters() -> None:
    run = interpreter("pass")
    allocated = run.counters.allocated
    with pytest.raises(ValueError, match="negative"):
        run.charge(-1, HERE)
    with pytest.raises(ValueError, match="negative"):
        await run.work(-1, HERE)
    run.charge(0, HERE)
    assert run.counters.allocated == allocated
    assert run.counters.steps == 0


@pytest.mark.parametrize(
    "field", ["steps", "yield_every", "depth", "string", "items", "digits", "allocation"]
)
@pytest.mark.parametrize("bad", [-1, True, 1.5])
def test_limits_require_nonnegative_integers(field: str, bad: object) -> None:
    limits = replace(Limits(), **{field: cast(int, bad)})
    with pytest.raises(ValueError, match=field):
        interpreter("pass", limits=limits)


def test_yield_interval_cannot_be_zero() -> None:
    with pytest.raises(ValueError, match="yield_every"):
        interpreter("pass", limits=Limits(yield_every=0))


@pytest.mark.parametrize(
    ("value", "limits", "kind"),
    [
        ("abcd", Limits(string=3), "string"),
        ([1, 2], Limits(items=1), "items"),
        ((1, 2), Limits(items=1), "items"),
        ({1: 1, 2: 2}, Limits(items=1), "items"),
        (1000, Limits(digits=3), "digits"),
        (-1000, Limits(digits=3), "digits"),
        (0, Limits(digits=0), "digits"),
    ],
)
def test_checked_enforces_only_immediate_value_bounds(
    value: object, limits: Limits, kind: LimitKind
) -> None:
    run = interpreter("pass", limits=limits)
    with pytest.raises(ScriptLimit) as failure:
        run.checked(value, HERE)
    assert failure.value.kind == kind


@pytest.mark.parametrize("value", [0, 1, 999, -999, True, None, 2.5, "abc", [1], (1,), {1: 1}])
def test_values_at_the_boundary_are_allowed(value: object) -> None:
    run = interpreter("pass", limits=Limits(string=3, items=1, digits=3))
    assert run.checked(value, HERE) is value


def test_checked_does_not_walk_a_shared_cycle_or_dag() -> None:
    cycle: list[object] = []
    cycle.append(cycle)
    run = interpreter("pass", limits=Limits(items=1))
    assert run.checked(cycle, HERE) is cycle


async def test_each_cumulative_limit_stops_at_its_cap() -> None:
    run = interpreter("pass", limits=Limits(steps=3))
    await run.work(3, HERE)
    with pytest.raises(ScriptLimit) as work_failure:
        await run.work(1, HERE)
    assert work_failure.value.kind == "steps"
    assert run.counters.steps == 3
    counters = Counters()
    allocation = interpreter("pass", counters=counters)
    remaining = allocation.limits.allocation - counters.allocated
    allocation.charge(remaining, HERE)
    with pytest.raises(ScriptLimit) as allocation_failure:
        allocation.charge(1, HERE)
    assert allocation_failure.value.kind == "allocation"
    assert counters.allocated == allocation.limits.allocation


def test_initial_environment_respects_allocation_limit() -> None:
    with pytest.raises(ScriptLimit) as failure:
        interpreter("pass", limits=Limits(allocation=0))
    assert failure.value.kind == "allocation"


async def test_default_depth_limit_is_32_and_cannot_be_caught() -> None:
    run = interpreter(
        "def f(n):\n    return f(n + 1)\ntry:\n    return f(0)\n"
        "except Exception:\n    return 'wrong'"
    )
    with pytest.raises(ScriptLimit) as failure:
        await run.run()
    assert failure.value.kind == "depth"


@pytest.mark.parametrize(
    ("source", "limits", "kind"),
    [
        ("while True:\n    pass", Limits(steps=100), "steps"),
        ("return [1, 2, 3]", Limits(items=2), "items"),
        ("return args[:]", Limits(string=40), "string"),
        ("return f'{args}'", Limits(string=40), "string"),
        ("a = [1, 2]\na[:] = [3, 4, 5]", Limits(items=2), "items"),
        ("a = [1, 2]\na[1:1] = [3]", Limits(items=2), "items"),
        ("return 1000", Limits(digits=3), "digits"),
        ("return 10**20", Limits(digits=3), "digits"),
        ("return 1 << 1000", Limits(digits=3), "digits"),
        ("return f'{1:1000}'", Limits(string=40), "string"),
        ("return '%1000s' % 1", Limits(string=40), "string"),
    ],
)
async def test_growth_checks_precede_allocation(
    source: str, limits: Limits, kind: LimitKind
) -> None:
    run = interpreter(source, limits=limits, values={"args": "a" * 41})
    with pytest.raises(ScriptLimit) as failure:
        await run.run()
    assert failure.value.kind == kind


async def test_fstring_combined_length_is_limited_when_each_field_fits() -> None:
    run = interpreter("return f'{args}{args}'", values={"args": "a" * 30}, limits=Limits(string=40))
    with pytest.raises(ScriptLimit) as failure:
        await run.run()
    assert failure.value.kind == "string"
    assert failure.value.where == Where(2, 8)


@pytest.mark.parametrize(
    "operation",
    ["d = {key: 1}", "d = {key: x for x in [1]}", "d[key] = 1", "value = d[key]", "del d[key]"],
)
async def test_every_dictionary_key_path_limits_dag_expansion_before_native_hash(
    operation: str,
) -> None:
    run = interpreter("key = (1,)\nfor x in range(20):\n    key = (key, key)\nd = {}\n" + operation)
    with pytest.raises(ScriptLimit):
        await run.run()


@pytest.mark.parametrize("operation", ["return {**args}", "def f(**kw): pass\nreturn f(**args)"])
async def test_dictionary_expansion_checks_oversized_string_keys(operation: str) -> None:
    run = interpreter(operation, values={"args": {"x" * 4097: 1}})
    with pytest.raises(ScriptLimit):
        await run.run()


async def test_cancellation_during_preflight_does_not_modify_a_shared_list() -> None:
    values: list[object] = [1, 2, 3]
    host = FakeHost()

    def cancel() -> None:
        raise asyncio.CancelledError

    run = interpreter("pass", host=host, limits=Limits(yield_every=1))
    host.on_tick = cancel
    with pytest.raises(asyncio.CancelledError):
        await run._changed_slice(values, slice(None), [9], HERE)  # pyright: ignore[reportPrivateUsage]
    assert values == [1, 2, 3]


async def test_foreign_host_value_cannot_supply_a_python_truth_hook() -> None:
    class Foreign:
        def __bool__(self) -> bool:
            pytest.fail("a foreign truth hook was invoked")

    with pytest.raises(ScriptError) as failure:
        await interpreter("return 1 if args else 2", values={"args": Foreign()}).run()
    assert failure.value.kind == "TypeError"


async def test_cancelling_pending_marks_it_started_and_second_wait_is_rejected() -> None:
    async def begin() -> object:
        raise asyncio.CancelledError

    pending = Pending("cancelled", begin, HERE)
    run = interpreter("return await args", values={"args": pending})
    with pytest.raises(asyncio.CancelledError):
        await run.run()
    assert pending.started
    assert run.counters.begun == 1
    again = interpreter("return await args", values={"args": pending})
    with pytest.raises(ScriptError, match="awaited already"):
        await again.run()


@pytest.mark.parametrize("place", ["_do", "_value"])
@pytest.mark.parametrize("problem", [RecursionError(), MemoryError()])
async def test_exhaustion_inside_a_visitor_keeps_its_statement_or_expression_location(
    place: str,
    problem: Exception,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Inject native exhaustion instead of exhausting the test process's stack or RAM.
    async def fail(*args: object) -> object:
        raise problem

    run = interpreter("return 1")
    monkeypatch.setattr(run, place, fail)
    with pytest.raises(ScriptLimit) as failure:
        await run.run()
    assert failure.value.kind == ("depth" if isinstance(problem, RecursionError) else "allocation")
    assert failure.value.where.line == 1
    assert failure.value.where.column > 0


@pytest.mark.parametrize("problem", [RecursionError(), MemoryError()])
async def test_exhaustion_before_function_statement_dispatch_still_becomes_a_limit(
    problem: Exception,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    async def fail(*args: object) -> object:
        raise problem

    run = interpreter("def f(): pass\nreturn f")
    function = await run.run()
    assert isinstance(function, Function)
    monkeypatch.setattr(run, "_block", fail)
    with pytest.raises(ScriptLimit) as failure:
        await run.call(function, (), {}, HERE)
    assert failure.value.kind == ("depth" if isinstance(problem, RecursionError) else "allocation")
    assert failure.value.where == HERE


async def test_keyword_lookup_propagates_errors_other_than_a_missing_key(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    async def fail(*args: object) -> object:
        raise ScriptError("ValueError", "dictionary lookup failed", HERE)

    async def native(
        caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        pytest.fail("the callable must not run after keyword lookup fails")

    monkeypatch.setattr(interpret_module, "mapping_get", fail)
    run = interpreter("pass")
    with pytest.raises(ScriptError, match="dictionary lookup failed") as failure:
        await run.call(Builtin("native", native), (), {"key": 1}, HERE)
    assert failure.value.kind == "ValueError"


async def test_failed_slice_growth_preserves_the_original_alias() -> None:
    value: list[object] = [1, 2]
    run = interpreter("args[1:1] = [3]", values={"args": value}, limits=Limits(items=2))
    with pytest.raises(ScriptLimit):
        await run.run()
    assert value == [1, 2]


@pytest.mark.parametrize(
    ("source", "characters"),
    [
        ("for character in args:\n    pass\nreturn None", 2),
        ("for character in args:\n    break\nreturn None", 1),
        ("first, second = args\nreturn first, second", 2),
        ("first, *rest = args\nreturn first, rest", 2),
        ("return [*args]", 2),
        ("return (*args,)", 2),
        ("def echo(*items):\n    return items\nreturn echo(*args)", 2),
        ("return [character for character in args]", 2),
        ("return (character for character in args)", 2),
        ("return {character: None for character in args}", 2),
        ("return [character for _ in (None, None) for character in args]", 4),
        ("items = []\nitems[:] = args\nreturn items", 2),
    ],
)
@pytest.mark.parametrize("container", [list, tuple, dict.fromkeys])
async def test_string_iteration_charges_created_characters_once_on_every_path(
    source: str, characters: int, container: Callable[[str], object]
) -> None:
    text = "汉字"
    borrowed = interpreter(source, values={"args": container(text)})
    created = interpreter(source, values={"args": text})
    assert await created.run() == await borrowed.run()
    # The source values are supplied by the host in both runs. Only the string
    # iterator creates characters; container iterators reuse their existing values.
    exact = borrowed.counters.allocated + characters * size_of("汉")
    assert created.counters.allocated == exact

    boundary = interpreter(source, values={"args": text}, limits=Limits(allocation=exact))
    await boundary.run()
    assert boundary.counters.allocated == exact
    limited = interpreter(source, values={"args": text}, limits=Limits(allocation=exact - 1))
    with pytest.raises(ScriptLimit) as failure:
        await limited.run()
    assert failure.value.kind == "allocation"


@pytest.mark.parametrize(
    "source",
    [
        "for character in args:\n    pass\nreturn None",
        "[] = args\nreturn None",
        "return [*args]",
        "return (*args,)",
        "def echo(*items):\n    return items\nreturn echo(*args)",
        "return [character for character in args]",
        "return (character for character in args)",
        "return {character: None for character in args}",
        "return [character for _ in (None, None) for character in args]",
        "items = []\nitems[:] = args\nreturn items",
    ],
)
async def test_exhausted_string_iterators_do_not_charge_a_character(source: str) -> None:
    created = interpreter(source, values={"args": ""})
    borrowed = interpreter(source, values={"args": []})
    assert await created.run() == await borrowed.run()
    assert created.counters.allocated == borrowed.counters.allocated


async def test_character_allocation_failure_precedes_slice_mutation() -> None:
    text = "汉字"
    source = "args[0][:] = args[1]"
    reference_target: list[object] = []
    reference = interpreter(source, values={"args": [reference_target, list(text)]})
    await reference.run()
    target: list[object] = []
    limited = interpreter(
        source,
        values={"args": [target, text]},
        limits=Limits(allocation=reference.counters.allocated + size_of("汉") - 1),
    )
    with pytest.raises(ScriptLimit) as failure:
        await limited.run()
    assert failure.value.kind == "allocation"
    assert target == []

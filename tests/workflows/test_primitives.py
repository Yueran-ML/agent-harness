"""Workflow primitives run through the real interpreter and deterministic scheduler."""

from __future__ import annotations

import asyncio
from collections.abc import Callable, Mapping
from dataclasses import replace
from pathlib import Path
from textwrap import dedent
from typing import Literal, cast

import pytest
from pydantic import JsonValue

from columbina.kernel import Context
from columbina.workflows.journal import Replay, StartedLine, read_journal
from columbina.workflows.keys import CallContent, Keys
from columbina.workflows.pool import AgentPool
from columbina.workflows.primitives import AgentCall, ScriptHost, globals_for
from columbina.workflows.records import WorktreeLine
from columbina.workflows.scheduler import Scheduler, ScriptTask
from columbina.workflows.script import (
    Problem,
    Script,
    ScriptError,
    ScriptInvalid,
    ScriptLimit,
    Where,
)
from columbina.workflows.script.interpret import Counters, Interpreter
from columbina.workflows.script.values import Limits, TaskValue
from columbina.workflows.types import (
    AgentOrder,
    AgentResult,
    RunContext,
    RunLimits,
    RunSource,
    WorktreeNote,
)
from support.workflows import FakeClock, FakeContext, FakeRunner, journal_of, result, script
from workflows.test_pool import GUARD_SECONDS
from workflows.test_scheduler import parent
from workflows.test_skill import example


class Answers(FakeRunner):
    def __init__(
        self, answers: Mapping[str | int, AgentResult] | None = None, *, auto: bool = True
    ) -> None:
        super().__init__(answers)
        self.auto = auto
        self.answer: Callable[[AgentOrder], AgentResult] | None = None

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        if self.answer is not None:
            self.answers[order.index] = self.answer(order)
        if self.auto:
            self.release(order.key)
        return await super().run(ctx, order)


class Runtime(FakeContext):
    """Typed Run boundary: production interpreter, scheduler, journal and pool are real.

    The concrete Run owns authority and live budget decisions in W2-01b. Rejections
    here are supplied by each test to verify their timing and propagation only.
    """

    def __init__(
        self,
        scope: Context,
        path: Path,
        *,
        runner: Answers | None = None,
        replay: Replay | None = None,
        limits: Limits | None = None,
    ) -> None:
        super().__init__(
            scope,
            parent(path),
            RunLimits(16, 1000, 4096, 300, 3600, 43200, limits or Limits()),
            path,
        )
        self.source = RunSource("inline", None, None, True)
        self.counters = Counters()
        self.budget_total: int | None = None
        self.spent0 = 0
        self.journal = journal_of()
        self.scheduler = Scheduler(self.journal, replay, clock=FakeClock())
        self.runner = runner or Answers()
        self.requests: list[AgentCall] = []
        self.keys = Keys()
        self.phases: list[str] = []
        self.nested: dict[str, tuple[Script, RunSource] | Exception] = {}
        self.resolved: list[tuple[str | None, str | None]] = []
        self.reject: Callable[[AgentCall], ScriptError | None] = lambda _request: None
        self.failures: list[BaseException] = []
        self.late: list[tuple[str, AgentResult]] = []
        self.host = ScriptHost(self)
        self.abandoned: tuple[ScriptTask, ...] = ()
        self.pool = AgentPool(
            self,
            self.runner,
            asyncio.Semaphore(32),
            self.scheduler.arrived,
            changed=lambda: None,
            fatal=self.failures.append,
            late=lambda key, answer: self.late.append((key, answer)),
        )

    @property
    def delivered_output(self) -> int:
        return self.scheduler.delivered_output

    def phase(self, title: str) -> None:
        self.phases.append(title)

    def started(
        self, key: str, session_id: str, cwd: Path, worktree: WorktreeNote | None, model: str
    ) -> None:
        super().started(key, session_id, cwd, worktree, model)
        self.scheduler.started(
            StartedLine(
                key=key,
                session_id=session_id,
                cwd=str(cwd),
                worktree=None if worktree is None else WorktreeLine.of(worktree),
                model=model,
                at=0,
            )
        )

    async def call(self, request: AgentCall, where: Where) -> AgentResult:
        rejected = self.reject(request)
        if rejected is not None:
            raise rejected.located(where)
        index = len(self.requests)
        self.requests.append(request)
        content = CallContent(
            request.prompt,
            None if request.schema is None else dict(request.schema),
            request.model,
            request.effort,
            request.agent_type,
            request.isolation,
            request.read,
            request.cwd,
        )
        key = self.keys.key(content)
        decision = self.scheduler.decide(key)
        self.scheduler.issue(
            key, index=index, label=request.label, phase=request.phase, decision=decision
        )
        if decision.cached is None:
            self.pool.submit(
                AgentOrder(
                    self.run_id,
                    key,
                    index,
                    request.prompt,
                    request.label,
                    request.phase,
                    request.schema,
                    request.model,
                    request.effort,
                    request.agent_type,
                    request.isolation,
                    request.read,
                    request.cwd,
                    request.may_choose_model,
                    decision.resumption,
                )
            )
        return await self.scheduler.result(key)

    async def worktree(self, name: str, base: str | None, where: Where) -> JsonValue:
        # The real run makes worktrees (tests/workflows/test_worktree_primitives.py).
        raise ScriptError("WorkflowError", f"this fake makes no worktree {name}", where)

    async def merge(self, worktree: str, into: str | None, where: Where) -> JsonValue:
        raise ScriptError("WorkflowError", f"this fake merges no worktree {worktree}", where)

    async def resolve(self, name: str | None, path: str | None) -> tuple[Script, RunSource]:
        self.resolved.append((name, path))
        found = self.nested.get(name if name is not None else cast(str, path))
        if isinstance(found, Exception):
            raise found
        if found is None:
            raise ScriptError("WorkflowError", f"unknown workflow {name or path}")
        return found

    async def execute(
        self, source: str, args: JsonValue = None, *, extra: Mapping[str, object] | None = None
    ) -> object:
        async def main() -> object:
            checked = script(dedent(source).lstrip("\n"))
            interpreter = Interpreter(
                checked, {}, self.host, limits=self.limits.script, counters=self.counters
            )
            globals = await globals_for(self, interpreter, args, host=self.host)
            if extra is not None:
                globals.update(extra)
            interpreter.install_globals(globals)
            return await interpreter.run()

        try:
            async with asyncio.timeout(GUARD_SECONDS):
                return await self.scheduler.run(main())
        finally:
            self.abandoned = self.host.unfinished()
            tasks = self.scheduler.unfinished()
            self.scheduler.cancel()
            await self.pool.stop()
            await asyncio.gather(
                *(task.future for task in tasks if task.future is not None), return_exceptions=True
            )


@pytest.mark.parametrize(
    ("source", "kind", "message"),
    [
        ("agent()", "TypeError", "required"),
        ("agent(1)", "TypeError", "prompt"),
        ("agent('')", "WorkflowError", "not blank"),
        ("agent(' \\t')", "WorkflowError", "not blank"),
        ("agent('x' * 200001)", "WorkflowError", "200000"),
        ("agent('x', 'label')", "TypeError", "positional"),
        ("agent('x', prompt='y')", "TypeError", "multiple values"),
        ("agent('x', unknown=1)", "TypeError", "unexpected"),
        ("agent('x', label=1)", "TypeError", "label"),
        ("agent('x', phase=1)", "TypeError", "phase"),
        ("agent('x', phase='')", "WorkflowError", "1 to 80"),
        ("agent('x', phase='p' * 81)", "WorkflowError", "1 to 80"),
        ("agent('x', model=1)", "TypeError", "model"),
        ("agent('x', model='')", "WorkflowError", "1 to 100"),
        ("agent('x', model='m' * 101)", "WorkflowError", "1 to 100"),
        ("agent('x', model='a b')", "WorkflowError", "without blanks"),
        ("agent('x', model='/b')", "WorkflowError", "named service/model, with both parts"),
        ("agent('x', model='a/')", "WorkflowError", "a model of fake needs no service"),
        ("agent('x', effort=1)", "WorkflowError", "off low medium high xhigh max"),
        ("agent('x', effort='tiny')", "WorkflowError", "off low medium high xhigh max"),
        ("agent('x', isolation='folder')", "WorkflowError", "isolation"),
        ("agent('x', agent_type=1)", "TypeError", "agent_type"),
        ("agent('x', read='file')", "TypeError", "list or tuple"),
        ("agent('x', read=[1])", "TypeError", "read path"),
        ("agent('x', read=['x'] * 101)", "WorkflowError", "100 paths"),
        ("agent('x', cwd='.')", "WorkflowError", "cwd="),
        ("parallel(1)", "TypeError", "list or tuple"),
        ("parallel([] , extra=True)", "TypeError", "unexpected"),
        ("pipeline()", "TypeError", "items"),
        ("pipeline([], stage=str)", "TypeError", "positional"),
        ("pipeline([])", "WorkflowError", "at least one stage"),
        ("pipeline(1, str)", "TypeError", "list or tuple"),
        ("pipeline([], 1)", "TypeError", "callable"),
        ("start(1)", "TypeError", "pending"),
        ("phase(1)", "TypeError", "phase"),
        ("phase('')", "WorkflowError", "1 to 80"),
        ("phase('x' * 81)", "WorkflowError", "1 to 80"),
        ("print('x', sep=1)", "TypeError", "str"),
        ("print('x', end='!')", "TypeError", "unexpected"),
        ("workflow()", "WorkflowError", "either a name or a path"),
        ("workflow('a', path='b')", "WorkflowError", "not both"),
        ("workflow(1)", "WorkflowError", "name"),
        ("workflow('')", "WorkflowError", "name"),
        ("workflow(' ')", "WorkflowError", "name"),
        ("workflow(path=1)", "WorkflowError", "path"),
        ("workflow(path='')", "WorkflowError", "path"),
        ("workflow(path=' ')", "WorkflowError", "path"),
    ],
)
async def test_bad_primitive_arguments_fail_at_the_call_without_issuing_an_agent(
    ctx: Context, tmp_path: Path, source: str, kind: str, message: str
) -> None:
    runtime = Runtime(ctx, tmp_path)
    # Assigned, never awaited: a bare agent(...) statement is refused when the script is
    # checked (§4), and these arguments fail at the call itself.
    with pytest.raises(ScriptError, match=message) as caught:
        await runtime.execute(f"pending = {source}")
    assert caught.value.kind == kind
    assert caught.value.where.line == 2
    assert runtime.requests == []
    assert runtime.resolved == []


@pytest.mark.parametrize("name", ["parallel", "pipeline"])
async def test_item_limits_are_checked_before_any_work_is_started(
    ctx: Context, tmp_path: Path, name: str
) -> None:
    runtime = Runtime(ctx, tmp_path)
    runtime.limits = replace(runtime.limits, items=2)
    tail = ", str" if name == "pipeline" else ""
    with pytest.raises(ScriptError, match="takes at most 2 items") as caught:
        await runtime.execute(f"pending = {name}([1, 2, 3]{tail})")
    assert caught.value.kind == "WorkflowError"
    assert runtime.logs == [
        f"{name} takes at most 2 items: split the work, and log what is left out"
    ]
    assert runtime.requests == []


@pytest.mark.parametrize("name", ["parallel", "pipeline"])
async def test_the_exact_item_limit_is_allowed(ctx: Context, tmp_path: Path, name: str) -> None:
    runtime = Runtime(ctx, tmp_path)
    runtime.limits = replace(runtime.limits, items=2)
    tail = ", lambda x: x" if name == "pipeline" else ""
    assert await runtime.execute(f"return await {name}([1, 2]{tail})") == [1, 2]
    assert runtime.logs == []


async def test_agent_option_limits_include_their_exact_boundaries(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    await runtime.execute("""
        await agent('x' * 200000, label='L' * 80, phase='P' * 80,
                    model='m' * 100, read=['path'] * 100)
    """)
    request = runtime.requests[0]
    assert len(request.prompt) == 200_000
    assert request.label == "L" * 80
    assert request.phase == "P" * 80
    assert request.model == "m" * 100
    assert request.read == ("path",) * 100


@pytest.mark.parametrize("effort", [None, "off", "low", "medium", "high", "xhigh", "max"])
async def test_agent_options_are_snapshotted_and_passed_to_the_run_on_first_await(
    ctx: Context, tmp_path: Path, effort: str | None
) -> None:
    runtime = Runtime(ctx, tmp_path)
    answer = await runtime.execute(f"""
        phase('First')
        paths = ['one']
        shape = {{'type': 'object', 'properties': {{'x': {{'type': 'string'}}}}}}
        pending = agent('work', label='label', phase='Explicit', model='model', effort={effort!r},
                        isolation='worktree', agent_type='reader', read=paths, schema=shape)
        paths.append('two')
        shape['properties']['x']['type'] = 'integer'
        return await pending
    """)
    assert answer == "work"
    assert len(runtime.requests) == 1
    request = runtime.requests[0]
    assert request.prompt == "work"
    assert request.label == "label"
    assert request.phase == "Explicit"
    assert request.model == "model"
    assert request.effort == effort
    assert request.isolation == "worktree"
    assert request.agent_type == "reader"
    assert request.read == ("one",)
    assert request.schema == {"type": "object", "properties": {"x": {"type": "string"}}}
    assert request.cwd is None
    assert request.may_choose_model


@pytest.mark.parametrize(
    ("prompt", "label", "expected"),
    [
        ("first\nsecond", None, "first"),
        ("a" * 61, None, "a" * 59 + "…"),
        ("x", "b" * 81, "b" * 79 + "…"),
        ("x", "", ""),
        ("x", "label", "label"),
    ],
)
async def test_labels_use_the_first_line_and_preserve_their_documented_limits(
    ctx: Context, tmp_path: Path, prompt: str, label: str | None, expected: str
) -> None:
    runtime = Runtime(ctx, tmp_path)
    await runtime.execute(f"return await agent({prompt!r}, label={label!r}, read=())")
    assert runtime.requests[0].label == expected
    assert runtime.requests[0].phase is None


@pytest.mark.parametrize(
    "shape",
    [
        "[]",
        "{'type': 'array'}",
        "{'type': 'object', 'properties': {}, 'required': ['missing']}",
        "lambda: 1",
    ],
)
async def test_invalid_schemas_are_workflow_errors_before_pending_execution(
    ctx: Context, tmp_path: Path, shape: str
) -> None:
    runtime = Runtime(ctx, tmp_path)
    with pytest.raises(ScriptError, match="schema") as caught:
        await runtime.execute(f"pending = agent('work', schema={shape})")
    assert caught.value.kind == "WorkflowError"
    assert runtime.requests == []


@pytest.mark.parametrize("outcome", ["failed", "skipped", "stopped", "none"])
@pytest.mark.parametrize("reason", [None, "detail"])
async def test_agent_failures_skips_and_missing_answers_log_why_and_return_none(
    ctx: Context, tmp_path: Path, outcome: str, reason: str | None
) -> None:
    answer = replace(result(), value=None, reason=reason)
    if outcome != "none":
        answer = replace(answer, outcome=cast("Literal['failed', 'skipped', 'stopped']", outcome))
    runtime = Runtime(ctx, tmp_path, runner=Answers({"work": answer}))
    assert await runtime.execute("return await agent('work', label='L')") is None
    expected = (
        "[L] was skipped"
        if outcome == "skipped"
        else "[L] ended without an answer"
        if outcome == "none"
        else f"[L] failed: {reason or outcome}"
    )
    assert runtime.logs == [expected]


async def test_run_authority_and_budget_rejections_happen_only_when_pending_begins(
    ctx: Context, tmp_path: Path
) -> None:
    for kind in ("WorkflowError", "BudgetExceeded"):
        error = ScriptError(kind, "begin refused")
        runtime = Runtime(ctx, tmp_path)
        runtime.reject = lambda _request, error=error: error
        assert (
            await runtime.execute("pending = agent('not begun', read=['private'])\nreturn 7") == 7
        )
        assert runtime.requests == []
        runtime = Runtime(ctx, tmp_path)
        runtime.reject = lambda _request, error=error: error
        with pytest.raises(ScriptError, match="begin refused") as caught:
            await runtime.execute("return await agent('begun', read=['private'])")
        assert caught.value is error


async def test_parallel_accepts_pending_tasks_functions_builtins_and_plain_values_in_order(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    assert await runtime.execute("""
        def immediate():
            return 4
        def pending():
            return agent('called')
        task = start(agent('started'))
        return await parallel((agent('first'), task, immediate, pending, str, 6, {'x': 7}))
    """) == ["first", "started", 4, "called", "", 6, {"x": 7}]
    assert runtime.counters.made == runtime.counters.begun
    assert runtime.failures == []


async def test_parallel_is_live_concurrently_but_returns_input_order(
    ctx: Context, tmp_path: Path
) -> None:
    runner = Answers(auto=False)
    runtime = Runtime(ctx, tmp_path, runner=runner)
    execution = asyncio.create_task(
        runtime.execute("return await parallel([agent('a'), agent('b'), agent('c')])")
    )
    entered = [await asyncio.wait_for(runner.entered.get(), GUARD_SECONDS) for _ in range(3)]
    for order in reversed(entered):
        runner.release(order.key)
    assert await execution == ["a", "b", "c"]


async def test_parallel_contains_script_errors_per_item_and_logs_the_one_based_index(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    assert await runtime.execute("return await parallel([1, lambda: 1 / 0, lambda: 3])") == [
        1,
        None,
        3,
    ]
    assert len(runtime.logs) == 1
    assert runtime.logs[0].startswith("[parallel] item 2 failed:")
    assert "ZeroDivisionError" in runtime.logs[0]


async def test_pipeline_passes_one_two_or_three_parameters_and_awaits_each_stage(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    assert await runtime.execute("""
        async def second(prev, item):
            return prev + item
        def third(prev, item, index):
            return [prev, item, index]
        return await pipeline([2, 4], lambda previous: previous * 2, second, third, str)
    """) == ["[6, 2, 0]", "[12, 4, 1]"]


async def test_pipeline_has_no_barrier_between_items(ctx: Context, tmp_path: Path) -> None:
    runner = Answers(auto=False)
    runtime = Runtime(ctx, tmp_path, runner=runner)
    execution = asyncio.create_task(
        runtime.execute("""
        return await pipeline(
            ['a', 'b'], lambda item: agent(item), lambda prev: agent(prev + ':next'))
    """)
    )
    first = [await asyncio.wait_for(runner.entered.get(), GUARD_SECONDS) for _ in range(2)]
    runner.release(first[0].key)
    next_item = await asyncio.wait_for(runner.entered.get(), GUARD_SECONDS)
    assert next_item.prompt == "a:next"
    assert not execution.done()
    runner.release(next_item.key)
    runner.release(first[1].key)
    last = await asyncio.wait_for(runner.entered.get(), GUARD_SECONDS)
    assert last.prompt == "b:next"
    runner.release(last.key)
    assert await execution == ["a:next", "b:next"]


@pytest.mark.parametrize("stage", ["lambda: 1", "lambda a, b, c, d: 1", "lambda x: 1 / 0"])
async def test_a_pipeline_error_skips_later_stages_only_for_that_item(
    ctx: Context, tmp_path: Path, stage: str
) -> None:
    runtime = Runtime(ctx, tmp_path)
    assert await runtime.execute(
        f"return await pipeline([1, 2], {stage}, lambda x: agent('never'))"
    ) == [None, None]
    assert runtime.requests == []
    assert runtime.logs[0].startswith("[pipeline] item 1, stage 1 failed:")
    assert runtime.logs[1].startswith("[pipeline] item 2, stage 1 failed:")


async def test_empty_parallel_and_pipeline_are_empty_and_variadic_stages_get_three_values(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    assert await runtime.execute("""
        def stage(*values):
            return values
        return [await parallel([]), await pipeline([], str), await pipeline([9], stage)]
    """) == [[], [], [(9, 9, 0)]]


@pytest.mark.parametrize("mode", ["parallel", "pipeline"])
async def test_parallel_and_pipeline_do_not_swallow_fatal_script_limits(
    ctx: Context, tmp_path: Path, mode: str
) -> None:
    runtime = Runtime(ctx, tmp_path, limits=replace(Limits(), string=200))
    operation = (
        "parallel([lambda: 'x' * 201])"
        if mode == "parallel"
        else "pipeline([1], lambda x: 'x' * 201)"
    )
    with pytest.raises(ScriptLimit, match="limit"):
        await runtime.execute(f"return await {operation}")
    assert not any("failed:" in line for line in runtime.logs)


async def test_started_tasks_can_be_joined_repeatedly_and_keep_their_error(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    assert await runtime.execute("""
        async def bad():
            return 1 / 0
        task = start(agent('done'))
        failed = start(bad())
        caught = []
        for n in range(2):
            try:
                await failed
            except ZeroDivisionError:
                caught.append(n)
        return [await task, await task, caught]
    """) == ["done", "done", [0, 1]]
    assert len(runtime.requests) == 1


@pytest.mark.parametrize(
    "source",
    [
        "p = agent('x')\nawait p\nawait p",
        "p = agent('x')\nstart(p)\nstart(p)",
        "p = agent('x')\nstart(p)\nawait p",
    ],
)
async def test_pending_cannot_begin_twice_by_await_or_start(
    ctx: Context, tmp_path: Path, source: str
) -> None:
    runtime = Runtime(ctx, tmp_path)
    with pytest.raises(ScriptError) as caught:
        await runtime.execute(source)
    assert caught.value.kind == "TypeError"
    assert runtime.counters.begun == 1


async def test_parallel_turns_a_second_pending_use_into_an_item_failure(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    assert await runtime.execute("p = agent('x')\nreturn await parallel([p, p])") == ["x", None]
    assert "[parallel] item 2 failed:" in runtime.logs[0]
    assert runtime.counters.begun == 2  # parallel itself plus its one begun agent


async def test_unawaited_pending_and_unfinished_start_tasks_remain_visible_to_the_run(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    assert (
        await runtime.execute("pending = agent('not begun')\nstart(agent('started'))\nreturn 3")
        == 3
    )
    assert runtime.counters.made == 2
    assert runtime.counters.begun == 1
    assert len(runtime.abandoned) == 1


async def test_phase_changes_are_task_local_and_only_main_updates_the_visible_phase(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    await runtime.execute("""
        phase('Outer')
        async def child():
            await agent('inherited')
            phase('Child')
            return await agent('changed')
        task = start(child())
        await agent('main')
        await task
        await agent('still outer')
    """)
    phases = {request.prompt: request.phase for request in runtime.requests}
    assert phases == {
        "inherited": "Outer",
        "changed": "Child",
        "main": "Outer",
        "still outer": "Outer",
    }
    assert runtime.phases == ["Outer"]


async def test_default_phase_is_read_when_a_pending_begins_and_explicit_phase_wins(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    await runtime.execute("""
        default = agent('default')
        explicit = agent('explicit', phase='Fixed')
        phase('Later')
        await default
        await explicit
    """)
    assert [(request.prompt, request.phase) for request in runtime.requests] == [
        ("default", "Later"),
        ("explicit", "Fixed"),
    ]


@pytest.mark.parametrize("parallel", [False, True])
async def test_start_and_parallel_inherit_the_phase_at_start_and_ignore_later_main_changes(
    ctx: Context, tmp_path: Path, parallel: bool
) -> None:
    runtime = Runtime(ctx, tmp_path)
    pending = "parallel([work])" if parallel else "work"
    await runtime.execute(f"""
        work = agent('child')
        phase('At start')
        task = start({pending})
        phase('Main later')
        await task
        await agent('main')
    """)
    assert [(request.prompt, request.phase) for request in runtime.requests] == [
        ("child", "At start"),
        ("main", "Main later"),
    ]
    assert runtime.phases == ["At start", "Main later"]


async def test_log_and_print_format_values_and_delegate_to_the_single_run_log(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    assert await runtime.execute("log({'x': [1]})\nprint(1, None, 'x', sep='|')\nprint()") is None
    assert runtime.logs == ["{'x': [1]}", "1|None|x", ""]


@pytest.mark.parametrize("arguments", [None, '{"value": 3}', [1, {"x": 2}], {"items": [1]}])
async def test_args_are_private_data_and_json_looking_strings_remain_strings(
    ctx: Context, tmp_path: Path, arguments: JsonValue
) -> None:
    runtime = Runtime(ctx, tmp_path)
    returned = await runtime.execute("return args", arguments)
    assert returned == arguments
    if isinstance(arguments, list | dict):
        assert returned is not arguments
    assert runtime.counters.allocated > 0


async def test_mutating_args_does_not_change_the_tools_input(ctx: Context, tmp_path: Path) -> None:
    arguments: JsonValue = {"items": [1]}
    runtime = Runtime(ctx, tmp_path)
    assert await runtime.execute("args['items'].append(2)\nreturn args", arguments) == {
        "items": [1, 2]
    }
    assert arguments == {"items": [1]}


async def test_imported_args_are_charged_before_script_code_can_run(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path, limits=replace(Limits(), allocation=10_000))
    with pytest.raises(ScriptLimit, match="limit"):
        await runtime.execute("log('executed')", {"large": "x" * 10_000})
    assert runtime.logs == []
    assert runtime.requests == []


@pytest.mark.parametrize("total", [None, 2, 100])
async def test_budget_counts_only_delivered_output_and_replays_the_same_branch(
    ctx: Context, tmp_path: Path, total: int | None
) -> None:
    runner = Answers({"first": result("first", output=7), "second": result("second", output=3)})
    runtime = Runtime(ctx, tmp_path, runner=runner)
    runtime.budget_total, runtime.spent0 = total, 4
    body = """
        before = budget.spent()
        await agent('first')
        middle = budget.spent()
        if middle == 11:
            await agent('second')
        return [budget.total, before, middle, budget.spent(), budget.remaining()]
    """
    first = await runtime.execute(body)
    assert first == [total, 4, 11, 14, float("inf") if total is None else max(0, total - 14)]
    journal_path = tmp_path / "replay.jsonl"
    journal_path.write_text(
        "".join(line.model_dump_json() + "\n" for line in runtime.journal.lines), encoding="utf-8"
    )
    replay = Runtime(ctx, tmp_path, replay=read_journal(journal_path, "old"))
    replay.budget_total, replay.spent0 = total, 4
    assert await replay.execute(body) == first
    assert replay.runner.orders == []
    assert [request.prompt for request in replay.requests] == ["first", "second"]


async def test_live_arrivals_do_not_change_the_budget_before_delivery(
    ctx: Context, tmp_path: Path
) -> None:
    runner = Answers({"a": result("a", output=5)}, auto=False)
    runtime = Runtime(ctx, tmp_path, runner=runner)
    runtime.spent0 = 10
    execution = asyncio.create_task(
        runtime.execute(
            "task = start(agent('a'))\nreturn [budget.spent(), await task, budget.spent()]"
        )
    )
    issued = await asyncio.wait_for(runner.entered.get(), GUARD_SECONDS)
    assert runtime.delivered_output == 0
    runner.release(issued.key)
    assert await execution == [10, "a", 15]


@pytest.mark.parametrize("outer", [False, True])
@pytest.mark.parametrize("inner", [False, True])
async def test_nested_workflows_share_counters_and_budget_but_keep_the_stricter_model_rule(
    ctx: Context, tmp_path: Path, outer: bool, inner: bool
) -> None:
    runtime = Runtime(ctx, tmp_path)
    runtime.source = replace(runtime.source, may_choose_model=outer)
    nested = script("""META = {'name': 'nested', 'description': 'Nested work.'}
phase('Check')
args['items'].append(2)
await agent('nested call', model='selected')
return [args, budget.spent()]
""")
    runtime.nested["inner.py"] = nested, RunSource("file", "inner.py", None, inner)
    assert await runtime.execute(
        """
        phase('Outer')
        value = await workflow(path='inner.py', args=args)
        await agent('outer call')
        return [value, args]
    """,
        {"items": [1]},
    ) == [[{"items": [1, 2]}, 0], {"items": [1]}]
    assert runtime.requests[0].phase == "▸ nested / Check"
    assert runtime.requests[0].may_choose_model == (outer and inner)
    assert runtime.requests[1].phase == "Outer"
    assert runtime.requests[1].may_choose_model == outer
    assert runtime.phases == ["Outer", "▸ nested / Check"]
    assert runtime.resolved == [(None, "inner.py")]
    assert runtime.counters.made == runtime.counters.begun == 3


async def test_named_nested_workflows_without_a_phase_show_their_name(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    runtime.nested["saved"] = (
        script("await agent('inner')\nreturn args"),
        RunSource("saved", None, "saved", True),
    )
    assert await runtime.execute("return await workflow('saved', [1, 2])") == [1, 2]
    assert runtime.requests[0].phase == "▸ test"


async def test_a_nested_workflow_cannot_start_a_third_level(ctx: Context, tmp_path: Path) -> None:
    runtime = Runtime(ctx, tmp_path)
    runtime.nested["inner"] = (
        script("await workflow('third')"),
        RunSource("saved", None, "inner", True),
    )
    with pytest.raises(ScriptError, match="nested workflow cannot"):
        await runtime.execute("await workflow('inner')")
    assert runtime.resolved == [("inner", None)]


@pytest.mark.parametrize("failure", ["unknown", "missing", "encoding", "invalid"])
async def test_nested_resolution_errors_are_script_errors_and_list_at_most_ten_problems(
    ctx: Context, tmp_path: Path, failure: str
) -> None:
    runtime = Runtime(ctx, tmp_path)
    if failure == "missing":
        runtime.nested["inner"] = FileNotFoundError("missing nested source")
    elif failure == "encoding":
        runtime.nested["inner"] = UnicodeDecodeError("utf-8", b"\xff", 0, 1, "invalid")
    elif failure == "invalid":
        runtime.nested["inner"] = ScriptInvalid(
            [Problem(Where(i + 1, 1), f"problem {i}") for i in range(12)]
        )
    with pytest.raises(ScriptError) as caught:
        await runtime.execute("await workflow('inner')")
    assert caught.value.kind == "WorkflowError"
    if failure == "invalid":
        assert "problem 9" in caught.value.message
        assert "problem 10" not in caught.value.message
        assert "2 more problems" in caught.value.message
    assert runtime.requests == []


async def test_nested_scripts_cannot_restart_the_shared_allocation_allowance(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path, limits=replace(Limits(), allocation=20_000))
    runtime.nested["inner"] = script("return 'x' * 4000"), RunSource("saved", None, "inner", True)
    with pytest.raises(ScriptLimit, match="limit"):
        await runtime.execute("outer = 'y' * 1000\nreturn await workflow('inner')")
    assert runtime.counters.allocated > 4000
    assert runtime.resolved == [("inner", None)]


async def test_host_refuses_fake_or_foreign_task_handles_at_the_await_location(
    ctx: Context, tmp_path: Path
) -> None:
    runtime = Runtime(ctx, tmp_path)
    with pytest.raises(ScriptError, match="no script run") as caught:
        await runtime.host.join(TaskValue("fake", object()), Where(9, 3))
    assert caught.value.where == Where(9, 3)
    foreign = ScriptTask("unowned")
    with pytest.raises(ScriptError, match="no script run") as caught:
        await runtime.host.join(TaskValue("foreign", foreign), Where(10, 2))
    assert caught.value.where == Where(10, 2)
    await runtime.pool.stop()


async def test_the_main_interpreter_is_refused_outside_a_task(ctx: Context, tmp_path: Path) -> None:
    runtime = Runtime(ctx, tmp_path)
    loop = asyncio.get_running_loop()
    refused: asyncio.Future[str] = loop.create_future()

    def prepare() -> None:
        # A plain callback of the loop belongs to no task, so no phase could be its own.
        try:
            runtime.host.bind_main()
        except RuntimeError as error:
            refused.set_result(str(error))
        else:
            refused.set_result("")

    loop.call_soon(prepare)
    assert "script task" in await asyncio.wait_for(refused, GUARD_SECONDS)
    await runtime.pool.stop()


@pytest.mark.parametrize("missing", [False, True])
async def test_the_complete_review_example_deduplicates_findings_and_requires_two_votes(
    ctx: Context, tmp_path: Path, missing: bool
) -> None:
    runner = Answers()

    def answer(order: AgentOrder) -> AgentResult:
        value: JsonValue
        if missing:
            value = None
        elif order.label.startswith("find:"):
            value = {
                "findings": [
                    {"file": "a.py", "line": 1, "claim": "broken"},
                    {"file": "b.py", "line": 2, "claim": "uncertain"},
                ]
            }
        elif order.label.startswith("verify:a.py"):
            value = {"refuted": order.label.endswith(":2"), "why": "checked"}
        else:
            value = (
                None if order.label.endswith(":2") else {"refuted": True, "why": "not reproduced"}
            )
        return replace(result(), value=value)

    runner.answer = answer
    runtime = Runtime(ctx, tmp_path, runner=runner)
    assert await runtime.execute(example("review-changes"), {"base": "main"}) == (
        [] if missing else [{"file": "a.py", "line": 1, "claim": "broken"}]
    )
    assert len(runtime.requests) == (3 if missing else 9)
    assert runtime.failures == []

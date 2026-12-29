"""The workflow operations deliberately exposed to a metered script."""

from __future__ import annotations

import asyncio
import re
from collections.abc import Awaitable, Callable, Mapping, Sequence
from contextvars import ContextVar
from dataclasses import dataclass
from typing import Literal, Protocol, cast

from pydantic import JsonValue

from .scheduler import Scheduler, ScriptTask
from .script import NOWHERE, Script, ScriptError, ScriptInvalid, Where
from .script.interpret import Counters, Interpreter
from .script.methods import Text, bind, errors, scan, string
from .script.values import (
    BudgetValue,
    Builtin,
    Caller,
    Function,
    Native,
    Pending,
    TaskValue,
    from_data,
    is_callable,
    size_of,
    text_of,
    to_data,
    type_name,
)
from .types import AgentResult, Effort, ParentInfo, RunLimits, RunSource

PROMPT_CHARACTERS = 200_000
"""The most characters that an agent is given as its prompt, or told by a person while it works."""
_EFFORTS = ("off", "low", "medium", "high", "xhigh", "max")
_WORKTREE = re.compile(r"[a-z0-9][a-z0-9._-]{0,30}")
_WORKTREE_VALUE = re.compile(r"[a-z0-9][a-z0-9._-]{0,63}")


@dataclass(frozen=True, slots=True)
class AgentCall:
    """Validated call-time options; the run assigns identity and checks live authority."""

    prompt: str
    label: str
    phase: str | None
    schema: Mapping[str, JsonValue] | None
    model: str | None
    effort: Effort | None
    agent_type: str | None
    isolation: Literal["worktree"] | None
    read: tuple[str, ...]
    cwd: str | None
    """The name of the script's worktree the agent works in; the run maps it to a path."""
    may_choose_model: bool


class PrimitiveRun(Protocol):
    """Run-owned state and effects, without a concrete Run or another ledger."""

    @property
    def scheduler(self) -> Scheduler:
        """Read the sole scheduler of this run."""
        ...

    @property
    def counters(self) -> Counters:
        """Share interpreter counters with nested scripts and started tasks."""
        ...

    @property
    def limits(self) -> RunLimits:
        """Read immutable run and script limits."""
        ...

    @property
    def parent(self) -> ParentInfo:
        """Read the captured parent policy and model provider."""
        ...

    @property
    def source(self) -> RunSource:
        """Read the outer source's model-selection ceiling."""
        ...

    @property
    def budget_total(self) -> int | None:
        """Read the recorded output-token target."""
        ...

    @property
    def spent0(self) -> int:
        """Read the recorded replay baseline."""
        ...

    @property
    def delivered_output(self) -> int:
        """Read only the scheduler's delivered output, including cached results."""
        ...

    def log(self, text: str) -> None:
        """Own clipping, the 10000-line cap and its updated dropped-line summary."""
        ...

    def phase(self, title: str) -> None:
        """Update the main task's visible phase."""
        ...

    async def call(self, request: AgentCall, where: Where) -> AgentResult:
        """Check begin-time options, count/key/decide, enforce live budgets and deliver."""
        ...

    async def resolve(self, name: str | None, path: str | None) -> tuple[Script, RunSource]:
        """Resolve a nested script using the parent's authority and source policy."""
        ...

    async def worktree(self, name: str, base: str | None, where: Where) -> JsonValue:
        """Make or give again a journaled worktree that the script owns."""
        ...

    async def merge(self, worktree: str, into: str | None, where: Where) -> JsonValue:
        """Merge a script's worktree, journaled; a conflict is a value, not an error."""
        ...


class ScriptHost:
    """One run's interpreter host, task-local phase and explicitly started tasks."""

    def __init__(self, run: PrimitiveRun) -> None:
        self.run = run
        self.phase: ContextVar[str | None] = ContextVar("workflow_phase", default=None)
        self._main: asyncio.Task[object] | None = None
        self._started: list[ScriptTask] = []
        self._joined: set[ScriptTask] = set()

    def bind_main(self) -> None:
        """Bind while preparing the main interpreter inside Scheduler.run's coroutine."""
        task = asyncio.current_task()
        if task is None:
            raise RuntimeError("a workflow interpreter must be prepared in its script task")
        self._main = task

    async def tick(self) -> None:
        """Yield without making this script task unavailable for deterministic delivery."""
        await self.run.scheduler.tick()

    async def join(self, task: TaskValue, where: Where) -> object:
        """Join only a real scheduler task, as often as script code asks."""
        if not isinstance(task.handle, ScriptTask):
            raise ScriptError("TypeError", "the task belongs to no script run", where)
        try:
            self._joined.add(task.handle)
            return await self.run.scheduler.join(task.handle)
        except ScriptError as error:
            error.located(where)
            raise

    def log(self, text: str) -> None:
        """Leave the run as the single owner of log storage and its bounds."""
        self.run.log(text)

    def set_phase(self, title: str, shown: str) -> None:
        """Change only this task's phase; child tasks inherit it when they are spawned."""
        self.phase.set(title)
        if asyncio.current_task() is self._main:
            self.run.phase(shown)

    def start(self, pending: Pending, where: Where) -> TaskValue:
        """Consume a Pending now, even if the new task is cancelled before its first turn."""
        if pending.started:
            raise ScriptError("TypeError", "this pending call has begun already", where)
        pending.started = True
        self.run.counters.begun += 1

        async def begin() -> object:
            return await pending.begin()

        handle = self.run.scheduler.spawn(begin(), label=pending.label)
        self._started.append(handle)
        return TaskValue(pending.label, handle)

    def report_unobserved(self) -> None:
        """Report errors from completed tasks whose result nobody read."""
        for task in self._started:
            future = task.future
            if task not in self._joined and future and future.done() and not future.cancelled():
                failure = future.exception()
                if failure is not None:
                    raise ScriptError(
                        "WorkflowError", f"Unawaited task {task.label!r} failed: {failure}"
                    ) from failure

    def unfinished(self) -> tuple[ScriptTask, ...]:
        """Read start() tasks still alive when the main script returns, for run cleanup."""
        return tuple(task for task in self._started if not task.done)


def _bound(
    args: tuple[object, ...],
    kwargs: dict[str, object],
    names: tuple[str, ...],
    defaults: tuple[object, ...],
    where: Where,
    *,
    positional: int | None = None,
) -> list[object]:
    with errors(where):
        return bind(args, kwargs, names, defaults, positional=positional, keywords=True)


def _str(value: object, name: str, where: Where) -> str:
    if not isinstance(value, str):
        raise ScriptError("TypeError", f"{name} must be str, not {type_name(value)}", where)
    return value


def _phase(value: object, where: Where) -> str:
    title = _str(value, "phase", where)
    if not title or len(title) > 80:
        raise ScriptError("WorkflowError", "a phase needs from 1 to 80 characters", where)
    return title


def _cut(text: str, most: int) -> str:
    return text if len(text) <= most else text[: most - 1] + "…"


def _worktree_of(value: object, name: str, where: Where) -> str:
    """Read the name of a worktree() value; the run checks that the script owns it."""
    if type(value) is not dict:
        raise ScriptError(
            "WorkflowError",
            f"{name} takes a value that worktree() gave, not {type_name(value)}",
            where,
        )
    named = cast(dict[object, object], value).get("name")
    if not isinstance(named, str) or _WORKTREE_VALUE.fullmatch(named) is None:
        raise ScriptError(
            "WorkflowError", f"{name} takes a value that worktree() gave: it has no name", where
        )
    return named


class _Primitives:
    def __init__(
        self, run: PrimitiveRun, host: ScriptHost, nested: str | None, may_choose_model: bool
    ) -> None:
        self.run, self.host = run, host
        self.nested, self.may_choose_model = nested, may_choose_model
        self.phase_models: dict[str, str] = {}

    def _shown(self, phase: str | None) -> str | None:
        if self.nested is None:
            return phase
        return f"▸ {self.nested}" + (f" / {phase}" if phase else "")

    def _pending(
        self, caller: Caller, label: str, begin: Callable[[], Awaitable[object]], where: Where
    ) -> Pending:
        caller.charge(64, where)
        return Pending(label, begin, where)

    async def agent(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        names = (
            "prompt",
            "label",
            "phase",
            "schema",
            "model",
            "effort",
            "isolation",
            "agent_type",
            "read",
            "cwd",
        )
        values = _bound(args, kwargs, names, (None,) * 9, where, positional=1)
        prompt = _str(values[0], "prompt", where)
        if len(prompt) > PROMPT_CHARACTERS:
            raise ScriptError(
                "WorkflowError",
                f"an agent prompt takes at most {PROMPT_CHARACTERS} characters",
                where,
            )
        await scan(caller, prompt, where)
        if not prompt or prompt.isspace():
            raise ScriptError("WorkflowError", "an agent needs a prompt that is not blank", where)
        label_value, phase_value, shape, model_value, effort, isolation, kind, read, cwd = values[
            1:
        ]
        if label_value is None:
            # Looking for the first line only needs the prefix that can fit in the label.
            label = _cut((prompt.lstrip()[:61] or "Agent").splitlines()[0], 60)
        else:
            label = _cut(_str(label_value, "label", where), 80)
        caller.charge(size_of(label), where)
        phase = None if phase_value is None else _phase(phase_value, where)
        model = None if model_value is None else _str(model_value, "model", where)
        if model is not None:
            if not 1 <= len(model) <= 100 or any(char.isspace() for char in model):
                raise ScriptError(
                    "WorkflowError", "a model needs 1 to 100 characters without blanks", where
                )
            service, slash, rest = model.partition("/")
            if slash and not (service and rest):
                raise ScriptError(
                    "WorkflowError",
                    "a model of another service is named service/model, with both parts: "
                    f"a model of {self.run.parent.call.provider} needs no service",
                    where,
                )
        if effort is not None and (not isinstance(effort, str) or effort not in _EFFORTS):
            raise ScriptError(
                "WorkflowError", "effort must be one of: " + " ".join(_EFFORTS), where
            )
        if isolation is not None and isolation != "worktree":
            raise ScriptError("WorkflowError", 'isolation must be None or "worktree"', where)
        agent_type = None if kind is None else _str(kind, "agent_type", where)
        worktree = None if cwd is None else _worktree_of(cwd, "cwd=", where)
        if worktree is not None and isolation is not None:
            raise ScriptError(
                "WorkflowError",
                "cwd= already gives the agent the script's worktree: leave isolation= out",
                where,
            )
        paths: list[str] = []
        if read is not None:
            if type(read) not in (list, tuple):
                raise ScriptError("TypeError", "read must be a list or tuple of strings", where)
            for path in cast(Sequence[object], read):
                await caller.work(1, where)
                if len(paths) >= 100:
                    raise ScriptError("WorkflowError", "read takes at most 100 paths", where)
                paths.append(_str(path, "a read path", where))
        schema: Mapping[str, JsonValue] | None = None
        if shape is not None:
            from .structured import schema_problems

            try:
                data = await to_data(caller, shape, where)
            except ScriptError as error:
                raise ScriptError(
                    "WorkflowError", f"schema must be data: {error.message}", where
                ) from error
            problems = schema_problems(data)
            if problems:
                raise ScriptError(
                    "WorkflowError", "the schema is invalid: " + "; ".join(problems), where
                )
            assert isinstance(data, dict)
            schema = data
        caller.charge(64 + 8 * len(paths), where)
        read_paths = tuple(paths)

        async def begin() -> object:
            chosen_phase = self.host.phase.get() if phase is None else phase
            request = AgentCall(
                prompt,
                label,
                self._shown(chosen_phase),
                schema,
                model if model is not None else self.phase_models.get(chosen_phase or ""),
                effort,
                agent_type,
                cast(Literal["worktree"] | None, isolation),
                read_paths,
                worktree,
                self.may_choose_model,
            )
            result = await self.run.call(request, where)
            if result.outcome == "skipped":
                self.host.log(f"[{label}] was skipped")
            elif result.outcome != "done":
                self.host.log(f"[{label}] failed: {result.reason or result.outcome}")
            elif result.value is None:
                self.host.log(f"[{label}] ended without an answer")
            else:
                return await from_data(caller, result.value, where)
            return None

        return self._pending(caller, label, begin, where)

    async def _items(self, caller: Caller, value: object, kind: str, where: Where) -> list[object]:
        if type(value) not in (list, tuple):
            raise ScriptError("TypeError", f"{kind} takes a list or tuple", where)
        caller.charge(64, where)
        items: list[object] = []
        for item in cast(Sequence[object], value):
            await caller.work(1, where)
            if len(items) >= self.run.limits.items:
                message = (
                    f"{kind} takes at most {self.run.limits.items} items: "
                    "split the work, and log what is left out"
                )
                self.host.log(message)
                raise ScriptError("WorkflowError", message, where)
            caller.charge(8, where)
            items.append(item)
        return items

    async def _await(self, value: object, where: Where) -> object:
        if isinstance(value, Pending):
            if value.started:
                raise ScriptError("TypeError", "this pending call has begun already", where)
            value.started = True
            self.run.counters.begun += 1
            return await value.begin()
        if isinstance(value, TaskValue):
            return await self.host.join(value, where)
        return value

    async def parallel(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        value = _bound(args, kwargs, ("items",), (), where)[0]
        items = await self._items(caller, value, "parallel", where)

        async def item(index: int, value: object) -> object:
            try:
                if is_callable(value):
                    value = await caller.call(value, (), {}, where)
                return await self._await(value, where)
            except ScriptError as error:
                self.host.log(f"[parallel] item {index + 1} failed: {error}")
                return None

        async def begin() -> object:
            caller.charge(64 + 8 * len(items), where)
            tasks = [
                self.run.scheduler.spawn(item(index, value), label=f"parallel:{index + 1}")
                for index, value in enumerate(items)
            ]
            caller.charge(64 + 8 * len(tasks), where)
            return [await self.run.scheduler.join(task) for task in tasks]

        return self._pending(caller, "parallel", begin, where)

    async def pipeline(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        if kwargs or not args:
            raise ScriptError(
                "TypeError", "pipeline takes items followed by positional stages", where
            )
        items = await self._items(caller, args[0], "pipeline", where)
        stages = args[1:]
        if not stages:
            raise ScriptError("WorkflowError", "pipeline needs at least one stage", where)
        for stage in stages:
            if not is_callable(stage):
                raise ScriptError("TypeError", "every pipeline stage must be callable", where)

        async def item(index: int, value: object) -> object:
            previous = value
            for number, stage in enumerate(stages, 1):
                try:
                    count = min(3, stage.positional()) if isinstance(stage, Function) else 1
                    if count < 1:
                        raise ScriptError(
                            "TypeError", "a pipeline stage needs 1 to 3 parameters", where
                        )
                    previous = await caller.call(stage, (previous, value, index)[:count], {}, where)
                    previous = await self._await(previous, where)
                except ScriptError as error:
                    self.host.log(f"[pipeline] item {index + 1}, stage {number} failed: {error}")
                    return None
            return previous

        async def begin() -> object:
            caller.charge(64 + 8 * len(items), where)
            tasks = [
                self.run.scheduler.spawn(item(index, value), label=f"pipeline:{index + 1}")
                for index, value in enumerate(items)
            ]
            caller.charge(64 + 8 * len(tasks), where)
            return [await self.run.scheduler.join(task) for task in tasks]

        return self._pending(caller, "pipeline", begin, where)

    async def start(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        pending = _bound(args, kwargs, ("pending",), (), where)[0]
        if not isinstance(pending, Pending):
            raise ScriptError("TypeError", "start takes a pending call that has not begun", where)
        caller.charge(64, where)
        return self.host.start(pending, where)

    async def phase(
        self, _caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        title = _phase(_bound(args, kwargs, ("title",), (), where)[0], where)
        shown = self._shown(title)
        assert shown is not None
        self.host.set_phase(title, shown)
        return None

    async def log(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        value = _bound(args, kwargs, ("message",), (), where)[0]
        self.host.log(await text_of(caller, value, where))
        return None

    async def print(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        with errors(where):
            separator = string(bind((), kwargs, ("sep",), (" ",), keywords=True)[0])
        text = Text(caller, where)
        for index, value in enumerate(args):
            if index:
                await text.add(separator)
            await text.add(await text_of(caller, value, where))
        self.host.log(await text.finish())
        return None

    async def worktree(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        name_value, base_value = _bound(args, kwargs, ("name", "base"), (None,), where)
        name = _str(name_value, "name", where)
        if _WORKTREE.fullmatch(name) is None:
            raise ScriptError(
                "WorkflowError",
                "a worktree's name has 1 to 31 characters of a-z, 0-9, '.', '_' and '-', "
                "and begins with a letter or digit",
                where,
            )
        if name.isdigit():
            raise ScriptError(
                "WorkflowError",
                "a worktree's name of digits alone is kept for isolated agents: add a letter",
                where,
            )
        if ".." in name or name.endswith((".", ".lock")):
            # Git refuses such a branch name, and a trailing '.' would be dropped from the path.
            raise ScriptError(
                "WorkflowError",
                "a worktree's name has no '..' and does not end in '.' or '.lock'",
                where,
            )
        base = None if base_value is None else _str(base_value, "base", where)
        if base is not None and (
            not 1 <= len(base) <= 200 or base.startswith("-") or any(c.isspace() for c in base)
        ):
            raise ScriptError(
                "WorkflowError",
                "a base is a Git ref of 1 to 200 characters, without blanks or a leading '-'",
                where,
            )

        async def begin() -> object:
            return await from_data(caller, await self.run.worktree(name, base, where), where)

        return self._pending(caller, f"worktree:{name}", begin, where)

    async def merge(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        value, into_value = _bound(args, kwargs, ("worktree", "into"), (None,), where)
        source = _worktree_of(value, "merge", where)
        into = None if into_value is None else _worktree_of(into_value, "into=", where)
        if into == source:
            raise ScriptError("WorkflowError", "a worktree cannot be merged into itself", where)

        async def begin() -> object:
            return await from_data(caller, await self.run.merge(source, into, where), where)

        return self._pending(caller, f"merge:{source}", begin, where)

    async def workflow(
        self, caller: Caller, args: tuple[object, ...], kwargs: dict[str, object], where: Where
    ) -> object:
        name, arguments, path = _bound(
            args, kwargs, ("name", "args", "path"), (None, None, None), where, positional=2
        )
        if self.nested is not None:
            raise ScriptError("WorkflowError", "a nested workflow cannot run another one", where)
        if (name is None) == (path is None):
            raise ScriptError(
                "WorkflowError", "workflow needs either a name or a path, but not both", where
            )
        for selector in (name, path):
            if isinstance(selector, str):
                await scan(caller, selector, where)
        if name is not None and (not isinstance(name, str) or not name or name.isspace()):
            raise ScriptError("WorkflowError", "a workflow name must be nonblank text", where)
        if path is not None and (not isinstance(path, str) or not path or path.isspace()):
            raise ScriptError("WorkflowError", "a workflow path must be nonblank text", where)
        data = await to_data(caller, arguments, where)

        async def begin() -> object:
            try:
                script, source = await self.run.resolve(name, path)
            except ScriptInvalid as error:
                raise ScriptError(
                    "WorkflowError", "the nested script is invalid:\n" + error.told(10), where
                ) from error
            except (OSError, UnicodeDecodeError) as error:
                raise ScriptError(
                    "WorkflowError", f"the nested script cannot be read: {error}", where
                ) from error
            interpreter = Interpreter(
                script,
                {},
                self.host,
                limits=self.run.limits.script,
                counters=self.run.counters,
                nested=script.meta.name,
            )
            phase = self.host.phase.set(None)
            try:
                globals = await globals_for(
                    self.run,
                    interpreter,
                    data,
                    host=self.host,
                    nested=script.meta.name,
                    may_choose_model=self.may_choose_model and source.may_choose_model,
                )
                interpreter.install_globals(globals)
                return await interpreter.run()
            finally:
                self.host.phase.reset(phase)

        return self._pending(caller, "workflow", begin, where)


async def globals_for(
    run: PrimitiveRun,
    caller: Caller,
    args: JsonValue,
    *,
    host: ScriptHost,
    nested: str | None = None,
    may_choose_model: bool | None = None,
) -> dict[str, object]:
    """Make metered globals inside the script task, then install through Interpreter.

    META remains ordinary script source. Only args is imported here; strings that
    happen to look like JSON remain strings, and every container is a private copy.
    """
    if nested is None:
        host.bind_main()
    primitives = _Primitives(
        run,
        host,
        nested,
        run.source.may_choose_model if may_choose_model is None else may_choose_model,
    )
    if isinstance(caller, Interpreter):
        primitives.phase_models = {
            phase.title: phase.model
            for phase in caller.script.meta.phases
            if phase.model is not None
        }
    entries: tuple[tuple[str, Native], ...] = (
        ("agent", primitives.agent),
        ("parallel", primitives.parallel),
        ("pipeline", primitives.pipeline),
        ("start", primitives.start),
        ("phase", primitives.phase),
        ("log", primitives.log),
        ("print", primitives.print),
        ("workflow", primitives.workflow),
        ("worktree", primitives.worktree),
        ("merge", primitives.merge),
    )
    caller.charge(64 + 16 * 12 + 64 * 11, NOWHERE)
    globals: dict[str, object] = {name: Builtin(name, native) for name, native in entries}
    globals["args"] = await from_data(caller, args, NOWHERE)
    globals["budget"] = BudgetValue(run.budget_total, lambda: run.spent0 + run.delivered_output)
    return globals

"""Evaluate checked workflow syntax using only the language's own values."""

from __future__ import annotations

import ast
import asyncio
from collections.abc import Iterator, Mapping, Sequence
from contextvars import ContextVar
from dataclasses import dataclass
from itertools import chain
from typing import Protocol, cast

from .builtins import BUILTINS
from .errors import NOWHERE, ErrorKind, ScriptError, ScriptLimit, Where, where_of
from .methods import attribute
from .operators import binary, compare, formatted, mapping_delete, mapping_get, mapping_set, unary
from .scopes import Scope, resolved
from .validate import Script
from .values import (
    BoundMethod,
    BudgetValue,
    Builtin,
    Caller,
    Function,
    Limits,
    Pending,
    TaskValue,
    TypeValue,
    require_result,
    size_of,
    text_of,
    type_name,
)

_DEPTH: ContextVar[int] = ContextVar("workflow_script_depth", default=0)
_DEPTH_TASK: ContextVar[object] = ContextVar("workflow_script_depth_task", default=None)
_HANDLED: ContextVar[ScriptError | None] = ContextVar("workflow_script_error", default=None)
_MISSING = object()
_COMPREHENSIONS = (ast.ListComp, ast.DictComp, ast.GeneratorExp)
_NATIVE_ERRORS = (
    TypeError,
    KeyError,
    IndexError,
    ValueError,
    ZeroDivisionError,
    OverflowError,
    AttributeError,
    NameError,
    AssertionError,
)


class Host(Protocol):
    """What a running script reaches outside itself: the runtime implements it."""

    async def tick(self) -> None:
        """Yield while the scheduler still counts the script task as runnable."""
        ...

    async def join(self, task: TaskValue, where: Where) -> object:
        """Wait for a started task, without consuming its reusable result."""
        ...

    def log(self, text: str) -> None:
        """Append a line to the run's log."""
        ...


@dataclass(slots=True)
class Counters:
    """What a run counts across interpreters, including nested workflows."""

    steps: int = 0
    allocated: int = 0
    made: int = 0
    begun: int = 0


@dataclass(slots=True)
class _Environment:
    scope: Scope
    values: dict[str, object]
    parent: _Environment | None

    def get(self, name: str, where: Where) -> object:
        env: _Environment | None = self
        while env is not None:
            if name in env.values:
                return env.values[name]
            if name in env.scope.locals and not isinstance(env.scope.node, ast.Module):
                raise ScriptError("NameError", f"{name} is used before it is given a value", where)
            env = env.parent
        raise ScriptError("NameError", f"{name} is not defined", where)


class _Return(BaseException):
    def __init__(self, value: object, where: Where) -> None:
        self.value = value
        self.where = where


class _Break(BaseException):
    pass


class _Continue(BaseException):
    pass


class _NestedError(ScriptError):
    def __init__(self, error: ScriptError, name: str) -> None:
        super().__init__(error.kind, error.message, error.where)
        self.name = name

    def __str__(self) -> str:
        return f"in workflow {self.name}, {super().__str__()}"


def _native(error: Exception, where: Where) -> ScriptError:
    # These are only caught around operations on our own builtin value types.
    kind: ErrorKind
    if isinstance(error, KeyError):
        kind = "KeyError"
    elif isinstance(error, IndexError):
        kind = "IndexError"
    elif isinstance(error, TypeError):
        kind = "TypeError"
    elif isinstance(error, ZeroDivisionError):
        kind = "ZeroDivisionError"
    elif isinstance(error, OverflowError):
        kind = "OverflowError"
    elif isinstance(error, AttributeError):
        kind = "AttributeError"
    elif isinstance(error, NameError):
        kind = "NameError"
    elif isinstance(error, AssertionError):
        kind = "AssertionError"
    else:
        kind = "ValueError"
    return ScriptError(kind, str(error), where)


def _truth(value: object, where: Where) -> bool:
    if type(value) not in (
        type(None),
        bool,
        int,
        float,
        str,
        list,
        tuple,
        dict,
        Function,
        Builtin,
        TypeValue,
        BoundMethod,
        Pending,
        TaskValue,
        BudgetValue,
    ):
        raise ScriptError("TypeError", f"{type_name(value)} is not a script value", where)
    return bool(value)


def _characters(caller: Caller, text: str, where: Where) -> Iterator[object]:
    """Charge each produced character, including repeated traversal of the same text."""
    for character in text:
        caller.charge(size_of(character), where)
        yield character


def _iterator(caller: Caller, value: object, where: Where) -> Iterator[object]:
    if type(value) not in (str, list, tuple, dict):
        raise ScriptError("TypeError", f"{type_name(value)} is not iterable", where)
    if type(value) is str:
        return _characters(caller, value, where)
    return iter(cast(Sequence[object], value))


def _next(iterator: Iterator[object], where: Where) -> object:
    try:
        return next(iterator, _MISSING)
    except RuntimeError as error:
        raise ScriptError("ValueError", str(error), where) from error


class Interpreter:
    """Run the checked AST with shared deterministic work and allocation counters."""

    def __init__(
        self,
        script: Script,
        globals: Mapping[str, object],
        host: Host,
        *,
        limits: Limits,
        counters: Counters | None = None,
        nested: str | None = None,
    ) -> None:
        for name in ("steps", "yield_every", "depth", "string", "items", "digits", "allocation"):
            bound: object = getattr(limits, name)
            if type(bound) is not int or bound < (1 if name == "yield_every" else 0):
                raise ValueError(
                    f"{name} must be an integer >= {1 if name == 'yield_every' else 0}"
                )
        self.script = script
        self.host = host
        self.return_where = NOWHERE
        self._limits = limits
        self._counters = counters if counters is not None else Counters()
        self.nested = nested
        self.scopes = resolved(script.tree)
        self.charge(128 + 16 * len(BUILTINS.keys() | globals.keys()), NOWHERE)
        self.global_env = _Environment(self.scopes[script.tree], {**BUILTINS, **globals}, None)
        # Keep identity references so pop/min/native wrappers returning an existing Pending
        # do not count it again, and a later object cannot reuse a registered object's id.
        self._pendings: dict[int, Pending] = {}

    @property
    def limits(self) -> Limits:
        """The immediate and cumulative bounds of this run."""
        return self._limits

    @property
    def counters(self) -> Counters:
        """The counters shared with the run and its nested interpreters."""
        return self._counters

    def charge(self, size: int, where: Where) -> None:
        """Reserve allocation before creating a value or a new slot."""
        if size < 0:
            raise ValueError("allocation cannot be negative")
        if self.counters.allocated + size > self.limits.allocation:
            raise ScriptLimit("allocation", str(self.limits.allocation), where)
        self.counters.allocated += size

    def checked(self, value: object, where: Where) -> object:
        """Check a value's immediate sizes, without traversing a shared container."""
        kind = type(value)
        if kind is str and len(cast(str, value)) > self.limits.string:
            raise ScriptLimit("string", str(self.limits.string), where)
        if kind in (list, tuple, dict) and len(cast(Sequence[object], value)) > self.limits.items:
            raise ScriptLimit("items", str(self.limits.items), where)
        if kind is int:
            integer = cast(int, value)
            bits = integer.bit_length()
            # Bit lengths settle all but the boundary without converting a huge int to text.
            if self.limits.digits == 0 or (
                bits
                and bits * 30103 // 100000 + 1 > self.limits.digits
                and abs(integer) >= 10**self.limits.digits
            ):
                raise ScriptLimit("digits", str(self.limits.digits), where)
        return value

    async def work(self, units: int, where: Where) -> None:
        """Reserve work first, yielding at every deterministic counter boundary."""
        if units < 0:
            raise ValueError("work cannot be negative")
        if self.counters.steps + units > self.limits.steps:
            raise ScriptLimit("steps", str(self.limits.steps), where)
        while units:
            step = min(
                units, self.limits.yield_every - self.counters.steps % self.limits.yield_every
            )
            if self.counters.steps + step > self.limits.steps:
                raise ScriptLimit("steps", str(self.limits.steps), where)
            self.counters.steps += step
            units -= step
            if self.counters.steps % self.limits.yield_every == 0:
                await self.host.tick()

    def log(self, text: str) -> None:
        """Append a line through the host, without interpreting it as code."""
        self.host.log(text)

    def install_globals(self, globals: Mapping[str, object]) -> None:
        """Install host values after their metered copies, charging each new global slot."""
        for name, value in globals.items():
            self._set(self.global_env, name, value, NOWHERE)

    def _set(self, env: _Environment, name: str, value: object, where: Where) -> None:
        if name not in env.values:
            self.charge(16, where)
        env.values[name] = value

    def _append(self, values: list[object], value: object, where: Where) -> None:
        if len(values) >= self.limits.items:
            raise ScriptLimit("items", str(self.limits.items), where)
        self.charge(8, where)
        values.append(value)

    async def _collected(self, value: object, where: Where) -> list[object]:
        self.charge(64, where)
        collected: list[object] = []
        iterator = _iterator(self, value, where)
        while True:
            await self.work(1, where)
            item = _next(iterator, where)
            if item is _MISSING:
                return collected
            self._append(collected, item, where)

    async def _tuple(self, values: list[object]) -> tuple[object, ...]:
        # The builder is private: a cancelled final copy cannot mutate script-visible data.
        if len(values) > 1024:
            return await asyncio.to_thread(tuple, values)
        return tuple(values)

    async def run(self) -> object:
        """Execute the module and return its result, or None when it falls off the end."""
        try:
            try:
                await self._block(self.script.tree.body, self.global_env)
            except _Return as returned:
                self.return_where = returned.where
                return returned.value
            return None
        except ScriptError as error:
            if self.nested is not None:
                raise _NestedError(error, self.nested) from error
            raise
        except RecursionError as error:
            raise ScriptLimit("depth", str(self.limits.depth), NOWHERE) from error
        except MemoryError as error:
            raise ScriptLimit("allocation", str(self.limits.allocation), NOWHERE) from error

    def _pending(self, value: Pending, where: Where) -> Pending:
        identity = id(value)
        if identity not in self._pendings:
            self.charge(16, where)
            self._pendings[identity] = value
            self.counters.made += 1
        return value

    async def call(
        self, function: object, args: Sequence[object], kwargs: Mapping[str, object], where: Where
    ) -> object:
        """Call a language function or an explicitly registered native wrapper."""
        try:
            if isinstance(function, Function):
                env = await self._bound(function, args, kwargs, where)
                if function.is_async:
                    self.charge(64, where)
                    return self._pending(
                        Pending(function.name, lambda: self._function(function, env, where), where),
                        where,
                    )
                return await self._function(function, env, where)
            if isinstance(function, Builtin | TypeValue | BoundMethod):
                self.charge(128, where)
                received: list[object] = []
                if isinstance(function, BoundMethod):
                    self._append(received, function.receiver, where)
                for value in args:
                    await self.work(1, where)
                    self._append(received, value, where)
                named: dict[object, object] = {}
                for name, value in kwargs.items():
                    await self._keyword(named, name, value, where)
                result = await function.call(
                    self, await self._tuple(received), cast(dict[str, object], named), where
                )
                if isinstance(result, Pending):
                    self._pending(result, where)
                return self.checked(result, where)
            raise ScriptError("TypeError", f"{type_name(function)} is not callable", where)
        except ScriptError as error:
            error.located(where)
            raise
        except _NATIVE_ERRORS as error:
            raise _native(error, where) from error
        except RecursionError as error:
            raise ScriptLimit("depth", str(self.limits.depth), where) from error
        except MemoryError as error:
            raise ScriptLimit("allocation", str(self.limits.allocation), where) from error

    async def _bound(
        self, function: Function, args: Sequence[object], kwargs: Mapping[str, object], where: Where
    ) -> _Environment:
        if not isinstance(function.closure, _Environment):
            raise RuntimeError("a script function has no interpreter environment")
        self.charge(64, where)
        captured: dict[str, object] = {}
        for name, value in function.snapshot.items():
            await self.work(1, where)
            self.charge(16, where)
            captured[name] = value
        env = _Environment(self.scopes[function.node], captured, function.closure)
        parameters = function.node.args
        positional_count = len(parameters.posonlyargs) + len(parameters.args)
        if len(args) > positional_count and parameters.vararg is None:
            raise ScriptError(
                "TypeError",
                f"{function.name} takes at most {positional_count} positional arguments",
                where,
            )
        assigned: set[str] = set()
        for index, parameter in enumerate(chain(parameters.posonlyargs, parameters.args)):
            await self.work(1, where)
            if index < len(args):
                self._set(env, parameter.arg, args[index], where)
                assigned.add(parameter.arg)
        if parameters.vararg is not None:
            self.charge(64, where)
            rest: list[object] = []
            for index in range(positional_count, len(args)):
                await self.work(1, where)
                self._append(rest, args[index], where)
            self._set(env, parameters.vararg.arg, await self._tuple(rest), where)
        self.charge(64, where)
        extra: dict[object, object] = {}
        ordinary: set[str] = set()
        for parameter in chain(parameters.args, parameters.kwonlyargs):
            await self.work(1, where)
            ordinary.add(parameter.arg)
        for name, value in kwargs.items():
            await self.work(1, where)
            if name in ordinary:
                if name in assigned:
                    raise ScriptError(
                        "TypeError", f"{function.name} got two values for {name}", where
                    )
                self._set(env, name, value, where)
                assigned.add(name)
            elif parameters.kwarg is not None:
                await mapping_set(self, extra, name, value, where)
            else:
                raise ScriptError(
                    "TypeError", f"{function.name} has no keyword parameter {name}", where
                )
        if parameters.kwarg is not None:
            self._set(env, parameters.kwarg.arg, extra, where)
        first_default = positional_count - len(function.defaults)
        for index, parameter in enumerate(chain(parameters.posonlyargs, parameters.args)):
            await self.work(1, where)
            if parameter.arg not in assigned:
                if index < first_default:
                    raise ScriptError(
                        "TypeError", f"{function.name} needs argument {parameter.arg}", where
                    )
                self._set(env, parameter.arg, function.defaults[index - first_default], where)
        for parameter in parameters.kwonlyargs:
            await self.work(1, where)
            if parameter.arg not in assigned:
                if parameter.arg not in function.kw_defaults:
                    raise ScriptError(
                        "TypeError", f"{function.name} needs argument {parameter.arg}", where
                    )
                self._set(env, parameter.arg, function.kw_defaults[parameter.arg], where)
        return env

    async def _function(self, function: Function, env: _Environment, where: Where) -> object:
        task = asyncio.current_task()
        depth = (_DEPTH.get() if _DEPTH_TASK.get() is task else 0) + 1
        if depth > self.limits.depth:
            raise ScriptLimit("depth", str(self.limits.depth), where)
        token = _DEPTH.set(depth)
        owner = _DEPTH_TASK.set(task)
        try:
            if isinstance(function.node, ast.Lambda):
                return await self._expr(function.node.body, env)
            try:
                await self._block(function.node.body, env)
            except _Return as returned:
                return returned.value
            return None
        except RecursionError as error:
            raise ScriptLimit("depth", str(self.limits.depth), where) from error
        except MemoryError as error:
            raise ScriptLimit("allocation", str(self.limits.allocation), where) from error
        finally:
            _DEPTH_TASK.reset(owner)
            _DEPTH.reset(token)

    async def _made(
        self, node: ast.FunctionDef | ast.AsyncFunctionDef | ast.Lambda, env: _Environment
    ) -> Function:
        where = where_of(node)
        self.charge(64, where)
        defaults: list[object] = []
        for default in node.args.defaults:
            self._append(defaults, await self._expr(default, env), where)
        self.charge(64 + 64, where)  # Keyword defaults and captured names.
        kw_defaults: dict[str, object] = {}
        for parameter, default in zip(node.args.kwonlyargs, node.args.kw_defaults, strict=True):
            await self.work(1, where)
            if default is not None:
                self.charge(16, where)
                kw_defaults[parameter.arg] = await self._expr(default, env)
        snapshot: dict[str, object] = {}
        for name in sorted(self.scopes[node].snapshot):
            await self.work(1, where)
            self.charge(16, where)
            snapshot[name] = env.get(name, where)
        self.charge(64, where)  # The language function itself.
        return Function(
            "<lambda>" if isinstance(node, ast.Lambda) else node.name,
            node,
            isinstance(node, ast.AsyncFunctionDef),
            await self._tuple(defaults),
            kw_defaults,
            env,
            snapshot,
            where,
        )

    async def _awaited(self, value: object, where: Where) -> object:
        if isinstance(value, Pending):
            if value.started:
                raise ScriptError(
                    "TypeError", "this was awaited already: keep the result in a variable", where
                )
            value.started = True
            self.counters.begun += 1
            return await value.begin()
        if isinstance(value, TaskValue):
            return await self.host.join(value, where)
        raise ScriptError(
            "TypeError",
            "await takes what agent(...), parallel(...), pipeline(...), "
            "workflow(...), start(...) or an async function gives",
            where,
        )

    async def _block(self, statements: Sequence[ast.stmt], env: _Environment) -> None:
        for statement in statements:
            await self._statement(statement, env)

    async def _statement(self, node: ast.stmt, env: _Environment) -> None:
        where = where_of(node)
        await self.work(1, where)
        try:
            await self._do(node, env, where)
        except ScriptError as error:
            error.located(where)
            raise
        except RecursionError as error:
            raise ScriptLimit("depth", str(self.limits.depth), where) from error
        except MemoryError as error:
            raise ScriptLimit("allocation", str(self.limits.allocation), where) from error

    async def _do(self, node: ast.stmt, env: _Environment, where: Where) -> None:
        if isinstance(node, ast.Expr):
            await self._expr(node.value, env)
        elif isinstance(node, ast.Assign):
            value = await self._expr(node.value, env)
            for target in node.targets:
                await self._assign(target, value, env)
        elif isinstance(node, ast.AugAssign):
            await self._augmented(node, env)
        elif isinstance(node, ast.Return):
            raise _Return(None if node.value is None else await self._expr(node.value, env), where)
        elif isinstance(node, ast.If):
            branch = node.body if _truth(await self._expr(node.test, env), where) else node.orelse
            await self._block(branch, env)
        elif isinstance(node, ast.For | ast.While):
            await self._loop(node, env)
        elif isinstance(node, ast.Break):
            raise _Break
        elif isinstance(node, ast.Continue):
            raise _Continue
        elif isinstance(node, ast.FunctionDef | ast.AsyncFunctionDef):
            self._set(env, node.name, await self._made(node, env), where)
        elif isinstance(node, ast.Try):
            await self._try(node, env)
        elif isinstance(node, ast.Raise):
            if node.exc is None:
                error = _HANDLED.get()
                assert error is not None
                raise error
            assert isinstance(node.exc, ast.Call)
            value = await self._expr(node.exc.args[0], env)
            raise ScriptError("WorkflowError", await text_of(self, value, where), where)
        elif isinstance(node, ast.Assert):
            if not _truth(await self._expr(node.test, env), where):
                message = (
                    ""
                    if node.msg is None
                    else await text_of(
                        self,
                        await self._expr(node.msg, env),
                        where,
                    )
                )
                raise ScriptError("AssertionError", message, where)
        elif isinstance(node, ast.Delete):
            for target in node.targets:
                assert isinstance(target, ast.Subscript)
                await self.work(1, where_of(target))
                container = await self._expr(target.value, env)
                key = await self._expr(target.slice, env)
                await self._delete(container, key, where_of(target))
        else:
            assert isinstance(node, ast.Pass)

    async def _loop(self, node: ast.For | ast.While, env: _Environment) -> None:
        where = where_of(node)
        iterator = (
            _iterator(self, await self._expr(node.iter, env), where)
            if isinstance(node, ast.For)
            else None
        )
        while True:
            await self.work(1, where)
            if isinstance(node, ast.For):
                assert iterator is not None
                value = _next(iterator, where)
                if value is _MISSING:
                    break
                await self._assign(node.target, value, env)
            elif not _truth(await self._expr(node.test, env), where):
                break
            try:
                await self._block(node.body, env)
            except _Continue:
                continue
            except _Break:
                return
        await self._block(node.orelse, env)

    async def _try(self, node: ast.Try, env: _Environment) -> None:
        try:
            await self._block(node.body, env)
        except ScriptError as error:
            for handler in node.handlers:
                kind = handler.type
                kinds = kind.elts if isinstance(kind, ast.Tuple) else [kind]
                if any(
                    isinstance(item, ast.Name) and item.id in ("Exception", error.kind)
                    for item in kinds
                ):
                    self.host.log(f"Caught {error}")
                    token = _HANDLED.set(error)
                    try:
                        await self._block(handler.body, env)
                    finally:
                        _HANDLED.reset(token)
                    return
            raise
        else:
            await self._block(node.orelse, env)

    async def _expr(self, node: ast.expr, env: _Environment) -> object:
        where = where_of(node)
        await self.work(1, where)
        try:
            return await self._value(node, env, where)
        except ScriptError as error:
            error.located(where)
            raise
        except RecursionError as error:
            raise ScriptLimit("depth", str(self.limits.depth), where) from error
        except MemoryError as error:
            raise ScriptLimit("allocation", str(self.limits.allocation), where) from error

    async def _value(self, node: ast.expr, env: _Environment, where: Where) -> object:
        if isinstance(node, ast.Constant):
            value: object = node.value
            self.checked(value, where)
            self.charge(size_of(value), where)
            return value
        if isinstance(node, ast.Name):
            return env.get(node.id, where)
        if isinstance(node, ast.List | ast.Tuple):
            self.charge(64, where)
            items: list[object] = []
            for element in node.elts:
                if isinstance(element, ast.Starred):
                    await self.work(1, where_of(element))
                    iterator = _iterator(self, await self._expr(element.value, env), where)
                    while True:
                        await self.work(1, where)
                        item = _next(iterator, where)
                        if item is _MISSING:
                            break
                        self._append(items, item, where)
                else:
                    self._append(items, await self._expr(element, env), where)
            return items if isinstance(node, ast.List) else await self._tuple(items)
        if isinstance(node, ast.Dict):
            self.charge(64, where)
            table: dict[object, object] = {}
            for key, entry in zip(node.keys, node.values, strict=True):
                if key is None:
                    await self._expanded(table, await self._expr(entry, env), where)
                else:
                    name = await self._expr(key, env)
                    value = await self._expr(entry, env)
                    await mapping_set(self, table, name, value, where)
            return table
        if isinstance(node, ast.BinOp):
            left = await self._expr(node.left, env)
            right = await self._expr(node.right, env)
            return await binary(self, node.op, left, right, where)
        if isinstance(node, ast.UnaryOp):
            return await unary(self, node.op, await self._expr(node.operand, env), where)
        if isinstance(node, ast.BoolOp):
            value = await self._expr(node.values[0], env)
            for part in node.values[1:]:
                truth = _truth(value, where)
                if truth != isinstance(node.op, ast.And):
                    return value
                value = await self._expr(part, env)
            return value
        if isinstance(node, ast.Compare):
            left = await self._expr(node.left, env)
            for op, part in zip(node.ops, node.comparators, strict=True):
                right = await self._expr(part, env)
                if not await compare(self, op, left, right, where):
                    return False
                left = right
            return True
        if isinstance(node, ast.IfExp):
            branch = node.body if _truth(await self._expr(node.test, env), where) else node.orelse
            return await self._expr(branch, env)
        if isinstance(node, ast.Lambda):
            return await self._made(node, env)
        if isinstance(node, ast.Call):
            function = await self._expr(node.func, env)
            args, kwargs = await self._arguments(node, env)
            return await self.call(function, args, kwargs, where)
        if isinstance(node, ast.Attribute):
            source = await self._expr(node.value, env)
            require_result(source, where)
            result = attribute(source, node.attr, where)
            if isinstance(result, BoundMethod):
                self.charge(64, where)
            return result
        if isinstance(node, ast.Subscript):
            container = await self._expr(node.value, env)
            require_result(container, where)
            return await self._get(container, await self._expr(node.slice, env), where)
        if isinstance(node, ast.Slice):
            parts: list[int | None] = []
            for part in (node.lower, node.upper, node.step):
                value = None if part is None else await self._expr(part, env)
                if value is not None and type(value) not in (int, bool):
                    raise ScriptError("TypeError", "slice indices must be integers or None", where)
                parts.append(cast(int | None, value))
            return slice(*parts)
        if isinstance(node, ast.NamedExpr):
            assert isinstance(node.target, ast.Name)
            value = await self._expr(node.value, env)
            while isinstance(env.scope.node, _COMPREHENSIONS):
                assert env.parent is not None
                env = env.parent
            self._set(env, node.target.id, value, where)
            return value
        if isinstance(node, ast.Await):
            return await self._awaited(await self._expr(node.value, env), where)
        if isinstance(node, _COMPREHENSIONS):
            return await self._comprehension(node, env)
        if isinstance(node, ast.FormattedValue):
            value = await self._expr(node.value, env)
            spec = (
                ""
                if node.format_spec is None
                else cast(str, await self._expr(node.format_spec, env))
            )
            return await formatted(self, value, node.conversion, spec, where)
        assert isinstance(node, ast.JoinedStr)
        self.charge(64, where)
        parts_text: list[str] = []
        length = 0
        for part in node.values:
            text = cast(str, await self._expr(part, env))
            length += len(text)
            if length > self.limits.string:
                raise ScriptLimit("string", str(self.limits.string), where)
            self.charge(4 * len(text), where)
            for start in range(0, len(text), 4096):
                await self.work((min(4096, len(text) - start) + 255) // 256, where)
                parts_text.append(text[start : start + 4096])
        if length > 4096:
            return await asyncio.to_thread("".join, parts_text)
        return "".join(parts_text)

    async def _expanded(
        self, target: dict[object, object], value: object, where: Where, *, keywords: bool = False
    ) -> None:
        if type(value) is not dict:
            raise ScriptError("TypeError", "** takes a dict", where)
        iterator = iter(cast(dict[object, object], value).items())
        while True:
            await self.work(1, where)
            entry = _next(iterator, where)
            if entry is _MISSING:
                return
            key, item = cast(tuple[object, object], entry)
            if keywords:
                await self._keyword(target, key, item, where)
            else:
                await mapping_set(self, target, key, item, where)

    async def _keyword(
        self, target: dict[object, object], key: object, value: object, where: Where
    ) -> None:
        if type(key) is not str:
            raise ScriptError("TypeError", "keyword names must be strings", where)
        try:
            await mapping_get(self, target, key, where)
        except ScriptError as error:
            if error.kind != "KeyError":
                raise
        else:
            raise ScriptError("TypeError", "a keyword was given more than once", where)
        await mapping_set(self, target, key, value, where)

    async def _arguments(
        self, node: ast.Call, env: _Environment
    ) -> tuple[list[object], dict[str, object]]:
        where = where_of(node)
        self.charge(128, where)
        args: list[object] = []
        kwargs: dict[object, object] = {}
        for part in node.args:
            if isinstance(part, ast.Starred):
                await self.work(1, where_of(part))
                iterator = _iterator(self, await self._expr(part.value, env), where)
                while True:
                    await self.work(1, where)
                    value = _next(iterator, where)
                    if value is _MISSING:
                        break
                    self._append(args, value, where)
            else:
                self._append(args, await self._expr(part, env), where)
        for keyword in node.keywords:
            value = await self._expr(keyword.value, env)
            if keyword.arg is None:
                await self._expanded(kwargs, value, where, keywords=True)
            else:
                await self._keyword(kwargs, keyword.arg, value, where)
        return args, cast(dict[str, object], kwargs)

    async def _comprehension(
        self, node: ast.ListComp | ast.DictComp | ast.GeneratorExp, outer: _Environment
    ) -> object:
        where = where_of(node)
        first = _iterator(self, await self._expr(node.generators[0].iter, outer), where)
        self.charge(128, where)  # Scope and result headers.
        env = _Environment(self.scopes[node], {}, outer)
        result: dict[object, object] | list[object] = {} if isinstance(node, ast.DictComp) else []

        async def descend(index: int, iterator: Iterator[object]) -> None:
            generator = node.generators[index]
            while True:
                await self.work(1, where)
                value = _next(iterator, where)
                if value is _MISSING:
                    return
                await self._assign(generator.target, value, env)
                accepted = True
                for condition in generator.ifs:
                    if not _truth(await self._expr(condition, env), where_of(condition)):
                        accepted = False
                        break
                if not accepted:
                    continue
                if index + 1 < len(node.generators):
                    following = _iterator(
                        self, await self._expr(node.generators[index + 1].iter, env), where
                    )
                    await descend(index + 1, following)
                elif isinstance(node, ast.DictComp):
                    key = await self._expr(node.key, env)
                    item = await self._expr(node.value, env)
                    await mapping_set(self, cast(dict[object, object], result), key, item, where)
                else:
                    self._append(cast(list[object], result), await self._expr(node.elt, env), where)

        await descend(0, first)
        return result

    async def _get(self, container: object, key: object, where: Where) -> object:
        if type(container) is dict:
            return await mapping_get(self, cast(dict[object, object], container), key, where)
        if type(container) not in (str, list, tuple):
            raise ScriptError("TypeError", f"{type_name(container)} has no items", where)
        values = cast(Sequence[object], container)
        if isinstance(key, slice):
            try:
                positions = range(*key.indices(len(values)))
            except ValueError as error:
                raise _native(error, where) from error
            if type(container) is str:
                count = len(positions)
                if count > self.limits.string:
                    raise ScriptLimit("string", str(self.limits.string), where)
                self.charge(64 + 4 * count, where)
                for start in range(0, count, 4096):
                    await self.work((min(4096, count - start) + 255) // 256, where)
                text = container
                if count > 4096:
                    return await asyncio.to_thread(
                        text.__getitem__, cast("slice[int | None, int | None, int | None]", key)
                    )
                return text[key]
            self.charge(64, where)
            copied: list[object] = []
            for position in positions:
                await self.work(1, where)
                try:
                    value = values[position]
                except IndexError as error:
                    raise _native(error, where) from error
                self._append(copied, value, where)
            return copied if type(container) is list else await self._tuple(copied)
        if type(key) not in (int, bool):
            raise ScriptError("TypeError", "a sequence index must be an integer", where)
        try:
            value = values[cast(int, key)]
        except (IndexError, OverflowError) as error:
            raise _native(error, where) from error
        if type(container) is str:
            self.charge(size_of(value), where)
        return value

    async def _changed_slice(
        self,
        values: list[object],
        key: slice[int | None, int | None, int | None],
        replacement: list[object] | None,
        where: Where,
    ) -> None:
        # Validate/reserve a private replacement before the one O(items) native commit.
        # The commit calls no script code and yields nowhere, so aliases see no partial edit.
        while True:
            before = len(values)
            await self.work(before + (len(replacement) if replacement is not None else 0), where)
            if before == len(values):
                break
        try:
            positions = range(*key.indices(before))
            removed = len(positions)
            if replacement is not None:
                if key.step not in (None, 1) and removed != len(replacement):
                    raise ScriptError(
                        "ValueError", "extended slice and replacement have different lengths", where
                    )
                size = before - removed + len(replacement)
                if size > self.limits.items:
                    raise ScriptLimit("items", str(self.limits.items), where)
                self.charge(8 * max(0, size - before), where)
                values[key] = replacement
            else:
                del values[key]
        except ValueError as error:
            raise _native(error, where) from error

    async def _put(self, container: object, key: object, value: object, where: Where) -> None:
        if type(container) is dict:
            await mapping_set(self, cast(dict[object, object], container), key, value, where)
            return
        if type(container) is not list:
            raise ScriptError(
                "TypeError", f"{type_name(container)} does not support item assignment", where
            )
        values = cast(list[object], container)
        if isinstance(key, slice):
            await self._changed_slice(
                values,
                cast("slice[int | None, int | None, int | None]", key),
                await self._collected(value, where),
                where,
            )
        elif type(key) in (int, bool):
            try:
                values[cast(int, key)] = value
            except IndexError as error:
                raise _native(error, where) from error
        else:
            raise ScriptError("TypeError", "a list index must be an integer", where)

    async def _delete(self, container: object, key: object, where: Where) -> None:
        if type(container) is dict:
            await mapping_delete(self, cast(dict[object, object], container), key, where)
            return
        if type(container) is not list:
            raise ScriptError(
                "TypeError", f"{type_name(container)} does not support item deletion", where
            )
        values = cast(list[object], container)
        if isinstance(key, slice):
            await self._changed_slice(
                values, cast("slice[int | None, int | None, int | None]", key), None, where
            )
        elif type(key) in (int, bool):
            while True:
                before = len(values)
                await self.work(before, where)
                if before == len(values):
                    break
            try:
                del values[cast(int, key)]
            except IndexError as error:
                raise _native(error, where) from error
        else:
            raise ScriptError("TypeError", "a list index must be an integer", where)

    async def _assign(self, target: ast.expr, value: object, env: _Environment) -> None:
        where = where_of(target)
        await self.work(1, where)
        if isinstance(target, ast.Name):
            self._set(env, target.id, value, where)
        elif isinstance(target, ast.Subscript):
            container = await self._expr(target.value, env)
            await self._put(container, await self._expr(target.slice, env), value, where)
        else:
            assert isinstance(target, ast.List | ast.Tuple)
            values = await self._collected(value, where)
            stars = [
                index for index, item in enumerate(target.elts) if isinstance(item, ast.Starred)
            ]
            fixed = len(target.elts) - len(stars)
            if len(values) < fixed or (not stars and len(values) != fixed):
                raise ScriptError(
                    "ValueError", "the number of values does not match the assignment", where
                )
            offset = 0
            for item in target.elts:
                if isinstance(item, ast.Starred):
                    await self.work(1, where_of(item))
                    count = len(values) - fixed
                    self.charge(64 + 8 * count, where)
                    await self.work(count, where)
                    await self._assign(item.value, values[offset : offset + count], env)
                    offset += count
                else:
                    await self._assign(item, values[offset], env)
                    offset += 1

    async def _augmented(self, node: ast.AugAssign, env: _Environment) -> None:
        where = where_of(node)
        target = node.target
        await self.work(1, where_of(target))
        container: object = None
        key: object = None
        if isinstance(target, ast.Name):
            left = env.get(target.id, where_of(target))
        else:
            assert isinstance(target, ast.Subscript)
            container = await self._expr(target.value, env)
            key = await self._expr(target.slice, env)
            left = await self._get(container, key, where)
        right = await self._expr(node.value, env)
        left_kind = type(left)
        if left_kind is list and isinstance(node.op, ast.Add):
            self.charge(64, where)
            await self.call(attribute(left, "extend", where), (right,), {}, where)
            result = left
        elif left_kind is list and isinstance(node.op, ast.Mult):
            result = await binary(self, node.op, left, right, where)
            await self._changed_slice(
                cast(list[object], left), slice(None), cast(list[object], result), where
            )
            result = left
        elif left_kind is dict and isinstance(node.op, ast.BitOr):
            self.charge(64, where)
            await self.call(attribute(left, "update", where), (right,), {}, where)
            result = left
        else:
            result = await binary(self, node.op, left, right, where)
        if isinstance(target, ast.Name):
            self._set(env, target.id, result, where)
        else:
            await self._put(container, key, result, where)

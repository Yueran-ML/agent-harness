"""Lexical bindings and the values captured by functions written inside loops."""

import ast
from collections.abc import Mapping
from dataclasses import dataclass, field

FunctionNode = ast.FunctionDef | ast.AsyncFunctionDef | ast.Lambda
ScopeNode = ast.Module | FunctionNode | ast.ListComp | ast.DictComp | ast.GeneratorExp
_FUNCTIONS = (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda)
_COMPREHENSIONS = (ast.ListComp, ast.DictComp, ast.GeneratorExp)


@dataclass(frozen=True, slots=True)
class Scope:
    """The names of one lexical scope and its loop captures."""

    node: ScopeNode
    locals: frozenset[str]
    snapshot: frozenset[str]
    is_async: bool


@dataclass(slots=True)
class _Building:
    node: ScopeNode
    parent: "_Building | None"
    is_async: bool
    candidates: frozenset[str] = frozenset()
    locals: set[str] = field(default_factory=set[str])
    reads: set[str] = field(default_factory=set[str])
    children: list["_Building"] = field(default_factory=list["_Building"])


def _targets(node: ast.expr) -> frozenset[str]:
    return frozenset(
        part.id
        for part in ast.walk(node)
        if isinstance(part, ast.Name) and isinstance(part.ctx, ast.Store)
    )


def _parameters(node: ast.arguments) -> set[str]:
    names = {arg.arg for arg in (*node.posonlyargs, *node.args, *node.kwonlyargs)}
    if node.vararg is not None:
        names.add(node.vararg.arg)
    if node.kwarg is not None:
        names.add(node.kwarg.arg)
    return names


def _walk(node: ast.AST, scope: _Building, loops: frozenset[str]) -> None:
    if isinstance(node, _FUNCTIONS):
        if isinstance(node, ast.FunctionDef | ast.AsyncFunctionDef):
            scope.locals.add(node.name)
        for default in (*node.args.defaults, *node.args.kw_defaults):
            if default is not None:
                _walk(default, scope, loops)
        child = _Building(node, scope, isinstance(node, ast.AsyncFunctionDef), loops)
        child.locals.update(_parameters(node.args))
        scope.children.append(child)
        body = [node.body] if isinstance(node, ast.Lambda) else node.body
        for statement in body:
            _walk(statement, child, frozenset())
        return
    if isinstance(node, _COMPREHENSIONS):
        # Python evaluates the first iterable outside the comprehension's own scope.
        _walk(node.generators[0].iter, scope, loops)
        child = _Building(node, scope, scope.is_async)
        scope.children.append(child)
        current = loops
        for index, generator in enumerate(node.generators):
            if index:
                _walk(generator.iter, child, current)
            _walk(generator.target, child, current)
            current |= _targets(generator.target)
            for condition in generator.ifs:
                _walk(condition, child, current)
        if isinstance(node, ast.DictComp):
            _walk(node.key, child, current)
            _walk(node.value, child, current)
        else:
            _walk(node.elt, child, current)
        return
    if isinstance(node, ast.For):
        _walk(node.iter, scope, loops)
        _walk(node.target, scope, loops)
        captured = loops | _targets(node.target)
        for statement in node.body:
            _walk(statement, scope, captured)
        for statement in node.orelse:
            _walk(statement, scope, loops)
        return
    if isinstance(node, ast.NamedExpr):
        assert isinstance(node.target, ast.Name)
        outer = scope
        while isinstance(outer.node, _COMPREHENSIONS):
            assert outer.parent is not None
            outer = outer.parent
        outer.locals.add(node.target.id)
        _walk(node.value, scope, loops)
        return
    if isinstance(node, ast.ExceptHandler):
        # Handler kinds are syntax, not reads of a possibly shadowed name.
        for statement in node.body:
            _walk(statement, scope, loops)
        return
    if isinstance(node, ast.Raise):
        if node.exc is not None:
            assert isinstance(node.exc, ast.Call)
            _walk(node.exc.args[0], scope, loops)
        return
    if isinstance(node, ast.Name):
        if isinstance(node.ctx, ast.Store):
            scope.locals.add(node.id)
        elif isinstance(node.ctx, ast.Load):
            scope.reads.add(node.id)
    for child in ast.iter_child_nodes(node):
        _walk(child, scope, loops)


def _finish(scope: _Building, result: dict[ast.AST, Scope]) -> set[str]:
    free = scope.reads.copy()
    for child in scope.children:
        free.update(_finish(child, result))
    free.difference_update(scope.locals)
    result[scope.node] = Scope(
        scope.node,
        frozenset(scope.locals),
        frozenset(free & scope.candidates),
        scope.is_async,
    )
    return free


def resolved(module: ast.Module) -> Mapping[ast.AST, Scope]:
    """Resolve Python locals and free loop names without evaluating any code."""
    root = _Building(module, None, True)
    for statement in module.body:
        _walk(statement, root, frozenset())
    result: dict[ast.AST, Scope] = {}
    _finish(root, result)
    return result

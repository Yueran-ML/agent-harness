"""Lexical locals and the deliberate loop capture rule are separate decisions."""

import ast
from dataclasses import FrozenInstanceError
from typing import cast

import pytest

from columbina.workflows.script.scopes import Scope, resolved


def test_each_scope_has_its_own_locals_and_async_context() -> None:
    tree = ast.parse(
        """
module = 1
async def outer(a, /, b=module, *rest, c=2, **named):
    local = a
    local += 1
    for first, second in rest:
        pass
    values = [item for item in rest if (found := item)]
    def inner():
        return local
    return values
sync = lambda value: [item for item in value]
mapping = {key: key for key in []}
generator = (entry for entry in [])
"""
    )
    scopes = resolved(tree)
    outer = cast(ast.AsyncFunctionDef, tree.body[1])
    inner = next(node for node in outer.body if isinstance(node, ast.FunctionDef))
    comprehension = next(node for node in ast.walk(outer) if isinstance(node, ast.ListComp))
    lambda_node = next(node for node in ast.walk(tree) if isinstance(node, ast.Lambda))
    lambda_comp = cast(ast.ListComp, lambda_node.body)
    assert scopes[tree].locals == {"module", "outer", "sync", "mapping", "generator"}
    assert scopes[outer].locals == {
        "a",
        "b",
        "rest",
        "c",
        "named",
        "local",
        "first",
        "second",
        "values",
        "found",
        "inner",
    }
    assert scopes[comprehension].locals == {"item"}
    assert scopes[inner].locals == frozenset()
    assert scopes[lambda_node].locals == {"value"}
    assert scopes[lambda_comp].locals == {"item"}
    assert scopes[tree].is_async
    assert scopes[outer].is_async
    assert scopes[comprehension].is_async
    assert not scopes[inner].is_async
    assert not scopes[lambda_node].is_async
    assert not scopes[lambda_comp].is_async
    assert all(not scope.snapshot for scope in scopes.values())


def test_only_free_names_from_enclosing_lexical_loop_targets_are_snapshots() -> None:
    tree = ast.parse(
        """
other = 0
for outer in []:
    def first(own=outer):
        def nested():
            return outer + other
        return nested
    def shadow(outer):
        return outer
    for left, right in []:
        async def second():
            return outer + left + right + other
    else:
        tail = lambda: outer
outside = lambda: outer
"""
    )
    scopes = resolved(tree)
    functions = {
        node.name: node
        for node in ast.walk(tree)
        if isinstance(node, ast.FunctionDef | ast.AsyncFunctionDef)
    }
    assert scopes[functions["first"]].snapshot == {"outer"}
    assert scopes[functions["nested"]].snapshot == frozenset()
    assert scopes[functions["shadow"]].snapshot == frozenset()
    assert scopes[functions["second"]].snapshot == {"outer", "left", "right"}
    loop = cast(ast.For, tree.body[1])
    nested_loop = cast(ast.For, loop.body[2])
    tail = cast(ast.Lambda, cast(ast.Assign, nested_loop.orelse[0]).value)
    outside = cast(ast.Lambda, cast(ast.Assign, tree.body[2]).value)
    assert scopes[tail].snapshot == {"outer"}
    assert scopes[outside].snapshot == frozenset()


def test_comprehension_iterables_and_walrus_use_the_correct_enclosing_scope() -> None:
    tree = ast.parse(
        """
for outer in []:
    values = [lambda: (outer, first, second)
              for first in (lambda: outer)()
              for second in [part for part in [] if (saved := part)]
              if second]
"""
    )
    scopes = resolved(tree)
    comp = next(node for node in ast.walk(tree) if isinstance(node, ast.ListComp))
    inner = next(
        node for node in ast.walk(comp.generators[1].iter) if isinstance(node, ast.ListComp)
    )
    result = cast(ast.Lambda, comp.elt)
    iterable = cast(ast.Lambda, cast(ast.Call, comp.generators[0].iter).func)
    assert scopes[tree].locals == {"outer", "values", "saved"}
    assert scopes[comp].locals == {"first", "second"}
    assert scopes[inner].locals == {"part"}
    assert scopes[result].snapshot == {"outer", "first", "second"}
    assert scopes[iterable].snapshot == {"outer"}


def test_deletion_does_not_bind_a_name_and_scope_records_are_immutable() -> None:
    tree = ast.parse("del items[0]\ndel unused\npass")
    scope = resolved(tree)[tree]
    assert scope == Scope(tree, frozenset(), frozenset(), True)
    with pytest.raises(FrozenInstanceError):
        scope.is_async = False  # pyright: ignore[reportAttributeAccessIssue]


def test_error_kind_syntax_does_not_capture_names_that_it_never_reads() -> None:
    tree = ast.parse(
        """
for Exception, WorkflowError, message in []:
    def f():
        try:
            raise WorkflowError(message)
        except Exception:
            raise
"""
    )
    function = next(node for node in ast.walk(tree) if isinstance(node, ast.FunctionDef))
    assert resolved(tree)[function].snapshot == {"message"}

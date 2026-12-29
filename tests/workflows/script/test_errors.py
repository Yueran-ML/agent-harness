"""The language keeps syntax, catchable errors and limits apart."""

import ast
from typing import get_args

import pytest

from clavilux.workflows.script import (
    CATCHABLE,
    NOWHERE,
    ErrorKind,
    Problem,
    ScriptError,
    ScriptInvalid,
    ScriptLimit,
    Where,
)
from clavilux.workflows.script.errors import LimitKind, where_of


def test_locations_use_one_based_ast_columns_and_keep_unknown_nodes_unlocated() -> None:
    expression = ast.parse("value + 2", mode="eval").body
    assert isinstance(expression, ast.BinOp)
    assert where_of(expression.right) == Where(1, 9)
    assert where_of(ast.Module(body=[], type_ignores=[])) == NOWHERE
    assert str(Where(3, 5)) == "line 3, column 5"
    assert str(Problem(Where(3, 5), "value is not defined.")) == (
        "line 3, column 5: value is not defined."
    )


def test_invalid_scripts_keep_all_problems_but_bound_the_report() -> None:
    problems = [Problem(Where(index, 1), "not there.") for index in range(1, 53)]
    error = ScriptInvalid(problems)
    problems.clear()
    assert len(error.problems) == 52
    assert str(error) == error.told()
    assert error.told().splitlines()[-1] == "… and 2 more problems."
    assert len(error.told(100).splitlines()) == 52
    assert error.told(0) == "… and 52 more problems."
    assert error.told(-2) == error.told(0)
    assert ScriptInvalid([]).told() == ""


def test_an_error_gets_its_first_location_and_never_loses_it() -> None:
    error = ScriptError("KeyError", "'x'")
    assert str(error) == "KeyError: 'x'"
    assert error.kind == "KeyError"
    assert error.message == "'x'"
    assert error.located(Where(12, 9)) is error
    assert str(error) == "line 12, column 9: KeyError: 'x'"
    assert error.located(Where(40, 1)).where == Where(12, 9)
    assert ScriptError("ValueError", "bad", Where(2, 1)).where == Where(2, 1)


def test_only_script_errors_are_catchable() -> None:
    assert frozenset(get_args(ErrorKind)) | {"Exception"} == CATCHABLE
    assert issubclass(ScriptError, Exception)
    assert not issubclass(ScriptLimit, Exception)


@pytest.mark.parametrize("kind", get_args(LimitKind))
def test_limits_name_the_bound_and_place(kind: LimitKind) -> None:
    error = ScriptLimit(kind, f"{kind} (32)", Where(4, 2))
    assert error.kind == kind
    assert error.where == Where(4, 2)
    assert str(error) == (
        f"line 4, column 2: the script went over a limit of the interpreter ({kind}): {kind} (32)"
    )

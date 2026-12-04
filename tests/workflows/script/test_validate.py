"""Scripts are checked completely before any agent is started."""

import ast
import sys
from collections.abc import Callable
from typing import cast

import pytest

from columbina.workflows.script import MAX_NESTING, MAX_SOURCE, ScriptInvalid, parsed
from columbina.workflows.script.syntax import (
    EXPRESSIONS,
    GLOBALS,
    OTHER_NODES,
    REFUSED_NAMES,
    STATEMENTS,
)

META = 'META = {"name": "test", "description": "Check a script."}\n'


def messages(body: str) -> list[str]:
    with pytest.raises(ScriptInvalid) as failure:
        parsed(META + body)
    return [problem.message for problem in failure.value.problems]


@pytest.mark.parametrize(
    "body",
    [
        "pass",
        "return",
        "return None",
        "x = y = 2\nx += 3\nreturn x",
        "x, (y, *z) = [1, [2, 3]]\nreturn z",
        "[x, y] = [1, 2]\nreturn x",
        "a, *[b, c] = [1, 2, 3]\nreturn a, b, c",
        "items = [1, 2]\nitems[0] = 3\nitems[0] += 2\ndel items[1]\nreturn items",
        "if args:\n    return 1\nelif args is None:\n    return 2\nelse:\n    return 3",
        "for x in args:\n    if x:\n        break\n    continue\nelse:\n    pass\nreturn x",
        "while args:\n    break\nelse:\n    pass",
        "assert args, 'missing'",
        "def f(a, /, b=1, *rest, c=2, **kw):\n    return a + b\nreturn f(*[1], **{})",
        "f = lambda a=1, *, b=2: a + b\nreturn f()",
        "async def f():\n    return await agent('x')\nreturn await f()",
        "return await agent('x')",
        "return await parallel([agent('x'), agent('y')])",
        "return await parallel((agent('x'),))",
        "return await pipeline(args, lambda x: agent(x))",
        "pending = agent('x')\ntask = start(pending)\nreturn await task",
        "try:\n    raise WorkflowError('wrong')\nexcept (WorkflowError, KeyError):\n    raise",
        "try:\n    pass\nexcept Exception:\n    pass\nelse:\n    return 1",
        "return [None, True, False, 3, 4.5, 'text']",
        "return [*[1, 2], 3], (*[1], 2), {'a': 1, **{'b': 2}}",
        "return not args, -3, +2, ~1",
        "return 1+2-3*4/5//6%7**8<<9>>10&11|12^13",
        "return args and 3 or 4",
        "return 3 if args else 4",
        "return 1 < 2 <= 3 == 3 != 4 > 2 >= 1",
        "return 1 in [1], 2 not in [1], args is None, args is not True, False is args",
        "return args.get('x'), args[0:4:2], args[:], args[1], args[::2]",
        "return [x for x in args if x]",
        "return {str(x): x for x in args}",
        "return (x for x in args)",
        "return [(y := x) for x in args], y",
        "return [await agent(x) for x in args]",
        "return f'{args!s:>10}'",
        "return f'{args!r} {args!a}'",
        "return f'{{literal}} {args}'",
        "return f\"{args['key']}\"",
        'return f"{args:{2}.{1}f}"',
        "phase('Find')\nlog('Begin')\nprint('x')\nreturn budget.remaining()",
        "_private = 1\nreturn _private",
        "open = lambda: 3\nreturn open()",
        "return later\nlater = 1",
        "return arg\ndef f(arg):\n    pass",
        "def f(x=await agent('x')):\n    return x\nreturn f()",
    ],
)
def test_every_allowed_language_form_parses(body: str) -> None:
    source = META + body
    script = parsed(source, path="workflow.py")
    assert script.source == source
    assert script.path == "workflow.py"
    assert script.meta.name == "test"
    assert isinstance(script.tree, ast.Module)


@pytest.mark.parametrize(
    ("body", "text"),
    [
        ("import os", "import is not there"),
        ("from os import path", "import is not there"),
        ("class C:\n    pass", "class is not there"),
        ("with args:\n    pass", "with is not there"),
        ("async with args:\n    pass", "with is not there"),
        ("async for x in args:\n    pass", "async for is not there"),
        ("global x", "global and nonlocal"),
        ("nonlocal x", "global and nonlocal"),
        ("yield 1", "generators are not there"),
        ("yield from args", "generators are not there"),
        ("match args:\n    case 1:\n        pass", "match is not there"),
        ("try:\n    pass\nfinally:\n    pass", "finally is not there"),
        ("try:\n    pass\nexcept:\n    pass", "without as"),
        ("try:\n    pass\nexcept Exception as e:\n    pass", "without as"),
        ("try:\n    pass\nexcept* Exception:\n    pass", "without as"),
        ("try:\n    pass\nexcept RuntimeError:\n    pass", "RuntimeError is no error"),
        ("try:\n    pass\nexcept args.error:\n    pass", "args.error is no error"),
        ("try:\n    pass\nexcept (Exception, (KeyError,)):\n    pass", "is no error"),
        ("raise", "raise WorkflowError"),
        ("raise args", "raise WorkflowError"),
        ("raise WorkflowError()", "raise WorkflowError"),
        ("raise WorkflowError('a', 'b')", "raise WorkflowError"),
        ("raise WorkflowError(*args)", "raise WorkflowError"),
        ("raise WorkflowError(message='x')", "raise WorkflowError"),
        ("raise WorkflowError('x') from None", "raise WorkflowError"),
        ("WorkflowError('x')", "only used in raise"),
        ("return WorkflowError", "only used in raise"),
        ("return str(a=1, a=2)", "keyword a is given more than once"),
        ("@args\ndef f():\n    pass", "annotations and decorators"),
        ("x: int = 1", "annotations and decorators"),
        ("def f(a: int) -> str:\n    pass", "annotations and decorators"),
        ("def f(*a: int, **kw: str):\n    pass", "annotations and decorators"),
        ("args.x = 1", "attributes to set"),
        ("args.x += 1", "attributes to set"),
        ("del args.x", "del removes an item"),
        ("del args", "del removes an item"),
        ("del (args[0], args[1])", "del removes an item"),
        ("return {1, 2}", "sets are not there"),
        ("return {x for x in args}", "sets are not there"),
        ("return b'bytes'", "bytes, complex"),
        ("return 1j", "bytes, complex"),
        ("return ...", "bytes, complex"),
        ("return args @ args", "operator @"),
        ("return args is 1", "is compares only"),
        ("return args is not 'x'", "is compares only"),
        ("def f():\n    return await agent('x')", "await only"),
        ("return lambda: await agent('x')", "await only"),
        ("break", "belong in a loop"),
        ("continue", "belong in a loop"),
        ("for x in args:\n    def f():\n        break", "belong in a loop"),
        ("for x in args:\n    pass\nelse:\n    continue", "belong in a loop"),
        ("try:\n    pass\nexcept Exception:\n    def f():\n        raise", "raise WorkflowError"),
        ("return never_bound", "never_bound is not defined"),
        ("agent('x')", "never awaited"),
        ("parallel([])", "never awaited"),
        ("pipeline([], str)", "never awaited"),
        ("workflow('x')", "never awaited"),
        ("async def f():\n    pass\nf()", "never awaited"),
        ("return await parallel([await agent('x')])", "without await"),
        ("return await parallel((await agent('x'),))", "without await"),
        ("return [x async for x in args]", "async for is not there"),
        ("a, *b, *c = args", "at most one starred"),
        ("*a = args", "assign to a name"),
        ("def f(x, x):\n    return x", "named more than once"),
    ],
)
def test_every_refused_form_says_what_to_write(body: str, text: str) -> None:
    assert any(text in message for message in messages(body))


@pytest.mark.parametrize("handler", ["WorkflowError", "(WorkflowError, KeyError)"])
def test_workflow_error_is_allowed_as_a_handler_type(handler: str) -> None:
    script = parsed(META + f"try:\n    raise WorkflowError('failure')\nexcept {handler}:\n    pass")
    assert isinstance(script.tree.body[-1], ast.Try)


@pytest.mark.parametrize(
    "body",
    [
        "try:\n    pass\nexcept WorkflowError:\n    return WorkflowError",
        "try:\n    pass\nexcept WorkflowError:\n    pass\nreturn WorkflowError",
        "try:\n    pass\nexcept WorkflowError:\n    def f():\n        return WorkflowError",
        "try:\n    pass\nexcept WorkflowError('failure'):\n    pass",
    ],
)
def test_workflow_error_handler_does_not_expose_an_exception_value(body: str) -> None:
    assert any("only used in raise" in message for message in messages(body))


@pytest.mark.parametrize("name", sorted(REFUSED_NAMES))
def test_unavailable_capabilities_have_their_specific_explanation(name: str) -> None:
    assert REFUSED_NAMES[name] in messages(f"return {name}")


def test_all_problems_are_located_and_reported_together() -> None:
    with pytest.raises(ScriptInvalid) as failure:
        parsed(META + "open('file')\n  \nif True:\n    agent('x')\n    return missing")
    problems = failure.value.problems
    assert len(problems) == 3
    assert [(problem.where.line, problem.where.column) for problem in problems] == [
        (2, 1),
        (5, 5),
        (6, 12),
    ]
    assert all(problem.message.endswith(".") for problem in problems)


def test_syntax_errors_stop_before_meta_or_other_checks() -> None:
    with pytest.raises(ScriptInvalid) as failure:
        parsed("return (", path="broken.py")
    assert len(failure.value.problems) == 1
    assert failure.value.problems[0].where.line == 1
    assert "never closed" in failure.value.problems[0].message


def test_meta_errors_and_language_errors_are_collected_together() -> None:
    with pytest.raises(ScriptInvalid) as failure:
        parsed("META = {'name': ''}\nreturn missing")
    assert len(failure.value.problems) == 3


def test_source_size_counts_utf8_bytes_and_accepts_the_exact_limit() -> None:
    source = META + "#" + "x" * (MAX_SOURCE - len(META.encode()) - 1)
    assert len(parsed(source).source.encode()) == MAX_SOURCE
    with pytest.raises(ScriptInvalid, match="longer than 256 KiB"):
        parsed(source + "x")
    with pytest.raises(ScriptInvalid, match="longer than 256 KiB"):
        parsed(META + "#" + "你" * (MAX_SOURCE // 3))


def test_surrogate_codepoints_are_reported_as_non_utf8() -> None:
    with pytest.raises(ScriptInvalid) as failure:
        parsed(META + "#\ud800")
    problem = failure.value.problems[0]
    assert (problem.where.line, problem.where.column) == (2, 2)
    assert problem.message == "the script is not UTF-8."


def test_static_nesting_counts_statements_and_expressions_together() -> None:
    assert parsed(META + "return " + "-" * (MAX_NESTING - 2) + "1")
    assert any(
        "more deeply than 48" in message
        for message in messages("return " + "-" * (MAX_NESTING - 1) + "1")
    )


def test_parser_recursion_is_a_located_script_problem(monkeypatch: pytest.MonkeyPatch) -> None:
    def recursion(*args: object, **kwargs: object) -> ast.Module:
        raise RecursionError("too deep")

    monkeypatch.setattr(ast, "parse", recursion)
    with pytest.raises(ScriptInvalid, match="nested more deeply than 48"):
        parsed(META)


def test_models_are_hints_in_source_order_without_duplicates() -> None:
    script = parsed(
        'META = {"name": "n", "description": "d", "phases": [ '
        '{"title": "A", "model": "m1"}, {"title": "B", "model": "m1"}]}\n'
        "a = await agent('a', model='m2', isolation='worktree')\n"
        "b = await agent('b', model='m1', isolation=None)\n"
        "return await agent('c', model=None)"
    )
    assert script.models == ("m1", "m2")
    assert script.isolates
    assert not script.dynamic_models
    assert not script.dynamic_isolation


@pytest.mark.parametrize(
    ("body", "models", "isolation"),
    [
        ("return await agent('x', model=args['model'])", True, False),
        ("return await agent('x', isolation=args['isolation'])", False, True),
        ("return await agent('x', **args)", True, True),
        ("run = agent\nreturn await run('x')", True, True),
        ("return await agent('x', label='x', isolation='other')", False, False),
        ("return len(args)", False, False),
        ("return args.get('model')", False, False),
    ],
)
def test_computed_arguments_and_callable_aliases_are_not_presented_as_known(
    body: str,
    models: bool,
    isolation: bool,
) -> None:
    script = parsed(META + body)
    assert script.dynamic_models is models
    assert script.dynamic_isolation is isolation


@pytest.mark.parametrize(
    "expression",
    [
        'f"{args["x"]}"',
        "f'''{1 # comment\n}'''",
        'f"{str(chr(92)) if True else "x"}"',
        "f\"{'a\\nb'}\"",
    ],
)
def test_fstrings_use_the_same_python_311_rule_on_both_versions(expression: str) -> None:
    assert any("f-string as Python 3.11" in message for message in messages("return " + expression))


@pytest.mark.skipif(sys.version_info < (3, 12), reason="3.11 refuses these in its parser")
def test_pep701_fields_are_refused_with_their_own_location() -> None:
    with pytest.raises(ScriptInvalid) as failure:
        parsed(META + 'return f"{args["x"]}"')
    problem = failure.value.problems[0]
    assert problem.where.line == 2
    assert problem.where.column > 1


def test_triple_quoted_fstrings_allow_newlines_inside_fields() -> None:
    script = parsed(META + "return f'''{(1 +\n2)}'''")
    assert script.meta.name == "test"


def test_all_public_syntax_tables_are_closed_sets() -> None:
    assert ast.Import not in STATEMENTS
    assert ast.Set not in EXPRESSIONS
    assert ast.MatMult not in OTHER_NODES
    assert "META" in GLOBALS
    assert set(REFUSED_NAMES).isdisjoint(GLOBALS)


def test_new_python_syntax_is_refused_before_execution() -> None:
    for body in ("type Alias = int", "def f[T](x):\n    return x"):
        with pytest.raises(ScriptInvalid):
            parsed(META + body)


def test_future_nodes_are_not_implicitly_accepted(monkeypatch: pytest.MonkeyPatch) -> None:
    class FutureNode(ast.stmt):
        pass

    original = ast.parse

    def future(*args: object, **kwargs: object) -> ast.Module:
        tree = original(META)
        tree.body.append(FutureNode())
        return tree

    monkeypatch.setattr(ast, "parse", future)
    with pytest.raises(ScriptInvalid, match="FutureNode is not there"):
        parsed(META)


def test_checker_handles_unlocated_constructs_and_invalid_targets(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    original: Callable[..., ast.Module] = ast.parse
    tree = original(META)
    tree.body.extend(
        [
            ast.Assign(targets=[ast.Constant(value=1)], value=ast.Constant(value=2)),
            ast.AugAssign(
                # Deliberately bypass the AST target type to exercise malformed input.
                target=cast(ast.Name, ast.Tuple(elts=[], ctx=ast.Store())),
                op=ast.Add(),
                value=ast.Constant(value=1),
            ),
            ast.Expr(value=ast.Starred(value=ast.Name(id="args", ctx=ast.Load()), ctx=ast.Load())),
            ast.Expr(
                value=ast.JoinedStr(
                    values=[
                        ast.FormattedValue(
                            value=ast.Name(id="args", ctx=ast.Load()),
                            conversion=-1,
                        )
                    ]
                )
            ),
        ]
    )

    def altered(*args: object, **kwargs: object) -> ast.Module:
        return tree

    monkeypatch.setattr(ast, "parse", altered)
    with pytest.raises(ScriptInvalid) as failure:
        parsed(META)
    assert any("assign to a name" in problem.message for problem in failure.value.problems)
    assert any("starred value belongs" in problem.message for problem in failure.value.problems)


def test_future_type_parameters_are_checked_even_if_a_parser_supplies_them(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    tree = ast.parse(META + "def f():\n    pass")
    monkeypatch.setattr(
        tree.body[1], "type_params", [ast.Name(id="T", ctx=ast.Load())], raising=False
    )

    def altered(*args: object, **kwargs: object) -> ast.Module:
        return tree

    monkeypatch.setattr(ast, "parse", altered)
    with pytest.raises(ScriptInvalid, match="type parameters are not there"):
        parsed(META)


def test_single_quoted_multiline_fields_are_checked_after_parsing(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    source = META + 'return f"{(\n1)}"'
    tree = ast.parse(META + 'return f"{1}"')
    returned = tree.body[-1]
    assert isinstance(returned, ast.Return)
    joined = returned.value
    assert isinstance(joined, ast.JoinedStr)
    joined.end_lineno = 3
    joined.end_col_offset = 4
    field = joined.values[0]
    assert isinstance(field, ast.FormattedValue)
    field.value.lineno = 2
    field.value.col_offset = 10
    field.value.end_lineno = 3
    field.value.end_col_offset = 2

    def altered(*args: object, **kwargs: object) -> ast.Module:
        return tree

    monkeypatch.setattr(ast, "parse", altered)
    with pytest.raises(ScriptInvalid, match=r"f-string as Python 3\.11"):
        parsed(source)


@pytest.mark.parametrize(
    "body",
    [
        "worktree('x')",
        "w = await worktree('x')\nmerge(w)",
        "w = await worktree('x')\nif args:\n    merge(w, into=w)",
        "async def merge(w):\n    return w\nmerge(1)",
    ],
)
def test_a_worktree_or_merge_that_is_never_awaited_is_refused(body: str) -> None:
    assert any("never awaited" in message for message in messages(body))


@pytest.mark.parametrize(
    "body",
    [
        "def merge(a, b):\n    return a + b\nmerge([1], [2])\nreturn 1",
        "def worktree(name):\n    return name\nworktree('x')\nreturn 1",
        "merge = log\nmerge('x')\nreturn 1",
        "def f(worktree):\n    worktree('x')\nreturn 1",
    ],
)
def test_a_function_of_the_scripts_own_named_worktree_or_merge_is_called_freely(
    body: str,
) -> None:
    assert parsed(META + body).meta.name == "test"


@pytest.mark.parametrize(
    ("body", "worktrees", "merges"),
    [
        ("return 1", False, False),
        ("return await agent('x', isolation='worktree')", False, False),
        ("return await worktree('x')", True, False),
        ("w = await worktree('x')\nreturn await merge(w)", True, True),
        ("w = await worktree('x')\nreturn await merge(w, into=w)", True, True),
        # Passed on as a value, or behind a nested workflow, it may still be called.
        ("make = worktree\nreturn 1", True, False),
        ("return [merge]", False, True),
        ("return await workflow('other')", True, True),
        # A function of the script's own with that name still shows: the hint errs toward telling.
        ("def merge(a):\n    return a\nreturn merge(1)", False, True),
    ],
)
def test_the_preview_hints_say_whether_a_script_may_make_or_merge_worktrees(
    body: str, worktrees: bool, merges: bool
) -> None:
    script = parsed(META + body)
    assert script.worktrees is worktrees
    assert script.merges is merges

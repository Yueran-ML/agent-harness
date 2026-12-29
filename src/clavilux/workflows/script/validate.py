"""Read the bounded Python subset without compiling or executing a script."""

import ast
import contextlib
import io
import re
import tokenize
from dataclasses import dataclass, replace
from typing import cast

from .errors import CATCHABLE, NOWHERE, Problem, ScriptInvalid, Where, where_of
from .meta import Meta, meta_of
from .methods import ATTRIBUTES, METHODS
from .syntax import EXPRESSIONS, GLOBALS, MAX_NESTING, OTHER_NODES, REFUSED_NAMES, STATEMENTS

MAX_SOURCE = 256 * 1024
_FSTRING = (
    "write this f-string as Python 3.11 reads it: use the other kind of quotes inside the "
    "braces, and no backslash or comment there."
)
_HANDLER = (
    "write except Exception: (or a name such as KeyError), without as: "
    "what an error says is in the log of the run."
)
_RAISE = 'raise WorkflowError("what went wrong").'
_ASYNC_CALLS = frozenset({"agent", "parallel", "pipeline", "workflow"})
_OWN_NAMES = frozenset({"worktree", "merge"})
"""Primitives whose names a script may give a function of its own: a bare call of that is right."""
_MAKES = frozenset({"worktree", "workflow"})
_MERGES = frozenset({"merge", "workflow"})
"""Names whose use may make worktrees, or merge them; a nested workflow may do either."""
_QUOTE = re.compile("^[rRuUbBfF]*('''|\"\"\"|'|\")")
_ALLOWED = STATEMENTS | EXPRESSIONS | OTHER_NODES
_REFUSED_NODES: dict[type[ast.AST], str] = {
    ast.Import: "import is not there: a workflow script has no modules. To read JSON use "
    "parse_json(text), to write it to_json(value).",
    ast.ImportFrom: "import is not there: a workflow script has no modules. To read JSON use "
    "parse_json(text), to write it to_json(value).",
    ast.ClassDef: "class is not there: use dicts for records and functions for behaviour.",
    ast.With: "with is not there.",
    ast.AsyncWith: "with is not there.",
    ast.AsyncFor: "async for is not there: await parallel([...]) or pipeline(...) instead.",
    ast.Global: "global and nonlocal are not there: return a value, or change a list or dict "
    "that the function was given.",
    ast.Nonlocal: "global and nonlocal are not there: return a value, or change a list or dict "
    "that the function was given.",
    ast.Yield: "generators are not there: build a list.",
    ast.YieldFrom: "generators are not there: build a list.",
    ast.Match: "match is not there: use if and elif.",
    ast.TryStar: _HANDLER,
    ast.AnnAssign: "annotations and decorators are not there.",
    ast.Set: REFUSED_NAMES["set"],
    ast.SetComp: REFUSED_NAMES["set"],
    ast.MatMult: "the operator @ is not there.",
}


@dataclass(frozen=True, slots=True, eq=False)
class Script:
    """Checked source, its syntax tree and hints for the consent preview."""

    source: str
    path: str
    tree: ast.Module
    meta: Meta
    models: tuple[str, ...]
    isolates: bool
    dynamic_models: bool = False
    dynamic_isolation: bool = False
    worktrees: bool = False
    merges: bool = False


@dataclass(frozen=True, slots=True)
class _Context:
    can_await: bool = True
    in_function: bool = False
    loops: int = 0
    handlers: int = 0
    handler_type: bool = False


_TOP = _Context()


def _identity_constant(node: ast.expr) -> bool:
    return isinstance(node, ast.Constant) and (node.value is None or type(node.value) is bool)


class _Check:
    def __init__(self, tree: ast.Module, source: str, meta: Meta | None) -> None:
        self.source = source
        self.problems: list[Problem] = []
        self.bound: set[str] = set()
        self.async_names: set[str] = set(_ASYNC_CALLS)
        self.models: list[str] = []
        self.isolates = False
        self.dynamic_models = False
        self.dynamic_isolation = False
        self.worktrees = False
        self.merges = False
        self.lines: list[str] | None = None
        self.found_comments: list[tuple[int, int]] | None = None
        self.commented: set[tuple[int, int]] = set()
        if meta is not None:
            for phase in meta.phases:
                if phase.model is not None and phase.model not in self.models:
                    self.models.append(phase.model)
        for node in ast.walk(tree):
            if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Store):
                self.bound.add(node.id)
            elif isinstance(node, ast.arg):
                self.bound.add(node.arg)
            elif isinstance(node, ast.FunctionDef | ast.AsyncFunctionDef):
                self.bound.add(node.name)
                if isinstance(node, ast.AsyncFunctionDef):
                    self.async_names.add(node.name)
        # A name the script binds itself is its own, unless it is an async def (added above).
        self.async_names |= _OWN_NAMES - self.bound

    def problem(self, node: ast.AST, message: str) -> None:
        self.problems.append(Problem(where_of(node), message))

    def target(self, node: ast.expr, *, sequence: bool = True, star: bool = False) -> None:
        if isinstance(node, ast.Name | ast.Subscript):
            return
        if isinstance(node, ast.Tuple | ast.List) and sequence:
            if sum(isinstance(item, ast.Starred) for item in node.elts) > 1:
                self.problem(node, "an assignment has at most one starred target at each level.")
            for item in node.elts:
                self.target(item, star=True)
        elif isinstance(node, ast.Starred) and star:
            self.target(node.value)
        elif isinstance(node, ast.Attribute):
            self.problem(node, "values have no attributes to set: use a dict.")
        else:
            self.problem(node, "assign to a name, an item, or a list or tuple of those.")

    def arguments(self, node: ast.arguments) -> None:
        args = [*node.posonlyargs, *node.args, *node.kwonlyargs]
        if node.vararg is not None:
            args.append(node.vararg)
        if node.kwarg is not None:
            args.append(node.kwarg)
        names: set[str] = set()
        for arg in args:
            if arg.annotation is not None:
                self.problem(arg, "annotations and decorators are not there.")
            if arg.arg in names:
                self.problem(arg, f"the parameter {arg.arg} is named more than once.")
            names.add(arg.arg)

    def handler(self, node: ast.ExceptHandler) -> None:
        if node.name is not None or node.type is None:
            self.problem(node, _HANDLER)
        if node.type is None:
            return
        kinds = node.type.elts if isinstance(node.type, ast.Tuple) else [node.type]
        for kind in kinds:
            if not isinstance(kind, ast.Name) or kind.id not in CATCHABLE:
                name = kind.id if isinstance(kind, ast.Name) else ast.unparse(kind)
                self.problem(
                    kind,
                    f"{name} is no error that a script can catch. It catches: "
                    f"{', '.join(sorted(CATCHABLE))}.",
                )

    def call(self, node: ast.Call, parent: ast.AST | None) -> None:
        keywords: set[str] = set()
        for keyword in node.keywords:
            if keyword.arg is not None:
                if keyword.arg in keywords:
                    self.problem(keyword, f"the keyword {keyword.arg} is given more than once.")
                keywords.add(keyword.arg)
        if not isinstance(node.func, ast.Name):
            return
        name = node.func.id
        if name == "WorkflowError" and not (isinstance(parent, ast.Raise) and parent.exc is node):
            self.problem(node, "WorkflowError is only used in raise: " + _RAISE)
        if name == "parallel" and node.args and isinstance(node.args[0], ast.List | ast.Tuple):
            for item in node.args[0].elts:
                if isinstance(item, ast.Await):
                    self.problem(
                        item, "parallel takes agent(...) without await: it awaits them together."
                    )
        if name != "agent":
            return
        for keyword in node.keywords:
            if keyword.arg is None:
                self.dynamic_models = self.dynamic_isolation = True
            elif keyword.arg == "model":
                if isinstance(keyword.value, ast.Constant) and isinstance(keyword.value.value, str):
                    if keyword.value.value not in self.models:
                        self.models.append(keyword.value.value)
                elif not (isinstance(keyword.value, ast.Constant) and keyword.value.value is None):
                    self.dynamic_models = True
            elif keyword.arg == "isolation":
                if isinstance(keyword.value, ast.Constant):
                    self.isolates |= keyword.value.value == "worktree"
                else:
                    self.dynamic_isolation = True

    def fstring(self, node: ast.JoinedStr) -> None:
        segment = ast.get_source_segment(self.source, node) or ""
        match = _QUOTE.match(segment)
        if match is None:
            return
        # With implicit concatenation only the token owning a field determines its quotes.
        tokens = list(tokenize.generate_tokens(io.StringIO(segment).readline))
        literals = [token for token in tokens if token.type == tokenize.STRING]
        if len(literals) > 1:
            return
        quote = match[1]
        fields = [value.value for value in node.values if isinstance(value, ast.FormattedValue)]
        for field in fields:
            text = ast.get_source_segment(self.source, field) or ""
            if (
                quote in text
                or "\\" in text
                or "#" in text
                or (len(quote) == 1 and ("\n" in text or "\r" in text))
            ):
                self.problem(field, _FSTRING)
                # A comment inside this field is told of with it.
                self.commented.update(
                    comment
                    for comment in self.comments()
                    if self.start(field) < comment < self.end(field)
                )
        # Python 3.12 reads a comment that follows the expression of a field, where no expression
        # holds it; Python 3.11 refuses it.
        for comment in self.comments():
            if self.start(node) < comment < self.end(node) and comment not in self.commented:
                self.commented.add(comment)
                before = [field for field in fields if self.start(field) < comment]
                self.problem(before[-1] if before else node, _FSTRING)

    def start(self, node: ast.expr) -> tuple[int, int]:
        """Where a node begins, as a line and the character column that tokens use."""
        return node.lineno, self.column(node.lineno, node.col_offset)

    def end(self, node: ast.expr) -> tuple[int, int]:
        """Where a node ends, as a line and the character column that tokens use."""
        line = node.end_lineno or node.lineno
        return line, self.column(line, node.end_col_offset or 0)

    def column(self, line: int, offset: int) -> int:
        """Turn the UTF-8 byte offset of a node into the character column that tokens use."""
        if self.lines is None:
            # Split as the tokenizer below reads the source.
            self.lines = io.StringIO(self.source).readlines()
        text = self.lines[line - 1] if 0 < line <= len(self.lines) else ""
        return len(text.encode("utf-8")[:offset].decode("utf-8", errors="ignore"))

    def comments(self) -> list[tuple[int, int]]:
        """Where each comment of the source begins, read once."""
        if self.found_comments is None:
            found: list[tuple[int, int]] = []
            # The parser read the source already; a tokenizer that disagrees keeps what it found.
            with contextlib.suppress(tokenize.TokenError, SyntaxError):
                found.extend(
                    token.start
                    for token in tokenize.generate_tokens(io.StringIO(self.source).readline)
                    if token.type == tokenize.COMMENT
                )
            self.found_comments = found
        return self.found_comments

    def check(self, node: ast.AST, context: _Context, parent: ast.AST | None) -> None:
        if isinstance(node, ast.Constant):
            if not isinstance(node.value, str | int | float | bool | type(None)):
                self.problem(node, "bytes, complex numbers and the ellipsis are not there.")
        elif isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load):
            if node.id not in self.bound and node.id not in GLOBALS and not context.handler_type:
                self.problem(node, REFUSED_NAMES.get(node.id, f"{node.id} is not defined."))
            if node.id == "agent" and not (isinstance(parent, ast.Call) and parent.func is node):
                # Passing the callable through a variable hides its eventual keyword arguments.
                self.dynamic_models = self.dynamic_isolation = True
            # Called or passed on as a value: either way the run may make or merge worktrees.
            self.worktrees |= node.id in _MAKES
            self.merges |= node.id in _MERGES
            if (
                node.id == "WorkflowError"
                and node.id not in self.bound
                and not context.handler_type
                and not (isinstance(parent, ast.Call) and parent.func is node)
            ):
                self.problem(node, "WorkflowError is only used in raise or except: " + _RAISE)
        elif isinstance(node, ast.Attribute) and isinstance(node.ctx, ast.Load):
            if not any(node.attr in table for table in (*METHODS.values(), *ATTRIBUTES.values())):
                self.problem(
                    node,
                    f'Unknown attribute {node.attr!r}. Use value["{node.attr}"] for a dict key.',
                )
        elif isinstance(node, ast.Assign):
            for target in node.targets:
                self.target(target)
        elif isinstance(node, ast.AugAssign):
            self.target(node.target, sequence=False)
        elif isinstance(node, ast.For | ast.comprehension):
            self.target(node.target)
            if isinstance(node, ast.comprehension) and node.is_async:
                self.problem(node.target, _REFUSED_NODES[ast.AsyncFor])
        elif isinstance(node, ast.Starred):
            if not isinstance(parent, ast.List | ast.Tuple | ast.Call):
                self.problem(node, "a starred value belongs in a call, list, tuple or assignment.")
        elif isinstance(node, ast.Delete):
            for target in node.targets:
                if not isinstance(target, ast.Subscript):
                    self.problem(target, "del removes an item: del items[i] or del table[key].")
                    if isinstance(target, ast.Attribute):
                        self.problem(target, "values have no attributes to set: use a dict.")
        elif isinstance(node, ast.Break | ast.Continue):
            if not context.loops:
                self.problem(node, "break and continue belong in a loop.")
        elif isinstance(node, ast.Await):
            if not context.can_await:
                self.problem(
                    node, "await only in async def or at the top level: make it async def."
                )
        elif isinstance(node, ast.Try):
            if node.finalbody:
                self.problem(
                    node,
                    "finally is not there: a stopped run stops at once and runs no code after it.",
                )
        elif isinstance(node, ast.ExceptHandler):
            self.handler(node)
        elif isinstance(node, ast.Raise):
            exc = node.exc
            valid = (
                isinstance(exc, ast.Call)
                and isinstance(exc.func, ast.Name)
                and exc.func.id == "WorkflowError"
                and len(exc.args) == 1
                and not isinstance(exc.args[0], ast.Starred)
                and not exc.keywords
            )
            if (
                node.cause is not None
                or (exc is None and not context.handlers)
                or (exc is not None and not valid)
            ):
                self.problem(node, _RAISE)
        elif isinstance(node, ast.FunctionDef | ast.AsyncFunctionDef):
            if node.decorator_list or node.returns is not None:
                self.problem(node, "annotations and decorators are not there.")
            if getattr(node, "type_params", ()):
                self.problem(node, "type parameters are not there.")
        elif isinstance(node, ast.arguments):
            self.arguments(node)
        elif isinstance(node, ast.Compare):
            left = node.left
            for op, right in zip(node.ops, node.comparators, strict=True):
                if isinstance(op, ast.Is | ast.IsNot) and not (
                    _identity_constant(left) or _identity_constant(right)
                ):
                    self.problem(node, "is compares only with None, True or False: use ==.")
                left = right
        elif isinstance(node, ast.Call):
            self.call(node, parent)
        elif isinstance(node, ast.JoinedStr):
            self.fstring(node)
        elif (
            isinstance(node, ast.Expr) or (isinstance(node, ast.Return) and not context.in_function)
        ) and isinstance(node.value, ast.Call):
            func = node.value.func
            if isinstance(func, ast.Name) and func.id in self.async_names:
                self.problem(
                    node,
                    f"the result of {func.id}(...) is never awaited, so it does not "
                    f"run: write await {func.id}(...), or hand it to parallel(...) "
                    "or start(...).",
                )

    def visit(
        self, node: ast.AST, depth: int = 0, context: _Context = _TOP, parent: ast.AST | None = None
    ) -> None:
        depth += isinstance(node, ast.stmt | ast.expr)
        if depth > MAX_NESTING:
            self.problem(node, f"this is nested more deeply than {MAX_NESTING} levels.")
            return
        if type(node) not in _ALLOWED:
            message = _REFUSED_NODES.get(type(node), f"{type(node).__name__} is not there.")
            self.problem(node if where_of(node) != NOWHERE or parent is None else parent, message)
            return
        self.check(node, context, parent)
        for field, value in ast.iter_fields(node):
            children: list[object] = (
                cast(list[object], value) if isinstance(value, list) else [value]
            )
            for child in children:
                if not isinstance(child, ast.AST):
                    continue
                following = context
                if isinstance(node, ast.FunctionDef | ast.AsyncFunctionDef | ast.Lambda):
                    if field == "body":
                        following = _Context(
                            can_await=isinstance(node, ast.AsyncFunctionDef), in_function=True
                        )
                elif isinstance(node, ast.For | ast.While) and field == "body":
                    following = replace(context, loops=context.loops + 1)
                elif isinstance(node, ast.ExceptHandler):
                    following = replace(
                        context, handlers=context.handlers + 1, handler_type=field == "type"
                    )
                self.visit(child, depth, following, node)


def parsed(source: str, *, path: str = "<script>") -> Script:
    """Read, check and return a script. Raises ScriptInvalid with every problem."""
    try:
        size = len(source.encode("utf-8"))
    except UnicodeEncodeError as error:
        prefix = source[: error.start]
        where = Where(prefix.count("\n") + 1, len(prefix.rsplit("\n", 1)[-1]) + 1)
        raise ScriptInvalid([Problem(where, "the script is not UTF-8.")]) from error
    if size > MAX_SOURCE:
        raise ScriptInvalid([Problem(NOWHERE, "the script is longer than 256 KiB.")])
    try:
        tree = ast.parse(source, filename=path, mode="exec", feature_version=(3, 11))
    except SyntaxError as error:
        message = error.msg
        if message.startswith("f-string"):
            message = _FSTRING
        raise ScriptInvalid(
            [Problem(Where(error.lineno or 0, error.offset or 0), message)]
        ) from error
    except RecursionError as error:
        raise ScriptInvalid(
            [Problem(NOWHERE, f"this is nested more deeply than {MAX_NESTING} levels.")]
        ) from error
    meta, problems = meta_of(tree, source)
    check = _Check(tree, source, meta)
    check.visit(tree)
    problems.extend(check.problems)
    if problems:
        problems.sort(key=lambda problem: (problem.where.line, problem.where.column))
        raise ScriptInvalid(problems)
    assert meta is not None
    return Script(
        source,
        path,
        tree,
        meta,
        tuple(check.models),
        check.isolates,
        check.dynamic_models,
        check.dynamic_isolation,
        check.worktrees,
        check.merges,
    )

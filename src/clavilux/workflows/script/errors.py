"""Problems found before a script starts, and errors raised while it runs."""

import ast
from collections.abc import Sequence
from dataclasses import dataclass
from typing import Literal


@dataclass(frozen=True, slots=True)
class Where:
    """A one-based source location, or zeros where no location is known."""

    line: int
    column: int

    def __str__(self) -> str:
        return f"line {self.line}, column {self.column}"


NOWHERE = Where(0, 0)


def where_of(node: ast.AST) -> Where:
    """Locate a parsed node without assigning a place to synthetic nodes."""
    line: int = getattr(node, "lineno", 0)
    return Where(line, getattr(node, "col_offset", -1) + 1)


@dataclass(frozen=True, slots=True)
class Problem:
    """One thing to put right before a script can run."""

    where: Where
    message: str

    def __str__(self) -> str:
        return f"{self.where}: {self.message}"


class ScriptInvalid(Exception):  # noqa: N818 - the public language API names this exception.
    """A script that cannot run, with every problem found in it."""

    problems: tuple[Problem, ...]

    def __init__(self, problems: Sequence[Problem]) -> None:
        self.problems = tuple(problems)
        super().__init__(self.told())

    def told(self, most: int = 50) -> str:
        """List at most this many problems and count those not shown."""
        most = max(0, most)
        lines = [f"- {problem}" for problem in self.problems[:most]]
        if len(self.problems) > most:
            lines.append(f"… and {len(self.problems) - most} more problems.")
        return "\n".join(lines)


ErrorKind = Literal[
    "WorkflowError",
    "BudgetExceeded",
    "KeyError",
    "IndexError",
    "ValueError",
    "TypeError",
    "ZeroDivisionError",
    "OverflowError",
    "AttributeError",
    "NameError",
    "AssertionError",
]
CATCHABLE: frozenset[str] = frozenset(
    {
        "Exception",
        "WorkflowError",
        "BudgetExceeded",
        "KeyError",
        "IndexError",
        "ValueError",
        "TypeError",
        "ZeroDivisionError",
        "OverflowError",
        "AttributeError",
        "NameError",
        "AssertionError",
    }
)


class ScriptError(Exception):
    """An error that a script can catch."""

    kind: ErrorKind
    message: str
    where: Where

    def __init__(self, kind: ErrorKind, message: str, where: Where = NOWHERE) -> None:
        self.kind = kind
        self.message = message
        self.where = where
        super().__init__(message)

    def located(self, where: Where) -> "ScriptError":
        """Keep the original location, or add the first place that knows it."""
        if self.where == NOWHERE:
            self.where = where
        return self

    def __str__(self) -> str:
        prefix = f"{self.where}: " if self.where != NOWHERE else ""
        return f"{prefix}{self.kind}: {self.message}"


LimitKind = Literal["steps", "depth", "string", "items", "digits", "allocation"]


class ScriptLimit(BaseException):
    """A limit of the interpreter was passed. No except of a script catches it."""

    kind: LimitKind
    where: Where

    def __init__(self, kind: LimitKind, message: str, where: Where) -> None:
        self.kind = kind
        self.where = where
        super().__init__(
            f"{where}: the script went over a limit of the interpreter ({kind}): {message}"
        )

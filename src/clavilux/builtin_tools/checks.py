"""Expectations stated before a command runs, checked without executing more code."""

import json
from decimal import Decimal, InvalidOperation
from typing import Annotated, Literal, NoReturn, Self

from pydantic import BaseModel, ConfigDict, Field, model_validator

_Fragment = Annotated[str, Field(min_length=1, max_length=2048)]


def _unique(pairs: list[tuple[str, object]]) -> dict[str, object]:
    fields = dict(pairs)
    if len(fields) != len(pairs):
        raise ValueError("Duplicate JSON key")
    return fields


def _invalid_number(_value: str) -> NoReturn:
    raise ValueError("Non-finite JSON number")


def _number(value: str) -> tuple[Decimal]:
    # Python compares True equal to 1. A JSON array is a list, never a tuple.
    return (Decimal(value),)


def _document(text: str) -> object:
    try:
        return json.loads(
            text,
            object_pairs_hook=_unique,
            parse_constant=_invalid_number,
            parse_int=_number,
            parse_float=_number,
        )
    except (ValueError, InvalidOperation, RecursionError):
        raise ValueError("Expected one valid JSON document with unique keys") from None


class OutputCheck(BaseModel):
    """Check the exit code and combined output. Fragments are literal. Line endings use LF."""

    model_config = ConfigDict(extra="forbid")
    exit_code: int = Field(default=0, strict=True)
    contains: tuple[_Fragment, ...] = Field(default=(), max_length=16)
    excludes: tuple[_Fragment, ...] = Field(default=(), max_length=16)
    equals: str | None = Field(default=None, max_length=4096)
    format: Literal["text", "json"] = Field(
        default="text",
        description="For json, give equals as JSON text. Ignores spacing and object key order.",
    )

    @model_validator(mode="after")
    def _valid_example(self) -> Self:
        if self.format == "json":
            if self.equals is None:
                raise ValueError("For json, supply equals with the expected document")
            _document(self.equals)
        return self

    def report(self, output: str, code: int | None, *, incomplete: bool) -> str:
        """Describe only the checks made. Never promote a partial match to a pass."""
        if code is None:
            return "[check incomplete: command did not finish]"
        if code != self.exit_code:
            return f"[check failed: expected exit {self.exit_code}, got {code}]"
        if incomplete:
            # The middle may even contain a marker inserted by the output limiter.
            return "[check incomplete: output truncated. Check a smaller result.]"
        text = output.replace("\r\n", "\n")
        if self.equals is not None:
            if self.format == "json":
                try:
                    if _document(text) != _document(self.equals):
                        return "[check failed: JSON differs from the expected document]"
                except (ValueError, RecursionError):
                    return "[check failed: could not compare as one JSON document with unique keys]"
            elif text != self.equals.replace("\r\n", "\n"):
                return "[check failed: output differs, including whitespace]"
        # Refer to the original arguments by position. Do not echo arbitrary text.
        for index, part in enumerate(self.contains, 1):
            if part.replace("\r\n", "\n") not in text:
                return f"[check failed: required fragment {index} missing]"
        for index, part in enumerate(self.excludes, 1):
            if part.replace("\r\n", "\n") in text:
                return f"[check failed: excluded fragment {index} present]"
        if self.equals is None and not self.contains and not self.excludes:
            return "[exit code matched. No output checked.]"
        return "[exit code and specified output checks passed]"

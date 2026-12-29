"""Bounds and locations for workflow runs, and the settings of the user that change them.

The settings file (``workflows.yml`` in the home of the program) is written by the
desktop's settings through its main process, or by hand. It is read once, when the
plugin is loaded: a change counts from the next start of the program. It may hold only
the keys of :data:`SETTINGS_KEYS`, each checked as the config checks it. A file that
cannot be read, or that holds anything else, keeps the plugin from loading, as a file of
rules of the user keeps the permissions from loading: limits that are not known are not
replaced by looser ones.
"""

import math
import re
from collections.abc import Callable, Mapping
from pathlib import Path
from typing import Literal, cast

from pydantic import BaseModel, Field, ValidationError, field_validator

from clavilux import plain_yaml
from clavilux.plain_yaml import PlainYamlError

__all__ = [
    "MAX_HEAVY",
    "MAX_SETTINGS_BYTES",
    "SETTINGS_KEYS",
    "SWITCHED_OFF",
    "Config",
    "quiet_minutes",
    "settled",
]

MAX_HEAVY = 64
"""How many patterns of heavy commands a config may name."""

_PATTERN_CHARACTERS = 200
"""How long one pattern of a heavy command may be."""

MAX_SETTINGS_BYTES = 64 * 1024
"""A settings file that is larger is not read."""

SWITCHED_OFF = "Workflows are switched off in the settings."
"""Why no workflow starts where the settings say ``enabled: false``: a call of the tool
(``WORKFLOW_OFF``) and a frontend's resume are told it alike."""

SETTINGS_KEYS = (
    "heavy",
    "quiet_hours",
    "caps",
    "task_caps",
    "fallback_tokens",
    "allowed_services",
    "guideline",
    "concurrent",
    "enabled",
    "keyword",
)
"""What a settings file may say: everything else of the config is the program's."""

_QUIET = re.compile(r"([01][0-9]|2[0-3]):([0-5][0-9])-([01][0-9]|2[0-3]):([0-5][0-9])")

_NOT_READ: dict[plain_yaml.Kind, str] = {
    "syntax": "it is not YAML that can be read",
    "depth": "it is nested too deeply",
    "value": "it gives a value that cannot be read",
    "alias": "it uses a value again by its name, which is not read here",
}
"""What is said of a settings file that cannot be read. Nothing of what it holds is repeated."""


def quiet_minutes(text: str) -> tuple[int, int]:
    """Read quiet hours written ``HH:MM-HH:MM`` as minutes after midnight, local time.

    The first minute is in the quiet hours and the last is not. A period whose end comes
    before its start goes on over midnight.

    Raises:
        ValueError: The text is not of that form, or begins where it ends.
    """
    found = _QUIET.fullmatch(text)
    if found is None:
        raise ValueError(
            f"quiet hours are written HH:MM-HH:MM in local time, such as 23:00-08:00, "
            f"and not {text!r}"
        )
    start_hour, start_minute, end_hour, end_minute = (int(part) for part in found.groups())
    start, end = start_hour * 60 + start_minute, end_hour * 60 + end_minute
    if start == end:
        raise ValueError(
            "quiet hours that end where they begin say nothing: leave them out, "
            "or give a period that ends at another time"
        )
    return start, end


class Config(BaseModel):
    """The workflow plugin's limits, independent of any running service."""

    home: Path
    saved: Path | None = None
    settings: Path | None = None
    background: bool = True
    approvals: Literal["ask", "never"] = "ask"
    consent: bool = True
    guideline: int = Field(default=10, ge=1)
    concurrent: int | None = Field(default=None, ge=1)
    concurrent_all: int = Field(default=32, ge=1)
    agents: int = Field(default=1000, ge=1)
    items: int = Field(default=4096, ge=1)
    agent_steps: int = Field(default=300, ge=1)
    agent_seconds: float = Field(default=4 * 3600, gt=0, allow_inf_nan=False)
    run_seconds: float = Field(default=12 * 3600, gt=0, allow_inf_nan=False)
    caps: dict[str, float] = Field(default_factory=lambda: {"USD": 20.0})
    task_caps: dict[str, float] = Field(default_factory=lambda: {"USD": 20.0})
    fallback_tokens: int = Field(default=1_000_000, ge=1)
    live_runs_per_parent: int = Field(default=2, ge=1)
    isolated_calls: int = Field(default=64, ge=1)
    kept_worktrees: int = Field(default=64, ge=1)
    min_free_bytes: int = Field(default=2 * 1024**3, ge=0)
    copied_bytes: int = Field(default=4 * 1024**3, ge=0)
    allowed_services: tuple[str, ...] = ()
    left_out: tuple[str, ...] = ("computer", "video_*", "photo_*")
    lsp: bool = False
    rate_wait_seconds: float = Field(default=1800, gt=0, allow_inf_nan=False)
    auto_continue_seconds: float = Field(default=6 * 3600, ge=0, allow_inf_nan=False)
    balance_seconds: float = Field(default=600, gt=0, allow_inf_nan=False)
    script_steps: int = Field(default=20_000_000, ge=1000)
    enabled: bool = True
    keyword: bool = True
    heavy: tuple[str, ...] = ()
    """Commands of the shell, as the rules of the shell write them, that run one at a time."""
    quiet_hours: str | None = None
    """``HH:MM-HH:MM`` in local time: no agent of a workflow begins in them."""

    @field_validator("home", "saved", "settings")
    @classmethod
    def _whole(cls, given: Path | None) -> Path | None:
        if given is not None and not given.is_absolute():
            raise ValueError(f"{given} does not begin at a root. Give the whole path")
        return given

    @field_validator("caps", "task_caps")
    @classmethod
    def _caps(cls, given: dict[str, float]) -> dict[str, float]:
        normalized: dict[str, float] = {}
        for key, amount in given.items():
            currency = key.strip().upper()
            if currency in normalized:
                raise ValueError(f"duplicate spending ceiling for {currency}")
            normalized[currency] = amount
            if not currency or not math.isfinite(amount) or amount < 0:
                raise ValueError("a spending cap needs a currency and a finite, nonnegative amount")
        return normalized

    @field_validator("heavy")
    @classmethod
    def _heavy(cls, given: tuple[str, ...]) -> tuple[str, ...]:
        if len(given) > MAX_HEAVY:
            raise ValueError(f"at most {MAX_HEAVY} heavy commands can be named")
        written = tuple(pattern.strip() for pattern in given)
        for pattern in written:
            if not pattern or len(pattern) > _PATTERN_CHARACTERS:
                raise ValueError(
                    f"a heavy command is a pattern of 1 to {_PATTERN_CHARACTERS} characters"
                )
            if not pattern.isprintable():
                raise ValueError("a heavy command is one line, without control characters")
        return written

    @field_validator("quiet_hours")
    @classmethod
    def _quiet(cls, given: str | None) -> str | None:
        if given is not None:
            quiet_minutes(given)
        return given


def _texts(value: object) -> bool:
    return isinstance(value, list) and all(
        isinstance(item, str) for item in cast("list[object]", value)
    )


def _amounts(value: object) -> bool:
    return isinstance(value, dict) and all(
        isinstance(currency, str) and _number(amount)
        for currency, amount in cast("dict[object, object]", value).items()
    )


def _number(value: object) -> bool:
    return isinstance(value, int | float) and not isinstance(value, bool)


def _whole_number(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool)


_KINDS: dict[str, tuple[Callable[[object], bool], str]] = {
    "heavy": (_texts, "a list of patterns of commands"),
    "quiet_hours": (lambda value: value is None or isinstance(value, str), "HH:MM-HH:MM or null"),
    "caps": (_amounts, "a mapping of currencies to amounts"),
    "task_caps": (_amounts, "a mapping of currencies to amounts"),
    "fallback_tokens": (_whole_number, "a whole number"),
    "allowed_services": (_texts, "a list of names of services"),
    "guideline": (_whole_number, "a whole number"),
    "concurrent": (lambda value: value is None or _whole_number(value), "a whole number or null"),
    "enabled": (lambda value: isinstance(value, bool), "true or false"),
    "keyword": (lambda value: isinstance(value, bool), "true or false"),
}
"""What each key of a settings file holds, as YAML gives it, and how that is said."""


def _given(held: Mapping[object, object], source: str) -> dict[str, object]:
    unknown = sorted(str(key) for key in held if key not in SETTINGS_KEYS)
    if unknown:
        raise ValueError(
            f"{source}: it holds {', '.join(unknown)}, and only {', '.join(SETTINGS_KEYS)} "
            "are settings of workflows"
        )
    given: dict[str, object] = {}
    for key, value in held.items():
        name = cast(str, key)
        fits, said = _KINDS[name]
        if not fits(value):
            raise ValueError(f"{source}: {name} has to be {said}")
        given[name] = tuple(cast("list[str]", value)) if isinstance(value, list) else value
    return given


def settled(config: Config) -> Config:
    """Return the config with the settings of the user's file over it.

    A file that is not there changes nothing, and neither does an empty one.

    Raises:
        ValueError: The file is there and cannot be read, or holds what is no setting
            of workflows, or a value that the config refuses. The message names the file
            and says what is wrong, without repeating what it holds.
    """
    path = config.settings
    if path is None:
        return config
    source = f"the settings of workflows in {path}"
    try:
        raw = path.read_bytes()
    except FileNotFoundError:
        return config
    except OSError as error:
        raise ValueError(f"{source} cannot be read: {error}") from error
    if len(raw) > MAX_SETTINGS_BYTES:
        raise ValueError(f"{source} are larger than {MAX_SETTINGS_BYTES // 1024} KiB")
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        raise ValueError(f"{source} are not text in UTF-8") from None
    try:
        held = plain_yaml.load(text)
    except PlainYamlError as error:
        where = "" if error.line is None else f" at line {error.line}"
        raise ValueError(f"{source}: {_NOT_READ[error.kind]}{where}") from None
    if held is None:
        return config
    if not isinstance(held, dict):
        raise ValueError(f"{source}: it has to hold a mapping of settings")
    given = _given(cast("dict[object, object]", held), source)
    try:
        return Config.model_validate({**dict(config), **given})
    except ValidationError as error:
        problems = "; ".join(
            f"{'.'.join(str(part) for part in problem['loc'])}: {problem['msg']}"
            for problem in error.errors()
        )
        raise ValueError(f"{source}: {problems}") from None

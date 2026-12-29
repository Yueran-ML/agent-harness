"""What workflow agents share on the machine: heavy commands, quiet hours and the user's settings.

Bounds in these tests that are guesses of the test, and no product limit:

======================  ==========  ===============================================
Name                    Value       Bounds
======================  ==========  ===============================================
GUARD_SECONDS           10          a broken rendezvous, not how fast anything is
BUSY_LIMIT              grace + 5   a tool limit long enough for the first command
SHORT_WAIT_COMMAND      4.95        leaves a heavy command 0.05 s to wait
SPARE_SECONDS           5.0         a wait long enough for the first command to end
======================  ==========  ===============================================

The grace is the shell's: the time a call has beyond its command to stop what the command
started, which a heavy command never spends on waiting.
"""

from __future__ import annotations

import asyncio
import json
from collections.abc import AsyncIterator
from contextlib import suppress
from dataclasses import dataclass, field
from datetime import datetime, timedelta
from pathlib import Path

import pytest
from pydantic import BaseModel, ValidationError

import clavilux.fs
import clavilux.sandbox
import clavilux.session
import clavilux.workflows
from clavilux.agent import Agent
from clavilux.builtin_tools.shell import (
    DEFAULT_SECONDS,
    GRACE_SECONDS,
    MAX_SECONDS,
    ShellArgs,
)
from clavilux.fs import FS, Access, locate
from clavilux.kernel import Context
from clavilux.llm import ToolCallBlock
from clavilux.permissions import PERMISSIONS
from clavilux.permissions.commands import split_bash
from clavilux.session import SESSIONS, Session
from clavilux.tools import Tool, ToolFailure, ToolOutcome, ToolRun
from clavilux.workflows import run as run_module
from clavilux.workflows.agents import BUSY, HEAVY_BUSY, HEAVY_WAIT, heavy_lock, is_heavy
from clavilux.workflows.config import (
    MAX_HEAVY,
    MAX_SETTINGS_BYTES,
    SETTINGS_KEYS,
    Config,
    quiet_minutes,
    settled,
)
from clavilux.workflows.events import WorkflowAgentEvent
from clavilux.workflows.pool import LOOK_AGAIN_SECONDS, QUIET_WAIT, AgentPool, QuietHours
from clavilux.workflows.tool import WorkflowArgs
from clavilux.workflows.types import AgentResult, Held
from support.loop import Harness
from support.workflows import FakeRunner
from workflows.test_agents import Bench, bench
from workflows.test_pool import ObservedContext, order
from workflows.test_run import Factory, until

GUARD_SECONDS = 10
BUSY_LIMIT = GRACE_SECONDS + 5.0
SHORT_WAIT_COMMAND = 4.95
SPARE_SECONDS = 5.0
DAY = datetime(2026, 12, 4)


def at(hour: int, minute: int, second: int = 0) -> datetime:
    return DAY.replace(hour=hour, minute=minute, second=second)


# Quiet hours as text


@pytest.mark.parametrize(
    ("text", "minutes"),
    [
        ("23:00-08:00", (1380, 480)),
        ("09:00-17:00", (540, 1020)),
        ("00:00-23:59", (0, 1439)),
        ("23:59-00:00", (1439, 0)),
        ("19:05-20:45", (1145, 1245)),
    ],
)
def test_quiet_hours_are_read_as_minutes_after_midnight(
    text: str, minutes: tuple[int, int]
) -> None:
    assert quiet_minutes(text) == minutes


@pytest.mark.parametrize(
    "text",
    [
        "",
        "9:00-17:00",
        "09:00-1700",
        "24:00-01:00",
        "09:60-10:00",
        "09:00-17:60",
        "09:00 - 17:00",
        " 09:00-17:00",
        "09:00-17:00\n",
        "09:00-17:00-18:00",
        "nine to five",
    ],
)
def test_quiet_hours_of_another_form_are_refused(text: str) -> None:
    with pytest.raises(ValueError, match="HH:MM-HH:MM in local time"):
        quiet_minutes(text)


@pytest.mark.parametrize("text", ["08:00-08:00", "00:00-00:00", "23:59-23:59"])
def test_quiet_hours_that_end_where_they_begin_are_refused(text: str) -> None:
    with pytest.raises(ValueError, match="end where they begin"):
        quiet_minutes(text)


def test_quiet_hours_read_the_local_time_of_the_wall_clock_by_default() -> None:
    quiet = QuietHours.of("23:00-08:00")
    assert quiet is not None
    before = datetime.now()
    seen = quiet.now()
    assert before <= seen <= datetime.now()
    assert seen.tzinfo is None


# The config


def test_the_config_names_no_heavy_command_quiet_hours_or_settings_file_by_default(
    tmp_path: Path,
) -> None:
    config = Config(home=tmp_path)
    assert config.heavy == ()
    assert config.quiet_hours is None
    assert config.settings is None


def test_heavy_patterns_are_kept_without_the_space_around_them(tmp_path: Path) -> None:
    config = Config(home=tmp_path, heavy=(" make * ", "cargo test*", "x" * 200))
    assert config.heavy == ("make *", "cargo test*", "x" * 200)


def test_as_many_heavy_patterns_as_the_bound_are_kept(tmp_path: Path) -> None:
    patterns = tuple(f"job{index}" for index in range(MAX_HEAVY))
    assert Config(home=tmp_path, heavy=patterns).heavy == patterns


def test_more_heavy_patterns_than_the_bound_are_refused(tmp_path: Path) -> None:
    patterns = tuple(f"job{index}" for index in range(MAX_HEAVY + 1))
    with pytest.raises(ValidationError, match=f"at most {MAX_HEAVY} heavy commands"):
        Config(home=tmp_path, heavy=patterns)


@pytest.mark.parametrize("pattern", ["", "   ", "x" * 201])
def test_a_heavy_pattern_has_one_to_two_hundred_characters(tmp_path: Path, pattern: str) -> None:
    with pytest.raises(ValidationError, match="pattern of 1 to 200 characters"):
        Config(home=tmp_path, heavy=("make", pattern))


@pytest.mark.parametrize("pattern", ["make\nrm -rf x", "make\tall", "make\x00"])
def test_a_heavy_pattern_is_one_line_without_control_characters(
    tmp_path: Path, pattern: str
) -> None:
    with pytest.raises(ValidationError, match="one line, without control characters"):
        Config(home=tmp_path, heavy=(pattern,))


def test_quiet_hours_of_the_config_are_checked_as_text(tmp_path: Path) -> None:
    assert Config(home=tmp_path, quiet_hours="23:00-08:00").quiet_hours == "23:00-08:00"
    with pytest.raises(ValidationError, match="HH:MM-HH:MM"):
        Config(home=tmp_path, quiet_hours="25:00-08:00")
    with pytest.raises(ValidationError, match="end where they begin"):
        Config(home=tmp_path, quiet_hours="08:00-08:00")


def test_the_settings_file_is_named_by_its_whole_path(tmp_path: Path) -> None:
    whole = tmp_path / "workflows.yml"
    assert Config(home=tmp_path, settings=whole).settings == whole
    with pytest.raises(ValidationError, match="does not begin at a root"):
        Config(home=tmp_path, settings=Path("workflows.yml"))


def test_a_settings_file_may_name_only_settings_of_the_user() -> None:
    assert set(SETTINGS_KEYS) <= set(Config.model_fields)
    assert len(set(SETTINGS_KEYS)) == len(SETTINGS_KEYS) == 10
    program = {
        "home",
        "saved",
        "settings",
        "background",
        "approvals",
        "consent",
        "left_out",
        "lsp",
        "script_steps",
    }
    assert not program & set(SETTINGS_KEYS)


# The settings file


def written(tmp_path: Path, text: str | bytes) -> Config:
    path = tmp_path / "home" / "workflows.yml"
    path.parent.mkdir(parents=True, exist_ok=True)
    if isinstance(text, str):
        path.write_text(text, encoding="utf-8", newline="\n")
    else:
        path.write_bytes(text)
    return Config(home=tmp_path / "home", settings=path)


def test_without_a_named_file_the_config_is_kept_as_it_is(tmp_path: Path) -> None:
    config = Config(home=tmp_path)
    assert settled(config) is config


def test_a_settings_file_that_is_not_there_changes_nothing(tmp_path: Path) -> None:
    config = Config(home=tmp_path, settings=tmp_path / "missing" / "workflows.yml")
    assert settled(config) is config


@pytest.mark.parametrize("text", ["", "\n\n", "# nothing set here\n", "---\n", "null\n"])
def test_an_empty_settings_file_changes_nothing(tmp_path: Path, text: str) -> None:
    config = written(tmp_path, text)
    assert settled(config) is config


def test_every_setting_of_the_file_is_taken_over_the_config(tmp_path: Path) -> None:
    config = written(
        tmp_path,
        "heavy: ['make *', ' cargo test* ']\n"
        "quiet_hours: '23:00-08:00'\n"
        "caps: {USD: 5, CNY: 30.5}\n"
        "task_caps: {USD: 2.5}\n"
        "fallback_tokens: 2000\n"
        "allowed_services: [deepseek, openai]\n"
        "guideline: 4\n"
        "concurrent: 3\n"
        "enabled: false\n"
        "keyword: false\n",
    )
    got = settled(config)
    assert got.heavy == ("make *", "cargo test*")
    assert got.quiet_hours == "23:00-08:00"
    assert got.caps == {"USD": 5.0, "CNY": 30.5}
    assert got.task_caps == {"USD": 2.5}
    assert got.fallback_tokens == 2000
    assert got.allowed_services == ("deepseek", "openai")
    assert got.guideline == 4
    assert got.concurrent == 3
    assert got.enabled is False
    assert got.keyword is False
    # What the file does not name stays as the program set it.
    assert got.home == config.home
    assert got.settings == config.settings
    assert got.agents == config.agents
    assert got.left_out == config.left_out


def test_a_setting_given_as_null_where_null_is_allowed_clears_it(tmp_path: Path) -> None:
    config = written(tmp_path, "quiet_hours: null\nconcurrent: null\n").model_copy(
        update={"quiet_hours": "23:00-08:00", "concurrent": 4}
    )
    got = settled(config)
    assert got.quiet_hours is None
    assert got.concurrent is None


def test_a_file_as_large_as_the_bound_is_read(tmp_path: Path) -> None:
    text = "#" * (MAX_SETTINGS_BYTES - len("\nguideline: 3\n")) + "\nguideline: 3\n"
    assert len(text.encode()) == MAX_SETTINGS_BYTES
    assert settled(written(tmp_path, text)).guideline == 3


def test_a_larger_file_is_not_read(tmp_path: Path) -> None:
    text = "#" * MAX_SETTINGS_BYTES + "\n"
    with pytest.raises(ValueError, match="larger than 64 KiB"):
        settled(written(tmp_path, text))


def test_a_file_that_cannot_be_read_keeps_the_settings_from_loading(tmp_path: Path) -> None:
    folder = tmp_path / "workflows.yml"
    folder.mkdir()
    with pytest.raises(ValueError, match="cannot be read"):
        settled(Config(home=tmp_path, settings=folder))


def test_a_file_that_is_no_text_in_utf8_is_refused(tmp_path: Path) -> None:
    with pytest.raises(ValueError, match="not text in UTF-8"):
        settled(written(tmp_path, b"guideline: \xff\xfe\n"))


@pytest.mark.parametrize(
    ("text", "said"),
    [
        ("heavy: [make\n", "not YAML that can be read at line"),
        ("heavy: &patterns [make]\nallowed_services: *patterns\n", "uses a value again"),
    ],
)
def test_a_file_that_is_no_plain_yaml_is_refused_without_repeating_it(
    tmp_path: Path, text: str, said: str
) -> None:
    with pytest.raises(ValueError, match=said) as caught:
        settled(written(tmp_path, text))
    assert "patterns" not in str(caught.value)
    assert "the settings of workflows in" in str(caught.value)


@pytest.mark.parametrize("text", ["- heavy\n", "'just text'\n", "3\n"])
def test_a_file_that_holds_no_mapping_is_refused(tmp_path: Path, text: str) -> None:
    with pytest.raises(ValueError, match="has to hold a mapping of settings"):
        settled(written(tmp_path, text))


@pytest.mark.parametrize(
    "key", ["home", "saved", "settings", "approvals", "consent", "agents", "left_out", "token"]
)
def test_a_file_that_names_anything_else_is_refused_and_never_loosens_a_cap(
    tmp_path: Path, key: str
) -> None:
    with pytest.raises(ValueError, match=f"it holds {key}, and only heavy, quiet_hours") as caught:
        settled(written(tmp_path, f"caps: {{USD: 1000}}\n{key}: sk-not-repeated\n"))
    assert "sk-not-repeated" not in str(caught.value)


@pytest.mark.parametrize(
    ("text", "said"),
    [
        ("heavy: make\n", "heavy has to be a list of patterns of commands"),
        ("heavy: [1]\n", "heavy has to be a list of patterns of commands"),
        ("heavy: {make: 1}\n", "heavy has to be a list of patterns of commands"),
        ("quiet_hours: 2300\n", "quiet_hours has to be HH:MM-HH:MM or null"),
        ("caps: [1]\n", "caps has to be a mapping of currencies to amounts"),
        ("caps: {USD: '5'}\n", "caps has to be a mapping of currencies to amounts"),
        ("caps: {USD: true}\n", "caps has to be a mapping of currencies to amounts"),
        ("caps: {1: 5}\n", "caps has to be a mapping of currencies to amounts"),
        ("task_caps: 5\n", "task_caps has to be a mapping of currencies to amounts"),
        ("fallback_tokens: 1.5\n", "fallback_tokens has to be a whole number"),
        ("fallback_tokens: true\n", "fallback_tokens has to be a whole number"),
        ("allowed_services: openai\n", "allowed_services has to be a list of names"),
        ("guideline: '3'\n", "guideline has to be a whole number"),
        ("concurrent: 2.0\n", "concurrent has to be a whole number or null"),
        ("concurrent: false\n", "concurrent has to be a whole number or null"),
        ("enabled: 1\n", "enabled has to be true or false"),
        ("keyword: 'true'\n", "keyword has to be true or false"),
        ("keyword: null\n", "keyword has to be true or false"),
    ],
)
def test_a_setting_of_the_wrong_kind_is_refused(tmp_path: Path, text: str, said: str) -> None:
    with pytest.raises(ValueError, match=said):
        settled(written(tmp_path, text))


@pytest.mark.parametrize(
    ("text", "said"),
    [
        ("guideline: 0\n", "guideline: "),
        ("concurrent: 0\n", "concurrent: "),
        ("fallback_tokens: 0\n", "fallback_tokens: "),
        ("caps: {USD: -1}\n", "caps: "),
        ("task_caps: {'': 1}\n", "task_caps: "),
        ("quiet_hours: '25:00-08:00'\n", "quiet_hours: "),
        ("quiet_hours: '08:00-08:00'\n", "quiet_hours: "),
        ("heavy: ['']\n", "heavy: "),
    ],
)
def test_a_value_that_the_config_refuses_keeps_the_settings_from_loading(
    tmp_path: Path, text: str, said: str
) -> None:
    with pytest.raises(ValueError, match="the settings of workflows in") as caught:
        settled(written(tmp_path, "caps: {USD: 1000}\n" + text))
    assert said in str(caught.value)


def test_the_plugin_does_not_load_over_a_settings_file_it_refuses(
    ctx: Context, tmp_path: Path
) -> None:
    config = written(tmp_path, "caps: {USD: 1000}\nguideline: 0\n")
    with pytest.raises(ValueError, match="guideline"):
        clavilux.workflows.apply(ctx, config)


# What the model cannot change


def test_a_call_of_the_workflow_tool_cannot_name_a_setting_of_the_user() -> None:
    assert not set(WorkflowArgs.model_fields) & {*SETTINGS_KEYS, "settings"}
    for key in (*SETTINGS_KEYS, "settings"):
        with pytest.raises(ValidationError, match="Extra inputs are not permitted"):
            WorkflowArgs.model_validate({"script": "return 1", key: None})


async def test_the_file_tools_of_an_agent_do_not_write_the_settings_file(
    ctx: Context, tmp_path: Path
) -> None:
    await ctx.plugin(clavilux.session, {"root": tmp_path / "sessions"})
    await ctx.plugin(clavilux.fs)
    await ctx.plugin(clavilux.sandbox, {"mode": "workspace-write"})
    fs = ctx.use(FS)
    # The home of the program in the working directory, as ~/.clavilux is for a session in ~.
    cwd = tmp_path / "user"
    (cwd / ".clavilux").mkdir(parents=True)
    session = ctx.use(SESSIONS).create(ctx, cwd)
    inside = Access(session, cwd, locate(cwd, ".clavilux/workflows.yml"), "write", "write")
    refusal = fs.judge(inside)
    assert refusal is not None
    assert refusal.code == "PROTECTED"
    # A home of its own, outside the working directory, is not written in this mode either.
    home = tmp_path / "elsewhere" / "workflows.yml"
    outside = Access(session, cwd, locate(cwd, str(home)), "write", "write")
    assert fs.judge(outside) is not None


# Quiet hours on the clock


@pytest.mark.parametrize(
    ("now", "left"),
    [
        (at(22, 59, 59), 0.0),
        (at(23, 0), 9 * 3600.0),
        (at(23, 0, 30), 9 * 3600.0 - 30),
        (at(0, 0), 8 * 3600.0),
        (at(1, 0), 7 * 3600.0),
        (at(7, 59), 60.0),
        (at(7, 59, 30), 30.0),
        (at(8, 0), 0.0),
        (at(12, 0), 0.0),
    ],
)
def test_quiet_hours_over_midnight_begin_on_their_first_minute_and_end_on_their_last(
    now: datetime, left: float
) -> None:
    quiet = QuietHours.of("23:00-08:00")
    assert quiet is not None
    assert quiet.left(now) == left


@pytest.mark.parametrize(
    ("now", "left"),
    [
        (at(8, 59, 59), 0.0),
        (at(9, 0), 8 * 3600.0),
        (at(16, 59), 60.0),
        (at(17, 0), 0.0),
        (at(23, 30), 0.0),
        (at(0, 0), 0.0),
    ],
)
def test_quiet_hours_within_a_day_hold_only_between_their_minutes(
    now: datetime, left: float
) -> None:
    quiet = QuietHours.of("09:00-17:00")
    assert quiet is not None
    assert quiet.left(now) == left


@pytest.mark.parametrize(
    ("text", "now", "left"),
    [
        ("23:59-00:00", at(23, 59), 60.0),
        ("23:59-00:00", at(0, 0), 0.0),
        ("00:00-23:59", at(23, 58, 59), 1.0),
        ("00:00-23:59", at(23, 59), 0.0),
    ],
)
def test_quiet_hours_at_the_edges_of_the_day(text: str, now: datetime, left: float) -> None:
    quiet = QuietHours.of(text)
    assert quiet is not None
    assert quiet.left(now) == left


def test_no_quiet_hours_are_none_and_others_are_refused() -> None:
    assert QuietHours.of(None) is None
    with pytest.raises(ValueError, match="HH:MM-HH:MM"):
        QuietHours.of("late")
    with pytest.raises(ValueError, match="end where they begin"):
        QuietHours.of("02:00-02:00")


@dataclass
class Night:
    """A wall clock that moves only when a sleep of the quiet hours is let go."""

    now_at: datetime
    slept: list[float] = field(default_factory=list[float])
    wake: asyncio.Event = field(default_factory=asyncio.Event)
    hold: bool = True

    def now(self) -> datetime:
        return self.now_at

    async def sleep(self, seconds: float) -> None:
        self.slept.append(seconds)
        if self.hold:
            await self.wake.wait()
            self.wake.clear()
        self.now_at += timedelta(seconds=seconds)

    def quiet(self, text: str = "23:00-08:00") -> QuietHours:
        quiet = QuietHours.of(text, now=self.now, sleep=self.sleep)
        assert quiet is not None
        return quiet


async def test_the_end_of_the_quiet_hours_is_awaited_by_reading_the_clock_again() -> None:
    night = Night(at(7, 57, 30), hold=False)
    await asyncio.wait_for(night.quiet().over(), GUARD_SECONDS)
    assert night.slept == [LOOK_AGAIN_SECONDS, LOOK_AGAIN_SECONDS, 30.0]
    assert night.now_at == at(8, 0)


async def test_outside_the_quiet_hours_nothing_is_awaited() -> None:
    night = Night(at(12, 0), hold=False)
    await asyncio.wait_for(night.quiet().over(), GUARD_SECONDS)
    assert night.slept == []


async def test_a_clock_set_forward_ends_the_wait_at_its_next_reading() -> None:
    night = Night(at(1, 0))
    waiting = asyncio.create_task(night.quiet().over())
    await until(lambda: night.slept == [LOOK_AGAIN_SECONDS])
    night.now_at = at(9, 0) - timedelta(seconds=LOOK_AGAIN_SECONDS)
    night.wake.set()
    await asyncio.wait_for(waiting, GUARD_SECONDS)
    assert night.slept == [LOOK_AGAIN_SECONDS]


def quiet_pool(
    ctx: Context, tmp_path: Path, quiet: QuietHours | None, places: asyncio.Semaphore
) -> tuple[AgentPool, ObservedContext, FakeRunner, dict[str, AgentResult]]:
    context = ObservedContext(ctx, tmp_path, 1)
    runner = FakeRunner()
    answers: dict[str, AgentResult] = {}
    failures: list[BaseException] = []

    def arrived(key: str, answer: AgentResult) -> None:
        answers[key] = answer

    pool = AgentPool(
        context, runner, places, arrived, changed=lambda: None, fatal=failures.append, quiet=quiet
    )
    return pool, context, runner, answers


async def test_no_agent_begins_in_the_quiet_hours_and_it_begins_once_they_end(
    ctx: Context, tmp_path: Path
) -> None:
    night = Night(at(7, 59))
    pool, context, runner, answers = quiet_pool(ctx, tmp_path, night.quiet(), asyncio.Semaphore(32))
    pool.submit(order(0))
    pool.submit(order(1))
    await until(lambda: night.slept == [60.0])
    assert context.waited == [("key-0", QUIET_WAIT)]
    assert runner.orders == []
    night.wake.set()
    assert await asyncio.wait_for(runner.entered.get(), GUARD_SECONDS) == order(0)
    assert context.waited == [("key-0", QUIET_WAIT), ("key-0", None)]
    runner.release("key-0")
    assert await asyncio.wait_for(runner.entered.get(), GUARD_SECONDS) == order(1)
    # The quiet hours are over for the next agent: it neither waits nor says so.
    assert context.waited == [("key-0", QUIET_WAIT), ("key-0", None)]
    assert night.slept == [60.0]
    runner.release("key-1")
    await until(lambda: len(answers) == 2)
    await pool.stop()


async def test_outside_the_quiet_hours_an_agent_begins_at_once(
    ctx: Context, tmp_path: Path
) -> None:
    night = Night(at(8, 0))
    pool, context, runner, _ = quiet_pool(ctx, tmp_path, night.quiet(), asyncio.Semaphore(32))
    pool.submit(order(0))
    assert await asyncio.wait_for(runner.entered.get(), GUARD_SECONDS) == order(0)
    assert context.waited == []
    assert night.slept == []
    await pool.stop()


@pytest.mark.parametrize("how", ["skip", "stop"])
async def test_an_agent_that_waits_for_the_quiet_hours_can_be_dropped(
    ctx: Context, tmp_path: Path, how: str
) -> None:
    night = Night(at(23, 30))
    places = asyncio.Semaphore(1)
    pool, context, runner, answers = quiet_pool(ctx, tmp_path, night.quiet(), places)
    pool.submit(order(0))
    await until(lambda: night.slept == [60.0])
    if how == "skip":
        pool.skip("key-0")
        await until(lambda: "key-0" in answers)
        assert answers["key-0"].outcome == "skipped"
        # The answer comes at once; the wait is cancelled, and says so, on the next turn.
        await until(lambda: len(context.waited) == 2)
    else:
        await asyncio.wait_for(pool.stop(), GUARD_SECONDS)
    assert context.waited == [("key-0", QUIET_WAIT), ("key-0", None)]
    assert runner.orders == []
    # The wait took no place of the process.
    await asyncio.wait_for(places.acquire(), GUARD_SECONDS)
    places.release()
    if how == "skip":
        await pool.stop()


@pytest.fixture
async def factory(ctx: Context, tmp_path: Path) -> AsyncIterator[Factory]:
    made = Factory(ctx, tmp_path)
    yield made
    await made.dispose()


async def test_a_run_in_the_quiet_hours_shows_the_wait_on_the_row_of_its_agent(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    night = Night(at(7, 59))

    class Clocked:
        @staticmethod
        def of(text: str | None) -> QuietHours | None:
            return QuietHours.of(text, now=night.now, sleep=night.sleep)

    monkeypatch.setattr(run_module, "QuietHours", Clocked)
    factory.config = Config(home=factory.path / "home", quiet_hours="23:00-08:00")
    runner = FakeRunner()
    run = factory.make("return await agent('work')", runner=runner)
    run.begin()
    await until(lambda: any(row.why == QUIET_WAIT for row in run.rows()))
    assert runner.orders == []
    night.wake.set()
    await until(lambda: len(runner.orders) == 1)
    assert all(row.why is None for row in run.rows())
    runner.release(runner.orders[0].key)
    assert (await factory.finish(run)).status == "completed"


# The clock of a run in the quiet hours (the factory's run may take 120 s)

NIGHT = timedelta(hours=9)
"""How long the quiet hours of 23:00-08:00 are."""

ONE_AND_THEN_TWO = (
    "one = start(agent('one'))\nawait agent('gate')\nawait agent('two')\nreturn await one\n"
)
"""Agent one works on while gate ends and two, issued after it, waits to begin."""


def quiet_runs(factory: Factory, monkeypatch: pytest.MonkeyPatch, night: Night) -> None:
    class Clocked:
        @staticmethod
        def of(text: str | None) -> QuietHours | None:
            return QuietHours.of(text, now=night.now, sleep=night.sleep)

    monkeypatch.setattr(run_module, "QuietHours", Clocked)
    factory.config = Config(home=factory.path / "home", quiet_hours="23:00-08:00")


def key_of(runner: FakeRunner, prompt: str) -> str:
    return next(order.key for order in runner.orders if order.prompt == prompt)


def morning(night: Night) -> None:
    """Let the quiet hours end at the next reading of the clock."""
    night.now_at = at(23, 0) + NIGHT - timedelta(seconds=LOOK_AGAIN_SECONDS)
    night.wake.set()


async def test_a_night_of_quiet_hours_longer_than_a_run_may_take_is_not_counted_against_it(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    night = Night(at(23, 0))
    quiet_runs(factory, monkeypatch, night)
    runner = FakeRunner()
    run = factory.make("return await agent('work')", runner=runner)
    run.begin()
    await until(lambda: any(row.why == QUIET_WAIT for row in run.rows()))
    factory.clock.advance(int(NIGHT.total_seconds() * 1000))
    run.phase("in the night")
    await asyncio.sleep(0)
    assert run.status == "running"
    morning(night)
    await until(lambda: len(runner.orders) == 1)
    assert run.status == "running"
    # From the morning on the clock counts again, and the run has all of its time.
    factory.clock.advance(119_000)
    run.phase("in the morning")
    await asyncio.sleep(0)
    assert run.status == "running"
    runner.release(runner.orders[0].key)
    assert (await factory.finish(run)).status == "completed"


async def test_the_clock_of_a_run_goes_on_in_the_quiet_hours_while_an_agent_of_it_works(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    night = Night(at(22, 59))
    quiet_runs(factory, monkeypatch, night)
    runner = FakeRunner()
    run = factory.make(ONE_AND_THEN_TWO, runner=runner)
    run.begin()
    await until(lambda: {order.prompt for order in runner.orders} == {"one", "gate"})
    night.now_at = at(23, 0)
    runner.release(key_of(runner, "gate"))
    await until(lambda: any(row.why == QUIET_WAIT for row in run.rows()))
    for _ in range(12):
        factory.clock.advance(10000)
        run.phase("working")
    factory.clock.advance(1000)
    run.phase("past the time")
    end = await factory.finish(run)
    assert end.status == "failed"
    assert "longer than 120" in (end.detail or "")
    assert sorted(order.prompt for order in runner.orders) == ["gate", "one"]


async def test_the_clock_of_a_run_stops_when_its_last_working_agent_ends_in_the_quiet_hours(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    night = Night(at(22, 59))
    quiet_runs(factory, monkeypatch, night)
    runner = FakeRunner()
    run = factory.make(ONE_AND_THEN_TWO, runner=runner)
    run.begin()
    await until(lambda: {order.prompt for order in runner.orders} == {"one", "gate"})
    night.now_at = at(23, 0)
    runner.release(key_of(runner, "gate"))
    await until(lambda: any(row.why == QUIET_WAIT for row in run.rows()))
    # Counted: one works.
    for _ in range(10):
        factory.clock.advance(10000)
        run.phase("working")
    runner.release(key_of(runner, "one"))
    # The run is told so once the task of one is over, which nothing else shows.
    await until(lambda: run._resting)  # pyright: ignore[reportPrivateUsage]
    # Not counted: the night, had it been, would end the run before two begins.
    factory.clock.advance(int(NIGHT.total_seconds() * 1000))
    run.phase("in the night")
    await asyncio.sleep(0)
    assert run.status == "running"
    morning(night)
    await until(lambda: len(runner.orders) == 3)
    # Counted again: two works, and with the 100 s before the night the run is out of time.
    for _ in range(3):
        factory.clock.advance(7000)
        run.phase("working")
    run.phase("in the morning")
    end = await factory.finish(run)
    assert end.status == "failed"
    assert "longer than 120" in (end.detail or "")


# What a row says of a wait on the machine


async def running_agent(factory: Factory) -> tuple[run_module.Run, FakeRunner, str]:
    runner = FakeRunner()
    run = factory.make("return await agent('work')", runner=runner)
    run.begin()
    await until(lambda: len(runner.orders) == 1)
    key = runner.orders[0].key
    await until(lambda: run.rows()[0].state == "running")
    return run, runner, key


async def test_a_wait_on_the_machine_shows_on_the_row_until_it_ends(factory: Factory) -> None:
    run, runner, key = await running_agent(factory)
    told = len(factory.changed)
    run.waits(key, HEAVY_WAIT)
    assert run.rows()[0].why == HEAVY_WAIT
    assert run.rows()[0].state == "running"
    assert len(factory.changed) > told
    run.waits(key, QUIET_WAIT)
    assert run.rows()[0].why == QUIET_WAIT
    run.waits(key, None)
    assert run.rows()[0].why is None
    run.waits(key, None)
    assert run.rows()[0].why is None
    runner.release(key)
    assert (await factory.finish(run)).status == "completed"


async def test_a_wait_of_no_agent_of_the_run_shows_nothing(factory: Factory) -> None:
    run, runner, key = await running_agent(factory)
    before = run.rows()
    run.waits("no-such-agent", HEAVY_WAIT)
    run.waits("no-such-agent", None)
    assert run.rows() == before
    runner.release(key)
    assert (await factory.finish(run)).status == "completed"


async def test_a_hold_keeps_its_reason_and_the_wait_shows_again_when_the_run_goes_on(
    factory: Factory,
) -> None:
    run, runner, key = await running_agent(factory)
    run.waits(key, HEAVY_WAIT)
    holding = asyncio.create_task(run.hold(key, Held("rate", "p", "slow down", None)))
    await until(lambda: run.rows()[0].state == "held")
    assert run.rows()[0].why == "slow down"
    run.waits(key, HEAVY_WAIT)
    assert run.rows()[0].why == "slow down"
    run.proceed()
    await asyncio.wait_for(holding, GUARD_SECONDS)
    assert run.rows()[0].state == "running"
    assert run.rows()[0].why == HEAVY_WAIT
    run.waits(key, None)
    assert run.rows()[0].why is None
    runner.release(key)
    assert (await factory.finish(run)).status == "completed"


async def test_a_wait_that_ends_during_a_hold_leaves_the_reason_of_the_hold(
    factory: Factory,
) -> None:
    run, runner, key = await running_agent(factory)
    run.waits(key, HEAVY_WAIT)
    holding = asyncio.create_task(run.hold(key, Held("rate", "p", "slow down", None)))
    await until(lambda: run.rows()[0].state == "held")
    run.waits(key, None)
    assert run.rows()[0].why == "slow down"
    run.proceed()
    await asyncio.wait_for(holding, GUARD_SECONDS)
    assert run.rows()[0].why is None
    runner.release(key)
    assert (await factory.finish(run)).status == "completed"


# The row of a running agent says something of its own; nothing in the run writes such words
# yet, so the test puts them there.
BEFORE = "reading the plan"


async def test_a_wait_gives_the_row_back_what_it_said_before_the_wait(factory: Factory) -> None:
    run, runner, key = await running_agent(factory)
    run._row(key, why=BEFORE)  # pyright: ignore[reportPrivateUsage]
    run.waits(key, HEAVY_WAIT)
    assert run.rows()[0].why == HEAVY_WAIT
    run.waits(key, QUIET_WAIT)
    assert run.rows()[0].why == QUIET_WAIT
    run.waits(key, None)
    assert run.rows()[0].why == BEFORE
    run.waits(key, None)
    assert run.rows()[0].why == BEFORE
    runner.release(key)
    assert (await factory.finish(run)).status == "completed"


async def test_a_wait_that_goes_on_over_a_hold_gives_the_row_back_what_it_said_before(
    factory: Factory,
) -> None:
    run, runner, key = await running_agent(factory)
    run._row(key, why=BEFORE)  # pyright: ignore[reportPrivateUsage]
    run.waits(key, HEAVY_WAIT)
    holding = asyncio.create_task(run.hold(key, Held("rate", "p", "slow down", None)))
    await until(lambda: run.rows()[0].state == "held")
    run.waits(key, QUIET_WAIT)
    assert run.rows()[0].why == "slow down"
    run.proceed()
    await asyncio.wait_for(holding, GUARD_SECONDS)
    assert run.rows()[0].why == QUIET_WAIT
    run.waits(key, None)
    assert run.rows()[0].why == BEFORE
    runner.release(key)
    assert (await factory.finish(run)).status == "completed"


async def test_an_ended_agent_shows_no_wait(factory: Factory) -> None:
    run, runner, key = await running_agent(factory)
    runner.release(key)
    assert (await factory.finish(run)).status == "completed"
    why = run.rows()[0].why
    run.waits(key, HEAVY_WAIT)
    assert run.rows()[0].why == why


# Heavy commands


def test_a_heavy_pattern_speaks_about_the_whole_line_as_a_rule_of_the_shell_does() -> None:
    patterns = ("make *", "cargo test*")
    assert is_heavy(patterns, "bash", "make all", None)
    assert is_heavy(patterns, "bash", "cargo test --workspace", None)
    assert is_heavy(patterns, "bash", "  make all  ", None)
    assert not is_heavy(patterns, "bash", "ls", None)
    assert not is_heavy(patterns, "bash", "cmake .", None)
    assert not is_heavy((), "bash", "make all", split_bash)


def test_a_heavy_pattern_speaks_about_each_simple_command_of_a_line() -> None:
    patterns = ("make *",)
    assert not is_heavy(patterns, "bash", "cd src && make all", None)
    assert is_heavy(patterns, "bash", "cd src && make all", split_bash)
    assert is_heavy(patterns, "bash", "echo start; make test | tee log", split_bash)
    assert not is_heavy(patterns, "bash", "cd src && ls", split_bash)


def test_one_heavy_lock_serves_every_agent_of_an_event_loop() -> None:
    async def taken() -> tuple[asyncio.Lock, asyncio.Lock]:
        return heavy_lock(), heavy_lock()

    first, again = asyncio.run(taken())
    assert first is again
    other, _ = asyncio.run(taken())
    assert other is not first
    with pytest.raises(RuntimeError):
        heavy_lock()


class Commands:
    """A tool that takes the arguments of the shell and runs until the test lets it end."""

    def __init__(self) -> None:
        self.inside = 0
        self.most = 0
        self.entered: asyncio.Queue[str] = asyncio.Queue()
        self.go: dict[str, asyncio.Event] = {}

    async def execute(self, args: ShellArgs, run: ToolRun) -> str:
        self.inside += 1
        self.most = max(self.most, self.inside)
        self.entered.put_nowait(run.call_id)
        try:
            await self.go.setdefault(run.call_id, asyncio.Event()).wait()
            if args.command.endswith("fails"):
                raise ToolFailure("it failed", code="IT_FAILED")
            return args.command
        finally:
            self.inside -= 1

    def let_go(self, call_id: str) -> None:
        self.go.setdefault(call_id, asyncio.Event()).set()

    async def next(self) -> str:
        return await asyncio.wait_for(self.entered.get(), GUARD_SECONDS)


@dataclass
class Machine:
    made: Bench
    commands: Commands
    agents: dict[str, Agent]

    @property
    def harness(self) -> Harness:
        return self.made.harness

    async def owned(self, key: str) -> Session:
        agent = await self.harness.agent(session_id=f"session-{key}")
        agent.session.append(
            WorkflowAgentEvent(run_id=self.made.run.id, key=key, label=key, phase=None)
        )
        self.agents[key] = agent
        return agent.session

    async def stranger(self) -> Session:
        agent = await self.harness.agent(session_id="session-stranger")
        return agent.session

    def call(
        self, session: Session, call_id: str, command: str, seconds: float | None = None
    ) -> asyncio.Task[ToolOutcome]:
        given: dict[str, object] = {"command": command}
        if seconds is not None:
            given["timeout_seconds"] = seconds
        asked = ToolCallBlock(call_id=call_id, name="bash", arguments=json.dumps(given))
        run = ToolRun(call_id, self.harness.cwd, session)
        return asyncio.create_task(self.harness.tools.run(self.harness.ctx, asked, run))


async def machine(
    harness: Harness,
    heavy: tuple[str, ...] = ("make *",),
    *,
    limit: float | None = None,
    policies: bool = False,
) -> Machine:
    config = Config(home=harness.cwd / "workflow-home", heavy=heavy)
    made = await bench(harness, config=config, policies=policies)
    commands = Commands()
    harness.tools.add(
        harness.ctx,
        Tool(
            name="bash",
            description="Run a command.",
            parameters=ShellArgs,
            execute=commands.execute,
            timeout_seconds=limit,
        ),
    )
    return Machine(made, commands, {})


async def test_two_agents_never_run_heavy_commands_at_once(harness: Harness) -> None:
    m = await machine(harness)
    first = m.call(await m.owned("key-1"), "c1", "make all")
    assert await m.commands.next() == "c1"
    assert m.made.run.waited == []
    second = m.call(await m.owned("key-2"), "c2", "make test")
    await until(lambda: m.made.run.waited == [("key-2", HEAVY_WAIT)])
    assert m.commands.entered.empty()
    assert m.commands.inside == 1
    m.commands.let_go("c1")
    assert (await asyncio.wait_for(first, GUARD_SECONDS)).text == "make all"
    assert await m.commands.next() == "c2"
    assert m.made.run.waited == [("key-2", HEAVY_WAIT), ("key-2", None)]
    m.commands.let_go("c2")
    outcome = await asyncio.wait_for(second, GUARD_SECONDS)
    assert outcome.error is None
    assert outcome.text == "make test"
    assert m.commands.most == 1
    assert not heavy_lock().locked()


async def test_a_heavy_command_that_fails_gives_the_lock_back(harness: Harness) -> None:
    m = await machine(harness)
    first = m.call(await m.owned("key-1"), "c1", "make fails")
    assert await m.commands.next() == "c1"
    second = m.call(await m.owned("key-2"), "c2", "make test")
    await until(lambda: m.made.run.waited == [("key-2", HEAVY_WAIT)])
    m.commands.let_go("c1")
    failed = await asyncio.wait_for(first, GUARD_SECONDS)
    assert failed.error is not None
    assert failed.error.code == "IT_FAILED"
    assert await m.commands.next() == "c2"
    m.commands.let_go("c2")
    assert (await asyncio.wait_for(second, GUARD_SECONDS)).error is None
    assert not heavy_lock().locked()


async def test_a_stopped_heavy_command_gives_the_lock_back(harness: Harness) -> None:
    m = await machine(harness)
    first = m.call(await m.owned("key-1"), "c1", "make all")
    assert await m.commands.next() == "c1"
    second = m.call(await m.owned("key-2"), "c2", "make test")
    await until(lambda: m.made.run.waited == [("key-2", HEAVY_WAIT)])
    first.cancel()
    with suppress(asyncio.CancelledError):
        await asyncio.wait_for(first, GUARD_SECONDS)
    assert await m.commands.next() == "c2"
    m.commands.let_go("c2")
    assert (await asyncio.wait_for(second, GUARD_SECONDS)).error is None
    assert not heavy_lock().locked()


async def test_a_command_stopped_while_it_waits_never_holds_the_lock(harness: Harness) -> None:
    m = await machine(harness)
    first = m.call(await m.owned("key-1"), "c1", "make all")
    assert await m.commands.next() == "c1"
    second = m.call(await m.owned("key-2"), "c2", "make test")
    await until(lambda: m.made.run.waited == [("key-2", HEAVY_WAIT)])
    second.cancel()
    with suppress(asyncio.CancelledError):
        await asyncio.wait_for(second, GUARD_SECONDS)
    assert m.made.run.waited == [("key-2", HEAVY_WAIT), ("key-2", None)]
    m.commands.let_go("c1")
    assert (await asyncio.wait_for(first, GUARD_SECONDS)).error is None
    assert not heavy_lock().locked()
    third = m.call(m.agents["key-2"].session, "c3", "make again")
    assert await m.commands.next() == "c3"
    m.commands.let_go("c3")
    assert (await asyncio.wait_for(third, GUARD_SECONDS)).error is None
    assert m.commands.entered.empty()
    assert not heavy_lock().locked()


@pytest.mark.parametrize("command", ["ls", "cmake ."])
async def test_a_command_that_is_not_heavy_runs_beside_a_heavy_one(
    harness: Harness, command: str
) -> None:
    m = await machine(harness)
    first = m.call(await m.owned("key-1"), "c1", "make all")
    assert await m.commands.next() == "c1"
    light = m.call(await m.owned("key-2"), "c2", command)
    assert await m.commands.next() == "c2"
    assert m.commands.inside == 2
    assert m.made.run.waited == []
    for call_id in ("c1", "c2"):
        m.commands.let_go(call_id)
    await asyncio.wait_for(asyncio.gather(first, light), GUARD_SECONDS)


async def test_without_heavy_patterns_every_command_runs_at_once(harness: Harness) -> None:
    m = await machine(harness, heavy=())
    first = m.call(await m.owned("key-1"), "c1", "make all")
    second = m.call(await m.owned("key-2"), "c2", "make all")
    assert {await m.commands.next(), await m.commands.next()} == {"c1", "c2"}
    assert m.commands.inside == 2
    for call_id in ("c1", "c2"):
        m.commands.let_go(call_id)
    await asyncio.wait_for(asyncio.gather(first, second), GUARD_SECONDS)
    assert m.made.run.waited == []


async def test_a_command_of_a_session_of_no_workflow_takes_no_lock(harness: Harness) -> None:
    m = await machine(harness)
    first = m.call(await m.owned("key-1"), "c1", "make all")
    assert await m.commands.next() == "c1"
    own = m.call(await m.stranger(), "c2", "make all")
    assert await m.commands.next() == "c2"
    assert m.commands.inside == 2
    for call_id in ("c1", "c2"):
        m.commands.let_go(call_id)
    await asyncio.wait_for(asyncio.gather(first, own), GUARD_SECONDS)
    assert m.made.run.waited == []


async def test_a_tool_whose_arguments_are_not_the_shells_takes_no_lock(harness: Harness) -> None:
    m = await machine(harness)
    holder = m.call(await m.owned("key-1"), "c1", "make all")
    assert await m.commands.next() == "c1"
    ran: list[str] = []

    class Script(BaseModel):
        command: str

    async def execute(args: Script, run: ToolRun) -> str:
        ran.append(args.command)
        return args.command

    harness.tools.add(
        harness.ctx,
        Tool(name="python", description="Run a script.", parameters=Script, execute=execute),
    )
    asked = ToolCallBlock(call_id="c2", name="python", arguments='{"command": "make all"}')
    aimed = ToolRun("c2", harness.cwd, m.agents["key-1"].session)
    outcome = await asyncio.wait_for(harness.tools.run(harness.ctx, asked, aimed), GUARD_SECONDS)
    assert outcome.error is None
    assert ran == ["make all"]
    m.commands.let_go("c1")
    await asyncio.wait_for(holder, GUARD_SECONDS)


@pytest.mark.parametrize("seconds", [SHORT_WAIT_COMMAND, 600.0])
async def test_a_heavy_command_without_the_time_to_run_after_its_wait_is_not_begun(
    harness: Harness, seconds: float
) -> None:
    m = await machine(harness, limit=BUSY_LIMIT)
    first = m.call(await m.owned("key-1"), "c1", "make all", 1.0)
    assert await m.commands.next() == "c1"
    late = await asyncio.wait_for(
        m.call(await m.owned("key-2"), "c2", "make test", seconds), GUARD_SECONDS
    )
    assert late.error is not None
    assert late.error.code == HEAVY_BUSY
    assert late.text == BUSY
    assert m.made.run.waited == [("key-2", HEAVY_WAIT), ("key-2", None)]
    assert m.commands.entered.empty()
    m.commands.let_go("c1")
    assert (await asyncio.wait_for(first, GUARD_SECONDS)).error is None
    assert not heavy_lock().locked()


async def test_the_wait_is_bounded_by_the_limit_of_every_tool_where_the_tool_sets_none(
    harness: Harness,
) -> None:
    m = await machine(harness)
    harness.tools.timeout_seconds = BUSY_LIMIT
    first = m.call(await m.owned("key-1"), "c1", "make all", 1.0)
    assert await m.commands.next() == "c1"
    late = await asyncio.wait_for(
        m.call(await m.owned("key-2"), "c2", "make test", SHORT_WAIT_COMMAND), GUARD_SECONDS
    )
    assert late.error is not None
    assert late.error.code == HEAVY_BUSY
    m.commands.let_go("c1")
    assert (await asyncio.wait_for(first, GUARD_SECONDS)).error is None


async def test_a_heavy_command_with_its_time_left_after_the_wait_runs(harness: Harness) -> None:
    m = await machine(harness, limit=BUSY_LIMIT)
    first = m.call(await m.owned("key-1"), "c1", "make all", 1.0)
    assert await m.commands.next() == "c1"
    second = m.call(await m.owned("key-2"), "c2", "make test", 1.0)
    await until(lambda: m.made.run.waited == [("key-2", HEAVY_WAIT)])
    m.commands.let_go("c1")
    assert await m.commands.next() == "c2"
    m.commands.let_go("c2")
    outcome = await asyncio.wait_for(second, GUARD_SECONDS)
    assert outcome.error is None
    await asyncio.wait_for(first, GUARD_SECONDS)


async def test_a_command_as_long_as_the_shell_lets_one_be_leaves_its_call_no_time_to_wait(
    harness: Harness,
) -> None:
    # The limit of the shell's own call: the longest command, and the grace to stop it.
    m = await machine(harness, limit=MAX_SECONDS + GRACE_SECONDS)
    first = m.call(await m.owned("key-1"), "c1", "make all", 1.0)
    assert await m.commands.next() == "c1"
    late = await asyncio.wait_for(
        m.call(await m.owned("key-2"), "c2", "make test", MAX_SECONDS), GUARD_SECONDS
    )
    assert late.error is not None
    assert late.error.code == HEAVY_BUSY
    assert m.made.run.waited == [("key-2", HEAVY_WAIT), ("key-2", None)]
    assert m.commands.entered.empty()
    m.commands.let_go("c1")
    assert (await asyncio.wait_for(first, GUARD_SECONDS)).error is None
    assert not heavy_lock().locked()


@pytest.mark.parametrize(
    ("seconds", "limit"),
    [
        (None, DEFAULT_SECONDS + GRACE_SECONDS + SPARE_SECONDS),
        (MAX_SECONDS + 100, MAX_SECONDS + GRACE_SECONDS + SPARE_SECONDS),
    ],
    ids=["as long as a command runs without saying", "longer than a command may run"],
)
async def test_a_heavy_command_waits_for_what_its_call_has_beyond_its_time_and_the_grace(
    harness: Harness, seconds: float | None, limit: float
) -> None:
    m = await machine(harness, limit=limit)
    first = m.call(await m.owned("key-1"), "c1", "make all", 1.0)
    assert await m.commands.next() == "c1"
    second = m.call(await m.owned("key-2"), "c2", "make test", seconds)
    await until(lambda: m.made.run.waited == [("key-2", HEAVY_WAIT)])
    m.commands.let_go("c1")
    assert await m.commands.next() == "c2"
    m.commands.let_go("c2")
    outcome = await asyncio.wait_for(second, GUARD_SECONDS)
    assert outcome.error is None
    assert outcome.text == "make test"
    assert (await asyncio.wait_for(first, GUARD_SECONDS)).error is None
    assert not heavy_lock().locked()


async def test_the_splitter_of_the_tool_finds_a_heavy_command_inside_a_line(
    harness: Harness,
) -> None:
    m = await machine(harness, policies=True)
    harness.ctx.use(PERMISSIONS).splitters.add(harness.ctx, "bash", split_bash)
    runner = m.made.runner
    assert runner._heavy("bash", "cd src && make all")  # pyright: ignore[reportPrivateUsage]
    assert not runner._heavy("bash", "cd src && ls")  # pyright: ignore[reportPrivateUsage]
    assert not runner._heavy("zsh", "cd src && make all")  # pyright: ignore[reportPrivateUsage]


async def test_without_permissions_only_the_whole_line_is_judged(harness: Harness) -> None:
    m = await machine(harness)
    runner = m.made.runner
    assert runner._heavy("bash", "make all")  # pyright: ignore[reportPrivateUsage]
    assert not runner._heavy("bash", "cd src && make all")  # pyright: ignore[reportPrivateUsage]

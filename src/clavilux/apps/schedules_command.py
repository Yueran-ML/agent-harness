"""What ``clavilux schedules`` does: the tasks that run at set times, listed, added and changed.

``list`` says what tasks there are, when each runs and how it last ended. ``add`` adds one,
``edit`` changes what is given of one, ``remove`` takes one away, and ``enable`` and ``disable``
have one run or not. With ``--json`` what is said is a document of JSON, for another program.
The tasks run while the desktop application is open, see :mod:`clavilux.schedules`.
"""

import argparse
import time
from collections.abc import Callable, Mapping
from pathlib import Path

from pydantic import ValidationError

from clavilux.schedules.store import Schedule, Schedules, SchedulesError, changed, read

__all__ = [
    "ADD",
    "DISABLE",
    "EDIT",
    "ENABLE",
    "GIVEN",
    "LIST",
    "REMOVE",
    "SCHEDULES",
    "edit_arguments",
    "run",
    "when",
]

SCHEDULES = "schedules"
LIST = "list"
ADD = "add"
EDIT = "edit"
REMOVE = "remove"
ENABLE = "enable"
DISABLE = "disable"

GIVEN = ("id", "name", "cwd", "prompt", "every", "minutes", "at", "weekday", "missed", "enabled")
"""What the command line may give of a task."""


def when(schedule: Schedule) -> str:
    """Say in a few words when a task runs."""
    if schedule.every == "minutes":
        return f"every {schedule.minutes} minutes"
    if schedule.every == "hour":
        return f"every hour at {schedule.at}"
    if schedule.every == "day":
        return f"every day at {schedule.at}"
    return f"every {schedule.weekday} at {schedule.at}"


def _yes_or_no(word: str) -> bool:
    if word not in ("true", "false"):
        raise argparse.ArgumentTypeError("true or false")
    return word == "true"


def edit_arguments(editing: argparse.ArgumentParser) -> None:
    """Give the command that changes a task what it takes: the task, and what is to change."""
    editing.add_argument("id", metavar="ID")
    editing.add_argument("--name", help="what the task is called")
    editing.add_argument("--cwd", metavar="DIR", help="where it runs")
    editing.add_argument("--prompt", help="what the agent is asked")
    editing.add_argument(
        "--every",
        choices=["minutes", "hour", "day", "week"],
        help="how often; the times that go with it are given anew with it",
    )
    editing.add_argument("--minutes", type=int, help="every how many minutes, 5 at least")
    editing.add_argument("--at", help="HH:MM for a day or a week, :MM for an hour")
    editing.add_argument("--weekday", choices=["mon", "tue", "wed", "thu", "fri", "sat", "sun"])
    editing.add_argument(
        "--missed", choices=["run", "skip"], help="run once a time that was missed, or pass it over"
    )
    editing.add_argument(
        "--enabled", type=_yes_or_no, metavar="true|false", help="whether the task runs at all"
    )


_TIMES = ("minutes", "at", "weekday")
"""What says when a task runs, beside how often. A new ``every`` takes only those given with it."""


def _edited(one: Schedule, fields: Mapping[str, object], now_ms: int) -> Schedule:
    """Return a task with what was given in place of what it held.

    A task whose times change counts them from now: a time that came before is not made up for.

    Raises:
        ValidationError: The task cannot be so.
    """
    before = one.model_dump()
    if "every" in fields:
        before.update(dict.fromkeys(_TIMES))
    after = Schedule.model_validate({**before, **fields})
    if (after.enabled and not one.enabled) or any(
        getattr(after, key) != getattr(one, key) for key in ("every", *_TIMES)
    ):
        after = after.model_copy(update={"created": now_ms})
    return after


def _listed(schedules: Schedules) -> str:
    if not schedules.schedules:
        return "There are no tasks. 'clavilux schedules add' adds one."
    lines: list[str] = []
    for one in schedules.schedules:
        state = "" if one.enabled else ", disabled"
        lines.append(f"{one.id}  {one.name}: {when(one)}{state}, in {one.cwd}")
        if one.last is not None:
            at = time.strftime("%Y-%m-%d %H:%M", time.localtime(one.last / 1000))
            lines.append(f"    last at {at}: {one.last_end}")
    return "\n".join(lines)


def _edit(schedules: Schedules, key: str, fields: Mapping[str, object], now_ms: int) -> Schedules:
    schedules.schedules = [
        _edited(one, fields, now_ms) if one.id == key else one for one in schedules.schedules
    ]
    return schedules


def run(
    what: str,
    given: Mapping[str, object],
    *,
    home: Path,
    as_json: bool,
    now_ms: int,
    say: Callable[[str], None],
    tell: Callable[[str], None] | None = None,
    answer: Callable[[Mapping[str, object]], None],
) -> int:
    """Carry out the command, and return its exit code.

    Args:
        what: ``list``, ``add``, ``edit``, ``remove``, ``enable`` or ``disable``.
        given: What the command line gave: the fields of a task to add, the ``id`` of one, or
            both, of one to edit. A field that is ``None`` was not given.
        home: The home of the program.
        as_json: Whether what is said is a document of JSON.
        now_ms: The time, for when a task is added.
        say: Says a line to a person.
        tell: Reports errors to the terminal outside JSON output.
        answer: Writes a document of JSON.
    """

    def failed(said: str) -> int:
        if as_json:
            answer({"error": said})
        else:
            if tell is not None:
                tell(said)
            else:
                say(f"clavilux: {said}")
        return 2

    def invalid(error: ValidationError) -> int:
        detail = error.errors()[0]
        field = str(detail["loc"][0]) if detail["loc"] else "every"
        if field == "at":
            return failed("--at: use :MM for hourly tasks or HH:MM for daily and weekly tasks")
        return failed(f"--{field}: {detail['msg']}")

    try:
        if (
            what in {ADD, EDIT}
            and given.get("cwd") is not None
            and not Path(str(given["cwd"])).is_dir()
        ):
            return failed(f"--cwd: not an existing directory: {given['cwd']}")
        if what == LIST:
            schedules = read(home)
            if as_json:
                answer(schedules.model_dump(mode="json"))
            else:
                say(_listed(schedules))
            return 0
        if what == ADD:
            fields = {key: value for key, value in given.items() if value is not None}
            try:
                made = Schedule.model_validate({**fields, "created": now_ms})
            except ValidationError as error:
                return invalid(error)

            def add(schedules: Schedules) -> Schedules:
                schedules.schedules.append(made)
                return schedules

            changed(home, add)
            if as_json:
                answer(made.model_dump(mode="json"))
            else:
                say(f"Added {made.id}: {made.name}, {when(made)}.")
            return 0
        key = str(given["id"])
        if all(one.id != key for one in read(home).schedules):
            return failed(f"there is no task {key}")
        if what == EDIT:
            fields = {k: v for k, v in given.items() if v is not None and k != "id"}
            try:
                after = changed(home, lambda schedules: _edit(schedules, key, fields, now_ms))
            except ValidationError as error:
                return invalid(error)
            made = next(one for one in after.schedules if one.id == key)
            if as_json:
                answer(made.model_dump(mode="json"))
            else:
                say(f"Changed {made.id}: {made.name}, {when(made)}.")
            return 0

        def change(schedules: Schedules) -> Schedules:
            if what == REMOVE:
                schedules.schedules = [one for one in schedules.schedules if one.id != key]
            for one in schedules.schedules:
                if one.id == key:
                    if what == ENABLE and not one.enabled:
                        one.created = now_ms
                    one.enabled = what == ENABLE
            return schedules

        changed(home, change)
        if as_json:
            answer({"id": key, "done": what})
        else:
            say({REMOVE: "Removed", ENABLE: "Enabled", DISABLE: "Disabled"}[what] + f" {key}.")
        return 0
    except SchedulesError as error:
        return failed(str(error))

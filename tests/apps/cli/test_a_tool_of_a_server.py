"""A tool of a server in a conversation at a terminal: each call needs a yes.

The program is the one that ``clavilux`` starts without a command. The model
is scripted, the person at the terminal is a script, and the server is a
program of its own, as in ``tests/apps/test_extensions.py``.
"""

import sys
from pathlib import Path
from typing import Any

import pytest

from clavilux.apps.launcher import main
from clavilux.session import ToolResultEvent
from support import user as at_the_terminal
from support.launch import profile, stored

SUMS = Path(__file__).parents[2] / "fixtures" / "mcp_server.py"
ENTER = "\r"
TASK = "Add 2 and 3, and 20 and 22."
ASKED = "mcp__sums__add asks for a yes:\n"


def call(name: str, **arguments: object) -> dict[str, Any]:
    return {"calls": [{"name": name, "arguments": arguments}]}


@pytest.mark.timeout(120)
def test_each_server_call_shows_its_arguments_and_requires_new_consent(
    home: Path, work: Path, tmp_path: Path
) -> None:
    sums = {
        "id": "sums",
        "plugin": "clavilux.mcp.server",
        "config": {
            "server": "sums",
            "command": sys.executable,
            "args": [str(SUMS)],
            "env": {"STARTS": str(tmp_path / "starts.jsonl")},
        },
    }
    steps = [
        {"sees": "/help lists the commands.", "keys": TASK + ENTER},
        # A server may act on different arguments every time.
        {"sees": ASKED, "asked": True, "keys": "y" + ENTER},
        {"sees": ASKED, "asked": True, "keys": "y" + ENTER},
        # The end, once the turn is over: the line under the answer says so.
        {"sees": "5 and 42.\n\n", "keys": "/exit" + ENTER},
    ]
    # The window is wide, so that no line is broken at a place that depends on the machine.
    user = {"id": "user", "plugin": "support.user", "config": {"script": steps, "columns": 400}}
    chosen = profile(
        tmp_path,
        call("mcp__sums__add", a=2, b=3),
        call("mcp__sums__add", a=20, b=22),
        {"text": "5 and 42."},
        extends="cli",
        extra=[{"insert": [user, sums]}],
    )

    code = main(["--profile", chosen, "--cwd", str(work), "--session-id", "s-1"])

    assert code == 0
    shown = "".join(at_the_terminal.SCREENS[-1].printed).replace("\r\n", "\n")
    assert "do not ask again" not in shown
    assert shown.count(ASKED) == 2
    for a, b in ((2, 3), (20, 22)):
        assert (
            f"{ASKED}"
            f'    {{\n      "a": {a},\n      "b": {b}\n    }}\n'
            "No rule allows calls of this tool.\n"
            "  y  yes, this once\n"
            "  n  no\n"
            "(allowed, this once)\n"
        ) in shown
    came = [
        (event.data.message.content[0].text, event.data.error)
        for event in stored(home, work).events
        if isinstance(event.data, ToolResultEvent)
    ]
    assert came == [("5", None), ("42", None)]

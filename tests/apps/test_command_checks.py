"""The packaged program connects the clock, the shell and the review reminder."""

from pathlib import Path
from typing import Any

import pytest

from clavilux.apps.launcher import main
from clavilux.builtin_tools import shell
from clavilux.guard.budget import TIME_LEFT
from clavilux.session import UserMessageEvent
from clavilux.system_prompt.review import REVIEW
from support.launch import lines, profile, stored


def test_checks_in_a_timed_run_keep_the_permission_for_one_command_only(
    home: Path, work: Path, tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    def call(name: str, **arguments: object) -> dict[str, Any]:
        return {"calls": [{"name": name, "arguments": arguments}]}

    chosen = profile(
        tmp_path,
        call("write", path="one.txt", content="one"),
        call("write", path="two.txt", content="two"),
        call(shell.NAME, command="echo 1", expect={"format": "json", "equals": "true"}),
        call(shell.NAME, command="echo 1", expect={"format": "json", "equals": "1.0"}),
        call(shell.NAME, command="echo 2", expect={"equals": "2\n"}),
        {"text": "Finished."},
        extra=[{"id": "turn-budget", "config": {"max_seconds": 180}}],
    )
    code = main(
        [
            "run",
            "Write two files and check the output.",
            "--profile",
            chosen,
            "--cwd",
            str(work),
            "--session-id",
            "s-1",
            "--json",
            "--allow",
            "run(echo 1)",
        ]
    )
    assert code == 0
    reports = lines(capsys.readouterr().out)
    results = [line for line in reports if line["type"] == "tool_result"]
    assert len(results) == 5
    assert [result["error"] for result in results[:4]] == [None] * 4
    assert "check failed" in results[2]["text"]
    assert "checks passed" in results[3]["text"]
    assert all("turn time left" in result["text"] for result in results[2:4])
    assert results[4]["error"] == "APPROVAL_UNAVAILABLE"
    events = stored(home, work).events
    assert sum(event.type == "step/start" for event in events) == 6
    sources = [e.data.source for e in events if isinstance(e.data, UserMessageEvent)]
    assert sources.count(TIME_LEFT) == sources.count(REVIEW) == 1

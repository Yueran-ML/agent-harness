"""Manually enabled live protocol checks with a disposable workspace."""

import json
import os
import re
from pathlib import Path

import pytest
import yaml

from clavilux.apps.launcher import main
from clavilux.session.store import SESSION_FILE, workspace_key
from support.neutral import neutral

pytestmark = [pytest.mark.live, pytest.mark.timeout(180)]


@pytest.mark.parametrize(
    ("provider", "variable"),
    [
        ("openai", "OPENAI_API_KEY"),
        ("anthropic", "ANTHROPIC_API_KEY"),
        ("google", "GEMINI_API_KEY"),
    ],
)
def test_provider_can_read_a_file(
    provider: str,
    variable: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    if os.getenv("CLAVILUX_LIVE_PROVIDER") != provider:
        pytest.skip("Set CLAVILUX_LIVE_PROVIDER explicitly to enable this paid request")
    assert os.getenv(variable), f"{variable} must be configured"
    model = os.environ["CLAVILUX_LIVE_MODEL"]
    home = tmp_path / "home"
    monkeypatch.setenv("CLAVILUX_HOME", str(home))
    monkeypatch.setenv("CLAVILUX_AGENTS_HOME", str(tmp_path / "agents"))
    monkeypatch.delenv("ANTHROPIC_BASE_URL", raising=False)
    profile = tmp_path / "read-only.yml"
    profile.write_text(
        """extends: minimal
patch:
  - insert:
      - id: frontend
        plugin: clavilux.apps.headless
        config:
          model:
            provider: deepseek
            model: placeholder
""",
        encoding="utf-8",
    )
    work = tmp_path / "empty"
    work.mkdir()
    (work / "message.txt").write_text("bright apricot", encoding="utf-8")
    task = "Use the file read tool to read message.txt. Reply with its contents only."
    name = provider + "-read"
    code = main(
        [
            "run",
            "--profile",
            str(profile),
            "--provider",
            provider,
            "--model",
            model,
            "--session-id",
            name,
            "--cwd",
            str(work),
            task,
        ]
    )
    assert code == 0
    assert "bright apricot" in capsys.readouterr().out.lower()
    session = home / "sessions" / workspace_key(work) / name / SESSION_FILE
    events = [json.loads(line) for line in session.read_text(encoding="utf-8").splitlines()]
    calls = [event["data"] for event in events if event["type"] == "tool/call"]
    assert [call["name"] for call in calls] == ["read"]
    assert json.loads(calls[0]["arguments"])["path"] == "message.txt"
    if directory := os.getenv("CLAVILUX_LIVE_RECORDING_DIR"):
        # A local draft only. Do not copy home, transport headers or raw HTTP traces.
        safe = "".join(
            json.dumps(neutral(event, work), ensure_ascii=False, separators=(",", ":")) + "\n"
            for event in events
        )
        if os.environ[variable] in safe or re.search(
            r"Bearer|/Users/|/home/|[A-Za-z]:\\|sk-[A-Za-z0-9_-]{16,}", safe
        ):
            pytest.fail("Refusing to write a recording with private or machine-specific data")
        folder = Path(directory) / name
        folder.mkdir(parents=True, exist_ok=False)
        (folder / "work").mkdir()
        (folder / "work" / "message.txt").write_text("bright apricot", encoding="utf-8")
        (folder / SESSION_FILE).write_text(safe, encoding="utf-8", newline="\n")
        recipe: dict[str, object] = {"profile": {"extends": "minimal", "patch": []}}
        (folder / "recording.yml").write_text(yaml.safe_dump(recipe), encoding="utf-8")

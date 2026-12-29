"""No key is required to test the first-run guidance."""

from pathlib import Path

import pytest
import yaml

from clavilux.apps.launcher import main
from support import user


@pytest.fixture
def first_run(home: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    for prefix in ("CLAVILUX_", "COLUMBINA_", "DEEPSEEK_"):
        for suffix in ("PROVIDER", "MODEL", "API_KEY", "BASE_URL"):
            monkeypatch.delenv(prefix + suffix, raising=False)
    monkeypatch.setenv("CLAVILUX_HOME", str(home))


def test_headless_explains_setup(
    first_run: None, capsys: pytest.CaptureFixture[str], work: Path
) -> None:
    assert main(["run", "--cwd", str(work), "Hello"]) != 0
    assert "clavilux setup" in capsys.readouterr().err


def test_terminal_accepts_another_line_after_missing_key(
    first_run: None, tmp_path: Path, work: Path
) -> None:
    script = [
        {"sees": "/help lists the commands.", "keys": "Hello\r"},
        {"sees": "clavilux setup", "keys": "/help\r"},
        {"sees": "/exit", "keys": "/exit\r"},
    ]
    user_entry = {"id": "user", "plugin": "support.user", "config": {"script": script}}
    patch = tmp_path / "user.yml"
    patch.write_text(yaml.safe_dump([{"insert": [user_entry]}]), encoding="utf-8")
    assert main(["chat", "--cwd", str(work), "--patch", str(patch)]) == 0
    assert "clavilux setup" in "".join(user.SCREENS[-1].printed)

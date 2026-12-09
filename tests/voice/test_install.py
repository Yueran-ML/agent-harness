"""The install of Breeze: its steps, each passed over where it is done, against a fake WSL."""

from datetime import UTC, datetime
from pathlib import Path
from typing import Any

import pytest

from clavilux.voice import settings
from clavilux.voice.breeze import (
    CODE_ARCHIVE,
    CODE_COMMIT,
    UV_SHA256,
    UV_URL,
    WEIGHTS_BYTES,
    WEIGHTS_REVISION,
)
from clavilux.voice.host import Platform, Ran
from clavilux.voice.install import launcher_source
from clavilux.voice.service import Voice
from clavilux.voice.settings import Settings, VoiceError
from support.breeze import FakeRunner, listed

CHECK = "@@missing"
STEPS = {
    "uv": "uv.tar.gz",
    "code": "code.tar.gz",
    "python": "venv --clear",
    "packages": "--torch-backend",
    "weights": 'hf" download',
    "launcher": 'cat > "$V/launcher.py"',
}
ROOMY = "@@free 100000000"
"""Some 100 GB free, in KiB."""
NOW = datetime(2026, 12, 9, 11, 0, tzinfo=UTC)


def installer(
    home: Path,
    runner: FakeRunner,
    *checked: str,
    accepted: bool = True,
    platform: Platform = "wsl",
    url: str | None = None,
) -> Voice:
    settings.write(
        home, Settings(licence_accepted="2026-12-09T10:00:00+00:00" if accepted else None, url=url)
    )
    runner.on("wsl.exe -l -v", Ran(0, listed("* Ubuntu   Running   2")))
    runner.on(CHECK, Ran(0, "\n".join(checked).encode()))
    return Voice(home, runner=runner, platform=platform)


def steps_run(runner: FakeRunner) -> list[str]:
    ran = [call.script for call in runner.calls if call.argv[-2:-1] == ["-lc"]]
    return [step for script in ran for step, mark in STEPS.items() if mark in script]


def test_a_fresh_install_runs_every_step_and_records_what_it_installed(
    tmp_path: Path, runner: FakeRunner
) -> None:
    runner.on(STEPS["weights"], Ran(0, b"Downloading\n@@bytes 1000\n@@bytes 7800000000\n"))
    told: list[dict[str, Any]] = []

    installer(tmp_path, runner, ROOMY).install(told.append, now=lambda: NOW)

    assert steps_run(runner) == ["uv", "code", "python", "packages", "weights", "launcher"]
    assert told[0] == {"step": "check", "message": "Checking the WSL distribution Ubuntu"}
    assert told[-1] == {"result": "installed"}
    assert {
        "step": "weights",
        "message": "Downloading the weights",
        "done": 1000,
        "total": WEIGHTS_BYTES,
    } in told
    assert {
        "step": "weights",
        "message": "Downloading the weights",
        "done": WEIGHTS_BYTES,
        "total": WEIGHTS_BYTES,
    } in told, "more on the disk than the estimate is told as whole, not past it"
    assert {"step": "weights", "message": "Downloading"} in told
    scripts = runner.scripts()
    uv = next(one for one in scripts if STEPS["uv"] in one)
    assert UV_URL in uv
    assert f"{UV_SHA256}  $t/uv.tar.gz" in uv
    code = next(one for one in scripts if STEPS["code"] in one)
    assert CODE_ARCHIVE in code
    weights = next(one for one in scripts if STEPS["weights"] in one)
    assert f"--revision {WEIGHTS_REVISION}" in weights
    launcher = next(call for call in runner.calls if STEPS["launcher"] in call.script)
    assert launcher.input == launcher_source()
    assert CODE_COMMIT in launcher.script
    assert "2026-12-09T11:00:00+00:00" in launcher.script
    # Everything that uv downloads is kept in the install, to be taken away with it.
    assert 'UV_CACHE_DIR="$V/cache"' in uv


def test_an_install_goes_on_from_the_step_that_did_not_finish(
    tmp_path: Path, runner: FakeRunner
) -> None:
    told: list[dict[str, Any]] = []
    checked = (ROOMY, "@@weights 3000000000", "@@done uv", "@@done code", "@@done python")

    installer(tmp_path, runner, *checked).install(told.append)

    assert steps_run(runner) == ["packages", "weights", "launcher"]
    assert {"step": "uv", "message": "uv is installed already"} in told


def test_an_install_that_is_whole_only_copies_the_launcher_again(
    tmp_path: Path, runner: FakeRunner
) -> None:
    done = [f"@@done {step}" for step in ("uv", "code", "python", "packages", "weights")]

    installer(tmp_path, runner, "@@free 10", *done).install(lambda told: None)

    assert steps_run(runner) == ["launcher"]


def test_the_licence_is_accepted_before_anything_is_installed(
    tmp_path: Path, runner: FakeRunner
) -> None:
    with pytest.raises(VoiceError, match="non-commercial") as raised:
        installer(tmp_path, runner, ROOMY, accepted=False).install(lambda told: None)

    assert raised.value.code == "licence"
    assert runner.calls == []


def test_nothing_is_installed_where_a_server_of_ones_own_is_set(
    tmp_path: Path, runner: FakeRunner
) -> None:
    with pytest.raises(VoiceError) as raised:
        installer(tmp_path, runner, ROOMY, url="http://box:7860").install(lambda told: None)

    assert raised.value.code == "external"


def test_nothing_is_installed_on_macos(tmp_path: Path, runner: FakeRunner) -> None:
    with pytest.raises(VoiceError) as raised:
        installer(tmp_path, runner, ROOMY, platform="unsupported").install(lambda told: None)

    assert raised.value.code == "unsupported"


@pytest.mark.parametrize(
    ("checked", "code"),
    [
        (("@@missing curl", ROOMY), "no_curl"),
        (("@@missing gpu", ROOMY), "no_gpu"),
        (("@@free 1000000",), "disk"),
    ],
)
def test_what_the_install_needs_is_checked_first(
    tmp_path: Path, runner: FakeRunner, checked: tuple[str, ...], code: str
) -> None:
    with pytest.raises(VoiceError) as raised:
        installer(tmp_path, runner, *checked).install(lambda told: None)

    assert raised.value.code == code
    assert steps_run(runner) == []


def test_a_check_that_fails_stops_the_install(tmp_path: Path, runner: FakeRunner) -> None:
    voice = installer(tmp_path, runner)
    runner.on(CHECK, Ran(1, b"bash: cannot start\n"))

    with pytest.raises(VoiceError, match="cannot start") as raised:
        voice.install(lambda told: None)

    assert raised.value.code == "install"


def test_an_archive_of_uv_that_is_not_the_one_expected_is_refused(
    tmp_path: Path, runner: FakeRunner
) -> None:
    runner.on(STEPS["uv"], Ran(3, b"Downloading uv 0.13.13\n@@checksum\n"))

    with pytest.raises(VoiceError, match="SHA-256") as raised:
        installer(tmp_path, runner, ROOMY).install(lambda told: None)

    assert raised.value.code == "checksum"
    assert steps_run(runner) == ["uv"]


def test_a_step_that_fails_is_told_by_its_last_lines(tmp_path: Path, runner: FakeRunner) -> None:
    runner.on(STEPS["packages"], Ran(2, b"Resolved 80 packages\nerror: No space left on device\n"))

    with pytest.raises(VoiceError, match="No space left") as raised:
        installer(tmp_path, runner, ROOMY).install(lambda told: None)

    assert raised.value.code == "install"
    assert "packages" in str(raised.value)


def test_a_launcher_that_cannot_be_copied_is_told(tmp_path: Path, runner: FakeRunner) -> None:
    done = [f"@@done {step}" for step in ("uv", "code", "python", "packages", "weights")]
    runner.on(STEPS["launcher"], Ran(1, b"", b"Read-only file system\n"))

    with pytest.raises(VoiceError, match="Read-only"):
        installer(tmp_path, runner, ROOMY, *done).install(lambda told: None)

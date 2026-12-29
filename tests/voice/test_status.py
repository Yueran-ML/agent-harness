"""Where Breeze stands, and its server started and stopped, against a fake WSL and a fake server."""

import json
from pathlib import Path
from typing import Any

import pytest

from clavilux.voice import service, settings
from clavilux.voice.breeze import CODE_COMMIT, WEIGHTS_REVISION
from clavilux.voice.host import Platform, Ran
from clavilux.voice.service import Voice
from clavilux.voice.settings import Settings, VoiceError
from support.breeze import Breeze, Call, FakeRunner, listed, silent_port

WSL_LIST = "wsl.exe -l -v"
PROBE = "--query-gpu"
ALIVE = "tail -n 8"
STOP = "kill -TERM"
INSTALLED = json.dumps(
    {"code": CODE_COMMIT, "weights": WEIGHTS_REVISION, "finished": "2026-12-09T10:00:00+00:00"}
)
GPU = "@@gpu NVIDIA GeForce RTX 4080 Laptop GPU, 12282, 11000"


def probed(*lines: str) -> Ran:
    return Ran(0, ("motd of the distribution\n" + "\n".join(lines) + "\n").encode())


def voice_of(
    home: Path, runner: FakeRunner, *, port: int, platform: Platform = "wsl", **chosen: Any
) -> Voice:
    settings.write(home, Settings(port=port, **chosen))
    clock = [0.0]

    def sleep(seconds: float) -> None:
        clock[0] += seconds

    return Voice(
        home,
        env={"HTTPS_PROXY": "http://proxy:1"},
        runner=runner,
        platform=platform,
        clock=lambda: clock[0],
        sleep=sleep,
    )


def wsl_with(runner: FakeRunner, *probe: str) -> None:
    runner.on(WSL_LIST, Ran(0, listed("* Ubuntu   Running   2", "  Debian   Stopped   2")))
    runner.on(PROBE, probed(*probe))


@pytest.fixture
def quiet() -> int:
    """A port with no listener before the voice server starts."""
    return silent_port()


@pytest.fixture
def starting(breeze: Breeze, monkeypatch: pytest.MonkeyPatch) -> Breeze:
    """Model the free port just before launch, then use the stand-in for readiness polls."""

    def before_launch(port: int) -> bool:
        assert port == int(breeze.url.rsplit(":", 1)[1])
        return False

    monkeypatch.setattr(service, "_port_busy", before_launch)
    breeze.docs = 503
    return breeze


def codes(status: dict[str, Any]) -> list[str]:
    return [problem["code"] for problem in status["problems"]]


# The status


def test_an_installed_breeze_that_does_not_run_is_said_so(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    wsl_with(runner, GPU, f"@@install {INSTALLED}")
    voice = voice_of(tmp_path, runner, port=quiet, licence_accepted="2026-12-01")

    status = voice.status()

    assert status == {
        "platform": "wsl",
        "url": status["url"],
        "external": False,
        "installed": True,
        "install": json.loads(INSTALLED),
        "running": False,
        "distros": ["Ubuntu", "Debian"],
        "distro": "Ubuntu",
        "gpu": {
            "name": "NVIDIA GeForce RTX 4080 Laptop GPU",
            "total_mib": 12282,
            "free_mib": 11000,
        },
        "licence_accepted": "2026-12-01",
        "idle_minutes": 5,
        "port": status["port"],
        "problems": [],
    }
    probe = next(call for call in runner.calls if PROBE in call.script)
    assert probe.argv[:5] == ["wsl.exe", "-d", "Ubuntu", "--exec", "bash"]
    assert probe.env is not None
    assert probe.env["WSLENV"] == "HTTPS_PROXY"
    assert not runner.scripts("detached")


def test_a_running_server_is_seen_where_it_answers(
    tmp_path: Path, runner: FakeRunner, breeze: Breeze
) -> None:
    wsl_with(runner, "@@gpu NVIDIA RTX, 12282, 3000", f"@@install {INSTALLED}", "@@launcher")
    port = int(breeze.url.rsplit(":", 1)[1])

    status = voice_of(tmp_path, runner, port=port).status()

    assert status["running"] is True
    assert status["url"] == breeze.url
    # The server holds the memory itself.
    assert codes(status) == []


def test_too_little_free_graphics_memory_is_a_problem_while_nothing_runs(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    wsl_with(runner, "@@gpu NVIDIA RTX, 12282, 3000", f"@@install {INSTALLED}")

    status = voice_of(tmp_path, runner, port=quiet).status()

    assert codes(status) == ["gpu_memory"]
    assert "3000 MiB" in status["problems"][0]["message"]


def test_what_wsl_lacks_is_told_by_its_problems(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    wsl_with(runner, "@@missing curl")

    status = voice_of(tmp_path, runner, port=quiet).status()

    assert codes(status) == ["no_curl", "no_gpu", "not_installed"]
    assert status["installed"] is False
    assert "Settings" in status["problems"][2]["message"]


def test_an_older_install_is_not_the_one_installed(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    older = json.dumps({"code": "0" * 40, "weights": WEIGHTS_REVISION, "finished": "2026-01-01"})
    wsl_with(runner, GPU, f"@@install {older}")

    status = voice_of(tmp_path, runner, port=quiet).status()

    assert status["installed"] is False
    assert status["install"]["code"] == "0" * 40
    assert codes(status) == ["not_installed"]


def test_an_install_record_that_cannot_be_read_is_none(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    wsl_with(runner, GPU, "@@install {broken")

    status = voice_of(tmp_path, runner, port=quiet).status()

    assert "install" not in status
    assert codes(status) == ["not_installed"]


def test_without_wsl_its_install_is_explained(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    runner.on(WSL_LIST, FileNotFoundError("wsl.exe"))

    status = voice_of(tmp_path, runner, port=quiet).status()

    assert codes(status) == ["no_wsl"]
    assert "wsl --install" in status["problems"][0]["message"]
    assert "distros" not in status


def test_a_failed_wsl_list_is_not_an_empty_distribution_list(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    runner.on(WSL_LIST, Ran(1, b"", b"Access denied"))
    status = voice_of(tmp_path, runner, port=quiet).status()
    assert codes(status) == ["probe"]
    assert "Access denied" in status["problems"][0]["message"]


@pytest.mark.parametrize(
    "result",
    [
        Ran(1, "Windows Subsystem for Linux has no installed distributions.".encode("utf-16-le")),
        Ran(
            1,
            b"",
            "适用于 Linux 的 Windows 子系统没有已安装的分发。\n请安装发行版。".encode("utf-16-le"),
        ),
        Ran(0, b""),
    ],
)
def test_wsl_without_a_distribution_is_explained(
    quiet: int, tmp_path: Path, runner: FakeRunner, result: Ran
) -> None:
    runner.on(WSL_LIST, result)

    status = voice_of(tmp_path, runner, port=quiet).status()

    assert codes(status) == ["no_distro"]


def test_the_distribution_chosen_is_used_and_one_not_installed_is_a_problem(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    wsl_with(runner, GPU, f"@@install {INSTALLED}")

    chosen = voice_of(tmp_path, runner, port=quiet, distro="Debian").status()
    assert chosen["distro"] == "Debian"
    assert runner.calls[-1].argv[2] == "Debian"

    gone = voice_of(tmp_path, runner, port=quiet, distro="Arch").status()
    assert gone["distro"] == "Arch"
    assert codes(gone) == ["missing_distro"]
    assert "Arch" in gone["problems"][0]["message"]


def test_a_distribution_of_wsl_1_cannot_reach_the_card(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    runner.on(WSL_LIST, Ran(0, listed("* Legacy   Stopped   1")))

    status = voice_of(tmp_path, runner, port=quiet).status()

    assert codes(status) == ["wsl1"]
    assert "wsl --set-version Legacy 2" in status["problems"][0]["message"]


def test_a_distribution_that_cannot_be_asked_is_a_problem(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    runner.on(WSL_LIST, Ran(0, listed("* Ubuntu   Stopped   2")))
    runner.on(PROBE, Ran(1, b"", b"The virtual machine could not be started\n"))

    status = voice_of(tmp_path, runner, port=quiet).status()

    assert codes(status) == ["probe"]
    assert "virtual machine" in status["problems"][0]["message"]


def test_a_distribution_whose_asking_times_out_is_a_problem(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    def slow(call: Call) -> Ran:
        raise VoiceError("timeout", "wsl.exe did not answer in 30 seconds")

    runner.on(WSL_LIST, Ran(0, listed("* Ubuntu   Stopped   2")))
    runner.on(PROBE, slow)

    status = voice_of(tmp_path, runner, port=quiet).status()
    assert codes(status) == ["probe"]
    assert "30 seconds" in status["problems"][0]["message"]


def test_on_linux_breeze_is_asked_on_the_machine_itself(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    runner.on(PROBE, probed(GPU, f"@@install {INSTALLED}"))

    status = voice_of(tmp_path, runner, port=quiet, platform="linux").status()

    assert status["platform"] == "linux"
    assert status["installed"] is True
    assert "distros" not in status
    assert runner.calls[0].argv[:2] == ["bash", "-lc"]


def test_macos_is_unsupported_and_nothing_is_asked(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    status = voice_of(tmp_path, runner, port=quiet, platform="unsupported").status()

    assert status["platform"] == "unsupported"
    assert "NVIDIA" in status["reason"]
    assert codes(status) == ["unsupported"]
    assert runner.calls == []


def test_a_server_of_ones_own_is_only_reached_for(
    tmp_path: Path, runner: FakeRunner, breeze: Breeze
) -> None:
    status = voice_of(tmp_path, runner, port=7860, platform="unsupported", url=breeze.url).status()

    assert (status["external"], status["running"], status["url"]) == (True, True, breeze.url)
    assert codes(status) == []
    assert runner.calls == []

    gone = f"http://127.0.0.1:{silent_port()}"
    assert codes(voice_of(tmp_path, runner, port=7860, url=gone).status()) == ["unreachable"]


def test_the_settings_are_changed_and_the_status_answered(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    wsl_with(runner, GPU)
    voice = voice_of(tmp_path, runner, port=quiet)

    status = voice.changed({"idle_minutes": 12, "licence_accepted": True})

    assert status["idle_minutes"] == 12
    assert "licence_accepted" in status
    assert voice.settings().idle_minutes == 12


# Starting and stopping


def test_an_unrelated_listener_prevents_startup(
    tmp_path: Path, runner: FakeRunner, breeze: Breeze
) -> None:
    wsl_with(runner, GPU, f"@@install {INSTALLED}")
    breeze.docs = 503
    port = int(breeze.url.rsplit(":", 1)[1])
    voice = voice_of(tmp_path, runner, port=port)
    assert codes(voice.status()) == ["port_busy"]
    with pytest.raises(VoiceError, match=f"Port {port} is already in use") as raised:
        voice.start(lambda told: None)
    assert raised.value.code == "port_busy"
    assert runner.scripts("detached") == []


def test_the_server_is_started_detached_and_waited_for_until_it_answers(
    tmp_path: Path, runner: FakeRunner, starting: Breeze
) -> None:
    wsl_with(runner, GPU, f"@@install {INSTALLED}")
    port = int(starting.url.rsplit(":", 1)[1])
    voice = voice_of(tmp_path, runner, port=port, idle_minutes=7)
    waited = [0]

    def loading(call: Call) -> Ran:
        waited[0] += 1
        # No launcher runs before the start; then it loads, and is ready after a while.
        if waited[0] > 2:
            starting.docs = 200
        return Ran(0, b"@@launcher\n" if waited[0] > 1 else b"")

    runner.on(ALIVE, loading)
    told: list[dict[str, Any]] = []

    voice.start(told.append)

    started = runner.scripts("detached")
    assert len(started) == 1
    assert 'exec "$V/venv/bin/python" "$V/launcher.py" --idle-minutes 7' in started[0]
    assert f"--port {port}" in started[0]
    assert told[0] == {"step": "start", "message": "Starting the voice server"}
    assert all(one["step"] == "start" for one in told)


def test_a_server_that_runs_is_not_started_again(
    tmp_path: Path, runner: FakeRunner, breeze: Breeze
) -> None:
    wsl_with(runner, GPU, f"@@install {INSTALLED}", "@@launcher")
    voice = voice_of(tmp_path, runner, port=int(breeze.url.rsplit(":", 1)[1]))

    voice.start(lambda told: None)

    assert runner.scripts("detached") == []


def test_a_server_that_stops_as_it_loads_is_told_with_its_log(
    tmp_path: Path, runner: FakeRunner, starting: Breeze
) -> None:
    wsl_with(runner, GPU, f"@@install {INSTALLED}")
    runner.on(ALIVE, Ran(0, b"@@log Loading weights\n@@log torch.OutOfMemoryError: CUDA\n"))
    voice = voice_of(tmp_path, runner, port=int(starting.url.rsplit(":", 1)[1]))

    with pytest.raises(VoiceError, match="OutOfMemoryError") as raised:
        voice.start(lambda told: None)

    assert raised.value.code == "start"


def test_a_server_that_never_becomes_ready_is_given_up(
    tmp_path: Path, runner: FakeRunner, starting: Breeze
) -> None:
    wsl_with(runner, GPU, f"@@install {INSTALLED}")
    runner.on(ALIVE, Ran(0, b"@@launcher\n"))
    told: list[dict[str, Any]] = []
    voice = voice_of(tmp_path, runner, port=int(starting.url.rsplit(":", 1)[1]))

    with pytest.raises(VoiceError, match="180 seconds") as raised:
        voice.start(told.append)

    assert raised.value.code == "start"
    assert {"step": "start", "message": "Loading the voice model (5 s)"} in told


def test_the_server_is_not_started_without_the_graphics_memory_it_needs(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    wsl_with(runner, "@@gpu NVIDIA RTX, 12282, 2000", f"@@install {INSTALLED}")

    with pytest.raises(VoiceError, match="2000 MiB") as raised:
        voice_of(tmp_path, runner, port=quiet).start(lambda told: None)

    assert raised.value.code == "gpu_memory"
    assert runner.scripts("detached") == []


def test_breeze_that_is_not_installed_is_not_started(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    wsl_with(runner, GPU)

    with pytest.raises(VoiceError) as raised:
        voice_of(tmp_path, runner, port=quiet).start(lambda told: None)

    assert raised.value.code == "not_installed"


def test_a_server_of_ones_own_is_never_started_or_stopped(
    tmp_path: Path, runner: FakeRunner, breeze: Breeze
) -> None:
    voice = voice_of(tmp_path, runner, port=7860, url=breeze.url)
    voice.start(lambda told: None)
    with pytest.raises(VoiceError) as stopped:
        voice.stop()
    assert stopped.value.code == "external"

    gone = voice_of(tmp_path, runner, port=7860, url=f"http://127.0.0.1:{silent_port()}")
    with pytest.raises(VoiceError) as started:
        gone.start(lambda told: None)
    assert started.value.code == "unreachable"
    assert runner.calls == []


def test_nothing_is_started_on_macos(quiet: int, tmp_path: Path, runner: FakeRunner) -> None:
    voice = voice_of(tmp_path, runner, port=quiet, platform="unsupported")

    for asked in (lambda: voice.start(lambda told: None), voice.stop, voice.uninstall):
        with pytest.raises(VoiceError) as raised:
            asked()
        assert raised.value.code == "unsupported"


def test_the_server_is_stopped_by_its_launcher(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    wsl_with(runner)

    voice_of(tmp_path, runner, port=quiet).stop()

    assert STOP in runner.calls[-1].script
    assert runner.calls[-1].argv[2] == "Ubuntu"


def test_a_stop_that_fails_is_told(quiet: int, tmp_path: Path, runner: FakeRunner) -> None:
    wsl_with(runner)
    runner.on(STOP, Ran(1, b"", b"kill: permission denied\n"))

    with pytest.raises(VoiceError, match="permission denied"):
        voice_of(tmp_path, runner, port=quiet).stop()


def test_stopping_without_wsl_says_why(quiet: int, tmp_path: Path, runner: FakeRunner) -> None:
    runner.on(WSL_LIST, FileNotFoundError("wsl.exe"))

    with pytest.raises(VoiceError) as raised:
        voice_of(tmp_path, runner, port=quiet).stop()

    assert raised.value.code == "no_wsl"


def test_uninstalling_stops_the_server_and_takes_the_install_away(
    quiet: int, tmp_path: Path, runner: FakeRunner
) -> None:
    wsl_with(runner)

    voice_of(tmp_path, runner, port=quiet).uninstall()

    stop, remove = runner.calls[-2:]
    assert STOP in stop.script
    assert 'rm -rf "$V"' in remove.script
    assert '[ -n "$HOME" ]' in remove.script


def test_an_uninstall_that_fails_is_told(quiet: int, tmp_path: Path, runner: FakeRunner) -> None:
    wsl_with(runner)
    runner.on("rm -rf", Ran(1, b"", b"rm: busy\n"))

    with pytest.raises(VoiceError, match="busy") as raised:
        voice_of(tmp_path, runner, port=quiet).uninstall()

    assert raised.value.code == "uninstall"

"""Where Breeze runs, and how a command reaches it there."""

import codecs
import subprocess
import sys
import threading
import time
from pathlib import Path

import pytest

from clavilux.voice.host import Distro, Host, Ran, SystemRunner, decoded, distros_of, platform_of
from clavilux.voice.settings import VoiceError
from support.breeze import FakeRunner, listed


def test_breeze_runs_in_wsl_on_windows_on_linux_itself_and_not_on_macos() -> None:
    assert platform_of("win32") == "wsl"
    assert platform_of("linux") == "linux"
    assert platform_of("darwin") == "unsupported"


def test_the_list_of_wsl_is_read_as_utf16_with_its_default_marked() -> None:
    raw = listed("* Ubuntu          Running         2", "  Debian          Stopped         2")

    assert distros_of(decoded(raw)) == [
        Distro("Ubuntu", default=True, version=2),
        Distro("Debian", default=False, version=2),
    ]


def test_the_distributions_of_docker_desktop_are_not_offered() -> None:
    raw = listed(
        "* Ubuntu                 Running   2",
        "  docker-desktop         Stopped   2",
        "  docker-desktop-data    Stopped   2",
    )

    assert distros_of(decoded(raw)) == [Distro("Ubuntu", default=True, version=2)]


def test_utf16_with_a_mark_of_its_order_is_read_too() -> None:
    raw = codecs.BOM_UTF16_LE + "NAME STATE VERSION\n* Debian Stopped 1\n".encode("utf-16-le")

    assert distros_of(decoded(raw)) == [Distro("Debian", default=True, version=1)]


def test_utf8_is_read_where_wsl_is_told_to_write_it() -> None:
    assert distros_of(decoded(b"NAME STATE VERSION\n* Ubuntu Running 2\n")) == [
        Distro("Ubuntu", default=True, version=2)
    ]


def test_what_wsl_says_where_there_is_no_distribution_lists_none() -> None:
    said = "Windows Subsystem for Linux has no installed distributions.\r\nUse 'wsl.exe --install'."

    assert distros_of(decoded(said.encode("utf-16-le"))) == []


def test_a_script_runs_in_wsl_as_it_is_given_or_in_bash_on_linux() -> None:
    runner = FakeRunner()

    assert Host("wsl", runner, {}, "Ubuntu").argv("echo $HOME") == [
        "wsl.exe",
        "-d",
        "Ubuntu",
        "--exec",
        "bash",
        "-lc",
        "echo $HOME",
    ]
    assert Host("linux", runner, {}).argv("echo $HOME") == ["bash", "-lc", "echo $HOME"]


def test_the_proxies_that_are_set_are_passed_on_to_wsl() -> None:
    env = {"HTTPS_PROXY": "http://proxy:8080", "NO_PROXY": "localhost", "WSLENV": "USERPROFILE/p"}

    passed = Host("wsl", FakeRunner(), env, "Ubuntu").environment()

    assert passed["WSLENV"] == "USERPROFILE/p:HTTPS_PROXY:NO_PROXY"
    assert passed["HTTPS_PROXY"] == "http://proxy:8080"


def test_without_proxies_wsl_is_given_the_environment_as_it_is() -> None:
    assert "WSLENV" not in Host("wsl", FakeRunner(), {"PATH": "x"}, "Ubuntu").environment()
    assert "WSLENV" not in Host("linux", FakeRunner(), {"HTTP_PROXY": "p"}).environment()


def test_the_host_runs_its_scripts_through_its_runner() -> None:
    runner = FakeRunner()
    runner.on("hello", Ran(0, b"hi\n"))
    host = Host("linux", runner, {"HTTP_PROXY": "p"})

    assert host.run("echo hello").said() == "hi\n"
    assert list(host.lines("echo hello")) == ["hi"]
    host.detached("echo hello")

    assert [call.how for call in runner.calls] == ["run", "lines", "detached"]
    assert runner.calls[0].env == {"HTTP_PROXY": "p"}


def test_what_a_command_complains_of_is_its_last_line() -> None:
    assert Ran(1, b"", b"first\nsecond\n").complaint() == "second"
    assert Ran(1, b"only out\n").complaint() == "only out"
    assert Ran(7).complaint() == "exit code 7"


def test_the_runner_of_the_system_runs_a_program_and_reads_its_lines() -> None:
    runner = SystemRunner()
    program = [sys.executable, "-c", "import sys; print(sys.stdin.read().upper())"]

    assert runner.run(program, input=b"breeze").said().strip() == "BREEZE"
    lines = runner.lines(program, input=b"a\nb")
    assert list(lines) == ["A", "B"]
    assert lines.code() == 0


def test_a_command_that_does_not_end_in_time_is_given_up() -> None:
    with pytest.raises(VoiceError) as raised:
        SystemRunner().run([sys.executable, "-c", "import time; time.sleep(30)"], timeout=0.5)

    assert raised.value.code == "timeout"


def test_a_running_command_can_be_stopped() -> None:
    lines = SystemRunner().lines([sys.executable, "-c", "import time; time.sleep(30)"])

    lines.stop()

    assert lines.code() != 0


def test_a_detached_command_is_started_apart(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    made = tmp_path / "made"
    ended = threading.Event()
    wait = subprocess.Popen[bytes].wait

    def waited(child: subprocess.Popen[bytes], timeout: float | None = None) -> int:
        code = wait(child, timeout=timeout)
        ended.set()
        return code

    monkeypatch.setattr(subprocess.Popen, "wait", waited)

    SystemRunner().detached([sys.executable, "-c", f"open({str(made)!r}, 'w').write('yes')"])

    for _ in range(100):
        if made.exists() and made.read_text() == "yes":
            break
        time.sleep(0.1)
    assert made.read_text() == "yes"
    assert ended.wait(timeout=5), "the launcher must collect the exit of a detached command"

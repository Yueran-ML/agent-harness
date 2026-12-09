"""The launcher, which stops the Breeze server once nobody has used it for a while.

Its decisions are tried with a fake server and a fake clock: no process is started.
"""

import io
import os
import subprocess
import sys
import threading
from pathlib import Path

from clavilux.voice import launcher
from clavilux.voice.install import launcher_source
from clavilux.voice.launcher import Watch, connected, copied, idle, is_request, watched

TCP = """  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid
   0: 0100007F:1EB4 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000
   1: 0100007F:1EB4 0100007F:D2F0 01 00000000:00000000 00:00000000 00000000  1000
"""
"""A table of ``/proc/net/tcp``: the server listening on 7860 (0x1EB4), and one connected."""


class Clock:
    def __init__(self) -> None:
        self.now = 1000.0

    def __call__(self) -> float:
        return self.now


class Server:
    """A fake server that runs until it is ended, and says how it was ended."""

    def __init__(self, *, stubborn: bool = False, ends: int | None = None) -> None:
        self.code = ends
        self.stubborn = stubborn
        self.ended: list[str] = []

    def poll(self) -> int | None:
        return self.code

    def terminate(self) -> None:
        self.ended.append("terminate")
        if not self.stubborn:
            self.code = -15

    def kill(self) -> None:
        self.ended.append("kill")
        self.code = -9

    def wait(self, timeout: float | None = None) -> int:
        if self.code is None:
            raise subprocess.TimeoutExpired("breeze", timeout or 0)
        return self.code


class Ticking(threading.Event):
    """An event that is never set, whose waits move a clock on instead of waiting."""

    def __init__(self, clock: Clock) -> None:
        super().__init__()
        self.clock = clock
        self.waits = 0

    def wait(self, timeout: float | None = None) -> bool:
        self.waits += 1
        self.clock.now += timeout or 0
        return False


def test_a_request_for_speech_is_a_line_of_the_log_that_names_it() -> None:
    assert is_request('INFO: 127.0.0.1:53410 - "POST /v1/audio/speech HTTP/1.1" 200 OK')
    assert not is_request('INFO: 127.0.0.1:53410 - "GET /docs HTTP/1.1" 200 OK')


def test_the_server_is_idle_after_its_minutes_without_a_request_and_nobody_connected() -> None:
    assert not idle(now=1299.0, last=1000.0, idle_seconds=300.0, busy=False)
    assert idle(now=1300.0, last=1000.0, idle_seconds=300.0, busy=False)
    assert not idle(now=5000.0, last=1000.0, idle_seconds=300.0, busy=True)


def test_an_established_connection_to_the_port_is_found_in_the_table() -> None:
    assert connected(TCP, 7860)
    assert not connected(TCP, 7861)
    listening_only = "\n".join(TCP.splitlines()[:2])
    assert not connected(listening_only, 7860)
    assert not connected("header\nshort line\n", 7860)


def test_the_log_is_copied_and_each_request_noted() -> None:
    clock = Clock()
    watch = Watch(clock)
    log = io.StringIO()
    clock.now = 1100.0

    copied(["loading\n", '"POST /v1/audio/speech HTTP/1.1" 200\n'], log, watch)

    assert log.getvalue() == 'loading\n"POST /v1/audio/speech HTTP/1.1" 200\n'
    assert watch.last() == 1100.0


def test_the_server_is_ended_once_idle() -> None:
    clock = Clock()
    server = Server()
    stopping = Ticking(clock)

    code = watched(
        server,
        Watch(clock),
        idle_seconds=60.0,
        port_busy=lambda: False,
        clock=clock,
        stopping=stopping,
    )

    assert code == 0
    assert server.ended == ["terminate"]
    assert clock.now == 1060.0


def test_an_open_connection_keeps_it_and_its_minutes_count_from_its_end() -> None:
    clock = Clock()
    server = Server()
    busy_until = 1200.0

    watched(
        server,
        Watch(clock),
        idle_seconds=60.0,
        port_busy=lambda: clock.now < busy_until,
        clock=clock,
        stopping=Ticking(clock),
    )

    assert server.ended == ["terminate"]
    # Its end is seen at the first look after it.
    assert clock.now >= busy_until + 60.0 - launcher.CHECK_SECONDS


def test_a_server_that_does_not_end_when_asked_is_killed() -> None:
    clock = Clock()
    server = Server(stubborn=True)

    watched(
        server,
        Watch(clock),
        idle_seconds=5.0,
        port_busy=lambda: False,
        clock=clock,
        stopping=Ticking(clock),
    )

    assert server.ended == ["terminate", "kill"]


def test_the_launcher_stops_the_server_when_told_to() -> None:
    clock = Clock()
    server = Server()
    stopping = threading.Event()
    stopping.set()

    code = watched(
        server,
        Watch(clock),
        idle_seconds=300.0,
        port_busy=lambda: False,
        clock=clock,
        stopping=stopping,
    )

    assert code == 0
    assert server.ended == ["terminate"]


def test_a_server_that_ends_by_itself_gives_its_code() -> None:
    clock = Clock()

    code = watched(
        Server(ends=3),
        Watch(clock),
        idle_seconds=300.0,
        port_busy=lambda: False,
        clock=clock,
        stopping=Ticking(clock),
    )

    assert code == 3


def test_another_launcher_that_runs_is_found_by_its_file(tmp_path: Path) -> None:
    pid_file = tmp_path / "server.pid"
    assert not launcher.running_elsewhere(pid_file)
    pid_file.write_text("4242", "ascii")

    assert launcher.running_elsewhere(pid_file, alive=lambda pid: pid == 4242)
    assert not launcher.running_elsewhere(pid_file, alive=lambda pid: False)
    pid_file.write_text(str(os.getpid()), "ascii")
    assert not launcher.running_elsewhere(pid_file, alive=lambda pid: True)
    pid_file.write_text("nonsense", "ascii")
    assert not launcher.running_elsewhere(pid_file)


def test_this_process_is_alive_to_the_launcher() -> None:
    assert launcher._alive(os.getpid())  # pyright: ignore[reportPrivateUsage]


def test_a_process_that_has_ended_is_not_alive_to_the_launcher() -> None:
    child = subprocess.Popen([sys.executable, "-c", "pass"])
    child.wait()

    assert not launcher._alive(child.pid)  # pyright: ignore[reportPrivateUsage]


def test_the_launcher_comes_with_the_package_needing_only_the_standard_library() -> None:
    source = launcher_source().decode("utf-8")

    assert source == Path(launcher.__file__).read_text("utf-8")
    imported = [
        line.split()[1] for line in source.splitlines() if line.startswith(("import ", "from "))
    ]
    assert not [name for name in imported if name.split(".")[0] == "clavilux"]


def test_no_connection_is_open_to_a_port_that_nothing_uses() -> None:
    # On Linux the tables of the system are read; elsewhere there are none, and nothing is open.
    assert launcher.busy(1) is False


def test_the_launcher_is_told_its_minutes_and_its_port() -> None:
    args = launcher._arguments(["--idle-minutes", "3", "--port", "7861"])  # pyright: ignore[reportPrivateUsage]

    assert (args.idle_minutes, args.port) == (3, 7861)
    assert Path(args.home) == Path(launcher.__file__).resolve().parent

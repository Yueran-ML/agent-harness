"""The launcher of the Breeze server, which stops it once nobody has used it for a while.

It is copied into the install, inside WSL or Linux, and run there by the Python of the install::

    python launcher.py --idle-minutes 5 --port 7860

It starts the API of Breeze as its child, from the code of the install with its weights, and
copies what the child writes into ``server.log``. It writes its own process id into
``server.pid``. When no request for speech (a line of the log that holds ``/v1/audio/speech``)
has come for ``--idle-minutes`` and no connection to the port is open, it ends the child and
then itself, so that the graphics memory is given back, whoever started it. It does so on
SIGTERM too. Where another launcher of the same install runs already, it ends at once.

It needs nothing but the standard library of Python, and is no part of Breeze: it is
Clavilux's own, under the licence of Clavilux.
"""

import argparse
import os
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Callable, Iterable
from pathlib import Path
from typing import Protocol, TextIO

__all__ = [
    "Watch",
    "connected",
    "copied",
    "idle",
    "is_request",
    "main",
    "running_elsewhere",
    "watched",
]

SPEECH = "/v1/audio/speech"
"""What a line of the log of the server holds when speech was asked for."""
CHECK_SECONDS = 5.0
"""How often the launcher looks whether the server is idle."""
ENDING_SECONDS = 15.0
"""How long the server is given to end before it is killed."""
_ESTABLISHED = "01"
"""The state of an established connection in ``/proc/net/tcp``."""


def is_request(line: str) -> bool:
    """Whether a line of the log of the server tells of a request for speech."""
    return SPEECH in line


def idle(now: float, last: float, idle_seconds: float, busy: bool) -> bool:
    """Whether the server is to stop: asked nothing for ``idle_seconds``, and nobody connected."""
    return not busy and now - last >= idle_seconds


def connected(table: str, port: int) -> bool:
    """Whether a table of ``/proc/net/tcp`` (or ``tcp6``) has an established connection to ``port``.

    Each line after the first is a connection: its number, its local address as ``ADDR:PORT`` in
    hexadecimal, its remote address, and its state.
    """
    for line in table.splitlines()[1:]:
        fields = line.split()
        if len(fields) < 4:
            continue
        local, state = fields[1], fields[3]
        if state == _ESTABLISHED and local.rsplit(":", 1)[-1].upper() == f"{port:04X}":
            return True
    return False


def busy(port: int) -> bool:
    """Whether a connection to ``port`` is open on this machine: a request still being answered."""
    for name in ("/proc/net/tcp", "/proc/net/tcp6"):
        try:
            table = Path(name).read_text(encoding="ascii", errors="replace")
        except OSError:
            continue
        if connected(table, port):
            return True
    return False


class Watch:
    """When the server was last used: the last request for speech, or the last open connection."""

    def __init__(self, clock: Callable[[], float]) -> None:
        self._clock = clock
        self._last = clock()
        self._lock = threading.Lock()

    def heard(self, line: str) -> None:
        """Take note of a line of the log: a request for speech is a use."""
        if is_request(line):
            self.used()

    def used(self) -> None:
        """Take note of a use, now."""
        with self._lock:
            self._last = self._clock()

    def last(self) -> float:
        """When the server was last used, by the clock of the watch."""
        with self._lock:
            return self._last


def copied(lines: Iterable[str], log: TextIO, watch: Watch) -> None:
    """Copy what the server writes into its log, taking note of each request."""
    for line in lines:
        log.write(line)
        log.flush()
        watch.heard(line)


class Child(Protocol):
    """The server, as the launcher sees it."""

    def poll(self) -> int | None:
        """Its exit code, or ``None`` while it runs."""
        ...

    def terminate(self) -> None:
        """Ask it to end."""
        ...

    def kill(self) -> None:
        """End it."""
        ...

    def wait(self, timeout: float | None = None) -> int:
        """Wait for it to end."""
        ...


def ended(child: Child) -> int:
    """End the server: asked first, killed where it does not end in time."""
    child.terminate()
    try:
        return child.wait(timeout=ENDING_SECONDS)
    except subprocess.TimeoutExpired:
        child.kill()
        return child.wait()


def watched(
    child: Child,
    watch: Watch,
    *,
    idle_seconds: float,
    port_busy: Callable[[], bool],
    clock: Callable[[], float],
    stopping: threading.Event,
) -> int:
    """Wait until the server ends, is idle, or the launcher is told to stop; and see it end.

    An open connection is a use: a long answer is not cut off, and the time of idleness counts
    from its end.

    Returns:
        The exit code of the server where it ended by itself, else 0.
    """
    while True:
        code = child.poll()
        if code is not None:
            return code
        if stopping.is_set():
            ended(child)
            return 0
        connected = port_busy()
        if connected:
            watch.used()
        elif idle(clock(), watch.last(), idle_seconds, busy=connected):
            ended(child)
            return 0
        stopping.wait(CHECK_SECONDS)


def _alive(pid: int) -> bool:
    if sys.platform == "win32":  # pragma: windows only
        return _alive_on_windows(pid)
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


if sys.platform == "win32":  # pragma: windows only

    def _alive_on_windows(pid: int) -> bool:
        # Not os.kill(pid, 0): on Windows a signal of 0 is CTRL_C_EVENT, which is sent to every
        # process of the console.
        import ctypes

        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        query_limited_information, still_active, access_denied = 0x1000, 259, 5
        handle = kernel32.OpenProcess(query_limited_information, False, pid)
        if not handle:
            return ctypes.get_last_error() == access_denied
        try:
            code = ctypes.c_ulong()
            read = kernel32.GetExitCodeProcess(handle, ctypes.byref(code))
            return bool(read) and code.value == still_active
        finally:
            kernel32.CloseHandle(handle)


def running_elsewhere(pid_file: Path, alive: Callable[[int], bool] = _alive) -> bool:
    """Whether another launcher runs, as its file of the process id says."""
    try:
        pid = int(pid_file.read_text(encoding="ascii").strip())
    except (OSError, ValueError):
        return False
    if pid <= 1 or pid == os.getpid() or not alive(pid):
        return False
    if alive is _alive and sys.platform.startswith("linux"):
        try:
            args = Path(f"/proc/{pid}/cmdline").read_bytes().split(b"\x00")
        except OSError:
            return False
        return os.fsencode(pid_file.parent / "launcher.py") in args
    return True


def _arguments(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Start the Breeze server, and stop it when idle.")
    parser.add_argument("--idle-minutes", type=int, default=5)
    parser.add_argument("--port", type=int, default=7860)
    parser.add_argument("--home", default=str(Path(__file__).resolve().parent))
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:  # pragma: no cover - runs inside WSL or Linux
    """Start the server, and see it end. Returns the exit code of the launcher."""
    args = _arguments(argv)
    home = Path(args.home)
    pid_file = home / "server.pid"
    if running_elsewhere(pid_file):
        return 0
    pid_file.write_text(str(os.getpid()), encoding="ascii")
    stopping = threading.Event()

    def stop(_signal: int, _frame: object) -> None:
        stopping.set()

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)
    hangup = getattr(signal, "SIGHUP", None)
    if hangup is not None:
        # Whatever started it may go away: the launcher ends when the server is idle.
        signal.signal(hangup, signal.SIG_IGN)
    try:
        with (home / "server.log").open("w", encoding="utf-8", errors="replace") as log:
            child = subprocess.Popen(
                [
                    sys.executable,
                    "-u",
                    "-m",
                    "breeze_infer.api",
                    str(home / "weights"),
                    "--host",
                    "127.0.0.1",
                    "--port",
                    str(args.port),
                ],
                cwd=home / "code",
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                env={**os.environ, "PYTHONUNBUFFERED": "1"},
                text=True,
                encoding="utf-8",
                errors="replace",
            )
            watch = Watch(time.monotonic)
            assert child.stdout is not None
            reading = threading.Thread(
                target=copied, args=(child.stdout, log, watch), name="log", daemon=True
            )
            reading.start()
            code = watched(
                child,
                watch,
                idle_seconds=args.idle_minutes * 60.0,
                port_busy=lambda: busy(args.port),
                clock=time.monotonic,
                stopping=stopping,
            )
            reading.join(timeout=5.0)
            return code
    finally:
        if pid_file.exists() and pid_file.read_text(encoding="ascii").strip() == str(os.getpid()):
            pid_file.unlink()


if __name__ == "__main__":  # pragma: no cover - run as a program of its own
    raise SystemExit(main())

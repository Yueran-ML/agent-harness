"""What ends the commands of this process when it is killed, on macOS: the reaper.

A command runs as the first of a session and a process group of its own, and
:func:`columbina.process.run` stops that group when the command is over. On
Windows a job of the system does more: it ends what is in it once this process
has ended, however it ended, killed included. macOS has no such job, so this
process starts a small one for it, the reaper: the Python of this process,
running this file.

This process tells the reaper of each command as the command starts, with a
line ``+<pid>`` on the input of the reaper, which only this process holds open.
The reaper watches each command with a kqueue until it ends: as the process
that it is, and not by its number. As a command ends, the reaper kills what is
left of its group. Once its input closes, as it does however this process ends,
the reaper kills the groups of the commands that are still there, and ends.

The system gives the number of a process to no other while the process is
there, one that has ended and is not yet waited for included, and the number of
a group to no new process while the group has a process in it. So the reaper
kills a group only while the command that leads it is watched, or as it hears
that the command has ended: the group is then the one that the command made, or
what is left of it, or none. A command may have ended before the reaper hears
of it, and the system then says that there is no such process. Its group is
killed all the same: the reaper hears of it a moment after it started, and only
once the group is empty can another program come to have its number, after the
system has given out the other numbers, of which macOS has a hundred thousand.

The reaper is started with the first command, and is told of the ones after it
as well. It says that it runs with a line on its output, which a thread of this
process waits for, so that no event loop does. Where no reaper can be started,
or it does not say that it runs, that is logged once, as a warning, and none is
started again: the commands are then stopped by this process alone, as on
Linux. Where the reaper is found gone as it is told of a command, another is
started, once, and it is told of that command and the ones after it.

The reaper leads a session of its own, so that Ctrl+C in a terminal, or the
desktop killing the group of this process, leaves it to end after this process.
It holds nothing of this process: not its output, nor its errors, which the
desktop reads to their ends, nor its working directory. It reads no variable of
Python, no folder of the user and no site, and so it imports the standard
library alone, like this file.
"""

import contextlib
import errno
import logging
import os
import select
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Sequence
from pathlib import Path
from typing import NoReturn

__all__ = ["watch"]

logger = logging.getLogger(__name__)

_READY = b"reaping\n"
"""What the reaper writes on its output once it runs, and nothing else.

A program that is not the reaper does not write it.
"""

_READY_SECONDS = 10.0
"""How long a reaper that was started is waited for to say that it runs."""

_LARGEST = 2**31 - 1
"""The largest value of a ``pid_t``: no number above it is the number of a process."""


def _leader(line: bytes) -> int | None:
    """Return the command that a line ``+<pid>`` tells of, or ``None`` for any other line."""
    text = line.rstrip()
    digits = text[1:]
    if not text.startswith(b"+") or not digits.isdigit():
        return None
    number = int(digits)
    # Never the reaper itself nor every process of the user: only a process above the first.
    return number if 1 < number <= _LARGEST else None


class _Watched:
    """The commands that the reaper watches, and the groups that it kills because of them.

    A group is killed only while the command that leads it is watched, or as
    the end of that command is heard of. The module says why such a group is
    never one of another program.
    """

    __slots__ = ("_leaders",)

    def __init__(self) -> None:
        self._leaders: set[int] = set()

    def told(self, line: bytes) -> int | None:
        """Take a line that the reaper is told, and return the command that it names, if any.

        That command is watched from now on.
        """
        leader = _leader(line)
        if leader is not None:
            self._leaders.add(leader)
        return leader

    def ended(self, leader: int, error: int) -> bool:
        """Take what the system says of a command, and tell whether its group is to be killed now.

        The command is watched no longer, whatever the answer.

        Args:
            leader: The command.
            error: 0 if it has ended. Otherwise the error with which the
                system refused to watch it: ``ESRCH`` where it had ended
                already, and then its group is killed as well. With any other
                error it may run on, and it is left alone.
        """
        self._leaders.discard(leader)
        return error in (0, errno.ESRCH)

    def left(self) -> list[int]:
        """Return the commands still watched: their groups are killed as the reaper ends."""
        return sorted(self._leaders)


def watch(leader: int) -> None:
    """Have the group that a command leads killed once that group is left behind.

    The reaper kills what is left of the group when the command ends, and the
    whole group when this process ends before the command. It is started here
    the first time. This never fails, and it waits for nothing that the reaper
    does: where no reaper runs, nothing is done, and that was logged once. Only
    macOS has a reaper, and elsewhere nothing is done either.

    Args:
        leader: The command, which leads a process group of its own.
    """
    if sys.platform == "darwin":  # pragma: macos only
        _REAPERS.watch(leader)


if sys.platform == "darwin":  # pragma: macos only
    _PROGRAM = (sys.executable, "-I", "-S", "-B", str(Path(__file__).resolve()))
    """What the reaper is started with: the Python of this process, isolated, and this file."""

    def _greeted(said: int, within: float) -> str | None:
        """Wait no longer than ``within`` for a reaper to write on ``said`` that it runs.

        Returns:
            ``None`` if it did, or else why it is taken for no reaper.
        """
        until = time.monotonic() + within
        heard = b""
        try:
            waiting = select.poll()
            waiting.register(said, select.POLLIN)
            while len(heard) < len(_READY) and b"\n" not in heard:
                left = until - time.monotonic()
                if left <= 0:
                    return f"the reaper did not say within {within:g} seconds that it runs"
                if not waiting.poll(left * 1000):
                    continue
                chunk = os.read(said, 64)
                if not chunk:
                    return "the reaper ended before it said that it runs"
                heard += chunk
        except OSError as error:
            return f"what the reaper said could not be read: {error}"
        if heard != _READY:
            return f"the reaper said {heard!r}, not that it runs"
        return None

    def _told(running: subprocess.Popen[bytes], line: bytes) -> bool:
        """Write a line on the input of a reaper, and tell whether it was taken."""
        assert running.stdin is not None
        try:
            # A line this short goes into the pipe whole or not at all, and at once.
            os.write(running.stdin.fileno(), line)
        except OSError:
            return False
        return True

    class _Reapers:
        """The reaper of this process: the one that runs, and whether none is to be started.

        Args:
            program: What a reaper is started with.
        """

        __slots__ = ("_failed", "_lock", "_program", "_running")

        def __init__(self, program: Sequence[str]) -> None:
            self._program = tuple(program)
            # Commands start in the event loop, of which a process may run several, and a
            # reaper is let go of in the thread that waits for it.
            self._lock = threading.Lock()
            self._running: subprocess.Popen[bytes] | None = None
            self._failed = False

        def watch(self, leader: int) -> None:
            """Tell the reaper of a command, as :func:`watch` says."""
            line = b"+%d\n" % leader
            with self._lock:
                for _ in range(2):
                    running = self._started()
                    if running is None:
                        return
                    if _told(running, line):
                        return
                    # It has gone, or takes in nothing more: another is started, once.
                    self._let_go(running)
                self._fail("the reaper could not be told of a command")

        def _started(self) -> subprocess.Popen[bytes] | None:
            """Return the reaper that runs, started now if none does, or ``None`` if none is to."""
            if self._running is not None or self._failed:
                return self._running
            try:
                started = subprocess.Popen(
                    self._program,
                    stdin=subprocess.PIPE,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.DEVNULL,
                    cwd="/",
                    env={},
                    start_new_session=True,
                )
            # A Python that does not know where its own program is names none: a TypeError.
            except (OSError, TypeError, ValueError, subprocess.SubprocessError) as error:
                self._fail(f"no reaper could be started: {error}")
                return None
            assert started.stdin is not None
            assert started.stdout is not None
            self._running = started
            attending = threading.Thread(
                target=self._attend, args=(started,), name="reaper", daemon=True
            )
            try:
                # Whatever happens to the reaper, telling it of a command does not wait for it.
                os.set_blocking(started.stdin.fileno(), False)
                attending.start()
            except (OSError, RuntimeError) as error:
                self._let_go(started)
                started.stdout.close()
                started.wait()
                self._fail(f"the reaper could not be looked after: {error}")
                return None
            return started

        def _attend(self, running: subprocess.Popen[bytes]) -> None:
            """Wait for a reaper that was started to say that it runs, and then for its end."""
            assert running.stdout is not None
            with running.stdout as said:
                why = _greeted(said.fileno(), _READY_SECONDS)
            if why is not None:
                with self._lock:
                    # One that was let go of meanwhile was killed, and could not say it.
                    if self._running is running:
                        self._let_go(running)
                        self._fail(why)
            running.wait()

        def _let_go(self, running: subprocess.Popen[bytes]) -> None:
            """Kill a reaper, and let go of it: what it watches is no longer killed by it.

            It is killed before its input is closed, which would have it kill
            what it watches.
            """
            with contextlib.suppress(OSError):
                running.kill()
            assert running.stdin is not None
            with contextlib.suppress(OSError):
                running.stdin.close()
            if self._running is running:
                self._running = None

        def _fail(self, why: str) -> None:
            """Start no reaper from now on, and write down why, once."""
            if self._failed:
                return
            self._failed = True
            logger.warning(
                "a command that runs when this process is killed goes on, with what it started: %s",
                why,
            )

    _REAPERS = _Reapers(_PROGRAM)
    """The reaper of this process."""

    def _kill_group(leader: int) -> None:  # pragma: no cover - the reaper runs it
        """Kill the group that a command leads, or what is left of it, if anything is."""
        # A process of the group may run as somebody else, and is then not for the reaper to kill.
        with contextlib.suppress(OSError):
            os.killpg(leader, signal.SIGKILL)

    def _end(watched: _Watched) -> NoReturn:  # pragma: no cover - the reaper runs it
        """Kill the groups of the commands that are still watched, and end."""
        for leader in watched.left():
            _kill_group(leader)
        sys.exit(0)

    def serve() -> NoReturn:  # pragma: no cover - it runs in a process of its own
        """Be the reaper: watch the commands that the input tells of, until it closes.

        Then kill the groups of those that are still there, and end.
        """
        queue = select.kqueue()
        # It runs, which is what the process that started it waits for. That process may be
        # gone already, and then the lines that it left on the input are read all the same.
        with contextlib.suppress(OSError):
            os.write(1, _READY)
        watched = _Watched()
        changes: list[select.kevent] = [select.kevent(0, select.KQ_FILTER_READ, select.KQ_EV_ADD)]
        said = b""
        while True:
            try:
                # Room for an error of each change, as well as for what happened.
                events = queue.control(changes, len(changes) + 16)
            except OSError:
                _end(watched)
            changes = []
            for event in events:
                if event.filter == select.KQ_FILTER_PROC:
                    error = event.data if event.flags & select.KQ_EV_ERROR else 0
                    if watched.ended(event.ident, error):
                        _kill_group(event.ident)
                elif event.filter == select.KQ_FILTER_READ:
                    try:
                        chunk = os.read(0, 4096)
                    except OSError:
                        chunk = b""
                    if not chunk:
                        _end(watched)
                    *lines, said = (said + chunk).split(b"\n")
                    for line in lines:
                        leader = watched.told(line)
                        if leader is not None:
                            changes.append(
                                select.kevent(
                                    leader,
                                    select.KQ_FILTER_PROC,
                                    select.KQ_EV_ADD | select.KQ_EV_ONESHOT,
                                    select.KQ_NOTE_EXIT,
                                )
                            )


if sys.platform == "darwin" and __name__ == "__main__":  # pragma: no cover - the reaper itself
    serve()

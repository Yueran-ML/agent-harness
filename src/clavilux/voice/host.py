"""Where Breeze runs, and how a command reaches it there.

On Windows it runs in WSL: a command is ``wsl.exe -d <distro> --exec bash -lc <script>``, given
to bash as it is, where ``--`` would have the default shell of the distribution read it again. On
Linux it runs on the machine itself: ``bash -lc <script>``. On macOS it does not run at all, for
want of CUDA. Every command goes through a :class:`Runner`, which the tests replace with a fake
one, so that no test runs ``wsl.exe``, ``nvidia-smi`` or ``bash``.

A program without a console that starts ``wsl.exe`` would have Windows open a window for it: the
runner starts every command without one. A server is started *detached*: apart from the console
and the job of this process, so that it outlives it.
"""

import codecs
import os
import shlex
import subprocess
import sys
import threading
from collections.abc import Callable, Iterator, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Literal, Protocol

from clavilux.voice.settings import VoiceError

__all__ = [
    "Distro",
    "Host",
    "Lines",
    "Platform",
    "Ran",
    "Runner",
    "SystemRunner",
    "decoded",
    "distros_of",
    "platform_of",
]

Platform = Literal["wsl", "linux", "unsupported"]
"""Where Breeze runs on this machine: in WSL, on Linux itself, or nowhere."""

PROXIES = ("HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY", "https_proxy", "http_proxy", "no_proxy")
"""The variables of a proxy that are passed on to WSL where they are set."""

if sys.platform == "win32":  # pragma: windows only
    _HIDDEN: dict[str, Any] = {"creationflags": subprocess.CREATE_NO_WINDOW}
else:  # pragma: posix only
    _HIDDEN: dict[str, Any] = {}


def platform_of(system: str = sys.platform) -> Platform:
    """Where Breeze runs on a system that ``sys.platform`` names."""
    if system == "win32":
        return "wsl"
    if system.startswith("linux"):
        return "linux"
    return "unsupported"


@dataclass(frozen=True)
class Ran:
    """A command that ran to its end: its exit code and what it wrote."""

    code: int
    out: bytes = b""
    err: bytes = b""

    def said(self) -> str:
        """What it wrote on its output, as text."""
        return decoded(self.out)

    def complaint(self) -> str:
        """The last line that it wrote of what went wrong, or of its output where it wrote none."""
        lines = (decoded(self.err) or decoded(self.out)).strip().splitlines()
        return lines[-1].strip() if lines else f"exit code {self.code}"


class Lines:
    """The lines that a running command writes, its output and its errors together.

    Its exit code is known once they end.
    """

    def __init__(self, lines: Iterator[str], code: Callable[[], int], stop: Callable[[], None]):
        self._lines = lines
        self._code = code
        self._stop = stop

    def __iter__(self) -> Iterator[str]:
        return self._lines

    def code(self) -> int:
        """Wait for the command to end, and return its exit code."""
        return self._code()

    def stop(self) -> None:
        """End the command, if it still runs."""
        self._stop()


class Runner(Protocol):
    """Runs commands: those of WSL, of bash and of ``nvidia-smi``."""

    def run(
        self,
        argv: Sequence[str],
        *,
        input: bytes | None = None,
        timeout: float = 30.0,
        env: Mapping[str, str] | None = None,
    ) -> Ran:
        """Run a command to its end, and return what it wrote. This blocks.

        Raises:
            OSError: It could not be started: its program is not there.
            VoiceError: It did not end in ``timeout`` seconds (``timeout``).
        """
        ...

    def lines(
        self,
        argv: Sequence[str],
        *,
        input: bytes | None = None,
        env: Mapping[str, str] | None = None,
    ) -> Lines:
        """Start a command, and return the lines that it writes as it writes them.

        Raises:
            OSError: It could not be started.
        """
        ...

    def detached(self, argv: Sequence[str], *, env: Mapping[str, str] | None = None) -> None:
        """Start a command that outlives this program, apart from its console. This blocks.

        Raises:
            OSError: It could not be started.
        """
        ...


def _command(argv: Sequence[str]) -> list[str]:
    if sys.platform == "win32" and argv[0].lower() == "wsl.exe":
        root = Path(os.environ.get("SYSTEMROOT", r"C:\Windows"))
        if not root.is_absolute():
            raise OSError("Windows system directory is not an absolute path")
        return [str(root / "System32" / "wsl.exe"), *argv[1:]]
    return list(argv)


class SystemRunner:
    """Runs commands on this machine, never in a window of their own."""

    def run(
        self,
        argv: Sequence[str],
        *,
        input: bytes | None = None,
        timeout: float = 30.0,
        env: Mapping[str, str] | None = None,
    ) -> Ran:
        """See :meth:`Runner.run`."""
        try:
            done = subprocess.run(
                _command(argv),
                input=input,
                capture_output=True,
                timeout=timeout,
                env=None if env is None else dict(env),
                check=False,
                **_HIDDEN,
            )
        except subprocess.TimeoutExpired:
            raise VoiceError(
                "timeout", f"{argv[0]} did not answer in {timeout:g} seconds"
            ) from None
        return Ran(done.returncode, done.stdout, done.stderr)

    def lines(
        self,
        argv: Sequence[str],
        *,
        input: bytes | None = None,
        env: Mapping[str, str] | None = None,
    ) -> Lines:
        """See :meth:`Runner.lines`."""
        command = _command(argv)
        if input is None:
            # Keep stdin open as a lifetime signal even across the Windows/WSL boundary.
            # Stop just this install's process group when the owning process exits.
            command[-1] = (
                "setsid bash -c "
                + shlex.quote(command[-1])
                + """ </dev/null &
job=$!
trap 'kill -TERM -- "-$job" 2>/dev/null || true' HUP TERM INT
while kill -0 "$job" 2>/dev/null; do
    read -r -t 0.4 || {
        if [ "$?" -le 128 ]; then
            kill -TERM -- "-$job" 2>/dev/null || true
            break
        fi
    }
done
wait "$job"
"""
            )
        process = subprocess.Popen(
            command,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            env=None if env is None else dict(env),
            **_HIDDEN,
        )
        if input is not None:
            assert process.stdin is not None
            with process.stdin:
                process.stdin.write(input)

        def read() -> Iterator[str]:
            assert process.stdout is not None
            with process.stdout:
                for raw in iter(process.stdout.readline, b""):
                    yield raw.decode("utf-8", errors="replace").rstrip("\r\n")

        def stop() -> None:
            if process.stdin is not None:
                process.stdin.close()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
            if process.stdout is not None:
                process.stdout.close()

        return Lines(read(), process.wait, stop)

    def detached(self, argv: Sequence[str], *, env: Mapping[str, str] | None = None) -> None:
        """See :meth:`Runner.detached`."""

        def started(**apart: Any) -> None:
            child = subprocess.Popen(
                _command(argv),
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                env=None if env is None else dict(env),
                **apart,
            )
            # Collect each exit even if no more commands are launched. The daemon
            # lets the server outlive this process without delaying shutdown.
            threading.Thread(target=child.wait, daemon=True, name="voice-wait").start()

        if sys.platform == "win32":  # pragma: windows only
            flags = subprocess.CREATE_NEW_PROCESS_GROUP | subprocess.CREATE_NO_WINDOW
            try:
                started(creationflags=flags | subprocess.CREATE_BREAKAWAY_FROM_JOB)
            except PermissionError:
                # A job that lets no process break away: the server stays in it.
                started(creationflags=flags)
        else:  # pragma: posix only
            started(start_new_session=True)


def decoded(raw: bytes) -> str:
    """Text that a command wrote: UTF-16 as ``wsl.exe`` writes it, else UTF-8.

    ``wsl.exe -l`` writes UTF-16LE, unless ``WSL_UTF8`` is set; nothing else that is run here
    writes NUL characters.
    """
    if raw.startswith(codecs.BOM_UTF16_LE) or (len(raw) > 1 and b"\x00" in raw):
        return raw.decode("utf-16-le", errors="replace").lstrip("﻿")
    return raw.decode("utf-8", errors="replace")


@dataclass(frozen=True)
class Distro:
    """A distribution of WSL: its name, whether it is the default one, and its version of WSL."""

    name: str
    default: bool
    version: int


def distros_of(listed: str) -> list[Distro]:
    """The distributions that ``wsl.exe -l -v`` lists.

    Its first line names the columns, in the language of the system. Each other line is a name,
    a state and a version, the default one marked with ``*``. A line that is not that, such as
    what is said where there are none, is no distribution. Docker Desktop's own distributions
    (``docker-desktop``, ``docker-desktop-data``) hold no userland to install into: left out.
    """
    found: list[Distro] = []
    for line in listed.splitlines()[1:]:
        stripped = line.strip()
        default = stripped.startswith("*")
        parts = stripped.removeprefix("*").split()
        if len(parts) >= 3 and parts[-1].isdigit() and not parts[0].startswith("docker-desktop"):
            found.append(Distro(parts[0], default, int(parts[-1])))
    return found


@dataclass(frozen=True)
class Host:
    """Where commands of Breeze run: a distribution of WSL, or Linux itself.

    Attributes:
        platform: ``wsl`` or ``linux``.
        runner: What runs them.
        env: The environment of this program.
        distro: The distribution of WSL, for ``wsl``.
    """

    platform: Platform
    runner: Runner
    env: Mapping[str, str]
    distro: str | None = None

    def argv(self, script: str) -> list[str]:
        """The command that runs a script of bash where Breeze is, in a shell that logs in."""
        if self.platform == "wsl":
            return ["wsl.exe", "-d", self.distro or "", "--exec", "bash", "-lc", script]
        return ["bash", "-lc", script]

    def environment(self) -> dict[str, str]:
        """The environment of a command: this program's, its proxies passed on to WSL.

        WSL passes on only the variables that ``WSLENV`` names.
        """
        env = dict(self.env)
        if self.platform != "wsl":
            return env
        named = [one for one in env.get("WSLENV", "").split(":") if one]
        for proxy in PROXIES:
            if env.get(proxy) and proxy not in named:
                named.append(proxy)
        if named:
            env["WSLENV"] = ":".join(named)
        return env

    def run(self, script: str, *, input: bytes | None = None, timeout: float = 30.0) -> Ran:
        """Run a script where Breeze is, to its end. This blocks. See :meth:`Runner.run`."""
        return self.runner.run(
            self.argv(script), input=input, timeout=timeout, env=self.environment()
        )

    def lines(self, script: str) -> Lines:
        """Start a script where Breeze is, and read its lines. See :meth:`Runner.lines`."""
        return self.runner.lines(self.argv(script), env=self.environment())

    def detached(self, script: str) -> None:
        """Start a script where Breeze is, to outlive this program. See :meth:`Runner.detached`."""
        self.runner.detached(self.argv(script), env=self.environment())

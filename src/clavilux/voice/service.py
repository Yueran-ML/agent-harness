"""The voice of Clavilux: Breeze installed, started, asked and stopped, as the user set it up.

``clavilux voice`` (:mod:`clavilux.apps.voice_command`) and the agent's tool
(:mod:`clavilux.video.voice_tools`) both do what they do through :class:`Voice`. The desktop never
talks to Breeze or to WSL itself.

The server is reached at ``http://127.0.0.1:<port>``, WSL passing that on to the distribution,
or at the address of a server that the user runs, where one is set: nothing is installed,
started or stopped then. The server that Clavilux starts stops by itself after some idle minutes
(:mod:`clavilux.voice.launcher`). It answers one request at a time, so a generation waits for
another one to finish, in this process or another, by a lock in the home of the program.
"""

import asyncio
import contextlib
import json
import socket
import tempfile
import time
import wave
from collections.abc import AsyncGenerator, Callable, Mapping
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path
from typing import Any, cast

import httpx

from clavilux.session.lock import acquire
from clavilux.voice import install as installing
from clavilux.voice import settings as chosen
from clavilux.voice import voices
from clavilux.voice.breeze import (
    CODE_COMMIT,
    LICENCE_URL,
    LINUX_HOME,
    MEMORY_MIB,
    READY_SECONDS,
    SAMPLE_RATE,
    WEIGHTS_REVISION,
)
from clavilux.voice.host import (
    Host,
    Platform,
    Runner,
    SystemRunner,
    decoded,
    distros_of,
    platform_of,
)
from clavilux.voice.reference import Cutter, prepared
from clavilux.voice.settings import Settings, VoiceError
from clavilux.voice.speech import Voicing, generated, sentences

__all__ = ["DEFAULT_INSTRUCTION", "LOCK", "Told", "Voice", "Wanted", "wanted"]

Told = Callable[[dict[str, Any]], None]
"""What is told each line of progress, as the command line writes it."""

DEFAULT_INSTRUCTION = "A clear, natural narrator's voice, at a steady pace."
"""The voice where none is asked for."""
LOCK = "voice.lock"
"""The file in the home of the program whose lock is held while the server is asked."""

_TOLD_EVERY = 5.0
"""How often the wait for the server to load is told, in seconds."""
_LOOKED_AFTER = 15.0
"""After how many seconds of loading the launcher is looked for, in case it ended."""
_LOOK_EVERY = 10.0
_PROGRESS_EVERY = 0.3
"""How often the progress of speech is told at most, in seconds."""
_UNSUPPORTED = (
    "Breeze needs Linux and an NVIDIA graphics card with CUDA: it does not run on this system. "
    "A server of Breeze that runs elsewhere can be set as the address of the voice"
)
_NOT_INSTALLED = "Breeze TTS 2 is not installed: install it in Settings → AI models → Voice"
_NO_WSL = (
    "WSL is not installed: run 'wsl --install' in a terminal as administrator, restart Windows, "
    "and set up Ubuntu"
)
_NO_DISTRO = (
    "WSL has no Linux distribution: run 'wsl --install -d Ubuntu' in a terminal as administrator, "
    "and set it up"
)
_HEAD = f"""V="{LINUX_HOME}"
export PATH="$PATH:/usr/lib/wsl/lib"
"""
_IDENTITY = r"""launcher_alive() {
  case "$1" in ""|*[!0-9]*|0|1) return 1 ;; esac
  test -r "/proc/$1/cmdline" &&
    tr '\000' '\n' < "/proc/$1/cmdline" | grep -Fxq -- "$V/launcher.py"
}
"""
_LAUNCHER = (
    _IDENTITY
    + """if [ -f "$V/server.pid" ] && launcher_alive "$(cat "$V/server.pid")"; then
  echo "@@launcher"
fi
"""
)
"""Whether the launcher runs, as its file of the process id says."""
_PROBE = f"""{_HEAD}
for program in curl tar; do
  command -v "$program" >/dev/null || echo "@@missing $program"
done
if command -v nvidia-smi >/dev/null 2>&1; then
  nvidia-smi --query-gpu=name,memory.total,memory.free --format=csv,noheader,nounits \\
    2>/dev/null | head -n 1 | sed 's/^/@@gpu /'
fi
if [ -f "$V/install.json" ]; then echo "@@install $(tr -d '\\n' < "$V/install.json")"; fi
{_LAUNCHER}"""
"""What the status asks where Breeze is: its programs, its card, its install, its launcher."""
_ALIVE = f"""{_HEAD}
{_LAUNCHER}tail -n 8 "$V/server.log" 2>/dev/null | sed 's/^/@@log /'
"""
_STOP = f"""{_HEAD}
{_IDENTITY}
if [ -f "$V/server.pid" ]; then
  p="$(cat "$V/server.pid")"
  if launcher_alive "$p"; then
    kill -TERM "$p" 2>/dev/null || true
    for i in $(seq 1 40); do launcher_alive "$p" || break; sleep 0.5; done
    if launcher_alive "$p"; then echo "Voice launcher is still shutting down"; exit 1; fi
  fi
  rm -f "$V/server.pid"
fi
"""


@dataclass(frozen=True)
class Wanted:
    """What ``say`` is asked: see the contract of ``clavilux voice say``."""

    text: str
    out: Path
    voice: str | None = None
    instruction: str | None = None
    reference: Path | None = None
    start: float | None = None
    end: float | None = None
    transcript: str | None = None
    cfg_scale: float | None = None
    seed: int | None = None
    confirmed_clone: bool = False


def _text(given: Mapping[str, object], key: str) -> str | None:
    value = given.get(key)
    if value is None:
        return None
    if not isinstance(value, str):
        raise VoiceError("request", f"{key} is text")
    return value.strip() or None


def _number(given: Mapping[str, object], key: str) -> float | None:
    value = given.get(key)
    if value is None:
        return None
    if isinstance(value, bool) or not isinstance(value, int | float):
        raise VoiceError("request", f"{key} is a number")
    return float(value)


def _reference(given: Mapping[str, object]) -> Mapping[str, object] | None:
    reference = given.get("reference")
    if reference is None:
        return None
    if not isinstance(reference, dict):
        raise VoiceError("request", "reference is an object: path, start, end and transcript")
    return cast("dict[str, object]", reference)


def wanted(given: Mapping[str, object]) -> Wanted:
    """What a document of ``clavilux voice say`` asks.

    Raises:
        VoiceError: It is not such a document (``request``).
    """
    text = _text(given, "text")
    out = _text(given, "out")
    if text is None:
        raise VoiceError("request", "text is the text to say")
    if out is None or not out.lower().endswith(".wav"):
        raise VoiceError("request", "out is the path of the .wav file to write")
    reference = _reference(given)
    seed = given.get("seed")
    if seed is not None and (isinstance(seed, bool) or not isinstance(seed, int)):
        raise VoiceError("request", "seed is a whole number")
    confirmed = given.get("confirmed_clone", False)
    if not isinstance(confirmed, bool):
        raise VoiceError("request", "confirmed_clone is true or false")
    path = None if reference is None else _text(reference, "path")
    if reference is not None and path is None:
        raise VoiceError("request", "a reference names the path of its recording")
    return Wanted(
        text=text,
        out=Path(out),
        voice=_text(given, "voice"),
        instruction=_text(given, "instruction"),
        reference=None if path is None else Path(path),
        start=None if reference is None else _number(reference, "start"),
        end=None if reference is None else _number(reference, "end"),
        transcript=None if reference is None else _text(reference, "transcript"),
        cfg_scale=_number(given, "cfg_scale"),
        seed=seed,
        confirmed_clone=confirmed,
    )


_CLONE_UNCONFIRMED = (
    "This voice is cloned from a recording of a person. Only your own voice, or that of a speaker "
    "who has given permission, may be cloned: confirm that it is so (confirmed_clone) each time"
)


class Voice:
    """Breeze, as the user set it up: its status, its install, its server, and speech from it.

    Args:
        home: The home of the program, where ``voice.json`` and the saved voices are.
        env: The environment of the program: its proxies are passed on to WSL.
        runner: What runs commands; the system's where none is given.
        platform: Where Breeze runs; this machine's where none is given.
        clock: The clock that waits are timed by.
        sleep: What waits, in seconds.
    """

    def __init__(
        self,
        home: Path,
        *,
        env: Mapping[str, str] | None = None,
        runner: Runner | None = None,
        platform: Platform | None = None,
        clock: Callable[[], float] = time.monotonic,
        sleep: Callable[[float], None] = time.sleep,
    ) -> None:
        self.home = home
        self._env = dict(env or {})
        self._runner: Runner = runner or SystemRunner()
        self.platform: Platform = platform or platform_of()
        self._clock = clock
        self._sleep = sleep

    # What the user chose

    def settings(self) -> Settings:
        """What the user chose. This blocks."""
        return chosen.read(self.home)

    def changed(
        self, given: Mapping[str, object], *, now: datetime | None = None
    ) -> dict[str, Any]:
        """Keep what ``given`` changes of the settings, and return the status. This blocks."""
        chosen.write(self.home, chosen.changed(self.settings(), given, now=now))
        return self.status()

    # The status

    def status(self) -> dict[str, Any]:
        """Where Breeze stands, as ``clavilux voice status`` says. This blocks; nothing starts."""
        settings = self.settings()
        told: dict[str, Any] = {
            "platform": self.platform,
            "url": settings.address(),
            "external": bool(settings.url),
            "installed": False,
            "running": False,
            "idle_minutes": settings.idle_minutes,
            "port": settings.port,
            "problems": [],
        }
        if settings.licence_accepted is not None:
            told["licence_accepted"] = settings.licence_accepted
        if settings.url:
            told["running"] = self._ready(settings.address())
            if not told["running"]:
                _problem(told, "unreachable", f"no voice server answers at {settings.url}")
            return told
        if self.platform == "unsupported":
            told["reason"] = _UNSUPPORTED
            _problem(told, "unsupported", _UNSUPPORTED)
            return told
        host = self._host(settings, told)
        if host is None:
            return told
        launcher = self._probed(host, told)
        told["running"] = self._ready(settings.address())
        if not launcher and not told["running"] and _port_busy(settings.port):
            _problem(
                told,
                "port_busy",
                f"Port {settings.port} is already in use. Choose another voice port.",
            )
        gpu = told.get("gpu")
        if (
            gpu is not None
            and gpu["free_mib"] < MEMORY_MIB
            and not told["running"]
            and not launcher
        ):
            _problem(
                told,
                "gpu_memory",
                f"only {gpu['free_mib']} MiB of graphics memory are free, and Breeze needs "
                f"{MEMORY_MIB} MiB: close a game or another model that holds it",
            )
        return told

    def _host(self, settings: Settings, told: dict[str, Any]) -> Host | None:
        """Where Breeze runs, and the distributions of WSL; ``None`` where there is nowhere."""
        if self.platform == "linux":
            return Host("linux", self._runner, self._env)
        try:
            ran = self._runner.run(["wsl.exe", "-l", "-v"], timeout=15.0)
        except OSError:
            _problem(told, "no_wsl", _NO_WSL)
            return None
        except VoiceError as error:
            _problem(told, "probe", f"Could not query WSL: {error}")
            return None
        if ran.code != 0:
            # WSL can report an empty list with a nonzero exit, followed by install hints.
            output = (decoded(ran.out) + "\n" + decoded(ran.err)).casefold()
            if "no installed distributions" in output or "没有已安装的分发" in output:
                _problem(told, "no_distro", _NO_DISTRO)
            else:
                _problem(told, "probe", f"Could not list WSL distributions: {ran.complaint()}")
            return None
        found = distros_of(decoded(ran.out))
        if not found:
            _problem(told, "no_distro", _NO_DISTRO)
            return None
        told["distros"] = [one.name for one in found]
        default = next((one for one in found if one.default), found[0])
        distro = next((one for one in found if one.name == settings.distro), None)
        if settings.distro is not None and distro is None:
            told["distro"] = settings.distro
            _problem(
                told,
                "missing_distro",
                f"WSL no longer has {settings.distro}. Select an installed distribution.",
            )
            return None
        distro = distro or default
        told["distro"] = distro.name
        if distro.version < 2:
            _problem(
                told,
                "wsl1",
                f"{distro.name} runs on WSL 1, which cannot reach the graphics card: run "
                f"'wsl --set-version {distro.name} 2' in a terminal",
            )
            return None
        return Host("wsl", self._runner, self._env, distro.name)

    def _probed(self, host: Host, told: dict[str, Any]) -> bool:
        """Ask where Breeze is for its programs, card and install; and whether its launcher runs."""
        where = _where(host)
        try:
            ran = host.run(_PROBE, timeout=30.0)
        except (OSError, VoiceError) as error:
            _problem(told, "probe", f"{where} could not be asked: {error}")
            return False
        if ran.code != 0:
            _problem(told, "probe", f"{where} could not be asked: {ran.complaint()}")
            return False
        lines = [line.strip() for line in ran.said().splitlines() if line.startswith("@@")]
        missing = [line.split()[1] for line in lines if line.startswith("@@missing ")]
        if missing:
            _problem(
                told,
                "no_curl",
                f"{where} lacks {', '.join(missing)}: install them there, as with "
                "'sudo apt install curl tar'",
            )
        gpu = next(
            (line.removeprefix("@@gpu ") for line in lines if line.startswith("@@gpu ")), None
        )
        parts = [] if gpu is None else [one.strip() for one in gpu.rsplit(",", 2)]
        if len(parts) == 3 and parts[1].isdigit() and parts[2].isdigit():
            told["gpu"] = {"name": parts[0], "total_mib": int(parts[1]), "free_mib": int(parts[2])}
        else:
            _problem(
                told,
                "no_gpu",
                f"nvidia-smi does not work in {where}: Breeze needs an NVIDIA graphics card, and "
                "on Windows the NVIDIA driver of Windows, which brings it to WSL",
            )
        record = next(
            (line.removeprefix("@@install ") for line in lines if line.startswith("@@install ")),
            None,
        )
        install = _install_record(record)
        if install is not None:
            told["install"] = install
        if (
            install is not None
            and install["code"] == CODE_COMMIT
            and install["weights"] == WEIGHTS_REVISION
        ):
            told["installed"] = True
        elif install is not None:
            _problem(
                told,
                "not_installed",
                "an older Breeze is installed: install it again to bring it up to date",
            )
        else:
            _problem(told, "not_installed", _NOT_INSTALLED)
        return "@@launcher" in lines

    def _ready(self, url: str) -> bool:
        """Whether a server answers at ``url``, ready. This blocks for two seconds at most."""
        # No proxy of the environment stands between: the server is on this machine, or the
        # user's own nearby. A plain address needs no certificates loaded.
        try:
            with httpx.Client(
                timeout=httpx.Timeout(2.0, connect=1.0),
                trust_env=False,
                verify=url.startswith("https:"),
            ) as client:
                response = client.get(f"{url.rstrip('/')}/openapi.json")
                if response.status_code != 200:
                    return False
                data = response.json()
                paths = cast("dict[str,Any]", data).get("paths") if isinstance(data, dict) else None
                return isinstance(paths, dict) and "/v1/audio/speech" in paths
        except (httpx.HTTPError, ValueError):
            return False

    def _usable(self) -> tuple[Settings, Host, dict[str, Any]]:
        """Where Breeze is installed and can run, with its status.

        Raises:
            VoiceError: It cannot: the first problem of the status says why.
        """
        settings = self.settings()
        if settings.url:
            raise VoiceError(
                "external",
                f"the voice server at {settings.url} is the user's own: Clavilux does not install, "
                "start or stop it",
            )
        status = self.status()
        blocking = [one for one in status["problems"] if one["code"] != "gpu_memory"]
        if blocking:
            raise VoiceError(blocking[0]["code"], blocking[0]["message"])
        return settings, self._host_of(status), status

    def _host_of(self, status: Mapping[str, Any]) -> Host:
        if self.platform == "wsl":
            return Host("wsl", self._runner, self._env, str(status["distro"]))
        return Host("linux", self._runner, self._env)

    def _placed(self) -> Host:
        """Where Breeze is installed, whether or not it is.

        Raises:
            VoiceError: There is nowhere it could be.
        """
        if self.platform == "unsupported":
            raise VoiceError("unsupported", _UNSUPPORTED)
        status: dict[str, Any] = {"problems": []}
        host = self._host(self.settings(), status)
        if host is None:
            problem = status["problems"][0]
            raise VoiceError(problem["code"], problem["message"])
        return host

    # The install

    def install(self, told: Told, *, now: Callable[[], datetime] | None = None) -> None:
        """Install Breeze, or go on with an install that did not finish. This blocks.

        Raises:
            VoiceError: The licence was not accepted (``licence``), a server of the user's own is
                set (``external``), or the install failed.
        """
        settings = self.settings()
        if settings.url:
            raise VoiceError(
                "external",
                f"the voice server at {settings.url} is the user's own: take its address away "
                "to install Breeze here",
            )
        if settings.licence_accepted is None:
            raise VoiceError(
                "licence",
                "the licence of the weights of Breeze has to be accepted first: they, and what is "
                f"made with them, are for research and non-commercial use only. {LICENCE_URL} "
                "After reading and accepting, run clavilux voice install --accept-licence.",
            )
        host = self._placed()
        installing.installed(host, told, where=_where(host), now=now)
        told({"result": "installed"})

    def uninstall(self) -> None:
        """Stop the server, and take the install away. This blocks."""
        host = self._placed()
        self._stopped(host)
        installing.removed(host)

    # The server

    def start(self, told: Told) -> None:
        """Start the server where it does not run, and wait until it is ready. This blocks.

        Raises:
            VoiceError: It cannot start, or did not become ready in time (``start``).
        """
        settings = self.settings()
        if settings.url:
            if self._ready(settings.address()):
                return
            raise VoiceError("unreachable", f"no voice server answers at {settings.url}")
        if self.platform == "unsupported":
            raise VoiceError("unsupported", _UNSUPPORTED)
        settings, host, status = self._usable()
        if status["running"]:
            return
        if not self._alive(host)[0]:
            memory = next((one for one in status["problems"] if one["code"] == "gpu_memory"), None)
            if memory is not None:
                raise VoiceError("gpu_memory", memory["message"])
            told({"step": "start", "message": "Starting the voice server"})
            host.detached(
                f'{_HEAD}exec "$V/venv/bin/python" "$V/launcher.py" '
                f"--idle-minutes {settings.idle_minutes} --port {settings.port}"
            )
        self._waited(host, settings.address(), told)

    def _waited(self, host: Host, url: str, told: Told) -> None:
        began = self._clock()
        said = looked = began
        while not self._ready(url):
            now = self._clock()
            if now - began > READY_SECONDS:
                tail = self._alive(host)[1]
                raise VoiceError(
                    "start",
                    f"the voice server did not become ready in {READY_SECONDS:.0f} seconds{tail}",
                )
            if now - said >= _TOLD_EVERY:
                said = now
                told({"step": "start", "message": f"Loading the voice model ({now - began:.0f} s)"})
            if now - began >= _LOOKED_AFTER and now - looked >= _LOOK_EVERY:
                looked = now
                alive, tail = self._alive(host)
                if not alive:
                    raise VoiceError("start", f"the voice server stopped as it loaded{tail}")
            self._sleep(1.0)

    def _alive(self, host: Host) -> tuple[bool, str]:
        """Whether the launcher runs, and the last lines of the log of the server, to be told."""
        try:
            ran = host.run(_ALIVE, timeout=30.0)
        except (OSError, VoiceError):
            return False, ""
        lines = ran.said().splitlines()
        logged = [
            line.removeprefix("@@log ").strip() for line in lines if line.startswith("@@log ")
        ]
        tail = f": {' / '.join(one for one in logged if one)}" if any(logged) else ""
        return "@@launcher" in (line.strip() for line in lines), tail

    def stop(self) -> None:
        """Stop the server that Clavilux started. This blocks.

        Raises:
            VoiceError: The server is the user's own (``external``), or there is none here.
        """
        settings = self.settings()
        if settings.url:
            raise VoiceError(
                "external",
                f"the voice server at {settings.url} is the user's own: Clavilux does not stop it",
            )
        self._stopped(self._placed())

    def _stopped(self, host: Host) -> None:
        ran = host.run(_STOP, timeout=60.0)
        if ran.code != 0:
            raise VoiceError("stop", f"the voice server could not be stopped: {ran.complaint()}")

    # Speech

    async def say(self, asked: Wanted, told: Told, cut: Cutter) -> dict[str, Any]:
        """Say text into a WAV file, starting the server where it does not run.

        Raises:
            VoiceError: A clone is not confirmed (``clone_unconfirmed``), or something failed.
        """
        voicing, design = await self._voicing(asked, cut)
        await asyncio.to_thread(self.start, told)
        url = self.settings().address()
        last = -_PROGRESS_EVERY

        def progress(sentence: int, sentences: int, seconds: float) -> None:
            nonlocal last
            now = self._clock()
            if now - last >= _PROGRESS_EVERY:
                last = now
                told(
                    {
                        "step": "say",
                        "sentence": sentence,
                        "sentences": sentences,
                        "seconds": round(seconds, 2),
                    }
                )

        async with self._turn(told), httpx.AsyncClient(trust_env=False) as client:
            # Each complete sentence updates a playable WAV. The requested file
            # is replaced only after success, even if generation is interrupted.
            asked.out.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.NamedTemporaryFile(
                dir=asked.out.parent, prefix="voice-", suffix=".partial.wav", delete=False
            ) as stream:
                partial = Path(stream.name)
                done = 0
                try:
                    with wave.open(stream, "wb") as audio:
                        audio.setnchannels(1)
                        audio.setsampwidth(2)
                        audio.setframerate(SAMPLE_RATE)

                        def complete(data: bytes) -> None:
                            nonlocal done
                            audio.writeframes(data)
                            stream.flush()
                            done += 1

                        made = await generated(client, url, asked.text, voicing, progress, complete)
                except (VoiceError, OSError) as error:
                    if not done:
                        stream.close()
                        await asyncio.to_thread(partial.unlink, missing_ok=True)
                        raise
                    raise VoiceError(
                        error.code if isinstance(error, VoiceError) else "out",
                        f"{error}. Completed {done} sentences. Partial audio saved at {partial}.",
                    ) from error
        count = len(sentences(asked.text))
        told(
            {
                "step": "say",
                "sentence": count,
                "sentences": count,
                "seconds": round(made.seconds, 2),
            }
        )
        try:
            await asyncio.to_thread(partial.replace, asked.out)
        except OSError as error:
            raise VoiceError(
                "out", f"{asked.out} could not be written: {error}. Audio saved at {partial}."
            ) from None
        if design is not None and design.wav is None:
            await asyncio.to_thread(voices.kept_take, self.home, design, *made.first)
        return {
            "path": str(asked.out),
            "seconds": round(made.seconds, 2),
            "sample_rate": SAMPLE_RATE,
        }

    async def _voicing(self, asked: Wanted, cut: Cutter) -> tuple[Voicing, voices.Saved | None]:
        """How each sentence's voice is asked for, and the designed voice that keeps its take.

        Raises:
            VoiceError: The voice is cloned and that is not confirmed, or it cannot be had.
        """
        if asked.voice is not None and asked.reference is not None:
            raise VoiceError("request", "give a saved voice or a reference, not both")
        if asked.reference is not None:
            if not asked.confirmed_clone:
                raise VoiceError("clone_unconfirmed", _CLONE_UNCONFIRMED)
            if not asked.transcript:
                raise VoiceError("reference", "a reference needs the exact words said in it")
            wav = await prepared(asked.reference, asked.start, asked.end, cut)
            return Voicing(
                asked.instruction, wav, asked.transcript, asked.cfg_scale, asked.seed
            ), None
        if asked.voice is not None:
            saved = await asyncio.to_thread(voices.voice_of, self.home, asked.voice)
            if saved.kind == "recording":
                if not asked.confirmed_clone:
                    raise VoiceError("clone_unconfirmed", _CLONE_UNCONFIRMED)
                if saved.wav is None:
                    raise VoiceError("voice", f"the recording of the voice {saved.name!r} is gone")
            wav = None if saved.wav is None else await asyncio.to_thread(saved.wav.read_bytes)
            direction = asked.instruction or saved.instruction
            first_design = saved.kind == "design" and wav is None
            if (
                first_design
                and saved.instruction
                and asked.instruction
                and saved.instruction != asked.instruction
            ):
                direction = f"{saved.instruction}\n{asked.instruction}"
            voicing = Voicing(
                direction,
                wav,
                saved.transcript,
                asked.cfg_scale,
                asked.seed if asked.seed is not None else saved.seed,
            )
            remember = (
                first_design
                and direction == saved.instruction
                and (asked.seed is None or asked.seed == saved.seed)
            )
            return voicing, saved if remember else None
        instruction = asked.instruction or DEFAULT_INSTRUCTION
        return Voicing(instruction, None, None, asked.cfg_scale, asked.seed), None

    @contextlib.asynccontextmanager
    async def _turn(self, told: Told) -> AsyncGenerator[None]:
        """Wait for the turn of this generation: the server answers one at a time."""
        path = self.home / LOCK
        await asyncio.to_thread(path.parent.mkdir, parents=True, exist_ok=True)
        held = await asyncio.to_thread(acquire, path)
        if held is None:
            told({"step": "start", "message": "Waiting for another voiceover to finish"})
        while held is None:
            await asyncio.sleep(0.5)
            held = await asyncio.to_thread(acquire, path)
        try:
            yield
        finally:
            held.release()

    # Saved voices

    def voices(self) -> dict[str, Any]:
        """The saved voices, as ``clavilux voice voices`` tells them. This blocks."""
        return {"voices": [one.told() for one in voices.listed(self.home)]}

    async def saved(self, given: Mapping[str, object], cut: Cutter) -> dict[str, Any]:
        """Save a voice as ``clavilux voice voices --save`` asks, and return the voices.

        Raises:
            VoiceError: It is not such a document, or a recording is not confirmed.
        """
        name = _text(given, "name")
        if name is None:
            raise VoiceError("request", "name is the name of the voice")
        seed = given.get("seed")
        if seed is not None and (isinstance(seed, bool) or not isinstance(seed, int)):
            raise VoiceError("request", "seed is a whole number")
        instruction = _text(given, "instruction")
        reference = _reference(given)
        if reference is None:
            await asyncio.to_thread(
                voices.saved,
                self.home,
                name,
                instruction=instruction,
                seed=seed,
                replace=given.get("replace") is True,
            )
            return self.voices()
        if given.get("confirmed_clone") is not True:
            raise VoiceError("clone_unconfirmed", _CLONE_UNCONFIRMED)
        path = _text(reference, "path")
        transcript = _text(reference, "transcript")
        if path is None or transcript is None:
            raise VoiceError("request", "a reference names its path and the exact words said in it")
        start, end = _number(reference, "start"), _number(reference, "end")
        wav = await prepared(Path(path), start, end, cut)
        # Where it was cut from, in seconds of the recording: [start, end].
        origin = path
        if start is not None or end is not None:
            origin += f" [{start or 0:g}, {'' if end is None else f'{end:g}'}]"
        await asyncio.to_thread(
            lambda: voices.saved(
                self.home,
                name,
                instruction=instruction,
                recording=wav,
                transcript=transcript,
                origin=origin,
                replace=given.get("replace") is True,
            )
        )
        return self.voices()

    def deleted(self, name: str) -> dict[str, Any]:
        """Take a saved voice away, and return the voices. This blocks.

        Raises:
            VoiceError: There is none of that name.
        """
        if not voices.deleted(self.home, name):
            raise VoiceError("voice", f"there is no saved voice {name!r}")
        return self.voices()


def _port_busy(port: int) -> bool:
    """Whether something is already listening at the local voice address."""
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=0.3):
            return True
    except OSError:
        return False


def _problem(told: dict[str, Any], code: str, message: str) -> None:
    told["problems"].append({"code": code, "message": message})


def _where(host: Host) -> str:
    return f"the WSL distribution {host.distro}" if host.platform == "wsl" else "this machine"


def _install_record(record: str | None) -> dict[str, str] | None:
    """What ``install.json`` says: the code, the weights and when; ``None`` for nothing."""
    if record is None:
        return None
    try:
        document: object = json.loads(record)
    except ValueError:
        return None
    if not isinstance(document, dict):
        return None
    kept = cast("dict[str, object]", document)
    values = {key: kept.get(key) for key in ("code", "weights", "finished")}
    if not all(isinstance(value, str) for value in values.values()):
        return None
    return cast("dict[str, str]", values)

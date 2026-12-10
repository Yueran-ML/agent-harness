"""What the user chose for the voice: ``voice.json`` in the home of the program.

Its keys: ``distro``, the distribution of WSL that Breeze is installed in (the default one of WSL
where none is named); ``url``, a server that the user runs, where nothing is installed, started or
stopped by Clavilux; ``port``, where the server that Clavilux starts listens (7860);
``idle_minutes``, after how long without a request that server stops (5, from 1 to 60); and
``licence_accepted``,
when the user accepted the licence of the weights, which the install needs.
"""

import json
import re
from collections.abc import Mapping
from dataclasses import dataclass, replace
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, cast

from clavilux.files import replaced

__all__ = [
    "FILE",
    "IDLE_MINUTES",
    "PORT",
    "Settings",
    "VoiceError",
    "changed",
    "read",
    "write",
]

FILE = "voice.json"
"""The name of the file in the home of the program."""
PORT = 7860
"""Where the server that Clavilux starts listens, where the user chose nowhere else."""
IDLE_MINUTES = 5
"""After how many minutes without a request that server stops, where the user chose no other."""
_IDLE_RANGE = (1, 60)
_PORT_RANGE = (1024, 65535)
_DISTRO = re.compile(r"[A-Za-z0-9._-]{1,64}")
"""What the name of a distribution of WSL is made of."""


class VoiceError(Exception):
    """Something of the voice cannot be done. The words say why, for a person.

    Attributes:
        code: What kind of failure it is, for another program: ``licence``, ``not_installed``,
            ``clone_unconfirmed`` and the codes of the problems of the status among them.
    """

    def __init__(self, code: str, message: str) -> None:
        super().__init__(message)
        self.code = code

    def told(self) -> dict[str, Any]:
        """The failure as the command line answers it."""
        return {"error": {"code": self.code, "message": str(self)}}


@dataclass(frozen=True)
class Settings:
    """What the user chose. See the module."""

    distro: str | None = None
    url: str | None = None
    port: int = PORT
    idle_minutes: int = IDLE_MINUTES
    licence_accepted: str | None = None

    def address(self) -> str:
        """Where the server is reached: the user's own, or the one that Clavilux starts."""
        return self.url if self.url else f"http://127.0.0.1:{self.port}"


def _whole(value: object, key: str, bounds: tuple[int, int]) -> int:
    if (
        not isinstance(value, int)
        or isinstance(value, bool)
        or not (bounds[0] <= value <= bounds[1])
    ):
        raise VoiceError(
            "settings", f"{key} is a whole number from {bounds[0]} to {bounds[1]}, not {value!r}"
        )
    return value


def _distro(value: object) -> str | None:
    if value is None or value == "":
        return None
    if not isinstance(value, str) or _DISTRO.fullmatch(value) is None:
        raise VoiceError("settings", f"{value!r} is not the name of a distribution of WSL")
    return value


def _url(value: object) -> str | None:
    if value is None or value == "":
        return None
    if not isinstance(value, str) or re.fullmatch(r"https?://[^\s/]+(/\S*)?", value) is None:
        raise VoiceError(
            "settings", f"{value!r} is not the address of a server, such as http://host:7860"
        )
    return value.rstrip("/")


def changed(
    settings: Settings, given: Mapping[str, object], *, now: datetime | None = None
) -> Settings:
    """Return the settings with what ``given`` changes in them.

    ``licence_accepted`` is ``true`` to accept the licence now, or ``false`` to take that back.

    Raises:
        VoiceError: ``given`` names a key that is not a setting, or a value that does not fit it.
    """
    unknown = sorted(set(given) - {"distro", "url", "port", "idle_minutes", "licence_accepted"})
    if unknown:
        raise VoiceError("settings", f"there is no setting {', '.join(unknown)}")
    new = settings
    if "distro" in given:
        new = replace(new, distro=_distro(given["distro"]))
    if "url" in given:
        new = replace(new, url=_url(given["url"]))
    if "port" in given:
        new = replace(new, port=_whole(given["port"], "port", _PORT_RANGE))
    if "idle_minutes" in given:
        new = replace(new, idle_minutes=_whole(given["idle_minutes"], "idle_minutes", _IDLE_RANGE))
    if "licence_accepted" in given:
        accepted = given["licence_accepted"]
        if not isinstance(accepted, bool):
            raise VoiceError("settings", "licence_accepted is true or false")
        when = (now or datetime.now(UTC)).isoformat(timespec="seconds")
        new = replace(new, licence_accepted=when if accepted else None)
    return new


def read(home: Path) -> Settings:
    """Read the settings, or the defaults where nothing was chosen yet. This blocks.

    Raises:
        VoiceError: The file is there and cannot be read, or holds what no setting can be.
    """
    path = home / FILE
    try:
        text = path.read_text(encoding="utf-8")
    except FileNotFoundError:
        return Settings()
    except OSError as error:
        raise VoiceError("settings", f"{path} cannot be read: {error}") from None
    try:
        document: object = json.loads(text)
    except ValueError as error:
        raise VoiceError("settings", f"{path} is not JSON: {error}") from None
    if not isinstance(document, dict):
        raise VoiceError("settings", f"{path} holds no object of JSON")
    kept = cast("dict[str, object]", document)
    accepted = kept.pop("licence_accepted", None)
    settings = changed(Settings(), kept)
    return replace(settings, licence_accepted=accepted if isinstance(accepted, str) else None)


def write(home: Path, settings: Settings) -> None:
    """Keep the settings. This blocks.

    Raises:
        VoiceError: They could not be written.
    """
    document: dict[str, object] = {"port": settings.port, "idle_minutes": settings.idle_minutes}
    if settings.distro is not None:
        document["distro"] = settings.distro
    if settings.url is not None:
        document["url"] = settings.url
    if settings.licence_accepted is not None:
        document["licence_accepted"] = settings.licence_accepted
    path = home / FILE
    try:
        replaced(path, json.dumps(document, ensure_ascii=False, indent=2) + "\n")
    except OSError as error:
        raise VoiceError("settings", f"{path} could not be written: {error}") from None

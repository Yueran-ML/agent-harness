"""Saved voices: ``<home>/voices/<name>.json``, with ``<name>.wav`` beside it.

A voice is designed, ``{"kind": "design", "instruction", "seed"?}``: once it has said something,
it keeps its first take as its WAV, with the words of that take as ``transcript``, and every
later use takes that take as its reference, so that it sounds the same each time. Or a voice is
of a recording, ``{"kind": "recording", "transcript", "origin"}``: its WAV is a cut of at most
fifteen seconds of the recording, and its transcript the exact words said in it. Using a voice of
a recording clones a person's voice, and is confirmed every time.
"""

import json
import re
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Literal, cast

from clavilux.files import replaced
from clavilux.session.lock import acquire
from clavilux.voice.settings import VoiceError
from clavilux.voice.speech import pcm_of

__all__ = ["DIRECTORY", "Saved", "deleted", "kept_take", "listed", "named", "saved", "voice_of"]

DIRECTORY = "voices"
"""The folder of the saved voices, in the home of the program."""
_NAME = re.compile(r"[^\\/:*?\"<>|\x00-\x1f]{1,64}")
"""What may be the name of a voice: what may be the name of a file, but for the dot first."""

Kind = Literal["design", "recording"]


@dataclass(frozen=True)
class Saved:
    """A saved voice: its kind, what it is made from, and its WAV where it has one."""

    name: str
    kind: Kind
    instruction: str | None = None
    seed: int | None = None
    transcript: str | None = None
    origin: str | None = None
    wav: Path | None = None

    def told(self) -> dict[str, Any]:
        """The voice as ``clavilux voice voices`` tells it."""
        told: dict[str, Any] = {"name": self.name, "kind": self.kind}
        if self.instruction is not None:
            told["instruction"] = self.instruction
        if self.transcript is not None:
            told["transcript"] = self.transcript
        if self.wav is not None:
            try:
                pcm, rate = pcm_of(self.wav.read_bytes())
            except (OSError, VoiceError):
                pass
            else:
                told["seconds"] = round(len(pcm) / (2 * rate), 2)
        return told


def named(name: str) -> str:
    """The name of a voice, as it is given.

    Raises:
        VoiceError: It cannot be the name of a file.
    """
    stripped = name.strip()
    if _NAME.fullmatch(stripped) is None or stripped.startswith(".") or stripped.endswith("."):
        raise VoiceError("voice", f"{name!r} cannot be the name of a voice")
    return stripped


def _folder(home: Path) -> Path:
    return home / DIRECTORY


def _read(path: Path) -> Saved | None:
    try:
        document: object = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    if not isinstance(document, dict):
        return None
    kept = cast("dict[str, Any]", document)
    kind = kept.get("kind")
    if kind not in ("design", "recording"):
        return None
    wav = path.with_suffix(".wav")

    def text(key: str) -> str | None:
        value = kept.get(key)
        return value if isinstance(value, str) else None

    seed = kept.get("seed")
    return Saved(
        name=path.stem,
        kind=kind,
        instruction=text("instruction"),
        seed=seed if isinstance(seed, int) and not isinstance(seed, bool) else None,
        transcript=text("transcript"),
        origin=text("origin"),
        wav=wav if wav.is_file() else None,
    )


def listed(home: Path) -> list[Saved]:
    """The saved voices, by name. This blocks."""
    folder = _folder(home)
    if not folder.is_dir():
        return []
    found = (_read(path) for path in sorted(folder.glob("*.json")))
    return [one for one in found if one is not None]


def voice_of(home: Path, name: str) -> Saved:
    """A saved voice. This blocks.

    Raises:
        VoiceError: There is none of that name (``voice``).
    """
    found = _read(_folder(home) / f"{named(name)}.json")
    if found is None:
        raise VoiceError("voice", f"there is no saved voice {name!r}")
    return found


def _write(
    home: Path, name: str, document: dict[str, Any], wav: bytes | None, *, replace: bool
) -> Saved:
    folder = _folder(home)
    lock = None
    try:
        folder.mkdir(parents=True, exist_ok=True)
        lock = acquire(folder / ".save.lock")
        if lock is None:
            raise VoiceError("voice", "another voice is being saved")
        if not replace and any((folder / f"{name}.{ext}").exists() for ext in ("json", "wav")):
            raise VoiceError("voice", f"voice {name!r} already exists. Confirm replacement first.")
        if wav is not None:
            replaced(folder / f"{name}.wav", wav)
        else:
            (folder / f"{name}.wav").unlink(missing_ok=True)
        replaced(folder / f"{name}.json", json.dumps(document, ensure_ascii=False, indent=2) + "\n")
    except OSError as error:
        raise VoiceError("voice", f"the voice {name!r} could not be saved: {error}") from None
    finally:
        if lock is not None:
            lock.release()
    return voice_of(home, name)


def saved(
    home: Path,
    name: str,
    *,
    instruction: str | None = None,
    seed: int | None = None,
    recording: bytes | None = None,
    transcript: str | None = None,
    origin: str | None = None,
    replace: bool = False,
) -> Saved:
    """Save a voice. Overwrite a name only after explicit confirmation. This blocks.

    A voice of a recording is given its WAV (``recording``) and its exact words; a designed voice
    its description, and has no WAV until it says something.

    Raises:
        VoiceError: The name is none, or a voice of a recording has no words.
    """
    name = named(name)
    if recording is not None:
        if not transcript or not transcript.strip():
            raise VoiceError("reference", "a voice of a recording needs the exact words said in it")
        document: dict[str, Any] = {"kind": "recording", "transcript": transcript.strip()}
        if origin:
            document["origin"] = origin
        if instruction:
            document["instruction"] = instruction
        return _write(home, name, document, recording, replace=replace)
    if not instruction or not instruction.strip():
        raise VoiceError("voice", "a designed voice needs a description: instruction")
    document = {"kind": "design", "instruction": instruction.strip()}
    if seed is not None:
        document["seed"] = seed
    return _write(home, name, document, None, replace=replace)


def kept_take(home: Path, voice: Saved, wav: bytes, transcript: str) -> Saved:
    """Keep the first take of a designed voice as its WAV, with its words. This blocks."""
    document: dict[str, Any] = {"kind": "design", "instruction": voice.instruction or ""}
    if voice.seed is not None:
        document["seed"] = voice.seed
    document["transcript"] = transcript
    return _write(home, voice.name, document, wav, replace=True)


def deleted(home: Path, name: str) -> bool:
    """Take a saved voice away. Whether there was one. This blocks."""
    name = named(name)
    folder = _folder(home)
    there = (folder / f"{name}.json").exists()
    try:
        (folder / f"{name}.json").unlink(missing_ok=True)
        (folder / f"{name}.wav").unlink(missing_ok=True)
    except OSError as error:
        raise VoiceError("voice", f"the voice {name!r} could not be deleted: {error}") from None
    return there

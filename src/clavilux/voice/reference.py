"""The reference of a cloned voice: at most fifteen seconds of a recording, as a WAV.

A WAV of one channel of 16 bits that is short enough is taken as it is. Anything else, or a range
of anything, is cut by ffmpeg into one channel of 24 kHz and 16 bits: the same ffmpeg that the
editing of video uses (:mod:`clavilux.video.media`), found the same way.
"""

import asyncio
import os
from collections.abc import Awaitable, Callable
from pathlib import Path

from clavilux.voice.breeze import SAMPLE_RATE
from clavilux.voice.settings import VoiceError
from clavilux.voice.speech import pcm_of

__all__ = ["MOST_SECONDS", "Cutter", "ffmpeg_cutter", "prepared"]

MOST_SECONDS = 15.0
"""The longest reference: a longer one is cut."""
_SLACK = 0.05
"""How much longer than :data:`MOST_SECONDS` a range may be, for rounding."""

Cutter = Callable[[Path, float, float], Awaitable[bytes]]
"""What cuts ``seconds`` of a file from ``start`` into a WAV of one channel of 24 kHz."""


async def prepared(path: Path, start: float | None, end: float | None, cut: Cutter) -> bytes:
    """The reference that a recording gives: its WAV.

    Raises:
        VoiceError: The range is none, or longer than fifteen seconds; or the recording is longer
            and no range is given (``reference``).
    """
    if start is not None and start < 0:
        raise VoiceError("reference", "the start of a reference is not before 0 seconds")
    if start is not None and end is not None and end <= start:
        raise VoiceError("reference", "the end of a reference is after its start")
    if start is None and end is None and path.suffix.lower() == ".wav":
        try:
            whole = await asyncio.to_thread(path.read_bytes)
        except OSError as error:
            raise VoiceError("reference", f"{path} cannot be read: {error}") from None
        try:
            pcm, rate = pcm_of(whole)
        except VoiceError:
            pass
        else:
            if len(pcm) / (2 * rate) > MOST_SECONDS + _SLACK:
                raise VoiceError(_LONG, _TOO_LONG)
            return whole
    begin = start or 0.0
    if end is not None and end - begin > MOST_SECONDS + _SLACK:
        raise VoiceError(_LONG, _TOO_LONG)
    seconds = MOST_SECONDS + 1.0 if end is None else end - begin
    wav = await cut(path, begin, seconds)
    pcm, rate = pcm_of(wav)
    if end is None and len(pcm) / (2 * rate) > MOST_SECONDS + _SLACK:
        raise VoiceError(_LONG, _TOO_LONG)
    if not pcm:
        raise VoiceError("reference", f"no sound was found in {path} there")
    return wav


_LONG = "reference"
_TOO_LONG = (
    "a reference is at most 15 seconds of the recording: give its start and end, and the exact "
    "words said between them"
)


def ffmpeg_cutter(cwd: Path, scratch: Path) -> Cutter:
    """What cuts a reference with the ffmpeg of the system or of the desktop.

    Args:
        cwd: The working directory, which ffmpeg is not taken from.
        scratch: Where a directory for each run is made, and taken away after it.
    """

    async def cut(path: Path, start: float, seconds: float) -> bytes:
        from clavilux.video import media

        try:
            tools = await media.located(os.environ.get("PATH", ""), [cwd], cwd=cwd)
            with media.apart(scratch) as place:
                await media.ran(
                    tools,
                    [
                        tools.ffmpeg,
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-nostdin",
                        "-y",
                        *media.GUARDS,
                        "-ss",
                        f"{start:.3f}",
                        "-t",
                        f"{seconds:.3f}",
                        "-i",
                        media.source(path),
                        "-vn",
                        "-ac",
                        "1",
                        "-ar",
                        str(SAMPLE_RATE),
                        "-c:a",
                        "pcm_s16le",
                        "reference.wav",
                    ],
                    cwd=place,
                )
                return (place / "reference.wav").read_bytes()
        except (media.MediaUnavailableError, media.UnreadableMediaError) as error:
            raise VoiceError("reference", f"the reference could not be cut: {error}") from None

    return cut

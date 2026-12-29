"""Speech from a Breeze server: text in sentences, a request for each, and one WAV of them all.

The server answers ``POST /v1/audio/speech`` (a form: ``text``; ``instruction``, a voice
described or a direction; ``ref_audio`` and ``ref_text``, a recording and its exact words;
``cfg_scale``; ``seed``) with raw mono PCM of 24 kHz, signed 16 bits, little-endian, as it makes
it. It answers one request at a time.

Text longer than a sentence is said sentence by sentence and joined with a quarter of a second of
silence. A voice that is *designed* from a description would come out a little different for each
sentence; so only the first sentence is made from the description, and every other one is a
direction that takes the first one's sound and words as its reference, with the same description.
The voice then holds. A voice cloned from a recording takes the recording as the reference of
every sentence.
"""

import io
import re
import wave
from collections.abc import Callable, Sequence
from dataclasses import dataclass

import httpx

from clavilux.voice.breeze import SAMPLE_RATE
from clavilux.voice.settings import VoiceError

__all__ = [
    "BYTES_A_SECOND",
    "Asked",
    "Generated",
    "Voicing",
    "generated",
    "joined",
    "pcm_of",
    "sentences",
    "spoken",
    "wav_of",
]

BYTES_A_SECOND = SAMPLE_RATE * 2
"""How many bytes of speech the server answers a second: one channel of 16 bits."""
SILENCE_SECONDS = 0.25
"""The silence between two sentences."""
MOST_CHARACTERS = 200
"""The longest piece of text asked for at once."""
DIRECTED_CFG = 4.0
"""The ``cfg_scale`` that a request with an instruction is made with, where none is asked."""
_ENDS = re.compile(r"(?<=[。！？!?；;…\n])(?![。！？!?；;…])|(?<=\.)(?=\s|$)")
_PREFIX = re.compile(r"(?:\b(?:Mr|Mrs|Ms|Dr|Prof|Sr|Jr|St|e\.g|i\.e)|^\d{1,3})\.$", re.I)
"""Where a sentence ends: after a stop of Chinese or English. A point in a number is none."""
_PAUSES = re.compile(r"(?<=[，,、：:])")
"""Where a sentence that is too long is broken: after a comma or a colon."""
_TIMEOUT = httpx.Timeout(10.0, read=300.0)
"""A sentence may take minutes before its first sound comes."""


def _pieces(text: str, pattern: re.Pattern[str]) -> list[str]:
    return [piece.strip() for piece in pattern.split(text) if piece.strip()]


def sentences(text: str, most: int = MOST_CHARACTERS) -> list[str]:
    """The sentences of ``text``, each at most ``most`` characters.

    A sentence ends at a full stop, a question or an exclamation mark, a semicolon, an ellipsis
    or a line's end. One that is longer is broken after its commas, and what is still longer
    every ``most`` characters.
    """
    found: list[str] = []
    grouped: list[str] = []
    for piece in _pieces(text, _ENDS):
        if grouped and _PREFIX.search(grouped[-1]):
            grouped[-1] += " " + piece
        elif (grouped and not any(char.isalnum() for char in piece)) or (
            grouped and not any(char.isalnum() for char in grouped[-1])
        ):
            grouped[-1] += piece
        else:
            grouped.append(piece)
    for sentence in grouped:
        if len(sentence) <= most:
            found.append(sentence)
            continue
        held = ""
        for piece in _pieces(sentence, _PAUSES):
            if held and len(held) + 1 + len(piece) > most:
                found.append(held)
                held = ""
            held = f"{held} {piece}".strip() if held else piece
            while len(held) > most:
                found.append(held[:most])
                held = held[most:].strip()
        if held:
            found.append(held)
    return found


def wav_of(pcm: bytes, rate: int = SAMPLE_RATE) -> bytes:
    """A WAV file of mono PCM of 16 bits."""
    out = io.BytesIO()
    with wave.open(out, "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(rate)
        file.writeframes(pcm)
    return out.getvalue()


def joined(parts: Sequence[bytes], rate: int = SAMPLE_RATE) -> bytes:
    """Mono PCM of 16 bits, the parts one after another with a short silence between them."""
    silence = bytes(2 * round(rate * SILENCE_SECONDS))
    return silence.join(parts)


def pcm_of(wav: bytes) -> tuple[bytes, int]:
    """The PCM of a WAV file of mono, 16 bits, and its rate.

    Raises:
        VoiceError: It is not such a file.
    """
    try:
        with wave.open(io.BytesIO(wav), "rb") as file:
            if file.getnchannels() != 1 or file.getsampwidth() != 2:
                raise VoiceError("reference", "a reference is a WAV of one channel of 16 bits")
            return file.readframes(file.getnframes()), file.getframerate()
    except (wave.Error, EOFError) as error:
        raise VoiceError("reference", f"not a WAV file: {error}") from None


@dataclass(frozen=True)
class Asked:
    """One request for speech. See the module."""

    text: str
    instruction: str | None = None
    reference: bytes | None = None
    reference_text: str | None = None
    cfg_scale: float | None = None
    seed: int | None = None

    def form(self) -> dict[str, tuple[str | None, bytes | str, str] | tuple[None, str]]:
        """The fields of the form, as httpx sends them: all of them as parts of a multipart form."""
        fields: dict[str, tuple[str | None, bytes | str, str] | tuple[None, str]] = {
            "text": (None, self.text)
        }
        if self.instruction:
            fields["instruction"] = (None, self.instruction)
        if self.reference is not None:
            fields["ref_audio"] = ("reference.wav", self.reference, "audio/wav")
            fields["ref_text"] = (None, self.reference_text or "")
        if self.cfg_scale is not None:
            fields["cfg_scale"] = (None, f"{self.cfg_scale:g}")
        if self.seed is not None:
            fields["seed"] = (None, str(self.seed))
        return fields


@dataclass(frozen=True)
class Voicing:
    """How the voice of each sentence is asked for.

    Attributes:
        instruction: A voice described, or a direction for one that is cloned.
        reference: The WAV of the voice that each sentence takes, where there is one: of a
            recording, or the first take of a voice that was designed and saved.
        reference_text: Its exact words.
        cfg_scale: As asked; :data:`DIRECTED_CFG` with an instruction where none is.
        seed: As asked.
    """

    instruction: str | None = None
    reference: bytes | None = None
    reference_text: str | None = None
    cfg_scale: float | None = None
    seed: int | None = None

    def asked(self, text: str, first: tuple[bytes, str] | None) -> Asked:
        """The request for a sentence, given the first sentence's WAV and words once it is made."""
        cfg = self.cfg_scale
        if cfg is None and self.instruction:
            cfg = DIRECTED_CFG
        reference, words = self.reference, self.reference_text
        if reference is None and first is not None:
            reference, words = first
        return Asked(text, self.instruction, reference, words, cfg, self.seed)


@dataclass(frozen=True)
class Generated:
    """What was said: its PCM, and the first sentence's WAV and words."""

    pcm: bytes
    first: tuple[bytes, str]

    @property
    def seconds(self) -> float:
        """How long it lasts."""
        return len(self.pcm) / BYTES_A_SECOND


async def spoken(
    client: httpx.AsyncClient, url: str, asked: Asked, heard: Callable[[int], None]
) -> bytes:
    """Ask for one piece of speech, and return its PCM, telling ``heard`` the bytes so far.

    Raises:
        VoiceError: The server could not be reached (``unreachable``), or refused (``server``).
    """
    try:
        async with client.stream(
            "POST", f"{url}/v1/audio/speech", files=asked.form(), timeout=_TIMEOUT
        ) as response:
            if response.status_code != 200:
                said = (await response.aread()).decode("utf-8", errors="replace").strip()
                raise VoiceError(
                    "server",
                    f"the voice server answered {response.status_code}: {said[:300] or 'nothing'}",
                )
            pcm = bytearray()
            async for chunk in response.aiter_bytes():
                pcm += chunk
                heard(len(pcm))
    except httpx.HTTPError as error:
        raise VoiceError(
            "unreachable", f"the voice server at {url} could not be reached: {error}"
        ) from None
    # A sample is two bytes: a stream that was cut short may end in half of one.
    return bytes(pcm[: len(pcm) - len(pcm) % 2])


async def generated(
    client: httpx.AsyncClient,
    url: str,
    text: str,
    voicing: Voicing,
    told: Callable[[int, int, float], None],
    completed: Callable[[bytes], None] | None = None,
) -> Generated:
    """Say ``text`` sentence by sentence with one voice, one request at a time.

    ``told`` is told the sentence that is made (from 1), how many there are, and the seconds of
    speech made so far.

    Raises:
        VoiceError: There is nothing to say (``text``), or the server failed.
    """
    said = sentences(text)
    if not said:
        raise VoiceError("text", "there is no text to say")
    parts: list[bytes] = []
    first: tuple[bytes, str] | None = None
    before = 0
    for number, sentence in enumerate(said, start=1):

        def heard(made: int, number: int = number, before: int = before) -> None:
            told(number, len(said), (before + made) / BYTES_A_SECOND)

        pcm = await spoken(client, url, voicing.asked(sentence, first), heard)
        if first is None:
            first = (wav_of(pcm), sentence)
        if not pcm:
            raise VoiceError("server", f"no audio for sentence {number}")
        if completed is not None:
            completed(joined((b"", pcm)) if parts else pcm)
        parts.append(pcm)
        before += len(pcm)
        told(number, len(said), before / BYTES_A_SECOND)
    assert first is not None
    return Generated(joined(parts), first)

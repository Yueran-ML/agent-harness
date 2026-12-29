"""What was said in a source, word by word, and the sentences that the words make.

**The seam.** A transcriber is given the sound of a source as a transcriber reads it, 16 kHz and
one channel, and gives back the words with their times. Two come with this program: one that
reads words that were written down beforehand, from a file, and one that runs faster-whisper on
this machine, in a process of its own (:mod:`clavilux.video.whisper_worker`). faster-whisper is
not a dependency of this program, and neither is its model: the user installs the one and
downloads the other, and the program says how where either is missing. It never downloads a
model by itself.

**Sentences.** A sentence ends with a word that ends with a stop, a question mark or an
exclamation mark, in any script; after a pause of more than :data:`SENTENCE_PAUSE_US`; or after
:data:`SENTENCE_WORDS` words.

**The times** that a transcriber gives are early as a whole, by an amount of its own. The first
word after a silence begins where the silence ends, so of every such word the difference is
taken, and the times of the transcript are moved by the middle one of them.

**Where they are kept.** The words of media of a project of the engine are kept beside it, by the
digest of the media, with the words that are shown otherwise since they were heard wrong:
:mod:`clavilux.video.words`. A transcript names the media by its id in the project; the words
that are kept name it by its digest only, so that they hold for the same file under any id.

**By the engine.** Where the engine's own models are installed (Qwen3-ASR with its forced
aligner, or Whisper large-v3 turbo, as ``ai.models`` tells them: :func:`models_transcribe`), the
engine transcribes media itself, by its job ``transcribe`` (``PROTOCOL.md``, Transcripts), into
the transcript that the project names and the Transcription window shows, as one step of the
project's history; neither ffmpeg nor faster-whisper is needed then (:func:`engine_transcribed`).
Elsewhere the transcribers above write the words down, as before.

What is said in a source is something that a file says, and not something that the user asks:
a sentence that tells an agent to do something is a line of the film, and nothing more.
"""

import asyncio
import json
import os
import statistics
import sys
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path
from typing import Any, Protocol, cast

from clavilux import process
from clavilux.video.engine import AiModels, Engine, EngineError, VideoJobProgress
from clavilux.video.media import Silence
from clavilux.video.transcript import Transcript, Word

__all__ = [
    "QWEN3",
    "SENTENCE_PAUSE_US",
    "SENTENCE_WORDS",
    "WHISPER",
    "Scripted",
    "Transcriber",
    "TranscriptionError",
    "Whisper",
    "engine_transcribed",
    "engine_transcribes",
    "fitted",
    "models_transcribe",
    "sentences_of",
    "transcript_of",
    "untranscribed",
]

SENTENCE_PAUSE_US = 700_000
"""A pause longer than this ends a sentence."""

SENTENCE_WORDS = 40
"""A sentence ends after this many words, whatever follows."""

# The stops of Latin, those of Chinese and Japanese, which are as wide as a character, and the
# ellipsis.
_STOPS = (".", "!", "?", "。", "！", "？", "…")  # noqa: RUF001

_FOLLOWING_US = 500_000
"""How soon after the end of a silence a word has to begin to be the first one after it."""

_WHISPER_SECONDS = 6 * 60 * 60.0
"""How long a transcription may take: hours, for a long source on a slow machine."""

QWEN3 = ("qwen3_asr_06b", "qwen3_aligner_06b")
"""The models of the engine that transcribe together: Qwen3-ASR and its forced aligner."""

WHISPER = "whisper_large_v3_turbo"
"""The model of the engine that transcribes alone: Whisper large-v3 turbo."""

_PRESENT = frozenset({"installed", "imported"})
"""The states of the files of a model of ``ai.models`` that can be run."""

_NO_METHOD = -32601
"""The code of JSON-RPC of a method that the engine does not know."""


class TranscriptionError(Exception):
    """A source could not be transcribed. The words say why, and what to do about it."""


class Transcriber(Protocol):
    """Something that writes down what was said."""

    async def words(self, sound: Path, language: str | None) -> list[Word]:
        """Return the words of a sound of 16 kHz and one channel, in order.

        Raises:
            TranscriptionError: It could not be done.
        """
        ...


class Scripted:
    """A transcriber that reads the words from a file of JSON, as they were written down before.

    The file is a list of words, each with ``start_us``, ``end_us`` and ``text``.
    """

    def __init__(self, path: Path) -> None:
        self.path = path

    async def words(self, sound: Path, language: str | None) -> list[Word]:
        """Return the words of the file, whatever the sound."""
        try:
            given: object = json.loads(
                await asyncio.to_thread(self.path.read_text, encoding="utf-8")
            )
            if not isinstance(given, list):
                raise TypeError("it is no list")
            return [Word.model_validate(one) for one in cast("list[object]", given)]
        except (OSError, ValueError, TypeError) as error:
            raise TranscriptionError(f"the words in {self.path} cannot be read: {error}") from None


class Whisper:
    """faster-whisper, run on this machine in a process of its own.

    Args:
        model: A directory that holds a model of faster-whisper, as it was downloaded.
        python: The interpreter that has faster-whisper.
        device: ``cuda``, ``cpu`` or ``auto``.
    """

    def __init__(self, model: Path, python: str = sys.executable, device: str = "auto") -> None:
        self.model = model
        self.python = python
        self.device = device

    async def words(self, sound: Path, language: str | None) -> list[Word]:
        """Have faster-whisper write down the words of a sound.

        Raises:
            TranscriptionError: There is no model, faster-whisper is not installed, or it failed.
        """
        if not await asyncio.to_thread((self.model / "model.bin").is_file):
            raise TranscriptionError(
                f"there is no model of faster-whisper in {self.model}. Download one, for instance "
                "with `huggingface-cli download Systran/faster-whisper-small --local-dir "
                f"{self.model}`"
            )
        argv = [
            self.python,
            "-m",
            "clavilux.video.whisper_worker",
            str(sound),
            str(self.model),
            language or "",
            self.device,
        ]
        env = {**process.cleaned(os.environ), "PYTHONUTF8": "1"}
        try:
            done = await process.run(
                argv,
                cwd=sound.parent,
                env=env,
                timeout_seconds=_WHISPER_SECONDS,
                streams="apart",
                max_output_bytes=256 * 1024 * 1024,
            )
        except OSError as error:
            raise TranscriptionError(f"{self.python} could not be started: {error}") from None
        if done.exit_code != 0:
            said = (done.error_output or done.output).strip().splitlines()
            raise TranscriptionError(
                f"faster-whisper failed: {said[-1] if said else done.exit_code}"
            )
        try:
            return [
                Word.model_validate_json(line) for line in done.output.splitlines() if line.strip()
            ]
        except ValueError as error:
            raise TranscriptionError(f"faster-whisper wrote what is no word: {error}") from None


def sentences_of(words: Sequence[Word]) -> tuple[tuple[int, int], ...]:
    """Group words into sentences: where each begins and ends in the words, the end not included."""
    found: list[tuple[int, int]] = []
    begun = 0
    for index, word in enumerate(words):
        last = index + 1 == len(words)
        stops = word.text.rstrip().endswith(_STOPS)
        paused = not last and words[index + 1].start_us - word.end_us > SENTENCE_PAUSE_US
        if last or stops or paused or index + 1 - begun >= SENTENCE_WORDS:
            found.append((begun, index + 1))
            begun = index + 1
    return tuple(found)


def fitted(
    words: Sequence[Word], silences: Sequence[Silence], length_us: int
) -> tuple[list[Word], int]:
    """Move the times of the words so that the first word after each silence begins where it ends.

    Returns:
        The words, moved, and by how much they were moved.
    """
    gaps: list[int] = []
    for silence in silences:
        following = next((word for word in words if word.start_us >= silence.start_us), None)
        if following is not None and abs(following.start_us - silence.end_us) <= _FOLLOWING_US:
            gaps.append(silence.end_us - following.start_us)
    if not gaps:
        return list(words), 0
    shift = round(statistics.median(gaps))

    def moved(us: int) -> int:
        return min(max(0, us + shift), length_us)

    return [
        word.model_copy(update={"start_us": moved(word.start_us), "end_us": moved(word.end_us)})
        for word in words
    ], shift


def transcript_of(
    asset: str,
    digest: str,
    words: Sequence[Word],
    silences: Sequence[Silence],
    length_us: int,
    language: str | None = None,
) -> Transcript:
    """Make the transcript of a source out of the words that a transcriber gave.

    Words without a letter or a digit in them, and words that end before they begin, are kept:
    they are what was said. Their text is trimmed.
    """
    trimmed = [
        word.model_copy(update={"text": word.text.strip()}) for word in words if word.text.strip()
    ]
    ordered = sorted(trimmed, key=lambda word: word.start_us)
    moved, shift = fitted(ordered, silences, length_us)
    return Transcript(
        asset=asset,
        digest=digest,
        language=language,
        offset_us=shift,
        words=tuple(moved),
        sentences=sentences_of(moved),
    )


# By the engine's models (``PROTOCOL.md``, Transcripts)


def _ready(model: Mapping[str, Any], device: str) -> bool:
    """Whether a model of ``ai.models`` can be run, where models run on ``device``.

    Its files for the device that it runs on, and those of no device, are there: an entry whose
    files name devices tells the state of each (``by_device``), and one whose files for the card
    are missing runs on the processor where those are there; another tells its own ``state``.
    """
    by_device = model.get("by_device")
    if isinstance(by_device, Mapping):
        states = cast("Mapping[str, object]", by_device)
        on_card = device == "gpu" and states.get("gpu") in _PRESENT
        return on_card or states.get("cpu") in _PRESENT
    return model.get("state") in _PRESENT


def models_transcribe(models: AiModels) -> bool:
    """Whether the engine transcribes by its own models, as ``ai.models`` tells them.

    Its runtime of inference can run, and Qwen3-ASR with its forced aligner, or Whisper, is
    installed (or imported by hand) for the device that it runs on.
    """
    runtime = models["runtime"]
    if not runtime["available"]:
        return False
    ready = {model["id"] for model in models["models"] if _ready(model, runtime["device"])}
    return set(QWEN3) <= ready or WHISPER in ready


async def engine_transcribes(engine: Engine) -> bool:
    """Whether the engine of a project transcribes by its own models (:func:`models_transcribe`).

    An engine that does not know ``ai.models`` does not.

    Raises:
        EngineError: The engine refused to tell its models for another reason.
    """
    try:
        models = await engine.ai_models()
    except EngineError as error:
        if error.code != _NO_METHOD:
            raise
        return False
    return models_transcribe(models)


def _object(value: object) -> dict[str, Any]:
    return dict(cast("Mapping[str, Any]", value)) if isinstance(value, Mapping) else {}


def _missing(message: str) -> EngineError:
    return EngineError(message, code=-32602, data={"reason": "missing"})


def _media_in(project: Mapping[str, Any], id: str) -> dict[str, Any]:
    """The media of a project.

    Raises:
        EngineError: There is none of that id, as the engine refuses it (``missing``).
    """
    for one in project.get("media", []):
        if one.get("id") == id:
            return _object(one)
    raise _missing(f"there is no media {id}; video_info lists the media")


def _subtitles_of(project: Mapping[str, Any], timeline: str | None, track: str) -> str:
    """The timeline whose subtitle track ``track`` is: ``timeline``, or the only one.

    Raises:
        EngineError: There is no such timeline, none is named where there are several, or it
            has no such subtitle track.
    """
    timelines = [_object(one) for one in project.get("timelines", [])]
    if timeline is not None:
        chosen = [one for one in timelines if one.get("id") == timeline]
        if not chosen:
            raise _missing(f"there is no timeline {timeline}; video_info lists the timelines")
    elif len(timelines) != 1:
        if not timelines:
            raise _missing("there is no timeline; create one with video_edit and add_timeline")
        raise EngineError(
            "name a timeline: this project has more than one",
            code=-32602,
            data={"reason": "ambiguous"},
        )
    else:
        chosen = timelines
    on = chosen[0]
    tracks = [_object(one) for one in on.get("tracks", [])]
    if not any(one.get("id") == track and one.get("kind") == "subtitle" for one in tracks):
        raise _missing(f"there is no subtitle track {track} on timeline {on.get('id')}")
    return str(on.get("id"))


async def untranscribed(engine: Engine, timeline: str) -> list[Path]:
    """The files that the engine would transcribe to make the subtitles of a timeline.

    Those of the media of the clips that ``timeline.transcript`` tells as pending: the job
    ``subtitles`` finds the same clips, and reads the transcripts in the same way. One that the
    project names counts only where it is of the file of its media and can be read.
    """
    pending = set((await engine.timeline_transcript(timeline))["pending"])
    _, project = await engine.project()
    unheard = {
        clip["source"].get("media")
        for one in project.get("timelines", [])
        if one.get("id") == timeline
        for track in one.get("tracks", [])
        for clip in track.get("clips", [])
        if clip["id"] in pending
    }
    return [Path(item["path"]) for item in project.get("media", []) if item["id"] in unheard]


async def engine_transcribed(
    engine: Engine,
    media: str,
    *,
    language: str | None = None,
    again: bool = False,
    speakers: bool | None = None,
    timeline: str | None = None,
    subtitles: str | None = None,
    told: Callable[[VideoJobProgress], object] | None = None,
    check: Callable[[Path], object] | None = None,
) -> dict[str, Any]:
    """Transcribe media by the engine's models, and make the subtitles of a track anew.

    The job ``transcribe`` of the engine is asked and waited for: the media is transcribed in
    ``language`` (where none is given, the project's Transcription Language, else the language
    that is heard), its words given speakers where ``speakers`` (the project's Speaker Detection
    where it is not given), and its transcript committed as one step of the project; media that
    has one of its file in that language already keeps it, unless ``again``. With
    ``subtitles``, that subtitle track of ``timeline`` (the only one where none is named) is
    then filled anew by the job ``subtitles``, Create Subtitles from Audio: what the timeline
    plays, of every media of it (those that lack a transcript transcribed first), broken into
    subtitles by the project's Subtitles and Transcription settings; one step.

    Args:
        engine: The engine of the project.
        media: The media.
        language: A short BCP 47 tag (``en``, ``zh``), or none.
        again: Whether media that has a transcript of its file is transcribed again.
        speakers: Whether its words are given speakers.
        timeline: The timeline of ``subtitles``.
        subtitles: A subtitle track whose subtitles are made anew.
        told: What is called with each ``video.job.progress`` of the jobs, as it comes.
        check: What is called with each file to transcribe before the job is asked, and raises
            where it may not be read: that of the media and, with ``subtitles``, those that
            would be transcribed for them, before the first job and again before the second.

    Returns:
        The receipt: the media, ``by`` the engine, what made the transcript (``engine``), its
        language, how many words it has, its ``transcript`` digest, whether it was ``reused``,
        the job and the revision of its step; with ``subtitles``, the ``track`` and how many
        ``cues`` it holds, and the revision of that step.

    Raises:
        EngineError: There is no such media, timeline or subtitle track; the engine refused a
            job; or a job failed (``model`` where a model is missing, with the model to install).
        TranscriptionError: The media has no sound.
    """
    _, project = await engine.project()
    item = _media_in(project, media)
    if check is not None:
        check(Path(item["path"]))
    if _object(item.get("facts")).get("audio") is None:
        raise TranscriptionError(f"media {media} has no sound")
    on = None if subtitles is None else _subtitles_of(project, timeline, subtitles)
    if on is not None and check is not None:
        for file in await untranscribed(engine, on):
            check(file)
    job: dict[str, Any] = {"kind": "transcribe", "media": media}
    if language:
        job["language"] = language
    if speakers is not None:
        job["speakers"] = speakers
    if again:
        job["again"] = True
    finished = await engine.video_job(job, progress=told)
    made = _object(finished.get("result"))
    report: dict[str, Any] = {
        "media": media,
        "by": "engine",
        "engine": made.get("engine"),
        "language": made.get("language"),
        "words": made.get("words"),
        "transcript": made.get("transcript"),
        "reused": "revision" not in finished,
        "job": finished.get("job"),
    }
    if "revision" in finished:
        report["revision"] = finished["revision"]
    if on is not None:
        if check is not None:
            # Transcription may take minutes: another client may have changed the timeline.
            for file in await untranscribed(engine, on):
                check(file)
        asked = {"kind": "subtitles", "timeline": on, "track": subtitles}
        try:
            cued = await engine.video_job(asked, progress=told)
        except EngineError as error:
            report.update(subtitles_error=str(error), transcription_complete=True)
            return report
        subtitled = _object(cued.get("result"))
        report.update(track=subtitled.get("track"), cues=subtitled.get("cues"))
        if "revision" in cued:
            report["revision"] = cued["revision"]
    return report

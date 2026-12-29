"""What was said in media, and where it is silent, kept beside a project of the engine.

**Where.** The analysis of media is kept in ``analysis/`` of the directory of the project of the
engine, by the digest of the media (the ``digest`` of its identity, as the engine writes it and
:func:`clavilux.video.project.identity_of` makes it), so that it holds for the same file under
any id and in any timeline, and is found again once the file is taken in again:

- ``analysis/words-<digest16>.json``: the words, with the sentences that they make, and the words
  that are shown otherwise since they were heard wrong (:class:`Words`).
- ``analysis/silences-<digest16>-<db>-<ms>.json``: where it is silent, below ``db`` decibels for
  at least ``ms`` milliseconds, as pairs of microseconds.

``<digest16>`` is the first 16 hexadecimal digits of the digest. Neither file is a part of the
project: the engine does not read them, and an undo leaves them as they are. A correction of a
word (``video_correct``) is written into the words, and never into the project.

**What the engine keeps comes first.** The engine transcribes media too, by its own models
(``PROTOCOL.md``, Transcripts), into a transcript that the project names (``ai.transcript`` of the
media) and that the Transcription window of the desktop shows and edits. Where it keeps one of
the media's file, it is read before the words kept here: within :func:`engine_heard`, which asks
the engine for the transcripts of the media of a timeline (``media.transcript``),
:func:`transcripts_of` gives those, made a :class:`~clavilux.video.transcript.Transcript`
(:func:`from_engine`), in the place of the words kept here; and a correction of a word of one is
a change of the project (:func:`engine_corrected`), one step of its history.

Every function here blocks, but :func:`engine_heard` and :func:`engine_corrected`, which ask the
engine.
"""

import contextlib
import json
import unicodedata
from collections.abc import AsyncGenerator, Mapping, Sequence
from contextvars import ContextVar
from pathlib import Path
from typing import Any, Literal, cast

from pydantic import Field, ValidationError

from clavilux.data import Data
from clavilux.video.engine import Engine, EngineError
from clavilux.video.media import Silence
from clavilux.video.project import written
from clavilux.video.story import line_of, normal
from clavilux.video.transcript import Transcript, Word

__all__ = [
    "ANALYSIS",
    "Words",
    "WordsError",
    "corrected",
    "engine_corrected",
    "engine_digest",
    "engine_heard",
    "from_engine",
    "keep_silences",
    "keep_words",
    "kept_silences",
    "kept_words",
    "silences_path",
    "transcripts_of",
    "words_path",
]

ANALYSIS = "analysis"
"""The directory of a project of the engine that the analysis of its media is kept in."""

_DIGITS = 16


class WordsError(Exception):
    """The words of media cannot be read or changed. The words say why, for a person."""


class Words(Data):
    """What was said in media, as it is kept.

    Attributes:
        version: The version of this file.
        digest: The digest of the media that the words were written down from.
        language: The language, as the transcriber found it.
        offset_us: How far the times of the transcriber were moved to fit the pauses.
        words: The words, in the order in which they were said, with their times in the media.
        sentences: Where each sentence begins and ends in the words, the end not included.
        shown: Words whose text was corrected, by their place: what is shown instead.
    """

    version: Literal[1] = 1
    digest: str
    language: str | None = None
    offset_us: int = 0
    words: tuple[Word, ...]
    sentences: tuple[tuple[int, int], ...]
    shown: dict[int, str] = Field(default_factory=dict[int, str])

    @classmethod
    def of(cls, transcript: Transcript) -> "Words":
        """The words of a transcript, as they are kept."""
        return cls(
            digest=transcript.digest,
            language=transcript.language,
            offset_us=transcript.offset_us,
            words=transcript.words,
            sentences=transcript.sentences,
            shown=transcript.shown,
        )

    def transcript(self, media: str) -> Transcript:
        """The words as the transcript of ``media``, the id that the media has in a project."""
        return Transcript(
            asset=media,
            digest=self.digest,
            language=self.language,
            offset_us=self.offset_us,
            words=self.words,
            sentences=self.sentences,
            shown=self.shown,
        )


def _is_digest(digest: str) -> bool:
    head = digest[:_DIGITS]
    return len(head) == _DIGITS and all(character in "0123456789abcdef" for character in head)


def _digits(digest: str) -> str:
    """The digits of a digest that the files are named by.

    Raises:
        WordsError: It is no digest: a project may come from anywhere.
    """
    if not _is_digest(digest):
        raise WordsError(f"{digest!r} is no digest of media")
    return digest[:_DIGITS]


def words_path(directory: Path, digest: str) -> Path:
    """Where the words of the media of a digest are kept, in the project of ``directory``.

    Raises:
        WordsError: It is no digest.
    """
    return directory / ANALYSIS / f"words-{_digits(digest)}.json"


def silences_path(directory: Path, digest: str, noise_db: float, shortest_us: int) -> Path:
    """Where the silences of the media of a digest are kept, found with a threshold.

    Raises:
        WordsError: It is no digest.
    """
    shortest_ms = shortest_us // 1000
    return directory / ANALYSIS / f"silences-{_digits(digest)}-{noise_db:g}-{shortest_ms}.json"


def kept_words(directory: Path, digest: str) -> Words | None:
    """The words of the media of a digest, if they were written down.

    Raises:
        WordsError: It is no digest, or the file cannot be read, or holds no words of it.
    """
    path = words_path(directory, digest)
    try:
        text = path.read_bytes()
    except FileNotFoundError:
        return None
    except OSError as error:
        raise WordsError(f"{path} cannot be read: {error}") from None
    try:
        words = Words.model_validate_json(text)
    except ValidationError as error:
        raise WordsError(f"{path} is not what this program writes: {error}") from None
    if words.digest[:_DIGITS] != _digits(digest):
        raise WordsError(f"{path} holds the words of other media, {words.digest[:12]}")
    return words


def keep_words(directory: Path, words: Words) -> Path:
    """Keep the words of media, in place of those that were kept, and return where.

    Raises:
        WordsError: Its digest is no digest.
        ProjectError: The file could not be written.
    """
    path = words_path(directory, words.digest)
    written(path, words.model_dump_json(indent=1) + "\n")
    return path


def kept_silences(
    directory: Path, digest: str, noise_db: float, shortest_us: int
) -> tuple[Silence, ...] | None:
    """Where the media of a digest is silent, if it was found with that threshold.

    Raises:
        WordsError: It is no digest, or the file cannot be read.
    """
    path = silences_path(directory, digest, noise_db, shortest_us)
    try:
        said: object = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return None
    except (OSError, ValueError) as error:
        raise WordsError(f"{path} cannot be read: {error}") from None
    pairs = cast("list[object]", said) if isinstance(said, list) else [None]
    if not all(_pair(one) for one in pairs):
        raise WordsError(f"{path} is not what this program writes: no list of pairs of times")
    return tuple(Silence(*cast("list[int]", one)) for one in pairs)


def _pair(said: object) -> bool:
    return (
        isinstance(said, list)
        and len(cast("list[object]", said)) == 2
        and all(type(one) is int for one in cast("list[object]", said))
    )


def keep_silences(
    directory: Path,
    digest: str,
    noise_db: float,
    shortest_us: int,
    silences: Sequence[Silence],
) -> Path:
    """Keep where media is silent, found with a threshold, and return where.

    Raises:
        WordsError: It is no digest.
        ProjectError: The file could not be written.
    """
    path = silences_path(directory, digest, noise_db, shortest_us)
    written(path, json.dumps([[one.start_us, one.end_us] for one in silences]) + "\n")
    return path


def transcripts_of(directory: Path, project: Mapping[str, Any]) -> dict[str, Transcript]:
    """The transcripts of the media of a project of the engine that has words kept, by its id.

    Within :func:`engine_heard`, the transcript that the engine keeps of media, where it is of
    the media's file, comes first, as that read it; else the words kept here. Media whose
    identity names no digest has none.

    Raises:
        WordsError: Words that are kept cannot be read.
    """
    heard: Mapping[str, Transcript] = _HEARD.get() or {}
    found: dict[str, Transcript] = {}
    for media in project.get("media", []):
        engine = heard.get(engine_digest(media) or "")
        if engine is not None:
            found[str(media["id"])] = engine.model_copy(update={"asset": str(media["id"])})
            continue
        digest = media.get("identity", {}).get("digest")
        if not isinstance(digest, str) or not _is_digest(digest):
            continue
        words = kept_words(directory, digest)
        if words is not None:
            found[str(media["id"])] = words.transcript(str(media["id"]))
    return found


def corrected(directory: Path, digest: str, sentence: int, wrong: str, right: str) -> Words:
    """Show a word of a sentence that was heard wrong as it was said, and keep that.

    The word keeps its time. It is found by its letters, digits and characters, as the story
    matches words: neither stops, blanks nor cases count.

    Args:
        directory: The directory of the project of the engine.
        digest: The digest of the media.
        sentence: Which sentence of its words the word is in, counted from 0.
        wrong: The word as it is shown now.
        right: The word as it was said.

    Raises:
        WordsError: There are no words of the media, no such sentence, or the word is not in it
            once.
        ProjectError: The words could not be written.
    """
    words = kept_words(directory, digest)
    if words is None:
        raise WordsError(f"no words were written down of media {digest[:12]}: transcribe it first")
    if not 0 <= sentence < len(words.sentences):
        raise WordsError(f"there is no sentence {sentence} in the words of media {digest[:12]}")
    if not right.strip():
        raise WordsError("a word is not corrected to nothing: strike it through in the story")
    transcript = words.transcript("")
    first, last = words.sentences[sentence]
    found = [
        index for index in range(first, last) if normal(transcript.text(index)) == normal(wrong)
    ]
    if len(found) != 1:
        said = line_of([(transcript.text(index), False) for index in range(first, last)])
        raise WordsError(
            f'"{wrong}" is {"not" if not found else "more than once"} a word of sentence '
            f'{sentence}, which says "{said}". Use one token at a time. For engine '
            "transcripts, use video_transcript_edit with kind replace or numbered text edits."
        )
    changed = words.model_copy(update={"shown": {**words.shown, found[0]: right.strip()}})
    keep_words(directory, changed)
    return changed


# What the engine keeps of what was said (``PROTOCOL.md``, Transcripts)

_HEARD: ContextVar[Mapping[str, Transcript] | None] = ContextVar("heard", default=None)
"""The transcripts of the engine that :func:`engine_heard` read, by their digests, while it holds.

A variable of the context, so that it holds for the task that opened it and for the threads that
the task hands work to (:func:`asyncio.to_thread` carries the context), and for no other task."""

_NO_METHOD = -32601
"""The code of JSON-RPC of a method that the engine does not know."""


def _object(value: object) -> dict[str, Any]:
    return dict(cast("Mapping[str, Any]", value)) if isinstance(value, Mapping) else {}


def _items(values: object) -> list[Any]:
    return list(cast("list[Any]", values)) if isinstance(values, list) else []


def engine_digest(media: Mapping[str, Any]) -> str | None:
    """The digest of the transcript that the engine keeps of media, where it is of its file.

    That is the ``digest`` of the media's ``ai.transcript``, where its ``of`` is the digest of
    the media's identity now: a transcript made of another file is stale, and is not read.
    """
    reference = _object(_object(media.get("ai")).get("transcript"))
    digest = reference.get("digest")
    of = _object(media.get("identity")).get("digest")
    if isinstance(digest, str) and isinstance(of, str) and reference.get("of") == of:
        return digest
    return None


def _spaceless(text: str) -> bool:
    """Whether a text holds a letter of a script written without spaces, as Chinese is.

    That is one of the wide letters of East Asia: a character of Chinese, a kana of Japanese.
    """
    return any(one.isalpha() and unicodedata.east_asian_width(one) in ("W", "F") for one in text)


def _heard_word(kept: list[Word], begun: int, word: Mapping[str, Any]) -> None:
    """Add a word of the engine's transcript to ``kept``, whose sentence begins at ``begun``.

    A silence, and a word of no text, are left out. A word that the engine writes joined to the
    one before it with no space is made one with that word, but where both are letters of a
    script written without spaces (each character of Chinese is a word of its own): so a mark of
    punctuation that the engine keeps apart is written as it is shown, and is cut with its word.
    """
    text = str(word["text"]).strip()
    if word.get("silence") or not text:
        return
    heard = Word(
        start_us=int(word["start_us"]),
        end_us=int(word["end_us"]),
        text=text,
        confidence=float(word.get("confidence", 1.0)),
    )
    joined = bool(word.get("joined")) and len(kept) > begun
    if joined and not (_spaceless(kept[-1].text) and _spaceless(text)):
        before = kept[-1]
        kept[-1] = before.model_copy(
            update={
                "end_us": max(before.end_us, heard.end_us),
                "text": before.text + text,
                "confidence": min(before.confidence, heard.confidence),
            }
        )
        return
    kept.append(heard)


def from_engine(said: Mapping[str, Any]) -> Transcript:
    """The transcript that the engine keeps of media, as the stories and the cuts here read one.

    ``said`` is the analysis that ``media.transcript`` answers (``{version, kind, media,
    language, engine, words, sentences}``). Its silences are left out: a story tells the pauses
    by the times of the words. A word written joined to the one before is made one with it, as
    :func:`_heard_word` says. A word that is struck out (``deleted``) stays: a timeline still
    plays it. Each sentence of the engine is one here, over the words that are left of it, so
    that a sentence keeps its number. It names the media by the digest of its identity, and by
    no id (``asset`` is empty): :func:`transcripts_of` gives it the id of the media.

    Raises:
        WordsError: It is not what the engine writes.
    """
    words = _items(said.get("words"))
    kept: list[Word] = []
    sentences: list[tuple[int, int]] = []
    try:
        for pair in _items(said.get("sentences")):
            first, end = (int(one) for one in _items(pair))
            begun = len(kept)
            for word in words[max(0, first) : end]:
                _heard_word(kept, begun, _object(word))
            sentences.append((begun, len(kept)))
    except (KeyError, TypeError, ValueError) as error:
        raise WordsError(f"the transcript of the engine cannot be read: {error!r}") from None
    language = said.get("language")
    return Transcript(
        asset="",
        digest=str(said.get("media", "")),
        language=str(language) if language else None,
        words=tuple(kept),
        sentences=tuple(sentences),
    )


async def _played(engine: Engine, timeline: str | None) -> list[str]:
    """The media that clips of a timeline play, each once, in the order of their clips.

    Of the only timeline where none is named. It is read by the pages of ``timeline.clips``,
    never by ``project.get``, so that what is done within reads the project first, as it would
    without. None where several timelines are and none is named, or the timeline cannot be read:
    what is done within says why then.
    """
    try:
        named = timeline
        if named is None:
            summary = await engine.project_summary()
            ids = [str(_object(one).get("id")) for one in _items(summary.get("timelines"))]
            if len(ids) != 1:
                return []
            named = ids[0]
        played: dict[str, None] = {}
        offset, total = 0, 1
        while offset < total:
            page = await engine.timeline_clips(named, offset=offset)
            for clip in page.items:
                source = _object(clip.get("source"))
                if source.get("kind") == "media":
                    played.setdefault(str(source.get("media")), None)
            if not page.items:
                break
            offset, total = offset + len(page.items), page.total
    except EngineError:
        return []
    return list(played)


@contextlib.asynccontextmanager
async def engine_heard(engine: Engine, timeline: str | None = None) -> AsyncGenerator[None]:
    """Read the engine's transcripts of the media of a timeline, for what is done within.

    Within it, :func:`transcripts_of` gives the transcript that the engine keeps of each media
    that a clip of the timeline plays (of the only timeline where none is named), where it is of
    the media's file, in the place of the words kept here: so a story is written and cut, and
    subtitles are made, of what the Transcription window shows. Each is asked of the engine once
    (``media.transcript``) and kept by its digest, which names its words for ever, so that a
    transcript changed meanwhile is not taken for the one read. An engine that does not know
    ``media.transcript`` keeps none.

    Raises:
        EngineError: The engine refused what was asked.
        WordsError: A transcript is not what the engine writes.
    """
    heard: dict[str, Transcript] = {}
    for media in await _played(engine, timeline):
        try:
            said = await engine.media_transcript(media)
        except EngineError as error:
            if error.code == _NO_METHOD:
                break
            # A clip of media that the project does not hold is told as silent, as before.
            if (error.data or {}).get("reason") == "missing":
                continue
            raise
        transcript, digest = said["transcript"], said.get("digest")
        if transcript is not None and digest is not None and not said.get("stale"):
            heard[digest] = from_engine(transcript)
    token = _HEARD.set(heard)
    try:
        yield
    finally:
        _HEARD.reset(token)


async def engine_corrected(
    engine: Engine, media: str, sentence: int, wrong: str, right: str
) -> dict[str, Any] | None:
    """Correct a word of the transcript that the engine keeps of media, as one step.

    As :func:`corrected` corrects the words kept here: the word of sentence ``sentence`` of the
    engine's transcript that is ``wrong`` by its letters, digits and characters (neither stops,
    blanks nor cases count) is given the text ``right``, and keeps its time. It is a change of
    the project (``transcript.edit``), which an undo takes back, sent at the revision of the
    project that it was read at, so that a change made meanwhile refuses it.

    Returns:
        What was changed: the media, the sentence, the place of the word among the words of the
        engine's transcript, its text, the revision of the step and the transcript's new digest.
        ``None`` where the engine keeps no transcript of the media's file (or there is no such
        media): the words kept here are corrected then.

    Raises:
        WordsError: There is no such sentence, the word is not in it once, or ``right`` is
            empty.
        EngineError: The engine refused the change, as where the project changed meanwhile.
    """
    revision, project = await engine.project()
    session = engine.session
    item = next(
        (one for one in map(_object, _items(project.get("media"))) if one.get("id") == media),
        None,
    )
    if item is None or engine_digest(item) is None:
        return None
    said = await engine.media_transcript(media)
    transcript = said["transcript"]
    if transcript is None or said.get("stale"):
        return None
    words = [_object(one) for one in _items(transcript.get("words"))]
    sentences = _items(transcript.get("sentences"))
    if not 0 <= sentence < len(sentences):
        raise WordsError(
            f"there is no sentence {sentence} in the transcript of media {media}, which has "
            f"{len(sentences)}"
        )
    if not right.strip():
        raise WordsError("a word is not corrected to nothing: strike it through in the story")
    try:
        first, end = (int(one) for one in _items(sentences[sentence]))
    except (TypeError, ValueError) as error:
        raise WordsError(f"the transcript of the engine cannot be read: {error!r}") from None
    places = [
        at for at in range(max(0, first), min(end, len(words))) if not words[at].get("silence")
    ]
    found = [at for at in places if normal(str(words[at].get("text", ""))) == normal(wrong)]
    if len(found) != 1:
        shown = line_of([(str(words[at].get("text", "")), False) for at in places])
        raise WordsError(
            f'"{wrong}" is {"not" if not found else "more than once"} a word of sentence '
            f'{sentence}, which says "{shown}". For multi-token text use '
            "video_transcript_edit with kind replace or numbered text edits."
        )
    change = {"kind": "text", "word": found[0], "text": right.strip()}
    step = await engine.transcript_edit(media, [change], revision=revision, session=session)
    return {
        "media": media,
        "sentence": sentence,
        "word": found[0],
        "text": right.strip(),
        "revision": step["revision"],
        "digest": step["digest"],
        "note": (
            "The project's transcript changed, one undo step; the sound is as it was. Refresh "
            "video_story before the next text cut."
        ),
    }

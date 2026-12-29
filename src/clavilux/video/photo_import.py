"""Photos taken into the project of the studio: the plan of an import, and its applying.

An import is first planned, without the engine, by :mod:`clavilux.video.apple_photos.mapping`
(a library of Apple Photos) or :mod:`clavilux.video.apple_photos.folder` (a folder of
pictures, with Apple's rules for its files): which files become which photos, with which
looks, live videos, keywords, titles, captions, times and places, in which albums. Then
:func:`import_plan` takes it into the project of an engine:

- **By reference.** Every file is added as media where it lies (``media.inspect`` reads it,
  ``add_media`` adds it); nothing is copied.
- **In batches.** The albums that are not there yet are made in one transaction; then every
  :data:`BATCH` photos are one transaction, which adds their media and the photos whole (their
  looks, their live videos and everything that they are told); the plain videos follow, in
  batches too; and one transaction at the end puts the photos into their albums in the order
  of the plan. So each transaction is one step to undo. One step for the whole import would be
  one gesture of the engine, which ends when anything else changes the project and after 10 s
  without a transaction of it, as reading the files of a batch may take; and a step that is
  undone takes a batch out whole, which an import that is run again puts back.
- **Again.** A photo whose file is the media of a photo of the project already is not added
  again, matched by the path of the file; an album is found again by its name among the albums
  inside the same one. So an import that was stopped, or one of a library that has grown, adds
  only what is new, and puts what it finds into its albums.
- **What is left out** is told with why (:class:`Omitted`): a file that is not there or that the
  engine cannot read, a picture that is no still. A look, a live video or the RAW of a pair that
  cannot be read leaves the photo as it is without it, and is told among the notes.
- **Stopping.** The import may be cancelled between any two transactions, and each transaction
  is done whole or not at all; what was done stays, and the next run goes on from there.
"""

import asyncio
import math
import os
from collections.abc import Callable, Iterable, Iterator, Mapping, Sequence
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Literal, Protocol, cast

from clavilux.spelling import spelled
from clavilux.video import edits
from clavilux.video.engine import Applied, EngineError

__all__ = [
    "APPLE_EDIT",
    "BATCH",
    "HIDDEN_ALBUM",
    "PEOPLE",
    "OmissionKind",
    "Omitted",
    "Phase",
    "Plan",
    "PlannedAlbum",
    "PlannedLook",
    "PlannedPhoto",
    "PlannedVideo",
    "Progress",
    "Report",
    "Studio",
    "import_plan",
    "taken_of",
]

APPLE_EDIT = "Apple 编辑"
"""The name of the version that starts from Apple's render of an edit."""

HIDDEN_ALBUM = "已隐藏（Apple）"  # noqa: RUF001 - the brackets of Chinese, as the plan names it
"""The album of the hidden photos of a library of Apple Photos, where they are asked for."""

PEOPLE = "人物/"
"""What the keyword of a person that Apple Photos recognised begins with, before the name."""

BATCH = 50
"""How many photos one transaction adds: a few hundred files read and added at once."""

_RAW_LOOK = "RAW"
_JPEG_LOOK = "JPEG"
_KEYWORD_MOST = 255
_KEYWORDS_MOST = 1000
_TITLE_MOST = 1000
_CAPTION_MOST = 10_000
_ALBUM_NAME_MOST = 100
_ALBUM_DEPTH = 16
_OFFSET_MOST = 1080
_TOLD_MOST = 1000
"""How many omissions and notes a report lists; the rest are counted."""

_UNREADABLE = -32002
_REFUSED = (-32001, -32602)

OmissionKind = Literal[
    "icloud", "referenced", "missing", "unreadable", "not_still", "refused", "apple"
]
Phase = Literal["scan", "albums", "photos", "videos", "order"]


@dataclass(frozen=True, slots=True)
class PlannedLook:
    """A version of a photo besides its first, which starts from another picture.

    Attributes:
        name: The name of the version.
        still: The picture that it starts from.
        live_video: The video that it plays as the live part, in place of the photo's.
    """

    name: str
    still: Path
    live_video: Path | None = None


@dataclass(frozen=True, slots=True)
class PlannedPhoto:
    """A photo to add.

    Attributes:
        key: What the plan knows it by: the id of an asset of Apple Photos, or the path of a
            file of a folder.
        name: What the user knows it by, for what is told of it: the name of its file.
        original: The picture of its first version, ``Version 1``.
        live_video: The video of a live photo.
        looks: Its other versions, in order after the first.
        current: The version that it shows: 0 for the first, ``n`` for ``looks[n - 1]``.
        raw: The RAW of a pair of RAW and JPEG whose JPEG is ``original``.
        raw_original: Whether the RAW is the original of the pair. Where the engine reads it, it
            is then the picture of the first version, and the JPEG a version named ``JPEG``;
            otherwise the RAW is a version named ``RAW``.
        flag: ``pick`` for a favourite.
        keywords: Its keywords.
        title: Its title.
        caption: Its caption.
        taken: When it was taken: seconds of UTC since 1970, and the minutes east of UTC of the
            clock of the place where they are known.
        place: Where it was taken: degrees north and east.
    """

    key: str
    name: str
    original: Path
    live_video: Path | None = None
    looks: tuple[PlannedLook, ...] = ()
    current: int = 0
    raw: Path | None = None
    raw_original: bool = False
    flag: Literal["none", "pick"] = "none"
    keywords: tuple[str, ...] = ()
    title: str | None = None
    caption: str | None = None
    taken: tuple[int, int | None] | None = None
    place: tuple[float, float] | None = None


@dataclass(frozen=True, slots=True)
class PlannedVideo:
    """A video to add as media: it is no photo, and no album holds it.

    Attributes:
        key: What the plan knows it by.
        name: What the user knows it by.
        path: Its file.
    """

    key: str
    name: str
    path: Path


@dataclass(frozen=True, slots=True)
class PlannedAlbum:
    """An album to find or make, with what it holds.

    Attributes:
        name: Its name.
        photos: The keys of its photos, in order.
        albums: The albums inside it, in order: a folder is an album that holds albums.
    """

    name: str
    photos: tuple[str, ...] = ()
    albums: "tuple[PlannedAlbum, ...]" = ()


@dataclass(frozen=True, slots=True)
class Omitted:
    """What was not imported, and why.

    Attributes:
        name: What the user knows it by: a file, or a photo of Apple Photos.
        reason: Why, for a person.
        kind: Why, for a page to say in its language: ``icloud`` (the original is in iCloud
            only), ``referenced`` (the file is on the Mac, outside the library, and is not there
            or cannot be reached from this system), ``missing`` (there is no such file),
            ``unreadable`` (the engine cannot read it), ``not_still`` (it is no still picture),
            ``refused`` (the engine refused to add it) or ``apple`` (Apple Photos' library holds
            it oddly).
    """

    name: str
    reason: str
    kind: OmissionKind


@dataclass(frozen=True, slots=True)
class Plan:
    """What an import takes in.

    Attributes:
        photos: The photos, in the order that they are added.
        videos: The videos that are no photos, added as media.
        albums: The albums at the top, in order.
        left_out: What was left out while it was planned.
        notes: What was found while it was planned that does not keep a photo out.
    """

    photos: tuple[PlannedPhoto, ...]
    videos: tuple[PlannedVideo, ...] = ()
    albums: tuple[PlannedAlbum, ...] = ()
    left_out: tuple[Omitted, ...] = ()
    notes: tuple[str, ...] = ()


@dataclass(frozen=True, slots=True)
class Progress:
    """How far an import has come.

    Attributes:
        phase: What it does: ``albums``, ``photos``, ``videos``, or ``order`` (putting the
            photos into their albums).
        done: How many of that it has done.
        total: How many there are of it.
    """

    phase: Phase
    done: int
    total: int


@dataclass(slots=True)
class Report:
    """What an import did.

    Attributes:
        photos: How many photos it added.
        already: How many photos of the plan the project had already.
        videos: How many videos it added as media.
        albums: How many albums it made.
        steps: How many transactions it applied, each one step to undo.
        left_out: What it did not import, and why.
        notes: What it found that kept no photo out: a look, a live video or a RAW left out.
    """

    photos: int = 0
    already: int = 0
    videos: int = 0
    albums: int = 0
    steps: int = 0
    left_out: list[Omitted] = field(default_factory=list[Omitted])
    notes: list[str] = field(default_factory=list[str])

    def document(self) -> dict[str, object]:
        """The report as JSON, with at most a thousand omissions and notes, and their counts."""
        return {
            "photos": self.photos,
            "already": self.already,
            "videos": self.videos,
            "albums": self.albums,
            "steps": self.steps,
            "left_out": [
                {"name": one.name, "reason": one.reason, "kind": one.kind}
                for one in self.left_out[:_TOLD_MOST]
            ],
            "left_out_count": len(self.left_out),
            "notes": self.notes[:_TOLD_MOST],
            "notes_count": len(self.notes),
        }


class Studio(Protocol):
    """What an import asks of the engine of a project (:mod:`clavilux.video.engine`)."""

    async def project(self) -> tuple[int, dict[str, Any]]:
        """Return the revision and the project."""
        ...

    async def inspected(
        self, paths: Sequence[Path], *, stills: bool = False
    ) -> list[dict[str, Any]]:
        """Read files as media, with empty ids, changing nothing.

        With ``stills``, raw files are read as photographs (a DNG never as a frame of CinemaDNG).
        """
        ...

    async def apply(self, ops: Sequence[Mapping[str, Any]]) -> Applied:
        """Apply a transaction."""
        ...


def taken_of(seconds: float, utc_offset: int | None) -> tuple[int, int | None]:
    """When a photo was taken, as the engine keeps it: from seconds since 1970 and an offset.

    The offset, in seconds east of UTC, becomes minutes, and is left out where it is more than
    the 18 hours that the engine takes.
    """
    offset = None if utc_offset is None else round(utc_offset / 60)
    if offset is not None and abs(offset) > _OFFSET_MOST:
        offset = None
    return math.floor(seconds), offset


async def import_plan(
    studio: Studio,
    plan: Plan,
    *,
    batch: int = BATCH,
    told: Callable[[Progress], None] = lambda progress: None,
) -> Report:
    """Take what a plan holds into the project, in batches of transactions.

    Args:
        studio: The engine of the project.
        plan: What to take in.
        batch: How many photos one transaction adds.
        told: What is told how far it has come, after each transaction.

    Raises:
        EngineError: The engine could not be reached, or refused what no smaller transaction
            would change.
        ValueError: ``batch`` is not 1 or more.
    """
    if batch < 1:
        raise ValueError("a batch holds one photo at least")
    report = Report(left_out=list(plan.left_out), notes=list(plan.notes))
    keys = _Keys()
    _, project = await studio.project()
    media = await asyncio.to_thread(_media_of, project, keys)
    await keys.learn(_paths_of(plan))
    shown = {
        str(photo.get("media")): str(photo.get("id"))
        for photo in cast("list[dict[str, Any]]", project.get("photos") or [])
    }
    placed: dict[str, str] = {}
    todo: list[PlannedPhoto] = []
    planned: set[str] = set()
    for photo in plan.photos:
        if photo.key in planned:
            continue
        planned.add(photo.key)
        found = _already(photo, media, shown, keys)
        if found is not None:
            placed[photo.key] = found
            report.already += 1
        else:
            todo.append(photo)
    albums = await _albums(studio, project, plan.albums, report, told)
    total = len(todo)
    told(Progress("photos", 0, total))
    try:
        for start in range(0, total, batch):
            await _photos(studio, todo[start : start + batch], media, placed, report, keys)
            told(Progress("photos", min(start + batch, total), total))
        await _videos(studio, plan.videos, media, batch, report, told, keys)
    except (OSError, EngineError) as error:
        pending = [photo.name for photo in todo if photo.key not in placed]
        pending.extend(video.name for video in plan.videos if keys(video.path) not in media)
        note = ""
        try:
            await _order(studio, albums, placed, report, told)
        except (OSError, EngineError) as ordering:
            note = f" Album ordering also failed: {ordering}."
        raise EngineError(
            f"Import interrupted: {error}. Added {report.photos} photos, {report.videos} videos. "
            f"Not confirmed ({len(pending)}): {', '.join(pending[:20])}.{note} "
            "Retry the same import to continue.",
            code=error.code if isinstance(error, EngineError) else -32603,
            data={"report": report.document(), "pending": pending},
        ) from error
    await _order(studio, albums, placed, report, told)
    return report


def _key(path: Path | str) -> str:
    """A path as it is compared: whole, and in the case that the system compares it in.

    On macOS that is the spelling that the disk gives the names that it holds, see
    :mod:`clavilux.spelling`: its disk takes a name in another case, or with an accent stored
    another way, for the same name.
    """
    return os.path.normcase(spelled(Path(path).absolute()))


class _Keys:
    """The keys of the paths of one import (:func:`_key`), each found once.

    On macOS the disk is asked for every name on the way to find a key, and an import compares
    the path of a file again and again: with the media of the project, with the files of its
    batch, with what the engine says it cannot read. So an import finds the key of each path
    once, by the path as it is written, whether the plan or the project or the engine gives it,
    and finds the keys of many paths together, off the loop of events.
    """

    def __init__(self) -> None:
        self._found: dict[str, str] = {}

    def __call__(self, path: Path | str) -> str:
        """Return the key of a path, found now where it was not found before."""
        written = os.fspath(path)
        key = self._found.get(written)
        if key is None:
            key = self._found[written] = _key(written)
        return key

    async def learn(self, paths: Iterable[Path | str]) -> None:
        """Find the keys of paths whose keys were not found before, together, off the loop."""
        new = [
            written
            for written in dict.fromkeys(os.fspath(path) for path in paths)
            if written not in self._found
        ]
        if new:
            found = await asyncio.to_thread(lambda: [_key(written) for written in new])
            self._found.update(zip(new, found, strict=True))


def _paths_of(plan: Plan) -> Iterator[Path]:
    """Every file of a plan: of its photos, their looks and live videos, and of its videos."""
    for photo in plan.photos:
        yield photo.original
        for path in (photo.raw, photo.live_video):
            if path is not None:
                yield path
        for look in photo.looks:
            yield look.still
            if look.live_video is not None:
                yield look.live_video
    for video in plan.videos:
        yield video.path


def _media_of(project: Mapping[str, Any], keys: _Keys) -> dict[str, dict[str, Any]]:
    """The media of a project, by the keys of the paths of their files."""
    found: dict[str, dict[str, Any]] = {}
    for item in cast("list[dict[str, Any]]", project.get("media") or []):
        path = item.get("path")
        if isinstance(path, str) and path:
            found.setdefault(keys(path), item)
    return found


def _already(
    photo: PlannedPhoto,
    media: Mapping[str, dict[str, Any]],
    shown: Mapping[str, str],
    keys: _Keys,
) -> str | None:
    """The photo of the project that a planned photo is already, by the file of its media."""
    for path in (photo.original, photo.raw):
        item = media.get(keys(path)) if path is not None else None
        if item is not None and str(item.get("id")) in shown:
            return shown[str(item.get("id"))]
    return None


def _still(item: Mapping[str, Any] | None) -> bool:
    video = _video(item)
    return video is not None and video.get("still") is True


def _moving(item: Mapping[str, Any] | None) -> bool:
    video = _video(item)
    return video is not None and video.get("still") is not True


def _video(item: Mapping[str, Any] | None) -> dict[str, Any] | None:
    facts = item.get("facts") if item is not None else None
    video = cast("dict[str, Any]", facts).get("video") if isinstance(facts, dict) else None
    return cast("dict[str, Any]", video) if isinstance(video, dict) else None


@dataclass(slots=True)
class _Read:
    """The files of a batch: the media of each, by its key, or why it could not be read."""

    items: dict[str, dict[str, Any]] = field(default_factory=dict[str, dict[str, Any]])
    failed: dict[str, str] = field(default_factory=dict[str, str])
    missing: set[str] = field(default_factory=set[str])


async def _read(
    studio: Studio,
    paths: Iterable[Path],
    media: Mapping[str, dict[str, Any]],
    read: _Read,
    keys: _Keys,
) -> None:
    """Read the files that the project has no media of, each once, into ``read``.

    The engine reads none where one cannot be read, and names that one: it is put among the
    failed, and the others are read again without it.
    """
    wanted: dict[str, Path] = {}
    for path in paths:
        key = keys(path)
        if key not in media and key not in read.items and key not in read.failed:
            wanted.setdefault(key, path)
    there = await asyncio.to_thread(lambda: {key for key, path in wanted.items() if path.is_file()})
    read.missing.update(key for key in wanted if key not in there)
    remaining = {key: path for key, path in wanted.items() if key in there}
    while remaining:
        try:
            items = await studio.inspected(list(remaining.values()), stills=True)
        except EngineError as error:
            data = error.data or {}
            named = data.get("path")
            if error.code != _UNREADABLE or not isinstance(named, str):
                raise
            await keys.learn([named])
            key = keys(named)
            if key not in remaining:
                raise
            said = data.get("message") or data.get("reason") or str(error)
            read.failed[key] = str(said)
            del remaining[key]
            continue
        read.items.update(zip(remaining, items, strict=True))
        break


class _Ops:
    """The operations of a transaction that adds photos, and the names that they give."""

    def __init__(self, media: Mapping[str, dict[str, Any]], read: _Read, keys: _Keys) -> None:
        self.media = media
        self.read = read
        self.keys = keys
        self.ops: list[dict[str, Any]] = []
        self.photos: list[dict[str, Any]] = []
        self.named_media: dict[str, str] = {}
        self.named_photos: dict[str, str] = {}

    def item(self, path: Path | None) -> dict[str, Any] | None:
        """The media of a file, of the project or as it was read; ``None`` where there is none."""
        if path is None:
            return None
        key = self.keys(path)
        return self.media.get(key) or self.read.items.get(key)

    def why(self, path: Path) -> tuple[str, OmissionKind]:
        """Why a file has no media."""
        key = self.keys(path)
        if key in self.read.missing:
            return f"there is no file {path}", "missing"
        said = self.read.failed.get(key, "it was not read")
        return f"the engine cannot read {path}: {said}", "unreadable"

    def id(self, path: Path) -> str:
        """The id of the media of a file: of the project, or a ``$name`` that this adds."""
        key = self.keys(path)
        known = self.media.get(key)
        if known is not None:
            return str(known["id"])
        name = self.named_media.get(key)
        if name is None:
            name = f"$m{len(self.named_media)}"
            self.named_media[key] = name
            item = dict(self.read.items[key])
            item["id"] = name
            self.ops.append({"op": "add_media", "media": item})
        return name

    def transaction(self) -> list[dict[str, Any]]:
        """The media, then the photos, as one transaction."""
        return [*self.ops, {"op": "add_photos", "photos": [{"photo": p} for p in self.photos]}]


def _photo_ops(
    photos: Sequence[PlannedPhoto],
    media: Mapping[str, dict[str, Any]],
    read: _Read,
    report: Report,
    keys: _Keys,
) -> _Ops:
    """The operations that add photos, telling what of them is left out."""
    built = _Ops(media, read, keys)
    for photo in photos:
        made = _photo(photo, built, report)
        if made is not None:
            name = f"$p{len(built.named_photos)}"
            made["id"] = name
            built.named_photos[photo.key] = name
            built.photos.append(made)
    return built


def _photo(photo: PlannedPhoto, built: _Ops, report: Report) -> dict[str, Any] | None:
    """A photo as ``add_photos`` takes it, or ``None`` where it is left out."""
    original = built.item(photo.original)
    raw = built.item(photo.raw)
    if photo.raw is not None and not _still(raw):
        because = (
            built.why(photo.raw)[0] if raw is None else "the engine does not read it as a still yet"
        )
        report.notes.append(f"{photo.name}: the RAW {photo.raw} is left out: {because}")
        raw = None
    if original is None:
        reason, kind = built.why(photo.original)
        report.left_out.append(Omitted(photo.name, reason, kind))
        return None
    if not _still(original):
        reason = f"{photo.original} is no still picture that the engine reads"
        report.left_out.append(Omitted(photo.name, reason, "not_still"))
        return None
    first, pair = photo.original, None
    if raw is not None and photo.raw is not None:
        if photo.raw_original:
            first, pair = photo.raw, edits.new_look(_JPEG_LOOK, media=built.id(photo.original))
        else:
            pair = edits.new_look(_RAW_LOOK, media=built.id(photo.raw))
    looks = [edits.new_look(edits.FIRST_VERSION)]
    current = 0
    for index, planned in enumerate(photo.looks, start=1):
        if not _still(built.item(planned.still)):
            report.notes.append(
                f"{photo.name}: the version {planned.name} is left out: "
                + (
                    built.why(planned.still)[0]
                    if built.item(planned.still) is None
                    else f"{planned.still} is no still picture"
                )
            )
            continue
        live = _live(photo, planned.live_video, built, report)
        looks.append(edits.new_look(planned.name, media=built.id(planned.still), live_video=live))
        if photo.current == index:
            current = len(looks) - 1
    if pair is not None:
        looks.append(pair)
    made = edits.new_photo(
        built.id(first), live_video=_live(photo, photo.live_video, built, report)
    )
    made["versions"] = looks
    made["version"] = current
    made["flag"] = photo.flag
    keywords = _keywords(photo, report)
    if keywords:
        made["keywords"] = keywords
    if photo.title:
        made["title"] = photo.title[:_TITLE_MOST]
        if len(photo.title) > _TITLE_MOST:
            report.notes.append(f"{photo.name}: title shortened to {_TITLE_MOST} characters")
    if photo.caption:
        made["caption"] = photo.caption[:_CAPTION_MOST]
        if len(photo.caption) > _CAPTION_MOST:
            report.notes.append(f"{photo.name}: caption shortened to {_CAPTION_MOST} characters")
    if photo.taken is not None:
        made["time"] = edits.taken(*photo.taken)
    if photo.place is not None:
        made["place"] = edits.location(*photo.place)
    return made


def _live(photo: PlannedPhoto, path: Path | None, built: _Ops, report: Report) -> str | None:
    """The media of a live video, or ``None``, telling why where there is a file but no video."""
    if path is None:
        return None
    item = built.item(path)
    if _moving(item):
        return built.id(path)
    why = built.why(path)[0] if item is None else f"{path} is no video"
    report.notes.append(f"{photo.name}: the live video is left out: {why}")
    return None


def _keywords(photo: PlannedPhoto, report: Report) -> list[str]:
    """The keywords that the engine takes: each once, of 1 to 255 characters, 1000 at most."""
    kept: list[str] = []
    for keyword in photo.keywords:
        if not keyword or keyword in kept:
            continue
        if len(keyword) > _KEYWORD_MOST:
            report.notes.append(f"{photo.name}: the keyword {keyword[:40]}… is too long, left out")
            continue
        kept.append(keyword)
    if len(kept) > _KEYWORDS_MOST:
        report.notes.append(f"{photo.name}: only its first {_KEYWORDS_MOST} keywords are kept")
    return kept[:_KEYWORDS_MOST]


async def _photos(
    studio: Studio,
    photos: Sequence[PlannedPhoto],
    media: dict[str, dict[str, Any]],
    placed: dict[str, str],
    report: Report,
    keys: _Keys,
) -> None:
    """Add a batch of photos as one transaction, or one by one where the engine refuses it."""
    read = _Read()
    await _read(
        studio,
        [
            path
            for photo in photos
            for path in (
                photo.original,
                photo.live_video,
                *(look.still for look in photo.looks),
                *(look.live_video for look in photo.looks),
            )
            if path is not None
        ],
        media,
        read,
        keys,
    )
    # A RAW that the engine cannot read yet is read alone, so that it holds up nothing else.
    for photo in photos:
        if photo.raw is not None:
            await _read(studio, [photo.raw], media, read, keys)
    # What is told of the batch is kept apart until it is taken: a batch that the engine
    # refuses is added again a photo at a time, which tells it again.
    found = Report()
    built = _photo_ops(photos, media, read, found, keys)
    if built.photos:
        try:
            applied = await studio.apply(built.transaction())
        except EngineError as error:
            if error.code not in _REFUSED:
                raise
            if len(photos) > 1:
                for photo in photos:
                    await _photos(studio, [photo], media, placed, report, keys)
                return
            report.left_out.append(
                Omitted(photos[0].name, f"the engine refused it: {error}", "refused")
            )
            return
        _took(built, applied, media, placed, report)
    report.left_out += found.left_out
    report.notes += found.notes


def _took(
    built: _Ops,
    applied: Applied,
    media: dict[str, dict[str, Any]],
    placed: dict[str, str],
    report: Report,
) -> None:
    """Keep the ids that the engine gave the media and the photos of a transaction."""
    for key, name in built.named_media.items():
        id = applied.names.get(name)
        if id is not None:
            item = dict(built.read.items[key])
            item["id"] = id
            media[key] = item
    for key, name in built.named_photos.items():
        id = applied.names.get(name)
        if id is not None:
            placed[key] = id
            report.photos += 1
    report.steps += 1


async def _videos(
    studio: Studio,
    videos: Sequence[PlannedVideo],
    media: dict[str, dict[str, Any]],
    batch: int,
    report: Report,
    told: Callable[[Progress], None],
    keys: _Keys,
) -> None:
    """Add the videos that the project has not as media, a batch to a transaction."""
    todo = [video for video in videos if keys(video.path) not in media]
    total = len(todo)
    for start in range(0, total, batch):
        chunk = todo[start : start + batch]
        read = _Read()
        await _read(studio, [video.path for video in chunk], media, read, keys)
        built = _Ops(media, read, keys)
        for video in chunk:
            item = built.item(video.path)
            if item is None:
                reason, kind = built.why(video.path)
                report.left_out.append(Omitted(video.name, reason, kind))
            elif keys(video.path) not in built.named_media:
                built.id(video.path)
        if built.ops:
            applied = await studio.apply(built.ops)
            for key, name in built.named_media.items():
                id = applied.names.get(name)
                if id is not None:
                    media[key] = {**read.items[key], "id": id}
                    report.videos += 1
            report.steps += 1
        told(Progress("videos", min(start + batch, total), total))


_AlbumKey = tuple[tuple[str, int], ...]
"""Where an album is in the tree: the name of each album down to it, and how many albums of that
name come before it beside it."""


def _existing_albums(project: Mapping[str, Any]) -> dict[_AlbumKey, str]:
    """The albums of a project, by where they are in the tree."""
    albums = cast("list[dict[str, Any]]", project.get("albums") or [])
    inside: dict[str | None, list[dict[str, Any]]] = {}
    for album in albums:
        parent = album.get("parent")
        inside.setdefault(parent if isinstance(parent, str) else None, []).append(album)
    found: dict[_AlbumKey, str] = {}

    def walk(parent: str | None, above: _AlbumKey, seen: set[str]) -> None:
        counted: dict[str, int] = {}
        for album in inside.get(parent, []):
            id = str(album.get("id"))
            if id in seen:
                continue
            seen.add(id)
            name = str(album.get("name", ""))
            nth = counted.get(name, 0)
            counted[name] = nth + 1
            key = (*above, (name, nth))
            found.setdefault(key, id)
            walk(id, key, seen)

    walk(None, (), set())
    return found


def _bounded(album: PlannedAlbum, level: int, report: Report) -> PlannedAlbum:
    """An album with names the engine takes, and no album more than 16 levels down.

    The albums below the 16th level are not made: their photos go into the album at that level.
    """
    name = album.name[:_ALBUM_NAME_MOST]
    if name != album.name:
        report.notes.append(f"Album name shortened to {name}")
    if level < _ALBUM_DEPTH:
        inner = tuple(_bounded(one, level + 1, report) for one in album.albums)
        return PlannedAlbum(name, album.photos, inner)
    photos = list(album.photos)
    stack = list(album.albums)
    if stack:
        report.notes.append(
            f"the albums inside {name} are more than {_ALBUM_DEPTH} levels down: "
            "their photos are put into it"
        )
    while stack:
        one = stack.pop(0)
        photos += [key for key in one.photos if key not in photos]
        stack[0:0] = list(one.albums)
    return PlannedAlbum(name, tuple(dict.fromkeys(photos)))


async def _albums(
    studio: Studio,
    project: Mapping[str, Any],
    planned: Sequence[PlannedAlbum],
    report: Report,
    told: Callable[[Progress], None],
) -> list[tuple[PlannedAlbum, str]]:
    """Find or make every album of a plan, in one transaction, and return each with its id."""
    existing = _existing_albums(project)
    ops: list[dict[str, Any]] = []
    found: list[tuple[PlannedAlbum, str]] = []

    def visit(albums: Sequence[PlannedAlbum], parent: str | None, above: _AlbumKey) -> None:
        counted: dict[str, int] = {}
        for album in albums:
            nth = counted.get(album.name, 0)
            counted[album.name] = nth + 1
            key = (*above, (album.name, nth))
            id = existing.get(key)
            if id is None:
                id = f"$a{len(ops)}"
                ops.append(edits.add_album(album.name, parent=parent, id=id))
            found.append((album, id))
            visit(album.albums, id, key)

    visit([_bounded(album, 1, report) for album in planned], None, ())
    if ops:
        applied = await studio.apply(ops)
        found = [(album, applied.names.get(id, id)) for album, id in found]
        report.albums += len(ops)
        report.steps += 1
        told(Progress("albums", 1, 1))
    return found


async def _order(
    studio: Studio,
    albums: Sequence[tuple[PlannedAlbum, str]],
    placed: Mapping[str, str],
    report: Report,
    told: Callable[[Progress], None],
) -> None:
    """Put the photos into their albums in the order of the plan, as one transaction.

    An album keeps the photos that it held besides, after them.
    """
    if not any(album.photos for album, _ in albums):
        return
    _, project = await studio.project()
    there = {
        str(photo.get("id")) for photo in cast("list[dict[str, Any]]", project.get("photos") or [])
    }
    held = {
        str(album.get("id")): [str(one) for one in cast("list[object]", album.get("photos") or [])]
        for album in cast("list[dict[str, Any]]", project.get("albums") or [])
    }
    ops: list[dict[str, Any]] = []
    for album, id in albums:
        wanted = list(
            dict.fromkeys(placed[key] for key in album.photos if placed.get(key) in there)
        )
        if id not in held or not wanted:
            continue
        before = held[id]
        taken = set(wanted)
        after = [*wanted, *(one for one in before if one not in taken)]
        if after != before:
            ops.append(edits.set_album(id, photos=after))
    if ops:
        await studio.apply(ops)
        report.steps += 1
    told(Progress("order", 1, 1))

"""What ``video_info`` tells of a project that is too large to be told whole.

A project of tens of thousands of clips, told whole, is far beyond what a model reads: of such
a one ``video_info`` gives an overview, whose size does not grow with the clips and the media of
the project, and its timelines, clips, media and bins a page at a time, with filters. A small
project (:func:`small`) is still told whole, as it was.

The engine gives a project whole (``project.get``) and nothing of it by ranges, so the counts,
the filters and the pages are worked out here, over the project as it was read once.
"""

import json
from collections import Counter
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from typing import Any, Literal, TypeVar, cast

from columbina.video import edits, grading, markers, stabilize
from columbina.video.span import placed, source_span

__all__ = [
    "BINS_TOLD",
    "PAGE",
    "PAGE_MOST",
    "SMALL_CLIPS",
    "SMALL_MEDIA",
    "TIMELINES_TOLD",
    "TRACKS_TOLD",
    "Asked",
    "InfoError",
    "Items",
    "bins_found",
    "checked",
    "clip_told",
    "clips_found",
    "media_found",
    "overview",
    "sliced",
    "small",
    "timeline_row",
    "timelines_found",
    "written",
]

SMALL_CLIPS = 60
"""The clips and cues, of the timelines asked for, up to which a project is told whole."""
SMALL_MEDIA = 30
"""The media up to which a project is told whole."""
PAGE = 25
"""The items of a page where the call says no limit."""
PAGE_MOST = 50
"""The items of a page at most: as many clips or media, each told whole, as a result holds."""
TIMELINES_TOLD = 8
"""The timelines that an overview tells with their tracks; the others come by pages."""
TRACKS_TOLD = 32
"""The tracks of a timeline that an overview tells one by one."""
BINS_TOLD = 40
"""The bins that an overview tells one by one; the others come by pages."""
_NAMED = 12
"""The ids that a refusal names at most, of those that could have been meant."""

_T = TypeVar("_T")

Items = Literal["timelines", "clips", "media", "bins"]
"""The lists of a project that are told a page at a time."""

_FILTERS: Mapping[Items, tuple[str, ...]] = {
    "timelines": ("search",),
    "clips": ("timeline", "track", "range", "search"),
    "media": ("bin", "search"),
    "bins": ("search",),
}
"""What narrows each list, besides ``offset`` and ``limit``."""

_HOW = (
    "This project is too large to be listed whole. items=clips lists the clips of one timeline "
    "(timeline; filters: track, range {from,to} in timeline frames, search); items=media lists "
    "media (filters: bin, search); items=timelines and items=bins list those (filter: search). "
    f"A page has limit items ({PAGE} unless given, {PAGE_MOST} at most), total, remaining and "
    "next: give next.offset as offset for the page after it."
)


class InfoError(Exception):
    """What is wrong with what ``video_info`` was asked, said so that it can be put right."""


@dataclass(frozen=True)
class Asked:
    """The page of a list that a call asks for.

    Attributes:
        items: The list; ``None`` for the summary of the project.
        track: Of clips, the id of the only track that they are taken from.
        frames: Of clips, the frames of the timeline ``[from, to)`` that they touch.
        search: The text that a name holds, whatever its case.
        bin: Of media, the id of the bin that they are in; ``root`` for media in no bin.
        offset: How many items are skipped.
        limit: How many items a page holds at most; ``None`` for :data:`PAGE`.
    """

    items: Items | None = None
    track: str | None = None
    frames: tuple[int, int] | None = None
    search: str | None = None
    bin: str | None = None
    offset: int = 0
    limit: int | None = None


def checked(asked: Asked, *, scope: str | None, timeline: str | None) -> None:
    """Refuse a page that is asked for with what does not go with it.

    Raises:
        InfoError: What is wrong, with what is allowed in its place.
    """
    given = {
        "track": asked.track is not None,
        "range": asked.frames is not None,
        "search": asked.search is not None,
        "bin": asked.bin is not None,
        "offset": asked.offset != 0,
        "limit": asked.limit is not None,
    }
    if asked.items is None:
        stray = [name for name, there in given.items() if there]
        if stray:
            raise InfoError(
                f"{', '.join(stray)} page through one list: give items with them, one of "
                f"{', '.join(_FILTERS)}"
            )
        return
    if scope is not None:
        raise InfoError(
            f"scope={scope} and items={asked.items} are two answers: give one of them in a call"
        )
    allowed = _FILTERS[asked.items]
    given["timeline"] = timeline is not None
    for name in ("timeline", "track", "range", "search", "bin"):
        if given[name] and name not in allowed:
            takes = [one for one, filters in _FILTERS.items() if name in filters]
            raise InfoError(
                f"{name} does not go with items={asked.items}, which takes "
                f"{', '.join(allowed)}; {name} goes with items={' or '.join(takes)}"
            )
    if asked.frames is not None and not 0 <= asked.frames[0] < asked.frames[1]:
        raise InfoError(
            "range is timeline frames {from,to}: from 0 or more, and to greater than from"
        )
    if asked.search is not None and not asked.search.strip():
        raise InfoError("search is some text of a name; leave it out to list every item")
    if asked.offset < 0:
        raise InfoError("offset is 0 or more: next.offset of the page before")
    if asked.limit is not None and not 1 <= asked.limit <= PAGE_MOST:
        raise InfoError(f"limit is from 1 to {PAGE_MOST} items a page")


def written(value: object) -> str:
    """An overview or a page as the model reads it: on one line, which costs fewer tokens."""
    return json.dumps(value, ensure_ascii=False)


def _rows(track: Mapping[str, Any]) -> list[dict[str, Any]]:
    """The clips of a track of picture or of sound, or the cues of a track of subtitles."""
    rows: list[dict[str, Any]] = track.get("clips", track.get("cues", []))
    return rows


def small(project: Mapping[str, Any], timelines: Sequence[Mapping[str, Any]]) -> bool:
    """Whether a project is told whole: few clips on the timelines asked for, and few media."""
    rows = sum(len(_rows(track)) for timeline in timelines for track in timeline["tracks"])
    return rows <= SMALL_CLIPS and len(project["media"]) <= SMALL_MEDIA


def _frames(timeline: Mapping[str, Any]) -> int:
    """How many frames a timeline lasts: where the last of its clips and cues ends."""
    return max(
        (one["start"] + one["length"] for track in timeline["tracks"] for one in _rows(track)),
        default=0,
    )


def _track_row(track: Mapping[str, Any]) -> dict[str, Any]:
    """A track in short: how many clips or cues it has, and the frames that they lie within."""
    rows = _rows(track)
    row: dict[str, Any] = {
        "id": track["id"],
        "kind": track["kind"],
        "name": track.get("name", ""),
        "cues" if track["kind"] == "subtitle" else "clips": len(rows),
    }
    if rows:
        row["from"] = min(one["start"] for one in rows)
        row["to"] = max(one["start"] + one["length"] for one in rows)
    if track.get("enabled") is False:
        row["enabled"] = False
    if track.get("locked"):
        row["locked"] = True
    return row


def timeline_row(timeline: Mapping[str, Any], *, tracks: bool) -> dict[str, Any]:
    """A timeline in short, with its tracks one by one where ``tracks`` says so.

    ``frames`` is how long it lasts and ``duration`` that as a timecode from nothing;
    ``starts_at`` is the timecode that it starts at, where it says one, as the whole listing
    writes it. ``tracks_by_kind`` counts its tracks; of more than :data:`TRACKS_TOLD` tracks
    the first are told, and ``tracks_more`` how many are not.
    """
    rate = edits.Rate.model_validate(timeline["rate"])
    listed: list[dict[str, Any]] = timeline["tracks"]
    frames = _frames(timeline)
    row: dict[str, Any] = {
        "id": timeline["id"],
        "name": timeline.get("name", ""),
        "rate": timeline["rate"],
        "width": timeline.get("width"),
        "height": timeline.get("height"),
        "frames": frames,
        "duration": markers.timecode_text(edits.Timecode(frame=frames), rate),
    }
    if timeline.get("start_timecode") is not None:
        row["start_timecode"] = timeline["start_timecode"]
        row["starts_at"] = markers.timecode_text(markers.start_of(timeline), rate)
    row["clips"] = sum(len(_rows(track)) for track in listed if track["kind"] != "subtitle")
    cues = sum(len(_rows(track)) for track in listed if track["kind"] == "subtitle")
    if cues:
        row["cues"] = cues
    row["markers"] = len(timeline.get("markers") or [])
    row["tracks_by_kind"] = dict(Counter(str(track["kind"]) for track in listed))
    if tracks:
        row["tracks"] = [_track_row(track) for track in listed[:TRACKS_TOLD]]
        if len(listed) > TRACKS_TOLD:
            row["tracks_more"] = len(listed) - TRACKS_TOLD
    return row


def _bin_rows(
    project: Mapping[str, Any], bins: Sequence[Mapping[str, Any]]
) -> list[dict[str, Any]]:
    """Bins as the project holds them, each with how many media and bins are directly in it."""
    media = Counter(str(item.get("bin")) for item in project["media"] if item.get("bin"))
    inner = Counter(str(one.get("parent")) for one in project["bins"] if one.get("parent"))
    return [{**one, "media": media[str(one["id"])], "bins": inner[str(one["id"])]} for one in bins]


def overview(
    directory: str,
    revision: int,
    project: Mapping[str, Any],
    timelines: Sequence[Mapping[str, Any]],
) -> dict[str, Any]:
    """A project in short, whose size does not grow with its clips or its media.

    ``counts`` are of the whole project. Of ``timelines``, those asked for, the first
    :data:`TIMELINES_TOLD` are told with their tracks (:func:`timeline_row`); of the media pool,
    how many media it holds, how many in no bin, and the first :data:`BINS_TOLD` bins with what
    is directly in each. ``more`` says how the rest is asked for.
    """
    every: list[dict[str, Any]] = project["timelines"]
    bins: list[dict[str, Any]] = project["bins"]
    media: list[dict[str, Any]] = project["media"]
    tracks: Counter[str] = Counter()
    clips = cues = marked = 0
    for timeline in every:
        marked += len(timeline.get("markers") or [])
        for track in timeline["tracks"]:
            tracks[str(track["kind"])] += 1
            if track["kind"] == "subtitle":
                cues += len(_rows(track))
                continue
            clips += len(_rows(track))
            marked += sum(len(clip.get("markers") or []) for clip in _rows(track))
    told: dict[str, Any] = {
        "project": directory,
        "revision": revision,
        "view": "overview",
        "counts": {
            "timelines": len(every),
            "tracks": dict(tracks),
            "clips": clips,
            "cues": cues,
            "media": len(media),
            "bins": len(bins),
            "markers": marked,
        },
        "timelines": [timeline_row(one, tracks=True) for one in timelines[:TIMELINES_TOLD]],
    }
    if len(timelines) > TIMELINES_TOLD:
        told["timelines_more"] = len(timelines) - TIMELINES_TOLD
    told["media_pool"] = {
        "media": len(media),
        "in_no_bin": sum(1 for item in media if not item.get("bin")),
        "bins": _bin_rows(project, bins[:BINS_TOLD]),
        **({"bins_more": len(bins) - BINS_TOLD} if len(bins) > BINS_TOLD else {}),
    }
    groups: list[dict[str, Any]] = project.get("groups", [])
    if groups:
        told["groups"] = len(groups)
    told["more"] = _HOW
    return told


def sliced(rows: Sequence[_T], asked: Asked) -> tuple[list[_T], dict[str, Any]]:
    """The items of the page asked for, and what the page says of itself.

    ``total`` counts the items that the filters left; ``remaining`` those after this page, and
    ``next`` the ``offset`` of the page after it, ``None`` after the last. An offset beyond the
    last item gives a page of nothing.
    """
    limit = PAGE if asked.limit is None else asked.limit
    shown = list(rows[asked.offset : asked.offset + limit])
    end = asked.offset + len(shown)
    remaining = max(len(rows) - end, 0)
    return shown, {
        "total": len(rows),
        "offset": asked.offset,
        "limit": limit,
        "remaining": remaining,
        "next": {"offset": end} if remaining else None,
    }


def _holds(needle: str | None, *names: object) -> bool:
    """Whether one of the names holds the text looked for, whatever its case; all, with none."""
    if needle is None:
        return True
    return any(isinstance(name, str) and needle in name.casefold() for name in names)


def _needle(asked: Asked) -> str | None:
    return None if asked.search is None else asked.search.strip().casefold()


def _some(ids: Sequence[object]) -> str:
    """Ids for a refusal: the first of them, and how many more there are."""
    named = ", ".join(str(one) for one in ids[:_NAMED])
    return named + (f" and {len(ids) - _NAMED} more" if len(ids) > _NAMED else "")


def _media_of(clip: Mapping[str, Any]) -> str | None:
    """The id of the media that a clip shows, if it shows media."""
    source: Any = clip.get("source")
    if not isinstance(source, Mapping):
        return None
    named = cast("Mapping[str, Any]", source).get("media")
    return named if isinstance(named, str) else None


def clips_found(
    project: Mapping[str, Any], timeline: Mapping[str, Any], asked: Asked
) -> list[tuple[dict[str, Any], dict[str, Any]]]:
    """The clips and cues of a timeline that a call asks for, each with its track.

    In the order of the tracks of the timeline, and within a track as the project holds them:
    a clip is found once, whatever the page. ``track`` leaves one track; ``frames`` the clips
    that touch those frames; ``search`` those whose own name, whose media's name, or whose text
    (a cue's) holds it.

    Raises:
        InfoError: The timeline has no such track.
    """
    tracks: list[dict[str, Any]] = timeline["tracks"]
    if asked.track is not None:
        tracks = [track for track in tracks if track["id"] == asked.track]
        if not tracks:
            raise InfoError(
                f"there is no track {asked.track} on timeline {timeline['id']}; its tracks are "
                f"{_some([track['id'] for track in timeline['tracks']])}"
            )
    needle = _needle(asked)
    names: dict[str, object] = (
        {} if needle is None else {str(item["id"]): item.get("name") for item in project["media"]}
    )
    found: list[tuple[dict[str, Any], dict[str, Any]]] = []
    for track in tracks:
        for clip in _rows(track):
            if asked.frames is not None and not (
                clip["start"] < asked.frames[1] and clip["start"] + clip["length"] > asked.frames[0]
            ):
                continue
            if _holds(needle, clip.get("name"), clip.get("text"), names.get(_media_of(clip) or "")):
                found.append((track, clip))
    return found


def media_found(project: Mapping[str, Any], asked: Asked) -> list[dict[str, Any]]:
    """The media of a project that a call asks for, in the order of the project.

    ``bin`` leaves the media directly in that bin, ``root`` those in none; ``search`` those
    whose name or path holds it.

    Raises:
        InfoError: The project has no such bin.
    """
    media: list[dict[str, Any]] = project["media"]
    if asked.bin is not None and asked.bin != "root":
        ids = [one["id"] for one in project["bins"]]
        if asked.bin not in ids:
            raise InfoError(
                f"there is no bin {asked.bin}; bin is root, for media in no bin, or one of "
                f"{_some(ids)}"
                if ids
                else f"there is no bin {asked.bin}: the project has no bins; bin=root lists "
                "the media in no bin"
            )
    needle = _needle(asked)
    return [
        item
        for item in media
        if (asked.bin is None or (item.get("bin") or "root") == asked.bin)
        and _holds(needle, item.get("name"), item.get("path"))
    ]


def timelines_found(project: Mapping[str, Any], asked: Asked) -> list[dict[str, Any]]:
    """The timelines of a project whose name holds what is looked for, each in short."""
    needle = _needle(asked)
    timelines: list[dict[str, Any]] = project["timelines"]
    return [one for one in timelines if _holds(needle, one.get("name"))]


def bins_found(project: Mapping[str, Any], asked: Asked) -> list[dict[str, Any]]:
    """The bins of a project whose name holds what is looked for, with what is in each."""
    needle = _needle(asked)
    bins: list[dict[str, Any]] = project["bins"]
    return _bin_rows(project, [one for one in bins if _holds(needle, one.get("name"))])


def clip_told(
    timeline: Mapping[str, Any],
    clip: Mapping[str, Any],
    rate: edits.Rate,
    missing: Mapping[str, str],
) -> dict[str, Any]:
    """A clip of a timeline as ``video_info`` tells it, whole or on a page.

    As the project holds it, but its grade in short (:func:`columbina.video.grading.brief`) and
    only where it is graded, its stabilizer without the motion that was measured, its markers
    with the frame that shows each, and ``source_out``, where its media ends.
    """
    item = dict(clip)
    item.pop("grade", None)
    if clip.get("group") is None:
        item.pop("group", None)
    graded = grading.brief(clip.get("grade"), missing)
    if graded is not None:
        item["grade"] = graded
    if clip.get("stabilize") is not None:
        # The motion of each frame that its analysis measured is not told.
        item["stabilize"] = stabilize.brief(clip["stabilize"])
    if clip.get("markers"):
        # Each at a place of the source, with the frame that shows it.
        item["markers"] = markers.told_markers(timeline, clip)
    position = placed(clip)
    if position is not None:
        item["source_out"] = {
            "ticks": position.begins.ticks + source_span(position, rate),
            "scale": position.begins.scale,
        }
    return item

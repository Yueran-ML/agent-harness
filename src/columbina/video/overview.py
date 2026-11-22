"""What ``video_info`` tells of a project that is too large to be told whole.

A project of tens of thousands of clips, told whole, is far beyond what a model reads: of such
a one ``video_info`` gives an overview, whose size does not grow with the clips and the media of
the project, and its timelines, clips, media and bins a page at a time, with filters. A small
project (:func:`small`) is still told whole, as it was.

The overview, the timelines and the bins are told from the engine's ``project.summary``, which
does not grow with the clips and the media either; the clips and the media of a page are the
engine's (``timeline.clips``, ``media.list``), so that a large project is never read whole. What
the engine does not do as ``video_info`` tells it is done here: the counts of the tracks by kind
are in the order of the tracks, the ids that a refusal could have meant are named from the
summary, and a page holds :data:`PAGE` items unless the call says otherwise.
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
    "angles_of",
    "bin_checked",
    "bins_found",
    "checked",
    "clip_told",
    "limit_of",
    "overview",
    "paged",
    "sliced",
    "small",
    "timeline_row",
    "timelines_found",
    "track_checked",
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


def _held(track: Mapping[str, Any]) -> int:
    """How many clips a track of the summary holds, or cues if it is of subtitles."""
    return int(track.get("cues" if track["kind"] == "subtitle" else "clips", 0))


def small(summary: Mapping[str, Any], timelines: Sequence[Mapping[str, Any]]) -> bool:
    """Whether a project is told whole: few clips on the timelines asked for, and few media.

    ``timelines`` are those of ``summary`` (``project.summary``) that are asked for.
    """
    rows = sum(_held(track) for timeline in timelines for track in timeline["tracks"])
    counts: Mapping[str, Any] = summary["counts"]
    return rows <= SMALL_CLIPS and int(counts["media"]) <= SMALL_MEDIA


def _track_row(track: Mapping[str, Any]) -> dict[str, Any]:
    """A track in short: how many clips or cues it has, and the frames that they lie within."""
    counted = "cues" if track["kind"] == "subtitle" else "clips"
    row: dict[str, Any] = {
        "id": track["id"],
        "kind": track["kind"],
        "name": track.get("name", ""),
        counted: _held(track),
    }
    if track.get("from") is not None:
        row["from"] = track["from"]
        row["to"] = track["to"]
    if track.get("enabled") is False:
        row["enabled"] = False
    if track.get("locked"):
        row["locked"] = True
    return row


def angles_of(timeline: Mapping[str, Any]) -> list[dict[str, Any]] | None:
    """The angles of a timeline that is a multicam container; ``None`` of one that is not.

    A timeline is a container where it says so (``multicam``, which this version of the engine
    does not write yet, so it is read as it may come): its own ``angles`` where the mark lists
    them, else each of its tracks of picture, as an angle of a multicam clip of DaVinci Resolve
    is a track of its timeline, named as the track is.
    """
    mark: Any = timeline.get("multicam")
    if isinstance(mark, Mapping):
        listed: Any = cast("Mapping[str, Any]", mark).get("angles")
        if isinstance(listed, list):
            return [
                dict(cast("Mapping[str, Any]", one))
                for one in cast("list[Any]", listed)
                if isinstance(one, Mapping)
            ]
    elif not mark:
        return None
    tracks = cast("list[Mapping[str, Any]]", timeline.get("tracks") or [])
    return [
        {"track": one["id"], "name": one.get("name", "")}
        for one in tracks
        if one.get("kind") == "video"
    ]


def timeline_row(timeline: Mapping[str, Any], *, tracks: bool) -> dict[str, Any]:
    """A timeline of the summary in short, with its tracks one by one where ``tracks`` says so.

    ``frames`` is how long it lasts and ``duration`` that as a timecode from nothing;
    ``starts_at`` is the timecode that it starts at, where it says one, as the whole listing
    writes it. ``tracks_by_kind`` counts its tracks in their order; of more than
    :data:`TRACKS_TOLD` tracks the first are told, and ``tracks_more`` how many are not. A
    multicam container has its ``angles`` (:func:`angles_of`).
    """
    rate = edits.Rate.model_validate(timeline["rate"])
    listed: list[dict[str, Any]] = timeline["tracks"]
    frames = int(timeline["frames"])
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
    row["clips"] = sum(_held(track) for track in listed if track["kind"] != "subtitle")
    cues = sum(_held(track) for track in listed if track["kind"] == "subtitle")
    if cues:
        row["cues"] = cues
    row["markers"] = int(timeline.get("markers") or 0)
    row["tracks_by_kind"] = dict(Counter(str(track["kind"]) for track in listed))
    angles = angles_of(timeline)
    if angles is not None:
        row["angles"] = angles
    if tracks:
        row["tracks"] = [_track_row(track) for track in listed[:TRACKS_TOLD]]
        if len(listed) > TRACKS_TOLD:
            row["tracks_more"] = len(listed) - TRACKS_TOLD
    return row


def _bin_rows(bins: Sequence[Mapping[str, Any]]) -> list[dict[str, Any]]:
    """Bins of the summary as the project writes them, with what is directly in each.

    ``media`` and ``bins`` are how many media and bins are directly in it.
    """
    return [
        {
            "id": one["id"],
            "name": one["name"],
            "parent": one.get("parent"),
            "media": one["media"],
            "bins": one["bins"],
        }
        for one in bins
    ]


def overview(
    directory: str, summary: Mapping[str, Any], timelines: Sequence[Mapping[str, Any]]
) -> dict[str, Any]:
    """A project in short, whose size does not grow with its clips or its media.

    ``counts`` are of the whole project (``summary``, as ``project.summary`` answers it). Of
    ``timelines``, those of the summary asked for, the first :data:`TIMELINES_TOLD` are told
    with their tracks (:func:`timeline_row`); of the media pool, how many media it holds, how
    many in no bin, and the first :data:`BINS_TOLD` bins with what is directly in each. ``more``
    says how the rest is asked for.
    """
    every: list[dict[str, Any]] = summary["timelines"]
    bins: list[dict[str, Any]] = summary["bins"]
    counts: Mapping[str, Any] = summary["counts"]
    # In the order that the kinds first come in, as the project holds its tracks; the engine
    # counts them in the order of their names.
    tracks = Counter(str(track["kind"]) for timeline in every for track in timeline["tracks"])
    told: dict[str, Any] = {
        "project": directory,
        "revision": summary["revision"],
        "view": "overview",
        "counts": {
            "timelines": len(every),
            "tracks": dict(tracks),
            "clips": counts["clips"],
            "cues": counts["cues"],
            "media": counts["media"],
            "bins": len(bins),
            "markers": counts["markers"],
        },
        "timelines": [timeline_row(one, tracks=True) for one in timelines[:TIMELINES_TOLD]],
    }
    if len(timelines) > TIMELINES_TOLD:
        told["timelines_more"] = len(timelines) - TIMELINES_TOLD
    told["media_pool"] = {
        "media": counts["media"],
        "in_no_bin": summary["media_outside_bins"],
        "bins": _bin_rows(bins[:BINS_TOLD]),
        **({"bins_more": len(bins) - BINS_TOLD} if len(bins) > BINS_TOLD else {}),
    }
    groups = int(counts.get("groups") or 0)
    if groups:
        told["groups"] = groups
    told["more"] = _HOW
    return told


def limit_of(asked: Asked) -> int:
    """How many items the page asked for holds at most."""
    return PAGE if asked.limit is None else asked.limit


def paged(total: int, shown: int, asked: Asked) -> dict[str, Any]:
    """What a page of ``shown`` items, of ``total`` that the filters left, says of itself.

    ``remaining`` counts the items after this page, and ``next`` is the ``offset`` of the page
    after it, ``None`` after the last. An offset beyond the last item gives a page of nothing.
    """
    end = asked.offset + shown
    remaining = max(total - end, 0)
    return {
        "total": total,
        "offset": asked.offset,
        "limit": limit_of(asked),
        "remaining": remaining,
        "next": {"offset": end} if remaining else None,
    }


def sliced(rows: Sequence[_T], asked: Asked) -> tuple[list[_T], dict[str, Any]]:
    """The items of the page asked for, of every item, and what the page says of itself.

    What it says is as :func:`paged` says it.
    """
    shown = list(rows[asked.offset : asked.offset + limit_of(asked)])
    return shown, paged(len(rows), len(shown), asked)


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


def track_checked(timeline: Mapping[str, Any], asked: Asked) -> None:
    """Refuse a page of the clips of a track that the timeline of the summary does not have.

    The engine refuses one too, but names none of the tracks that could have been meant.

    Raises:
        InfoError: The timeline has no such track, with the tracks that it has.
    """
    if asked.track is None:
        return
    ids = [track["id"] for track in timeline["tracks"]]
    if asked.track not in ids:
        raise InfoError(
            f"there is no track {asked.track} on timeline {timeline['id']}; its tracks are "
            f"{_some(ids)}"
        )


def bin_checked(summary: Mapping[str, Any], asked: Asked) -> None:
    """Refuse a page of the media of a bin that the summary does not have.

    Raises:
        InfoError: The project has no such bin, with the bins that it has.
    """
    if asked.bin is None or asked.bin == "root":
        return
    ids = [one["id"] for one in summary["bins"]]
    if asked.bin not in ids:
        raise InfoError(
            f"there is no bin {asked.bin}; bin is root, for media in no bin, or one of {_some(ids)}"
            if ids
            else f"there is no bin {asked.bin}: the project has no bins; bin=root lists "
            "the media in no bin"
        )


def timelines_found(summary: Mapping[str, Any], asked: Asked) -> list[dict[str, Any]]:
    """The timelines of the summary whose name holds what is looked for."""
    needle = _needle(asked)
    timelines: list[dict[str, Any]] = summary["timelines"]
    return [one for one in timelines if _holds(needle, one.get("name"))]


def bins_found(summary: Mapping[str, Any], asked: Asked) -> list[dict[str, Any]]:
    """The bins of the summary whose name holds what is looked for, with what is in each."""
    needle = _needle(asked)
    bins: list[dict[str, Any]] = summary["bins"]
    return _bin_rows([one for one in bins if _holds(needle, one.get("name"))])


def _cut_from(
    clip: Mapping[str, Any], timelines: Mapping[str, Mapping[str, Any]]
) -> dict[str, Any] | None:
    """Of a clip cut from another timeline, the name of that timeline and of the angle.

    The angle is the track that it is cut from, by its name; a clip of any other source has
    ``None``.
    """
    source: Any = clip.get("source")
    if not isinstance(source, Mapping):
        return None
    of = cast("Mapping[str, Any]", source)
    if of.get("kind") != "nested":
        return None
    container = timelines.get(str(of.get("timeline")))
    if container is None:
        return None
    told: dict[str, Any] = {"name": container.get("name", "")}
    tracks = cast("list[Mapping[str, Any]]", container.get("tracks") or [])
    track = next((one for one in tracks if one.get("id") == of.get("track")), None)
    if track is not None:
        told["angle"] = track.get("name", "")
    return told


def clip_told(
    timeline: Mapping[str, Any],
    clip: Mapping[str, Any],
    rate: edits.Rate,
    missing: Mapping[str, str],
    *,
    timelines: Mapping[str, Mapping[str, Any]],
) -> dict[str, Any]:
    """A clip of a timeline as ``video_info`` tells it, whole or on a page.

    As the project holds it, but its grade in short (:func:`columbina.video.grading.brief`) and
    only where it is graded, its stabilizer without the motion that was measured, its markers
    with the frame that shows each, and ``source_out``, where its media ends. A clip cut from a
    track of another timeline (the base of multicam) has ``cut_from``: the ``name`` of that
    timeline and the ``angle``, the name of that track, found in ``timelines`` by their ids.
    ``timeline`` is the clip's own, of the project or of the summary: its rate and the timecode
    that it starts at are read.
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
    cut = _cut_from(clip, timelines)
    if cut is not None:
        item["cut_from"] = cut
    return item

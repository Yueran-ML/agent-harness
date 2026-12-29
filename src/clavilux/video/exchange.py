"""A timeline exchanged with other editors: what ``video_exchange`` asks of the engine.

The engine writes a timeline as the files that DaVinci Resolve, Final Cut Pro and Premiere
read, and reads one from them (``engine/PROTOCOL.md``, "Exchanging a timeline with other
editors"). Here are the two things that the tool adds to that:

- **What the file is.** The format of an export is the one that is named, or what the ending
  of the file says (:func:`written_as`); that of an import is left to the engine, but for an
  ``.xml``, which is taken as FCPXML (:func:`read_as`).
- **What was not carried, in short.** No file carries everything that a timeline has: the
  engine answers a note for each thing that it left out, its ``kind``, its ``place`` and its
  ``reason``. A long timeline has hundreds, so the receipt counts them by kind and keeps the
  first few of each (:func:`told`): enough for the model to tell the user what was lost.

An import reads the files that the timeline is cut from as media. They are asked for first
(the engine's ``dry`` import, which reads the file alone), so that each is one that the session
may read before the engine reads any; and the media that the import then added is checked
again, and the import undone, where the file changed between the two.
"""

import asyncio
import contextlib
from collections.abc import Callable, Mapping
from pathlib import Path
from typing import Any, Literal, cast

from clavilux.video.engine import Engine, EngineError, ExchangeFormat, ExchangeSource

__all__ = [
    "FIRST",
    "ExchangeError",
    "Format",
    "ending_of",
    "exported",
    "imported",
    "place_text",
    "read_as",
    "told",
    "written_as",
]

Format = Literal["otio", "otioz", "edl", "fcpxml", "marker_edl", "marker_csv", "cdl", "ccc"]
"""What ``video_exchange`` names a file as: the formats of an export, and ``otioz``, which is
only read."""

FIRST = 3
"""How many notes of each kind a receipt keeps, beside how many there are."""

_WRITTEN: dict[str, str] = {
    "otio": "otio",
    "fcpxml": "fcpxml",
    "edl": "edl",
    "marker_edl": "edl",
    "marker_csv": "csv",
    "cdl": "cdl",
    "ccc": "ccc",
}
"""The ending of the file of each format that a timeline is written as."""

_BY_ENDING: dict[str, ExchangeFormat] = {
    "otio": "otio",
    "fcpxml": "fcpxml",
    "edl": "edl",
    "csv": "marker_csv",
    "cdl": "cdl",
    "ccc": "ccc",
}
"""The format that the ending of a file says of an export: an ``.edl`` is that of a track."""

_READ: tuple[ExchangeSource, ...] = ("otio", "otioz", "edl", "fcpxml")
_MARKERS = ("marker_edl", "marker_csv")


class ExchangeError(Exception):
    """What is wrong with what ``video_exchange`` was asked, said so that it can be put right."""


def ending_of(format: str) -> str:
    """The ending of the file that an export of ``format`` writes: ``edl``, ``csv``."""
    return _WRITTEN[format]


def written_as(format: str | None, path: Path | None) -> ExchangeFormat:
    """The format that an export writes: the one named, else what the ending of ``path`` says.

    OpenTimelineIO, where neither says: the one file that carries the whole timeline.

    Raises:
        ExchangeError: The format is one that is only read, or the ending says none.
    """
    if format is not None:
        if format not in _WRITTEN:
            raise ExchangeError(
                f"{format} is read and not written; an export is one of {', '.join(_WRITTEN)}"
            )
        return cast("ExchangeFormat", format)
    if path is None:
        return "otio"
    found = _BY_ENDING.get(path.suffix[1:].lower())
    if found is None:
        raise ExchangeError(
            f"the name of {path.name} does not say what to write; name a format: "
            f"{', '.join(_WRITTEN)}"
        )
    return found


def read_as(format: str | None, path: Path) -> ExchangeSource | None:
    """The format that an import names to the engine, or none where the engine reads it itself.

    The engine knows an ``.otio``, an ``.otioz``, an ``.edl``, an ``.fcpxml`` and an
    ``.fcpxmld`` by their names. An ``.xml`` is said to be FCPXML, as Final Cut Pro once named
    its files; the XML of Premiere and of Final Cut Pro 7 is another format, which the engine
    then refuses as no timeline.

    Raises:
        ExchangeError: The format is one that is only written.
    """
    if format is not None:
        if format not in _READ:
            raise ExchangeError(
                f"{format} is written and not read; an import is one of {', '.join(_READ)}"
            )
        return format
    return "fcpxml" if path.suffix.lower() == ".xml" else None


def place_text(place: object) -> str:
    """Where a note is, in a word: ``timeline``, ``V1``, ``V1/c3``, ``media m1``."""
    if not isinstance(place, Mapping):
        return "timeline"
    where = cast("Mapping[str, Any]", place)
    if "media" in where:
        return f"media {where['media']}"
    if "track" in where:
        return f"{where['track']}/{where['item']}" if "item" in where else str(where["track"])
    return "timeline"


def told(notes: object, first: int = FIRST) -> dict[str, Any]:
    """Notes in short: how many there are, and of each kind how many and the first few.

    ``{"count": 12, "kinds": {"transition": {"count": 2, "first": [{"at": "V1/x1", "why":
    "..."}]}}}``, the kinds in the order that each was first told in. ``at`` is where the thing
    is (:func:`place_text`) and ``why`` the reason of the engine, as it says it.
    """
    kinds: dict[str, dict[str, Any]] = {}
    count = 0
    for note in cast("list[object]", notes) if isinstance(notes, list) else []:
        if not isinstance(note, Mapping):
            continue
        said = cast("Mapping[str, Any]", note)
        count += 1
        of = kinds.setdefault(str(said.get("kind", "unknown")), {"count": 0, "first": []})
        of["count"] += 1
        if len(of["first"]) < first:
            of["first"].append(
                {"at": place_text(said.get("place")), "why": str(said.get("reason"))}
            )
    return {"count": count, "kinds": kinds}


def _listed(items: object) -> list[Mapping[str, Any]]:
    """The objects of a list of an answer: nothing, where it is no list."""
    if not isinstance(items, list):
        return []
    return [
        cast("Mapping[str, Any]", item)
        for item in cast("list[object]", items)
        if isinstance(item, Mapping)
    ]


def _counted(
    items: object, of: Callable[[Mapping[str, Any]], dict[str, Any]], first: int = FIRST
) -> dict[str, Any]:
    """How many things a list of an answer has, and the first few, each as ``of`` tells it."""
    listed = _listed(items)
    items_told = [of(item) for item in listed]
    result: dict[str, Any] = {"count": len(listed), "first": items_told[:first]}
    if len(items_told) > first:
        result["all"] = items_told
    return result


async def exported(
    engine: Engine,
    timeline: Mapping[str, Any],
    path: Path,
    format: ExchangeFormat,
    *,
    track: str | None = None,
    cdl: str | None = None,
    luts: Path | None = None,
    replace: bool = False,
    replace_luts: bool = False,
) -> dict[str, Any]:
    """Write ``timeline`` to ``path`` as ``format``, and tell what the file does not carry.

    ``replace`` writes over the file alone, and ``replace_luts`` over the cubes in ``luts``.
    The folders of the file and of the LUTs are made where they are not there. The receipt is
    ``{"path", "format", "timeline", "not_carried", "project_only"?, "luts"?}``:
    ``not_carried`` is what the file lacks of the timeline and ``project_only`` what no format
    exchanges (:func:`told`); ``luts`` counts the cubes that were written and names the first.

    Raises:
        ExchangeError: ``cdl`` is not one of an export, or the format is no EDL.
        EngineError: The engine refused the export.
    """
    if cdl is not None and (format != "edl" or cdl not in ("comments", "reference")):
        raise ExchangeError(
            'cdl says how the CDL of each clip goes into an EDL: "comments" or "reference", '
            'with format "edl" (the CDLs alone are the formats cdl and ccc; "apply" is of an '
            "import)"
        )
    await asyncio.to_thread(path.parent.mkdir, parents=True, exist_ok=True)
    if luts is not None:
        await asyncio.to_thread(luts.mkdir, parents=True, exist_ok=True)
    said = await engine.export_timeline(
        str(timeline["id"]),
        format,
        path=path,
        track=track,
        cdl=cdl,
        luts=luts,
        replace=replace,
        replace_luts=replace_luts,
    )
    result: dict[str, Any] = {
        "path": str(said.get("path", path)),
        "format": format,
        "timeline": timeline["id"],
        "not_carried": told(said.get("notes")),
    }
    if format not in _MARKERS:
        result["project_only"] = told(said.get("beyond"))
    if luts is not None:
        cubes = _counted(said.get("luts"), lambda cube: {"file": Path(str(cube["path"])).name})
        result["luts"] = {
            "folder": str(luts),
            "count": cubes["count"],
            "first": [cube["file"] for cube in cubes["first"]],
        }
    return result


async def imported(
    engine: Engine,
    path: Path,
    check: Callable[[str], object],
    *,
    format: str | None = None,
    name: str | None = None,
    rate: Mapping[str, int] | None = None,
    start: int | None = None,
    cdl: str | None = None,
) -> dict[str, Any]:
    """Add the timeline of the file at ``path`` to the project, and tell what was not carried.

    ``check`` is asked of every file that the import reads as media, by its whole path, before
    the engine reads any, and raises where the session may not read it: nothing is imported
    then. The receipt is ``{"revision", "timeline", "name", "not_carried", "offline",
    "left_out", "cdls"?}``: ``timeline`` is the id of the timeline that was added,
    ``not_carried`` what the file and the import left out (:func:`told`), ``offline`` the media
    whose files are not there and ``left_out`` the clips that were not put, each counted with
    the first few; ``cdls`` says how many CDLs the file says of its clips, and whether they
    were put as nodes.

    Raises:
        ExchangeError: ``cdl`` is not one of an import, or the format is one that is only
            written.
        EngineError: The engine refused the import.
    """
    if cdl is not None and cdl != "apply":
        raise ExchangeError(
            'cdl of an import is "apply": the CDL that an EDL says of each clip is put as the '
            'first node of its grade ("comments" and "reference" are of an export)'
        )
    source = read_as(format, path)
    would = await engine.import_timeline(
        path, format=source, name=name, rate=rate, start=start, dry=True
    )
    media: object = would.get("media")
    for file in cast("list[object]", media) if isinstance(media, list) else []:
        # One that is not a whole path is not read by the engine either: it is offline.
        if (
            isinstance(file, str)
            and Path(file).is_absolute()
            and not file.startswith(("//", "\\\\"))
        ):
            try:
                await asyncio.to_thread(Path(file).stat)
            except FileNotFoundError:
                continue
            check(file)
        elif isinstance(file, str) and Path(file).is_absolute():
            check(file)
    said = await engine.import_timeline(
        path, format=source, name=name, rate=rate, start=start, cdl=cdl == "apply"
    )
    try:
        for op in _listed(said.get("done")):
            added: object = op.get("media")
            if op.get("op") == "add_media" and isinstance(added, Mapping):
                check(str(cast("Mapping[str, Any]", added).get("path")))
    except Exception:
        # The file named other media than when it was asked about: what came in is taken back.
        with contextlib.suppress(EngineError):
            if type(said.get("revision")) is int:
                await engine.undo(revision=said["revision"])
        raise
    beside: object = said.get("beside")
    aside: Mapping[str, Any] = (
        cast("Mapping[str, Any]", beside) if isinstance(beside, Mapping) else {}
    )
    result: dict[str, Any] = {
        "revision": said.get("revision"),
        "timeline": said.get("timeline"),
        "name": would.get("name"),
        "not_carried": told(said.get("notes")),
        "offline": _counted(
            aside.get("offline"),
            lambda one: {"name": one.get("name"), "file": one.get("path") or one.get("reel")},
        ),
        "left_out": _counted(
            aside.get("left_out"),
            lambda one: {"track": one.get("track"), "at": one.get("at"), "name": one.get("name")},
        ),
    }
    if cdl == "apply" and source in (None, "edl"):
        result["cdl_note"] = (
            "Only inline CDL comments can be applied. External *ASC_CC_XML references "
            "are not loaded. See cdls for the number applied."
        )
    cdls = _listed(said.get("cdls"))
    if cdls:
        result["cdls"] = {"count": len(cdls), "applied": all(one.get("applied") for one in cdls)}
    return result

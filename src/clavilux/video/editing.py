"""Agent editing through the engine, sharing the desktop's timelines and undo history.

Analysis and editable stories are derived files. Timeline edits are submitted once, as one
engine transaction. All films are rendered by the engine.
"""

import asyncio
import contextlib
import json
import re
import unicodedata
from collections.abc import Callable, Iterable, Mapping, Sequence
from dataclasses import asdict
from pathlib import Path
from typing import Any, Literal, cast

from clavilux.video import (
    edits,
    grading,
    markers,
    media,
    overview,
    story,
    textcut,
    titles,
    words,
)
from clavilux.video.edits import CueItem
from clavilux.video.engine import Applied, Engine, EngineError, Progress, RenderAudio
from clavilux.video.project import ProjectError, identity_of, written
from clavilux.video.transcribe import Transcriber, TranscriptionError, transcript_of
from clavilux.video.transcript import Transcript

__all__ = [
    "Editor",
    "Subtitles",
    "chosen_subtitles",
    "files_read",
    "receipt",
    "safe_name",
    "sidecars",
]

Subtitles = Literal["visible", "all"] | Sequence[str]
"""The subtitle tracks that an export writes as SRT: ``visible``, the one that the timeline
shows, if any; ``all``, every subtitle track, shown or hidden; or the ids of tracks."""


def receipt(value: object) -> str:
    """A compact, structured receipt whose ids can be used by the next tool."""
    return json.dumps(value, ensure_ascii=False, indent=2)


def safe_name(name: str) -> str:
    """A display name used as one filename, without interpreting it as a path."""
    name = re.sub(r'[<>:"/\\|?*\x00-\x1f]', "_", name).strip(" .")[:80]
    if name.split(".")[0].upper() in {
        "CON",
        "PRN",
        "AUX",
        "NUL",
        *(f"COM{i}" for i in range(1, 10)),
        *(f"LPT{i}" for i in range(1, 10)),
    }:
        name = "_" + name
    return name or "Timeline"


def chosen_subtitles(timeline: Mapping[str, Any], chosen: Subtitles) -> list[str]:
    """The ids of the subtitle tracks of a timeline that ``chosen`` names, for ``render.start``.

    A timeline shows at most one subtitle track, as DaVinci Resolve does; an export writes the
    SRT of any of them, shown or hidden. Ids are given as they are, for the engine to check.
    """
    subtitles = [one for one in timeline.get("tracks", []) if one.get("kind") == "subtitle"]
    if chosen == "visible":
        return [str(one["id"]) for one in subtitles if one.get("enabled", True)]
    if chosen == "all":
        return [str(one["id"]) for one in subtitles]
    if isinstance(chosen, str):
        return [chosen]
    return list(chosen)


def sidecars(timeline: Mapping[str, Any], path: Path, chosen: Sequence[str]) -> list[Path]:
    """The SRT files that an export of the subtitle tracks ``chosen`` writes beside ``path``.

    As the engine names them, in the order of the tracks of the timeline: one track is
    ``<stem>.srt``; more are ``<stem>.<language or name>.srt``, the name made safe and numbered
    where two are alike.
    """
    tracks = [
        one
        for one in timeline.get("tracks", [])
        if one.get("kind") == "subtitle" and one.get("id") in chosen
    ]
    if len(tracks) == 1:
        return [path.with_suffix(".srt")]
    taken: set[str] = set()
    found: list[Path] = []
    for track in tracks:
        label = _label(str(track.get("language") or track.get("name") or ""))
        name, suffix = label, 2
        while name.lower() in taken:
            name, suffix = f"{label}-{suffix}", suffix + 1
        taken.add(name.lower())
        found.append(path.with_name(f"{path.stem}.{name}.srt"))
    return found


def _label(text: str) -> str:
    """A language or a name made safe for a file, as ``safe_name`` of the engine's ``srt.rs``."""
    name = "".join(
        "_" if unicodedata.category(one) == "Cc" or one in '<>:"/\\|?*' else one
        for one in text[:80]
    ).strip(". ")
    return name or "subtitles"


def files_read(
    project: Mapping[str, Any], clips: Iterable[Mapping[str, Any]], *, pictures: bool = True
) -> list[str]:
    """The files of the media that clips show or play, which the engine reads for them.

    Those of their own media and, of a clip that is cut from a track of another timeline
    (``nested``, a clip of a multicam clip), those of the clips of that track alone: the
    engine reads none of the other angles for it. With ``pictures``, the file of media comes
    with the one that Super Scale made of it, where the project names one: an export reads its
    picture from that, and what only listens never reads it.
    """
    timelines: dict[str, Any] = {one["id"]: one for one in project.get("timelines", [])}
    used: set[str] = set()
    followed: set[tuple[str, str]] = set()
    ahead = list(clips)
    while ahead:
        source = ahead.pop()["source"]
        if source.get("kind") == "media":
            used.add(source["media"])
        elif source.get("kind") == "nested":
            inside = (source["timeline"], source["track"])
            if inside in followed:
                continue
            followed.add(inside)
            for track in timelines.get(inside[0], {}).get("tracks", []):
                if track["id"] == inside[1]:
                    ahead.extend(track.get("clips", []))
    files: list[str] = []
    for item in project.get("media", []):
        if item["id"] in used:
            files.append(str(item["path"]))
            scaled = cast("Mapping[str, Any]", item.get("ai") or {}).get("scaled")
            if pictures and scaled is not None:
                files.append(str(scaled["path"]))
    return files


def _missing(message: str) -> EngineError:
    return EngineError(message, code=-32602, data={"reason": "missing"})


def _timeline(project: Mapping[str, Any], id: str | None) -> dict[str, Any]:
    timelines: list[dict[str, Any]] = project["timelines"]
    if id is not None:
        for timeline in timelines:
            if timeline["id"] == id:
                return timeline
        raise _missing(f"there is no timeline {id}; video_info lists the timelines")
    if len(timelines) == 1:
        return timelines[0]
    if not timelines:
        raise _missing("there is no timeline; create one with video_edit and add_timeline")
    raise EngineError(
        "name a timeline: this project has more than one", code=-32602, data={"reason": "ambiguous"}
    )


def _media(project: Mapping[str, Any], id: str) -> dict[str, Any]:
    for item in project["media"]:
        if item["id"] == id:
            return item
    raise _missing(f"there is no media {id}; video_info lists the media")


_TIMELINE_OPERATIONS = frozenset(
    {
        "set_clip", "set_track", "move_track", "insert_clip", "remove_clip", "add_track",
        "remove_track",
        # The operations of sound (schema 4).
        "set_track_audio", "add_bus", "remove_bus", "set_bus", "add_vca", "remove_vca",
        "set_vca", "add_track_group", "remove_track_group", "set_track_group", "add_insert",
        "set_insert", "move_insert", "set_timeline_audio",
        # The operations of automation (T14).
        "set_lane", "splice_lane",
        # The keys of a clip's settings (phase 4).
        "set_clip_keys", "splice_clip_keys",
        # The speed points of a clip (phase 4).
        "set_retime",
        # The composition of a clip (phase 4).
        "set_fusion", "add_fusion_node", "remove_fusion_node", "connect_fusion",
        "disconnect_fusion", "set_fusion_node", "set_fusion_keys", "splice_fusion_keys",
        # The stabilizer of a clip (phase 4).
        "set_stabilize", "set_stabilize_settings",
        # The markers of a timeline or of a clip (phase 5).
        "add_marker", "remove_marker", "set_marker", "set_markers",
        # The marks of a clip for the render cache (phase 6).
        "set_clip_cache",
        # What a clip and a track set of the AI features of video (the video AI round).
        "set_clip_ai", "set_track_ai",
    }
)  # fmt: skip
"""The basic operations whose ``timeline`` the tool's fills where it is left out."""

_GRADE_EDITS = frozenset(
    {
        "add_serial", "add_serial_before", "append_node", "add_parallel", "add_layer",
        "add_outside", "extract_node", "reset_node", "copy_grade", "append_node_graph",
        "paste_value", "paste_node", "set_photo_basic",
    }
)  # fmt: skip
"""The edits of grades that name their grades by targets (``grade``, ``from``, ``to``) and take
no ``timeline``; the engine refuses one given them. ``collapse_group_grades`` names clips, and
takes the timeline of its clips; ``set_photo_basic`` names a photo, and takes none."""

_TIMELINE_LEVELS = frozenset({"clip", "timeline"})
"""The levels of a target of a grade that name a timeline."""


def _with_timeline(target: object, timeline: str) -> object:
    """A target of a grade, or a list of them, with the timeline it leaves out filled."""
    if isinstance(target, list):
        return [_with_timeline(one, timeline) for one in cast("list[object]", target)]
    if isinstance(target, Mapping):
        given = dict(cast("Mapping[str, Any]", target))
        if given.get("level") in _TIMELINE_LEVELS:
            given.setdefault("timeline", timeline)
        return given
    return target


def _timeline_left_out(item: Mapping[str, Any]) -> bool:
    """Whether an item leaves out a timeline that the tool's is to fill."""
    if item.get("edit") in _GRADE_EDITS:
        targets = [item.get(field) for field in ("grade", "from", "to")]
        flat = [
            one
            for target in targets
            for one in (cast("list[object]", target) if isinstance(target, list) else [target])
        ]
        return any(
            isinstance(one, Mapping)
            and cast("Mapping[str, Any]", one).get("level") in _TIMELINE_LEVELS
            and "timeline" not in one
            for one in flat
        )
    return ("edit" in item or item.get("op") in _TIMELINE_OPERATIONS) and "timeline" not in item


def _filled(batch: Sequence[dict[str, Any]], target: str) -> None:
    """Give the items of a batch that leave their timeline out the timeline ``target``."""
    for one in batch:
        if one.get("edit") in _GRADE_EDITS:
            for field in ("grade", "from", "to"):
                if field in one:
                    one[field] = _with_timeline(one[field], target)
        elif "edit" in one or one.get("op") in _TIMELINE_OPERATIONS:
            one.setdefault("timeline", target)


_CLIP_WRITES = frozenset(
    {
        "set_clip",
        "remove_clip",
        "insert_clip",
        "set_clip_keys",
        "splice_clip_keys",
        "set_retime",
        "set_clip_ai",
        "set_clip_cache",
        "set_stabilize",
        "set_stabilize_settings",
        "set_fusion",
        "add_fusion_node",
        "remove_fusion_node",
        "connect_fusion",
        "disconnect_fusion",
        "set_fusion_node",
        "set_fusion_keys",
        "splice_fusion_keys",
        "set_clip_raw",
    }
)


def _check_clip_locks(project: Mapping[str, Any], ops: Sequence[Mapping[str, Any]]) -> None:
    """Check basic writes at the revision being applied, including earlier lock changes."""
    locked: dict[tuple[str, str], bool] = {}
    tracks: dict[tuple[str, str], str] = {}
    for timeline in project.get("timelines", []):
        on = str(timeline.get("id"))
        for track in timeline.get("tracks", []):
            track_id = str(track.get("id"))
            locked[on, track_id] = bool(track.get("locked"))
            for clip in track.get("clips", []):
                tracks[on, str(clip.get("id"))] = track_id
    for index, op in enumerate(ops):
        kind = op.get("op")
        on = str(op.get("timeline"))
        if kind == "set_track" and type(op.get("locked")) is bool:
            locked[on, str(op.get("id"))] = bool(op["locked"])
        if kind not in _CLIP_WRITES:
            continue
        target = str(op.get("clip", op.get("id")))
        track_id = tracks.get((on, target), "")
        for affected in {track_id, str(op.get("track", ""))}:
            if affected and locked.get((on, affected)):
                raise EngineError(
                    f"Track {affected} is locked. Unlock it before changing clips.",
                    code=-32602,
                    data={"reason": "locked", "index": index, "track": affected},
                )


def _started(batch: Sequence[dict[str, Any]]) -> None:
    """Start each timeline that a batch adds at ``01:00:00:00``, unless it says where it starts.

    A new timeline starts there, as one of DaVinci Resolve does; the engine starts a timeline
    where it is told to, and at ``00:00:00:00`` where it is told nothing, as a timeline that was
    made before does. One whose rate is not a rate is left as it is, for the engine to refuse.
    """
    for one in batch:
        timeline = one.get("timeline")
        if one.get("op") != "add_timeline" or not isinstance(timeline, Mapping):
            continue
        given = dict(cast("Mapping[str, Any]", timeline))
        if "start_timecode" in given:
            continue
        try:
            rate = edits.Rate.model_validate(given.get("rate"))
        except ValueError:
            continue
        given["start_timecode"] = edits.hour_timecode(rate).model_dump(mode="json")
        one["timeline"] = given


def _each(
    batch: Sequence[Mapping[str, Any]], work: Callable[[Mapping[str, Any]], dict[str, Any]]
) -> list[dict[str, Any]]:
    """Each item of a batch through ``work``; what is wrong with a title is told with its place.

    Raises:
        TitleError: What ``work`` raised, of the item at its place among several.
    """
    done: list[dict[str, Any]] = []
    for index, one in enumerate(batch):
        try:
            done.append(work(one))
        except titles.TitleError as error:
            if len(batch) == 1:
                raise
            raise titles.TitleError(f"edits[{index}]: {error}") from None
    return done


def _starts_at(item: Mapping[str, Any]) -> dict[str, str]:
    """The timecode of the first frame of media as text, where its file says one.

    It counts frames at the rate of the picture of the media, as the engine reads it
    (``facts.timecode`` of ``engine/PROTOCOL.md``); media without one is told nothing more,
    unless it is sound alone whose file says when its first sample was taken (:func:`_taken_at`).
    """
    facts: Any = item.get("facts") or {}
    code: Any = facts.get("timecode")
    video = cast("Mapping[str, Any]", facts.get("video") or {})
    rate: Any = video.get("rate")
    if not isinstance(code, Mapping) or not isinstance(rate, Mapping):
        return _taken_at(facts.get("time_reference"))
    try:
        text = markers.timecode_text(
            edits.Timecode.model_validate(code), edits.Rate.model_validate(rate)
        )
    except ValueError:
        return {}
    return {"starts_at": text}


def _taken_at(reference: Any) -> dict[str, str]:
    """When the first sample of media of sound alone was taken, as text, where its file says so.

    A Broadcast Wave file says how many samples after midnight that was, at the rate of its
    sound (``facts.time_reference`` of ``engine/PROTOCOL.md``): it is told as the time of the
    day to the millisecond, ``HH:MM:SS.mmm``, the rest of a millisecond left off.
    """
    if not isinstance(reference, Mapping):
        return {}
    said = cast("Mapping[str, Any]", reference)
    ticks: Any = said.get("ticks")
    scale: Any = said.get("scale")
    if not isinstance(ticks, int) or not isinstance(scale, int) or ticks < 0 or scale <= 0:
        return {}
    seconds, milliseconds = divmod(ticks * 1000 // scale, 1000)
    clock = f"{seconds // 3600:02}:{seconds // 60 % 60:02}:{seconds % 60:02}"
    return {"starts_at": f"{clock}.{milliseconds:03}"}


def _applied(change: Applied) -> dict[str, Any]:
    result = asdict(change)
    if not change.sidecars_kept:
        result.pop("sidecars_kept")
    if change.made_by is None:
        result.pop("made_by")
    return result


def _cues(
    timeline: Mapping[str, Any], transcripts: Mapping[str, Transcript], media_id: str | None = None
) -> list[CueItem]:
    """The subtitles of what the dialogue track says, of every media of it that is transcribed.

    Sentence chunks on their actual clips, including repeated, sped-up and reversed takes, in
    the order in which they are shown; each ends where the next begins, if it would end later,
    since the words that a transcriber times can overlap and the engine refuses overlapping
    subtitles.
    """
    track = story.dialogue_track(timeline)
    if media_id is not None:
        track = next(
            (
                str(one["id"])
                for kind in ("audio", "video")
                for one in timeline.get("tracks", [])
                if one.get("kind") == kind
                and any(c.get("source", {}).get("media") == media_id for c in one.get("clips", []))
            ),
            None,
        )
        if track is None:
            return []
    if track is None:
        raise ProjectError("the timeline has no dialogue track to make subtitles from")
    told = story.telling(timeline, track, transcripts)
    items: list[CueItem] = []
    for part in told.parts:
        transcript = transcripts[part.clip.media]
        chunk: list[story.Spoken] = []
        for word in [*part.words, None]:
            if word is not None:
                trying = [*chunk, word]
                text = story.line_of([(transcript.text(one.index), False) for one in trying])
                if not chunk or sum(2 if ord(c) > 0x2E80 else 1 for c in text) <= 42:
                    chunk = trying
                    continue
            if chunk:
                start = min(one.first for one in chunk)
                end = max(one.end for one in chunk)
                if end > start:
                    items.append(
                        CueItem(
                            start=start,
                            length=end - start,
                            text=story.line_of(
                                [(transcript.text(one.index), False) for one in chunk]
                            ),
                        )
                    )
            chunk = [word] if word is not None else []
    return edits.untangled(items)


class _ProjectLock(asyncio.Lock):
    async def __aenter__(self) -> None:
        try:
            await asyncio.wait_for(self.acquire(), timeout=8)
        except TimeoutError:
            raise ProjectError("Another call is active in this project. Try again later.") from None


class Editor:
    """One connection, with serialized multi-call analysis/story operations."""

    def __init__(self, engine: Engine, transcriber: Transcriber | None = None) -> None:
        self.engine = engine
        self.directory = engine.directory
        self.transcriber = transcriber
        self.lock = _ProjectLock()

    async def timeline(self, id: str | None = None) -> dict[str, Any]:
        """Resolve an explicit timeline, or the only timeline in the project."""
        _, project = await self.engine.project()
        return _timeline(project, id)

    async def render_snapshot(
        self, timeline: str | None
    ) -> tuple[int, dict[str, Any], dict[str, Any]]:
        """Resolve the timeline and all its media in one project snapshot."""
        revision, project = await self.engine.project()
        return revision, project, _timeline(project, timeline)

    async def imported(
        self, paths: Sequence[Path], bin: str | None = None, rate: edits.Rate | None = None
    ) -> str:
        """Import the whole batch into its bin as one history step."""
        gaps: list[Any] = []
        warnings: list[Any] = []
        revision, added = await self.engine.imported(
            paths, bin=bin, rate=rate.model_dump() if rate else None, gaps=gaps, warnings=warnings
        )
        files: list[dict[str, Any]] = [
            {"path": str(path), "id": id} for path, id in zip(paths, added, strict=False)
        ]
        with contextlib.suppress(EngineError, LookupError):
            _, project = await self.engine.project()
            for file in files:
                file["duration"] = _media(project, file["id"])["facts"]["duration"]
        return receipt(
            {
                "revision": revision,
                "added": added,
                "files": files,
                "gaps": gaps,
                "warnings": warnings,
            }
        )

    async def edited(
        self,
        operations: Sequence[Mapping[str, Any]],
        timeline: str | None = None,
        *,
        revision: int | None = None,
        session: int | None = None,
    ) -> str:
        """Only fill omitted timeline targets; the engine interprets every edit.

        A timeline that the batch adds without saying where it starts is started at
        ``01:00:00:00`` at its rate, as a new timeline is.

        An edit of a grade takes no timeline of its own: its grades are named by targets, and
        a target of a clip or a timeline that leaves its timeline out is given the tool's.

        Titles are the exception (:mod:`clavilux.video.titles`): the style of a title that an
        edit puts has the parts given in part filled, its runs found in its text, and all
        checked before anything is sent; and ``set_title``, which the engine does not know, is
        worked out into the ``set_clip`` of the title that it changes, from the project as it
        is read, and sent at the revision that it was read at.

        Raises:
            TitleError: What is wrong with a title, said before anything is sent.
            EngineError: The engine refused the batch.
        """
        batch = _each(operations, titles.sourced)
        _started(batch)
        if any(titles.is_set_title(one) or one.get("op") in _CLIP_WRITES for one in batch):
            return receipt(_applied(await self._titled(batch, timeline, revision, session)))
        if any(_timeline_left_out(one) for one in batch):
            _filled(batch, (await self.timeline(timeline))["id"])
        return receipt(_applied(await self.engine.apply(batch, revision=revision, session=session)))

    async def _titled(
        self,
        batch: Sequence[Mapping[str, Any]],
        timeline: str | None,
        revision: int | None,
        session: int | None,
    ) -> Applied:
        """Check clip locks and expand titles at the revision being edited.

        A tool's explicit snapshot must never be rebased onto another client's changes.
        """

        def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
            ops = [dict(one) for one in batch]
            if any(_timeline_left_out(one) for one in ops):
                _filled(ops, _timeline(project, timeline)["id"])

            changed_titles: set[tuple[str, str]] = set()

            def work(one: Mapping[str, Any]) -> dict[str, Any]:
                if not titles.is_set_title(one):
                    return dict(one)
                key = str(one.get("timeline")), str(one.get("clip"))
                if key in changed_titles:
                    raise titles.TitleError("Combine edits to the same title in a single set_title")
                changed_titles.add(key)
                return titles.titled(one, _timeline(project, key[0]))

            expanded = _each(ops, work)
            _check_clip_locks(project, expanded)
            return expanded

        if revision is not None:
            current, project = await self.engine.project()
            if current != revision:
                raise EngineError(
                    "the project changed; read video_info again",
                    code=-32001,
                    data={"reason": "stale_revision"},
                )
            return await self.engine.apply(build(project), revision=revision, session=session)
        done, _ = await grading.applied(self.engine, build)
        return done

    async def told(self, timeline: str | None = None, track: str | None = None) -> str:
        """Refresh the editable story from one current dialogue track."""
        revision, project = await self.engine.project()
        target = _timeline(project, timeline)
        track = track or story.dialogue_track(target)
        if track is None:
            raise ProjectError("the timeline has no video or audio track for a story")
        path = story.story_path(self.directory, target["id"])

        def write() -> None:
            # Long transcripts take a while to tell; the connection is served meanwhile.
            transcripts = words.transcripts_of(self.directory, project)
            written(path, story.of_track(target, track, transcripts, revision))

        await asyncio.to_thread(write)
        nested = [
            clip["id"]
            for clip in story.track_of(target, track).get("clips", [])
            if clip.get("source", {}).get("kind") == "nested"
        ]
        result = {"path": str(path), "timeline": target["id"], "track": track, "revision": revision}
        if nested:
            result["nested_clips_not_transcribed"] = nested
            result["note"] = "Read the source timeline for dialogue from nested clips."
        return receipt(result)

    async def applied(
        self, timeline: str | None = None, *, dry: bool = False, pause_most_ms: int | None = None
    ) -> str:
        """Turn the edited story into ripple ranges and submit them together.

        The story is good for the timeline as it is now where its digest is that of the
        timeline, the track and the words now (:func:`clavilux.video.story.marked`): the
        revision that it names is not compared. The cuts are then applied only at the revision,
        and in the session of the engine, that the timeline was read at, so that an edit made
        meanwhile, or an engine started again and counting its revisions from 0, refuses them.
        """
        revision, project = await self.engine.project()
        session = self.engine.session
        target = _timeline(project, timeline)
        path = story.story_path(self.directory, target["id"])

        def work() -> tuple[story.Marked, list[textcut.Range]]:
            try:
                text = path.read_text(encoding="utf-8")
            except FileNotFoundError:
                raise story.StoryError(
                    f"there is no story of timeline {target['id']} yet: write it with "
                    "video_story, change it, and apply it then"
                ) from None
            transcripts = words.transcripts_of(self.directory, project)
            said = story.marked(text, target, transcripts)
            return said, textcut.cut_by(said, transcripts, pause_most_ms=pause_most_ms)

        marked, ranges = await asyncio.to_thread(work)
        report: dict[str, Any] = {
            "timeline": target["id"],
            "dry": dry,
            "ranges": [asdict(one) for one in ranges],
            "removed_frames": sum(one.frames for one in ranges),
        }
        if not dry and ranges:
            report.update(
                _applied(
                    await self.engine.apply(
                        textcut.edits_of(target["id"], ranges), revision=revision, session=session
                    )
                )
            )
            try:
                await self.told(target["id"], marked.telling.track)
            except (
                EngineError,
                story.StoryError,
                words.WordsError,
                ProjectError,
                OSError,
            ) as error:
                # The cut already committed. A person may have removed the track meanwhile;
                # report the successful transaction rather than invite the caller to repeat it.
                report["story_refresh_error"] = str(error)
        return receipt(report)

    async def transcribed(
        self,
        id: str,
        tools: media.Tools | None,
        *,
        language: str | None = None,
        again: bool = False,
        timeline: str | None = None,
        subtitles: str | None = None,
        check: Callable[[Path], object] | None = None,
    ) -> str:
        """Keep aligned word analysis and optionally replace a subtitle track."""
        _, project = await self.engine.project()
        item = _media(project, id)
        source = Path(item["path"])
        if check is not None:
            check(source)
        digest: str = item["identity"]["digest"]
        known = words.kept_words(self.directory, digest)
        reused = known is not None and not again and (not language or language == known.language)
        target = _timeline(project, timeline) if subtitles is not None else None
        if target is not None:
            found = next((t for t in target["tracks"] if t["id"] == subtitles), None)
            if found is None or found["kind"] != "subtitle":
                raise _missing(f"there is no subtitle track {subtitles} on timeline {target['id']}")
        if not reused:
            if self.transcriber is None:
                raise TranscriptionError(
                    "download a speech model in Settings for engine transcription, or "
                    "set CLAVILUX_WHISPER_MODEL for local faster-whisper"
                )
            if item["facts"].get("audio") is None:
                raise TranscriptionError(f"media {id} has no sound")
            if tools is None:
                raise media.MediaUnavailableError("ffmpeg is needed for transcription")
            # Use the existing media identity to avoid assigning words to a replaced source.
            if (await asyncio.to_thread(identity_of, source)).digest != digest:
                raise TranscriptionError(
                    f"media {id} changed since import; import the current file again"
                )
            duration = item["facts"]["duration"]
            duration_us = duration["ticks"] * 1_000_000 // duration["scale"]
            cache = words.words_path(self.directory, digest).parent
            cache.mkdir(parents=True, exist_ok=True)
            # The sound is taken out for the transcriber alone, and is as large as a film is
            # long: it is not kept once the words are, nor when they could not be had.
            sound = cache / f"audio-{digest[:16]}.wav"
            try:
                if not sound.exists():
                    await media.audio(tools, source, sound)
                quiet = words.kept_silences(self.directory, digest, -35, 300_000)
                if quiet is None:
                    quiet = await media.silences(
                        tools, source, place=cache, duration_us=duration_us
                    )
                    words.keep_silences(self.directory, digest, -35, 300_000, quiet)
                heard = await self.transcriber.words(sound, language)
            finally:
                with contextlib.suppress(OSError):
                    await asyncio.to_thread(sound.unlink, missing_ok=True)
            if not heard:
                raise TranscriptionError(f"nothing was heard in {id}")
            known = words.Words.of(transcript_of(id, digest, heard, quiet, duration_us, language))
            words.keep_words(self.directory, known)
        assert known is not None
        report: dict[str, Any] = {
            "media": id,
            "reused": reused,
            "language": known.language,
            "words": len(known.words),
            "sentences": len(known.sentences),
            "path": str(words.words_path(self.directory, digest)),
        }
        if target is not None and subtitles is not None:
            # Transcription may take minutes: use the current timeline when placing the cues.
            revision, project = await self.engine.project()
            session = self.engine.session
            target = _timeline(project, target["id"])
            now = target

            def cued() -> list[CueItem]:
                return _cues(now, words.transcripts_of(self.directory, project), id)

            items = await asyncio.to_thread(cued)
            if not items:
                report["subtitles_error"] = "No cues for this track; existing subtitles unchanged."
                return receipt(report)
            report.update(
                _applied(
                    await self.engine.apply(
                        [edits.cues_from(target["id"], subtitles, items)],
                        revision=revision,
                        session=session,
                    )
                )
            )
            report["cues"] = len(items)
        return receipt(report)

    async def corrected(self, media_id: str, sentence: int, wrong: str, right: str) -> str:
        """Correct displayed analysis text without changing the recorded words or audio."""
        _, project = await self.engine.project()
        item = _media(project, media_id)
        changed = words.corrected(
            self.directory, item["identity"]["digest"], sentence, wrong, right
        )
        return receipt(
            {
                "media": media_id,
                "sentence": sentence,
                "shown": changed.shown,
                "note": (
                    "Display text corrected; audio unchanged. Refresh video_story "
                    "before the next text cut."
                ),
            }
        )

    async def rendered(
        self,
        timeline: str,
        path: Path,
        *,
        codec: Literal["h264", "hevc", "prores", "av1", "dnxhr"],
        quality: Literal["high", "medium", "small"],
        subtitle_tracks: Sequence[str],
        burn_subtitles: bool = False,
        replace: bool,
        revision: int | None = None,
        told: Callable[[Progress], object] | None = None,
        frames: tuple[int, int] | None = None,
        audio: RenderAudio | None = None,
        video: bool = True,
        settings: Mapping[str, Any] | None = None,
        beside: Sequence[Path] = (),
        more: Mapping[str, Any] | None = None,
    ) -> str:
        """Await an export, relay its progress, and cancel it if the tool is cancelled.

        With ``settings`` the export is rendered by them as they are, the params of
        ``render.start`` that a render preset gave (:meth:`Engine.render_settings`), and
        ``codec``, ``quality``, ``subtitle_tracks``, ``frames``, ``audio`` and ``video`` say
        nothing. The receipt is what the engine told last of the export, with its ``files``:
        the film, or the film of each clip, as it was written (ProRes in a ``.mov`` where the
        codec asked for could not be written), then the files ``beside`` it; and ``more``.
        """
        path.parent.mkdir(parents=True, exist_ok=True)
        if settings is not None:
            if revision is not None:
                settings = {**settings, "revision": revision}
            job = await self.engine.render_settings(
                settings, path, replace=replace, session=self.engine.session
            )
        else:
            job = await self.engine.render(
                timeline,
                path,
                codec=codec,
                quality=quality,
                frames=frames,
                subtitle_tracks=subtitle_tracks,
                subtitle_formats=["srt", "burned"] if burn_subtitles else None,
                replace=replace,
                revision=revision,
                session=self.engine.session,
                audio=audio,
                video=video,
            )
        try:
            done = await job.finished(told)
        except asyncio.CancelledError:
            with contextlib.suppress(EngineError):
                await job.cancel()
            raise
        finally:
            await job.aclose()
        if done.state != "done":
            raise EngineError(
                done.message or f"render {done.state}", code=-32001, data={"reason": done.state}
            )
        films = list(done.written) or [done.path or str(path)]
        files = [*films, *(str(file) for file in beside)]
        return receipt({**asdict(done), "files": files, **(more or {})})

    async def undone(
        self, *, redo: bool = False, revision: int | None = None, session: int | None = None
    ) -> str:
        """Undo or redo the shared project's last transaction, whoever made it."""
        step = self.engine.redo if redo else self.engine.undo
        done = await step(revision=revision, session=session)
        return receipt(
            {"changed": done is not None, "redo": redo, **(_applied(done) if done else {})}
        )

    async def info(
        self,
        timeline: str | None = None,
        readable: Callable[[str], Path | None] | None = None,
        *,
        scope: Literal["audio", "render_presets"] | None = None,
        page: overview.Asked | None = None,
    ) -> str:
        """List engine ids and timeline positions for subsequent edits.

        A small project (:func:`clavilux.video.overview.small`) is told whole, as below. A
        larger one is told in short (:func:`clavilux.video.overview.overview`), its size not
        growing with its clips or media; and with ``page`` one of its lists is told a page at a
        time: the timelines, the clips of one timeline, the media or the bins, each item as the
        whole listing tells it, with how many there are and where the page after it begins.
        Whether a project is small is told by the engine's ``project.summary``, which the
        overview is made of too; only a small project is read whole (``project.get``), and the
        clips and the media of a page are the engine's pages (``timeline.clips``,
        ``media.list``).

        Grades are given in short (:func:`clavilux.video.grading.brief`): a corrector has some
        ninety settings, and a clip that is not graded has none to tell of. ``readable`` gives
        the path of a LUT named by an absolute path where the session may read it, to tell
        whether it is there; without it such LUTs are not looked for.

        What a project is exchanged with other editors by is told as the project holds it, a
        name of a clip's own (``name``) and the reel of media (``facts.reel``) among it, and with
        what the agent would else have to count: each marker with the ``frame`` of the timeline
        that it is shown at and its ``timecode`` (:func:`clavilux.video.markers.told_markers`;
        a marker of a clip whose place the clip does not show has ``frame`` ``None``), and
        ``starts_at``, the timecode that a timeline starts at and that of the first frame of
        media, written as text, where the project says one; of media of sound alone whose file
        says a time reference (``facts.time_reference``), the time of the day that its first
        sample was taken at, ``HH:MM:SS.mmm``. A clip cut from a track of another timeline has
        ``cut_from``, and a timeline that is a multicam container its ``angles``
        (:func:`clavilux.video.overview.clip_told`, :func:`clavilux.video.overview.angles_of`).

        With ``scope`` ``render_presets`` the render presets of the engine are listed in short
        instead (:func:`clavilux.video.delivery.presets_told`), which are of no one timeline.

        Raises:
            InfoError: A page is asked for with what does not go with it, or of a track or a
                bin that is not there.
        """
        asked = page or overview.Asked()
        overview.checked(asked, scope=scope, timeline=timeline)
        if scope == "render_presets":
            from clavilux.video.delivery import presets_told

            told = await presets_told(self.engine)
            return receipt({"project": str(self.directory), "scope": scope, **told})
        if scope == "audio":
            return await self._mixers(timeline)
        summary = await self.engine.project_summary()
        if asked.items is not None:
            return await self._page(summary, timeline, readable, asked)
        rows = [_timeline(summary, timeline)] if timeline else summary["timelines"]
        if not overview.small(summary, rows):
            return overview.written(overview.overview(str(self.directory), summary, rows))
        revision, project = await self.engine.project()
        timelines = [_timeline(project, timeline)] if timeline else project["timelines"]
        every = {str(one["id"]): one for one in project["timelines"]}
        groups: list[dict[str, Any]] = project.get("groups", [])
        names: set[str] = set()
        for target in timelines:
            names |= grading.luts_of(target.get("grade"))
            for track in target["tracks"]:
                for clip in track.get("clips", []):
                    names |= grading.luts_of(clip.get("grade"))
        for group in groups:
            names |= grading.luts_of(group.get("pre")) | grading.luts_of(group.get("post"))
        missing = await grading.missing_luts(self.engine, names, readable or (lambda _: None))
        listed: list[dict[str, Any]] = []
        for target in timelines:
            rate = edits.Rate.model_validate(target["rate"])
            tracks: list[dict[str, Any]] = []
            for track in target["tracks"]:
                clips = [
                    overview.clip_told(target, clip, rate, missing, timelines=every)
                    for clip in track.get("clips", [])
                ]
                tracks.append(
                    {**track, **({"clips": clips} if track["kind"] != "subtitle" else {})}
                )
            told = {key: value for key, value in target.items() if key != "grade"}
            graded = grading.brief(target.get("grade"), missing)
            if graded is not None:
                told["grade"] = graded
            if target.get("markers"):
                told["markers"] = markers.told_markers(target)
            if target.get("start_timecode") is not None:
                told["starts_at"] = markers.timecode_text(markers.start_of(target), rate)
            angles = overview.angles_of(target)
            if angles is not None:
                told["angles"] = angles
            listed.append(
                {
                    **told,
                    "tracks": tracks,
                    "frames": max(
                        (
                            one["start"] + one["length"]
                            for track in tracks
                            for one in track.get("clips", track.get("cues", []))
                        ),
                        default=0,
                    ),
                }
            )
        transcripts = words.transcripts_of(self.directory, project)
        return receipt(
            {
                "project": str(self.directory),
                "revision": revision,
                "bins": project["bins"],
                "media": [
                    {
                        **item,
                        **_starts_at(item),
                        "transcribed": item["id"] in transcripts
                        or words.engine_digest(item) is not None,
                    }
                    for item in project["media"]
                ],
                "timelines": listed,
                **(
                    {
                        "groups": [
                            {
                                "id": group["id"],
                                "name": group["name"],
                                "pre": grading.brief(group.get("pre"), missing),
                                "post": grading.brief(group.get("post"), missing),
                            }
                            for group in groups
                        ]
                    }
                    if groups
                    else {}
                ),
            }
        )

    async def _mixers(self, timeline: str | None) -> str:
        """The mixer of each timeline asked for (``scope=audio``), of the project read whole.

        Its static settings, and the latest analysis of its sound by this client.
        """
        from clavilux.video.audio_info import mixer

        revision, project = await self.engine.project()
        timelines = [_timeline(project, timeline)] if timeline else project["timelines"]
        return receipt(
            {
                "project": str(self.directory),
                "revision": revision,
                "session": self.engine.session,
                "scope": "audio",
                "values": "static; automation and VCA contributions are not evaluated",
                "analysis_cache_source": "engine_client_calls",
                "timelines": [
                    {
                        **mixer(target),
                        "latest_analysis": self.engine.latest_sound(
                            target["id"], revision=revision
                        ),
                    }
                    for target in timelines
                ],
            }
        )

    async def _page(
        self,
        summary: Mapping[str, Any],
        timeline: str | None,
        readable: Callable[[str], Path | None] | None,
        asked: overview.Asked,
    ) -> str:
        """One page of a list of a project, each item as the whole listing tells it.

        The timelines and the bins are those of ``summary`` (``project.summary``); the clips and
        the media are a page of the engine's (``timeline.clips``, ``media.list``), asked for
        with the limit of this page, once the timeline, its track or the bin is found in the
        summary: the engine's refusal names none of those that could have been meant. Only what
        is on the page is worked out: the LUTs of its clips are looked for, and the words of its
        media. A clip and a cue come with the id of their ``track``, whose kind says which of
        the two it is.
        """
        head: dict[str, Any] = {
            "project": str(self.directory),
            "revision": summary["revision"],
            "view": asked.items,
        }
        items: list[dict[str, Any]]
        if asked.items == "clips":
            target = _timeline(summary, timeline)
            overview.track_checked(target, asked)
            head["timeline"] = target["id"]
            found = await self.engine.timeline_clips(
                str(target["id"]),
                track=asked.track,
                frames=asked.frames,
                search=asked.search,
                offset=asked.offset,
                limit=overview.limit_of(asked),
            )
            head["revision"] = found.revision
            names: set[str] = set()
            for clip in found.items:
                names |= grading.luts_of(clip.get("grade"))
            missing = await grading.missing_luts(self.engine, names, readable or (lambda _: None))
            rate = edits.Rate.model_validate(target["rate"])
            every = {str(one["id"]): one for one in summary["timelines"]}
            kinds = {str(track["id"]): str(track["kind"]) for track in target["tracks"]}
            items = []
            for row in found.items:
                track = str(row.get("track"))
                one = {key: value for key, value in row.items() if key != "track"}
                # The kind of its track says whether it is a cue; of a track that the summary
                # did not have yet, that it has no source.
                kind = kinds.get(track)
                cue = kind == "subtitle" if kind is not None else "source" not in one
                told = (
                    one if cue else overview.clip_told(target, one, rate, missing, timelines=every)
                )
                items.append({"track": track, **told})
            paging = overview.paged(found.total, len(found.items), asked)
        elif asked.items == "media":
            overview.bin_checked(summary, asked)
            found = await self.engine.media_list(
                bin=asked.bin,
                search=asked.search,
                offset=asked.offset,
                limit=overview.limit_of(asked),
            )
            head["revision"] = found.revision
            transcripts = words.transcripts_of(self.directory, {"media": found.items})
            items = [
                {
                    **item,
                    **_starts_at(item),
                    "transcribed": item["id"] in transcripts
                    or words.engine_digest(item) is not None,
                }
                for item in found.items
            ]
            paging = overview.paged(found.total, len(found.items), asked)
        elif asked.items == "bins":
            items, paging = overview.sliced(overview.bins_found(summary, asked), asked)
        else:
            rows, paging = overview.sliced(overview.timelines_found(summary, asked), asked)
            items = [overview.timeline_row(one, tracks=False) for one in rows]
        return overview.written({**head, **paging, "items": items})

"""What the agent delivers beyond one film of a codec: render presets and the render queue.

``video_render`` with a preset, ``video_render_queue`` and ``video_info`` with
``scope="render_presets"`` are worked out here. The presets are the engine's (``PROTOCOL.md``,
Render presets): nothing of their table is kept here. Every file that an export or a job would
write is asked of the engine (``render.files``, ``render.queue.name``) and handed to ``check``
before anything is rendered or queued, so that the file rules of the session decide about each
of them, as they decide about the file of ``video_render``. A job that waits is checked again
before it is started, whoever added it, and by its settings alone (:meth:`Deliverer.startable`).
"""

import asyncio
from collections.abc import Awaitable, Callable, Collection, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Literal, cast

from clavilux.tools import ToolFailure
from clavilux.video.editing import (
    Subtitles,
    _timeline,  # pyright: ignore[reportPrivateUsage]
    chosen_subtitles,
    files_read,
)
from clavilux.video.engine import (
    Engine,
    EngineError,
    PresetSettings,
    Progress,
    QueueRun,
    RenderJob,
    RenderPreset,
    RenderQueue,
)
from clavilux.video.photo_tools import PhotoError, photo_files

__all__ = [
    "Asked",
    "Check",
    "Deliverer",
    "DeliveryError",
    "job_told",
    "media_of",
    "preset_told",
    "presets_told",
    "queue_told",
    "sound_extension",
]

Check = Callable[[str, Literal["read", "write"]], Path]
"""Resolve a path once the session may read or write it; raises where it may not."""

_NAME = "{timeline}_{preset}"
"""The name of the file of a job that names none, without its extension."""

_SOUND_FILES = {"aac": "m4a", "flac": "flac", "mp3": "mp3", "opus": "opus"}
"""The file that the sound alone is written into, by its codec; PCM is written into a WAV."""

_RESULT = (
    "encoder",
    "fallback",
    "bytes",
    "frames",
    "message",
    "normalization",
    "light",
    "vivid",
    "missing_luts",
)
"""What is told of the result of a job, of what its export told last."""


class DeliveryError(Exception):
    """What is wrong with what an export or the queue was asked, said so as to be put right."""


def sound_extension(codec: str | None) -> str:
    """The extension of the file that the sound alone is written into with ``codec``."""
    return _SOUND_FILES.get(codec or "", "wav")


def preset_told(preset: RenderPreset) -> dict[str, Any]:
    """A render preset in short: what it is chosen by, and what it writes."""
    settings = preset.settings
    said: dict[str, Any] = {
        "id": preset.id,
        "name": preset.name,
        "group": preset.group,
        "extension": preset.extension,
    }
    if "video" in settings and settings["video"] is None:
        said["sound_only"] = True
    else:
        said["codec"] = settings.get("codec", "h264")
        size: object = settings.get("size")
        if isinstance(size, Mapping):
            sides = cast("Mapping[str, Any]", size)
            said["size"] = f"{sides.get('width')}x{sides.get('height')}"
            said["scaling"] = sides.get("scaling", "fit")
        bitrate: object = settings.get("bitrate")
        if isinstance(bitrate, Mapping):
            said["bitrate"] = cast("Mapping[str, Any]", bitrate).get("average")
        elif "quality" in settings:
            said["quality"] = settings["quality"]
        if settings.get("mode") == "clips":
            said["each_clip_a_file"] = True
    audio: object = settings.get("audio")
    if isinstance(audio, Mapping) and audio:
        sound = cast("Mapping[str, Any]", audio)
        said["audio"] = {key: sound[key] for key in ("codec", "bitrate", "rate") if key in sound}
    said["subtitle_formats"] = settings.get("subtitle_formats", ["srt"])
    if preset.official is False:
        said["official"] = False
    if preset.quick_export:
        said["quick_export"] = True
    return said


async def presets_told(engine: Engine) -> dict[str, Any]:
    """The render presets of the engine in short, the studio's and then the user's."""
    presets, unusable = await engine.render_presets()
    said: dict[str, Any] = {
        "presets": [preset_told(preset) for preset in presets],
        "official": (
            "official false: the platform publishes no such numbers, and these are the "
            "engine's recommendation"
        ),
    }
    if unusable:
        said["unusable"] = unusable
    return said


def _named(presets: Sequence[RenderPreset], wanted: str) -> RenderPreset:
    """The preset that ``wanted`` says.

    By its id, by its name, then by either without regard to case (``youtube_1080p`` is
    ``builtin:youtube_1080p``).

    Raises:
        DeliveryError: None is said, or more than one.
    """
    low = wanted.strip().casefold()
    tried: tuple[Callable[[RenderPreset], bool], ...] = (
        lambda preset: preset.id == wanted,
        lambda preset: preset.name == wanted,
        lambda preset: low in (preset.id.casefold(), preset.id.casefold().partition(":")[2]),
        lambda preset: preset.name.casefold() == low,
    )
    for said in tried:
        found = [preset for preset in presets if said(preset)]
        if len(found) == 1:
            return found[0]
        if found:
            ids = ", ".join(preset.id for preset in found)
            raise DeliveryError(
                f"more than one render preset is {wanted}: name it by its id ({ids})"
            )
    raise DeliveryError(
        f"there is no render preset {wanted}: video_info with scope render_presets lists them"
    )


def media_of(project: Mapping[str, Any], timeline: Mapping[str, Any]) -> list[str]:
    """The files of the media that a timeline shows and plays, which its export reads."""
    clips = (clip for track in timeline.get("tracks", []) for clip in track.get("clips", []))
    return files_read(project, clips)


def _watermark(job: RenderJob) -> str | None:
    """The file of the picture that a job burns in as its watermark, if its settings name one.

    Raises:
        DeliveryError: They do not name their fields there. The engine reads an array as the
            fields of an object in their order, so one could name a picture too.
    """
    part: object = job.settings
    for key in ("burn_in", "watermark", "image"):
        if not isinstance(part, Mapping):
            raise DeliveryError(f"the burn_in of job {job.id} does not name its fields")
        part = cast("Mapping[str, Any]", part).get(key)
        if part is None:
            return None
    return str(part)


def _file_name(name: str | None, extension: str) -> str:
    """The name of the file of a job, with the extension of its preset.

    Raises:
        DeliveryError: It names a folder, or nothing.
    """
    pattern = (name if name is not None else _NAME).strip()
    if pattern.casefold().endswith(f".{extension}".casefold()):
        pattern = pattern[: -len(extension) - 1]
    if not pattern or pattern in (".", "..") or any(mark in pattern for mark in "/\\:"):
        raise DeliveryError(
            "name is the name of a file in the folder, without a folder of its own and without "
            "its extension, which the preset gives"
        )
    return f"{pattern}.{extension}"


def _progress_told(progress: Progress) -> dict[str, Any]:
    said: dict[str, Any] = {
        "job": progress.job,
        "frame": progress.frame,
        "frames": progress.frames,
        "fps": round(progress.fps, 1),
    }
    for key in ("stage", "measuring", "light_pass", "clips", "missing_luts"):
        if value := getattr(progress, key, None):
            said[key] = value
    if progress.frames > 0:
        said["percent"] = round(100 * progress.frame / progress.frames)
    return said


def job_told(job: RenderJob) -> dict[str, Any]:
    """A job of the render queue in short: where it stands, what it writes and how it ended."""
    said: dict[str, Any] = {"id": job.id, "name": job.name, "status": job.status}
    if job.kind != "timeline":
        said["kind"] = job.kind
    elif isinstance(job.settings.get("timeline"), str):
        said["timeline"] = job.settings["timeline"]
    if job.preset is not None:
        said["preset"] = job.preset
    if job.output is not None:
        said["output"] = job.output
    if len(job.files) > 1 or (job.files and job.files[0] != job.output):
        said["files"] = list(job.files)
    if job.status == "rendering" and job.progress is not None:
        said["progress"] = job.progress
    if job.error is not None:
        said["error"] = job.error
    if job.result is not None:
        result = {key: job.result[key] for key in _RESULT if job.result.get(key) is not None}
        if result.get("fallback") is False:
            del result["fallback"]
        if result:
            said["result"] = result
    return said


def queue_told(queue: RenderQueue, only: Collection[str] | None = None) -> dict[str, Any]:
    """The render queue in short: whether a run goes on, and its jobs (those of ``only``)."""
    jobs = [job for job in queue.jobs if only is None or job.id in only]
    said: dict[str, Any] = {"running": queue.running, "jobs": [job_told(job) for job in jobs]}
    if queue.set_aside is not None:
        said["set_aside"] = queue.set_aside
    return said


def _to_start(queue: RenderQueue, ids: Sequence[str]) -> list[RenderJob]:
    """The jobs that a start of ``ids`` is of: every job that waits, where none is named.

    What does not wait is refused here, as the engine refuses it. The engine is only asked once
    the jobs are checked, and would start one that another client adds or retries meanwhile.

    Raises:
        EngineError: No job waits (``empty``), or one that is named is not there (``missing``)
            or does not wait (``not_queued``).
    """
    if not ids:
        waiting = [job for job in queue.jobs if job.status == "queued"]
        if not waiting:
            message = "no job of the render queue waits"
            raise EngineError(message, code=-32001, data={"reason": "empty"})
        return waiting
    named: list[RenderJob] = []
    for id in ids:
        job = queue.job(id)
        if job is None:
            message = f"there is no job {id} in the render queue"
            raise EngineError(message, code=-32602, data={"reason": "missing"})
        if job.status != "queued":
            message = f"job {id} does not wait in the queue"
            raise EngineError(message, code=-32001, data={"reason": "not_queued"})
        named.append(job)
    return named


@dataclass(frozen=True)
class Asked:
    """A job that ``video_render_queue`` is asked to add.

    Attributes:
        preset: The id or the name of its render preset.
        timeline: Its timeline; the only one of the project where none is named.
        name: The name of its file, without its extension, in which the variables of the queue
            may be written; ``{timeline}_{preset}`` where none is given.
        frames: The frames to render, the first and the one after the last; all where none.
        subtitles: The subtitle tracks written beside the film.
        replace: Whether a file that is there already is written over.
    """

    preset: str
    timeline: str | None = None
    name: str | None = None
    frames: tuple[int, int] | None = None
    subtitles: Subtitles = "visible"
    replace: bool = False
    burn_subtitles: bool = False


class Deliverer:
    """Exports by a preset and the render queue of one project, for one call of a tool.

    Attributes:
        engine: The engine of the project.
        check: What decides whether the session may read or write a file.
    """

    def __init__(
        self,
        engine: Engine,
        check: Check,
        *,
        media: Callable[[Sequence[str]], Awaitable[None]] | None = None,
    ) -> None:
        self.engine = engine
        self.check = check
        self._media = media

    async def _checked_media(self, files: Sequence[str]) -> None:
        if self._media is not None:
            await self._media(files)
        else:
            for path in files:
                self.check(path, "read")

    async def planned(
        self,
        preset: str,
        timeline: Mapping[str, Any],
        *,
        frames: tuple[int, int] | None = None,
        subtitles: Subtitles = "visible",
        audio: Mapping[str, Any] | None = None,
        presets: Sequence[RenderPreset] | None = None,
    ) -> PresetSettings:
        """The settings that the preset ``preset`` gives an export of ``timeline``.

        With what is of the one export: its frames, its subtitle tracks, and what of its sound
        is asked for in the place of the preset's. An export of each clip as a file of its own
        writes no subtitles: none are asked for.

        Raises:
            DeliveryError: There is no such preset.
            EngineError: The engine refused the preset for the timeline.
        """
        if presets is None:
            presets, _ = await self.engine.render_presets()
        found = _named(presets, preset)
        applied = await self.engine.apply_render_preset(found.id, str(timeline["id"]))
        settings = dict(applied.settings)
        if frames is not None:
            settings["range"] = {"from": frames[0], "to": frames[1]}
        chosen = chosen_subtitles(timeline, subtitles)
        if chosen and settings.get("mode") != "clips":
            settings["subtitle_tracks"] = chosen
        if audio:
            own: object = settings.get("audio")
            base: Mapping[str, Any] = (
                cast("Mapping[str, Any]", own) if isinstance(own, Mapping) else {}
            )
            settings["audio"] = {**base, **audio}
        return PresetSettings(applied.preset, applied.extension, settings, applied.warnings)

    async def files(self, settings: Mapping[str, Any], path: Path) -> list[Path]:
        """The files that an export with ``settings`` into ``path`` writes.

        As the engine names them, each one that the session may write.

        Raises:
            EngineError: The engine refused the settings.
            ToolFailure: The session may not write one of them.
        """
        named = await self.engine.settings_files(settings, path)
        return [self.check(str(file), "write") for file in named]

    async def added(
        self,
        asked: Sequence[Asked],
        folder: Path,
        timeline: Callable[[str | None], Awaitable[Mapping[str, Any]]],
    ) -> dict[str, Any]:
        """Add a job of a preset for each of ``asked`` to the render queue, all or none.

        Their files are written in ``folder``; nothing is rendered yet. Every file that a job
        would write if it started now is one that the session may write, and the media of its
        timeline are media that the session may read. The names are made anew as a job starts,
        in the same folder.

        Raises:
            DeliveryError: No job is asked for, there is no such preset, or a name names a
                folder.
            EngineError: The engine refused a preset, a name or a job (``exists``,
                ``duplicate``, ``variable`` …).
            ToolFailure: The session may not write a file, or read a media.
        """
        if not asked:
            raise DeliveryError("add takes jobs: one or more, each with its preset")
        presets, _ = await self.engine.render_presets()
        _, project = await self.engine.project()
        jobs: list[dict[str, Any]] = []
        inputs: list[str] = []
        warnings: list[dict[str, Any]] = []
        for index, one in enumerate(asked):
            target = (
                _timeline(project, one.timeline)
                if self._media is not None
                else await timeline(one.timeline)
            )
            applied = await self.planned(
                one.preset, target, frames=one.frames, subtitles=one.subtitles, presets=presets
            )
            if one.burn_subtitles:
                settings = applied.settings
                if settings.get("video", True) is None or settings.get("alpha"):
                    raise DeliveryError("Burning subtitles requires video without alpha.")
                if len(settings.get("subtitle_tracks", [])) != 1:
                    raise DeliveryError("Select one subtitle track to burn into the video.")
                formats = list(settings.get("subtitle_formats", ["srt"]))
                if "burned" not in formats:
                    settings["subtitle_formats"] = [*formats, "burned"]
            path = folder / _file_name(one.name, applied.extension)
            job = applied.job(path, replace=one.replace)
            found = await self.engine.render_job_name(job["settings"], preset=applied.preset)
            listed: object = found.get("files")
            for file in cast("list[object]", listed) if isinstance(listed, list) else [path]:
                self.check(str(file), "write")
            inputs.extend(media_of(project, target))
            jobs.append(job)
            warnings.extend({"job": index, **warning} for warning in applied.warnings)
        await self._checked_media(inputs)
        added = await self.engine.queue_renders(jobs)
        said: dict[str, Any] = {"added": [job_told(job) for job in added]}
        if warnings:
            said["warnings"] = warnings
        return said

    async def startable(
        self, job: RenderJob, project: Mapping[str, Any], *, inputs: list[str] | None = None
    ) -> None:
        """Check what a job that waits would write and read if it started now, whoever added it.

        The engine renders a job by its settings, and so it is checked by them, and by the
        timeline or the photos of ``project`` that they name. The ``files`` and the ``output``
        that it is listed with are not looked at: an engine that starts takes them from
        ``renders.json`` as they are written there, whatever the settings say. The names are
        made anew as a job starts, in the folder that its settings name.

        Raises:
            DeliveryError: What the job would write or read cannot be told.
            EngineError: The engine refused its settings, or its timeline is not there.
            ToolFailure: The session may not write a file of it, or read what it reads.
        """
        if job.kind == "photos":
            folder: object = job.settings.get("folder")
            photos: object = job.settings.get("photos")
            if not isinstance(folder, str) or not folder or not isinstance(photos, list):
                raise DeliveryError(f"job {job.id} does not say which photos it writes, or where")
            self.check(folder, "write")
            try:
                pictures = photo_files(project, cast("list[str]", photos))
            except PhotoError as error:
                raise DeliveryError(f"job {job.id}: {error}") from None
            for picture in pictures:
                self.check(picture, "read")
            return
        written: object = job.settings.get("path")
        if not isinstance(written, str) or not written:
            raise DeliveryError(f"job {job.id} does not say which file it writes")
        # To say what the job would write, the engine looks into the folder of its path, which
        # may be on another machine, and opens the picture of a watermark: both are asked for
        # first. Every file of the job is in that folder.
        self.check(str(Path(written).parent), "write")
        watermark = _watermark(job)
        if watermark is not None:
            self.check(watermark, "read")
        found = await self.engine.render_job_name(
            job.settings, preset=job.preset, utc_offset=job.utc_offset, job=job.id
        )
        files: object = found.get("files")
        if not isinstance(files, list) or not files:
            raise DeliveryError(f"the engine does not say what job {job.id} would write")
        for file in (Path(str(one)) for one in cast("list[object]", files)):
            self.check(str(file), "write")
            if file.suffix.lower() == ".mp4":
                # The hardware fallback can publish a MOV in the place of the MP4.
                self.check(str(file.with_suffix(".mov")), "write")
        timeline = _timeline(project, str(job.settings.get("timeline")))
        paths = media_of(project, timeline)
        if inputs is None:
            await self._checked_media(paths)
        else:
            inputs.extend(paths)

    async def started(self, ids: Sequence[str]) -> QueueRun:
        """Start a run of the jobs ``ids`` of the queue, or of every job that waits.

        Each is checked first (:meth:`startable`): where one may not be started none is, and the
        refusal says which. They are started by their ids, and so no job that was not checked.
        Where none is named, those that no longer wait by then are left out: the run that goes
        on came to them, or another client took them away.

        Raises:
            DeliveryError: What a job would write or read cannot be told.
            EngineError: What is named does not wait, or nothing does; or the engine refused the
                settings of a job, or its timeline is not there.
            ToolFailure: The session may not write a file of a job, or read what it reads.
        """
        starting = _to_start(await self.engine.render_queue(), ids)
        revision, project = await self.engine.project()
        session = self.engine.session if self._media is not None else None
        inputs: list[str] = []
        for job in starting:
            # A refusal names the file or the setting that is wrong, and not the job.
            try:
                await self.startable(job, project, inputs=inputs if self._media else None)
            except EngineError as error:
                message = f"job {job.id}: {error}"
                raise EngineError(message, code=error.code, data=error.data) from None
            except ToolFailure as error:
                raise ToolFailure(f"job {job.id}: {error}", code=error.code) from None
        if self._media is not None:
            await self._checked_media(inputs)
        checked = [job.id for job in starting]
        while True:
            try:
                if self._media is not None:
                    return await self.engine.start_render_queue(
                        checked, revision=revision, session=session
                    )
                return await self.engine.start_render_queue(checked)
            except EngineError as error:
                if ids or (error.data or {}).get("reason") not in ("missing", "not_queued"):
                    raise
                refused = error
            waiting = {job.id for job in _to_start(await self.engine.render_queue(), ())}
            left = [id for id in checked if id in waiting]
            if not left or left == checked:
                raise refused
            checked = left

    async def waited(
        self,
        run: QueueRun,
        seconds: float,
        told: Callable[[Progress], object] | None = None,
    ) -> dict[str, Any]:
        """Follow a run of the render queue until it is over, for ``seconds`` at most.

        How its jobs stand then is told. A run that is not over when the wait ends goes on in
        the engine: it is waited for again, or stopped. A wait that is given up on leaves the
        run going too.
        """
        last: list[Progress] = []

        def heard(progress: Progress) -> None:
            last[:] = [progress]
            if told is not None:
                told(progress)

        loop = asyncio.get_running_loop()
        began = loop.time()
        try:
            async with asyncio.timeout(seconds):
                await run.finished(heard)
        except TimeoutError:
            pass
        finally:
            await run.aclose()
        queue = run.over
        timed_out = queue is None
        if queue is None:
            queue = await self.engine.render_queue()
        said = queue_told(queue, run.jobs)
        said["waited_seconds"] = round(loop.time() - began, 1)
        if timed_out and queue.running:
            said["timed_out"] = True
            if last:
                said["rendering"] = _progress_told(last[0])
        counts: dict[str, int] = {}
        for job in queue.jobs:
            if job.id in run.jobs:
                counts[job.status] = counts.get(job.status, 0) + 1
        said["summary"] = counts
        return said

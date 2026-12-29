"""Syncing media for the agent: multicam clips, Auto Align Clips and Auto Sync Audio.

The engine lays recordings of one event on one clock (``engine/PROTOCOL.md``, Making a multicam
clip, Sync by sound as a job, Auto Align Clips, Auto Sync Audio): by timecode (or the time
reference of a Broadcast Wave file), by marks In or Out, or by the sound that all of them heard.
By timecode and marks it answers at once; by sound it reads every file in the background, tells
how far it is, and makes what it found in one step of the history as it ends. A wait that is
given up on cancels it, and then nothing is made. Media that could not be synced is told with
why, in words a person reads.
"""

from collections.abc import Callable, Mapping, Sequence
from typing import Any, Literal, cast

from clavilux.video.engine import Engine, EngineError, SyncMethod

__all__ = ["Action", "AngleNames", "Audio", "By", "SameCamera", "SyncError", "run"]

Action = Literal["multicam", "align", "audio"]
"""What is asked: a multicam clip of media, clips of a timeline aligned, or recordings of sound
synced with the pictures that they were recorded with."""
By = Literal["timecode", "in", "out", "sound", "waveform"]
"""What the media are laid by: ``sound`` and ``waveform`` are one."""
AngleNames = Literal["sequential", "angle", "camera", "name"]
"""How the angles of a multicam clip are named: in order, by the angle or camera of the slate of
its media, or by the name of its media."""
SameCamera = Literal["reel", "camera", "folder"]
"""What tells the media of one camera, which then share an angle."""
Audio = Literal["append", "replace"]
"""Whether a synced clip keeps the camera's own sound as a second angle, or leaves it out."""

_REASONS: dict[str, str] = {
    "no_timecode": "it has no timecode",
    "no_mark": "it has no mark there",
    "no_audio": "it has no sound",
    "cannot_read": "its sound cannot be read",
    "no_overlap": "it shares no time or sound with the others",
    "low_confidence": "a match stood out, but not surely enough",
    "silent": "it is silent",
    "not_media": "it is not cut from media",
    "retimed": "it plays at another speed",
    "no_match": "no recording overlaps it",
}


class SyncError(Exception):
    """What is wrong with what ``video_sync`` was asked, or why nothing could be synced."""


def _why(reason: object) -> str:
    """The words of a reason that the engine gives."""
    return _REASONS.get(str(reason), str(reason))


def _told(unsynced: object, key: str) -> list[dict[str, Any]]:
    """What was not synced, each with ``why`` in words."""
    if not isinstance(unsynced, list):
        return []
    told: list[dict[str, Any]] = []
    for one in cast("list[object]", unsynced):
        if isinstance(one, dict):
            item = cast("dict[str, Any]", one)
            told.append(
                {key: item.get(key), "reason": item.get("reason"), "why": _why(item.get("reason"))}
            )
    return told


def _request(
    action: Action,
    *,
    media: Sequence[str],
    clips: Sequence[str],
    timeline: str | None,
    by: By | None,
    name: str | None,
    bin: str | None,
    angle_names: AngleNames | None,
    same_camera: Sequence[SameCamera] | None,
    audio: Audio | None,
) -> tuple[SyncMethod, dict[str, Any]]:
    """The method and the params of what is asked.

    Raises:
        SyncError: What is asked does not go together.
    """
    if action == "multicam":
        if not media:
            raise SyncError("multicam takes media: the ids of the recordings, angle by angle")
        if clips or timeline is not None or audio is not None:
            raise SyncError("multicam takes media alone: leave clips, timeline and audio out")
        sync = "sound" if by in ("sound", "waveform") else (by or "timecode")
        params: dict[str, Any] = {"media": list(media), "sync": sync}
        if name is not None:
            params["name"] = name
        if bin is not None:
            params["bin"] = bin
        if angle_names is not None:
            params["angle_names"] = angle_names
        if same_camera is not None:
            rules = set(same_camera)
            params["same_camera"] = {rule: rule in rules for rule in ("reel", "camera", "folder")}
        return "multicam.create", params
    if by in ("in", "out"):
        raise SyncError(f"{action} is by timecode or by waveform, not by marks {by}")
    way = "waveform" if by in ("sound", "waveform") else "timecode"
    if name is not None or angle_names is not None or same_camera is not None:
        raise SyncError(f"{action} takes no name, angle_names or same_camera")
    if action == "align":
        if timeline is None or len(clips) < 2:
            raise SyncError("align takes a timeline and two clips or more, one on a track")
        if media or audio is not None or bin is not None:
            raise SyncError("align takes clips of a timeline: leave media, audio and bin out")
        return "timeline.auto_align", {"timeline": timeline, "clips": list(clips), "by": way}
    if len(media) < 2:
        raise SyncError("audio takes the pictures and the recordings of sound, two media or more")
    if clips or timeline is not None:
        raise SyncError("audio takes media: leave clips and timeline out")
    params = {"media": list(media), "by": way, "audio": audio or "append"}
    if bin is not None:
        params["bin"] = bin
    return "media.auto_sync_audio", params


def _report(action: Action, answer: Mapping[str, Any]) -> dict[str, Any]:
    """What the engine answered, as it is told: what was made, and what was not synced."""
    report: dict[str, Any] = {"revision": answer.get("revision")}
    if action == "multicam":
        report["timeline"] = answer.get("timeline")
        report["alignments"] = answer.get("alignments") or []
        if "residual_frames" in answer:
            report["residual_frames"] = answer["residual_frames"]
        report["unsynced"] = _told(answer.get("unsynced"), "media")
    elif action == "align":
        report["reference"] = answer.get("reference")
        report["aligned"] = answer.get("aligned") or []
        report["unsynced"] = _told(answer.get("unsynced"), "clip")
    else:
        report["synced"] = answer.get("synced") or []
        report["unsynced"] = _told(answer.get("unsynced"), "media")
    if "drift" in answer:
        report["drift"] = answer["drift"]
    return report


async def run(
    engine: Engine,
    action: Action,
    *,
    media: Sequence[str] = (),
    clips: Sequence[str] = (),
    timeline: str | None = None,
    by: By | None = None,
    name: str | None = None,
    bin: str | None = None,
    angle_names: AngleNames | None = None,
    same_camera: Sequence[SameCamera] | None = None,
    audio: Audio | None = None,
    told: Callable[[dict[str, Any]], object] | None = None,
) -> dict[str, Any]:
    """Do what ``video_sync`` is asked, waiting for a sync by sound to end.

    ``multicam`` makes a multicam clip of ``media``, each an angle of its own (or those of one
    camera sharing one, by ``same_camera``), laid by timecode, marks ``in`` or ``out``, or
    ``sound``. ``align`` moves ``clips`` of ``timeline``, one on a track, onto the one of the
    first track, by timecode or waveform. ``audio`` syncs the recordings of sound among
    ``media`` with the pictures among them, a synced clip of each picture, by timecode or
    waveform; ``append`` keeps the camera's own sound as a second angle, ``replace`` leaves it
    out. Each is one step of the history. ``told`` is called with how far a sync by sound is,
    as the engine tells it.

    Raises:
        SyncError: What is asked does not go together, or nothing could be synced (each media
            or clip told with why).
        EngineError: The engine refused it otherwise, or the sync failed.
    """
    method, params = _request(
        action,
        media=media,
        clips=clips,
        timeline=timeline,
        by=by,
        name=name,
        bin=bin,
        angle_names=angle_names,
        same_camera=same_camera,
        audio=audio,
    )
    try:
        answer = await engine.sync(method, params, told=told)
    except EngineError as error:
        data: Mapping[str, Any] = error.data or {}
        if data.get("reason") != "unsynced":
            raise
        key = "clip" if action == "align" else "media"
        each = "; ".join(f"{one[key]}: {one['why']}" for one in _told(data.get("unsynced"), key))
        raise SyncError(f"nothing could be synced ({each or 'nothing to sync with'})") from None
    return _report(action, answer)

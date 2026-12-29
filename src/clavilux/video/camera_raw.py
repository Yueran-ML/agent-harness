"""Camera raw for the agent: the state of the plugin of each file, and the settings of developing.

Media that a plugin reads (Blackmagic RAW and the formats of other plugins) is developed as its
frames are read, with settings by the ids that the plugin gives them. They are kept at three
places of the project (``engine/PROTOCOL.md``, Camera raw): a clip's own, its media's, and the
project's default for every file of a plugin; the settings in force of a clip are, setting by
setting, the first of the three that says one. The engine tells what is set and what the plugin
takes (``raw.get``) and the state of the plugins (``raw.status``); a setting is changed by one
operation of the place that it is kept at, which sets that place whole: here what is asked is
merged into what the place sets, unless it is to be set whole.
"""

from collections.abc import Mapping
from typing import Any, Literal

from clavilux.video import grading
from clavilux.video.engine import Engine, EngineError

__all__ = ["Action", "Level", "RawError", "Value", "run"]

Action = Literal["status", "get", "set"]
"""What is asked: the state of the plugins, what is set of a clip or media, or a change."""
Level = Literal["clip", "media", "project"]
"""The place that a setting is kept at."""
Value = bool | float | str
"""A value of a setting: a switch, a number, or a choice of a list, by its text."""


class RawError(Exception):
    """What is wrong with what ``video_camera_raw`` was asked, said before anything is sent."""


def _merged(
    kept: Mapping[str, Any] | None, given: Mapping[str, Value | None], *, whole: bool
) -> dict[str, Value] | None:
    """What a place sets once ``given`` is merged into what it sets (``kept``).

    With ``whole`` it is ``given`` alone. A setting given ``None`` is taken away; where nothing
    is left it is ``None``, as the engine then keeps nothing there.
    """
    settings: dict[str, Value] = {}
    if not whole and kept:
        settings.update(kept)
    for name, value in given.items():
        if value is None:
            settings.pop(name, None)
        else:
            settings[name] = value
    return settings or None


def _clip_in(project: Mapping[str, Any], clip: str) -> tuple[str, dict[str, Any]]:
    """The timeline that a clip is on, and the clip.

    Raises:
        RawError: There is no such clip.
    """
    timelines: list[dict[str, Any]] = project.get("timelines") or []
    for timeline in timelines:
        tracks: list[dict[str, Any]] = timeline.get("tracks") or []
        for track in tracks:
            clips: list[dict[str, Any]] = track.get("clips") or []
            for one in clips:
                if one.get("id") == clip:
                    return str(timeline["id"]), one
    raise RawError(f"there is no clip {clip}; video_info lists the clips")


def _media_in(project: Mapping[str, Any], media: str) -> dict[str, Any]:
    """Media of the project.

    Raises:
        RawError: There is no such media.
    """
    items: list[dict[str, Any]] = project.get("media") or []
    for one in items:
        if one.get("id") == media:
            return one
    raise RawError(f"there is no media {media}; video_info lists the media")


def _operation(
    project: Mapping[str, Any],
    level: Level,
    *,
    clip: str | None,
    media: str | None,
    source: str | None,
    raw: Mapping[str, Value | None],
    whole: bool,
) -> dict[str, Any]:
    """The operation that sets the place ``level`` of the project as it is read."""
    if level == "clip":
        assert clip is not None
        timeline, found = _clip_in(project, clip)
        merged = _merged(found.get("raw"), raw, whole=whole)
        return {"op": "set_clip_raw", "timeline": timeline, "clip": clip, "raw": merged}
    if level == "media":
        assert media is not None
        item = _media_in(project, media)
        merged = _merged(item.get("raw"), raw, whole=whole)
        return {"op": "set_media_raw", "id": media, "raw": merged}
    assert source is not None
    defaults: Mapping[str, Any] = project.get("raw") or {}
    merged = _merged(defaults.get(source), raw, whole=whole)
    return {"op": "set_raw_default", "source": source, "raw": merged}


def _not_raw(said: Mapping[str, Any]) -> RawError:
    """The refusal of media that is not camera raw, by what ``raw.get`` says of it."""
    return RawError(f"media {said.get('media')} is not camera raw: no plugin reads it")


async def _source_of(engine: Engine, clip: str | None, media: str | None) -> str:
    """The plugin of the file of a clip or of media, whose default the project sets.

    Raises:
        RawError: Neither is named, or its media is not camera raw.
    """
    if clip is None and media is None:
        raise RawError("level project takes source, the id of a plugin, or a clip or media of it")
    said = await engine.raw_get(clip=clip, media=None if clip is not None else media)
    source = said.get("source")
    if not isinstance(source, str):
        raise _not_raw(said)
    return source


async def _media_of(
    engine: Engine, clip: str | None, media: str | None, raw: Mapping[str, Value | None]
) -> str:
    """The media whose settings ``raw`` changes: the one named, or else that of the clip.

    Raises:
        RawError: ``raw`` sets a setting, and there is no such media, or it is not camera raw:
            from media that is not, settings are only taken away.
    """
    sets = any(value is not None for value in raw.values())
    if media is not None and not sets:
        return media
    try:
        said = await engine.raw_get(clip=clip if media is None else None, media=media)
    except EngineError as error:
        # Asked of media, raw.get refuses its params only where there is none of that id.
        if media is None or error.code != -32602:
            raise
        raise RawError(f"there is no media {media}; video_info lists the media") from None
    if sets and not said["raw"]:
        raise _not_raw(said)
    return str(said["media"])


async def run(
    engine: Engine,
    action: Action,
    *,
    clip: str | None = None,
    media: str | None = None,
    level: Level | None = None,
    source: str | None = None,
    raw: Mapping[str, Value | None] | None = None,
    whole: bool = False,
    probe: bool = False,
) -> dict[str, Any]:
    """Do what ``video_camera_raw`` is asked.

    ``status`` is each media that is camera raw as its plugin is now (``probe`` asks each
    plugin of its file now). ``get`` is what is set of a clip, or of media (``raw.get``): what
    each place sets, what is in force and where it was set, and what the plugin says of the file
    and takes (``said``, with the ``specs`` of its settings). ``set`` merges ``raw`` into the
    settings of one place, as one step of the history: ``level`` is the place, by default that
    of what is named (a clip, media, or ``source`` for the project's default of a plugin); of a
    clip at ``media`` its media, and of a clip or media at ``project`` the default of its plugin.
    With ``whole`` the place is set to ``raw`` alone. At ``media``, media that is not camera raw
    is given no setting; those that it has are only taken away. What is told after is what
    ``get`` tells of the clip or media (but ``said``), and of the project the ``default`` of
    the plugin.

    Raises:
        RawError: What is asked does not go together, names nothing that is there, or sets a
            setting of media that is not camera raw.
        EngineError: The engine refused it (a setting out of its range is ``out_of_range``).
    """
    if action == "status":
        if clip is not None or media is not None or raw is not None:
            raise RawError("status is of every media: leave clip, media and raw out")
        return {"media": await engine.raw_status(probe=probe)}
    if action == "get":
        if (clip is None) == (media is None):
            raise RawError("get takes a clip or media: one of the two")
        return await engine.raw_get(clip=clip, media=media)
    if raw is None:
        raise RawError('set takes raw, the settings by their ids, such as {"exposure": 0.5}')
    given: Mapping[str, Value | None] = raw
    verified = False
    if (clip or media) and any(value is not None for value in given.values()):
        try:
            state = await engine.raw_get(clip=clip, media=None if clip else media)
        except EngineError as error:
            if error.code != -32602 or (error.data or {}).get("reason") != "missing":
                raise
            raise RawError(f"{error}; video_info lists the media and clips") from None
        if not state["raw"]:
            raise _not_raw(state)
        if state.get("said") is not None:
            specs = {item["id"]: item for item in state["said"].get("specs", [])}
            for name, value in given.items():
                if value is None:
                    continue
                spec = specs.get(name)
                if spec is None:
                    raise RawError(f"Unknown raw setting {name}. See raw.get specs.")
                kind = spec.get("type")
                if kind == "number":
                    valid = (
                        isinstance(value, (int, float))
                        and not isinstance(value, bool)
                        and spec.get("min", -float("inf")) <= value <= spec.get("max", float("inf"))
                    )
                elif kind in {"boolean", "bool", "switch"}:
                    valid = isinstance(value, bool)
                else:
                    valid = value in spec.get("options", [value])
                if not valid:
                    raise RawError(f"{name} value out_of_range. Expected {spec}")
            verified = True
    place: Level = (
        level
        if level is not None
        else "clip"
        if clip is not None
        else "media"
        if media is not None
        else "project"
    )
    if place == "clip" and clip is None:
        raise RawError("level clip takes a clip")
    if place == "media" and clip is None and media is None:
        raise RawError("level media takes media, or a clip of it")
    of_media = media
    if place == "media":
        of_media = await _media_of(engine, clip, media, given)
    plugin = source
    if place == "project" and plugin is None:
        plugin = await _source_of(engine, clip, media)

    def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
        return [
            _operation(
                project, place, clip=clip, media=of_media, source=plugin, raw=given, whole=whole
            )
        ]

    done, project = await grading.applied(engine, build)
    told: dict[str, Any] = {"revision": done.revision, "level": place}
    if done.sidecars_kept:
        told["sidecars_kept"] = done.sidecars_kept
        told["sidecar_notice"] = (
            "Saved in the project only. The agent cannot write sidecars beside these files."
        )
    if not verified and any(value is not None for value in given.values()):
        told["note"] = "No plugin specs available. Saved settings may not apply."
    if place == "project":
        defaults: Mapping[str, Any] = project.get("raw") or {}
        told["source"] = plugin
        # Not ``raw``: of what ``get`` tells after it, that says whether the media is camera raw.
        told["default"] = defaults.get(str(plugin))
        if clip is None and media is None:
            return told
    # What is in force now, of the clip set or named, or of the media set or named.
    by_clip = place == "clip" or of_media is None
    asked = await engine.raw_get(
        clip=clip if by_clip else None, media=None if by_clip else of_media
    )
    return {**told, **{key: value for key, value in asked.items() if key != "said"}}

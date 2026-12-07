"""An engine of video for the tests: in the process of a test, or as a program of its own.

It speaks protocol 2 of ``engine/PROTOCOL.md`` over a named pipe of Windows or a socket of
Unix, one message a line: ``hello``, ``project.get``, ``transaction.apply`` (with names of the
form ``$name``, and edits beside operations), ``history.undo``, ``history.redo``,
``media.import``, ``timeline.duration``, ``render.start`` (with the ``audio`` of the sound of an
export, the ``profile``, ``alpha`` and ``size`` of its picture, its rate, what is burned in and
each clip as a file of its own, or the sound alone with ``video`` ``null``), ``render.files``,
``render.cancel``, the render queue (``render.queue.*``) and the render presets
(``render.presets.*``, those of the studio read from the file that the engine's tests keep).
Every change is
told to every connection that said hello before it is answered, as the engine does. A test makes
it misbehave through the attributes of :class:`Fake`.

Its project is of schema 2. Of the rules of the engine it has few: an edit is answered with
operations only, as the engine answers it, but they are made up simply. An edit that puts a
source on a timeline becomes one ``insert_clip`` and nothing moves; ``lift`` and
``ripple_delete`` take their clips away; ``ripple_delete_range`` cuts the frames out of every
track that is not locked, as the engine does for clips that play forward; ``add_track`` and
``remove_track`` do what they say; an edit of the Retime Controls (``add_speed_point``,
``set_segment_speed``, ``freeze_frame``, ``reverse_segment``, ``clear_speed_point``,
``reset_speed``) becomes one ``set_retime`` of the clip that it names, its speed points counted
as the engine counts them, and nothing else moves; ``set_speed_points`` becomes one
``set_retime`` of the speed points that it gives; any other edit is answered with a
``set_timeline`` that changes nothing. An edit that names a locked track, or a clip on one, is
refused with ``locked``. A render writes a few bytes where it is told to, and tells its progress
to every connection.

Grades (schema 3) are kept as simply: the operations of grades and groups do what they say, an
edit that adds a corrector becomes one ``add_node`` linked as the engine links it (beside a node,
only its input is linked), a corrector that it adds has no settings but ``lut`` and
``shot_match``, ``copy_grade`` and ``paste_*`` copy, ``reset_node`` takes the settings away,
``collapse_group_grades`` only takes the clips out of their groups, and ``append_node_graph``
changes nothing.

Compositions (the Fusion page) are kept as simply: the operations on the composition of a clip
do what they say, on a clip that has one, with few of the engine's checks of it: a node of any
kind (the masks ``rectangle``, ``ellipse`` and ``polygon`` among them) and a link into any input
(``mask`` among them) are kept as they are given, the links in the engine's order, and a setting
is found by its path in the ``params`` of its node, a point of a polygon by its place in the
list of its points; a link names a node added before in the transaction by its ``$name``. The
numbers of a Planar Tracker and of a Text+, its text and its font, are checked as the engine
checks them (``out_of_range``); a frame of the path of a Planar Tracker, or a part of a Text+,
that is set ``null`` is taken away; and the keys of a setting that is not there are ``missing``.

A track of the patterns of a Tracker of a composition (``track.start`` with ``fusion``) is refused
as the engine refuses one, and is made up: each pattern followed is found a step further to the
right each frame, from where it starts to the end of the clip each way that the track goes; the
paths are written as one change, and ``track.progress`` and ``track.state`` are told to the
connection that started it alone. ``track.stop`` ends it. A window of a grade is not tracked. So
is a track of the region of a Planar Tracker (``track.start`` with ``planar``): the plane is
found a step further to the right each frame, but at the frames of ``planar_lost``, and nothing
is found where ``planar_features`` is false.

The stabilizer of a clip is kept as simply: ``set_stabilize`` puts it whole and
``set_stabilize_settings`` the controls given (with those of a first stabilizer where the clip
has none), refused as the engine refuses a clip of sound or a number out of its range. A measure
of a clip (``track.stabilize``) is refused as the engine refuses one, and is made up: the picture
pans a step further to the right each frame, but at the frames of ``stabilize_lost``; its
analysis is written at the end as one change, and nothing where it is stopped.

Markers are kept as simply: ``add_marker``, ``remove_marker``, ``set_marker`` and ``set_markers``
do what they say to the markers of a timeline, or of its clip where they name one; a marker with
no id, or with a ``$name``, is given ``r`` and the next number, and is written whole; they are
kept in the order of their places, a second one at a place is refused (``out_of_range``), and a
timeline or a clip with none is written without ``markers``. A clip whose name is set ``null`` is
written without one, and a timeline set to start at ``00:00:00:00`` without ``start_timecode``,
as the engine writes them.

Photos are kept as simply, from the ``photos`` and ``albums`` of the project that a test puts in:
``photos.list`` pages them; ``photo.look`` draws a PNG all of one grey, of the bits asked;
``photo.empty`` answers a hash made of the format, the size and the cell of the set; a selection
is kept as its bounds alone, the rectangle about what it selects whatever the shape, and
``photo.select`` sets the selection of the current version as one step; and
``photo.selection.copy`` answers a pixel layer of a new hash. A job on a photo (``photo.job``)
tells the connection that asked it, and no other, that it is queued and that it reads, then that
it is done with a result of its kind, or that it failed as a test says; a selection by AI selects
the middle of the photo as ``photo.select`` would, and the other kinds change nothing.
``photo.analysis`` answers what a test put in ``analyses``, and ``ai.models`` what ``ai`` holds.

Video AI is kept as simply. A video job (``video.job``) of a kind and fields that the protocol
names is told to every connection that said hello, that it is queued and that it runs its model,
then that it is done with a result of its kind, or that it failed as a test says; the same job
asked again while it runs is that one. What a job commits it makes simply, as one step:
``transcribe`` a transcript of the words that ``spoken`` says media holds, ``speakers`` a speaker,
``subtitles`` a subtitle of the words of the range, ``people`` a face and a person of each media,
``classify_sound`` dialogue, ``beats`` four beats at 120 bpm, ``intelliscript`` a timeline and
``checkerboard`` a track; the jobs that edit a timeline change nothing of it, and those that make
a series keep its runs in the cache of AI (``scene_cuts`` a cut in the middle). The transcripts,
the words of timelines, the subtitles, the scene cuts, the people, the smart bins and the beats
are answered from what the fake keeps, the measures of noise, faces and dialogue are made up,
and the operations of video AI and of cues put in what they give.

In a test, :func:`served` serves a project in the loop of the test. As a program, run it the way
the engine is run, ``python fake_engine.py --project DIR --headless [--idle-seconds N]``, and with
``--mode`` it ends as an engine that cannot start ends instead:

- ``listen``: it takes the project, writes ``engine.lock``, says where it listens, logs a line
  on stderr for each connection, and ends once no client has been connected for the idle time.
- ``held ADDRESS``: another engine has the project open at ``ADDRESS`` (exit code 3).
- ``held-moved ADDRESS``: the same, naming an address where nothing listens, and having
  written ``ADDRESS`` into ``engine.lock``, as an engine that took over meanwhile would.
- ``contended``: another engine is starting (exit code 3). ``contended-once`` says so the first
  time only, and listens the next.
- ``error``: the project cannot be read (exit code 2).
- ``exit``: it ends with exit code 5, logging lines that say nothing of why.
- ``libraries``: it ends as a program of Windows ends whose libraries are not found.
- ``unloaded``: it ends as dyld of macOS ends a program a library of which it cannot load: it
  says so on stderr, which library and why, and aborts (exit code -6 elsewhere than on Windows).
- ``abort``: it aborts, having logged only a panic.
- ``babble``: its first line is not where it listens, and it waits.
- ``elsewhere``: it says that it listens at a pipe or a socket that is not an engine's, and waits.
- ``silent``: it says nothing, and waits.

``unloaded`` and ``abort`` end with SIGABRT, as the engine does. On macOS a program that aborts
leaves a report of a crash in ``~/Library/Logs/DiagnosticReports`` of whoever runs the tests, two
more each time that they run, so there the two ask the system to write none as they abort
(:func:`_abort`). The tests that start them run on macOS as they do on Linux.

As the engine, it refuses an idle time that is not a whole number of seconds.

It imports nothing of Columbina.
"""

import argparse
import asyncio
import base64
import contextlib
import copy
import ctypes
import hashlib
import json
import os
import re
import struct
import sys
import time
import zlib
from collections.abc import AsyncGenerator, Callable
from dataclasses import dataclass
from datetime import UTC, datetime, timedelta
from fractions import Fraction
from pathlib import Path
from typing import Any, NoReturn, cast

__all__ = ["LIMIT", "Fake", "served"]

LIMIT = 16 * 1024 * 1024
"""The longest line that a client reads."""


def argv_of(*mode: str, idle: int | None = None) -> Callable[[str, Path, int | None], list[str]]:
    """What the engine is started with, for this file to be started in its place.

    It is a script, run by the Python of the test, in a mode (``listen`` if none is given), and
    with ``idle`` for its idle time, if given, in place of the one that it is started with.
    """

    def argv(program: str, directory: Path, idle_seconds: int | None) -> list[str]:
        seconds = idle if idle is not None else idle_seconds
        idling = ["--idle-seconds", str(seconds)] if seconds is not None else []
        return [sys.executable, __file__, "--project", str(directory), "--headless", *idling,
                "--mode", *(mode or ("listen",))]  # fmt: skip

    return argv


def address_of() -> str:
    """A new address of the form of an engine's, that nothing listens at yet."""
    digits = os.urandom(8).hex()
    if sys.platform == "win32":
        return rf"\\.\pipe\columbina-engine-{digits}"
    return str(_sockets() / f"{digits}.sock")


def _sockets() -> Path:
    """The directory where the engine makes its sockets, made as the engine makes it."""
    assert sys.platform != "win32"
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    if runtime and Path(runtime).is_absolute():
        made = Path(runtime) / "columbina"
    else:
        temporary = os.environ.get("TMPDIR")
        base = Path(temporary) if temporary and Path(temporary).is_absolute() else Path("/tmp")
        made = base / f"columbina-{os.geteuid()}"
    made.mkdir(mode=0o700, exist_ok=True)
    return made


class RefusedError(Exception):
    """An answer of JSON-RPC that is an error."""

    def __init__(self, code: int, message: str, data: dict[str, Any] | None = None) -> None:
        super().__init__(message)
        self.error: dict[str, Any] = {"code": code, "message": message}
        if data is not None:
            self.error["data"] = data


_AUDIO_FIELDS = {"bus", "buses", "split_channels", "rate", "codec", "bitrate", "normalize"}
"""What the ``audio`` of ``render.start`` takes (``PROTOCOL.md``, The sound of an export)."""

_PRORES_PROFILES = ("proxy", "lt", "422", "hq", "4444", "4444xq")
"""The ``profile`` of ``render.start`` of ProRes (``PROTOCOL.md``, Rendering a timeline)."""

_CODED_PROFILES = {
    "h264": ("baseline", "main", "high"),
    "hevc": ("main", "main10"),
    "dnxhr": ("dnxhr_lb", "dnxhr_sq", "dnxhr_hq", "dnxhr_hqx", "dnxhr_444"),
}
"""The ``profile`` of ``render.start`` of H.264 and of HEVC."""

_PICTURE_FIELDS = {
    "profile",
    "alpha",
    "size",
    "bitrate",
    "keyframe_interval",
    "b_frames",
    "encoder",
    "start_timecode",
    "rate",
    "rate_conversion",
    "burn_in",
}
"""What ``render.start`` takes of a picture beside its codec and quality (``PROTOCOL.md``, The
picture of an export; Each clip as a file of its own; What is burned into the picture)."""

_CLIP_NAME_PARTS = ("stem", "index", "clip", "reel", "track")
"""The parts that the name of the file of a clip is made of (``PROTOCOL.md``, Each clip as a
file of its own)."""


def _counted(settings: dict[str, Any]) -> bool:
    """Whether a job of a timeline with ``settings`` is kept apart from the others: it writes
    one film, and the name of its file has a ``{counter}``."""
    one_film = settings.get("mode", "single") != "clips"
    return one_film and "{counter}" in Path(str(settings.get("path"))).name


_VIVID_FIELDS = {"enabled", "statistics", "curve", "targets", "sets", "saturation"}
"""What the ``hdr.vivid`` of ``render.start`` takes (``PROTOCOL.md``, The HDR of an export)."""


def _whole(value: object, least: int, most: object) -> bool:
    """Whether ``value`` is a whole number from ``least`` to ``most``, itself a whole number."""
    if type(value) is not int or type(most) is not int:
        return False
    return least <= value <= most


def _hdr_refusal(hdr: object, codec: str, path: Path, alone: bool) -> tuple[str, str] | None:
    """Why the ``hdr`` of a ``render.start`` is refused, its reason and its field; else ``None``.

    As the engine checks it, but for the output of the project, which the fake takes to be of
    PQ wherever ``hdr`` is asked of a film.
    """
    if not isinstance(hdr, dict):
        return ("params", "hdr")
    asked = cast("dict[str, Any]", hdr)
    if set(asked) - {"light", "vivid"}:
        return ("params", "hdr")
    light: object = asked.get("light")
    vivid: object = asked.get("vivid", {})
    if not isinstance(vivid, dict):
        return ("params", "vivid")
    said = cast("dict[str, Any]", vivid)
    if said and (set(said) - _VIVID_FIELDS or not isinstance(said.get("enabled"), bool)):
        return ("params", "vivid")
    enabled = said.get("enabled") is True
    if alone and (light is not None or enabled):
        return ("hdr", "hdr")
    if isinstance(light, dict):
        given = cast("dict[str, Any]", light)
        if set(given) != {"max_cll", "max_fall"}:
            return ("params", "light")
        cll, fall = given["max_cll"], given["max_fall"]
        if not _whole(cll, 1, 10000) or not _whole(fall, 1, cll):
            return ("hdr_light", "light")
    elif light is not None and light != "measure":
        return ("params", "light")
    return _vivid_refusal(said, codec, path) if enabled else None


def _vivid_refusal(said: dict[str, Any], codec: str, path: Path) -> tuple[str, str] | None:
    """Why an enabled ``hdr.vivid`` is refused, its reason and its field; else ``None``."""
    if codec != "hevc":
        return ("hdr_vivid", "codec")
    if path.suffix.lower() not in (".mp4", ".mov"):
        return ("hdr_vivid", "path")
    curve = said.get("curve", "display")
    if said.get("statistics", "frame") not in ("frame", "scene"):
        return ("params", "vivid")
    if curve not in ("display", "base", "given"):
        return ("params", "vivid")
    targets: object = said.get("targets")
    if targets is not None or curve == "base":
        nits = cast("list[object]", targets) if isinstance(targets, list) else []
        fit = all(type(one) in (int, float) and 100 < cast("float", one) <= 10000 for one in nits)
        twice = len(set(map(str, nits))) != len(nits)
        if curve != "base" or len(nits) not in (1, 2) or not fit or twice:
            return ("hdr_vivid", "targets")
    sets: object = said.get("sets")
    if sets is not None or curve == "given":
        count = len(cast("list[object]", sets)) if isinstance(sets, list) else 0
        if curve != "given" or count not in (1, 2):
            return ("hdr_vivid", "sets")
    gains: object = said.get("saturation")
    if gains is not None:
        codes = cast("list[object]", gains) if isinstance(gains, list) else [None]
        if len(codes) > 7 or not all(_whole(gain, 0, 255) for gain in codes):
            return ("hdr_vivid", "saturation")
    return None


_OF_AN_EXPORT = {
    "timeline",
    "path",
    "range",
    "replace",
    "revision",
    "subtitle_tracks",
    "start_timecode",
}
"""The params of ``render.start`` that are of one export, and of no render preset
(``PROTOCOL.md``, Render presets)."""

_STUDIO_PRESETS = (
    Path(__file__).resolve().parents[2]
    / "engine"
    / "crates"
    / "server"
    / "tests"
    / "data"
    / "render-presets.json"
)
"""The render presets of the studio, as the engine's tests keep them: the fake has no copy."""


def _safe_name(name: str) -> str:
    """``name`` as the engine names a file after it (``render::safe_name``).

    The letters of every script are kept, each control and each character that Windows refuses
    in a name is ``_``; at most 120 characters, without a dot or a space at either end, and
    ``clip`` where nothing is left.
    """
    safe = re.sub(r'[\x00-\x1f\x7f-\x9f<>:"/\\|?*]', "_", name[:120]).strip(". ")
    return safe or "clip"


def _even_side(side: object) -> bool:
    """Whether ``side`` is a side of the picture of a file: even, from 2 to 16384."""
    if not isinstance(side, int) or isinstance(side, bool):
        return False
    return 2 <= side <= 16384 and side % 2 == 0


_KINDS = {"add_media": "media", "add_timeline": "timeline", "add_track": "track", "add_bin": "bin"}
_LETTERS = {"media": "m", "timeline": "t", "clip": "c", "bin": "b"}
_TRACK_LETTERS = {"video": "V", "audio": "A", "subtitle": "S"}
_EXCHANGE_FORMATS = ("otio", "fcpxml", "edl", "marker_edl", "marker_csv", "cdl", "ccc")
"""What ``timeline.export`` writes a timeline as."""
_MARKER_OPS = {"add_marker", "remove_marker", "set_marker", "set_markers"}
_GRADE_OPS = {
    "add_node",
    "remove_node",
    "connect",
    "disconnect",
    "set_node",
    "set_keys",
    "splice_keys",
    "set_grade",
    "add_group",
    "remove_group",
    "set_group",
    "set_clip_group",
}
_FUSION_OPS = {
    "set_fusion",
    "add_fusion_node",
    "remove_fusion_node",
    "connect_fusion",
    "disconnect_fusion",
    "set_fusion_node",
    "set_fusion_keys",
    "splice_fusion_keys",
}
_STABILIZE_OPS = {"set_stabilize", "set_stabilize_settings"}
_METHODS = ("perspective", "similarity", "translation")
_STABILIZER: dict[str, Any] = {
    "method": "perspective",
    "camera_lock": False,
    "zoom": True,
    "cropping_ratio": 0.5,
    "smooth": 0.25,
    "strength": 1.0,
}
"""The stabilizer that a clip is given at first, as the Inspector shows it."""

_STABILIZE_RANGES = {"cropping_ratio": (0.0, 1.0), "smooth": (0.0, 1.0), "strength": (-1.0, 1.0)}
"""The bounds of the numbers of a stabilizer."""

_GRADE_EDITS = {
    "append_node",
    "add_serial",
    "add_serial_before",
    "add_parallel",
    "add_layer",
    "add_outside",
    "extract_node",
    "reset_node",
    "copy_grade",
    "append_node_graph",
    "append_grade",
    "collapse_group_grades",
    "paste_value",
    "paste_node",
}
_PHOTO_EDITS = {"set_photo_basic", "paste_photo_settings"}
"""The edits of photos, which the fake works out into nothing: it keeps no node of the Photo tab
of a grade, and no settings of photos to paste."""
_PLACING = {
    "insert",
    "overwrite",
    "replace",
    "smart_insert",
    "ripple_overwrite",
    "place_on_top",
    "append",
}
_RETIMING = {
    "add_speed_point",
    "set_segment_speed",
    "freeze_frame",
    "reverse_segment",
    "clear_speed_point",
    "reset_speed",
    "set_speed_points",
}
"""The edits of the Retime Controls, which change the speed points of a clip."""

_BACKWARD = {
    "forward": "reverse",
    "reverse": "forward",
    "one_forward": "one_reverse",
    "one_reverse": "one_forward",
}
"""The way that a track goes in the source of a clip that plays it backward."""

_WINDOW = {"grade", "node", "window", "tracker", "components"}
"""What ``track.start`` takes of a track of a window of a grade."""

_EDITS = (
    _PLACING
    | _RETIMING
    | {
        "lift",
        "ripple_delete",
        "ripple_delete_range",
        "close_gap",
        "blade",
        "move",
        "insert_move",
        "trim",
        "roll",
        "slip",
        "slide",
        "add_transition",
        "set_transition",
        "remove_transition",
        "set_speed",
        "add_cue",
        "set_cue",
        "remove_cue",
        "cues_from",
        "add_track",
        "remove_track",
    }
)

_PHOTO_JOB_KINDS = (
    "merge", "flatten", "fill", "subject", "people", "object", "sky", "remove", "upscale",
    "analyze", "beauty", "skin", "blemishes", "upright",
)  # fmt: skip
"""The kinds of the jobs on photos (``PROTOCOL.md``, Jobs on photos)."""

_AI_SELECTIONS = ("subject", "people", "object", "sky")
"""The kinds of the jobs on photos that select by AI."""

_SHAPES = (
    "rect", "ellipse", "polygon", "wand", "range", "all", "none", "invert", "layer", "modify",
)  # fmt: skip
"""The kinds of the shapes that ``photo.select`` selects."""

_SELECT_MODES = ("replace", "add", "subtract", "intersect")
"""How ``photo.select`` puts what it selects together with the selection there is."""

_CELLS: dict[str, tuple[int, ...]] = {"rgba16f": (1,), "r8": (1, 4), "rg16f": (4,)}
"""The cells that a set of each format of the pixel store may be of: the first where none is
asked."""

_PHOTOS_PAGE = 100
"""The photos of a page of ``photos.list`` where no limit is given, as the engine's."""

_PHOTOS_MOST = 500
"""The photos of a page of ``photos.list`` at most."""

_LOOK_MOST = 2048
"""The most pixels that ``photo.look`` draws on a side."""

_UNMOVED = {"vertical": 0.0, "horizontal": 0.0, "rotate": 0.0, "scale": 1.0, "aspect": 0.0}
"""The Transform of the lens corrections that leaves the picture of a photo as it is."""


class Fake:
    """The engine: one project, its connections, and what a test makes it do.

    Attributes:
        refusals: The error that a method is answered with, instead of its result, as it is
            written into the answer.
        results: The result that a method is answered with, instead of its own.
        drop: A method at which the connection is closed instead of answered, once.
        huge: A method that is answered once with a line of ``huge_bytes``.
        anonymous: A method that is answered once with an error whose id is null, as the
            engine answers a line that it cannot read.
        then: What is done once right after a method is answered.
        gap: Whether the next change is told as if a revision had been missed.
        hold: How many of the next answers are held back, and sent the other way round.
        noise: Lines sent to a connection after its answer to hello.
        project_dir: The directory that hello names, if not the one of the project.
        headless: Whether hello says that it is headless; nothing, if ``None``.
        asked: Every method that was asked, in order.
        edits: Every edit of every transaction that was applied, as it was sent.
        clamped: The places that the next transaction is answered as clamped at.
        render_frames: How many frames a render writes, if not as many as its timeline lasts.
        render_end: How a render ends, unless it is cancelled: ``done`` or ``failed``.
        render_hold: Whether a render holds on after it begins, until it is cancelled.
        jobs: The state of each render, of each analysis of sound and of each track, by its job.
        sounds: What each ``audio.analyze``, ``audio.normalize`` and ``audio.level_match`` was
            asked, in order.
        sound_end: How an analysis of sound ends, unless it is cancelled: ``done`` or ``failed``.
        sound_hold: Whether an analysis of sound holds on after it begins, until it is cancelled.
        sound_found: What an analysis of sound that is done tells besides its job and state.
        track_starts: What each ``track.start`` was asked, in order.
        track_plans: What each track that began follows, and what it found, by its job.
        track_hold: Whether a track goes one frame each way and holds on there, until it is
            stopped.
        track_step: How much further to the right a pattern is found each frame from the one
            that it starts from, in widths of the picture.
        track_lost: The frame of the clip's keys at which a pattern is lost, by its place.
        planar_lost: The frames of the clip's keys at which the plane of a Planar Tracker is
            lost, and not written.
        planar_features: Whether the region of a Planar Tracker holds anything to follow: a
            track of one that does not fails with ``no_features``.
        stabilize_starts: What each ``track.stabilize`` was asked, in order.
        stabilize_lost: The frames of a clip's source at which a measure loses the picture.
        rendered: What each ``render.start`` was asked, in order.
        queue_jobs: The jobs of the render queue, as ``render.queue.list`` gives them. A job
            that renders writes a few bytes at its ``output`` and ends a moment later; the
            variables of the name of its file are filled simply (``{counter}`` is ``001``).
        queue_run: The jobs of the run of the queue that still wait.
        queue_end: How a job of the queue ends, unless the queue is stopped: ``done`` or
            ``failed``.
        queue_hold: Whether a job of the queue holds on once it renders, until the queue is
            stopped.
        queue_added: What each ``render.queue.add`` was asked, in order.
        user_presets: The render presets of the user's, as ``render.presets.list`` gives them
            after those of the studio (read from the file that the engine's tests keep).
        looked: What each ``scopes.statistics``, ``timeline.thumbnail``, ``luts.list`` and
            ``plugins.list`` was asked, in order.
        paged: What each ``project.summary``, ``timeline.clips`` and ``media.list`` was asked,
            in order, each with the name of its method.
        plugins: The plugins that read camera raw, as ``plugins.list`` lists them; none unless a
            test says.
        raw_media: The media that is camera raw, as ``raw.status`` tells each (``id``, ``state``,
            ``plugin``, and a ``message`` where it cannot be read); none unless a test says.
            ``raw.get`` answers ``raw`` of media that is among them, and what the project sets.
        sidecars: Whether the sidecars of camera raw are written, as ``raw.configure`` last set
            it; on, as the engine starts.
        prores_raw: Whether ProRes RAW is read, as ``raw.configure`` last set it; on, as the
            engine starts.
        exchanged: What each ``timeline.export`` and ``timeline.import`` was asked, in order,
            each with the name of its method.
        exchange_notes: The notes that an export and an import answer of what was not carried.
        exchange_beyond: The notes that an export answers of what no format exchanges.
        transactions: The operations and edits of every ``transaction.apply``, as they were sent.
        gestures: The ``gesture`` of every ``transaction.apply``, or ``None``, in order.
        measure: What ``scopes.statistics`` of a frame drawn off screen answers, from its
            params and the project; a grey frame unless a test says.
        photo_calls: What each method of photos and of inference was asked, in order, each
            with the name of its method.
        selection_bounds: The bounds of each selection that the fake made, by its hash:
            ``[x, y, width, height]`` in output pixels.
        photo_job_plans: Each job on a photo, by its id: its ``photo``, ``kind``, ``job``,
            ``name`` and the connection ``asking``; its state is in ``jobs``.
        photo_job_hold: Whether a job on a photo holds on once it has told that it reads, until
            it is cancelled.
        photo_job_failure: What a job on a photo that fails tells besides its job, photo, kind
            and outcome (``reason``, ``message``, ``result``); none, and the jobs are done.
        photo_job_results: The result that a job on a photo of a kind tells where it is done,
            by its kind, in place of the fake's own.
        analyses: What ``photo.analysis`` answers of a photo besides its id and ``analysed``
            (``faces``, ``people``, ``reshape``), by photo; none unless a test says.
        ai: What ``ai.models`` answers: no runtime that can run, and two models whose files
            are not pinned, unless a test says.
        video_calls: What each method of video AI was asked, in order, each with the name of
            its method.
        video_job_plans: Each video job, by its id: its ``job`` (its kind and its fields), its
            ``kind``, ``subject``, the client that asked it (``asker``), and how far it was told
            to be (``stage``, ``share``); its state is in ``jobs``.
        video_job_hold: Whether a video job holds on once it has told that it runs its model,
            until it is cancelled.
        video_job_failure: What a video job that fails tells besides its job, kind, subject and
            outcome (``reason``, ``message``, ``result``); none, and the jobs are done.
        video_job_results: The result that a video job of a kind tells where it is done, by its
            kind, in place of the fake's own.
        spoken: The words that ``transcribe`` hears in media, by its id, each as a transcript
            holds it (``start_us``, ``end_us``, ``text``, and ``joined`` or ``silence`` where
            they hold); "Hello world." in two words of a second where a test says nothing.
        transcripts: The transcripts that the fake keeps, by their digests, as the pixel store
            keeps them: those that its jobs and methods made, and those that a test put in.
        beats: The beats that the fake keeps, by their digests (``beats_us``, ``downbeats``).
        scenes: The probabilities of a cut of each source frame of media from its first, by its
            id, as ``scene_cuts`` made them or a test put them in.
        faces: The tracks of faces of the media of the project (``media``, ``track``, ``frame``,
            ``rect``, ``person``, ``manual``), as ``people`` found them or a test put them in.
        frame_faces: What ``face.detect`` finds at any frame of any clip: one face, unless a test
            says.
        ai_cache: The series of the cache of AI (``kind``, ``media``, ``bytes``, ``done``), as
            the video jobs made them or a test put them in.
    """

    def __init__(self, directory: Path, address: str) -> None:
        self.directory = directory
        self.address = address
        self.revision = 0
        self.project: dict[str, Any] = {
            "schema": 2,
            "next_id": 1,
            "bins": [],
            "media": [],
            "timelines": [],
        }
        self.steps: list[Step] = []
        self.undone: list[Step] = []
        self.connections: list[Connection] = []
        self.refusals: dict[str, dict[str, Any]] = {}
        self.results: dict[str, Any] = {}
        self.drop: str | None = None
        self.huge: str | None = None
        self.huge_bytes = LIMIT + 1
        self.anonymous: str | None = None
        self.then: dict[str, Callable[[], None]] = {}
        self.gap = False
        self.hold = 0
        self.noise: list[bytes] = []
        self.project_dir: str | None = None
        self.headless: bool | None = True
        # What hello tells of `features`; None leaves it out, as an engine before 0.2.0 did.
        self.features: int | None = 1
        self.asked: list[str] = []
        self.edits: list[dict[str, Any]] = []
        self.clamped: list[int] = []
        self.render_frames: int | None = None
        self.render_end = "done"
        self.render_hold = False
        self.jobs: dict[str, str] = {}
        self.films: dict[str, list[tuple[Path, str]]] = {}
        self.sounds: list[tuple[str, dict[str, Any]]] = []
        self.sound_end = "done"
        self.sound_hold = False
        self.sound_found: dict[str, Any] = {}
        # Syncs asked (method, params); a sync by sound that is held tells how far it is and
        # waits to be cancelled; what is told as not synced.
        self.syncs: list[tuple[str, dict[str, Any]]] = []
        self.sync_hold = False
        self.sync_unsynced: list[dict[str, Any]] = []
        self.track_starts: list[dict[str, Any]] = []
        self.track_plans: dict[str, dict[str, Any]] = {}
        self.track_hold = False
        self.track_step = 0.001
        self.track_lost: dict[int, int] = {}
        self.planar_lost: set[int] = set()
        self.planar_features = True
        self.stabilize_starts: list[dict[str, Any]] = []
        self.stabilize_lost: set[int] = set()
        self.standards: list[dict[str, Any]] = []
        self.rendered: list[dict[str, Any]] = []
        self.queue_jobs: list[dict[str, Any]] = []
        self.queue_next = 1
        self.queue_serial = 0
        self.queue_run: list[str] = []
        self.queue_renders = 0
        self.queue_end = "done"
        self.queue_hold = False
        self.queue_added: list[dict[str, Any]] = []
        self.studio_presets: list[dict[str, Any]] | None = None
        self.user_presets: list[dict[str, Any]] = []
        self.looked: list[tuple[str, dict[str, Any]]] = []
        self.paged: list[tuple[str, dict[str, Any]]] = []
        self.plugins: list[dict[str, Any]] = []
        self.raw_media: list[dict[str, Any]] = []
        self.sidecars = True
        self.prores_raw = True
        self.exchanged: list[tuple[str, dict[str, Any]]] = []
        self.exchange_notes: list[dict[str, Any]] = []
        self.exchange_beyond: list[dict[str, Any]] = []
        self.transactions: list[list[dict[str, Any]]] = []
        self.gestures: list[dict[str, Any] | None] = []
        self.gesture: tuple[str, int] | None = None
        self.measure: Callable[[dict[str, Any], dict[str, Any]], dict[str, Any]] = (
            lambda params, project: grey_frame(int(params.get("bins", 256)))
        )
        self.photo_calls: list[tuple[str, dict[str, Any]]] = []
        self.selection_bounds: dict[str, list[float]] = {}
        self.photo_job_plans: dict[str, dict[str, Any]] = {}
        self.photo_job_hold = False
        self.photo_job_failure: dict[str, Any] | None = None
        self.photo_job_results: dict[str, dict[str, Any]] = {}
        self.analyses: dict[str, dict[str, Any]] = {}
        self.ai: dict[str, Any] = _ai_models(directory / "ai")
        self.video_calls: list[tuple[str, dict[str, Any]]] = []
        self.video_job_plans: dict[str, dict[str, Any]] = {}
        self.video_job_hold = False
        self.video_job_failure: dict[str, Any] | None = None
        self.video_job_results: dict[str, dict[str, Any]] = {}
        self.spoken: dict[str, list[dict[str, Any]]] = {}
        self.transcripts: dict[str, dict[str, Any]] = {}
        self.beats: dict[str, dict[str, Any]] = {}
        self.scenes: dict[str, list[float]] = {}
        self.faces: list[dict[str, Any]] = []
        self.frame_faces: list[dict[str, Any]] = [{"rect": list(_FACE_RECT), "score": 0.9}]
        self.ai_cache: list[dict[str, Any]] = []
        self.last_left = time.monotonic()
        self.log: Callable[[dict[str, Any]], None] = lambda line: None

    @property
    def greeted(self) -> list["Connection"]:
        """The connections that said hello."""
        return [one for one in self.connections if one.client is not None]

    def tell(self, method: str, params: dict[str, Any]) -> None:
        """Send a notification to every connection that said hello."""
        for one in self.greeted:
            one.send({"jsonrpc": "2.0", "method": method, "params": params})

    def say(self, *lines: bytes) -> None:
        """Send lines as they are to every connection that said hello."""
        for one in self.greeted:
            for line in lines:
                cast("asyncio.Transport", one.transport).write(line + b"\n")

    def changed(self, by: str, done: list[dict[str, Any]], before: dict[str, Any]) -> None:
        """Make a revision of a change, and tell it."""
        self.revision += 2 if self.gap else 1
        self.gap = False
        self.steps.append(Step(before, copy.deepcopy(self.project), done, by))
        self.undone.clear()
        self._told(by, by, done)

    def change_by(self, client: str) -> None:
        """Add a timeline, as another client would."""
        before = copy.deepcopy(self.project)
        timeline: dict[str, Any] = {
            "id": "",
            "name": "Other",
            "rate": {"num": 25, "den": 1},
            "width": 1920,
            "height": 1080,
            "sample_rate": 48000,
            "tracks": [],
        }
        done, _, _ = self._applied([{"op": "add_timeline", "timeline": timeline}])
        self.changed(client, done, before)

    def _told(self, by: str, made_by: str, done: list[dict[str, Any]]) -> None:
        self.tell(
            "project.changed",
            {
                "revision": self.revision,
                "by": by,
                "made_by": made_by,
                "done": done,
                "next_id": self.project["next_id"],
            },
        )

    # The methods

    def hello(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        if asking.client is not None:
            raise RefusedError(-32600, "hello was said before")
        if params.get("protocol") != 2:
            raise RefusedError(
                -32600, "protocol 2 is spoken", {"reason": "protocol", "supported": [2]}
            )
        asking.client = str(params.get("client"))
        said: dict[str, Any] = {
            "engine": "0.1.0-fake",
            "protocol": 2,
            "revision": self.revision,
            "project": self.project_dir or str(self.directory),
            "pid": os.getpid(),
        }
        if self.headless is not None:
            said["headless"] = self.headless
        if self.features is not None:
            said["features"] = self.features
        return said

    def automation_playback(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Wire-only session flag. No fake DSP or project edits."""
        self.looked.append(("automation.playback", copy.deepcopy(params)))
        self.automation_playback_on = params["on"]
        return {"on": params["on"]}

    def automation_parameters(
        self, _asking: "Connection", params: dict[str, Any]
    ) -> dict[str, Any]:
        """Tests can inject a model catalogue through Fake.results; no second catalogue."""
        self.looked.append(("automation.parameters", copy.deepcopy(params)))
        return {"revision": self.revision, "of": copy.deepcopy(params["of"]), "parameters": []}

    def project_get(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return {
            "revision": self.revision,
            "next_id": self.project["next_id"],
            "project": copy.deepcopy(self.project),
        }

    # A project in short and by pages (``server/src/session/overview.rs``)

    def project_summary(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The project in short, as the engine tells it: ``counts.tracks`` in the order of the
        names of the kinds, a timeline's ``start_timecode`` only where it is not 00:00:00:00,
        ``markers`` of a timeline counted, and each track with ``enabled`` only where it is not
        and ``locked`` only where it is."""
        self.paged.append(("project.summary", copy.deepcopy(params)))
        if params:
            raise RefusedError(-32602, "project.summary takes no params")
        project = self.project
        kinds: dict[str, int] = {}
        clips = cues = marked = 0
        timelines: list[dict[str, Any]] = []
        for timeline in project["timelines"]:
            marked += len(timeline.get("markers") or [])
            rows: list[dict[str, Any]] = []
            for track in timeline["tracks"]:
                kind = str(track.get("kind"))
                kinds[kind] = kinds.get(kind, 0) + 1
                held = _held(track)
                if kind == "subtitle":
                    cues += len(held)
                else:
                    clips += len(held)
                    marked += sum(len(one.get("markers") or []) for one in held)
                row: dict[str, Any] = {
                    "id": track["id"],
                    "kind": kind,
                    "name": track.get("name", ""),
                    "cues" if kind == "subtitle" else "clips": len(held),
                }
                if held:
                    row["from"] = min(one["start"] for one in held)
                    row["to"] = max(one["start"] + one["length"] for one in held)
                if track.get("enabled") is False:
                    row["enabled"] = False
                if track.get("locked"):
                    row["locked"] = True
                rows.append(row)
            told: dict[str, Any] = {
                "id": timeline["id"],
                "name": timeline.get("name", ""),
                "rate": timeline.get("rate"),
                "width": timeline.get("width"),
                "height": timeline.get("height"),
                "frames": _duration(timeline),
            }
            start = cast("dict[str, Any] | None", timeline.get("start_timecode"))
            if start is not None and (start.get("frame", 0) or start.get("drop_frame")):
                told["start_timecode"] = copy.deepcopy(start)
            told["markers"] = len(timeline.get("markers") or [])
            told["tracks"] = rows
            timelines.append(told)
        bins: list[dict[str, Any]] = project["bins"]
        media: list[dict[str, Any]] = project["media"]
        return {
            "revision": self.revision,
            "counts": {
                "timelines": len(timelines),
                "tracks": dict(sorted(kinds.items())),
                "clips": clips,
                "cues": cues,
                "media": len(media),
                "bins": len(bins),
                "markers": marked,
                "groups": len(project.get("groups", [])),
            },
            "timelines": timelines,
            "bins": [
                {
                    "id": one["id"],
                    "name": one["name"],
                    "parent": one.get("parent"),
                    "media": sum(1 for item in media if item.get("bin") == one["id"]),
                    "bins": sum(1 for other in bins if other.get("parent") == one["id"]),
                }
                for one in bins
            ],
            "media_outside_bins": sum(1 for item in media if item.get("bin") is None),
        }

    def timeline_clips(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """A page of the clips and the cues of a timeline, as the engine answers it: in the order
        of its tracks, each with its ``track`` and no word of whether it is a clip or a cue; the
        refusals name what is not there and nothing of what is."""
        self.paged.append(("timeline.clips", copy.deepcopy(params)))
        _paging_checked(params, {"timeline", "track", "range", "search", "offset", "limit"})
        wanted = str(params.get("timeline"))
        timeline = next((one for one in self.project["timelines"] if one["id"] == wanted), None)
        if timeline is None:
            message = f"there is no timeline {wanted} in the project"
            raise RefusedError(-32602, message, {"reason": "missing", "timeline": wanted})
        tracks: list[dict[str, Any]] = timeline["tracks"]
        track = params.get("track")
        if track is not None and not any(one["id"] == track for one in tracks):
            message = f"there is no track {track} on timeline {wanted}"
            raise RefusedError(
                -32602, message, {"reason": "missing", "timeline": wanted, "track": track}
            )
        frames = cast("dict[str, int] | None", params.get("range"))
        if frames is not None and not 0 <= frames["from"] < frames["to"]:
            raise RefusedError(-32602, "range is timeline frames {from, to}")
        needle = _needle(params)
        names = {str(item["id"]): str(item.get("name", "")) for item in self.project["media"]}
        found: list[dict[str, Any]] = []
        for one in tracks:
            if track is not None and one["id"] != track:
                continue
            for row in _held(one):
                if frames is not None and not (
                    row["start"] < frames["to"] and row["start"] + row["length"] > frames["from"]
                ):
                    continue
                source = cast("dict[str, Any]", row.get("source") or {})
                if one["kind"] == "subtitle":
                    said = [row.get("text")]
                else:
                    said = [row.get("name"), names.get(str(source.get("media")))]
                if needle is None or any(
                    isinstance(name, str) and needle in name.lower() for name in said
                ):
                    found.append({**copy.deepcopy(row), "track": one["id"]})
        return {"revision": self.revision, **_page(found, params, "clips")}

    def media_list(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """A page of the media of the project, as the engine answers it: ``bin`` the media
        directly in it, ``root`` those in none; ``search`` by name or path."""
        self.paged.append(("media.list", copy.deepcopy(params)))
        _paging_checked(params, {"bin", "search", "smart_bin", "offset", "limit"})
        held = params.get("bin")
        bins: list[dict[str, Any]] = self.project["bins"]
        if held not in (None, "root") and not any(one["id"] == held for one in bins):
            message = f"there is no bin {held} in the project; root is the media in no bin"
            raise RefusedError(-32602, message, {"reason": "missing", "bin": held})
        members: set[str] | None = None
        if "smart_bin" in params:
            listed = self.smart_bins_members(_asking, {})
            collections = cast("list[dict[str, Any]]", [*listed["bins"], *listed["auto"]])
            chosen = next((one for one in collections if one["id"] == params["smart_bin"]), None)
            if chosen is None:
                raise RefusedError(
                    -32602,
                    "no such smart bin",
                    {"reason": "missing", "smart_bin": params["smart_bin"]},
                )
            members = set(cast("list[str]", chosen["media"]))
        needle = _needle(params)
        found = [
            copy.deepcopy(item)
            for item in self.project["media"]
            if (held is None or (item.get("bin") or "root") == held)
            and (members is None or item["id"] in members)
            and (
                needle is None
                or any(needle in str(item.get(key, "")).lower() for key in ("name", "path"))
            )
        ]
        return {"revision": self.revision, **_page(found, params, "media")}

    def transaction_apply(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        given = cast("dict[str, Any] | None", params.get("gesture"))
        self.gestures.append(copy.deepcopy(given))
        key = None if given is None else f"{id(asking)}:{given['id']}"
        going = self.gesture is not None and key == self.gesture[0]
        if going and self.steps and self.gesture is not None:
            fresh = self.gesture[1] <= params.get("revision", self.revision) <= self.revision
        else:
            fresh = params.get("revision", self.revision) == self.revision
        if not fresh:
            if given is not None and given.get("end"):
                self.gesture = None
            raise RefusedError(-32001, "the project changed", {"reason": "stale_revision"})
        if not going:
            self.gesture = None
        ops = cast("list[dict[str, Any]]", params.get("ops") or [])
        self.transactions.append(copy.deepcopy(ops))
        if not ops:
            message = "the transaction has no operations"
            raise RefusedError(-32001, message, {"reason": "empty", "message": message})
        before = copy.deepcopy(self.project)
        try:
            done, names, clamped = self._applied(copy.deepcopy(ops))
        except RefusedError:
            self.project = before
            if given is not None and given.get("end"):
                self.gesture = None
            raise
        self.edits.extend(copy.deepcopy(op) for op in ops if "edit" in op)
        if going and self.gesture is not None:
            step = self.steps[-1]
            self.revision += 1
            self.steps[-1] = Step(
                step.before, copy.deepcopy(self.project), step.done + done, step.made_by
            )
            self._told(str(asking.client), str(asking.client), done)
        else:
            self.changed(str(asking.client), done, before)
            if key is not None:
                self.gesture = (key, self.revision - 1)
        if given is not None and given.get("end"):
            self.gesture = None
            last = self.steps[-1]
            if _same_project(last.before, self.project):
                self.steps.pop()
        return {
            "revision": self.revision,
            "done": done,
            "next_id": self.project["next_id"],
            "names": names,
            "clamped": clamped,
        }

    def history_undo(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        self._revision_held(params)
        self.gesture = None
        return self._stepped(asking, self.steps, self.undone, back=True)

    def history_redo(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        self._revision_held(params)
        self.gesture = None
        return self._stepped(asking, self.undone, self.steps, back=False)

    def media_import(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        items = self.media_inspect(asking, params)["media"]
        ops: list[dict[str, Any]] = [{"op": "add_media", "media": item} for item in items]
        bin = params.get("bin")
        if bin is not None and not any(one["id"] == bin for one in self.project["bins"]):
            raise RefusedError(-32001, "no such bin", {"reason": "missing"})
        for op in ops:
            op["media"]["bin"] = bin
        before = copy.deepcopy(self.project)
        done, _, _ = self._applied(ops)
        self.changed(str(asking.client), done, before)
        return {
            "revision": self.revision,
            "added": [one["media"]["id"] for one in done],
            "next_id": self.project["next_id"],
        }

    def media_inspect(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        paths = cast("list[str]", params.get("paths") or [])
        for index, path in enumerate(paths):
            if not Path(path).is_absolute():
                raise RefusedError(
                    -32602,
                    f"media.import takes absolute paths, and {path} is not one",
                    {"index": index, "path": path, "reason": "relative"},
                )
        for path in paths:
            if not Path(path).is_file():
                message = "it cannot be read: no such file"
                raise RefusedError(
                    -32002,
                    f"a file cannot be read: {path}: {message}",
                    {"path": path, "reason": "not_found", "message": message},
                )
        return {"media": [_media(Path(path)) for path in paths]}

    def _stepped(
        self, asking: "Connection", taken: list["Step"], given: list["Step"], *, back: bool
    ) -> dict[str, Any]:
        if not taken:
            return {"revision": self.revision, "done": None}
        step = taken.pop()
        given.append(step)
        next_id = self.project["next_id"]
        self.project = copy.deepcopy(step.before if back else step.after)
        self.project["next_id"] = next_id
        undone = [{"op": "undo", "of": one} for one in reversed(step.done)] if back else step.done
        self.revision += 1
        self._told(str(asking.client), step.made_by, undone)
        return {"revision": self.revision, "done": undone, "next_id": next_id}

    def timeline_duration(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        timeline = self._timeline(str(params.get("timeline")), 0, code=-32602)
        return {"frames": _duration(timeline)}

    def render_files(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The files that ``render.start`` would write: none is written, and none looked for."""
        return {"files": self._files(params), "revision": self.revision}

    def _files(self, params: dict[str, Any]) -> list[str]:
        """The files of an export with ``params``, as ``render.files`` answers them."""
        path, timeline, films = self._render_plan(params, dry=True)
        files = [film for film, _ in films] or [path]
        chosen = cast("list[str]", params.get("subtitle_tracks") or [])
        ways = cast("list[str]", params.get("subtitle_formats", ["srt"]))
        named = [one for one in timeline["tracks"] if one["id"] in chosen]
        for way in (way for way in ways if way in ("srt", "vtt")):
            for track in named:
                label = track.get("language") or track.get("name") or track["id"]
                leaf = f"{path.stem}.{way}" if len(named) == 1 else f"{path.stem}.{label}.{way}"
                files.append(path.with_name(leaf))
        return [str(file) for file in files]

    def render_start(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        self.rendered.append(copy.deepcopy(params))
        if self.queue_run or any(job["status"] == "rendering" for job in self.queue_jobs):
            busy = {"reason": "busy", "queue": True}
            raise RefusedError(-32001, "the render queue is rendering", busy)
        path, timeline, films = self._render_plan(params, dry=False)
        job = f"r{len(self.rendered)}"
        frames = self.render_frames if self.render_frames is not None else _duration(timeline)
        self.jobs[job] = "running"
        if films:
            self.films[job] = films
        asyncio.get_running_loop().call_soon(self._progress, job, path, frames, 0)
        return {"job": job}

    def _render_plan(
        self, params: dict[str, Any], *, dry: bool
    ) -> tuple[Path, dict[str, Any], list[tuple[Path, str]]]:
        """Check an export as the engine checks it: its file, its timeline, and of an export of
        each clip as a file of its own the film of each clip with its clip. Where ``dry``, no
        file that is there is in the way (``render.files``)."""
        timeline = self._timeline(str(params.get("timeline")), 0, code=-32602)
        if params.get("revision", self.revision) != self.revision:
            told = {"reason": "stale_revision", "expected": params["revision"]}
            raise RefusedError(-32001, "the project changed", {**told, "actual": self.revision})
        path = Path(str(params.get("path")))
        if not path.is_absolute():
            message = f"render.start takes an absolute path, and {path} is not one"
            raise RefusedError(-32602, message, {"path": str(path), "reason": "relative"})
        clipped = params.get("mode", "single") == "clips"
        if not dry and not clipped and path.exists() and not params.get("replace"):
            message = f"{path} is there already"
            raise RefusedError(-32002, message, {"path": str(path), "reason": "exists"})
        if "subtitles" in params:
            raise RefusedError(-32602, "render.start takes no subtitles", {"reason": "params"})
        alone = "video" in params
        if alone and (params["video"] is not None or {"codec", "quality"} & set(params)):
            message = "the sound alone is rendered with video null, and no codec or quality"
            raise RefusedError(-32602, message, {"reason": "params"})
        audio: object = params.get("audio", {})
        if not isinstance(audio, dict) or set(cast("dict[str, Any]", audio)) - _AUDIO_FIELDS:
            message = "render.start: audio is not as it is taken"
            raise RefusedError(-32602, message, {"reason": "params"})
        if alone and _PICTURE_FIELDS & set(params):
            message = "the sound alone takes nothing of a picture"
            raise RefusedError(-32602, message, {"reason": "params"})
        profile: object = params.get("profile")
        codec = str(params.get("codec"))
        of_codec = _PRORES_PROFILES if codec == "prores" else _CODED_PROFILES.get(codec, ())
        if profile is not None and profile not in of_codec:
            message = f"profile: {profile} is no profile of {codec}"
            raise RefusedError(-32602, message, {"reason": "profile"})
        size: object = params.get("size")
        if size is not None:
            sides = cast("dict[str, Any]", size) if isinstance(size, dict) else {}
            if (
                set(sides) - {"width", "height", "scaling"}
                or not _even_side(sides.get("width"))
                or not _even_side(sides.get("height"))
                or sides.get("scaling", "fit") not in ("fit", "fill", "stretch")
            ):
                message = "size: a picture is written with an even width and height"
                raise RefusedError(-32602, message, {"reason": "size"})
        if params.get("bitrate") is not None and codec in ("prores", "dnxhr"):
            message = "bitrate: prores and dnxhr take none"
            raise RefusedError(-32602, message, {"reason": "video_bitrate"})
        if not isinstance(params.get("alpha", False), bool):
            raise RefusedError(-32602, "render.start: alpha is true or false")
        if params.get("alpha") and profile not in ("4444", "4444xq"):
            message = "alpha is exported as prores of the profile 4444 or 4444xq"
            raise RefusedError(-32602, message, {"reason": "alpha"})
        if "hdr" in params:
            refused = _hdr_refusal(params["hdr"], codec, path, alone)
            if refused is not None:
                reason, field = refused
                why = {"reason": reason}
                if reason != "params":
                    why["field"] = field
                raise RefusedError(-32602, f"hdr: {field} is not as it is taken", why)
        formats: object = params.get("subtitle_formats", ["srt"])
        ways = cast("list[object]", formats) if isinstance(formats, list) else []
        if (
            not ways
            or len(set(map(str, ways))) != len(ways)
            or any(way not in ("srt", "vtt", "embedded", "burned") for way in ways)
            or ("embedded" in ways and (alone or path.suffix.lower() not in (".mp4", ".mov")))
            or ("burned" in ways and alone)
        ):
            message = "subtitle_formats: srt, vtt, embedded or burned, each once"
            raise RefusedError(-32602, message, {"reason": "subtitle_format"})
        rate: object = params.get("rate")
        if rate is not None or "rate_conversion" in params:
            parts = cast("dict[str, Any]", rate) if isinstance(rate, dict) else {}
            num, den = parts.get("num"), parts.get("den")
            if (
                set(parts) != {"num", "den"}
                or type(num) is not int
                or type(den) is not int
                or den < 1
                or not den <= num <= 240 * den
                or params.get("rate_conversion", "nearest") not in ("nearest", "blend", "flow")
            ):
                message = "rate: 1 to 240 frames a second, converted by nearest, blend or flow"
                raise RefusedError(-32602, message, {"reason": "frame_rate"})
        burn: object = params.get("burn_in", {})
        marks = cast("dict[str, Any]", burn) if isinstance(burn, dict) else {"": None}
        mark: object = marks.get("watermark", {"text": ""})
        data: object = marks.get("data", {"frame": True})
        parts_of_data = {"timecode", "source_timecode", "clip_name", "frame", "text"}
        if (
            set(marks) - {"watermark", "data"}
            or not isinstance(mark, dict)
            or len({"image", "text"} & set(cast("dict[str, Any]", mark))) != 1
            or not isinstance(data, dict)
            or not any(cast("dict[str, Any]", data).get(part) for part in parts_of_data)
            or (params.get("alpha") and marks)
        ):
            message = "burn_in: a watermark of a picture or a text, and data with a part"
            raise RefusedError(-32602, message, {"reason": "burn_in"})
        chosen = cast("list[str]", params.get("subtitle_tracks") or [])
        subtitles = {one["id"] for one in timeline["tracks"] if one["kind"] == "subtitle"}
        for at, track in enumerate(chosen):
            if track not in subtitles or track in chosen[:at]:
                message = f"subtitle_tracks: track {track} is not one subtitle track to write"
                raise RefusedError(-32602, message, {"reason": "subtitle_track", "track": track})
        if params.get("mode", "single") not in ("single", "clips"):
            raise RefusedError(-32602, "mode: single or clips", {"reason": "params"})
        if not clipped and "clips" in params:
            message = "clips: which clips are rendered goes with mode clips"
            raise RefusedError(-32602, message, {"reason": "clips"})
        if clipped and (alone or chosen):
            message = "mode clips renders the picture of each clip, without subtitles"
            raise RefusedError(-32602, message, {"reason": "clips"})
        films = self._films(path, timeline, params) if clipped else []
        for film, _ in films:
            if not dry and film.exists() and not params.get("replace"):
                message = f"{film} is there already"
                raise RefusedError(-32002, message, {"path": str(film), "reason": "exists"})
        return path, timeline, films

    def _films(
        self, path: Path, timeline: dict[str, Any], params: dict[str, Any]
    ) -> list[tuple[Path, str]]:
        """The film of each clip of an export of each clip as a file of its own, with its clip:
        the clips that are on of the tracks of picture named (of the lowest where none is) that
        the frames rendered reach, in the order of their start, each named by the pattern."""
        asked: object = params.get("clips", {})
        clips = cast("dict[str, Any]", asked) if isinstance(asked, dict) else {"": None}
        pictured = [one["id"] for one in timeline["tracks"] if one["kind"] == "video"]
        given: object = clips.get("tracks", pictured[:1])
        # None where the tracks are no list, which is refused below.
        tracks = (
            [str(one) for one in cast("list[object]", given)] if isinstance(given, list) else None
        )
        handles: object = clips.get("handles", 0)
        pattern: object = clips.get("name", "{stem}_{index}")
        parts = pattern.replace("}", "{").split("{")[1::2] if isinstance(pattern, str) else [""]
        refused = RefusedError(
            -32602,
            "clips: tracks of picture, handles of 0 to 1000 frames, a name, and a clip",
            {"reason": "clips"},
        )
        if (
            set(clips) - {"tracks", "handles", "name"}
            or tracks is None
            or any(track not in pictured for track in tracks)
            or len(set(tracks)) != len(tracks)
            or type(handles) is not int
            or not 0 <= handles <= 1000
            or not pattern
            or any(part not in _CLIP_NAME_PARTS for part in parts)
            or "/" in str(pattern)
            or "\\" in str(pattern)
        ):
            raise refused
        frames = cast("dict[str, int]", params.get("range") or {})
        first, last = frames.get("from", 0), frames.get("to", _duration(timeline))
        found = [
            (clip["start"], order, track, clip["id"])
            for order, track in enumerate(tracks)
            for one in timeline["tracks"]
            if one["id"] == track
            for clip in one.get("clips", [])
            if clip.get("enabled", True)
            and clip["start"] < last
            and clip["start"] + clip["length"] > first
        ]
        if not found:
            raise refused
        films: list[tuple[Path, str]] = []
        for index, (_, _, track, clip) in enumerate(sorted(found), start=1):
            name = (
                str(pattern)
                .replace("{stem}", path.stem)
                .replace("{index}", f"{index:03}")
                .replace("{clip}", clip)
                .replace("{reel}", "")
                .replace("{track}", track)
            )
            films.append((path.with_name(f"{name or 'clip'}{path.suffix}"), clip))
        return films

    def scopes_statistics(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The figures of a grey frame of 4 x 2, as a monitor of the desktop's engine shows it."""
        self.looked.append(("scopes.statistics", copy.deepcopy(params)))
        if "timeline" in params:
            said = self.measure(copy.deepcopy(params), copy.deepcopy(self.project))
            said.update(timeline=params["timeline"], frame=params["frame"])
            if "node" in params:
                said["node"] = {
                    "grade": params["grade"],
                    "node": params["node"],
                    "at": params.get("at", "output"),
                }
            if "fusion" in params:
                # The picture of one node of a composition, as the Fusion view shows it.
                said["fusion"] = {**params["fusion"], "shown": True}
            return said
        if self.headless is not False:
            raise RefusedError(-32601, "there is no method scopes.statistics in a headless engine")
        bins = params.get("bins", 256)
        grey = 128 / 255
        channel = {"min": grey, "max": grey, "mean": grey}
        level = round(grey * (bins - 1))
        counts = [8 if each == level else 0 for each in range(bins)]
        names = ("red", "green", "blue", "luma")
        return {
            "view": params["view"],
            "frame": 12,
            "width": 4,
            "height": 2,
            "samples": 8,
            **dict.fromkeys(names, channel),
            "chroma": {
                "centroid": [0.0, 0.0],
                "spread": [0.0, 0.0],
                "radius": 0.0,
                "saturation": 0.0,
                "hue": 0.0,
            },
            "percentiles": {name: {"1": grey, "50": grey, "99": grey} for name in names},
            "histogram": {"bins": bins, **dict.fromkeys(names, counts)},
        }

    def render_hdr_preview(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """What an export of PQ would say of the light of a frame: the same of every frame.

        The fake measures nothing and makes no curve: the statistics are of one frame of a film
        mastered for 1000 nits, each display asked for has a straight line from black to its
        most as its curve, and a set given is told with that line too. What the engine refuses
        of the request itself is refused (a timeline or a frame that is not there, a height, a
        number of points or displays beyond what is taken); of a set, only a code that its
        field does not hold is said wrong, by its path. The output of the project is taken to
        be of PQ, as the fake takes it for ``render.start``.
        """
        self.looked.append(("render.hdr.preview", copy.deepcopy(params)))
        named, frame = params.get("timeline"), params.get("frame")
        timeline = next((one for one in self.project["timelines"] if one["id"] == named), None)
        if timeline is None:
            told = {"reason": "missing", "timeline": named}
            raise RefusedError(-32602, f"there is no timeline {named} in the project", told)
        if type(frame) is not int:
            raise RefusedError(-32602, "render.hdr.preview takes a frame", {"reason": "params"})
        if not 0 <= frame < _duration(timeline):
            message = f"the timeline has no frame {frame}"
            raise RefusedError(-32602, message, {"reason": "out_of_range", "frame": frame})
        height, points = params.get("height", 270), params.get("points", 65)
        targets = cast("list[float]", params.get("targets") or [])
        for reason, fits in (
            ("height", _whole(height, 16, 2160)),
            ("points", _whole(points, 2, 257)),
            ("targets", len(targets) <= 4),
        ):
            if not fits:
                message = f"render.hdr.preview: {reason} is beyond what is taken"
                raise RefusedError(-32602, message, {"reason": reason})
        hdr = cast("dict[str, Any]", params.get("hdr") or {})
        vivid = cast("dict[str, Any]", hdr.get("vivid") or {})

        def level(code: int, nits: float) -> dict[str, Any]:
            return {"code": code, "pq": round(code / 4095, 6), "nits": nits}

        def line(pq: float, nits: float) -> list[dict[str, Any]]:
            """A straight line from black to a display's most: no curve of the standard."""
            return [
                {"in": 0.0, "out": 0.0, "in_nits": 0.0, "out_nits": 0.0},
                {"in": pq, "out": pq, "in_nits": nits, "out_nits": nits},
            ]

        base = {"m_p": 6144, "m_m": 24, "m_a": 924, "m_b": 0, "m_n": 10, "k1": 1, "k2": 1}
        base.update({"k3": 1, "delta_mode": 0, "delta": 0})
        # The code of a display of 500 nits is 2771: other displays are told by that scale.
        references = [
            {
                "target": round(2771 * nits / 500),
                "target_nits": nits,
                "max_lum": {"pq": 0.6766, "nits": nits},
                "base": dict(base),
                "points": line(0.6766, nits),
            }
            for nits in targets or cast("list[float]", vivid.get("targets") or [])
        ]
        faults: list[dict[str, Any]] = []
        sets: list[dict[str, Any]] = []
        for index, one in enumerate(cast("list[dict[str, Any]]", vivid.get("sets") or [])):
            wrong = [
                {
                    "field": f"sets[{index}].base.{field}",
                    "reason": "range",
                    "message": f"base_param_{field} is {code}: its {bits} bits hold less",
                }
                for field, bits in (("m_p", 14), ("m_m", 6), ("m_a", 10), ("m_b", 10), ("m_n", 6))
                if (code := cast("dict[str, Any]", one.get("base") or {}).get(field, 0)) >> bits
            ]
            faults.extend(wrong)
            told_set: dict[str, Any] = {"target": one.get("target"), "faults": wrong}
            told_set["sdr"] = one.get("target") == 2080
            if not wrong and not told_set["sdr"]:
                told_set["points"] = line(0.6766, 500.0)
            sets.append(told_set)
        statistics = {
            "minimum": level(88, 0.01),
            "average": level(2327, 180.0),
            "variance": {"code": 1066, "pq": round(1066 / 4095, 6)},
            "maximum": level(3079, 1000.6),
        }
        scene: dict[str, Any] = {"index": 0, "from": 0, "to": _duration(timeline)}
        if params.get("scene") is True:
            scene.update(statistics=statistics, drawn=min(_duration(timeline), 240))
        by_scene = params.get("scene") is True and vivid.get("statistics") == "scene"
        return {
            "timeline": named,
            "frame": frame,
            "width": round(cast("int", height) * 16 / 9),
            "height": height,
            "mastering_nits": 1000.0,
            "light": {"max": 1000.6, "average": 180.0},
            "statistics": statistics,
            "scene": scene,
            "basis": "scene" if by_scene else "frame",
            "axis": [{"nits": 100.0, "pq": 0.508078}, {"nits": 1000.0, "pq": 0.751827}],
            "references": references,
            "sets": sets,
            "faults": faults,
            "valid": not faults,
        }

    def timeline_thumbnail(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """A frame of a timeline as an opaque PNG, every pixel the grey of its number (mod 256).

        It is ``height`` high (90 unless asked, no higher than the timeline) and as wide as the
        timeline's aspect makes it; with ``clip``, only of a clip that is on and covers the frame.
        Refused as the engine refuses it.
        """
        self.looked.append(("timeline.thumbnail", copy.deepcopy(params)))
        named, frame = params.get("timeline"), params.get("frame")
        timeline = next((one for one in self.project["timelines"] if one["id"] == named), None)
        if timeline is None:
            raise RefusedError(-32602, f"there is no timeline {named}", {"reason": "timeline"})
        height = params.get("height", 90)
        if type(height) is not int or not 1 <= height <= 270:
            message = f"a thumbnail is from 1 to 270 pixels high, not {height}"
            raise RefusedError(-32602, message, {"reason": "height"})
        if type(frame) is not int:
            raise RefusedError(-32602, "timeline.thumbnail takes a frame", {"reason": "params"})
        clip = params.get("clip")
        if clip is not None and not any(
            one["id"] == clip
            and one.get("enabled", True)
            and one["start"] <= frame < one["start"] + one["length"]
            for track in timeline["tracks"]
            for one in track.get("clips", [])
        ):
            message = f"clip {clip} is not seen at frame {frame} of the timeline"
            raise RefusedError(-32602, message, {"reason": "clip"})
        high = min(height, timeline["height"])
        wide = max(round(timeline["width"] * high / timeline["height"]), 1)
        png = base64.b64encode(png_of_grey(wide, high, frame % 256)).decode()
        return {"width": wide, "height": high, "png": png, "frame": frame}

    def timeline_export(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """A timeline written as a file of a few lines, which :meth:`timeline_import` reads.

        Whatever the format, the file is the title of the timeline and the files of the media
        that its clips show, as an EDL names them; with ``luts``, a cube of one line for each
        clip of picture whose grade has a node.
        """
        self.exchanged.append(("timeline.export", copy.deepcopy(params)))
        wanted = str(params.get("timeline"))
        found = next((one for one in self.project["timelines"] if one["id"] == wanted), None)
        if found is None:
            message = f"there is no timeline {wanted}"
            raise RefusedError(-32602, message, {"reason": "timeline", "timeline": wanted})
        written = str(params.get("format"))
        if written not in _EXCHANGE_FORMATS:
            raise RefusedError(-32602, f"timeline.export takes no format {written}")
        pictures = [track for track in found["tracks"] if track.get("kind") == "video"]
        chosen = params.get("track")
        if written in ("edl", "cdl", "ccc") and chosen is None and not pictures:
            message = "the timeline has no track of picture"
            raise RefusedError(-32602, message, {"reason": "track", "timeline": wanted})
        if chosen is not None:
            pictures = [track for track in pictures if track["id"] == chosen]
            if not pictures:
                message = f"the track {chosen} is not a track of picture"
                raise RefusedError(-32602, message, {"reason": "edl", "timeline": wanted})
        elif written in ("edl", "cdl", "ccc"):
            pictures = pictures[:1]
        shown = {
            clip["source"]["media"]
            for track in found["tracks"]
            for clip in track.get("clips", [])
            if clip.get("source", {}).get("kind") == "media"
        }
        files = [item["path"] for item in self.project["media"] if item["id"] in shown]
        text = f"TITLE: {found['name']}\n" + "".join(f"* SOURCE FILE: {file}\n" for file in files)
        result: dict[str, Any] = {
            "notes": copy.deepcopy(self.exchange_notes),
            "beyond": copy.deepcopy(self.exchange_beyond),
        }
        luts = cast("dict[str, Any] | None", params.get("luts"))
        if luts is not None:
            folder = Path(str(luts.get("folder")))
            if not folder.is_dir():
                told = {"reason": "not_a_folder", "path": str(folder)}
                raise RefusedError(-32602, f"{folder} is not a folder", told)
            cubes: list[dict[str, Any]] = []
            plain = _safe_name(found["name"])
            for track in pictures:
                for clip in track.get("clips", []):
                    grade = cast("dict[str, Any]", clip.get("grade") or {})
                    if not grade.get("nodes"):
                        continue
                    cube = folder / f"{plain}.{_safe_name(clip['id'])}.cube"
                    cubes.append({"track": track["id"], "clip": clip["id"], "path": str(cube)})
            # A cube that is there is written over only with the replace of luts, and else
            # nothing is written at all.
            there = [cube["path"] for cube in cubes if Path(cube["path"]).exists()]
            if there and not luts.get("replace"):
                told = {"reason": "luts_exist", "files": there, "of": len(cubes)}
                message = f"{len(there)} of the {len(cubes)} LUTs of this export are there already"
                raise RefusedError(-32001, message, told)
            for cube in cubes:
                Path(cube["path"]).write_text("LUT_3D_SIZE 33\n", encoding="utf-8")
            result["luts"] = cubes
        if params.get("path") is None:
            result["text"] = text
            return result
        file = Path(str(params["path"]))
        if not file.is_absolute():
            told = {"reason": "relative", "path": str(file)}
            raise RefusedError(-32602, f"the path {file} is not absolute", told)
        if file.exists() and not params.get("replace"):
            raise RefusedError(-32001, f"{file} is there", {"reason": "exists", "path": str(file)})
        file.write_text(text, encoding="utf-8")
        result["path"] = str(file)
        return result

    def timeline_import(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """A timeline of a file added to the project, with the media that the file names.

        The file is read as :meth:`timeline_export` writes one, whatever its format: its
        ``TITLE`` is the name of the timeline, each ``SOURCE FILE`` a file of media, and each
        ``*ASC_SOP`` the CDL of a clip. A file of media that the project has not is added
        where it is there, and is offline, with a clip left out, where it is not. The timeline
        that is added is empty: the fake puts no clips, and names the clips of the CDLs
        ``c1``, ``c2``, in the order of the file.
        """
        self.exchanged.append(("timeline.import", copy.deepcopy(params)))
        file = Path(str(params.get("path")))
        if not file.is_absolute():
            told = {"reason": "relative", "path": str(file)}
            raise RefusedError(-32602, f"the path {file} is not absolute", told)
        ending = file.suffix[1:].lower()
        source = str(params.get("format") or {"fcpxmld": "fcpxml"}.get(ending, ending))
        if source not in ("otio", "otioz", "edl", "fcpxml"):
            message = f"{file} is not named as a timeline is: say its format"
            raise RefusedError(-32602, message, {"reason": "format", "path": str(file)})
        if "name" in params and not str(params["name"]).strip():
            raise RefusedError(-32602, "the name of the timeline is empty", {"reason": "name"})
        try:
            lines = file.read_text(encoding="utf-8").splitlines()
        except (OSError, ValueError) as error:
            told = {"reason": "read", "path": str(file), "message": str(error)}
            raise RefusedError(-32002, f"{file} cannot be read: {error}", told) from None
        titles = [
            line.removeprefix("TITLE:").strip() for line in lines if line.startswith("TITLE:")
        ]
        if not titles:
            message = f"{file} cannot be read as a timeline: it has no title"
            told = {"reason": "not_a_timeline", "path": str(file), "message": "it has no title"}
            raise RefusedError(-32002, message, told)
        title = str(params["name"]).strip() if "name" in params else titles[0]
        named = [
            line.removeprefix("* SOURCE FILE:").strip()
            for line in lines
            if line.startswith("* SOURCE FILE:")
        ]
        had = {item["path"] for item in self.project["media"]}
        fresh = [one for one in dict.fromkeys(named) if one not in had]
        notes = copy.deepcopy(self.exchange_notes)
        if params.get("dry"):
            return {"name": title, "media": fresh, "notes": notes}
        ops: list[dict[str, Any]] = []
        offline: list[dict[str, Any]] = []
        left_out: list[dict[str, Any]] = []
        for index, one in enumerate(fresh):
            if Path(one).is_file():
                item = self.media_inspect(asking, {"paths": [one]})["media"][0]
                ops.append({"op": "add_media", "media": {**item, "bin": None}})
                continue
            label = Path(one).name
            offline.append({"id": f"m{index + 1}", "name": label, "path": one, "reel": None})
            left_out.append(
                {"track": "V1", "at": 0, "length": 25, "clip": f"c{index + 1}", "name": label}
            )
        firsts = [one["rate"] for one in self.project["timelines"][:1]]
        rate = params.get("rate") or (firsts[0] if firsts else {"num": 24, "den": 1})
        timeline: dict[str, Any] = {
            "id": "$timeline",
            "name": title,
            "rate": copy.deepcopy(rate),
            "width": 1920,
            "height": 1080,
            "sample_rate": 48000,
            "tracks": [],
        }
        if params.get("start") is not None:
            timeline["start_timecode"] = {"frame": int(params["start"]), "drop_frame": False}
        ops.append({"op": "add_timeline", "timeline": timeline})
        if params.get("revision", self.revision) != self.revision:
            raise RefusedError(-32001, "the project changed", {"reason": "stale_revision"})
        before = copy.deepcopy(self.project)
        done, names, clamped = self._applied(ops)
        self.changed(str(asking.client), done, before)
        applied = params.get("cdl") == "apply"
        graded = [line for line in lines if line.startswith("*ASC_SOP")]
        unit = {"slope": [1, 1, 1], "offset": [0, 0, 0], "power": [1, 1, 1], "saturation": 1}
        return {
            "revision": self.revision,
            "done": done,
            "next_id": self.project["next_id"],
            "names": names,
            "clamped": clamped,
            "timeline": names.get("$timeline"),
            "notes": notes,
            "beside": {"offline": offline, "left_out": left_out},
            "cdls": [
                {"clip": f"c{index + 1}", "cdl": dict(unit), "applied": applied}
                for index in range(len(graded))
            ],
            "cdl_references": [],
        }

    def luts_list(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """One LUT in the folder of the project, and a library that is not there."""
        self.looked.append(("luts.list", copy.deepcopy(params)))
        folder = params.get("folder")
        if isinstance(folder, str) and ".." in folder.replace("\\", "/").split("/"):
            raise RefusedError(
                -32602,
                f"the folder {folder} is not a path within the folders of LUTs",
                {"reason": "outside_roots", "folder": folder},
            )
        return {
            "roots": [
                {"place": "project", "path": str(self.directory), "exists": True},
                {"place": "library", "path": str(self.directory / "library"), "exists": False},
            ],
            "luts": [
                {
                    "name": "LUTs/film.cube",
                    "root": 0,
                    "size": 120,
                    "modified_us": 1_790_000_000_000_000,
                    "shadowed": False,
                    "kind": "3d",
                    "status": "ok",
                }
            ],
            "truncated": False,
        }

    def plugins_list(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The plugins that a test put in ``plugins``, in a folder beside the project."""
        self.looked.append(("plugins.list", copy.deepcopy(params)))
        claimed = {
            extension
            for plugin in self.plugins
            if plugin.get("state") != "unusable"
            for one in cast("list[dict[str, Any]]", plugin.get("formats", []))
            for extension in cast("list[str]", one.get("extensions", []))
        }
        return {
            "folder": str(self.directory / "plugins"),
            "protocol": 1,
            "plugins": copy.deepcopy(self.plugins),
            "known": [
                {
                    "extension": "braw",
                    "format": "Blackmagic RAW",
                    "plugin": "blackmagic-raw",
                    "name": "Blackmagic RAW",
                    "installed": "braw" in claimed,
                }
            ],
        }

    def raw_status(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The media that a test said is camera raw (``raw_media``), each as its plugin is."""
        self.looked.append(("raw.status", copy.deepcopy(params)))
        return {"media": copy.deepcopy(self.raw_media)}

    def raw_configure(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Switch the writing of sidecars where ``sidecars`` is said, and the reading of ProRes
        RAW where ``prores_raw`` is; the fake writes and reads none."""
        if "sidecars" in params:
            self.sidecars = bool(params["sidecars"])
        if "prores_raw" in params:
            self.prores_raw = bool(params["prores_raw"])
        return {"sidecars": self.sidecars, "prores_raw": self.prores_raw}

    def raw_get(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """What the project sets of the developing of a clip or of media. No plugin is asked:
        ``said`` is ``None``, as of media whose plugin cannot be used."""
        self.looked.append(("raw.get", copy.deepcopy(params)))
        project = self.project
        clip: dict[str, Any] | None = None
        if "clip" in params:
            clips: list[dict[str, Any]] = [
                one
                for timeline in project["timelines"]
                for track in timeline["tracks"]
                for one in track.get("clips", [])
            ]
            clip = next((one for one in clips if one["id"] == params["clip"]), None)
            if clip is None or clip["source"].get("kind") != "media":
                message = f"there is no clip {params['clip']} of media"
                missing = {"reason": "missing", "what": "clip", "id": params["clip"]}
                raise RefusedError(-32602, message, missing)
            wanted = clip["source"]["media"]
        else:
            wanted = params.get("media")
        media = next((one for one in project["media"] if one["id"] == wanted), None)
        if media is None:
            message = f"there is no media {wanted}"
            raise RefusedError(
                -32602, message, {"reason": "missing", "what": "media", "id": wanted}
            )
        state = next((one for one in self.raw_media if one["id"] == media["id"]), None)
        source = None if state is None else state["plugin"]["id"]
        defaults: dict[str, Any] = project.get("raw", {})
        levels: list[tuple[str, dict[str, Any] | None]] = [
            ("clip", None if clip is None else clip.get("raw")),
            ("media", media.get("raw")),
            ("project", None if source is None else defaults.get(source)),
        ]
        in_force: dict[str, Any] = {}
        set_at: dict[str, str] = {}
        # Setting by setting, the first of the three places that says one.
        for level, settings in levels:
            for name, value in (settings or {}).items():
                if name not in in_force:
                    in_force[name] = value
                    set_at[name] = level
        return {
            "media": media["id"],
            "clip": None if clip is None else clip["id"],
            "raw": state is not None,
            "source": source,
            "state": copy.deepcopy(state),
            "settings": {
                **{level: copy.deepcopy(settings) for level, settings in levels},
                "in_force": copy.deepcopy(in_force),
                "levels": set_at,
            },
            "said": None,
        }

    def photo_lens(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """What the file of a photo says of its lens: the fake has no Lensfun database and reads
        no file, so it finds nothing and the file says nothing."""
        self.looked.append(("photo.lens", copy.deepcopy(params)))
        photo = str(params.get("photo"))
        photos = cast("list[dict[str, Any]]", self.project.get("photos", []))
        if not any(one["id"] == photo for one in photos):
            message = f"there is no photo {photo} in the project"
            raise RefusedError(-32602, message, {"reason": "missing", "photo": photo})
        return {
            "photo": photo,
            "database": False,
            "camera": None,
            "lens": None,
            "focal_length": None,
            "aperture": None,
            "distance": None,
            "missing": ["camera", "lens", "focal_length", "aperture", "distance"],
            "found": None,
            "embedded": None,
            "profiles": [],
        }

    # Photos, as the agent reaches them (``PROTOCOL.md``, The agent's look at photos, Selections
    # of photos, The pixel store of a project, Jobs on photos, Beauty of photos, Inference)

    def photos_list(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Every album of the project and a page of its photos, of an album where one is named,
        as the engine answers them: 100 a page where no limit is given, and 500 at most."""
        self.photo_calls.append(("photos.list", copy.deepcopy(params)))
        _paging_checked(params, {"album", "offset", "limit"})
        photos: list[dict[str, Any]] = self.project.get("photos", [])
        albums: list[dict[str, Any]] = self.project.get("albums", [])
        held = params.get("album")
        found = photos
        if held is not None:
            album = next((one for one in albums if one["id"] == held), None)
            if album is None:
                message = f"there is no album {held} in the project"
                raise RefusedError(-32602, message, {"reason": "missing", "album": held})
            by_id = {one["id"]: one for one in photos}
            found = [by_id[id] for id in album.get("photos", []) if id in by_id]
        offset = int(params.get("offset", 0))
        limit = min(int(params.get("limit", _PHOTOS_PAGE)), _PHOTOS_MOST)
        return {
            "albums": [_album_row(one) for one in albums],
            "photos": [self._photo_row(one) for one in found[offset : offset + limit]],
            "total": len(found),
            "offset": offset,
        }

    def photo_look(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """A part of a photo as it is shown, as the engine draws it for the agent: here a PNG all
        of one grey (128 of 255), of the bits asked, whose figures say so, of 2048 by 2048 at
        most: a scale that would draw more is lowered."""
        self.photo_calls.append(("photo.look", copy.deepcopy(params)))
        photo = self._photo(params)
        bits = params.get("bits", 16)
        if bits not in (8, 16):
            raise RefusedError(-32602, f"bits is 16 or 8, not {bits}", {"reason": "bits"})
        looks: list[dict[str, Any]] = photo["versions"]
        version = params.get("version", photo.get("version", 0))
        if not isinstance(version, int) or not 0 <= version < len(looks):
            message = f"photo {photo['id']} has no version {version}"
            raise RefusedError(-32602, message, {"reason": "out_of_range", "what": "version"})
        wide, high = _framed(looks[version], self._media_of(photo, looks[version]))
        area = cast("dict[str, Any]", params.get("area") or {})
        # In whole output pixels, as the engine takes and tells an area.
        drawn = {
            "x": int(area.get("x", 0)),
            "y": int(area.get("y", 0)),
            "width": int(area.get("width", wide)),
            "height": int(area.get("height", high)),
        }
        if drawn["width"] <= 0 or drawn["height"] <= 0:
            message = "an area of a look is a pixel wide and high at least"
            raise RefusedError(-32602, message, {"reason": "area"})
        fitted = 1.0 if "area" in params else min(1.0, 1024 / max(wide, high))
        scale = min(
            float(params.get("scale", fitted)),
            _LOOK_MOST / drawn["width"],
            _LOOK_MOST / drawn["height"],
        )
        width = max(1, round(drawn["width"] * scale))
        height = max(1, round(drawn["height"] * scale))
        grey = 128 / 255
        png = png_of_grey(width, height, 128, bits=int(bits))
        return {
            "photo": photo["id"],
            "version": version,
            "width": width,
            "height": height,
            "area": drawn,
            "scale": scale,
            "bits": bits,
            "png": base64.b64encode(png).decode(),
            "stats": {
                "min": [grey] * 3,
                "mean": [grey] * 3,
                "max": [grey] * 3,
                "clipped": {"shadows": [0.0] * 3, "highlights": [0.0] * 3},
            },
        }

    def photo_select(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Select of the current version of a photo, as one step where it changes anything. The
        fake keeps the bounds of a selection alone, put together with those of the selection
        there is by the mode: the rectangle about both of ``add``, the old one of ``subtract``
        unless the new covers it, what both cover of ``intersect``."""
        self.photo_calls.append(("photo.select", copy.deepcopy(params)))
        photo = self._photo(params)
        self._revision_held(params)
        shape = params.get("shape")
        kind = cast("dict[str, Any]", shape).get("kind") if isinstance(shape, dict) else None
        if kind not in _SHAPES:
            raise RefusedError(-32602, f"there is no shape {kind}", {"reason": "shape"})
        mode = params.get("mode", "replace")
        if mode not in _SELECT_MODES:
            raise RefusedError(-32602, f"there is no mode {mode}", {"reason": "mode"})
        look = _current_look(photo)
        whole = self._whole_photo(photo, look)
        old = self._bounds_of(look, whole)
        try:
            new = _shape_bounds(cast("dict[str, Any]", shape), old, whole)
        except (KeyError, IndexError, TypeError, ValueError) as error:
            message = f"the shape {kind} cannot be read: {error!r}"
            raise RefusedError(-32602, message, {"reason": "shape"}) from error
        bounds = _combined(old, new, str(mode))
        self._select(str(asking.client), photo, bounds)
        return {"revision": self.revision, "empty": bounds is None, "bounds": bounds}

    def photo_selection_copy(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The selected pixels of a pixel layer of the current version of a photo, or of all
        below its grade layer (``merged``), as a pixel layer of a new hash that is not added (all
        of them where nothing is selected, as Layer via Copy of Photoshop takes them); ``cut``
        gives the layer that they are cut from a new hash too, as one step."""
        self.photo_calls.append(("photo.selection.copy", copy.deepcopy(params)))
        photo = self._photo(params)
        self._revision_held(params)
        look = _current_look(photo)
        selection = look.get("selection")
        merged, cut = params.get("merged") is True, params.get("cut") is True
        if merged == ("layer" in params):
            message = "a copy names the pixel layer whose selected pixels it takes, or is merged"
            raise RefusedError(-32602, message, {"reason": "layer"})
        source: dict[str, Any] | None = None
        if not merged:
            layers: list[dict[str, Any]] = look.get("layers", [])
            wanted = params["layer"]
            source = next((one for one in layers if one["id"] == wanted), None)
            if source is None:
                message = f"there is no layer {wanted} of photo {photo['id']}"
                raise RefusedError(-32602, message, {"reason": "missing", "layer": wanted})
            if source["content"].get("kind") != "pixel":
                message = f"layer {wanted} is no pixel layer: only its pixels are copied"
                raise RefusedError(-32602, message, {"reason": "layer"})
        pixels = _hash_of("copied", photo["id"], params.get("layer"), selection)
        made = {"id": "", "content": {"kind": "pixel", "pixels": pixels}}
        answer: dict[str, Any] = {"layer": made}
        if cut:
            if source is None:
                raise RefusedError(-32602, "what is merged is not cut", {"reason": "cut"})
            before = copy.deepcopy(self.project)
            cleared = _hash_of("cut", source["content"]["pixels"], selection)
            content: dict[str, Any] = {**source["content"], "pixels": cleared}
            source["content"] = content
            done = [
                {
                    "op": "set_layer",
                    "photo": photo["id"],
                    "layer": source["id"],
                    "content": copy.deepcopy(content),
                }
            ]
            self.changed(str(asking.client), done, before)
            answer["revision"] = self.revision
        return answer

    def photo_empty(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The empty set of a format for the picture of the current version of a photo, named by
        a hash made of what it is, so that two of one size are one: of cell 1 of the picture's
        size, of cell 4 its corner samples (``ceil(W/4) + 1`` by ``ceil(H/4) + 1``)."""
        self.photo_calls.append(("photo.empty", copy.deepcopy(params)))
        photo = self._photo(params)
        format = str(params.get("format"))
        cells = _CELLS.get(format)
        if cells is None:
            raise RefusedError(-32602, f"there is no format {format}", {"reason": "format"})
        cell, fill = params.get("cell", cells[0]), params.get("fill", 0)
        if cell not in cells:
            message = f"a set of {format} is not of cell {cell}"
            raise RefusedError(-32602, message, {"reason": "cell"})
        if fill not in (0, 255) or (fill and format != "r8"):
            message = f"a set of {format} is not filled with {fill}"
            raise RefusedError(-32602, message, {"reason": "fill"})
        width, height = _picture(self._media_of(photo, _current_look(photo)))
        step = int(cell)
        if step > 1:
            width, height = (width + step - 1) // step + 1, (height + step - 1) // step + 1
        digest = _hash_of("empty", format, width, height, step, int(fill))
        return {"hash": digest, "width": width, "height": height, "cell": step}

    def photo_job(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """A job on a photo, named ``pj`` and a number; what it tells comes after the answer, to
        the connection that asked it alone, a moment apart."""
        self.photo_calls.append(("photo.job", copy.deepcopy(params)))
        self._revision_held(params)
        photo = self._photo(params)
        job = params.get("job")
        kind = cast("dict[str, Any]", job).get("kind") if isinstance(job, dict) else None
        if kind not in _PHOTO_JOB_KINDS:
            message = f"there is no job of kind {kind}"
            raise RefusedError(-32602, message, {"reason": "job_kind", "kind": kind})
        made = f"pj{len(self.photo_job_plans) + 1}"
        self.jobs[made] = "running"
        self.photo_job_plans[made] = {
            "asking": asking,
            "photo": photo["id"],
            "kind": kind,
            "job": copy.deepcopy(cast("dict[str, Any]", job)),
            "name": params.get("name"),
        }
        asyncio.get_running_loop().call_later(0.01, self._photo_job_went, made, 0)
        return {"job": made}

    def photo_job_cancel(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Cancel a job on a photo: one that runs ends ``cancelled`` right after the answer, one
        that ended is left as it ended, and one that the fake never ran is refused."""
        self.photo_calls.append(("photo.job.cancel", copy.deepcopy(params)))
        job = str(params.get("job"))
        if job not in self.photo_job_plans:
            raise RefusedError(-32602, f"there is no job {job}", {"reason": "missing", "job": job})
        if self.jobs.get(job) == "running":
            self.jobs[job] = "cancelled"
            told: dict[str, Any] = {"outcome": "cancelled", "reason": "cancelled"}
            asyncio.get_running_loop().call_soon(self._job_tell, "photo.job.finished", job, told)
        return {}

    def photo_analysis(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The analysis of a photo that a test put in ``analyses``; none of any other."""
        self.photo_calls.append(("photo.analysis", copy.deepcopy(params)))
        photo = self._photo(params)
        told: dict[str, Any] = {"photo": photo["id"], "analysed": False, "faces": [], "people": []}
        planted = self.analyses.get(photo["id"])
        if planted is not None:
            told.update(copy.deepcopy(planted))
            told["analysed"] = True
        return told

    def ai_models(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The runtime of inference and the models of its registry, as ``ai`` holds them."""
        self.photo_calls.append(("ai.models", copy.deepcopy(params)))
        return copy.deepcopy(self.ai)

    def _photo(self, params: dict[str, Any]) -> dict[str, Any]:
        """The photo that a request names, refused as the engine refuses one that is not there."""
        wanted = str(params.get("photo"))
        found = self._photo_or_none(wanted)
        if found is None:
            message = f"there is no photo {wanted} in the project"
            raise RefusedError(-32602, message, {"reason": "missing", "photo": wanted})
        return found

    def _photo_or_none(self, id: str) -> dict[str, Any] | None:
        """The photo ``id`` of the project, if it is there."""
        photos: list[dict[str, Any]] = self.project.get("photos", [])
        return next((one for one in photos if one["id"] == id), None)

    def _media_of(self, photo: dict[str, Any], look: dict[str, Any]) -> dict[str, Any]:
        """The media that a version of a photo starts from: its own, else the photo's; nothing
        where neither is in the project, as a test may leave it out."""
        wanted = look.get("media") or photo.get("media")
        media: list[dict[str, Any]] = self.project["media"]
        found = next((one for one in media if one["id"] == wanted), None)
        return {} if found is None else found

    def _whole_photo(self, photo: dict[str, Any], look: dict[str, Any]) -> list[float]:
        """The bounds of all of a version of a photo as its frame shows it, in output pixels."""
        wide, high = _framed(look, self._media_of(photo, look))
        return [0.0, 0.0, float(wide), float(high)]

    def _bounds_of(self, look: dict[str, Any], whole: list[float]) -> list[float] | None:
        """The bounds of the selection of a version: those that the fake made it of, or all of
        the photo where a test put one in; none where it has none."""
        selection = look.get("selection")
        if not isinstance(selection, dict):
            return None
        mask = str(cast("dict[str, Any]", selection).get("mask"))
        return self.selection_bounds.get(mask, whole)

    def _select(self, by: str, photo: dict[str, Any], bounds: list[float] | None) -> None:
        """Set the selection of the current version of a photo to one of ``bounds`` (none of no
        bounds) as one step, told as every change is; nothing where it is as it was."""
        look = _current_look(photo)
        selection: dict[str, Any] | None = None
        if bounds is not None:
            mask = _hash_of("selection", photo["id"], *bounds)
            self.selection_bounds[mask] = bounds
            selection = {"mask": mask}
        if look.get("selection") == selection:
            return
        before = copy.deepcopy(self.project)
        if selection is None:
            look.pop("selection", None)
        else:
            look["selection"] = selection
        done = [
            {
                "op": "set_photo_selection",
                "photo": photo["id"],
                "selection": copy.deepcopy(selection),
            }
        ]
        self.changed(by, done, before)

    def _revision_held(self, params: dict[str, Any]) -> None:
        """Refuse a request at a revision that the project is no longer at, as a transaction is."""
        revision = params.get("revision")
        if revision is not None and revision != self.revision:
            told = {"reason": "stale_revision", "expected": revision, "actual": self.revision}
            raise RefusedError(-32001, "the project changed", told)

    def _photo_row(self, photo: dict[str, Any]) -> dict[str, Any]:
        """What ``photos.list`` tells of a photo: of its current version, the still that it is
        drawn from and the size of the photo as its frame shows it, how many layers it has but
        the grade layer, whether it is edited and whether it has a selection."""
        look = _current_look(photo)
        media = self._media_of(photo, look)
        width, height = _framed(look, media)
        layers: list[dict[str, Any]] = look.get("layers", [])
        return {
            "id": photo["id"],
            "media": look.get("media") or photo["media"],
            "file": str(media.get("path", "")),
            "width": width,
            "height": height,
            "rating": photo.get("rating", 0),
            "flag": photo.get("flag", "none"),
            "label": photo.get("label"),
            "version": photo.get("version", 0),
            "versions": len(photo["versions"]),
            "layers": sum(1 for one in layers if one["id"] != "grade"),
            "edited": _edited(look),
            "selection": look.get("selection") is not None,
        }

    def _job_tell(self, method: str, job: str, params: dict[str, Any]) -> None:
        """Tell the connection that asked a job on a photo, and no other, as the engine tells it,
        with the job, its photo and its kind."""
        plan = self.photo_job_plans[job]
        asking = cast("Connection", plan["asking"])
        told = {"job": job, "photo": plan["photo"], "kind": plan["kind"], **params}
        if asking in self.connections:
            asking.send({"jsonrpc": "2.0", "method": method, "params": told})

    def _photo_job_went(self, job: str, step: int) -> None:
        """Tell that a job on a photo is queued, then that it reads its picture, then end it, a
        moment apart; one that holds stops once it reads, until it is cancelled."""
        if self.jobs.get(job) != "running":
            return
        if step == 0:
            self._job_tell("photo.job.progress", job, {"stage": "queued", "share": 0.0})
        elif step == 1:
            self._job_tell("photo.job.progress", job, {"stage": "reading", "share": 0.5})
            if self.photo_job_hold:
                return
        else:
            self._photo_job_ended(job)
            return
        asyncio.get_running_loop().call_later(0.01, self._photo_job_went, job, step + 1)

    def _photo_job_ended(self, job: str) -> None:
        """End a job on a photo: failed as a test says, or done with a result of its kind; a
        selection by AI selects the middle quarter of the photo, as one step, put together
        with the selection there is by its mode."""
        plan = self.photo_job_plans[job]
        photo = self._photo_or_none(str(plan["photo"]))
        if self.photo_job_failure is not None or photo is None:
            self.jobs[job] = "failed"
            gone = {"reason": "stale", "message": "the photo was taken away"}
            failure = gone if self.photo_job_failure is None else self.photo_job_failure
            self._job_tell("photo.job.finished", job, {"outcome": "failed", **failure})
            return
        self.jobs[job] = "done"
        kind = str(plan["kind"])
        told: dict[str, Any] = {"outcome": "done"}
        if kind in _AI_SELECTIONS:
            look = _current_look(photo)
            whole = self._whole_photo(photo, look)
            middle = [whole[2] / 4, whole[3] / 4, whole[2] / 2, whole[3] / 2]
            mode = str(cast("dict[str, Any]", plan["job"]).get("mode", "replace"))
            bounds = _combined(self._bounds_of(look, whole), middle, mode)
            revision = self.revision
            self._select(str(cast("Connection", plan["asking"]).client), photo, bounds)
            if self.revision != revision:
                told["revision"] = self.revision
            result: dict[str, Any] = {"empty": bounds is None}
        else:
            result = self._job_result(kind, photo, plan)
        told["result"] = copy.deepcopy(self.photo_job_results.get(kind, result))
        self._job_tell("photo.job.finished", job, told)

    def _job_result(self, kind: str, photo: dict[str, Any], plan: dict[str, Any]) -> dict[str, Any]:
        """What a job on a photo of a kind that changes nothing here tells that it made: the
        layer below the one merged, or a layer of the next id; the next version and media of an
        upscale; the faces and the people of the analysis that a test put in ``analyses``
        counted, and its subjects beautified; no spots; and the Transform that moves nothing."""
        made = self.project["next_id"]
        planted = self.analyses.get(photo["id"], {})
        faces: list[dict[str, Any]] = planted.get("faces", [])
        if kind == "merge":
            layers: list[dict[str, Any]] = _current_look(photo).get("layers", [])
            ids = [str(one["id"]) for one in layers]
            named = cast("dict[str, Any]", plan["job"]).get("layer")
            at = ids.index(named) if named in ids else 0
            return {"layer": ids[at - 1] if at > 0 else f"y{made}"}
        if kind == "upscale":
            return {"version": len(photo["versions"]), "media": f"m{made}"}
        if kind == "analyze":
            people: list[dict[str, Any]] = planted.get("people", [])
            analysis = _hash_of("analysis", photo["id"])
            return {"analysis": analysis, "faces": len(faces), "people": len(people)}
        if kind == "beauty":
            items = ["smoothing", "brighten", "eyes", "teeth"]
            subjects = [one["id"] for one in faces if one.get("subject", True)]
            return {
                "layers": [f"y{made}"],
                "faces": [{"face": one, "items": items} for one in subjects],
            }
        if kind == "blemishes":
            return {"spots": 0}
        if kind == "upright":
            return {"transform": dict(_UNMOVED)}
        return {"layer": f"y{made}"}

    # Video AI (``PROTOCOL.md``, Video AI): its jobs, the cache of AI, transcripts, subtitles,
    # the words of timelines, scene cuts, people, smart bins, beats, and the measures of noise,
    # of faces and of dialogue

    def video_job(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """A video job, named ``vj`` and a number; the same kind asked again with the same fields
        while one runs is that one. What it tells comes after the answer, to every connection, a
        moment apart."""
        self.video_calls.append(("video.job", copy.deepcopy(params)))
        self._revision_held(params)
        job = _video_job_checked(params.get("job"))
        for other, plan in self.video_job_plans.items():
            if self.jobs.get(other) == "running" and plan["job"] == job:
                return {"job": other}
        made = f"vj{len(self.video_job_plans) + 1}"
        self.jobs[made] = "running"
        self.video_job_plans[made] = {
            "job": job,
            "kind": job["kind"],
            "subject": _video_subject(job),
            "asker": str(asking.client),
            "stage": "queued",
            "share": 0.0,
        }
        asyncio.get_running_loop().call_later(0.01, self._video_job_went, made, 0)
        return {"job": made}

    def video_job_cancel(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Cancel a video job: one that waits or runs ends ``cancelled`` right after the answer,
        one that ended is left as it ended, and one that the fake never ran is refused."""
        self.video_calls.append(("video.job.cancel", copy.deepcopy(params)))
        job = str(params.get("job"))
        if job not in self.video_job_plans:
            raise RefusedError(-32602, f"there is no job {job}", {"reason": "missing", "job": job})
        if self.jobs.get(job) == "running":
            self.jobs[job] = "cancelled"
            told: dict[str, Any] = {"outcome": "cancelled", "reason": "cancelled"}
            asyncio.get_running_loop().call_soon(self._video_tell, "video.job.finished", job, told)
        return {}

    def video_jobs(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The video jobs that wait or run, in the order asked, each with its lane and how far
        it was told to be last."""
        self.video_calls.append(("video.jobs", copy.deepcopy(params)))
        jobs: list[dict[str, Any]] = []
        for job, plan in self.video_job_plans.items():
            if self.jobs.get(job) != "running":
                continue
            listed: dict[str, Any] = {
                "job": job,
                "kind": plan["kind"],
                "subject": copy.deepcopy(plan["subject"]),
                "lane": "gpu" if plan["kind"] in _ON_THE_CARD else "cpu",
                "state": "queued" if plan["stage"] == "queued" else "running",
                "stage": plan["stage"],
                "share": plan["share"],
                "own": False,
                "asker": plan["asker"],
            }
            jobs.append(listed)
        return {"jobs": jobs}

    def video_cache(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """What the cache of AI holds, by the kind of its series in the order that they were
        first made, and its room, the engine's 64 GiB."""
        self.video_calls.append(("video.cache", copy.deepcopy(params)))
        kinds: dict[str, dict[str, Any]] = {}
        for one in self.ai_cache:
            held = kinds.setdefault(one["kind"], {"kind": one["kind"], "bytes": 0, "series": 0})
            held["bytes"] += one["bytes"]
            held["series"] += 1
        total = sum(int(one["bytes"]) for one in self.ai_cache)
        return {"bytes": total, "room": _AI_ROOM, "kinds": list(kinds.values())}

    def video_cache_clear(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Delete the series of the cache of AI of a kind, of media, or all of them, and say how
        many bytes they took."""
        self.video_calls.append(("video.cache.clear", copy.deepcopy(params)))
        kind, media = params.get("kind"), params.get("media")
        gone = [
            one
            for one in self.ai_cache
            if kind in (None, one["kind"]) and media in (None, one["media"])
        ]
        self.ai_cache = [one for one in self.ai_cache if one not in gone]
        return {"bytes": sum(int(one["bytes"]) for one in gone)}

    def video_series(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """What the cache holds of the series that a job would make, without running it: of each
        media that it is of, the runs of its kind of series; none of a kind that makes none."""
        self.video_calls.append(("video.series", copy.deepcopy(params)))
        job = _video_job_checked(params.get("job"))
        series = _VIDEO_SERIES.get(str(job["kind"]))
        told: list[dict[str, Any]] = []
        if series is None:
            return {"series": told}
        for media in self._job_media(job):
            held = self._cached_or_none(series, media)
            done: list[list[int]] = [] if held is None else held["done"]
            told.append({"media": media, "done": done})
        return {"series": copy.deepcopy(told)}

    def media_transcript(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The transcript of media as the fake keeps it, stale where it was made of another file
        than the media's; none of media that has none."""
        self.video_calls.append(("media.transcript", copy.deepcopy(params)))
        media = self._media_named(params.get("media"))
        ref = cast("dict[str, Any] | None", _ai_of(media).get("transcript"))
        if ref is None:
            return {"media": media["id"], "transcript": None}
        told: dict[str, Any] = {
            "media": media["id"],
            "transcript": copy.deepcopy(self.transcripts.get(str(ref["digest"]))),
            "digest": ref["digest"],
        }
        if ref.get("of") != _identity_of(media):
            told["stale"] = True
        return told

    def transcript_edit(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Changes of the transcript of media made simply (a word's text, words struck out or
        back, given a speaker or none, a text replaced in the words not struck out), kept as a
        transcript of a new digest that the media names, as one step."""
        self.video_calls.append(("transcript.edit", copy.deepcopy(params)))
        self._revision_held(params)
        media = self._media_named(params.get("media"))
        transcript = copy.deepcopy(self._held_transcript(media))
        for change in cast("list[dict[str, Any]]", params.get("changes") or []):
            _transcript_changed(transcript["words"], change)
        named = cast("dict[str, Any]", _ai_of(media)["transcript"])
        ref = {**named, "digest": self._transcript_kept(transcript)}
        op: dict[str, Any] = {"op": "set_media_ai", "id": media["id"], "transcript": ref}
        self._video_step(str(asking.client), [op])
        return {"revision": self.revision, "digest": ref["digest"]}

    def transcript_export(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The transcript of media, or the words that a timeline plays, as the text of a file: a
        line a sentence, ``[timecode] Speaker: text``, or a subtitle a sentence of SRT or WebVTT
        (of a timeline, a line or a subtitle a run of words of one clip); the breaking into
        subtitles of Create Subtitles from Audio is not copied here."""
        self.video_calls.append(("transcript.export", copy.deepcopy(params)))
        format = str(params.get("format", "text"))
        if format not in ("text", "srt", "vtt"):
            raise RefusedError(-32602, f"there is no format {format}", {"reason": "format"})
        deleted = format == "text" and params.get("deleted") is True
        if "timeline" in params:
            timeline = self._timeline(str(params["timeline"]), 0, code=-32602)
            rate = cast("dict[str, int]", timeline["rate"])
            words, _ = self._timeline_words(timeline, params.get("tracks"), None, None)
            lines = _lines_of_words(words, rate, deleted)
        else:
            media = self._media_named(params.get("media"))
            rate = _rate_of(media)
            lines = _sentences_of(self._held_transcript(media), deleted)
        text = _written(
            format,
            lines,
            rate["num"] / rate["den"],
            self._speaker_names(),
            timecodes=params.get("timecodes") is not False,
            speakers=params.get("speakers") is not False,
        )
        return {"text": text}

    def transcript_import(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The subtitles of an SRT or a WebVTT text made the transcript of media, as one step:
        their words by spaces (Chinese and Japanese by the character), the time of each subtitle
        spread over them by their characters, a silence between two that are half a second
        apart or more, a sentence of each; refused where none is read (``srt``), or where their
        times run past the media (``out_of_range``, ``srt``)."""
        self.video_calls.append(("transcript.import", copy.deepcopy(params)))
        self._revision_held(params)
        media = self._media_named(params.get("media"))
        read = _subtitles_read(str(params.get("text", "")))
        if not read:
            raise RefusedError(-32602, "the text holds no subtitle", {"reason": "srt"})
        if read[-1][1] > _media_seconds(media):
            message = "subtitles run past the media"
            raise RefusedError(-32602, message, {"reason": "out_of_range", "what": "srt"})
        words, sentences = _words_of_subtitles(read)
        language = _language_of(params.get("name"))
        transcript = {**_transcript_of(media, words, language, "srt"), "sentences": sentences}
        ref = {
            "digest": self._transcript_kept(transcript),
            "language": language,
            "engine": "srt",
            "of": _identity_of(media),
        }
        op: dict[str, Any] = {"op": "set_media_ai", "id": media["id"], "transcript": ref}
        self._video_step(str(asking.client), [op])
        return {"revision": self.revision, "digest": ref["digest"]}

    def timeline_transcript(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The words that a timeline plays, and the clips whose media has no transcript."""
        self.video_calls.append(("timeline.transcript", copy.deepcopy(params)))
        timeline = self._timeline(str(params.get("timeline")), 0, code=-32602)
        words, pending = self._timeline_words(
            timeline, params.get("tracks"), params.get("from"), params.get("to")
        )
        return {"revision": self.revision, "words": words, "pending": pending}

    def timeline_text_edit(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Words cut out of a timeline: the frames of each run of them given, joined where they
        meet, rippled out of the tracks that are not locked (or of those given), last first, as
        one step; the lead kept beside the words that stay is not copied here."""
        self.video_calls.append(("timeline.text_edit", copy.deepcopy(params)))
        self._revision_held(params)
        timeline = self._timeline(str(params.get("timeline")), 0, code=-32602)
        if params.get("action") != "delete":
            message = f"there is no action {params.get('action')} of words"
            raise RefusedError(-32602, message, {"reason": "action"})
        played, _ = self._timeline_words(timeline, None, None, None)
        cut: list[list[int]] = []
        for chosen in cast("list[dict[str, Any]]", params.get("words") or []):
            said = [
                one
                for one in played
                if one["clip"] == chosen.get("clip")
                and int(chosen["first"]) <= one["word"] <= int(chosen["last"])
            ]
            if not said:
                message = f"clip {chosen.get('clip')} plays none of the words given"
                raise RefusedError(-32602, message, {"reason": "words"})
            cut.append([min(one["from"] for one in said), max(one["to"] for one in said)])
        ranges = _runs_joined([[first, end - 1] for first, end in cut])
        edits: list[dict[str, Any]] = []
        for first, last in reversed(ranges):
            edit: dict[str, Any] = {"edit": "ripple_delete_range", "timeline": timeline["id"]}
            edit.update({"from": first, "to": last + 1})
            if params.get("tracks") is not None:
                edit["tracks"] = params["tracks"]
            edits.append(edit)
        self._video_step(str(asking.client), edits)
        removed = sum(last + 1 - first for first, last in ranges)
        return {"revision": self.revision, "removed": removed}

    def subtitles_import(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The subtitles of an SRT or a WebVTT text, their tags taken away, read into a new
        subtitle track of the language that the name of the file says (or in place of the
        subtitles of ``track``), their times made frames of the timeline and an overlap cut
        where the next begins, as one step."""
        self.video_calls.append(("subtitles.import", copy.deepcopy(params)))
        self._revision_held(params)
        timeline = self._timeline(str(params.get("timeline")), 0, code=-32602)
        read = _subtitles_read(str(params.get("text", "")))
        if not read:
            raise RefusedError(-32602, "the text holds no subtitle", {"reason": "srt"})
        rate = cast("dict[str, int]", timeline["rate"])
        fps = rate["num"] / rate["den"]
        cues: list[dict[str, Any]] = []
        for start, end, text in read:
            first = round(start * fps)
            cue: dict[str, Any] = {"id": "", "start": first, "text": text}
            cue["length"] = max(1, round(end * fps) - first)
            cues.append(cue)
        for at in range(len(cues) - 1):
            later = cues[at + 1]["start"] - cues[at]["start"]
            cues[at]["length"] = max(1, min(cues[at]["length"], later))
        language = _language_of(params.get("name"))
        put = self._cues_put(str(asking.client), timeline, cues, params.get("track"), language)
        return {"revision": self.revision, **put}

    def subtitles_export(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The subtitles of a track as the text of an SRT or a WebVTT file."""
        self.video_calls.append(("subtitles.export", copy.deepcopy(params)))
        timeline = self._timeline(str(params.get("timeline")), 0, code=-32602)
        format = str(params.get("format"))
        if format not in ("srt", "vtt"):
            raise RefusedError(-32602, f"there is no format {format}", {"reason": "format"})
        wanted = params.get("track")
        track = next((one for one in timeline["tracks"] if one["id"] == wanted), None)
        if track is None or track["kind"] != "subtitle":
            message = f"{wanted} is no subtitle track of timeline {timeline['id']}"
            raise RefusedError(-32602, message, {"reason": "subtitle_track", "track": wanted})
        rate = cast("dict[str, int]", timeline["rate"])
        fps = rate["num"] / rate["den"]
        lines: list[tuple[float, float, str, object]] = [
            (cue["start"] / fps, (cue["start"] + cue["length"]) / fps, str(cue["text"]), None)
            for cue in track.get("cues", [])
        ]
        return {"text": _written(format, lines, fps, {}, timecodes=False, speakers=False)}

    def scene_probabilities(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The probabilities of a cut that ``scene_cuts`` made of media (or that a test put in
        ``scenes``), of its source frames ``[from, to)``, as 32-bit floats in base64; by the
        classic method, as an engine without TransNetV2 finds them."""
        self.video_calls.append(("scene.probabilities", copy.deepcopy(params)))
        media = self._media_named(params.get("media"))
        values = self.scenes.get(media["id"], [])
        first = int(params.get("from", 0))
        shown = values[first : int(params.get("to", len(values)))]
        return {
            "media": media["id"],
            "method": "classic",
            "from": first,
            "values": base64.b64encode(struct.pack(f"<{len(shown)}f", *shown)).decode(),
            "done": [[first, first + len(shown) - 1]] if shown else [],
        }

    def scene_add_to_pool(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """A media of each shot of media between the cuts given, of its file, identity and facts,
        named after it and numbered, its marks In and Out the shot's, added as one step."""
        self.video_calls.append(("scene.add_to_pool", copy.deepcopy(params)))
        self._revision_held(params)
        media = self._media_named(params.get("media"))
        frames = _media_frames(media)
        cuts = sorted({int(one) for one in cast("list[int]", params.get("cuts") or [])})
        if any(not 0 < one < frames for one in cuts):
            message = "a cut lies outside the media"
            raise RefusedError(-32602, message, {"reason": "out_of_range", "what": "cuts"})
        if len(cuts) + 1 > 4096:
            raise RefusedError(
                -32602, "too many shots", {"reason": "out_of_range", "what": "shots", "most": 4096}
            )
        bounds = [0, *cuts, frames]
        ops: list[dict[str, Any]] = []
        for number in range(1, len(bounds)):
            shot = copy.deepcopy(media)
            _ai_of(shot).pop("scaled", None)
            shot.update(id="", name=f"{media.get('name', '')} {number}")
            shot.update(
                mark_in=_mark_of(media, bounds[number - 1]),
                mark_out=_mark_of(media, bounds[number]),
            )
            if "bin" in params:
                shot["bin"] = params["bin"]
            ops.append({"op": "add_media", "media": shot})
        done, _ = self._video_step(str(asking.client), ops)
        return {"revision": self.revision, "added": [one["media"]["id"] for one in done]}

    def people_list(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The people of the project, each with the media and the tracks of its faces and where
        the first was seen, and how many tracks of faces are of no one."""
        self.video_calls.append(("people.list", copy.deepcopy(params)))
        people: list[dict[str, Any]] = []
        for person in self._project_ai_list("people"):
            faces = [one for one in self.faces if one.get("person") == person["id"]]
            listed: dict[str, Any] = {
                "id": person["id"],
                "name": person.get("name", ""),
                "role": person.get("role", ""),
                "media": sorted({str(one["media"]) for one in faces}),
                "tracks": len(faces),
                "faces": [_listed_face(one) for one in faces],
            }
            if faces:
                sample = {key: copy.deepcopy(faces[0][key]) for key in ("media", "frame", "rect")}
                listed["sample"] = sample
            people.append(listed)
        others = [_listed_face(one) for one in self.faces if one.get("person") is None]
        return {"people": people, "unassigned": len(others), "others": others}

    def people_assign(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Tracks of faces of media given by hand to a person, to a new one (``pe-`` and 8
        hexadecimal digits), or to none, so that clustering moves them no more; the people kept
        in the project and the named people of each media written to it, as one step."""
        self.video_calls.append(("people.assign", copy.deepcopy(params)))
        self._revision_held(params)
        if not self.faces:
            raise RefusedError(-32602, "the project has no faces analysed", {"reason": "faces"})
        media = next(
            (one for one in self.project["media"] if one["id"] == params.get("media")), None
        )
        if media is None:
            raise RefusedError(-32602, "there is no such media", {"reason": "media"})
        tracks = cast("list[object]", params.get("tracks") or [])
        if not tracks:
            raise RefusedError(-32602, "no tracks were given", {"reason": "tracks"})
        own = [one for one in self.faces if one["media"] == media["id"]]
        if not own:
            raise RefusedError(-32602, "the media has no faces analysed", {"reason": "media"})
        faces = [
            one for one in self.faces if one["media"] == media["id"] and one["track"] in tracks
        ]
        if any(not any(one["track"] == track for one in faces) for track in tracks):
            message = f"media {media['id']} has none of the tracks of faces given"
            raise RefusedError(-32602, message, {"reason": "tracks"})
        people = self._project_ai_list("people")
        person = params.get("person")
        if isinstance(person, dict):
            new = cast("dict[str, Any]", cast("dict[str, Any]", person).get("new") or {})
            made: dict[str, Any] = {"id": "pe-" + _hash_of("person", media["id"], tracks)[:8]}
            _put(made, "name", str(new.get("name", "")))
            people.append(made)
            person = made["id"]
        elif person is not None and not any(one["id"] == person for one in people):
            message = f"there is no person {person}"
            raise RefusedError(-32602, message, {"reason": "person"})
        before = copy.deepcopy(self.faces)
        for face in faces:
            face.update(person=person, manual=True)
        ops: list[dict[str, Any]] = [{"op": "set_project_ai", "people": people}]
        ops += self._people_named(people)
        try:
            self._video_step(str(asking.client), ops)
        except RefusedError:
            self.faces = before
            raise
        return {"revision": self.revision, "person": person}

    def people_reset(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Reset Face Database: every face forgotten, and the people of the project and of each
        media taken away, as one step."""
        self.video_calls.append(("people.reset", copy.deepcopy(params)))
        self._revision_held(params)
        ops: list[dict[str, Any]] = [
            {"op": "set_media_ai", "id": one["id"], "people": []}
            for one in self.project["media"]
            if _ai_of(one).get("people")
        ]
        ops.append({"op": "set_project_ai", "people": [], "faces": None})
        self._video_step(str(asking.client), ops)
        self.faces = []
        return {"revision": self.revision}

    def smart_bins_members(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The media of each smart bin of the project by its rules, as simply as the fake tests
        them, and the automatic collections that the project's Automatic Smart Bins turn on: one
        of each named person, of each category of sound held and of each label held."""
        self.video_calls.append(("smart_bins.members", copy.deepcopy(params)))
        media = cast("list[dict[str, Any]]", self.project["media"])
        names = {
            str(one["id"]): str(one.get("name", "")) for one in self._project_ai_list("people")
        }
        bins = [
            {"id": one["id"], "media": [m["id"] for m in media if _bin_holds(one, m, names)]}
            for one in self._project_ai_list("smart_bins")
        ]
        turned = cast("dict[str, Any]", _ai_of(self.project).get("auto_bins") or {})
        auto: list[dict[str, Any]] = []
        if turned.get("people"):
            for person, name in names.items():
                held = [m["id"] for m in media if person in _ai_of(m).get("people", [])]
                if name:
                    auto.append({"id": f"people:{person}", "name": name, "media": held})
        if turned.get("sound"):
            classes = [cast("dict[str, Any]", _ai_of(m).get("sound") or {}) for m in media]
            for category in dict.fromkeys(str(one["category"]) for one in classes if one):
                held = [
                    m["id"]
                    for m, one in zip(media, classes, strict=True)
                    if one.get("category") == category
                ]
                auto.append({"id": f"sound:{category}", "name": category.title(), "media": held})
            labels = [str(label) for one in classes for label in one.get("labels", [])]
            for label in dict.fromkeys(labels):
                held = [
                    m["id"]
                    for m, one in zip(media, classes, strict=True)
                    if label in one.get("labels", [])
                ]
                auto.append({"id": f"sound_label:{label}", "name": label, "media": held})
        return {"bins": bins, "auto": auto}

    def media_beats(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The beats of media as the job ``beats`` found them (or a test put them in ``beats``),
        refused of media that has none (``no_beats``)."""
        self.video_calls.append(("media.beats", copy.deepcopy(params)))
        media = self._media_named(params.get("media"))
        ref = cast("dict[str, Any] | None", _ai_of(media).get("beats"))
        if ref is None:
            message = f"media {media['id']} has no beats"
            raise RefusedError(-32602, message, {"reason": "no_beats", "media": media["id"]})
        held = self.beats.get(str(ref["digest"]), {})
        return {
            "beats_us": list(held.get("beats_us", [])),
            "downbeats": list(held.get("downbeats", [])),
            "bpm": ref["bpm"],
            "meter": ref["meter"],
        }

    def video_nr_analyze(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The noise of a frame of a clip, made up: thresholds of 12 and 6, of the patch given, or
        of a block of 64 by 64 pixels at the corner of the picture of its media; a patch is in
        shares of the picture, as the protocol gives it."""
        self.video_calls.append(("video.nr_analyze", copy.deepcopy(params)))
        source = cast("dict[str, Any]", self._clip_named(params).get("source") or {})
        of = source.get("media")
        media = next((one for one in self.project["media"] if one["id"] == of), None)
        width, height = _size_of(cast("dict[str, Any]", media or {}))
        corner = [0.0, 0.0, 64 / width, 64 / height]
        patch = cast("list[float]", params.get("patch") or corner)
        return {"luma": 12.0, "chroma": 6.0, "patch": list(patch)}

    def face_detect(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The faces at a frame of a clip: those of ``frame_faces``, whatever the frame."""
        self.video_calls.append(("face.detect", copy.deepcopy(params)))
        self._clip_named(params)
        return {"faces": copy.deepcopy(self.frame_faces)}

    def sound_dialogue_profile(
        self, _asking: "Connection", params: dict[str, Any]
    ) -> dict[str, Any]:
        """What the dialogue of a clip sounds like, made up: of -23 LUFS, of a spectrum level at
        -40 dB in each band, and of a reverberation of 0.4 s, by the DSP."""
        self.video_calls.append(("sound.dialogue_profile", copy.deepcopy(params)))
        self._clip_named(params)
        profile = {"loudness": -23.0, "spectrum": [-40.0] * 31, "rt60": 0.4, "model": "dsp/1"}
        return {"profile": profile}

    def sound_match_dialogue(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """The dialogue of clips matched to a profile, as one step answered as a transaction is:
        here the gain of each clip set to 0 dB, and nothing else."""
        self.video_calls.append(("sound.match_dialogue", copy.deepcopy(params)))
        self._revision_held(params)
        clips = cast("list[object]", params.get("clips") or [])
        if not clips or not isinstance(params.get("profile"), dict):
            message = "a match takes clips and the profile that they are matched to"
            raise RefusedError(-32602, message, {"reason": "clips"})
        on = str(params.get("timeline"))
        ops: list[dict[str, Any]] = [
            {"op": "set_clip", "timeline": on, "id": str(one), "gain_db": 0.0} for one in clips
        ]
        done, names = self._video_step(str(asking.client), ops)
        return {
            "revision": self.revision,
            "done": done,
            "next_id": self.project["next_id"],
            "names": names,
        }

    def _video_job_went(self, job: str, step: int) -> None:
        """Tell that a video job is queued, then that it runs its model (with the first item that
        it made of a series), then end it, a moment apart; one that holds stops once it runs,
        until it is cancelled."""
        if self.jobs.get(job) != "running":
            return
        if step == 0:
            self._video_tell("video.job.progress", job, {"stage": "queued", "share": 0.0})
        elif step == 1:
            plan = self.video_job_plans[job]
            news: dict[str, Any] = {"stage": "model", "share": 0.5}
            if plan["kind"] in _VIDEO_SERIES:
                first = _runs_of(plan["job"])[0][0]
                news["done"] = [[first, first]]
            self._video_tell("video.job.progress", job, news)
            if self.video_job_hold:
                return
        else:
            self._video_job_ended(job)
            return
        asyncio.get_running_loop().call_later(0.01, self._video_job_went, job, step + 1)

    def _video_tell(self, method: str, job: str, params: dict[str, Any]) -> None:
        """Tell every connection what a video job does, as the engine tells it, with the job, its
        kind and its subject; how far it is is kept for ``video.jobs``."""
        plan = self.video_job_plans[job]
        if "stage" in params:
            plan["stage"], plan["share"] = params["stage"], params["share"]
        told = {"job": job, "kind": plan["kind"], "subject": copy.deepcopy(plan["subject"])}
        self.tell(method, {**told, **params})

    def _video_job_ended(self, job: str) -> None:
        """End a video job: failed as a test says, or as the project refuses what it makes; else
        done with a result of its kind, what it commits made one step whose revision it tells."""
        plan = self.video_job_plans[job]
        if self.video_job_failure is not None:
            self.jobs[job] = "failed"
            failed = {"outcome": "failed", **self.video_job_failure}
            self._video_tell("video.job.finished", job, failed)
            return
        revision = self.revision
        try:
            result = self._video_made(plan)
        except RefusedError as refused:
            self.jobs[job] = "failed"
            data = cast("dict[str, Any]", refused.error.get("data") or {})
            failed = {
                "outcome": "failed",
                "reason": str(data.get("reason", "refused")),
                "message": str(refused.error["message"]),
            }
            self._video_tell("video.job.finished", job, failed)
            return
        self.jobs[job] = "done"
        told: dict[str, Any] = {"outcome": "done"}
        if self.revision != revision:
            told["revision"] = self.revision
        made = self.video_job_results.get(str(plan["kind"]), result)
        told["result"] = copy.deepcopy(made)
        self._video_tell("video.job.finished", job, told)

    def _video_made(self, plan: dict[str, Any]) -> dict[str, Any]:
        """What a video job makes, as simply as the fake makes it, and its result; the steps of
        those that change the project are made here."""
        job = cast("dict[str, Any]", plan["job"])
        kind, by = str(plan["kind"]), str(plan["asker"])
        if kind == "transcribe":
            return self._transcribed(by, job)
        if kind in _VIDEO_SERIES:
            return self._series_made(kind, job)
        if kind == "speakers":
            return self._speakers_assigned(by, job)
        if kind == "subtitles":
            return self._subtitled(by, job)
        if kind in ("people", "classify_sound", "beats"):
            return self._media_analysed(by, kind, job)
        if kind == "intelliscript":
            return self._scripted(by, job)
        if kind == "super_scale":
            media = self._media_named(job["media"])
            scale = cast("dict[str, Any]", _ai_of(media).get("super_scale") or {})
            settings = _hash_of("super_scale", media["id"], scale)[:12]
            name = f"{media['id']}-ss{int(scale.get('factor', 2))}-{settings}.mov"
            return {"path": str(self.directory / "generated" / name)}
        if kind == "music_edit":
            return {
                "options": [{"length": job["length"], "jumps": 0, "ending": True, "changes": []}],
                "revision": self.revision,
                "bpm": 120.0,
                "meter": 4,
                "made": False,
            }
        timeline = self._timeline(str(job["timeline"]), 0, code=-32602)
        if kind == "checkerboard":
            track: dict[str, Any] = {"id": "", "kind": "audio", "name": "Speaker 1"}
            track.update(enabled=True, locked=False, clips=[], transitions=[])
            done, _ = self._video_step(
                by, [{"op": "add_track", "timeline": timeline["id"], "track": track}]
            )
            return {"tracks": [done[0]["track"]["id"]]}
        # The jobs that edit a timeline are worked out into a change of nothing, as the fake
        # works an edit out.
        unchanged = {"op": "set_timeline", "id": timeline["id"], "name": timeline["name"]}
        self._video_step(by, [unchanged])
        if kind == "reframe":
            return {"clips": copy.deepcopy(job["clips"])}
        if kind == "audio_assistant":
            return {
                "standard": job["standard"],
                "target": {"ebu_r128": -23.0, "atsc_a85": -24.0, "streaming": -14.0}[
                    job["standard"]
                ],
                "tracks": [
                    {
                        "track": one["id"],
                        "category": one.get("category") or "other",
                        "set": one.get("category") is not None,
                    }
                    for one in timeline["tracks"]
                    if one["kind"] == "audio"
                ],
                "bus": None,
            }
        return copy.deepcopy(_EDITED.get(kind, {}))

    def _transcribed(self, by: str, job: dict[str, Any]) -> dict[str, Any]:
        """Transcribe media: the words that ``spoken`` says it holds, in the language asked (else
        the project's, else English), their speaker the project's first (or one found) where
        speakers are asked (or, where the job does not say, where the project's Speaker
        Detection is on), kept as a transcript that the media names, as one step; its chunk a
        series."""
        media = self._media_named(job["media"])
        words = copy.deepcopy(self.spoken.get(media["id"], _SPOKEN))
        settings = _ai_of(self.project)
        subtitles = cast("dict[str, Any]", settings.get("subtitles") or {})
        language = str(job.get("language") or subtitles.get("language") or "en")
        detected = job.get("speakers", settings.get("speaker_detection")) is True
        ops: list[dict[str, Any]] = []
        if detected:
            speakers = self._speakers_or_one()
            for word in words:
                if not word.get("silence"):
                    word["speaker"] = speakers[0]["id"]
            ops.append({"op": "set_project_ai", "speakers": speakers})
        transcript = _transcript_of(media, words, language, _QWEN3)
        ref: dict[str, Any] = {
            "digest": self._transcript_kept(transcript),
            "language": language,
            "engine": _QWEN3,
            "of": _identity_of(media),
        }
        if detected:
            ref["speakers"] = True
        self._video_step(by, [{"op": "set_media_ai", "id": media["id"], "transcript": ref}, *ops])
        self._cached("transcribe", media["id"], [[0, 0]])
        told = {
            "transcript": ref["digest"],
            "language": language,
            "words": sum(1 for word in words if not word.get("silence")),
        }
        return {**told, "engine": _QWEN3}

    def _series_made(self, kind: str, job: dict[str, Any]) -> dict[str, Any]:
        """A job that makes a series: what it makes is kept in the cache of AI, and nothing of
        the project changes; scene cuts make probabilities of a cut in the middle."""
        runs = _runs_of(job)
        for media in self._job_media(job):
            self._cached(_VIDEO_SERIES[kind], media, runs)
            if kind == "scene_cuts":
                self.scenes.setdefault(media, _cut_in_the_middle(runs[0][1] + 1))
        if kind == "object_removal":
            return {"done": runs, "unfilled": []}
        if kind == "face_track":
            return {"done": runs, "lost": []}
        if kind == "scene_cuts":
            return {"done": runs, "method": "classic"}
        return {"done": runs}

    def _subtitled(self, by: str, job: dict[str, Any]) -> dict[str, Any]:
        """Create Subtitles from Audio: one subtitle of the words that the timeline plays in the
        range, into a new subtitle track (or into the one named, in place of its subtitles), as
        one step; none where no word is said."""
        timeline = self._timeline(str(job["timeline"]), 0, code=-32602)
        played, _ = self._timeline_words(timeline, None, job.get("from"), job.get("to"))
        said = [one for one in played if not one.get("silence") and not one.get("deleted")]
        cues: list[dict[str, Any]] = []
        if said:
            first = int(said[0]["from"])
            length = max(1, int(said[-1]["to"]) - first)
            cues.append({"id": "", "start": first, "length": length, "text": _joined(said)})
        return self._cues_put(by, timeline, cues, job.get("track"), str(job.get("language", "")))

    def _media_analysed(self, by: str, kind: str, job: dict[str, Any]) -> dict[str, Any]:
        """Analyse media for its people, the class of its sound or its beats, as simply as the
        fake does, and name what was found in the project as one step."""
        media = [self._media_named(one) for one in self._job_media(job)]
        if not media:
            raise RefusedError(-32602, "the job names no media", {"reason": "no_media"})
        if kind == "people":
            people = self._project_ai_list("people")
            found: list[dict[str, Any]] = []
            for one in media:
                if any(face["media"] == one["id"] for face in self.faces):
                    # Its faces are found again as they were, of the people that they were of.
                    continue
                person = {"id": "pe-" + _hash_of("person", one["id"], len(people))[:8]}
                people.append(person)
                seen: dict[str, Any] = {"media": one["id"], "track": 0, "frame": 0}
                found.append({**seen, "rect": list(_FACE_RECT), "person": person["id"]})
            self._video_step(by, [{"op": "set_project_ai", "people": people}])
            self.faces += found
            ids = {one["id"] for one in media}
            tracks = [face for face in self.faces if face["media"] in ids]
            of = {face.get("person") for face in tracks} - {None}
            return {"people": len(of), "tracks": len(tracks)}
        if kind == "classify_sound":
            sound = {"category": "dialogue", "labels": ["Speech"], "model": "yamnet/1"}
            ops: list[dict[str, Any]] = [
                {"op": "set_media_ai", "id": one["id"], "sound": copy.deepcopy(sound)}
                for one in media
            ]
            self._video_step(by, ops)
            return {"classes": {one["id"]: "dialogue" for one in media}}
        beats: dict[str, Any] = {"version": 1, "kind": "beats", "media": _identity_of(media[0])}
        beats.update(beats_us=[0, 500_000, 1_000_000, 1_500_000], downbeats=[0])
        digest = _hash_of("beats", beats)
        self.beats[digest] = beats
        ref = {"digest": digest, "bpm": 120.0, "meter": 4, "model": "dsp/1"}
        self._video_step(by, [{"op": "set_media_ai", "id": media[0]["id"], "beats": ref}])
        return {"bpm": 120.0, "meter": 4, "beats": 4}

    def _scripted(self, by: str, job: dict[str, Any]) -> dict[str, Any]:
        """IntelliScript: a new timeline of the rate and the size of the first media, named as
        asked, as one step; no take is laid on it here."""
        media = [self._media_named(one) for one in self._job_media(job)]
        facts: dict[str, Any] = {}
        if media:
            facts = cast("dict[str, Any]", media[0].get("facts") or {})
        video = cast("dict[str, Any]", facts.get("video") or {})
        timeline: dict[str, Any] = {
            "id": "",
            "name": str(job.get("name") or "IntelliScript"),
            "rate": copy.deepcopy(video.get("rate") or {"num": 25, "den": 1}),
            "width": int(video.get("width", 1920)),
            "height": int(video.get("height", 1080)),
            "sample_rate": 48000,
            "tracks": [],
        }
        done, _ = self._video_step(by, [{"op": "add_timeline", "timeline": timeline}])
        return {"timeline": done[0]["timeline"]["id"]}

    def _cues_put(
        self,
        by: str,
        timeline: dict[str, Any],
        cues: list[dict[str, Any]],
        track: object,
        language: str,
    ) -> dict[str, Any]:
        """Put subtitles into a new subtitle track of a timeline, shown unless another is, or in
        place of those of ``track``, as one step; the track that holds them, and how many."""
        on = timeline["id"]
        ops: list[dict[str, Any]] = []
        if track is None:
            into = "$subtitles"
            made: dict[str, Any] = {"id": into, "kind": "subtitle", "name": "", "locked": False}
            made.update(enabled=_shown(timeline) is None, language=language, cues=[])
            ops.append({"op": "add_track", "timeline": on, "track": made})
        else:
            into = str(track)
            held = self._track(on, into, 0)
            if held["kind"] != "subtitle":
                message = f"{into} is no subtitle track of timeline {on}"
                raise RefusedError(-32602, message, {"reason": "subtitle_track", "track": into})
            old: list[dict[str, Any]] = held.get("cues", [])
            ops += [{"op": "remove_cue", "timeline": on, "id": one["id"]} for one in old]
        ops += [{"op": "add_cue", "timeline": on, "track": into, "cue": cue} for cue in cues]
        _, names = self._video_step(by, ops)
        return {"track": names.get(into, into), "cues": len(cues)}

    def _timeline_words(
        self, timeline: dict[str, Any], tracks: object, first: object, end: object
    ) -> tuple[list[dict[str, Any]], list[str]]:
        """The words that a timeline plays, as ``timeline.transcript`` tells them, and the clips
        whose media has no transcript: of each clip of media of its tracks of sound that are on
        (or of ``tracks``), the words of its media's transcript whose middle it shows, at the
        frames that it plays them at (forward), by their first frame, then their track's place;
        of those that begin within ``[first, end)`` where it is given."""
        rate = cast("dict[str, int]", timeline["rate"])
        found: list[tuple[int, int, dict[str, Any]]] = []
        pending: list[str] = []
        for place, track in enumerate(cast("list[dict[str, Any]]", timeline["tracks"])):
            if tracks is None:
                chosen = track.get("enabled", True) is not False
            else:
                chosen = track["id"] in cast("list[str]", tracks)
            if track["kind"] != "audio" or not chosen:
                continue
            for clip in cast("list[dict[str, Any]]", track.get("clips", [])):
                source = cast("dict[str, Any]", clip.get("source") or {})
                if source.get("kind") != "media":
                    continue
                transcript = self._transcript_or_none(str(source["media"]))
                if transcript is None:
                    pending.append(str(clip["id"]))
                    continue
                for index, word in enumerate(cast("list[dict[str, Any]]", transcript["words"])):
                    told = _word_played(clip, rate, index, word)
                    if told is None or not _begins_within(int(told["from"]), first, end):
                        continue
                    found.append((int(told["from"]), place, {**told, "track": track["id"]}))
        found.sort(key=lambda one: (one[0], one[1]))
        return [one[2] for one in found], pending

    def _transcript_or_none(self, media: str) -> dict[str, Any] | None:
        """The transcript that media of the project names, as the fake keeps it, if it has one."""
        found = next((one for one in self.project["media"] if one["id"] == media), None)
        if found is None:
            return None
        ref = cast("dict[str, Any]", _ai_of(found).get("transcript") or {})
        return self.transcripts.get(str(ref.get("digest")))

    def _held_transcript(self, media: dict[str, Any]) -> dict[str, Any]:
        """The transcript that media names, refused as the engine refuses media without one."""
        found = self._transcript_or_none(str(media["id"]))
        if found is None:
            message = f"media {media['id']} has no transcript"
            raise RefusedError(-32602, message, {"reason": "no_transcript", "media": media["id"]})
        return found

    def _transcript_kept(self, transcript: dict[str, Any]) -> str:
        """Keep a transcript as the pixel store keeps it, named by its digest; the digest."""
        digest = _hash_of("transcript", transcript)
        self.transcripts[digest] = copy.deepcopy(transcript)
        return digest

    def _speakers_assigned(self, by: str, job: dict[str, Any]) -> dict[str, Any]:
        """Assign the first speaker to spoken words, or clear every assignment on reset."""
        reset = job.get("reset") is True
        speakers = [] if reset else self._speakers_or_one()
        selected = cast("list[str] | None", job.get("media"))
        ops: list[dict[str, Any]] = []
        heard: set[str] = set()
        for media in cast("list[dict[str, Any]]", self.project["media"]):
            if not reset and selected is not None and media["id"] not in selected:
                continue
            held = self._transcript_or_none(str(media["id"]))
            if held is None:
                if selected is not None and not reset:
                    self._held_transcript(media)
                continue
            transcript = copy.deepcopy(held)
            for word in cast("list[dict[str, Any]]", transcript["words"]):
                if reset or word.get("silence"):
                    word.pop("speaker", None)
                else:
                    word["speaker"] = speakers[0]["id"]
                    heard.add(str(word["speaker"]))
            ref = copy.deepcopy(cast("dict[str, Any]", _ai_of(media)["transcript"]))
            ref["digest"] = self._transcript_kept(transcript)
            if reset:
                ref.pop("speakers", None)
            else:
                ref["speakers"] = True
            ops.append({"op": "set_media_ai", "id": media["id"], "transcript": ref})
        change: dict[str, Any] = {"op": "set_project_ai", "speakers": speakers}
        if reset:
            change["voices"] = None
        self._video_step(by, [change, *ops])
        return {
            "speakers": [
                {"id": one["id"], "name": one.get("name", "")}
                for one in speakers
                if one["id"] in heard
            ]
        }

    def _speakers_or_one(self) -> list[dict[str, Any]]:
        """The speakers of the project, or one found, who is not named, where it has none."""
        speakers = self._project_ai_list("speakers")
        return speakers or [{"id": "sp-" + _hash_of("speaker", self.revision)[:8]}]

    def _speaker_names(self) -> dict[str, str]:
        """The names of the speakers of the project by their ids: "Speaker 1" … by their places
        where they have none."""
        speakers = self._project_ai_list("speakers")
        return {
            str(one["id"]): str(one.get("name") or f"Speaker {at}")
            for at, one in enumerate(speakers, 1)
        }

    def _project_ai_list(self, key: str) -> list[dict[str, Any]]:
        """A copy of a list that the project holds of video AI (``speakers``, ``people``,
        ``smart_bins``): empty where it holds none."""
        listed = cast("list[dict[str, Any]]", _ai_of(self.project).get(key, []))
        return copy.deepcopy(listed)

    def _people_named(self, people: list[dict[str, Any]]) -> list[dict[str, Any]]:
        """The operations that write to each media the named people whose faces it holds, where
        they are not what it holds."""
        named = [one["id"] for one in people if one.get("name")]
        ops: list[dict[str, Any]] = []
        for media in cast("list[dict[str, Any]]", self.project["media"]):
            seen = {face.get("person") for face in self.faces if face["media"] == media["id"]}
            held = [one for one in named if one in seen]
            if held != _ai_of(media).get("people", []):
                ops.append({"op": "set_media_ai", "id": media["id"], "people": held})
        return ops

    def _job_media(self, job: dict[str, Any]) -> list[str]:
        """The media that a video job is of: those that it names, else that of the clip that it,
        or its target, names."""
        named = job.get("media")
        if isinstance(named, str):
            return [named]
        if isinstance(named, list):
            return [str(one) for one in cast("list[object]", named)]
        subject = _video_subject(job)
        clip = self._clip_or_none(subject.get("timeline"), subject.get("clip"))
        if clip is None:
            return []
        source = cast("dict[str, Any]", clip.get("source") or {})
        return [str(source["media"])] if source.get("kind") == "media" else []

    def _cached(self, series: str, media: str, runs: list[list[int]]) -> None:
        """Keep what a job made of a series in the cache of AI: the runs that it holds, joined to
        those held, and a kilobyte an item."""
        held: dict[str, Any] | None = self._cached_or_none(series, media)
        if held is None:
            held = {"kind": series, "media": media, "bytes": 0, "done": []}
            self.ai_cache.append(held)
        held["done"] = _runs_joined([*held["done"], *runs])
        held["bytes"] = sum(last + 1 - first for first, last in held["done"]) * 1024

    def _cached_or_none(self, series: str, media: str) -> dict[str, Any] | None:
        """The series of the cache of AI of a kind and of media, if the cache holds it."""
        for one in self.ai_cache:
            if one["kind"] == series and one["media"] == media:
                return one
        return None

    def _media_named(self, id: object) -> dict[str, Any]:
        """The media of the project that a request names, refused as the engine refuses media
        that is not there."""
        for one in self.project["media"]:
            if one["id"] == id:
                return cast("dict[str, Any]", one)
        message = f"there is no media {id} in the project"
        raise RefusedError(-32602, message, {"reason": "missing", "media": id})

    def _clip_named(self, params: dict[str, Any]) -> dict[str, Any]:
        """The clip that a request names with its timeline, refused as the engine refuses a clip
        that is not there."""
        clip = self._clip_or_none(params.get("timeline"), params.get("clip"))
        if clip is None:
            message = f"there is no clip {params.get('clip')} of timeline {params.get('timeline')}"
            raise RefusedError(-32602, message, {"reason": "missing", "clip": params.get("clip")})
        return clip

    def _clip_or_none(self, timeline: object, clip: object) -> dict[str, Any] | None:
        """The clip ``clip`` of the timeline ``timeline`` of the project, if it is there."""
        for one in cast("list[dict[str, Any]]", self.project["timelines"]):
            if one["id"] != timeline:
                continue
            for track in cast("list[dict[str, Any]]", one["tracks"]):
                for found in cast("list[dict[str, Any]]", track.get("clips", [])):
                    if found["id"] == clip:
                        return found
        return None

    def _video_step(
        self, by: str, ops: list[dict[str, Any]]
    ) -> tuple[list[dict[str, Any]], dict[str, str]]:
        """Apply what a video job or method commits as one step of the history, told as every
        change is, and say the ids that its names were given; the project is left as it was
        where it is refused."""
        before = copy.deepcopy(self.project)
        try:
            done, names, _ = self._applied(copy.deepcopy(ops))
        except RefusedError:
            self.project = before
            raise
        self.changed(by, done, before)
        return done, names

    def _video_ai_done(self, op: dict[str, Any], names: dict[str, str], index: int) -> None:
        """Apply an operation of video AI or of a cue, simply: what it gives is put in, a field
        given ``null``, ``false``, nothing or an empty list is taken away, and an ``ai`` that
        holds nothing is not written; the engine's checks of what is given are not copied here,
        but for a thing named that is not there and a change that gives nothing (``empty``)."""
        for key in ("id", "timeline", "track", "clip"):
            if isinstance(op.get(key), str):
                op[key] = self._named(op[key], names, index)
        name = op["op"]
        if name in ("add_cue", "remove_cue"):
            self._cue_done(op, names, index)
            return
        if name in ("add_smart_bin", "remove_smart_bin", "set_speaker", "set_person"):
            self._ai_listed_done(op, names, index)
            return
        given = [key for key in op if key not in ("op", "id", "timeline", "track", "clip")]
        if not given:
            raise self._refused(index, "empty", f"{name} gives nothing to change")
        if name == "set_smart_bin":
            self._ai_listed_done(op, names, index)
        elif name == "set_media_ai":
            _ai_put(self._found_media(op["id"], index), op, given)
        elif name == "set_clip_ai":
            _ai_put(self._found_clip(op["timeline"], op["clip"], index), op, given)
        elif name == "set_track_ai":
            track = self._track(str(op["timeline"]), str(op["track"]), index)
            for key in given:
                _put(track, key, copy.deepcopy(op[key]))
        else:
            _ai_put(self.project, op, given)

    def _ai_listed_done(self, op: dict[str, Any], names: dict[str, str], index: int) -> None:
        """Apply an operation on a speaker, a person or a smart bin of the project, simply: a
        smart bin of no id is given ``f`` and the next number."""
        kind = op["op"]
        key = {"set_speaker": "speakers", "set_person": "people"}.get(kind, "smart_bins")
        what = {"speakers": "speaker", "people": "person"}.get(key, "smart_bin")
        listed = self._project_ai_list(key)
        if kind == "add_smart_bin":
            made = copy.deepcopy(cast("dict[str, Any]", op["bin"]))
            given = str(made.get("id", ""))
            if not given or given.startswith("$"):
                made["id"] = f"f{self.project['next_id']}"
                self.project["next_id"] += 1
                if given:
                    names[given] = made["id"]
            if any(one["id"] == made["id"] for one in listed):
                raise self._refused(index, "taken", "a smart bin holds the id", what=what)
            at = op.get("index")
            listed.insert(len(listed) if at is None else int(at), made)
            op["bin"] = made
        else:
            found = next((one for one in listed if one["id"] == op["id"]), None)
            if found is None:
                message = f"there is no {what} {op['id']}"
                raise self._refused(index, "missing", message, what=what, id=op["id"])
            if kind == "remove_smart_bin":
                listed.remove(found)
            for field in ("name", "role", "rules"):
                if field in op:
                    _put(found, field, copy.deepcopy(op[field]))
            # Match All is written only where it is not, as the engine writes a smart bin.
            if op.get("all") is True:
                found.pop("all", None)
            elif op.get("all") is False:
                found["all"] = False
        holder = dict(_ai_of(self.project))
        _put(holder, key, listed)
        _put(self.project, "ai", holder)

    def _cue_done(self, op: dict[str, Any], names: dict[str, str], index: int) -> None:
        """Add a cue to a subtitle track, or take one away, simply: a cue of no id is given ``q``
        and the next number, and the cues of a track are kept in the order of their starts."""
        if op["op"] == "add_cue":
            track = self._track(str(op["timeline"]), str(op["track"]), index)
            cue = copy.deepcopy(cast("dict[str, Any]", op["cue"]))
            given = str(cue.get("id", ""))
            if not given or given.startswith("$"):
                cue["id"] = f"q{self.project['next_id']}"
                self.project["next_id"] += 1
                if given:
                    names[given] = cue["id"]
            cues: list[dict[str, Any]] = track.setdefault("cues", [])
            cues.append(cue)
            cues.sort(key=_start)
            op["cue"] = cue
            return
        timeline = self._timeline(str(op["timeline"]), index)
        for track in cast("list[dict[str, Any]]", timeline["tracks"]):
            held: list[dict[str, Any]] = track.get("cues", [])
            kept = [one for one in held if one["id"] != op["id"]]
            if len(kept) != len(held):
                track["cues"] = kept
                return
        message = f"there is no cue {op['id']}"
        raise self._refused(index, "missing", message, what="cue", id=op["id"])

    def _found_media(self, id: object, index: int) -> dict[str, Any]:
        """The media that an operation names, refused as the engine refuses media not there."""
        for one in self.project["media"]:
            if one["id"] == id:
                return cast("dict[str, Any]", one)
        raise self._refused(index, "missing", f"there is no media {id}", what="media", id=id)

    def render_cancel(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        job = str(params.get("job"))
        if job not in self.jobs:
            message = f"there is no render {job}"
            raise RefusedError(-32602, message, {"reason": "missing", "what": "job", "id": job})
        if self.jobs[job] == "running":
            self.jobs[job] = "cancelled"
            told = {"job": job, "state": "cancelled", "frame": 0, "frames": 0, "fps": 0.0}
            self.tell("render.progress", told)
        return {}

    # The render queue (``PROTOCOL.md``, The render queue)

    def _queue(self) -> dict[str, Any]:
        """The queue as ``render.queue.list`` answers it and ``render.queue.changed`` tells it."""
        rendering = any(job["status"] == "rendering" for job in self.queue_jobs)
        return {
            "jobs": copy.deepcopy(self.queue_jobs),
            "running": rendering or bool(self.queue_run),
            "serial": self.queue_serial,
        }

    def _queue_changed(self) -> None:
        self.queue_serial += 1
        self.tell("render.queue.changed", self._queue())

    def _queued(self, id: object, *, code: int = -32602) -> dict[str, Any]:
        for job in self.queue_jobs:
            if job["id"] == id:
                return job
        message = f"there is no job {id} in the render queue"
        raise RefusedError(code, message, {"reason": "missing", "what": "job", "id": id})

    def _job_ids(self, params: dict[str, Any]) -> list[str]:
        """The jobs that a request names: one at least, each once."""
        ids = cast("list[str]", params.get("jobs") or [])
        if not ids or len(set(ids)) != len(ids):
            raise RefusedError(-32602, "name one job or more, each once", {"reason": "jobs"})
        return ids

    def _resolved(
        self, settings: dict[str, Any], preset: str | None, offset: int
    ) -> dict[str, Any]:
        """What a job of a timeline with ``settings`` would write, as the queue checks it when
        the job is added: the variables of the name of its file filled (``{counter}`` as
        ``001``), what is of each clip handed on to ``clips.name``, and its files as
        ``render.files`` says them. Answered as ``render.queue.name`` answers, with the
        ``settings`` that are rendered."""
        if "revision" in settings:
            message = "a job of the queue takes no revision"
            raise RefusedError(-32602, message, {"reason": "settings"})
        timeline = self._timeline(str(settings.get("timeline")), 0, code=-32602)
        path = Path(str(settings.get("path")))
        if not path.is_absolute():
            raise RefusedError(-32602, "the export path must name an absolute file")
        if not path.parent.is_dir():
            raise RefusedError(-32602, "the export directory must already exist")
        size = cast("dict[str, Any]", settings.get("size") or {})
        width, height = size.get("width", timeline["width"]), size.get("height", timeline["height"])
        rate = cast("dict[str, int]", settings.get("rate") or timeline["rate"])
        local = datetime.now(UTC) + timedelta(minutes=offset)
        audio = cast("dict[str, Any]", settings.get("audio") or {})
        filled = {
            "timeline": timeline["name"],
            "project": self.directory.name,
            "preset": preset or "",
            "codec": settings.get("codec") or audio.get("codec") or "audio",
            "resolution": f"{width}x{height}",
            "width": width,
            "height": height,
            "fps": str(rate["num"] // rate["den"])
            if rate["num"] % rate["den"] == 0
            else f"{rate['num'] / rate['den']:.3f}".rstrip("0"),
            "date": local.strftime("%Y-%m-%d"),
            "time": local.strftime("%H%M%S"),
            "counter": "001",
        }

        def refused(variable: str, why: str) -> RefusedError:
            told = {"reason": "variable", "variable": variable}
            return RefusedError(-32602, f"{{{variable}}} {why}", told)

        def parts(pattern: str) -> list[str]:
            found = cast("list[str]", re.findall(r"\{([^{}]*)\}", pattern))
            for variable in found:
                if variable not in filled and variable not in _CLIP_NAME_PARTS:
                    raise refused(variable, "is no variable of the name of a file")
            return found

        clips = settings.get("mode") == "clips"
        asked = cast("dict[str, Any]", settings.get("clips") or {})
        named: object = asked.get("name")
        stem = path.stem
        written = parts(stem)
        of_a_clip = [variable for variable in written if variable in _CLIP_NAME_PARTS]
        if "stem" in written:
            raise refused("stem", "is the name of the file itself")
        if of_a_clip and not clips:
            raise refused(of_a_clip[0], "is of a job that renders each clip as a file of its own")
        if of_a_clip and isinstance(named, str):
            raise refused(of_a_clip[0], "is written in the name of the file or in clips.name")
        names = named if isinstance(named, str) else stem if of_a_clip else None
        variables = list(dict.fromkeys(written))
        if names is not None:
            variables.extend(one for one in dict.fromkeys(parts(names)) if one not in variables)
        if clips and "counter" in variables:
            raise refused("counter", "is of a job of one film")
        for variable in written:
            fill = "" if variable in _CLIP_NAME_PARTS else str(filled[variable])
            stem = stem.replace(f"{{{variable}}}", fill)
        made = path.with_name((stem or "export") + path.suffix)
        rendered = {**copy.deepcopy(settings), "path": str(made)}
        said: dict[str, Any] = {"name": made.name, "path": str(made)}
        if names is not None:
            for variable in (one for one in parts(names) if one not in _CLIP_NAME_PARTS):
                plain = re.sub(r"[{}/\\]", "_", str(filled[variable]))
                names = names.replace(f"{{{variable}}}", plain)
            rendered["clips"] = {**asked, "name": names}
            said["clips_name"] = names
        said.update(
            output=str(made.parent) if clips else str(made),
            files=self._files(rendered),
            variables=variables,
            settings=rendered,
        )
        return said

    def _in_the_way(
        self, found: dict[str, Any], waiting: list[dict[str, Any]], but: object = None
    ) -> tuple[list[str], dict[str, Any] | None, str | None]:
        """What is in the way of a job that would write what ``found`` says: its files that are
        there, and the job of ``waiting`` that waits or renders and writes one of them, with
        that file. A job with a ``{counter}`` in the name of its file is in the way of none."""
        files = cast("list[str]", found["files"])
        exists = [file for file in files if Path(file).exists()]
        for job in waiting:
            rival = (
                job["id"] != but
                and job["kind"] == "timeline"
                and job["status"] in ("queued", "rendering")
                and not _counted(job["settings"])
            )
            theirs = cast("list[str]", job.get("files") or [job["output"]])
            shared = next((file for file in files if file in theirs), None) if rival else None
            if shared is not None:
                return exists, job, shared
        return exists, None, None

    def _free_of_the_way(
        self,
        settings: dict[str, Any],
        found: dict[str, Any],
        waiting: list[dict[str, Any]],
        but: object = None,
    ) -> None:
        """Refuse a job that would write what ``found`` says where a file of it is there and is
        not replaced, or a job of ``waiting`` writes one of its files; a job with a
        ``{counter}`` in the name of its file is never refused so."""
        if _counted(settings):
            return
        exists, twin, shared = self._in_the_way(found, waiting, but)
        if exists and not settings.get("replace"):
            told = {"reason": "exists", "path": exists[0]}
            raise RefusedError(-32001, "the export file already exists", told)
        if twin is not None:
            told = {"reason": "duplicate", "path": shared, "job": twin["id"]}
            raise RefusedError(-32001, f"job {twin['id']} writes {shared} already", told)

    def render_queue_name(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """What a job would write if it were added now, and what is in its way."""
        settings = cast("dict[str, Any]", params.get("settings") or {})
        found = self._resolved(settings, params.get("preset"), int(params.get("utc_offset", 0)))
        exists, twin, _ = self._in_the_way(found, self.queue_jobs, params.get("job"))
        said = {key: found[key] for key in ("name", "path", "output", "files", "variables")}
        said.update(exists=exists, duplicate=twin["id"] if twin is not None else None)
        if "clips_name" in found:
            said["clips_name"] = found["clips_name"]
        return said

    def render_queue_list(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._queue()

    def render_queue_add(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        self.queue_added.append(copy.deepcopy(params))
        asked = cast("list[dict[str, Any]]", params.get("jobs") or [])
        if not 1 <= len(asked) <= 64:
            message = "render.queue.add takes 1 to 64 jobs"
            raise RefusedError(-32602, message, {"reason": "jobs"})
        offset = int(params.get("utc_offset", 0))
        added: list[dict[str, Any]] = []
        for index, one in enumerate(asked):
            settings = cast("dict[str, Any]", one.get("settings") or {})
            kind = one.get("kind", "timeline")
            files: list[str] = []
            if kind == "photos":
                output, default = str(settings.get("folder")), "Photos"
            else:
                try:
                    found = self._resolved(settings, one.get("preset"), offset)
                    self._free_of_the_way(settings, found, [*self.queue_jobs, *added])
                except RefusedError as refused:
                    cast("dict[str, Any]", refused.error.setdefault("data", {}))["index"] = index
                    raise
                output, files = found["output"], found["files"]
                default = self._timeline(str(settings.get("timeline")), 0)["name"]
            job: dict[str, Any] = {
                "id": f"job-{self.queue_next + len(added)}",
                "name": one.get("name") or default,
                "kind": kind,
                "settings": copy.deepcopy(settings),
                "utc_offset": offset,
                "status": "queued",
                "output": output,
                "added": datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
            }
            if files:
                job["files"] = files
            if one.get("preset") is not None:
                job["preset"] = one["preset"]
            added.append(job)
        self.queue_next += len(added)
        self.queue_jobs.extend(added)
        self._queue_changed()
        return {"jobs": copy.deepcopy(added)}

    def render_queue_change(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        job = self._queued(params.get("job"))
        if job["status"] != "queued":
            told = {"reason": "not_queued", "job": job["id"]}
            raise RefusedError(-32001, f"job {job['id']} does not wait in the queue", told)
        if "settings" in params:
            settings = cast("dict[str, Any]", params["settings"])
            preset = params.get("preset", job.get("preset"))
            found = self._resolved(settings, preset, job["utc_offset"])
            self._free_of_the_way(settings, found, self.queue_jobs, job["id"])
            job["output"], job["files"] = found["output"], found["files"]
            job["settings"] = copy.deepcopy(settings)
        for key in ("name", "preset"):
            if key in params:
                job[key] = params[key]
        self._queue_changed()
        return copy.deepcopy(job)

    def render_queue_remove(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        ids = self._job_ids(params)
        for id in ids:
            if self._queued(id)["status"] == "rendering":
                told = {"reason": "rendering", "job": id}
                raise RefusedError(-32001, f"job {id} is rendering: stop the queue first", told)
        self.queue_jobs = [job for job in self.queue_jobs if job["id"] not in ids]
        self.queue_run = [id for id in self.queue_run if id not in ids]
        self._queue_changed()
        return {"removed": ids}

    def render_queue_reorder(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        ids = cast("list[str]", params.get("jobs") or [])
        if sorted(ids) != sorted(job["id"] for job in self.queue_jobs):
            message = "render.queue.reorder takes every job of the queue, each once"
            raise RefusedError(-32602, message, {"reason": "order"})
        self.queue_jobs.sort(key=lambda job: ids.index(job["id"]))
        self._queue_changed()
        return {}

    def render_queue_clear(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        which = params.get("which")
        if which not in ("finished", "all"):
            raise RefusedError(-32602, "render.queue.clear takes which: finished or all")
        kept = ("queued", "rendering") if which == "finished" else ("rendering",)
        removed = [job["id"] for job in self.queue_jobs if job["status"] not in kept]
        self.queue_jobs = [job for job in self.queue_jobs if job["status"] in kept]
        self.queue_run = [id for id in self.queue_run if id not in removed]
        if removed:
            self._queue_changed()
        return {"removed": removed}

    def render_queue_start(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        if "jobs" in params:
            started = self._job_ids(params)
            for id in started:
                if self._queued(id)["status"] != "queued":
                    told = {"reason": "not_queued", "job": id}
                    raise RefusedError(-32001, f"job {id} does not wait in the queue", told)
        else:
            started = [job["id"] for job in self.queue_jobs if job["status"] == "queued"]
        if not started:
            message = "no job of the render queue waits"
            raise RefusedError(-32001, message, {"reason": "empty"})
        self.queue_run.extend(id for id in started if id not in self.queue_run)
        self._queue_changed()
        asyncio.get_running_loop().call_soon(self._queue_step)
        return {"started": started, "serial": self.queue_serial}

    def render_queue_stop(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        self.queue_run.clear()
        rendering = next((job for job in self.queue_jobs if job["status"] == "rendering"), None)
        if rendering is None:
            self._queue_changed()
            return {"stopped": None}
        self._queue_ended(rendering["id"], "cancelled")
        return {"stopped": rendering["id"]}

    def render_queue_retry(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        ids = self._job_ids(params)
        again = [self._queued(id) for id in ids]
        for job in again:
            if job["status"] in ("queued", "rendering"):
                told = {"reason": "not_ended", "job": job["id"]}
                raise RefusedError(-32001, f"job {job['id']} has not ended", told)
        for job in again:
            job["status"] = "queued"
            for key in ("progress", "started", "ended", "revision", "render", "result", "error"):
                job.pop(key, None)
        self._queue_changed()
        return {"jobs": copy.deepcopy(again)}

    def _queue_step(self) -> None:
        """Start the next job of the run, by the project as it is now, unless one renders."""
        if any(job["status"] == "rendering" for job in self.queue_jobs):
            return
        job = next(
            (
                job
                for job in self.queue_jobs
                if job["status"] == "queued" and job["id"] in self.queue_run
            ),
            None,
        )
        if job is None:
            if self.queue_run:
                self.queue_run.clear()
                self._queue_changed()
            return
        self.queue_run.remove(job["id"])
        self.queue_renders += 1
        job.update(
            status="rendering",
            started=datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
            revision=self.revision,
            render=f"q{self.queue_renders}",
        )
        if job["kind"] == "timeline":
            # The name of its file is made anew as the job starts: the timeline may be renamed.
            found = self._resolved(job["settings"], job.get("preset"), job["utc_offset"])
            job["output"], job["files"] = found["output"], found["files"]
        self._queue_changed()
        frames = self.render_frames if self.render_frames is not None else 10
        told = {"job": job["id"], "render": job["render"], "state": "running", "fps": 50.0}
        self.tell("render.queue.progress", {**told, "frame": 0, "frames": frames})
        if not self.queue_hold:
            asyncio.get_running_loop().call_later(
                0.01, self._queue_ended, job["id"], self.queue_end
            )

    def _queue_ended(self, id: str, state: str) -> None:
        """End the job that renders as ``state``, tell of it, and go on with the run."""
        job = next((job for job in self.queue_jobs if job["id"] == id), None)
        if job is None or job["status"] != "rendering":
            return
        frames = self.render_frames if self.render_frames is not None else 10
        told: dict[str, Any] = {
            "job": id,
            "render": job.pop("render"),
            "state": state,
            "frame": frames if state == "done" else 0,
            "frames": frames,
            "fps": 50.0,
        }
        job["status"] = state
        job["ended"] = datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")
        job["progress"] = {"frame": told["frame"], "frames": frames, "fps": 50.0}
        if state == "done":
            written = b"a film of the fake engine"
            # Of a job of clips every film is written, and the last is told of.
            clipped = job["kind"] == "timeline" and job["settings"].get("mode") == "clips"
            films = cast("list[str]", job.get("files") or []) if clipped else []
            if job["kind"] == "timeline":
                for film in films or [job["output"]]:
                    Path(film).write_bytes(written)
            path = films[-1] if films else job["output"]
            told.update(path=path, encoder="h264_fake")
            job["result"] = {
                "path": path,
                "bytes": len(written) * max(len(films), 1),
                "frame": frames,
                "frames": frames,
                "fps": 50.0,
                "encoder": "h264_fake",
            }
            if films:
                told["written"] = list(films)
                job["result"]["written"] = list(films)
        else:
            job["error"] = "the encoder failed" if state == "failed" else "the job was stopped"
            told["message"] = job["error"]
        self.tell("render.queue.progress", told)
        self._queue_changed()
        asyncio.get_running_loop().call_soon(self._queue_step)

    # Render presets (``PROTOCOL.md``, Render presets)

    def _presets(self) -> list[dict[str, Any]]:
        """The presets of the studio, as the engine's tests keep them, then the user's."""
        if self.studio_presets is None:
            table = json.loads(_STUDIO_PRESETS.read_text(encoding="utf-8"))
            self.studio_presets = cast("list[dict[str, Any]]", table["presets"])
        mine = sorted(self.user_presets, key=lambda preset: preset["name"].lower())
        return [*self.studio_presets, *mine]

    def _preset(self, id: object) -> dict[str, Any]:
        for preset in self._presets():
            if preset["id"] == id:
                return preset
        message = f"there is no render preset {id}"
        raise RefusedError(-32602, message, {"reason": "missing", "what": "preset", "id": id})

    def _mine(self, id: object) -> dict[str, Any]:
        """A preset of the user's: one of the studio's is not changed."""
        preset = self._preset(id)
        if preset["builtin"]:
            message = f"the preset {id} comes with the studio and is not changed"
            raise RefusedError(-32001, message, {"reason": "builtin", "id": id})
        return preset

    def _free_name(self, wanted: str, *, but: object = None) -> None:
        if any(preset["name"] == wanted and preset["id"] != but for preset in self._presets()):
            message = f"there is a render preset named {wanted} already"
            raise RefusedError(-32001, message, {"reason": "name_taken", "name": wanted})

    def render_presets_list(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return {"presets": copy.deepcopy(self._presets()), "unusable": []}

    def render_presets_get(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return copy.deepcopy(self._preset(params.get("preset")))

    def render_presets_save(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        settings = cast("dict[str, Any]", params.get("settings") or {})
        alone = "video" in settings
        if _OF_AN_EXPORT & set(settings) or alone == ("codec" in settings):
            message = "the settings of a render preset are params of render.start, of no one export"
            raise RefusedError(-32602, message, {"reason": "settings"})
        replaced = self._mine(params["preset"]) if "preset" in params else None
        title = str(params.get("name", "")).strip()
        self._free_name(title, but=None if replaced is None else replaced["id"])
        saved: dict[str, Any] = {
            "id": title if replaced is None else replaced["id"],
            "builtin": False,
            "group": "user",
            "name": title,
            "extension": str(params.get("extension", "")).lower(),
            "settings": copy.deepcopy(settings),
            "quick_export": bool(params.get("quick_export", False)),
        }
        for key in ("note", "high_rate_bitrate", "keyframe_seconds"):
            if params.get(key):
                saved[key] = copy.deepcopy(params[key])
        if replaced is None:
            self.user_presets.append(saved)
        else:
            self.user_presets[self.user_presets.index(replaced)] = saved
        self.tell("render.presets.changed", {})
        return copy.deepcopy(saved)

    def render_presets_rename(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        preset = self._mine(params.get("preset"))
        title = str(params.get("name", "")).strip()
        self._free_name(title, but=preset["id"])
        preset["name"] = title
        self.tell("render.presets.changed", {})
        return copy.deepcopy(preset)

    def render_presets_remove(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        preset = self._mine(params.get("preset"))
        self.user_presets.remove(preset)
        self.tell("render.presets.changed", {})
        return {"removed": preset["id"]}

    def render_presets_export(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        path = Path(str(params.get("path")))
        if not path.is_absolute():
            message = f"{path} is not an absolute path"
            raise RefusedError(-32602, message, {"reason": "relative", "path": str(path)})
        if path.exists() and not params.get("overwrite"):
            told = {"reason": "exists", "path": str(path)}
            raise RefusedError(-32001, f"{path} is there already", told)
        kept = [copy.deepcopy(self._preset(id)) for id in cast("list[str]", params["presets"])]
        for preset in kept:
            for key in ("id", "builtin", "group", "official"):
                preset.pop(key, None)
        file = {"format": "columbina.render_presets", "version": 1, "presets": kept}
        path.write_text(json.dumps(file), encoding="utf-8")
        return {"path": str(path), "presets": len(kept)}

    def render_presets_import(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        path = Path(str(params.get("path")))
        try:
            file = json.loads(path.read_text(encoding="utf-8"))
            read = cast("list[dict[str, Any]]", file["presets"])
            if file["format"] != "columbina.render_presets" or not read:
                raise ValueError(file["format"])
        except (OSError, ValueError, KeyError, TypeError) as error:
            told = {"reason": "render_presets", "path": str(path), "message": str(error)}
            raise RefusedError(-32002, f"{path} is not a file of render presets", told) from None
        imported: list[dict[str, Any]] = []
        for one in read:
            title, taken = one["name"], {preset["name"] for preset in self._presets()}
            number = 2
            while title in taken:
                title = f"{one['name']} ({number})"
                number += 1
            kept = {**copy.deepcopy(one), "id": title, "builtin": False, "group": "user"}
            kept["name"] = title
            self.user_presets.append(kept)
            imported.append(kept)
        self.tell("render.presets.changed", {})
        return {"imported": copy.deepcopy(imported)}

    def render_presets_apply(self, _asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        preset = self._preset(params.get("preset"))
        timeline = self._timeline(str(params.get("timeline")), 0, code=-32602)
        settings = {**copy.deepcopy(preset["settings"]), "timeline": timeline["id"]}
        # The frames a second of the film: those of the preset, or the timeline's.
        rate = settings.get("rate") or timeline["rate"]
        fps = rate["num"] / rate["den"]
        if fps > 30.5 and "high_rate_bitrate" in preset:
            settings["bitrate"] = copy.deepcopy(preset["high_rate_bitrate"])
        if "keyframe_seconds" in preset:
            frames = int(fps * preset["keyframe_seconds"] + 0.5)
            settings["keyframe_interval"] = min(max(frames, 1), 6000)
        warnings: list[dict[str, Any]] = []
        size = settings.get("size")
        if size is not None:
            of = {"width": timeline["width"], "height": timeline["height"]}
            to = {"width": size["width"], "height": size["height"]}
            scaling = size.get("scaling", "fit")
            same = to["width"] * of["height"] == to["height"] * of["width"]
            wider, taller = to["width"] > of["width"], to["height"] > of["height"]
            if scaling == "fill" and not same:
                message = "the picture of the timeline is cut to its middle"
                warnings.append({"warning": "crop", "message": message, "timeline": of, "size": to})
            if (wider and taller) if scaling == "fit" else (wider or taller):
                message = "the picture of the timeline is enlarged"
                warnings.append(
                    {"warning": "enlarged", "message": message, "timeline": of, "size": to}
                )
        return {
            "preset": preset["name"],
            "extension": preset["extension"],
            "settings": settings,
            "warnings": warnings,
        }

    def audio_standards(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return {"standards": copy.deepcopy(self.standards)}

    def audio_eq_response(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._processor_curve("audio.eq_response", params)

    def audio_dynamics_curve(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._processor_curve("audio.dynamics_curve", params)

    def _processor_curve(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        """Use an explicit reply fixture; the fake never implements a second DSP formula."""
        self.sounds.append((method, copy.deepcopy(params)))
        if method not in self.results:
            raise RefusedError(-32000, f"no static curve fixture configured for {method}")
        return copy.deepcopy(self.results[method])

    def audio_fx_meters(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._processor_curve("audio.fx_meters", params)

    def audio_soft_clip_curve(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._processor_curve("audio.soft_clip_curve", params)

    def audio_level_profile(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._sound("audio.level_profile", params)

    def audio_noise_learn(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._sound("audio.noise_learn", params)

    def audio_presets_list(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._processor_curve("audio_presets.list", params)

    def audio_presets_save(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._processor_curve("audio_presets.save", params)

    def audio_presets_update(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._processor_curve("audio_presets.update", params)

    def audio_presets_delete(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._processor_curve("audio_presets.delete", params)

    def audio_analyze(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._sound("audio.analyze", params)

    def audio_normalize(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._sound("audio.normalize", params)

    def audio_level_match(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        return self._sound("audio.level_match", params)

    def audio_cancel(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        job = str(params.get("job"))
        if self.jobs.get(job) != "running":
            raise RefusedError(
                -32602, f"there is no analysis {job} running", {"reason": "missing", "job": job}
            )
        self.jobs[job] = "cancelled"
        self.tell("audio.analysis", {"job": job, "state": "cancelled"})
        return {}

    def multicam_create(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """A multicam clip of the media, a timeline added at once, or by sound as a job."""
        return self._sync("multicam.create", asking, params, params.get("sync") == "sound")

    def timeline_auto_align(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Clips aligned to the first, each moved by nothing, at once or by waveform as a job."""
        return self._sync("timeline.auto_align", asking, params, params.get("by") == "waveform")

    def media_auto_sync_audio(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """A synced clip of the first media, at once or by waveform as a job."""
        return self._sync("media.auto_sync_audio", asking, params, params.get("by") == "waveform")

    def sync_cancel(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        job = str(params.get("job"))
        if self.jobs.get(job) != "running":
            raise RefusedError(
                -32001, f"there is no sync {job} running", {"reason": "missing", "job": job}
            )
        self.jobs[job] = "cancelled"
        self.tell("sync.analysis", {"job": job, "state": "cancelled"})
        return {}

    def _sync(
        self, method: str, asking: "Connection", params: dict[str, Any], by_sound: bool
    ) -> dict[str, Any]:
        """What the engine answers of a sync: what it made, or the name of a job."""
        self.syncs.append((method, copy.deepcopy(params)))
        if not by_sound:
            return self._synced(method, str(asking.client), params)
        job = f"sync-{len(self.syncs)}"
        self.jobs[job] = "running"
        asyncio.get_running_loop().call_later(
            0.01, self._sync_read, job, method, str(asking.client), params
        )
        return {"job": job}

    def _sync_read(self, job: str, method: str, by: str, params: dict[str, Any]) -> None:
        if self.jobs.get(job) != "running":
            return
        running = {"read": 1, "files": 2, "matched": 0, "pairs": 1, "done": 1.0, "total": 2.0}
        self.tell("sync.analysis", {"job": job, "state": "running", **running})
        if self.sync_hold:
            return
        self.jobs[job] = "done"
        made = self._synced(method, by, params)
        self.tell("sync.analysis", {"job": job, "state": "done", "method": method, **made})

    def _synced(self, method: str, by: str, params: dict[str, Any]) -> dict[str, Any]:
        """What a sync makes: a timeline of a multicam clip or of a synced clip, or clips
        aligned (moved by nothing); with what was not synced."""
        before = copy.deepcopy(self.project)
        done: list[dict[str, Any]] = []
        answer: dict[str, Any] = {"unsynced": copy.deepcopy(self.sync_unsynced)}
        if method == "timeline.auto_align":
            clips = cast("list[str]", params.get("clips") or [])
            answer["reference"] = clips[0] if clips else None
            answer["aligned"] = [
                {"clip": clip, "delta": 0, "confidence": 1.0} for clip in clips[1:]
            ]
        else:
            media = cast("list[str]", params.get("media") or [])
            made = f"t{self.project['next_id']}"
            self.project["next_id"] += 1
            timeline: dict[str, Any] = {
                "id": made,
                "name": params.get("name") or "Multicam 1",
                "rate": {"num": 25, "den": 1},
                "width": 1920,
                "height": 1080,
                "sample_rate": 48000,
                "tracks": [],
                "multicam": {
                    "angles": [{"name": f"Angle {n + 1}"} for n in range(len(media))],
                    "sync": "sound"
                    if params.get("by") == "waveform"
                    else params.get("sync", "timecode"),
                    "bin": params.get("bin"),
                },
            }
            self.project["timelines"].append(timeline)
            done.append({"op": "add_timeline", "timeline": copy.deepcopy(timeline)})
            if method == "multicam.create":
                answer["timeline"] = made
                answer["alignments"] = [
                    {"media": one, "offset": {"ticks": 0, "scale": 705600000}, "confidence": 1.0}
                    for one in media
                ]
            else:
                answer["synced"] = [
                    {
                        "media": media[0],
                        "audio": media[-1],
                        "timeline": made,
                        "offset": {"ticks": 0, "scale": 705600000},
                        "confidence": 1.0,
                    }
                ]
        self.changed(by, done, before)
        return {
            "revision": self.revision,
            "done": done,
            "next_id": self.project["next_id"],
            "names": {},
            "clamped": [],
            **answer,
        }

    def _sound(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        """Echo analysis requests, including sum targets/candidates; never emulate their DSP."""
        self.sounds.append((method, copy.deepcopy(params)))
        job = f"audio-{len(self.sounds)}"
        self.jobs[job] = "running"
        asyncio.get_running_loop().call_later(0.01, self._measured, job, method)
        return {"job": job}

    def _measured(self, job: str, method: str) -> None:
        if self.jobs.get(job) != "running":
            return
        self.tell("audio.analysis", {"job": job, "state": "running", "done": 1.0, "total": 2.0})
        if self.sound_hold:
            return
        self.jobs[job] = self.sound_end
        told: dict[str, Any] = {"job": job, "state": self.sound_end}
        if self.sound_end == "done":
            told.update(method=method, **self.sound_found)
        else:
            told["message"] = "a clip cannot be read"
        self.tell("audio.analysis", told)

    def track_start(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Follow the patterns of a Tracker (``fusion``) or the region of a Planar Tracker
        (``planar``), refused as the engine refuses it."""
        self.track_starts.append(copy.deepcopy(params))
        aims = [key for key in ("fusion", "planar") if key in params]
        if len(aims) != 1 or not isinstance(params[aims[0]], dict) or _WINDOW & set(params):
            message = "track.start takes a window, fusion or planar, one of them"
            raise RefusedError(-32602, message, {"reason": "fusion"})
        if any(job.startswith("track-") and now == "running" for job, now in self.jobs.items()):
            raise RefusedError(-32001, "a track is going on", {"reason": "busy"})
        if params.get("revision") != self.revision:
            told = {"reason": "stale_revision", "expected": params.get("revision")}
            raise RefusedError(-32001, "the project changed", {**told, "actual": self.revision})
        if aims == ["planar"]:
            return self._planar_started(params, asking)
        aim = cast("dict[str, Any]", params["fusion"])
        clip, node = self._tracker_of(aim)
        source = clip["source"]
        media = next(
            (one for one in self.project["media"] if one["id"] == source.get("media")), None
        )
        video = None if media is None else media["facts"].get("video")
        if source["kind"] != "media" or video is None or video.get("still"):
            message = "this Tracker cannot be tracked: it has no moving picture"
            raise RefusedError(-32001, message, {"reason": "untrackable"})
        patterns: list[dict[str, Any]] = node["params"].get("trackers", [])
        named = aim.get("trackers")
        followed = [at for at, one in enumerate(patterns) if one.get("enabled", True)]
        if named is not None:
            for at in cast("list[int]", named):
                if at >= len(patterns) or not patterns[at].get("enabled", True):
                    message = f"pattern {at} cannot be followed"
                    raise RefusedError(-32001, message, {"reason": "tracker", "tracker": at})
            followed = sorted(set(cast("list[int]", named)))
        if not followed:
            message = "the Tracker has no pattern to follow"
            raise RefusedError(-32001, message, {"reason": "no_trackers"})
        # The frames of the media that the clip shows, as a clip of one speed shows them: the
        # speed points of a clip are not followed here.
        begins, speed, rate = source["in"], clip["speed"], video["rate"]
        first = begins["ticks"] * rate["num"] // (begins["scale"] * rate["den"])
        last = first + (clip["length"] - 1) * speed["num"] // speed["den"]
        frame = params.get("frame")
        if not isinstance(frame, int) or not first <= frame <= last:
            message = f"frame {frame} is outside the clip, from {first} to {last}"
            raise RefusedError(-32001, message, {"reason": "frame"})
        direction = str(params.get("direction"))
        if clip.get("reverse"):
            direction = _BACKWARD.get(direction, direction)
        starts: dict[int, list[float]] = {}
        for at in followed:
            pattern = patterns[at]
            place = pattern.get("path", {}).get(str(frame))
            starts[at] = place or [pattern["pattern"]["x"], pattern["pattern"]["y"]]
        job = f"track-{len(self.track_starts)}"
        self.jobs[job] = "running"
        self.track_plans[job] = {
            "asking": asking,
            "timeline": aim["timeline"],
            "clip": aim["clip"],
            "node": aim["node"],
            "followed": followed,
            "starts": starts,
            "frame": frame,
            "first": first,
            "last": last,
            "direction": direction,
        }
        asyncio.get_running_loop().call_later(0.01, self._followed, job)
        told = {"job": job, "first": first, "last": last, "frame_size": [1280, 720]}
        return {**told, "direction": direction, "trackers": followed}

    def track_stop(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        job = str(params.get("job"))
        plan = self.track_plans.get(job)
        if plan is None or self.jobs.get(job) != "running" or plan["asking"] is not asking:
            raise RefusedError(-32001, "no such track is going on", {"reason": "job"})
        # It ends between frames, after the answer, as the engine's thread ends it.
        self.jobs[job] = "stopped"
        if "measure" in plan:
            ended = self._measure_ended
        elif "planar" in plan:
            ended = self._planar_ended
        else:
            ended = self._track_ended
        asyncio.get_running_loop().call_soon(ended, job, "stopped", "stop")
        return {}

    def track_stabilize(self, asking: "Connection", params: dict[str, Any]) -> dict[str, Any]:
        """Measure the motion of the picture of a clip, refused as the engine refuses it."""
        self.stabilize_starts.append(copy.deepcopy(params))
        method = params.get("method")
        if method is not None and method not in _METHODS:
            raise RefusedError(-32602, f"there is no method {method}", {"reason": "method"})
        if any(job.startswith("track-") and now == "running" for job, now in self.jobs.items()):
            raise RefusedError(-32001, "a track is going on", {"reason": "busy"})
        if params.get("revision") != self.revision:
            told = {"reason": "stale_revision", "expected": params.get("revision")}
            raise RefusedError(-32001, "the project changed", {**told, "actual": self.revision})
        found = self._clip_on(params)
        if found is None:
            raise RefusedError(-32001, "there is no such clip", {"reason": "target"})
        track, clip = found
        source = clip["source"]
        media = next(
            (one for one in self.project["media"] if one["id"] == source.get("media")), None
        )
        video = None if media is None else media["facts"].get("video")
        if track["kind"] != "video" or source["kind"] != "media" or not video or video.get("still"):
            message = "this clip cannot be measured: it has no moving picture"
            raise RefusedError(-32001, message, {"reason": "untrackable"})
        # The frames of the media that the clip shows, as a clip of one speed shows them.
        begins, speed, rate = source["in"], clip["speed"], video["rate"]
        first = begins["ticks"] * rate["num"] // (begins["scale"] * rate["den"])
        last = first + (clip["length"] - 1) * speed["num"] // speed["den"]
        measured = method or clip.get("stabilize", _STABILIZER)["method"]
        job = f"track-s{len(self.stabilize_starts)}"
        self.jobs[job] = "running"
        self.track_plans[job] = {
            "asking": asking,
            "timeline": params["timeline"],
            "clip": params["clip"],
            "measure": measured,
            "first": first,
            "last": last,
        }
        asyncio.get_running_loop().call_later(0.01, self._stabilizer_measured, job)
        told: dict[str, Any] = {"job": job, "first": first, "last": last}
        return {**told, "frame_size": [1280, 720], "method": measured}

    def _clip_on(self, aim: dict[str, Any]) -> tuple[dict[str, Any], dict[str, Any]] | None:
        """The track and the clip that ``timeline`` and ``clip`` name, if there are such."""
        for timeline in self.project["timelines"]:
            if timeline["id"] != aim.get("timeline"):
                continue
            for track in timeline["tracks"]:
                for clip in track.get("clips", []):
                    if clip["id"] == aim.get("clip"):
                        return track, clip
        return None

    def _stabilizer_measured(self, job: str) -> None:
        """Measure a clip, made up, and write its analysis as one change of the project.

        The picture pans ``track_step`` of the width further to the right each frame from the
        first, but at the frames of ``stabilize_lost``, where it is lost and holds the motion of
        the frame before. A measure held (``track_hold``) measures its first frame, and waits
        there to be stopped, writing nothing.
        """
        plan = self.track_plans[job]
        if self.jobs.get(job) != "running":
            return
        first, last = plan["first"], plan["last"]
        frames = list(range(first, last + 1))[: 1 if self.track_hold else None]
        path: dict[str, list[float]] = {}
        pan, lost = 0.0, 0
        for frame in frames:
            if frame in self.stabilize_lost:
                lost += 1
            else:
                pan = round(1280 * self.track_step * (frame - first), 4)
            path[str(frame)] = [pan, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0]
        plan["report"] = {"frames": len(frames), "lost": lost, "frame": frames[-1]}
        progress: dict[str, Any] = {"job": job, "frame": frames[-1], "timeline_frame": None}
        progress.update(done=len(frames), total=last - first + 1, lost=lost)
        self._told_to(plan, "track.progress", {**progress, "revision": self.revision})
        if self.track_hold:
            return
        found = self._clip_on(plan)
        if found is None:
            self._measure_ended(job, "stopped", "target")
            return
        value = copy.deepcopy(found[1].get("stabilize", _STABILIZER))
        value["method"] = plan["measure"]
        value["analysis"] = {"method": plan["measure"], "size": [1280, 720], "path": path}
        op: dict[str, Any] = {"op": "set_stabilize", "timeline": plan["timeline"]}
        op.update(clip=plan["clip"], value=value)
        before = copy.deepcopy(self.project)
        done, _, _ = self._applied([op])
        self.changed(str(cast("Connection", plan["asking"]).client), done, before)
        plan["analysed"] = [first, last]
        self._measure_ended(job, "done", None)

    def _measure_ended(self, job: str, phase: str, reason: str | None) -> None:
        """End a measure: ``track.state`` to the connection that started it, as the engine does."""
        plan = self.track_plans[job]
        self.jobs[job] = phase
        report = plan.get("report") or {"frames": 0, "lost": 0, "frame": plan["first"]}
        said: dict[str, Any] = {
            "job": job,
            "phase": phase,
            "reason": reason,
            **report,
            "revision": self.revision,
            "analysed": plan.get("analysed"),
            "method": plan["measure"],
        }
        self._told_to(plan, "track.state", said)

    def _tracker_of(self, aim: dict[str, Any]) -> tuple[dict[str, Any], dict[str, Any]]:
        """The clip and the Tracker that a track names, refused as the engine refuses them."""
        timelines = [one for one in self.project["timelines"] if one["id"] == aim.get("timeline")]
        for timeline in timelines:
            for track in timeline["tracks"]:
                for clip in track.get("clips", []):
                    if clip["id"] != aim.get("clip"):
                        continue
                    nodes = clip.get("fusion", {}).get("nodes", [])
                    node = next((one for one in nodes if one["id"] == aim.get("node")), None)
                    if node is None:
                        break
                    if node["kind"] != "tracker":
                        data = {"reason": "wrong_node", "node": node["id"], "kind": node["kind"]}
                        raise RefusedError(-32001, f"{node['id']} is not a tracker", data)
                    return clip, node
        message = "the clip's composition has no such node"
        raise RefusedError(-32001, message, {"reason": "target"})

    def _followed(self, job: str) -> None:
        """Write the paths of a track of a Tracker, made up, as one change of the project.

        Each pattern followed is found ``track_step`` further to the right a frame from where
        it starts, on to the end of the clip each way that the track goes, but at the frame of
        ``track_lost``, where it is lost, and beyond it that way. A track held (``track_hold``)
        goes one frame each way, and waits there to be stopped.
        """
        plan = self.track_plans[job]
        if self.jobs.get(job) != "running":
            return
        start, first, last = plan["frame"], plan["first"], plan["last"]
        ways: dict[str, list[tuple[int, int]]] = {
            "forward": [(1, last)],
            "reverse": [(-1, first)],
            "forward_and_back": [(1, last), (-1, first)],
            "one_forward": [(1, min(start + 1, last))],
            "one_reverse": [(-1, max(start - 1, first))],
        }
        followed: list[int] = plan["followed"]
        paths: dict[int, dict[str, list[float]]] = {at: {} for at in followed}
        found = dict.fromkeys(followed, 0)
        lost: dict[int, list[int]] = {at: [] for at in followed}
        stepped, reached = 0, start
        for way, end in ways[plan["direction"]]:
            frames = list(range(start + way, end + way, way))[: 1 if self.track_hold else None]
            for at in followed:
                x, y = plan["starts"][at]
                paths[at][str(start)] = [x, y]
                for frame in frames:
                    if self.track_lost.get(at) == frame:
                        lost[at].append(frame)
                        break
                    paths[at][str(frame)] = [round(x + self.track_step * (frame - start), 7), y]
                    found[at] += 1
            stepped += len(frames)
            reached = frames[-1] if frames else reached
        written = any(found.values())
        if written:
            try:
                self._paths_written(plan, paths)
            except RefusedError:
                self._track_ended(job, "stopped", "target")
                return
        frames_of = sorted(int(frame) for path in paths.values() for frame in path)
        trackers = [{"tracker": at, "frames": found[at], "lost": lost[at]} for at in followed]
        report: dict[str, Any] = {
            "frames": stepped,
            "lost": sum(len(one) for one in lost.values()),
            "frame": reached,
            "tracked": [frames_of[0], frames_of[-1]] if written else None,
            "trackers": trackers,
        }
        plan["report"] = report
        progress = {"job": job, "frame": reached, "timeline_frame": None, "done": stepped}
        following = [at for at in followed if not lost[at]]
        self._told_to(
            plan,
            "track.progress",
            {
                **progress,
                "total": stepped,
                "lost": report["lost"],
                "revision": self.revision,
                "following": following,
            },
        )
        if not self.track_hold:
            self._track_ended(job, "done", None)

    def _paths_written(
        self, plan: dict[str, Any], paths: dict[int, dict[str, list[float]]]
    ) -> None:
        """Write the paths found into the Tracker, its list of patterns set whole, one change."""
        _, node = self._tracker_of(plan)
        trackers = copy.deepcopy(node["params"]["trackers"])
        for at, path in paths.items():
            trackers[at]["path"] = {**trackers[at].get("path", {}), **path}
        op = {
            "op": "set_fusion_node",
            "timeline": plan["timeline"],
            "clip": plan["clip"],
            "id": plan["node"],
            "params": {"trackers": trackers},
        }
        before = copy.deepcopy(self.project)
        done, _, _ = self._applied([op])
        self.changed(str(cast("Connection", plan["asking"]).client), done, before)

    def _track_ended(self, job: str, phase: str, reason: str | None) -> None:
        """End a track: ``track.state``, with what it found, to the connection that started it."""
        plan = self.track_plans[job]
        self.jobs[job] = phase
        report: dict[str, Any] = plan.get("report") or {
            "frames": 0,
            "lost": 0,
            "frame": plan["frame"],
            "tracked": None,
            "trackers": [{"tracker": at, "frames": 0, "lost": []} for at in plan["followed"]],
        }
        said: dict[str, Any] = {
            "job": job,
            "phase": phase,
            "reason": reason,
            **report,
            "revision": self.revision,
        }
        self._told_to(plan, "track.state", said)

    def _planar_started(self, params: dict[str, Any], asking: "Connection") -> dict[str, Any]:
        """Follow the region of a Planar Tracker, refused as the engine refuses it.

        It takes the params first, so that it is not read as a method of the protocol.
        """
        aim = cast("dict[str, Any]", params["planar"])
        clip, node = self._planar_of(aim)
        source = clip["source"]
        media = next(
            (one for one in self.project["media"] if one["id"] == source.get("media")), None
        )
        video = None if media is None else media["facts"].get("video")
        if source["kind"] != "media" or video is None or video.get("still"):
            message = "this Planar Tracker cannot be tracked: it has no moving picture"
            raise RefusedError(-32001, message, {"reason": "untrackable"})
        # The frames of the media that the clip shows, as a clip of one speed shows them.
        begins, speed, rate = source["in"], clip["speed"], video["rate"]
        first = begins["ticks"] * rate["num"] // (begins["scale"] * rate["den"])
        last = first + (clip["length"] - 1) * speed["num"] // speed["den"]
        frame = params.get("frame")
        if not isinstance(frame, int) or not first <= frame <= last:
            message = f"frame {frame} is outside the clip, from {first} to {last}"
            raise RefusedError(-32001, message, {"reason": "frame"})
        if len(node["params"].get("region", [])) < 3:
            message = "the region cannot be followed"
            raise RefusedError(-32001, message, {"reason": "region", "node": node["id"]})
        direction = str(params.get("direction"))
        if clip.get("reverse"):
            direction = _BACKWARD.get(direction, direction)
        job = f"track-p{len(self.track_starts)}"
        self.jobs[job] = "running"
        self.track_plans[job] = {
            "asking": asking,
            "timeline": aim["timeline"],
            "clip": aim["clip"],
            "node": aim["node"],
            "planar": True,
            "frame": frame,
            "first": first,
            "last": last,
            "direction": direction,
        }
        asyncio.get_running_loop().call_later(0.01, self._planar_followed, job)
        told = {"job": job, "first": first, "last": last, "frame_size": [1280, 720]}
        return {**told, "direction": direction}

    def _planar_of(self, aim: dict[str, Any]) -> tuple[dict[str, Any], dict[str, Any]]:
        """The clip and the Planar Tracker that a track names, refused as the engine refuses."""
        found = self._clip_on(aim)
        nodes: list[dict[str, Any]] = (
            [] if found is None else found[1].get("fusion", {}).get("nodes", [])
        )
        node = next((one for one in nodes if one["id"] == aim.get("node")), None)
        if node is None:
            message = "the clip's composition has no such node"
            raise RefusedError(-32001, message, {"reason": "target"})
        if node["kind"] != "planar_tracker":
            data = {"reason": "wrong_node", "node": node["id"], "kind": node["kind"]}
            raise RefusedError(-32001, f"{node['id']} is not a planar tracker", data)
        assert found is not None
        return found[1], node

    def _planar_followed(self, job: str) -> None:
        """Write the path of a track of a Planar Tracker, made up, as one change of the project.

        The plane is found ``track_step`` of the width further to the right each frame from the
        one that it starts from, on to the end of the clip each way that the track goes, but at
        the frames of ``planar_lost``, where it is lost and not written, and the track goes on.
        Where ``planar_features`` is false it fails, and writes nothing. A track held
        (``track_hold``) goes one frame each way, and waits there to be stopped.
        """
        plan = self.track_plans[job]
        if self.jobs.get(job) != "running":
            return
        if not self.planar_features:
            self._planar_ended(job, "failed", "no_features")
            return
        start, first, last = plan["frame"], plan["first"], plan["last"]
        ways: dict[str, list[tuple[int, int]]] = {
            "forward": [(1, last)],
            "reverse": [(-1, first)],
            "forward_and_back": [(1, last), (-1, first)],
            "one_forward": [(1, min(start + 1, last))],
            "one_reverse": [(-1, max(start - 1, first))],
        }
        path: dict[str, list[float]] = {str(start): [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]}
        stepped, reached, lost = 0, start, 0
        for way, end in ways[plan["direction"]]:
            frames = list(range(start + way, end + way, way))[: 1 if self.track_hold else None]
            for frame in frames:
                if frame in self.planar_lost:
                    lost += 1
                    continue
                shift = round(self.track_step * (frame - start), 9)
                path[str(frame)] = [1.0, 0.0, shift, 0.0, 1.0, 0.0, 0.0, 0.0]
            stepped += len(frames)
            reached = frames[-1] if frames else reached
        try:
            written = self._planar_written(plan, path)
        except RefusedError:
            self._planar_ended(job, "stopped", "target")
            return
        frames_of = sorted(int(frame) for frame in path)
        report: dict[str, Any] = {
            "frames": stepped,
            "lost": lost,
            "frame": reached,
            "tracked": [frames_of[0], frames_of[-1]] if written else None,
        }
        plan["report"] = report
        progress: dict[str, Any] = {"job": job, "frame": reached, "timeline_frame": None}
        progress.update(done=stepped, total=stepped, lost=lost, revision=self.revision)
        self._told_to(plan, "track.progress", progress)
        if not self.track_hold:
            self._planar_ended(job, "done", None)

    def _planar_written(self, plan: dict[str, Any], path: dict[str, list[float]]) -> bool:
        """Write the frames of a path that the Planar Tracker has not so, as one change."""
        _, node = self._planar_of(plan)
        had: dict[str, Any] = node["params"].get("path", {})
        patch = {frame: one for frame, one in path.items() if had.get(frame) != one}
        if not patch:
            return False
        op = {
            "op": "set_fusion_node",
            "timeline": plan["timeline"],
            "clip": plan["clip"],
            "id": plan["node"],
            "params": {"path": patch},
        }
        before = copy.deepcopy(self.project)
        done, _, _ = self._applied([op])
        self.changed(str(cast("Connection", plan["asking"]).client), done, before)
        return True

    def _planar_ended(self, job: str, phase: str, reason: str | None) -> None:
        """End a track of a Planar Tracker: ``track.state`` to the connection that started it."""
        plan = self.track_plans[job]
        self.jobs[job] = phase
        report: dict[str, Any] = plan.get("report") or {
            "frames": 0,
            "lost": 0,
            "frame": plan["frame"],
            "tracked": None,
        }
        said = {"job": job, "phase": phase, "reason": reason, **report, "revision": self.revision}
        self._told_to(plan, "track.state", said)

    def _told_to(self, plan: dict[str, Any], method: str, params: dict[str, Any]) -> None:
        """Tell the connection that started a track, and no other, as the engine tells it."""
        asking = cast("Connection", plan["asking"])
        if asking in self.connections:
            asking.send({"jsonrpc": "2.0", "method": method, "params": params})

    def _hdr_told(self, job: str, frames: int) -> dict[str, Any]:
        """What the end of a render tells of its ``hdr``: ``light`` and ``vivid``, where asked.

        The fake measures nothing: a film asked to measure its light, or given none, has 1000
        and 400 nits; one given its light has what it was given.
        """
        asked: object = self.rendered[int(job[1:]) - 1].get("hdr")
        if not isinstance(asked, dict):
            return {}
        hdr = cast("dict[str, Any]", asked)
        measured = {"max_cll": 1000, "max_fall": 400}
        light: object = hdr.get("light")
        written = cast("dict[str, Any]", light) if isinstance(light, dict) else measured
        told: dict[str, Any] = {
            "light": {**measured, "written": dict(written), "stream": light is not None}
        }
        vivid: object = hdr.get("vivid")
        if isinstance(vivid, dict) and cast("dict[str, Any]", vivid).get("enabled") is True:
            said = cast("dict[str, Any]", vivid)
            told["vivid"] = {
                "frames": frames,
                "statistics": said.get("statistics", "frame"),
                "curve": said.get("curve", "display"),
                "verified": True,
            }
        return told

    def _progress(self, job: str, path: Path, frames: int, frame: int) -> None:
        """Tell how far a render has come, and go on with it a moment later."""
        if self.jobs.get(job) != "running":
            return
        told: dict[str, Any] = {"job": job, "frame": frame, "frames": frames, "fps": 50.0}
        held = self.render_hold and frame == 0
        if frame < frames or held:
            self.tell("render.progress", {**told, "state": "running"})
            if not held:
                later = min(frames, frame + max(1, frames // 2))
                asyncio.get_running_loop().call_later(
                    0.01, self._progress, job, path, frames, later
                )
            return
        self.jobs[job] = self.render_end
        films = self.films.pop(job, [])
        if self.render_end == "done" and films:
            # Each clip as a file of its own: every film is written, and the last is told of.
            for film, _ in films:
                film.write_bytes(b"a film of the fake engine")
            told.update(path=str(films[-1][0]), encoder="h264_fake")
            told["clips"] = {
                "index": len(films),
                "count": len(films),
                "clip": films[-1][1],
                "frame": frames,
                "frames": frames,
            }
            told["written"] = [str(film) for film, _ in films]
        elif self.render_end == "done":
            path.write_bytes(b"a film of the fake engine")
            told.update(path=str(path), encoder="h264_fake")
            told.update(self._hdr_told(job, frames))
        else:
            told["message"] = "the encoder failed"
        self.tell("render.progress", {**told, "state": self.render_end})

    def _applied(
        self, ops: list[dict[str, Any]]
    ) -> tuple[list[dict[str, Any]], dict[str, str], list[int]]:
        names: dict[str, str] = {}
        done: list[dict[str, Any]] = []
        clamped, self.clamped = self.clamped, []
        for index, op in enumerate(ops):
            worked = self._worked(op, names, index) if "edit" in op else [op]
            for one in worked:
                self._one(one, names, index)
                done.append(one)
        return done, names, clamped

    def _one(self, op: dict[str, Any], names: dict[str, str], index: int) -> None:
        """Apply an operation."""
        if op["op"] in _GRADE_OPS:
            self._graded(op, names, index)
            return
        if op["op"] in _FUSION_OPS:
            self._fused(op, names, index)
            return
        if op["op"] in _STABILIZE_OPS:
            self._stabilized(op, names, index)
            return
        if op["op"] in _MARKER_OPS:
            self._marked(op, names, index)
            return
        if op["op"] in _VIDEO_AI_OPS:
            self._video_ai_done(op, names, index)
            return
        kind = _KINDS.get(op["op"], "clip" if op["op"] == "insert_clip" else None)
        for key in ("timeline", "track", "id"):
            if key in op and key != kind:
                op[key] = self._named(op[key], names, index)
        clip = op.get("clip")
        if isinstance(clip, dict):
            source = cast("dict[str, Any]", clip).get("source")
            if isinstance(source, dict) and "media" in source:
                source = cast("dict[str, Any]", source)
                source["media"] = self._named(source["media"], names, index)
        thing = cast("dict[str, Any] | None", op.get(kind) if kind else None)
        if kind is None or thing is None:
            self._changed(op, index)
            return
        given = str(thing.get("id", ""))
        if not given or given.startswith("$"):
            if kind == "track":
                tracks = self._timeline(str(op["timeline"]), index)["tracks"]
                letter = _TRACK_LETTERS[str(thing.get("kind", "video"))]
                count = sum(1 for one in tracks if one["id"].startswith(letter))
                thing["id"] = f"{letter}{count + 1}"
            else:
                # Fixtures may supply ids inside a whole timeline. New ids must not reuse
                # those explicit ids when the fake expands a later edit into inserted clips.
                used = {str(one["id"]) for one in self.project["media"]}
                for timeline in self.project["timelines"]:
                    used.add(str(timeline["id"]))
                    for track in timeline["tracks"]:
                        used.add(str(track["id"]))
                        used.update(str(clip["id"]) for clip in track.get("clips", []))
                while f"{_LETTERS[kind]}{self.project['next_id']}" in used:
                    self.project["next_id"] += 1
                thing["id"] = f"{_LETTERS[kind]}{self.project['next_id']}"
                self.project["next_id"] += 1
            if given:
                names[given] = thing["id"]
        self._added(op, kind, thing, index)

    def _worked(
        self, edit: dict[str, Any], names: dict[str, str], index: int
    ) -> list[dict[str, Any]]:
        """Work an edit out into operations, simply."""
        name = edit.get("edit")
        if name in _GRADE_EDITS:
            return self._grade_worked(edit, names, index)
        if name in _PHOTO_EDITS:
            return []
        if name not in _EDITS:
            message = f"there is no edit {name}"
            raise RefusedError(-32602, message, {"index": index, "reason": "unknown_edit"})
        edit = {key: self._named(value, names, index) for key, value in edit.items()}
        timeline = self._timeline(str(edit.get("timeline")), index)
        self._unlocked(timeline, edit, index)
        on = timeline["id"]
        if name in _PLACING:
            return [self._placed(timeline, edit, index)]
        if name in _RETIMING:
            return [self._retimed(timeline, edit, index)]
        if name in ("lift", "ripple_delete"):
            return [{"op": "remove_clip", "timeline": on, "id": one} for one in edit["clips"]]
        if name == "ripple_delete_range":
            return self._cut_out(timeline, int(edit["from"]), int(edit["to"]), edit.get("tracks"))
        if name == "add_track":
            kind = str(edit["kind"])
            # A timeline shows one subtitle track at a time: a new one is hidden while one is.
            shown = kind == "subtitle" and _shown(timeline) is not None
            track: dict[str, Any] = {
                "id": "",
                "kind": kind,
                "name": edit.get("name", ""),
                "enabled": not shown,
                "locked": False,
            }
            if kind == "subtitle":
                track.update(language=edit.get("language", ""), cues=[])
            else:
                track.update(clips=[], transitions=[])
            return [{"op": "add_track", "timeline": on, "track": track}]
        if name == "remove_track":
            return [{"op": "remove_track", "timeline": on, "id": edit["track"]}]
        return [{"op": "set_timeline", "id": on, "name": timeline["name"]}]

    def _unlocked(self, timeline: dict[str, Any], edit: dict[str, Any], index: int) -> None:
        """Refuse an edit that names a locked track, or a clip on one."""
        keys = ("track", "video_track", "audio_track", "to_track")
        named: list[object] = [edit.get(key) for key in keys]
        named += cast("list[object]", edit.get("tracks") or [])
        clips: set[object] = {edit.get(key) for key in ("clip", "left", "right")}
        clips |= set(cast("list[object]", edit.get("clips") or []))
        for track in timeline["tracks"]:
            on = {clip["id"] for clip in track.get("clips", [])}
            if track["locked"] and (track["id"] in named or on & clips):
                message = f"track {track['id']} is locked"
                data = {"index": index, "reason": "locked", "track": track["id"]}
                raise RefusedError(-32001, message, {**data, "message": message})

    def _placed(self, timeline: dict[str, Any], edit: dict[str, Any], index: int) -> dict[str, Any]:
        """The clip that an edit puts on a timeline: on one track, and nothing moves."""
        source = cast("dict[str, Any]", edit["source"])
        kinds = ["video", "audio"] if source["kind"] == "media" else ["video"]
        usable = [
            one
            for one in timeline["tracks"]
            if one["kind"] in kinds and edit.get(f"{one['kind']}_track", "") is not None
        ]
        wanted = [edit.get(f"{kind}_track") for kind in kinds]
        track = next((one for one in usable if one["id"] in wanted), None)
        track = track or next(iter(usable), None)
        if track is None:
            message = f"there is no {kinds[0]} track to put it on"
            data = {"index": index, "reason": "no_track", "kind": kinds[0]}
            raise RefusedError(-32001, message, {**data, "message": message})
        length = int(source.get("length") or 25)
        at = edit.get("at")
        if at is None:
            at = max((clip["start"] + clip["length"] for clip in track["clips"]), default=0)
        if source["kind"] == "media":
            begins = source.get("from") or {"ticks": 0, "scale": 25}
            given: dict[str, Any] = {"kind": "media", "media": source["media"], "in": begins}
        else:
            given = {key: value for key, value in source.items() if key != "length"}
            _spans_checked(given, index)
        clip = _clip(given, int(at), length)
        return {"op": "insert_clip", "timeline": timeline["id"], "track": track["id"], "clip": clip}

    def _retimed(
        self, timeline: dict[str, Any], edit: dict[str, Any], index: int
    ) -> dict[str, Any]:
        """The ``set_retime`` that an edit of the Retime Controls becomes, for its clip alone.

        The speed points are counted as ``retime.rs`` of the engine counts them. Of its checks
        only those that this count needs are copied: the clip has the frame, a freeze holds one
        frame at least, a speed is above 0, and the first segment has no speed point to clear.
        Not copied: the other checks (the range and the unit of the speeds, the kind of the
        source, what the media has, an overlap), the move of ``source.in`` to the lowest place
        of the path, the ripple, the linked clips, the transitions, a speed kept as it is
        given, and one speed written as the speed of the clip; an edit that changes nothing is
        answered with its operation all the same. ``set_speed_points`` gives the speed points
        themselves, which are set as they are given.
        """
        clip = self._found_clip(timeline["id"], edit["clip"], index)
        name = edit["edit"]
        if name == "set_speed_points":
            return {
                "op": "set_retime",
                "timeline": timeline["id"],
                "id": clip["id"],
                "retime": edit["retime"],
            }
        length = int(clip["length"])
        retime: Any = clip.get("retime")
        written: list[Any] = retime["points"] if retime else []
        points: list[tuple[int, Fraction]] = []
        for one in written:
            # A speed that is left out is that of the source, as the engine reads it.
            given = one.get("speed") or {"num": 1, "den": 1}
            points.append((int(one["frame"]), Fraction(given["num"], given["den"])))
        if not points:
            whole = Fraction(clip["speed"]["num"], clip["speed"]["den"])
            points = [(0, -whole if clip["reverse"] else whole)]
        on: dict[str, Any] = {"op": "set_retime", "timeline": timeline["id"], "id": clip["id"]}
        if name == "reset_speed":
            # As many frames as show once, at the speed of the source, what the path went by.
            place = low = high = Fraction(0)
            for number, (frame, speed) in enumerate(points):
                ends = points[number + 1][0] if number + 1 < len(points) else length
                place += speed * (ends - frame)
                low, high = min(low, place), max(high, place)
            return {**on, "retime": None, "length": max(1, int((high - low) // 1))}
        at = int(edit["at"])
        if not 0 <= at < length:
            raise self._refused(index, "out_of_range", f"the clip has no frame {at}", what="frame")
        number = max(number for number, (frame, _) in enumerate(points) if frame <= at)
        first, speed = points[number]
        ends = points[number + 1][0] if number + 1 < len(points) else length
        head, tail = points[:number], points[number + 1 :]
        if name == "add_speed_point":
            here = [(first, speed)] if first == at else [(first, speed), (at, speed)]
            points = [*head, *here, *tail]
        elif name == "reverse_segment":
            points = [*head, (first, -speed), *tail]
        elif name == "set_segment_speed":
            new = Fraction(edit["speed"]["num"], edit["speed"]["den"])
            if new <= 0:
                raise self._refused(index, "out_of_range", "no speed of a segment", what="speed")
            # It shows what it showed, rounded down, in one frame at least; a freeze keeps its
            # frames, and plays forward over them.
            frames = ends - first
            lasts = max(1, int(frames * abs(speed) // new)) if speed else frames
            later = [(frame + lasts - frames, one) for frame, one in tail]
            points = [*head, (first, -new if speed < 0 else new), *later]
            length += lasts - frames
        elif name == "freeze_frame":
            hold = int(edit["hold"])
            if hold < 1:
                raise self._refused(index, "out_of_range", "a freeze holds a frame", what="hold")
            # A frame of a segment that goes backward shows where it ends: it is held from
            # the frame after.
            begins = at + 1 if speed < 0 else at
            length += hold
            later = [(frame + hold, one) for frame, one in tail]
            held: list[tuple[int, Fraction]] = [(first, speed)] if first < begins else []
            held.append((begins, Fraction(0)))
            if begins + hold < length and (not later or later[0][0] != begins + hold):
                held.append((begins + hold, speed))
            points = [*head, *held, *later]
        else:
            if number == 0:
                message = "the first segment has no speed point to clear"
                raise self._refused(index, "out_of_range", message, what="speed_point")
            # One speed, in a straight line through what the two segments went by.
            before, slower = points[number - 1]
            rise = slower * (first - before) + speed * (ends - first)
            points = [*points[: number - 1], (before, rise / (ends - before)), *tail]
        told = [
            {"frame": frame, "speed": {"num": one.numerator, "den": one.denominator}}
            for frame, one in points
        ]
        return {**on, "retime": {"points": told}, "length": length}

    def _cut_out(
        self, timeline: dict[str, Any], start: int, end: int, tracks: object
    ) -> list[dict[str, Any]]:
        """Cut frames out of tracks, and close the gap, for clips that play forward."""
        cut = end - start
        rate = timeline["rate"]
        on = timeline["id"]
        ops: list[dict[str, Any]] = []
        for track in timeline["tracks"]:
            chosen = tracks is None or track["id"] in cast("list[str]", tracks)
            if track["kind"] == "subtitle" or track["locked"] or not chosen:
                continue
            for clip in track["clips"]:
                first, last = clip["start"], clip["start"] + clip["length"]
                where = {"timeline": on, "id": clip["id"]}
                if last <= start:
                    continue
                if first >= end:
                    ops.append(
                        {"op": "move_clip", **where, "track": track["id"], "start": first - cut}
                    )
                elif start <= first and last <= end:
                    ops.append({"op": "remove_clip", **where})
                elif first < start and last > end:
                    ops.append(
                        {"op": "trim_clip", **where, "start": first, "length": start - first}
                    )
                    tail = _clip(_later(clip, end - first, rate), start, last - end)
                    tail.update(speed=clip["speed"], reverse=clip["reverse"])
                    ops.append(
                        {"op": "insert_clip", "timeline": on, "track": track["id"], "clip": tail}
                    )
                elif first < start:
                    ops.append(
                        {"op": "trim_clip", **where, "start": first, "length": start - first}
                    )
                else:
                    begins = _later(clip, end - first, rate).get("in")
                    trimmed = {"source_in": begins, "start": start, "length": last - end}
                    ops.append({"op": "trim_clip", **where, **trimmed})
        return ops

    # Grades

    def _refused(self, index: int, reason: str, message: str, **data: object) -> RefusedError:
        return RefusedError(
            -32001, message, {"index": index, "reason": reason, **data, "message": message}
        )

    def _target(self, target: dict[str, Any], names: dict[str, str], index: int) -> dict[str, Any]:
        return {key: self._named(value, names, index) for key, value in target.items()}

    def _group(self, id: object, index: int) -> dict[str, Any]:
        for group in self.project.setdefault("groups", []):
            if group["id"] == id:
                return cast("dict[str, Any]", group)
        raise self._refused(index, "missing", f"there is no group {id}", what="group", id=id)

    def _found_clip(self, timeline: object, id: object, index: int) -> dict[str, Any]:
        for track in self._timeline(str(timeline), index)["tracks"]:
            for clip in track.get("clips", []):
                if clip["id"] == id:
                    return cast("dict[str, Any]", clip)
        raise self._refused(index, "missing", f"there is no clip {id}", what="clip", id=id)

    def _grade_of(self, target: dict[str, Any], index: int) -> dict[str, Any]:
        """The grade that a target names, in the project."""
        level = target.get("level")
        if level in ("photo", "layer"):
            return self._photo_grade(target, index)
        if level in ("pre_clip", "post_clip"):
            group = self._group(target.get("group"), index)
            return cast("dict[str, Any]", group["pre" if level == "pre_clip" else "post"])
        if level == "timeline":
            timeline = self._timeline(str(target.get("timeline")), index)
            return cast("dict[str, Any]", timeline.setdefault("grade", _empty_grade()))
        clip = self._found_clip(target.get("timeline"), target.get("clip"), index)
        return cast("dict[str, Any]", clip.setdefault("grade", _empty_grade()))

    def _photo_grade(self, target: dict[str, Any], index: int) -> dict[str, Any]:
        """The grade of the current version of a photo, or of an adjustment layer of it."""
        photos = cast("list[dict[str, Any]]", self.project.get("photos", []))
        id = target.get("photo")
        photo = next((one for one in photos if one["id"] == id), None)
        if photo is None:
            raise self._refused(index, "missing", f"there is no photo {id}", what="photo", id=id)
        look = cast("dict[str, Any]", photo["versions"][photo["version"]])
        if target.get("level") == "photo":
            return cast("dict[str, Any]", look.setdefault("grade", _empty_grade()))
        layers = cast("list[dict[str, Any]]", look.get("layers", []))
        layer = next((one for one in layers if one["id"] == target.get("layer")), None)
        if layer is None:
            message = f"photo {id} has no layer {target.get('layer')}"
            raise self._refused(index, "missing", message, what="layer", id=target.get("layer"))
        if layer["content"]["kind"] != "adjust":
            message = f"layer {layer['id']} is no adjustment layer"
            raise self._refused(index, "out_of_range", message, what="layer_grade")
        return cast("dict[str, Any]", layer["content"]["grade"])

    def _graded(self, op: dict[str, Any], names: dict[str, str], index: int) -> None:
        """Apply an operation of grades or groups."""
        name = op["op"]
        if name == "add_group":
            group = op["group"]
            given = str(group.get("id", ""))
            if not given or given.startswith("$"):
                group["id"] = f"k{self.project['next_id']}"
                self.project["next_id"] += 1
                if given:
                    names[given] = group["id"]
            groups = self.project.setdefault("groups", [])
            op.setdefault("index", len(groups))
            groups.insert(op["index"], group)
            return
        if name in ("remove_group", "set_group"):
            op["id"] = self._named(op["id"], names, index)
            group = self._group(op["id"], index)
            if name == "set_group":
                group.update({k: v for k, v in op.items() if k not in ("op", "id")})
                return
            for timeline in self.project["timelines"]:
                for track in timeline["tracks"]:
                    for clip in track.get("clips", []):
                        if clip.get("group") == op["id"]:
                            message = f"clip {clip['id']} is in group {op['id']}"
                            raise self._refused(
                                index, "grouped", message, group=op["id"], clip=clip["id"]
                            )
            self.project["groups"].remove(group)
            return
        if name == "set_clip_group":
            for key in ("timeline", "clip", "group"):
                op[key] = self._named(op[key], names, index)
            if op["group"] is not None:
                self._group(op["group"], index)
            self._found_clip(op["timeline"], op["clip"], index)["group"] = op["group"]
            return
        op["grade"] = self._target(op["grade"], names, index)
        grade = self._grade_of(op["grade"], index)
        nodes: list[dict[str, Any]] = grade["nodes"]
        if name == "set_grade":
            grade.clear()
            grade.update(copy.deepcopy(op["value"]))
            return
        if name == "add_node":
            node = op["node"]
            given = str(node.get("id", ""))
            if not given or given.startswith("$"):
                node["id"] = f"n{self.project['next_id']}"
                self.project["next_id"] += 1
                if given:
                    names[given] = node["id"]
            op.setdefault("index", len(nodes))
            nodes.insert(op["index"], node)
            links = [
                {**link, **{end: node["id"] for end in ("from", "to") if link[end] in ("", given)}}
                for link in op.get("links", [])
            ]
            for link in links:
                _linked(grade, link)
            op["links"] = links
            return
        if name in ("connect", "disconnect"):
            if name == "connect":
                _linked(grade, op["link"])
            else:
                grade["links"] = [one for one in grade["links"] if not _into(one, op)]
            return
        id = op["id"] = self._named(op["id"], names, index)
        found = [one for one in nodes if one["id"] == id]
        if not found:
            raise self._refused(index, "missing", f"there is no node {id}", what="node", id=id)
        if name == "set_node":
            found[0].update({k: op[k] for k in ("label", "enabled") if k in op})
            if "params" in op:
                found[0]["params"] = _patched(found[0].get("params", {}), op["params"])
            return
        if name in ("set_keys", "splice_keys"):
            place: Any = found[0]["params"]
            *heads, last = (
                int(part) if part.isdecimal() else part for part in op["path"].split(".")
            )
            for head in heads:
                place = place[head]
            if name == "set_keys":
                place[last] = op["param"]
                return
            now = place[last]
            keys: list[Any] = (
                list(cast("dict[str, Any]", now)["keys"]) if isinstance(now, dict) else []
            )
            keys[op["at"] : op["at"] + op["remove"]] = op["keys"]
            if not keys:
                raise self._refused(
                    index, "out_of_range", "a setting keeps one key at least", what="params"
                )
            place[last] = {"keys": keys}
            return
        # remove_node: what came into it goes where it went, unless links are given.
        up = next((one["from"] for one in grade["links"] if _into(one, {"to": id})), None)
        went = [one for one in grade["links"] if one["from"] == id]
        grade["links"] = [one for one in grade["links"] if id not in (one["from"], one["to"])]
        bridged = op.get("links")
        if bridged is None:
            bridged = [{**one, "from": up} for one in went] if up is not None else []
        for link in bridged:
            _linked(grade, link)
        op["links"] = bridged
        nodes.remove(found[0])

    def _grade_worked(
        self, edit: dict[str, Any], names: dict[str, str], index: int
    ) -> list[dict[str, Any]]:
        """Work an edit of grades out into operations, simply."""
        name = edit["edit"]
        if name == "collapse_group_grades":
            on = self._named(edit["timeline"], names, index)
            return [
                {"op": "set_clip_group", "timeline": on, "clip": clip, "group": None}
                for clip in edit["clips"]
            ]
        if name in ("copy_grade", "append_node_graph", "append_grade", "paste_node", "paste_value"):
            source = self._target(edit["from"], names, index)
            into: list[dict[str, Any]] = edit["to"] if "from_node" not in edit else [edit["to"]]
            targets = [self._target(one, names, index) for one in into]
            copied = copy.deepcopy(self._grade_of(source, index))
            if name == "copy_grade":
                return [{"op": "set_grade", "grade": one, "value": copied} for one in targets]
            if name in ("append_node_graph", "append_grade"):
                kept = [copy.deepcopy(self._grade_of(one, index)) for one in targets]
                return [
                    {"op": "set_grade", "grade": one, "value": value}
                    for one, value in zip(targets, kept, strict=True)
                ]
            node = next(one for one in copied["nodes"] if one["id"] == edit["from_node"])
            params: dict[str, Any] = node["params"]
            if name == "paste_value":
                parts = edit["param"].split(".")
                patch: dict[str, Any] = {}
                place, value = patch, params
                for part in parts[:-1]:
                    place, value = place.setdefault(part, {}), value[part]
                place[parts[-1]] = value[parts[-1]]
                params = patch
            to_node = edit["to_node"]
            return [{"op": "set_node", "grade": targets[0], "id": to_node, "params": params}]
        target = self._target(edit["grade"], names, index)
        grade = self._grade_of(target, index)
        node = edit.get("node", "output")
        ids = {one["id"] for one in grade["nodes"]} | {"source", "output"}
        if node not in ids:
            raise self._refused(index, "missing", f"there is no node {node}", what="node", id=node)
        up = next((one["from"] for one in grade["links"] if _into(one, {"to": node})), None)
        if name == "reset_node":
            params = {"lut": None, "shot_match": None}
            return [{"op": "set_node", "grade": target, "id": node, "params": params}]
        if name == "extract_node":
            kept = copy.deepcopy(next(one for one in grade["nodes"] if one["id"] == node))
            return [
                {"op": "remove_node", "grade": target, "id": node},
                {"op": "add_node", "grade": target, "node": kept, "links": []},
            ]
        if name == "add_serial":
            links = [_link(node, "")] + [
                {**one, "from": ""} for one in grade["links"] if one["from"] == node
            ]
        elif name == "add_outside":
            links = [_link(node, ""), {"from": node, "to": "", "kind": "key", "input": 0}]
            links += [{**one, "from": ""} for one in grade["links"] if one["from"] == node]
        elif name in ("append_node", "add_serial_before"):
            links = [_link("", node)] + ([_link(up, "")] if up is not None else [])
        else:
            links = [_link(up, "")] if up is not None else []
        corrector = {
            "id": "",
            "kind": "corrector",
            "label": "",
            "enabled": True,
            "params": {"lut": None, "shot_match": None},
        }
        return [{"op": "add_node", "grade": target, "node": corrector, "links": links}]

    def _fused(self, op: dict[str, Any], names: dict[str, str], index: int) -> None:
        """Apply an operation on the composition of a clip, with few of the engine's checks."""
        name = op["op"]
        for key in ("timeline", "clip"):
            op[key] = self._named(op[key], names, index)
        clip = self._found_clip(op["timeline"], op["clip"], index)
        if name == "set_fusion":
            # A clip that has no composition is written without one, as the engine writes it.
            if op["value"] is None:
                clip.pop("fusion", None)
            else:
                clip["fusion"] = copy.deepcopy(op["value"])
                links: list[dict[str, Any]] = clip["fusion"]["links"]
                links.sort(key=lambda one: (one["to"], one["input"]))
            return
        if "fusion" not in clip:
            message = f"there is no fusion {clip['id']}"
            raise self._refused(index, "missing", message, what="fusion", id=clip["id"])
        composition = cast("dict[str, Any]", clip["fusion"])
        nodes: list[dict[str, Any]] = composition["nodes"]
        if name == "add_fusion_node":
            node = op["node"]
            given = str(node.get("id", ""))
            if not given or given.startswith("$"):
                node["id"] = f"n{self.project['next_id']}"
                self.project["next_id"] += 1
                if given:
                    names[given] = node["id"]
            op.setdefault("index", len(nodes))
            nodes.insert(op["index"], node)
            # A link names the node by the id that it was given, and a node added before in the
            # transaction by its $name.
            wired: list[dict[str, Any]] = []
            for link in op.get("links", []):
                one = dict(link)
                for end in ("from", "to"):
                    own = one[end] in ("", given)
                    one[end] = node["id"] if own else self._named(one[end], names, index)
                wired.append(one)
            for link in wired:
                _fusion_linked(composition, link)
            op["links"] = wired
            self._kind_checked(node, index)
            return
        if name == "connect_fusion":
            _fusion_linked(composition, op["link"])
            return
        if name == "disconnect_fusion":
            op["to"] = self._named(op["to"], names, index)
            end = (op["to"], op["input"])
            links = composition["links"]
            composition["links"] = [one for one in links if (one["to"], one["input"]) != end]
            return
        if name in ("set_fusion_keys", "splice_fusion_keys"):
            # The id of the node, a dot, and the path of the setting in its params: a point of a
            # polygon is named by its place in the list of its points (``points.2.x``).
            node_id, _, path = str(op["path"]).partition(".")
            keyed = self._fusion_node(nodes, node_id, index)
            place: Any = keyed["params"]
            *heads, last = path.split(".")
            for head in heads:
                # A part of a node that it has not (the outline of a Text+) has no setting.
                inner: Any = None
                if isinstance(place, list):
                    items = cast("list[Any]", place)
                    inner = items[int(head)] if head.isdigit() and int(head) < len(items) else None
                elif isinstance(place, dict):
                    inner = cast("dict[str, Any]", place).get(head)
                if inner is None:
                    message = f"there is no setting {op['path']}"
                    raise self._refused(index, "missing", message, what="setting", path=op["path"])
                place = inner
            if name == "set_fusion_keys":
                place[last] = op["param"]
                self._kind_checked(keyed, index)
                return
            now = place[last]
            keys: list[Any] = (
                list(cast("dict[str, Any]", now)["keys"]) if isinstance(now, dict) else []
            )
            keys[op["at"] : op["at"] + op["remove"]] = op["keys"]
            if not keys:
                message = "a setting keeps one key at least"
                raise self._refused(index, "params", message, node=node_id)
            place[last] = {"keys": keys}
            self._kind_checked(keyed, index)
            return
        id = op["id"] = self._named(op["id"], names, index)
        node = self._fusion_node(nodes, id, index)
        if name == "set_fusion_node":
            node.update({k: op[k] for k in ("label", "pass_through", "pos") if k in op})
            if "params" in op:
                node["params"] = _patched(node.get("params", {}), op["params"])
                _nulls_taken(node)
                self._kind_checked(node, index)
            return
        # remove_fusion_node: its links go, and those that are given are put in their place.
        nodes.remove(node)
        links = composition["links"]
        composition["links"] = [one for one in links if id not in (one["from"], one["to"])]
        op["links"] = list(op.get("links") or [])
        for link in op["links"]:
            _fusion_linked(composition, link)

    def _stabilized(self, op: dict[str, Any], names: dict[str, str], index: int) -> None:
        """Set the stabilizer of a clip, whole or some of its controls, checked as the engine does.

        A clip of sound has none, and a number of one is within its range; the analysis is not
        checked here.
        """
        for key in ("timeline", "clip"):
            op[key] = self._named(op[key], names, index)
        found = self._clip_on(op)
        if found is None:
            raise self._refused(
                index, "missing", f"there is no clip {op['clip']}", what="clip", id=op["clip"]
            )
        track, clip = found
        if op["op"] == "set_stabilize" and op["value"] is None:
            # A clip that has no stabilizer is written without one, as the engine writes it.
            clip.pop("stabilize", None)
            return
        kind = track["kind"]
        if kind != "video":
            message = "a clip of sound has no stabilizer"
            raise self._refused(index, "wrong_track", message, what="stabilize", kind=kind)
        if op["op"] == "set_stabilize":
            value = copy.deepcopy(op["value"])
        else:
            value = {**copy.deepcopy(clip.get("stabilize", _STABILIZER)), **op["settings"]}
        for name, (low, high) in _STABILIZE_RANGES.items():
            if not low <= value[name] <= high:
                message = f"{name} is {low} to {high}"
                raise self._refused(index, "out_of_range", message, what=f"stabilize.{name}")
        clip["stabilize"] = value

    def _fusion_node(self, nodes: list[dict[str, Any]], id: object, index: int) -> dict[str, Any]:
        for node in nodes:
            if node["id"] == id:
                return node
        raise self._refused(index, "missing", f"there is no node {id}", what="node", id=id)

    def _kind_checked(self, node: dict[str, Any], index: int) -> None:
        """Check a Planar Tracker or a Text+ as the engine does: its numbers within their ranges,
        the text and the font of a Text+ no longer than they may be (``out_of_range``)."""
        params = cast("dict[str, Any]", node.get("params", {}))
        if node["kind"] == "planar_tracker":
            region = cast("list[Any]", params.get("region", []))
            if not 3 <= len(region) <= 64 or not all(map(_placed, region)):
                message = "a region is 3 to 64 places, each -15.5 to 16.5"
                raise self._refused(index, "out_of_range", message, what="planar_tracker.region")
            corners = cast("dict[str, Any]", params.get("corners", {}))
            if not all(map(_placed, corners.values())):
                message = "a corner is -15.5 to 16.5 across and up"
                raise self._refused(index, "out_of_range", message, what="planar_tracker.corners")
        if node["kind"] != "text_plus":
            return
        if len(str(params.get("text", ""))) > 4096:
            message = "the text is 4096 characters at most"
            raise self._refused(index, "out_of_range", message, what="text_plus.text")
        if len(str(params.get("font", "")).encode("utf-8")) > 256:
            message = "the font is 256 bytes at most"
            raise self._refused(index, "out_of_range", message, what="text_plus.font")
        for path, (low, high) in _TEXT_PLUS_RANGES.items():
            if any(not low <= value <= high for value in _numbers_at(params, path)):
                message = f"{path} is {low} to {high}"
                raise self._refused(index, "out_of_range", message, what=f"text_plus.{path}")

    def _named(self, value: object, names: dict[str, str], index: int) -> object:
        if isinstance(value, str) and value.startswith("$"):
            if value not in names:
                raise RefusedError(
                    -32602,
                    f"{value} is named before an operation gives it",
                    {"index": index, "name": value, "reason": "unknown_name"},
                )
            return names[value]
        return value

    def _timeline(self, id: str, index: int, *, code: int = -32001) -> dict[str, Any]:
        for timeline in self.project["timelines"]:
            if timeline["id"] == id:
                return timeline
        message = f"there is no timeline {id}"
        raise RefusedError(
            code,
            message,
            {"index": index, "reason": "missing", "what": "timeline", "id": id, "message": message},
        )

    def _added(self, op: dict[str, Any], kind: str, thing: dict[str, Any], index: int) -> None:
        if kind == "bin":
            places = self.project["bins"]
        elif kind == "media":
            places = self.project["media"]
        elif kind == "timeline":
            places = self.project["timelines"]
            tracks = cast("list[dict[str, Any]]", thing.get("tracks", []))
            for at, track in enumerate(tracks):
                if track["kind"] == "subtitle" and track.get("enabled", True):
                    _one_shown({"tracks": tracks[:at]}, track, index)
        elif kind == "track":
            timeline = self._timeline(str(op["timeline"]), index)
            places = timeline["tracks"]
            if thing["kind"] == "subtitle" and thing.get("enabled", True):
                _one_shown(timeline, thing, index)
        else:
            places = self._track(str(op["timeline"]), str(op["track"]), index)["clips"]
        if kind != "clip":
            op.setdefault("index", len(places))
        places.append(thing)
        if kind == "clip":
            places.sort(key=_start)

    def _changed(self, op: dict[str, Any], index: int) -> None:
        """Apply an operation that adds nothing."""
        name = op["op"]
        if name == "remove_media":
            self.project["media"] = [m for m in self.project["media"] if m["id"] != op["id"]]
        elif name == "remove_timeline":
            self.project["timelines"] = [
                t for t in self.project["timelines"] if t["id"] != op["id"]
            ]
        elif name == "set_timeline":
            timeline = self._timeline(str(op["id"]), index)
            timeline.update({key: value for key, value in op.items() if key not in ("op", "id")})
            # A timeline that starts at 00:00:00:00 is written without where it starts, as the
            # engine writes it.
            if timeline.get("start_timecode") in (
                {"frame": 0},
                {"frame": 0, "drop_frame": False},
            ):
                del timeline["start_timecode"]
        elif name == "remove_track":
            timeline = self._timeline(str(op["timeline"]), index)
            timeline["tracks"] = [one for one in timeline["tracks"] if one["id"] != op["id"]]
        elif name == "set_track":
            track = self._track(str(op["timeline"]), str(op["id"]), index)
            if track["kind"] == "subtitle" and op.get("enabled") is True:
                _one_shown(self._timeline(str(op["timeline"]), index), track, index)
            track.update({k: v for k, v in op.items() if k not in ("op", "id", "timeline")})
        elif name in (
            "remove_clip", "move_clip", "trim_clip", "set_clip", "set_clip_keys",
            "splice_clip_keys", "set_retime",
        ):  # fmt: skip
            self._clip_changed(op, index)
        elif name == "set_track_audio":
            # Only the patch is put in: the engine's checks of sound are not copied here.
            track = self._track(str(op["timeline"]), str(op["track"]), index)
            track.update(_patched(track, op["patch"]))
        elif name == "set_lane" and "track" in op["of"]:
            # A lane of a track, put in or taken away; the engine's checks are not copied here.
            track = self._track(str(op["timeline"]), str(op["of"]["track"]), index)
            lanes = track.setdefault("lanes", {})
            if op["lane"] is None:
                lanes.pop(str(op["path"]), None)
            else:
                lanes[str(op["path"])] = op["lane"]
        elif name == "set_color_settings":
            self.project["color"] = _patched(self.project.get("color", {}), op["settings"])
        elif name == "set_media_color":
            media = next((m for m in self.project["media"] if m["id"] == op["id"]), None)
            if media is None:
                raise self._refused(index, "missing", "no such media", what="media", id=op["id"])
            told = media.setdefault("color_override", {"input": None, "levels": "auto"})
            told.update({key: op[key] for key in ("input", "levels") if key in op})
        elif name == "set_media_slate":
            media = next((m for m in self.project["media"] if m["id"] == op["id"]), None)
            if media is None:
                raise self._refused(index, "missing", "no such media", what="media", id=op["id"])
            # A field that is null is taken away, and media with none has no slate at all, as
            # the engine writes it; its checks of the texts are not copied here.
            slate = dict(media.get("slate", {}))
            for key in ("camera", "angle", "scene", "shot", "take"):
                if key in op and op[key] is None:
                    slate.pop(key, None)
                elif key in op:
                    slate[key] = op[key]
            if slate:
                media["slate"] = slate
            else:
                media.pop("slate", None)
        elif name == "set_media_raw":
            media = next((m for m in self.project["media"] if m["id"] == op["id"]), None)
            if media is None:
                raise self._refused(index, "missing", "no such media", what="media", id=op["id"])
            _set_raw(media, "raw", op["raw"])
        elif name == "set_clip_raw":
            _set_raw(self._found_clip(op["timeline"], op["clip"], index), "raw", op["raw"])
        elif name == "set_clip_cache":
            marks = _without_defaults(op["cache"], _CLIP_CACHE_DEFAULTS)
            _set_raw(self._found_clip(op["timeline"], op["clip"], index), "cache", marks)
        elif name == "set_cache_settings":
            _set_raw(self.project, "cache", _without_defaults(op["settings"], _CACHE_DEFAULTS))
        elif name == "set_raw_default":
            defaults: dict[str, Any] = dict(self.project.get("raw", {}))
            _set_raw(defaults, str(op["source"]), op["raw"])
            # A project that sets nothing of camera raw is written without a word of it.
            _set_raw(self.project, "raw", defaults)

    def _marked(self, op: dict[str, Any], names: dict[str, str], index: int) -> None:
        """Apply an operation on the markers of a timeline, or of a clip of it, simply."""
        op["timeline"] = self._named(op["timeline"], names, index)
        if op.get("clip") is None:
            holder = self._timeline(str(op["timeline"]), index)
        else:
            op["clip"] = self._named(op["clip"], names, index)
            holder = self._found_clip(op["timeline"], op["clip"], index)
        markers = [dict(one) for one in holder.get("markers", [])]

        def made(marker: dict[str, Any]) -> dict[str, Any]:
            whole = {"length": 0, "color": "blue", "name": "", "note": "", **marker}
            given = str(whole.get("id", ""))
            if not given or given.startswith("$"):
                whole["id"] = f"r{self.project['next_id']}"
                self.project["next_id"] += 1
                if given:
                    names[given] = whole["id"]
            return whole

        name = op["op"]
        if name == "add_marker":
            op["marker"] = made(op["marker"])
            markers.append(op["marker"])
        elif name == "set_markers":
            markers = [made(one) for one in op["markers"]]
        else:
            op["id"] = self._named(op["id"], names, index)
            found = [one for one in markers if one["id"] == op["id"]]
            if not found:
                message = f"there is no marker {op['id']}"
                raise self._refused(index, "missing", message, what="marker", id=op["id"])
            if name == "remove_marker":
                markers.remove(found[0])
            else:
                settings = ("at", "length", "color", "name", "note")
                found[0].update({key: op[key] for key in settings if op.get(key) is not None})
        ids = [one["id"] for one in markers]
        if len(set(ids)) != len(ids):
            raise self._refused(index, "taken", "a marker holds the id", what="marker")
        places = [one["at"] for one in markers]
        if len(set(places)) != len(places):
            message = "a marker is at that place already"
            raise self._refused(index, "out_of_range", message, what="marker_place")
        markers.sort(key=lambda one: one["at"])
        if name == "set_markers":
            op["markers"] = markers
        if markers:
            holder["markers"] = markers
        else:
            holder.pop("markers", None)

    def _track(self, timeline: str, id: str, index: int) -> dict[str, Any]:
        found = [one for one in self._timeline(timeline, index)["tracks"] if one["id"] == id]
        if not found:
            message = f"there is no track {id}"
            data = {"index": index, "reason": "missing", "what": "track", "id": id}
            raise RefusedError(-32001, message, {**data, "message": message})
        return found[0]

    def _clip_changed(self, op: dict[str, Any], index: int) -> None:
        timeline = self._timeline(str(op["timeline"]), index)
        for track in timeline["tracks"]:
            for clip in list(track.get("clips", [])):
                if clip["id"] != op["id"]:
                    continue
                if op["op"] == "remove_clip":
                    track["clips"].remove(clip)
                elif op["op"] == "move_clip":
                    clip["start"] = op["start"]
                    if op["track"] != track["id"]:
                        track["clips"].remove(clip)
                        self._track(timeline["id"], str(op["track"]), index)["clips"].append(clip)
                elif op["op"] == "trim_clip":
                    clip.update(start=op["start"], length=op["length"])
                    if op.get("source_in") is not None:
                        clip["source"]["in"] = op["source_in"]
                elif op["op"] in ("set_clip_keys", "splice_clip_keys"):
                    self._clip_keys(clip, op, index)
                elif op["op"] == "set_retime":
                    # The speed points are put as they are sent: the engine's checks, and its
                    # writing of one speed as the speed of the clip, are not copied here.
                    if op["retime"] is None:
                        clip.pop("retime", None)
                    else:
                        clip["retime"] = op["retime"]
                    if op.get("length") is not None:
                        clip["length"] = op["length"]
                else:
                    if "source" in op:
                        _spans_checked(cast("dict[str, Any]", op["source"]), index)
                    clip.update({k: v for k, v in op.items() if k not in ("op", "id", "timeline")})
                    # A clip that shows the nearest picture is written without its Retime
                    # Process, as the engine writes it; Frame Blend and Optical Flow are kept by
                    # their names.
                    if clip.get("retime_process") == "nearest":
                        del clip["retime_process"]
                    # And one whose name of its own is taken away, without a name.
                    if "name" in clip and clip["name"] is None:
                        del clip["name"]
                for one in timeline["tracks"]:
                    one.get("clips", []).sort(key=_start)
                return
        message = f"there is no clip {op['id']}"
        data = {"index": index, "reason": "missing", "what": "clip", "id": op["id"]}
        raise RefusedError(-32001, message, {**data, "message": message})

    def _clip_keys(self, clip: dict[str, Any], op: dict[str, Any], index: int) -> None:
        """Set the keys of a setting of a clip; the engine's checks of values are not copied."""
        path = str(op["path"])
        if path not in _CLIP_KEYED:
            message = f"there is no setting {path}"
            data = {"index": index, "reason": "missing", "what": "setting", "id": path}
            raise RefusedError(-32001, message, {**data, "message": message})
        of, _, name = path.partition(".")
        if of == "crop":
            # A clip that a test built without a crop has none, as one that the engine reads.
            none = {"left": 0.0, "right": 0.0, "top": 0.0, "bottom": 0.0, "softness": 0.0}
            clip.setdefault("crop", none)
        if of == "title":
            # The size and the place of a title are in the style of its source, and the width
            # of its stroke and the like in that part of its style. A clip of anything else, or
            # a title without the part, has no such setting, and is refused as a path that is
            # not known is.
            source = cast("dict[str, Any]", clip["source"])
            holder = cast("dict[str, Any]", source.get("style") or {})
            part, _, name = name.rpartition(".")
            if part:
                holder = cast("dict[str, Any]", holder.get(part) or {})
            if source.get("kind") != "title" or not holder:
                message = f"there is no setting {path}"
                data = {"index": index, "reason": "missing", "what": "setting", "id": path}
                raise RefusedError(-32001, message, {**data, "message": message})
        else:
            holder = cast("dict[str, Any]", clip[of])
        if op["op"] == "set_clip_keys":
            holder[name] = op["param"]
            return
        now = holder[name]
        keys: list[Any] = list(cast("dict[str, Any]", now)["keys"]) if isinstance(now, dict) else []
        keys[op["at"] : op["at"] + op["remove"]] = op["keys"]
        if not keys:
            message = "a setting keeps one key at least"
            data = {"index": index, "reason": "out_of_range", "what": "keys"}
            raise RefusedError(-32001, message, {**data, "message": message})
        holder[name] = {"keys": keys}


_CLIP_KEYED = frozenset(
    [f"transform.{name}" for name in ("x", "y", "scale", "rotation", "opacity")]
    + [f"crop.{name}" for name in ("left", "right", "top", "bottom", "softness")]
    + [f"title.{name}" for name in ("size", "x", "y")]
    + ["title.stroke.width"]
    + [f"title.shadow.{name}" for name in ("x", "y", "blur")]
    + [f"title.background.{name}" for name in ("padding", "radius")]
)
"""The settings of a clip that take keys, as the engine's catalog lists them. Those of ``title``
are of the style of a clip whose source is a title, those of its parts of a title that has the
part."""


def _spans_checked(source: dict[str, Any], index: int) -> None:
    """Refuse the spans of a title as the engine does (``out_of_range``, ``spans``).

    They are runs of its text by Unicode scalars, as a ``str`` of Python counts them: each ends
    after it begins, in the order of the text, none over another, 256 at the most, and none past
    the end of the text. The other checks of a style, its stroke, shadow and background, are not
    copied here.
    """
    if source.get("kind") != "title":
        return
    style = cast("dict[str, Any]", source.get("style") or {})
    spans = cast("list[dict[str, Any]]", style.get("spans") or [])
    reached = 0
    ordered = True
    for span in spans:
        ordered = ordered and reached <= span["from"] < span["to"]
        reached = span["to"]
    if not ordered or len(spans) > 256 or reached > len(str(source.get("text", ""))):
        message = "the spans of a title are runs of its text, in order, none over another"
        data = {"index": index, "reason": "out_of_range", "what": "spans"}
        raise RefusedError(-32001, message, {**data, "message": message})


def _clip(source: dict[str, Any], start: int, length: int) -> dict[str, Any]:
    """A clip of schema 2, as it is put on a track, with no id."""
    return {
        "id": "",
        "start": start,
        "length": length,
        "source": source,
        "enabled": True,
        "speed": {"num": 1, "den": 1},
        "reverse": False,
        "link": None,
        "transform": {"x": 0.0, "y": 0.0, "scale": 1.0, "rotation": 0.0, "opacity": 1.0},
        "crop": {"left": 0.0, "right": 0.0, "top": 0.0, "bottom": 0.0, "softness": 0.0},
        "composite": "normal",
        "gain_db": 0.0,
        "pan": 0.0,
        "fade_in": 0,
        "fade_out": 0,
    }


def _later(clip: dict[str, Any], frames: int, rate: dict[str, int]) -> dict[str, Any]:
    """The source of a clip that plays forward, ``frames`` frames into it, as the engine counts."""
    source = copy.deepcopy(cast("dict[str, Any]", clip["source"]))
    if source["kind"] == "media":
        begins, speed = source["in"], clip["speed"]
        whole = frames * rate["den"] * begins["scale"] * speed["num"]
        ticks = whole // (speed["den"] * rate["num"])
        source["in"] = {"ticks": begins["ticks"] + ticks, "scale": begins["scale"]}
    return source


def _start(thing: dict[str, Any]) -> int:
    return thing["start"]


def _shown(timeline: dict[str, Any]) -> dict[str, Any] | None:
    """The subtitle track that a timeline shows, if any: it shows one at a time."""
    return next(
        (one for one in timeline["tracks"] if one["kind"] == "subtitle" and one["enabled"]), None
    )


def _one_shown(timeline: dict[str, Any], track: dict[str, Any], index: int) -> None:
    """Refuse to show ``track`` while another subtitle track of the timeline is shown."""
    shown = _shown({"tracks": [one for one in timeline["tracks"] if one is not track]})
    if shown is not None:
        message = (
            f"subtitle track {shown['id']} is shown, and a timeline shows one subtitle track "
            "at a time"
        )
        data = {"index": index, "reason": "subtitle_shown", "track": shown["id"]}
        raise RefusedError(-32001, message, {**data, "message": message})


def _empty_grade() -> dict[str, Any]:
    return {"nodes": [], "links": [_link("source", "output")]}


def _link(source: str, to: str) -> dict[str, Any]:
    return {"from": source, "to": to, "kind": "rgb", "input": 0}


def _into(link: dict[str, Any], end: dict[str, Any]) -> bool:
    """Whether a link goes into the input that ``end`` names: its first RGB one, unless said."""
    return (
        link["to"] == end["to"]
        and link["kind"] == end.get("kind", "rgb")
        and link["input"] == end.get("input", 0)
    )


def _linked(grade: dict[str, Any], link: dict[str, Any]) -> None:
    """Put a link in place of the one into its input, keeping the links in the engine's order."""
    grade["links"] = [one for one in grade["links"] if not _into(one, link)] + [link]
    grade["links"].sort(key=lambda one: (one["to"], one["kind"] != "rgb", one["input"]))


def _fusion_linked(composition: dict[str, Any], link: dict[str, Any]) -> None:
    """Put a link of a composition in place of the one into its input, in the engine's order."""
    end = (link["to"], link["input"])
    links = [one for one in composition["links"] if (one["to"], one["input"]) != end]
    links.append(link)
    links.sort(key=lambda one: (one["to"], one["input"]))
    composition["links"] = links


_TEXT_PLUS_RANGES: dict[str, tuple[float, float]] = {
    "size": (0.0, 1.0),
    "center.x": (-15.5, 16.5),
    "center.y": (-15.5, 16.5),
    "line_spacing": (0.0, 10.0),
    "tracking": (-1.0, 10.0),
    "angle": (-3600.0, 3600.0),
    "write_on.start": (0.0, 1.0),
    "write_on.end": (0.0, 1.0),
    "transform.offset.x": (-10.0, 10.0),
    "transform.offset.y": (-10.0, 10.0),
    "transform.angle": (-3600.0, 3600.0),
    "transform.scale": (0.0, 100.0),
    **{
        f"{part}.color.{channel}": (0.0, 1.0)
        for part in ("fill", "outline", "border")
        for channel in "rgba"
    },
    "outline.thickness": (0.0, 0.5),
    "border.extend": (0.0, 1.0),
    "border.round": (0.0, 1.0),
    "follower.delay": (0.0, 10000.0),
    "follower.opacity": (0.0, 1.0),
    "follower.offset.x": (-10.0, 10.0),
    "follower.offset.y": (-10.0, 10.0),
    "follower.angle": (-3600.0, 3600.0),
    "follower.scale": (0.0, 100.0),
}
"""The bounds of the numbers of a Text+, by their paths; those of a part that it has not are not
read."""

_TEXT_PLUS_PARTS = ("outline", "border", "follower")
"""The parts of a Text+, which it may be without."""


def _placed(place: Any) -> bool:
    """Whether a place of a Planar Tracker is within its bounds, across and up."""
    if not isinstance(place, dict):
        return False
    axes = cast("dict[str, Any]", place)
    numbers = [axes.get(one) for one in "xy"]
    return all(isinstance(one, int | float) and -15.5 <= one <= 16.5 for one in numbers)


def _numbers_at(params: dict[str, Any], path: str) -> list[float]:
    """The numbers of a setting at a path: its value, or the values of its keys; none where the
    node has no such setting."""
    now: Any = params
    for part in path.split("."):
        now = cast("dict[str, Any]", now).get(part) if isinstance(now, dict) else None
    if isinstance(now, dict):
        keys = cast("list[dict[str, Any]]", cast("dict[str, Any]", now).get("keys", []))
        return [float(key["value"]) for key in keys]
    return [float(now)] if isinstance(now, int | float) else []


def _nulls_taken(node: dict[str, Any]) -> None:
    """Take away what a patch set ``null`` of a Planar Tracker or a Text+, as the engine reads it:
    a frame of the path of the one, a part of the other."""
    params = cast("dict[str, Any]", node.get("params", {}))
    if node["kind"] == "planar_tracker" and isinstance(params.get("path"), dict):
        path = cast("dict[str, Any]", params["path"])
        params["path"] = {frame: one for frame, one in path.items() if one is not None}
    if node["kind"] == "text_plus":
        for part in _TEXT_PLUS_PARTS:
            if part in params and params[part] is None:
                del params[part]


_CLIP_CACHE_DEFAULTS: dict[str, Any] = {"fusion_output": "auto", "color_output": False}
"""The marks of a clip for the render cache that the engine does not write."""

_CACHE_DEFAULTS: dict[str, Any] = {
    "mode": "smart",
    "format": "lossless",
    "user_transitions": False,
    "user_composites": False,
    "user_fusion_effects": True,
}
"""The settings of the render cache of a project that the engine does not write."""


def _without_defaults(given: dict[str, Any], defaults: dict[str, Any]) -> dict[str, Any]:
    """Marks or settings of the render cache as the engine writes them: those that it knows and
    that are not their defaults (its checks of their values are not copied here)."""
    return {
        key: value for key, value in given.items() if key in defaults and value != defaults[key]
    }


def _set_raw(holder: dict[str, Any], key: str, raw: dict[str, Any] | None) -> None:
    """Keep settings of camera raw under a key, whole; none, or settings of nothing, are not kept,
    as the engine keeps none."""
    if raw:
        holder[key] = copy.deepcopy(raw)
    else:
        holder.pop(key, None)


def _patched(params: dict[str, Any], patch: dict[str, Any]) -> dict[str, Any]:
    """The params with a patch put in: objects into objects, other values in place."""
    out = copy.deepcopy(params)
    for key, value in patch.items():
        if isinstance(out.get(key), dict) and isinstance(value, dict):
            out[key] = _patched(out[key], cast("dict[str, Any]", value))
        else:
            out[key] = copy.deepcopy(value)
    return out


def grey_frame(bins: int, value: float = 128 / 255) -> dict[str, Any]:
    """The figures of a frame of 4 x 2 pixels all of one grey, as ``scopes.statistics``."""
    return frame_of([(value, value, value)] * 8, bins)


def frame_of(pixels: list[tuple[float, float, float]], bins: int) -> dict[str, Any]:
    """The figures of pixels of R', G' and B' as ``scopes.statistics`` answers them."""
    names = ("red", "green", "blue", "luma")
    values = [(r, g, b, 0.2126 * r + 0.7152 * g + 0.0722 * b) for r, g, b in pixels]
    counts = {name: [0] * bins for name in names}
    for value in values:
        for name, one in zip(names, value, strict=True):
            counts[name][round(min(max(one, 0.0), 1.0) * (bins - 1))] += 1
    figures: dict[str, Any] = {}
    for at, name in enumerate(names):
        each = [value[at] for value in values]
        figures[name] = {"min": min(each), "max": max(each), "mean": sum(each) / len(each)}
    return {
        "frame": 0,
        "width": len(pixels),
        "height": 1,
        "samples": len(pixels),
        **figures,
        "chroma": {
            "centroid": [0.0, 0.0],
            "spread": [0.0, 0.0],
            "radius": 0.0,
            "saturation": 0.0,
            "hue": 0.0,
        },
        "percentiles": {
            name: {
                "1": figures[name]["min"],
                "50": figures[name]["mean"],
                "99": figures[name]["max"],
            }
            for name in names
        },
        "histogram": {"bins": bins, **counts},
    }


def png_of_grey(width: int, height: int, level: int, *, bits: int = 8) -> bytes:
    """An opaque PNG of R'G'B' of 8 bits, every pixel the grey ``level``, as a thumbnail is; or
    of 16 bits, as ``photo.look`` draws one, the grey widened to ``level`` times 257."""

    def chunk(kind: bytes, body: bytes) -> bytes:
        crc = zlib.crc32(kind + body) & 0xFFFFFFFF
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", crc)

    sample = bytes([level]) if bits == 8 else (level * 257).to_bytes(2, "big")
    row = b"\x00" + sample * (width * 3)
    header = struct.pack(">IIBBBBB", width, height, bits, 2, 0, 0, 0)
    return b"".join(
        (
            b"\x89PNG\r\n\x1a\n",
            chunk(b"IHDR", header),
            chunk(b"IDAT", zlib.compress(row * height)),
            chunk(b"IEND", b""),
        )
    )


def _current_look(photo: dict[str, Any]) -> dict[str, Any]:
    """The current version of a photo: the look that it shows."""
    looks: list[dict[str, Any]] = photo["versions"]
    return looks[int(photo.get("version", 0))]


def _picture(media: dict[str, Any]) -> tuple[int, int]:
    """The size of the picture of a still as it is stored, as its facts say it: 16 by 16, as the
    media of the fake are, where they say none."""
    facts = cast("dict[str, Any]", media.get("facts") or {})
    video = cast("dict[str, Any]", facts.get("video") or {})
    return int(video.get("width", 16)), int(video.get("height", 16))


def _framed(look: dict[str, Any], media: dict[str, Any]) -> tuple[int, int]:
    """The size of a version of a photo as its frame shows it (output pixels): of its crop, else
    of its picture turned upright by its media and by the quarter turns of the frame."""
    frame: dict[str, Any] = look.get("frame") or {}
    crop = frame.get("crop")
    if isinstance(crop, dict):
        cropped = cast("dict[str, Any]", crop)
        return max(1, round(float(cropped["width"]))), max(1, round(float(cropped["height"])))
    width, height = _picture(media)
    facts = cast("dict[str, Any]", media.get("facts") or {})
    video = cast("dict[str, Any]", facts.get("video") or {})
    quarters = int(frame.get("turns", 0)) + int(video.get("rotation", 0)) // 90
    return (height, width) if quarters % 2 else (width, height)


def _edited(look: dict[str, Any]) -> bool:
    """Whether a version of a photo is edited, as the engine tells it: its grade has a node, its
    frame is other than the whole picture as it stands, or it holds a preset, camera raw, lens
    corrections, layers, a selection or effects."""
    frame: dict[str, Any] = look.get("frame") or {}
    grade: dict[str, Any] = look.get("grade") or {}
    turned = ("angle", "turns", "flip_horizontal", "flip_vertical")
    framed = frame.get("crop") is not None or any(frame.get(key) for key in turned)
    kept = ("preset", "raw", "lens", "layers", "selection", "effects")
    return framed or any(key in look for key in kept) or bool(grade.get("nodes"))


def _album_row(album: dict[str, Any]) -> dict[str, Any]:
    """What ``photos.list`` tells of an album: its id, its name, its parent where it has one,
    and its photos."""
    row: dict[str, Any] = {"id": album["id"], "name": album.get("name", "")}
    if album.get("parent") is not None:
        row["parent"] = album["parent"]
    row["photos"] = list(album.get("photos", []))
    return row


def _hash_of(*parts: object) -> str:
    """A hash of the form of the pixel store's (64 lowercase hexadecimal digits), the same for
    the same parts: the SHA-256 of them written as JSON."""
    return hashlib.sha256(json.dumps(parts).encode()).hexdigest()


def _shape_bounds(
    shape: dict[str, Any], old: list[float] | None, whole: list[float]
) -> list[float] | None:
    """The bounds of what a shape of ``photo.select`` selects, within the photo ``whole``: the
    rectangle about a rectangle, an ellipse or a polygon; all of the photo of a shape that
    selects by the pixels; none of ``none``; and of ``invert`` and ``modify`` what they make of
    the bounds of the selection there is, ``old``."""
    kind = shape["kind"]
    if kind in ("rect", "ellipse"):
        box = [float(shape[key]) for key in ("x", "y", "width", "height")]
    elif kind == "polygon":
        points = cast("list[list[float]]", shape["points"])
        if len(points) < 3:
            raise RefusedError(-32602, "a polygon is of 3 points or more", {"reason": "shape"})
        xs, ys = [float(one[0]) for one in points], [float(one[1]) for one in points]
        box = [min(xs), min(ys), max(xs) - min(xs), max(ys) - min(ys)]
    elif kind == "none":
        return None
    elif kind == "invert":
        return None if old == whole else whole
    elif kind == "modify":
        if old is None:
            return None
        grown = {"expand": 1.0, "contract": -1.0}.get(str(shape.get("by")), 0.0)
        by = grown * float(shape.get("px", 0))
        box = [old[0] - by, old[1] - by, old[2] + 2 * by, old[3] + 2 * by]
    else:
        box = whole
    return _meet(box, whole)


def _meet(one: list[float], other: list[float]) -> list[float] | None:
    """The rectangle that two rectangles ``[x, y, width, height]`` share, or none."""
    left, top = max(one[0], other[0]), max(one[1], other[1])
    right = min(one[0] + one[2], other[0] + other[2])
    bottom = min(one[1] + one[3], other[1] + other[3])
    if right <= left or bottom <= top:
        return None
    return [left, top, right - left, bottom - top]


def _combined(old: list[float] | None, new: list[float] | None, mode: str) -> list[float] | None:
    """The bounds of a selection made of the bounds of a new one and of the old by a mode of
    ``photo.select``: the new in place of the old, the rectangle about both, the old where the
    new leaves any of it, or what both cover."""
    if mode == "replace":
        return new
    if old is None:
        return new if mode == "add" else None
    if new is None:
        return None if mode == "intersect" else old
    if mode == "add":
        left, top = min(old[0], new[0]), min(old[1], new[1])
        right = max(old[0] + old[2], new[0] + new[2])
        bottom = max(old[1] + old[3], new[1] + new[3])
        return [left, top, right - left, bottom - top]
    if mode == "subtract":
        return None if _meet(old, new) == old else old
    return _meet(old, new)


def _ai_models(home: Path) -> dict[str, Any]:
    """What ``ai.models`` answers of a machine where no runtime of inference can run: the
    runtime of DirectML for the card, and the models of Select Subject and of AI remove, none
    of whose files are pinned yet, so that none can be downloaded (``home`` is the folder of AI
    that their paths are under)."""

    def file(holder: Path, name: str, role: str | None = None) -> dict[str, Any]:
        told: dict[str, Any] = {
            "name": name,
            "size": None,
            "sha256": None,
            "urls": [f"https://models.invalid/{holder.parent.name}-{holder.name}-{name}"],
            "path": str(holder / name),
            "part": str(holder / f"{name}.part"),
            "state": "missing",
        }
        if role is not None:
            told["role"] = role
        return told

    def model(id: str, title: str, purpose: str, memory: int) -> dict[str, Any]:
        holder = home / "models" / id / "1"
        return {
            "id": id,
            "version": "1",
            "title": title,
            "purpose": [purpose],
            "licence": "Apache-2.0",
            "source": f"https://models.invalid/{id}",
            "memory": memory,
            "files": [file(holder, f"{id}.onnx"), file(holder, "LICENSE", "licence")],
            "state": "unpinned",
            "loaded": False,
        }

    runtime = home / "runtime" / "onnxruntime-directml" / "1.24.4"
    return {
        "runtime": {
            "available": False,
            "device": "cpu",
            "wanted": "cpu",
            "loaded": None,
            "cpu": None,
            "gpu": {"installed": False, "version": "1.24.4"},
            "problem": "no_runtime",
            "detail": "there is no onnxruntime.dll beside the engine",
            "memory": {"models": 0},
        },
        "runtimes": [
            {
                "id": "onnxruntime-directml",
                "version": "1.24.4",
                "title": "ONNX Runtime with DirectML",
                "licence": "MIT",
                "files": [file(runtime, "onnxruntime.dll"), file(runtime, "DirectML.dll")],
                "state": "unpinned",
            }
        ],
        "models": [
            model("birefnet_lite", "BiRefNet lite", "subject", 2 << 30),
            model("migan", "MI-GAN", "remove", 512 << 20),
        ],
    }


# Video AI (``PROTOCOL.md``, Video AI)

_VIDEO_JOBS: dict[str, str] = {
    "transcribe": "media language? speakers? again?",
    "speakers": "media? count? reset?",
    "subtitles": "timeline from? to? track? language? max_line? lines? gap_frames?",
    "intelliscript": "media script name?",
    "remove_silence": (
        "timeline clips? tracks? from? to? by threshold_db? pre_head_ms? post_tail_ms? "
        "minimum_ms? fades? ripple?"
    ),
    "checkerboard": "timeline clips? track? from? to?",
    "scene_cuts": "media frames? method?",
    "detect_cuts": "timeline tracks? from? to? threshold? method?",
    "people": "media",
    "classify_sound": "media",
    "beats": "media",
    "reframe": "timeline clips object",
    "smart_switch": "timeline clip settings",
    "speed_warp": "timeline clip frames?",
    "smooth_cut": "timeline transition",
    "super_scale": "media",
    "ultra_nr": "timeline clip frames?",
    "magic_mask": "target direction frame",
    "parts": "target frames?",
    "depth": "target frames?",
    "normals": "target frames?",
    "object_removal": "target",
    "face_track": "target direction frame",
    "stems": "media process strong? rate layout",
    "leveler": "media settings rate",
    "audio_assistant": "timeline standard",
    "music_edit": "timeline clip length",
    "audio_pan": "timeline track from to axis point",
}
"""The 28 kinds of the video jobs and their fields (``PROTOCOL.md``, Video jobs), those that may be
left out marked ``?``."""

_VIDEO_SERIES: dict[str, str] = {
    "transcribe": "transcribe",
    "scene_cuts": "scene",
    "speed_warp": "warp",
    "smooth_cut": "smooth",
    "ultra_nr": "ultra_nr",
    "magic_mask": "mask",
    "parts": "parts",
    "depth": "depth",
    "normals": "normals",
    "object_removal": "fill",
    "face_track": "face",
    "stems": "stems",
    "leveler": "leveler",
}
"""The kind of the series of the cache of AI that a video job of each kind makes; the others make
none."""

_ON_THE_CARD = frozenset(
    {"speed_warp", "smooth_cut", "super_scale", "ultra_nr", "magic_mask", "depth", "normals"}
    | {"object_removal"}
)
"""The kinds of the video jobs that the engine runs in the lane of the graphics card: the others
run in the processor's, as the fake has no model to run on the card."""

_EDITED: dict[str, dict[str, Any]] = {
    "remove_silence": {"removed": 0},
    "detect_cuts": {"cuts": []},
    "smart_switch": {"cuts": 0},
    "audio_pan": {"points": 0, "lost": 0, "model": None},
}
"""What a video job that edits a timeline tells that it did, where it changes nothing of it."""

_VIDEO_AI_OPS = frozenset(
    {"set_media_ai", "set_clip_ai", "set_project_ai", "set_speaker", "set_person"}
    | {"add_smart_bin", "remove_smart_bin", "set_smart_bin", "set_track_ai", "add_cue"}
    | {"remove_cue"}
)
"""The operations of video AI, and those of cues, which the fake applies simply."""

_SPOKEN: list[dict[str, Any]] = [
    {"start_us": 0, "end_us": 400_000, "text": "Hello"},
    {"start_us": 500_000, "end_us": 1_000_000, "text": "world."},
]
"""The words that ``transcribe`` hears in media of which a test says nothing."""

_QWEN3 = "qwen3_asr_06b/1+qwen3_aligner_06b/1"
"""What makes the transcripts of the fake: Qwen3-ASR with its aligner, as the engine names them."""

_AI_ROOM = 64 << 30
"""How many bytes the cache of AI may take, as the engine's ``ROOM``."""

_FACE_RECT = [0.4, 0.2, 0.2, 0.3]
"""Where the fake finds a face: in shares of the upright picture."""

_CUE_TIME = re.compile(r"(?:(\d+):)?(\d{1,2}):(\d{2})[,.](\d{3})")
"""A time of a subtitle of SRT (``00:00:01,500``) or of WebVTT (``00:01.500``)."""

_Line = tuple[float, float, str, object]
"""A line of a file of a transcript: when it begins and ends, in seconds, its text and the id of
its speaker, or ``None``."""


def _video_job_checked(job: object) -> dict[str, Any]:
    """A video job as ``video.job`` and ``video.series`` take it: of a kind of the protocol, with
    the fields that its kind takes and those that it needs, refused as the engine refuses it
    (``job_kind``, ``job_fields``)."""
    asked: dict[str, Any] = {}
    if isinstance(job, dict):
        asked = copy.deepcopy(cast("dict[str, Any]", job))
    kind = asked.get("kind")
    fields = _VIDEO_JOBS.get(str(kind))
    if fields is None:
        message = f"there is no video job of kind {kind}"
        raise RefusedError(-32602, message, {"reason": "job_kind", "kind": kind})
    taken = {one.rstrip("?") for one in fields.split()}
    needed = {one for one in fields.split() if not one.endswith("?")}
    wrong = sorted((set(asked) - taken - {"kind"}) | (needed - set(asked)))
    if wrong:
        message = f"a job of {kind} takes {fields}, not {', '.join(wrong)}"
        raise RefusedError(-32602, message, {"reason": "job_fields", "fields": wrong})
    return asked


def _video_subject(job: dict[str, Any]) -> dict[str, Any]:
    """The scope fields and target of a job, as the engine's ``subject_of`` tells them."""
    subject: dict[str, Any] = {
        field: copy.deepcopy(job[field])
        for field in ("media", "timeline", "clip", "transition", "track")
        if field in job
    }
    target = job.get("target")
    if isinstance(target, dict):
        aim = cast("dict[str, Any]", target)
        place = cast("dict[str, Any]", aim.get("fusion", aim.get("grade", aim)))
        for field in ("timeline", "clip"):
            if field in place:
                subject[field] = copy.deepcopy(place[field])
        if "node" in aim or "node" in place:
            subject["node"] = aim.get("node", place.get("node"))
    return subject


def _runs_of(job: dict[str, Any]) -> list[list[int]]:
    """The items that a video job makes of its series, as one run: the frames that it names,
    else 25 from the frame that it starts at, or from 0."""
    frames = job.get("frames")
    if isinstance(frames, list) and len(cast("list[object]", frames)) == 2:
        first, last = cast("list[int]", frames)
        return [[int(first), int(last)]]
    start = job.get("frame")
    begins = start if isinstance(start, int) else 0
    return [[begins, begins + 24]]


def _runs_joined(runs: list[list[int]]) -> list[list[int]]:
    """Runs of items in order, those that overlap or touch joined."""
    joined: list[list[int]] = []
    for first, last in sorted(runs):
        if joined and first <= joined[-1][1] + 1:
            joined[-1][1] = max(joined[-1][1], last)
        else:
            joined.append([first, last])
    return joined


def _cut_in_the_middle(frames: int) -> list[float]:
    """The probabilities of a cut of ``frames`` source frames: none, but 0.9 in the middle."""
    values = [0.0] * frames
    values[frames // 2] = 0.9
    return values


def _listed_face(face: dict[str, Any]) -> dict[str, Any]:
    return {
        **{key: copy.deepcopy(face[key]) for key in ("media", "track", "frame", "rect")},
        "manual": bool(face.get("manual", False)),
    }


def _ai_of(thing: dict[str, Any]) -> dict[str, Any]:
    """What media, a clip, a track or the project holds of video AI: its ``ai``, or nothing."""
    return cast("dict[str, Any]", thing.get("ai") or {})


def _put(holder: dict[str, Any], key: str, value: object) -> None:
    """Set a field, or take it away where it is ``null``, ``false``, empty, or an empty list or
    object, as the engine leaves such a field out."""
    if value is None or value is False or value == "" or _empty(value):
        holder.pop(key, None)
    else:
        holder[key] = value


def _empty(value: object) -> bool:
    """Whether ``value`` is an empty list or an empty object."""
    if isinstance(value, list):
        return not cast("list[object]", value)
    if isinstance(value, dict):
        return not cast("dict[str, object]", value)
    return False


def _ai_put(holder: dict[str, Any], op: dict[str, Any], keys: list[str]) -> None:
    """Put what an operation gives into the ``ai`` of a thing, none written where it holds
    nothing."""
    ai = dict(_ai_of(holder))
    for key in keys:
        _put(ai, key, copy.deepcopy(op[key]))
    _put(holder, "ai", ai)


def _identity_of(media: dict[str, Any]) -> str:
    """The identity digest of media: zeros, as the media of the fake has, where it says none."""
    identity = cast("dict[str, Any]", media.get("identity") or {})
    return str(identity.get("digest", "0" * 64))


def _rate_of(media: dict[str, Any]) -> dict[str, int]:
    """The rate of the picture of media: 25 frames a second where its facts say none."""
    facts = cast("dict[str, Any]", media.get("facts") or {})
    video = cast("dict[str, Any]", facts.get("video") or {})
    return cast("dict[str, int]", video.get("rate") or {"num": 25, "den": 1})


def _size_of(media: dict[str, Any]) -> tuple[int, int]:
    """The width and the height of the picture of media: 1920 by 1080 where its facts say none."""
    facts = cast("dict[str, Any]", media.get("facts") or {})
    video = cast("dict[str, Any]", facts.get("video") or {})
    return int(video.get("width") or 1920), int(video.get("height") or 1080)


def _media_seconds(media: dict[str, Any]) -> float:
    """How long media lasts, in seconds; for ever where its facts say nothing."""
    facts = cast("dict[str, Any]", media.get("facts") or {})
    duration = cast("dict[str, Any] | None", facts.get("duration"))
    if duration is None:
        return float("inf")
    return int(duration["ticks"]) / int(duration["scale"])


def _media_frames(media: dict[str, Any]) -> int:
    """How many source frames media has: 25 where its facts say nothing of how long it is."""
    seconds = _media_seconds(media)
    if seconds == float("inf"):
        return 25
    rate = _rate_of(media)
    return max(1, round(seconds * rate["num"] / rate["den"]))


def _mark_of(media: dict[str, Any], frame: int) -> dict[str, int]:
    """The start of a source frame of media as a mark of it, in the time scale of its duration."""
    rate = _rate_of(media)
    facts = cast("dict[str, Any]", media.get("facts") or {})
    duration = cast("dict[str, Any]", facts.get("duration") or {})
    scale = int(duration.get("scale", rate["num"]))
    return {"ticks": frame * rate["den"] * scale // rate["num"], "scale": scale}


def _transcript_of(
    media: dict[str, Any], words: list[dict[str, Any]], language: str, engine: str
) -> dict[str, Any]:
    """A transcript of media as the pixel store keeps it: its words, and one sentence of them."""
    sentences: list[list[int]] = [[0, len(words)]] if words else []
    return {
        "version": 1,
        "kind": "transcript",
        "media": _identity_of(media),
        "language": language,
        "engine": engine,
        "words": words,
        "sentences": sentences,
    }


def _transcript_changed(words: list[dict[str, Any]], change: dict[str, Any]) -> None:
    """Make a change of a transcript to its words, as simply as the fake makes it: refused, as
    the engine refuses one out of the words (``out_of_range``, ``transcript``)."""
    kind = change.get("kind")
    try:
        if kind == "text":
            words[int(change["word"])]["text"] = str(change["text"])
        elif kind in ("delete", "undelete", "speaker"):
            first, end = int(change["from"]), int(change["to"])
            if not 0 <= first < end <= len(words):
                raise IndexError(first)
            for word in words[first:end]:
                if kind == "speaker":
                    _put(word, "speaker", change.get("speaker"))
                else:
                    _put(word, "deleted", kind == "delete")
        elif kind == "replace":
            find, made = str(change["find"]), str(change["with"])
            for word in words:
                if find and not word.get("deleted") and find in str(word["text"]):
                    word["text"] = str(word["text"]).replace(find, made)
        else:
            raise KeyError(kind)
    except (KeyError, IndexError, TypeError, ValueError) as error:
        message = f"the change {change!r} is out of the words of the transcript"
        data = {"reason": "out_of_range", "what": "transcript"}
        raise RefusedError(-32602, message, data) from error


def _word_played(
    clip: dict[str, Any], rate: dict[str, int], index: int, word: dict[str, Any]
) -> dict[str, Any] | None:
    """A word of the media of a clip as the clip plays it: at frames of the timeline, by the
    clip's place, its In and its speed (forward); none where the clip does not show its middle."""
    source = cast("dict[str, Any]", clip["source"])
    begins = cast("dict[str, int]", source.get("in") or {"ticks": 0, "scale": 1})
    speed = cast("dict[str, int]", clip.get("speed") or {"num": 1, "den": 1})
    start, length = int(clip["start"]), int(clip["length"])
    shown = begins["ticks"] / begins["scale"]
    frames_a_second = rate["num"] / rate["den"] * speed["den"] / speed["num"]

    def frame(us: float) -> int:
        return start + int((us / 1e6 - shown) * frames_a_second // 1)

    middle = frame((word["start_us"] + word["end_us"]) / 2)
    if not start <= middle < start + length:
        return None
    first = max(start, frame(word["start_us"]))
    told: dict[str, Any] = {"clip": clip["id"], "media": source["media"], "word": index}
    told.update({"from": first, "to": min(start + length, max(first + 1, frame(word["end_us"])))})
    told["text"] = word["text"]
    for flag in ("joined", "silence", "deleted"):
        if word.get(flag):
            told[flag] = True
    if word.get("speaker"):
        told["speaker"] = word["speaker"]
    return told


def _begins_within(frame: int, first: object, end: object) -> bool:
    """Whether a frame lies within ``[first, end)``, each bound where it is given."""
    after = not isinstance(first, int) or frame >= first
    return after and (not isinstance(end, int) or frame < end)


def _joined(words: list[dict[str, Any]]) -> str:
    """The text of words as it is shown: a space between two, unless the second is joined."""
    return "".join(
        ("" if at == 0 or one.get("joined") else " ") + str(one["text"])
        for at, one in enumerate(words)
    )


def _written_word(word: dict[str, Any], deleted: bool) -> bool:
    """Whether a word is written into a file: no silence, and not struck out unless ``deleted``."""
    return not word.get("silence") and (deleted or not word.get("deleted"))


def _sentences_of(transcript: dict[str, Any], deleted: bool) -> list[_Line]:
    """The sentences of a transcript as lines of a file: when each begins and ends, in seconds
    of media time, its text and the speaker of its first word; silences, and the words struck
    out unless ``deleted``, left out."""
    words = cast("list[dict[str, Any]]", transcript["words"])
    sentences = cast("list[list[int]]", transcript.get("sentences") or [[0, len(words)]])
    lines: list[_Line] = []
    for first, end in sentences:
        said = [one for one in words[first:end] if _written_word(one, deleted)]
        if said:
            begins, ends = said[0]["start_us"] / 1e6, said[-1]["end_us"] / 1e6
            lines.append((begins, ends, _joined(said), said[0].get("speaker")))
    return lines


def _lines_of_words(
    words: list[dict[str, Any]], rate: dict[str, int], deleted: bool
) -> list[_Line]:
    """The words that a timeline plays as lines of a file: a line of each run of words of one
    clip, in seconds of the timeline."""
    fps = rate["num"] / rate["den"]
    runs: list[list[dict[str, Any]]] = []
    for word in words:
        if not _written_word(word, deleted):
            continue
        if runs and runs[-1][-1]["clip"] == word["clip"]:
            runs[-1].append(word)
        else:
            runs.append([word])
    return [
        (run[0]["from"] / fps, run[-1]["to"] / fps, _joined(run), run[0].get("speaker"))
        for run in runs
    ]


def _written(
    format: str,
    lines: list[_Line],
    fps: float,
    names: dict[str, str],
    *,
    timecodes: bool,
    speakers: bool,
) -> str:
    """Lines as the text of a file: a subtitle of SRT or of WebVTT each, or a line of text each,
    its timecode and its speaker's name before it where they are asked."""
    if format == "srt":
        blocks = [
            f"{number}\n{_clock(start, ',')} --> {_clock(end, ',')}\n{text}\n"
            for number, (start, end, text, _) in enumerate(lines, 1)
        ]
        return "\n".join(blocks)
    if format == "vtt":
        blocks = [
            f"{_clock(start, '.')} --> {_clock(end, '.')}\n{text}\n"
            for start, end, text, _ in lines
        ]
        return "\n".join(["WEBVTT\n", *blocks])
    written: list[str] = []
    for start, _, text, speaker in lines:
        head = f"[{_timecode(start, fps)}] " if timecodes else ""
        if speakers and isinstance(speaker, str):
            head += f"{names.get(speaker, speaker)}: "
        written.append(f"{head}{text}\n")
    return "".join(written)


def _clock(seconds: float, mark: str) -> str:
    """A time of a subtitle, ``HH:MM:SS,mmm`` of SRT (``mark`` a comma) or of WebVTT (a stop)."""
    ms = max(0, round(seconds * 1000))
    clock = f"{ms // 3_600_000:02}:{ms // 60_000 % 60:02}:{ms // 1000 % 60:02}"
    return f"{clock}{mark}{ms % 1000:03}"


def _timecode(seconds: float, fps: float) -> str:
    """A time as the timecode of its frame, ``HH:MM:SS:FF``, at the whole rate nearest ``fps``."""
    base = max(1, round(fps))
    frame = max(0, round(seconds * fps))
    hours, minutes, whole = frame // (3600 * base), frame // (60 * base) % 60, frame // base % 60
    return f"{hours:02}:{minutes:02}:{whole:02}:{frame % base:02}"


def _subtitles_read(text: str) -> list[tuple[float, float, str]]:
    """The subtitles of the text of an SRT or a WebVTT file: of each block that has a line of
    times (``-->``), the times, and the lines after it with their tags taken away."""
    read: list[tuple[float, float, str]] = []
    unified = text.replace("\r\n", "\n").lstrip("\ufeff")
    for block in re.split(r"\n\s*\n", unified):
        lines = block.strip("\n").split("\n")
        at = next((place for place, line in enumerate(lines) if "-->" in line), None)
        if at is None:
            continue
        times = cast("list[tuple[str, str, str, str]]", _CUE_TIME.findall(lines[at]))
        if len(times) < 2:
            continue
        said = re.sub(r"<[^>]*>", "", "\n".join(lines[at + 1 :])).strip()
        read.append((_seconds_of(times[0]), _seconds_of(times[1]), said))
    return read


def _seconds_of(parts: tuple[str, str, str, str]) -> float:
    """A time of a subtitle in seconds, from its hours (which WebVTT may leave out), minutes,
    seconds and milliseconds."""
    hours, minutes, seconds, millis = parts
    return int(hours or 0) * 3600 + int(minutes) * 60 + int(seconds) + int(millis) / 1000


def _language_of(name: object) -> str:
    """The language that the name of a file of subtitles says, as ``talk.zh.srt`` says ``zh``;
    none where it says none."""
    parts = Path(str(name or "")).name.split(".")
    tag = parts[-2] if len(parts) >= 3 else ""
    return tag.lower() if tag.isalpha() and 2 <= len(tag) <= 3 else ""


def _units_of(text: str) -> list[tuple[str, bool]]:
    """The units of a text that a transcript holds as words: a word a piece between spaces, but
    a character a unit of Chinese and Japanese, each joined to the one before it in its piece."""
    units: list[tuple[str, bool]] = []
    for piece in text.split():
        if any(_is_cjk(char) for char in piece):
            units += [(char, at > 0) for at, char in enumerate(piece)]
        else:
            units.append((piece, False))
    return units


def _is_cjk(char: str) -> bool:
    """Whether a character is of the kana or of the unified ideographs."""
    return "\u3040" <= char <= "\u30ff" or "\u4e00" <= char <= "\u9fff"


def _words_of_subtitles(
    read: list[tuple[float, float, str]],
) -> tuple[list[dict[str, Any]], list[list[int]]]:
    """The words of a transcript made of subtitles, and its sentences: the time of each subtitle
    spread over its units by their characters, a silence between two that are half a second
    apart or more, and a sentence of the words of each."""
    words: list[dict[str, Any]] = []
    sentences: list[list[int]] = []
    ended: float | None = None
    for start, end, text in read:
        if ended is not None and start - ended >= 0.5:
            gap = {"start_us": round(ended * 1e6), "end_us": round(start * 1e6), "text": ""}
            words.append({**gap, "silence": True})
        units = _units_of(text)
        count = sum(len(unit) for unit, _ in units) or 1
        first, at = len(words), start
        for unit, joined in units:
            later = at + (end - start) * len(unit) / count
            word: dict[str, Any] = {"start_us": round(at * 1e6), "text": unit}
            word["end_us"] = max(word["start_us"] + 1, round(later * 1e6))
            if joined:
                word["joined"] = True
            words.append(word)
            at = later
        if len(words) > first:
            sentences.append([first, len(words)])
        ended = end
    return words, sentences


def _bin_holds(smart: dict[str, Any], media: dict[str, Any], names: dict[str, str]) -> bool:
    """Whether media falls in a smart bin, as simply as the fake tells it: by its rules of the
    name, the people (by their names), the class and the labels of its sound and its kind; a
    rule of anything else holds of no media."""
    rules = cast("list[dict[str, Any]]", smart.get("rules", []))
    held = [_rule_holds(rule, media, names) for rule in rules]
    return all(held) if smart.get("all", True) else any(held)


def _rule_holds(rule: dict[str, Any], media: dict[str, Any], names: dict[str, str]) -> bool:
    """Whether a rule of a smart bin holds of media, its text compared in lower case."""
    values = _rule_values(str(rule.get("field")), media, names)
    wanted = str(rule.get("value", "")).lower()
    test = rule.get("test")
    if test == "is":
        return wanted in values
    if test == "is_not":
        return wanted not in values
    if test == "contains":
        return any(wanted in one for one in values)
    if test == "excludes":
        return not any(wanted in one for one in values)
    if test == "starts_with":
        return any(one.startswith(wanted) for one in values)
    return False


def _rule_values(field: str, media: dict[str, Any], names: dict[str, str]) -> list[str]:
    """What a rule of a smart bin tests of media, in lower case."""
    ai = _ai_of(media)
    sound = cast("dict[str, Any]", ai.get("sound") or {})
    if field == "name":
        return [str(media.get("name", "")).lower()]
    if field == "people":
        return [names.get(str(one), "").lower() for one in ai.get("people", [])]
    if field == "sound_category":
        return [str(sound["category"])] if sound else []
    if field == "sound_label":
        return [str(one).lower() for one in sound.get("labels", [])]
    if field == "kind":
        return [_media_kind(media)]
    return []


def _media_kind(media: dict[str, Any]) -> str:
    """The kind of media that a rule of a smart bin tests: ``still``, ``video`` or ``audio``."""
    facts = cast("dict[str, Any]", media.get("facts") or {})
    video = cast("dict[str, Any] | None", facts.get("video"))
    if video is None:
        return "audio"
    return "still" if video.get("still") else "video"


def _same_project(one: dict[str, Any], other: dict[str, Any]) -> bool:
    """Whether two projects are alike but for ``next_id``, which a gesture does not take back."""
    return {**one, "next_id": 0} == {**other, "next_id": 0}


def _duration(timeline: dict[str, Any]) -> int:
    """How many frames a timeline lasts: to the end of the last thing on it."""
    ends = [
        one["start"] + one["length"]
        for track in timeline["tracks"]
        for one in [*track.get("clips", []), *track.get("cues", [])]
    ]
    return max(ends, default=0)


_PAGE_MOST = 200
"""The rows of a page of ``timeline.clips`` and ``media.list`` at most, as the engine's ``MOST``."""


def _held(track: dict[str, Any]) -> list[dict[str, Any]]:
    """The clips of a track of picture or of sound, or the cues of a track of subtitles."""
    held: list[dict[str, Any]] = track.get(
        "cues" if track.get("kind") == "subtitle" else "clips", []
    )
    return held


def _paging_checked(params: dict[str, Any], takes: set[str]) -> None:
    """Refuse params that the engine does not take, or an offset or a limit below 0."""
    stray = sorted(set(params) - takes)
    if stray:
        raise RefusedError(-32602, f"unknown params: {', '.join(stray)}")
    for name in ("offset", "limit"):
        if params.get(name, 0) < 0:
            raise RefusedError(-32602, f"{name} is 0 or more")


def _needle(params: dict[str, Any]) -> str | None:
    """The text looked for, trimmed and in lower case as the engine's ``to_lowercase``; a text
    of spaces alone is refused."""
    search = params.get("search")
    if search is None:
        return None
    text = str(search).strip()
    if not text:
        raise RefusedError(-32602, "search is some text of a name; leave it out to list every item")
    return text.lower()


def _page(found: list[dict[str, Any]], params: dict[str, Any], key: str) -> dict[str, Any]:
    """``total`` and the rows from ``offset``, ``limit`` of them at most (200, the most)."""
    offset = int(params.get("offset", 0))
    limit = min(int(params.get("limit", _PAGE_MOST)), _PAGE_MOST)
    return {"total": len(found), key: found[offset : offset + limit]}


@dataclass
class Step:
    """A step of the history: the project before and after it, what was done, and by whom."""

    before: dict[str, Any]
    after: dict[str, Any]
    done: list[dict[str, Any]]
    made_by: str


def _media(path: Path) -> dict[str, Any]:
    return {
        "id": "",
        "path": str(path),
        "name": path.name,
        "bin": None,
        "mark_in": None,
        "mark_out": None,
        "identity": {"size": path.stat().st_size, "modified_us": 0, "digest": "0" * 64},
        "facts": {
            "duration": {"ticks": 25, "scale": 25},
            "video": {
                "width": 16,
                "height": 16,
                "rate": {"num": 25, "den": 1},
                "codec": "h264",
                "bits": 8,
                "rotation": 0,
            },
        },
    }


class Connection(asyncio.Protocol):
    """One client of the fake engine."""

    def __init__(self, fake: Fake) -> None:
        self.fake = fake
        self.buffer = b""
        self.client: str | None = None
        self.transport: asyncio.Transport | None = None
        self.kept: list[dict[str, Any]] = []

    def connection_made(self, transport: asyncio.BaseTransport) -> None:
        self.transport = cast("asyncio.Transport", transport)
        self.fake.connections.append(self)
        self.fake.log({"event": "connected"})

    def connection_lost(self, exc: Exception | None) -> None:
        self.fake.connections.remove(self)
        self.fake.last_left = time.monotonic()

    def data_received(self, data: bytes) -> None:
        self.buffer += data
        while b"\n" in self.buffer:
            line, _, self.buffer = self.buffer.partition(b"\n")
            if line.strip() and self.transport is not None and not self.transport.is_closing():
                self.read(line.rstrip(b"\r"))

    def read(self, line: bytes) -> None:
        """Answer a line, or refuse it as the engine does, with an id of null."""
        if len(line) > LIMIT:
            return self.refused(-32600, "request line exceeds 16 MiB")
        try:
            request: object = json.loads(line)
        except ValueError:
            return self.refused(-32700, "the line is not JSON")
        if not isinstance(request, dict):
            return self.refused(-32600, "not a request object")
        number = cast("dict[str, Any]", request).get("id")
        if isinstance(number, bool) or not isinstance(number, (int, str)):
            return self.refused(-32600, "a request has an id of a whole number or a string")
        self.handled(cast("dict[str, Any]", request))
        return None

    def refused(self, code: int, message: str) -> None:
        """Answer with an error that names no request."""
        self.send({"jsonrpc": "2.0", "id": None, "error": {"code": code, "message": message}})

    def send(self, message: dict[str, Any]) -> None:
        """Send a message as a line."""
        assert self.transport is not None
        if not self.transport.is_closing():
            self.transport.write(json.dumps(message).encode() + b"\n")

    def handled(self, request: dict[str, Any]) -> None:
        """Answer a request."""
        fake = self.fake
        method, number = str(request.get("method")), request.get("id")
        params = cast("dict[str, Any]", request.get("params") or {})
        fake.asked.append(method)
        assert self.transport is not None
        if method == fake.drop:
            fake.drop = None
            self.transport.close()
            return
        if method == fake.huge:
            fake.huge = None
            self.transport.write(b'{"pad": "' + b"x" * fake.huge_bytes + b'"}\n')
            return
        if method == fake.anonymous:
            fake.anonymous = None
            self.refused(-32600, "the line could not be read")
            return
        answer: dict[str, Any] = {"jsonrpc": "2.0", "id": number}
        try:
            if self.client is None and method != "hello":
                raise RefusedError(-32600, "hello is said first")
            if method in fake.refusals:
                answer["error"] = fake.refusals[method]
            else:
                found = getattr(fake, method.replace(".", "_"), None)
                if found is None:
                    raise RefusedError(-32601, f"there is no method {method}")
                result = found(self, params)
                answer["result"] = fake.results.get(method, result)
        except RefusedError as refused:
            answer["error"] = refused.error
        self.answered(answer)
        if method == "hello" and "result" in answer:
            for line in fake.noise:
                self.transport.write(line + b"\n")
        then = fake.then.pop(method, None)
        if then is not None:
            then()

    def answered(self, answer: dict[str, Any]) -> None:
        if self.fake.hold:
            self.kept.append(answer)
            self.fake.hold -= 1
            if self.fake.hold:
                return
            kept, self.kept = self.kept, []
            for one in reversed(kept):
                self.send(one)
            return
        self.send(answer)


@contextlib.asynccontextmanager
async def served(
    directory: Path, *, lock: bool = True, address: str | None = None
) -> AsyncGenerator[Fake]:
    """Serve a project in the loop of the test, and say in ``engine.lock`` where, if ``lock``.

    It listens at an address of the form of an engine's, unless another is given.
    """
    directory.mkdir(parents=True, exist_ok=True)
    fake = Fake(directory, address or address_of())
    close = await _listening(fake)
    if lock:
        _locked(fake)
    try:
        yield fake
    finally:
        close()
        for one in list(fake.connections):
            cast("asyncio.Transport", one.transport).close()
        await asyncio.sleep(0)


async def _listening(fake: Fake) -> Callable[[], None]:
    loop = asyncio.get_running_loop()
    if sys.platform == "win32":
        proactor = cast("asyncio.ProactorEventLoop", loop)
        servers = await proactor.start_serving_pipe(
            lambda: Connection(fake),  # pyright: ignore[reportArgumentType]
            fake.address,
        )

        def closed() -> None:
            for server in servers:
                server.close()

        return closed
    server = await loop.create_unix_server(lambda: Connection(fake), fake.address)

    def unlinked() -> None:
        server.close()
        with contextlib.suppress(OSError):
            Path(fake.address).unlink()

    return unlinked


def _locked(fake: Fake) -> None:
    started = datetime.now(UTC).isoformat()
    (fake.directory / "engine.lock").write_text(
        json.dumps({"pid": os.getpid(), "address": fake.address, "started": started}),
        encoding="utf-8",
    )


def _say(line: dict[str, Any], *, to: Any = None) -> None:
    out = to or sys.stderr
    out.write(json.dumps(line) + "\n")
    out.flush()


async def _engine(directory: Path, idle_seconds: int) -> None:
    directory.mkdir(parents=True, exist_ok=True)
    fake = Fake(directory, address_of())
    fake.log = _say
    close = await _listening(fake)
    _locked(fake)
    _say({"listening": fake.address, "pid": os.getpid(), "protocol": 2}, to=sys.stdout)
    # Where it would look for libraries, for a test to see.
    looks = ("PATH", "LD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH")
    _say({"event": "listening", "environment": {name: os.environ.get(name) for name in looks}})
    while fake.connections or time.monotonic() - fake.last_left < idle_seconds:  # noqa: ASYNC110
        await asyncio.sleep(0.02)
    close()
    (directory / "engine.lock").unlink()


_OS_REASON_TEST = 5
"""The kind of reasons for which macOS ends a program that is kept for tests (``sys/reason.h``
of XNU)."""

_OS_REASON_FLAG_NO_CRASH_REPORT = 0x1
"""What asks macOS to write no report of a crash for a program that it ends for a reason."""


def _abort() -> NoReturn:
    """End with SIGABRT, as a program that aborts ends, and on macOS leave no report of a crash.

    ``abort_with_reason`` of the C library of macOS ends the program with the same SIGABRT as
    ``abort``, which its parent sees the same, and the system writes no report of it when asked
    not to. Where it is not there, and elsewhere than on macOS, the program aborts as any does.
    """
    if sys.platform == "darwin":
        try:
            quietly = ctypes.CDLL(None).abort_with_reason
        except AttributeError:
            pass
        else:
            quietly.argtypes = (ctypes.c_uint32, ctypes.c_uint64, ctypes.c_char_p, ctypes.c_uint64)
            quietly.restype = None
            quietly(
                _OS_REASON_TEST,
                0,
                b"a fake engine of the tests aborts",
                _OS_REASON_FLAG_NO_CRASH_REPORT,
            )
    os.abort()


def main(argv: list[str]) -> int:
    """Run as the engine is run, or end as one that cannot start ends."""
    parser = argparse.ArgumentParser()
    parser.add_argument("--project", required=True, type=Path)
    parser.add_argument("--headless", action="store_true")
    parser.add_argument("--idle-seconds", default="30")
    parser.add_argument("--mode", nargs="+", default=["listen"])
    args = parser.parse_args(argv)
    mode, *rest = args.mode
    directory: Path = args.project
    if not args.idle_seconds.isdigit():
        _say({"error": f"--idle-seconds takes whole seconds, not {args.idle_seconds}"})
        return 2
    if mode == "held":
        _say({"held": {"pid": 1, "address": rest[0] if rest else 7}})
        return 3
    if mode == "held-moved":
        (directory / "engine.lock").write_text(json.dumps({"address": rest[0]}), encoding="utf-8")
        _say({"held": {"pid": 1, "address": address_of()}})
        return 3
    marked = directory / "contended"
    if mode == "contended" or (mode == "contended-once" and not marked.exists()):
        directory.mkdir(parents=True, exist_ok=True)
        marked.touch()
        _say({"contended": True})
        return 3
    if mode == "error":
        _say({"error": "project.json cannot be read"})
        return 2
    if mode == "exit":
        sys.stderr.write("not json\n[1]\n")
        _say({"event": "failed"})
        return 5
    if mode == "libraries":
        sys.stderr.flush()
        os._exit(-1073741515)
    if mode == "unloaded":
        # As dyld says it of the engine, before its main runs, for a library beside it.
        library = Path(__file__).parent / "libavutil.61.dylib"
        sys.stderr.write(
            f"dyld[{os.getpid()}]: Library not loaded: @loader_path/{library.name}\n"
            f"  Referenced from: <D1C4AFD6-368C-3E41-A47D-0B0156F53709> {__file__}\n"
            f"  Reason: tried: '{library}' (no such file)\n"
        )
        sys.stderr.flush()
        _abort()
    if mode == "abort":
        sys.stderr.write("thread 'main' panicked at src/main.rs:1:1:\nno engine today\n")
        sys.stderr.flush()
        _abort()
    if mode in ("babble", "elsewhere"):
        elsewhere = r"\\.\pipe\elsewhere" if sys.platform == "win32" else "/tmp/elsewhere.sock"
        said = {"listening": elsewhere, "pid": os.getpid(), "protocol": 2}
        print("hello there" if mode == "babble" else json.dumps(said), flush=True)
        time.sleep(60)
        return 0
    if mode in ("recovering", "stuck"):
        # Reading the project: "recovering" makes progress, "stuck" says that it is alive and
        # reading, but its count does not grow (a read that hangs).
        for at in range(16 if mode == "recovering" else 600):
            reading = {
                "event": "project_recovery",
                "phase": "reading",
                "progress": at + 1 if mode == "recovering" else 1,
            }
            print(json.dumps(reading), file=sys.stderr, flush=True)
            time.sleep(0.1)
    if mode == "silent":
        time.sleep(60)
        return 0
    asyncio.run(_engine(directory, int(args.idle_seconds)))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

"""The agent's exports by a render preset, its render queue and its list of the presets.

Plan of phase 5, T13: ``video_render`` with a preset, a range, the sound of the export and the
sound alone; ``video_render_queue``; and ``video_info`` with ``scope="render_presets"``. The
presets are the engine's: the fake engine reads the file that the engine's tests keep of them.
"""

import json
import os
import sys
from collections.abc import AsyncIterator
from functools import partial
from pathlib import Path
from typing import Any, cast

import pytest

import clavilux.approval
import clavilux.fs
import clavilux.sandbox
import clavilux.video
from clavilux.approval import APPROVAL_ASK, ApprovalRequest, Outcome
from clavilux.fs import FS, Access, Refuse
from clavilux.kernel import Context
from clavilux.sandbox import SANDBOX
from clavilux.tools import ToolOutcome, ToolRun
from clavilux.video import VIDEO_PROGRESS, VIDEOS, Config, RenderProgress, Videos, edits, tools_of
from clavilux.video.engine import Engine, EngineError
from support.desk import Desk
from support.fake_engine import Fake, served
from support.loop import Harness
from support.studio import clip_of, timeline_of, track_of
from support.studio_tools import desk_of, result

pytestmark = pytest.mark.usefixtures("studio_here")

ROOT = Path(__file__).resolve().parents[2]
TABLE = ROOT / "engine" / "crates" / "server" / "tests" / "data" / "render-presets.json"


def preset(id: str) -> dict[str, Any]:
    """A preset of the studio, as the engine's tests keep it."""
    table = json.loads(TABLE.read_text(encoding="utf-8"))
    return next(one for one in table["presets"] if one["id"] == id)


@pytest.fixture
async def studio(ctx: Context, tmp_path: Path) -> AsyncIterator[tuple[Desk, Fake]]:
    desk = await desk_of(ctx, tmp_path)
    async with served(desk.work / ".clavilux" / "studio") as fake:
        yield desk, fake


async def seeded(desk: Desk, fake: Fake) -> None:
    """Timeline ``t1``, named Cut: a clip of a media of the workspace, and the subtitle track
    S1, which is shown."""
    (desk.work / "talk.wav").write_bytes(b"fake audio")
    imported = result(await desk.call("video_import", paths=["talk.wav"]))
    fake.project["timelines"] = [
        timeline_of(
            track_of("A1", [clip_of("c20", 0, 50, media=imported["added"][0])]),
            edits.track("subtitle", id="S1"),
        )
    ]


async def angled(desk: Desk, fake: Fake, outside: Path) -> dict[str, Any]:
    """As :func:`seeded`, with a clip of the multicam clip ``t2`` on V1 of ``t1``: the clip, cut
    from V2 of ``t2``, the angle of the media ``outside``. V1 is the angle of a media of the
    workspace."""
    await seeded(desk, fake)
    (heard,) = fake.project["media"]
    fake.project["media"] += [
        {**heard, "id": "near", "path": str(desk.work / "near.mov")},
        {**heard, "id": "far", "path": str(outside)},
    ]
    begins = {"ticks": 0, "scale": 25600}
    source = {"kind": "nested", "timeline": "t2", "track": "V2", "in": begins}
    clip = {**clip_of("c30", 0, 50), "source": source}
    angles = timeline_of(
        track_of("V1", [clip_of("k1", 0, 50, media="near")], kind="video"),
        track_of("V2", [clip_of("k2", 0, 50, media="far")], kind="video"),
    )
    fake.project["timelines"][0]["tracks"].insert(0, track_of("V1", [clip], kind="video"))
    fake.project["timelines"].append({**angles, "id": "t2", "name": "Angles", "multicam": {}})
    return clip


async def engine_of(desk: Desk) -> Engine:
    """The engine, asked without the tools: nothing is checked, as of another client of it."""
    run = ToolRun("other", desk.work, desk.session)
    return (await desk.ctx.use(VIDEOS).editor(run, "video_render_queue")).engine


async def queued(desk: Desk, *jobs: dict[str, Any]) -> None:
    """Add jobs to the queue as another client of the engine does."""
    await (await engine_of(desk)).queue_renders(jobs)


def code_of(refused: ToolOutcome) -> str:
    """The code that a call was refused with."""
    assert refused.error is not None, refused.text
    return refused.error.code


def test_the_render_tools_are_given_and_say_what_they_take() -> None:
    tools = {tool.name: tool for tool in tools_of(Videos(Config(), None))}
    queue = tools["video_render_queue"]
    asked = cast("dict[str, Any]", queue.schema.parameters["properties"])
    render = cast("dict[str, Any]", tools["video_render"].schema.parameters["properties"])
    info = cast("dict[str, Any]", tools["video_info"].schema.parameters["properties"])

    assert queue.effect == "write"
    assert asked["action"]["enum"] == ["list", "add", "start", "stop", "retry", "remove", "wait"]
    assert {"jobs", "folder", "ids", "wait_seconds"} <= set(asked)
    assert (asked["wait_seconds"]["default"], asked["wait_seconds"]["maximum"]) == (60, 3600)
    for word in ("Deliver page", "wait_seconds", "timed_out", "replace", "busy"):
        assert word in queue.schema.description, word
    # A job that was taken out cannot be put back, and most that may not start are the user's.
    assert "remove it only if they ask" in queue.schema.description
    assert render["codec"]["enum"] == ["h264", "hevc", "prores", "av1", "dnxhr"]
    assert {"preset", "range", "audio", "sound_only", "subtitles", "replace"} <= set(render)
    # What is not given is left out, and is not null: a model is not told of null.
    assert "anyOf" not in render["preset"]
    assert "default" not in render["codec"]
    for word in ("preset", "sound_only", "encoder", "fallback", "light", "files", "warnings"):
        assert word in tools["video_render"].schema.description, word
    assert "render_presets" in json.dumps(info["scope"])
    assert "scope=render_presets" in tools["video_info"].schema.description


async def test_the_render_presets_are_listed_in_short(studio: tuple[Desk, Fake]) -> None:
    desk, fake = studio
    table = json.loads(TABLE.read_text(encoding="utf-8"))["presets"]

    told = result(await desk.call("video_info", scope="render_presets"))

    assert told["scope"] == "render_presets"
    assert [one["id"] for one in told["presets"]] == [one["id"] for one in table]
    listed = {one["id"]: one for one in told["presets"]}
    youtube, kept = listed["builtin:youtube_1080p"], preset("builtin:youtube_1080p")
    assert (youtube["name"], youtube["group"], youtube["extension"]) == (
        "YouTube 1080p",
        "youtube",
        "mp4",
    )
    assert (youtube["codec"], youtube["size"]) == ("h264", "1920x1080")
    assert youtube["bitrate"] == kept["settings"]["bitrate"]["average"]
    assert youtube["audio"] == kept["settings"]["audio"]
    assert youtube["quick_export"] is True
    assert "official" not in youtube, "said only where the numbers are not the platform's"
    assert listed["builtin:douyin_vertical"]["official"] is False
    assert listed["builtin:douyin_vertical"]["scaling"] == "fill"
    assert listed["builtin:audio_only"]["sound_only"] is True
    assert "codec" not in listed["builtin:audio_only"]
    # The long notes of the presets are not handed to the model with every list.
    assert all("note" not in one and "settings" not in one for one in told["presets"])
    assert "render.presets.list" in fake.asked
    assert "project.get" not in fake.asked[fake.asked.index("render.presets.list") :]


async def test_burning_a_subtitle_track_is_explicit_for_presets_and_custom_exports(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    result(await desk.call("video_render", burn_subtitles=True, path="out/burned.mp4"))
    assert fake.rendered[-1]["subtitle_formats"] == ["srt", "burned"]
    result(
        await desk.call(
            "video_render", preset="builtin:youtube_1080p", burn_subtitles=True, path="out/p.mp4"
        )
    )
    assert fake.rendered[-1]["subtitle_formats"] == ["srt", "burned"]


async def test_an_export_by_a_preset_is_rendered_with_its_settings(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    progress: list[RenderProgress] = []
    desk.ctx.on(VIDEO_PROGRESS, progress.append)
    kept = preset("builtin:youtube_1080p")

    # By its name, then by its id without what says that it is the studio's.
    rendered = result(await desk.call("video_render", preset="YouTube 1080p"))
    first = fake.rendered[-1]
    tall = result(await desk.call("video_render", preset="douyin_vertical", path="out/tall.mp4"))
    loud = result(
        await desk.call(
            "video_render",
            preset="builtin:youtube_1080p",
            path="out/loud.mp4",
            range={"from": 0, "to": 25},
            audio={"normalize": {"standard": "ebu-r128"}},
            subtitles=[],
        )
    )

    film = desk.work / "out/Cut.mp4"
    assert Path(rendered["path"]) == film
    assert film.is_file()
    assert (rendered["preset"], rendered["state"]) == ("YouTube 1080p", "done")
    assert (rendered["encoder"], rendered["fallback"]) == ("h264_fake", False)
    # Every file of the export, as the engine named them: the film, and the SRT beside it.
    assert [Path(one) for one in rendered["files"]] == [film, desk.work / "out/Cut.srt"]
    assert "warnings" not in rendered
    # The settings are the engine's, of the preset for this timeline of 25 frames a second.
    assert (first["codec"], first["profile"]) == ("h264", "high")
    assert first["bitrate"] == kept["settings"]["bitrate"]
    assert first["keyframe_interval"] == 13
    assert first["audio"] == kept["settings"]["audio"]
    assert first["subtitle_tracks"] == ["S1"]
    assert (Path(first["path"]), first["replace"]) == (film, False)
    # A vertical preset on a landscape timeline: the engine's warning is handed on.
    assert [one["warning"] for one in tall["warnings"]] == ["crop", "enlarged"]
    # What of the sound is asked for takes the place of the preset's, key by key.
    last = fake.rendered[-1]
    assert last["audio"] == {
        **kept["settings"]["audio"],
        "normalize": {"standard": "ebu-r128", "mode": "normalize"},
    }
    assert last["range"] == {"from": 0, "to": 25}
    assert "subtitle_tracks" not in last
    assert [Path(one) for one in loud["files"]] == [desk.work / "out/loud.mp4"]
    assert fake.asked.count("render.presets.apply") == 3
    assert fake.asked.count("render.files") == 3
    assert progress[0].progress.state == "running"
    assert progress[-1].progress.state == "done"


async def test_a_preset_has_its_own_codec_and_one_that_is_not_there_is_said(
    studio: tuple[Desk, Fake],
    tmp_path: Path,
) -> None:
    desk, fake = studio
    await seeded(desk, fake)

    both = await desk.call("video_render", preset="YouTube 1080p", codec="hevc")
    alone = await desk.call("video_render", preset="YouTube 1080p", sound_only=True)
    quality = await desk.call("video_render", sound_only=True, quality="small")
    missing = await desk.call("video_render", preset="Vimeo")
    outside = await desk.call(
        "video_render", preset="YouTube 1080p", path=str(tmp_path / "elsewhere.mp4")
    )

    for refused in (both, alone, quality, missing):
        assert refused.error is not None
        assert refused.error.code == "VIDEO_DELIVERY"
    assert "codec" in both.text
    assert "sound_only" in alone.text
    assert "quality" in quality.text
    assert "render_presets" in missing.text
    assert outside.error is not None
    assert outside.error.code == "OUTSIDE_WORKING_DIRECTORY"
    assert "render.start" not in fake.asked
    assert not (desk.work / "out").exists()


async def test_the_sound_alone_and_a_range_are_rendered(studio: tuple[Desk, Fake]) -> None:
    desk, fake = studio
    await seeded(desk, fake)

    plain = result(await desk.call("video_render", sound_only=True, subtitles=[]))
    first = fake.rendered[-1]
    flac = result(
        await desk.call(
            "video_render",
            sound_only=True,
            audio={"codec": "flac", "rate": 44100},
            range={"from": 5, "to": 20},
            subtitles=[],
        )
    )
    picture = result(
        await desk.call("video_render", codec="dnxhr", range={"from": 0, "to": 10}, subtitles=[])
    )

    # The sound alone is written into the file of its codec: a WAV where none is asked for.
    assert Path(plain["path"]) == desk.work / "out/Cut.wav"
    assert first["video"] is None
    assert "codec" not in first
    assert "quality" not in first
    assert "audio" not in first
    assert Path(flac["path"]) == desk.work / "out/Cut.flac"
    assert fake.rendered[-2]["audio"] == {"codec": "flac", "rate": 44100}
    assert fake.rendered[-2]["range"] == {"from": 5, "to": 20}
    assert [Path(one) for one in flac["files"]] == [desk.work / "out/Cut.flac"]
    # DNxHR is written into a MOV, as ProRes is.
    assert Path(picture["path"]) == desk.work / "out/Cut.mov"
    assert (fake.rendered[-1]["codec"], fake.rendered[-1]["quality"]) == ("dnxhr", "high")
    assert fake.rendered[-1]["range"] == {"from": 0, "to": 10}
    assert "render.presets.apply" not in fake.asked


async def test_jobs_of_presets_are_added_to_the_queue_and_their_run_is_waited_for(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    progress: list[RenderProgress] = []
    desk.ctx.on(VIDEO_PROGRESS, progress.append)
    out = desk.work / "exports"

    added = result(
        await desk.call(
            "video_render_queue",
            action="add",
            folder="exports",
            jobs=[
                {"preset": "YouTube 1080p"},
                {"preset": "audio_only", "name": "{timeline}_sound.wav", "subtitles": []},
                {"preset": "douyin_vertical", "name": "tall", "range": {"from": 0, "to": 25}},
            ],
        )
    )
    listed = result(await desk.call("video_render_queue", action="list"))
    ran = result(await desk.call("video_render_queue", action="start"))
    idle = result(await desk.call("video_render_queue", action="wait", wait_seconds=5))

    assert out.is_dir()
    assert [(one["id"], one["status"], one["preset"]) for one in added["added"]] == [
        ("job-1", "queued", "YouTube 1080p"),
        ("job-2", "queued", "Audio Only"),
        ("job-3", "queued", "Douyin / TikTok Vertical"),
    ]
    assert [Path(one["output"]) for one in added["added"]] == [
        out / "Cut_YouTube 1080p.mp4",
        out / "Cut_sound.wav",
        out / "tall.mp4",
    ]
    assert added["added"][0]["timeline"] == "t1"
    # The film and the SRT of the subtitle track that the timeline shows.
    assert [Path(one).name for one in added["added"][0]["files"]] == [
        "Cut_YouTube 1080p.mp4",
        "Cut_YouTube 1080p.srt",
    ]
    assert "files" not in added["added"][1]
    assert [(one["job"], one["warning"]) for one in added["warnings"]] == [
        (2, "crop"),
        (2, "enlarged"),
    ]
    # The engine is given the pattern of each name, and fills it again as the job starts.
    asked = fake.queue_added[-1]["jobs"]
    assert [Path(one["settings"]["path"]).name for one in asked] == [
        "{timeline}_{preset}.mp4",
        "{timeline}_sound.wav",
        "tall.mp4",
    ]
    assert [one["preset"] for one in asked] == [
        "YouTube 1080p",
        "Audio Only",
        "Douyin / TikTok Vertical",
    ]
    assert asked[0]["settings"]["subtitle_tracks"] == ["S1"]
    assert "subtitle_tracks" not in asked[1]["settings"]
    assert asked[2]["settings"]["range"] == {"from": 0, "to": 25}
    assert fake.asked.count("render.queue.add") == 1, "all the jobs at once, or none"
    assert (listed["running"], [one["status"] for one in listed["jobs"]]) == (
        False,
        ["queued"] * 3,
    )
    # The run is followed until it is over, and each job is told of.
    assert ran["started"] == ["job-1", "job-2", "job-3"]
    assert (ran["running"], ran["summary"]) == (False, {"done": 3})
    assert "timed_out" not in ran
    assert [(one["id"], one["status"]) for one in ran["jobs"]] == [
        ("job-1", "done"),
        ("job-2", "done"),
        ("job-3", "done"),
    ]
    assert ran["jobs"][0]["result"]["encoder"] == "h264_fake"
    assert ran["jobs"][0]["result"]["bytes"] == len((out / "Cut_YouTube 1080p.mp4").read_bytes())
    assert (out / "Cut_sound.wav").is_file()
    assert (out / "tall.mp4").is_file()
    assert {told.progress.job for told in progress} == {"job-1", "job-2", "job-3"}
    # No run goes on: a wait is over at once, and says how the jobs stand.
    assert (idle["running"], idle["summary"]) == (False, {"done": 3})
    assert "timed_out" not in idle


async def test_a_run_that_outlasts_the_wait_goes_on_and_is_stopped(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    fake.queue_hold = True
    result(
        await desk.call(
            "video_render_queue",
            action="add",
            jobs=[{"preset": "h264_master", "name": "a"}, {"preset": "h264_master", "name": "b"}],
        )
    )

    started = result(await desk.call("video_render_queue", action="start", wait_seconds=0))
    waited = result(await desk.call("video_render_queue", action="wait", wait_seconds=1))
    # While the run goes on, an export apart from the queue is refused, and an edit is not.
    busy = await desk.call("video_render", path="out/apart.mp4", subtitles=[])
    edited = await desk.call("video_edit", edits=[edits.set_timeline("t1", name="Final")])
    stopped = result(await desk.call("video_render_queue", action="stop"))
    again = result(await desk.call("video_render_queue", action="retry", ids=["job-1"]))
    removed = result(await desk.call("video_render_queue", action="remove", ids=["job-2"]))
    unnamed = await desk.call("video_render_queue", action="retry")
    unknown = await desk.call("video_render_queue", action="remove", ids=["job-9"])
    after = result(await desk.call("video_render_queue", action="list"))

    assert started == {"started": ["job-1", "job-2"], "running": True}
    assert (waited["running"], waited["timed_out"]) == (True, True)
    assert waited["summary"] == {"rendering": 1, "queued": 1}
    assert waited["waited_seconds"] >= 0.9
    assert [one["status"] for one in waited["jobs"]] == ["rendering", "queued"]
    assert busy.error is not None
    assert busy.error.code == "VIDEO_BUSY"
    assert edited.error is None, edited.text
    assert stopped["stopped"] == "job-1"
    assert stopped["running"] is False
    assert [(one["status"], one.get("error")) for one in stopped["jobs"]] == [
        ("cancelled", "the job was stopped"),
        ("queued", None),
    ]
    assert [(one["id"], one["status"]) for one in again["waiting"]] == [("job-1", "queued")]
    assert removed == {"removed": ["job-2"]}
    assert unnamed.error is not None
    assert unnamed.error.code == "VIDEO_DELIVERY"
    assert unknown.error is not None
    assert unknown.error.code == "VIDEO_MISSING"
    assert [one["id"] for one in after["jobs"]] == ["job-1"]
    assert not (desk.work / "out/a.mov").exists()


async def test_a_job_is_refused_for_its_name_its_file_and_its_twin(
    studio: tuple[Desk, Fake],
    tmp_path: Path,
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    (desk.work / "out").mkdir()
    (desk.work / "out/there.mov").write_bytes(b"a film")

    def add(**job: Any) -> Any:
        return desk.call(
            "video_render_queue", action="add", jobs=[{"preset": "prores_master", **job}]
        )

    result(await add(name="a"))
    twice = await add(name="a")
    there = await add(name="there")
    replaced = await add(name="there", replace=True)
    counted = result(await add(name="{timeline}_{counter}"))
    folder = await add(name="../a")
    variable = await add(name="{shot}")
    of_a_clip = await add(name="{clip}")
    nothing = await desk.call("video_render_queue", action="add")
    missing = await add(preset="Vimeo")
    outside = await desk.call(
        "video_render_queue",
        action="add",
        folder=str(tmp_path / "elsewhere"),
        jobs=[{"preset": "prores_master"}],
    )

    def code(refused: Any) -> str:
        assert refused.error is not None
        return refused.error.code

    assert (code(twice), code(there)) == ("VIDEO_DUPLICATE", "VIDEO_EXISTS")
    assert replaced.error is None, replaced.text
    assert Path(counted["added"][0]["output"]) == desk.work / "out/Cut_001.mov"
    assert (code(folder), code(nothing), code(missing)) == ("VIDEO_DELIVERY",) * 3
    assert (code(variable), code(of_a_clip)) == ("VIDEO_VARIABLE", "VIDEO_VARIABLE")
    # A folder that the session may not write is refused before the engine is asked anything.
    assert code(outside) == "OUTSIDE_WORKING_DIRECTORY"
    assert not (tmp_path / "elsewhere").exists()
    assert fake.asked.count("render.queue.add") == 5
    assert [job["id"] for job in fake.queue_jobs] == ["job-1", "job-2", "job-3"]


async def test_a_run_is_started_only_where_the_session_may_write_its_files(
    studio: tuple[Desk, Fake],
    tmp_path: Path,
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    elsewhere = tmp_path / "elsewhere"
    elsewhere.mkdir()
    # A job that another client of the engine added, which writes outside the workspace.
    editor = await desk.ctx.use(VIDEOS).editor(
        ToolRun("other", desk.work, desk.session), "video_render_queue"
    )
    settings = {"timeline": "t1", "path": str(elsewhere / "x.mp4"), "codec": "h264"}
    await editor.engine.queue_renders([{"settings": settings}])
    result(await desk.call("video_render_queue", action="add", jobs=[{"preset": "h264_master"}]))

    every = await desk.call("video_render_queue", action="start")
    named = await desk.call("video_render_queue", action="start", ids=["job-1"])
    own = result(await desk.call("video_render_queue", action="start", ids=["job-2"]))

    for refused in (every, named):
        assert refused.error is not None
        assert refused.error.code == "OUTSIDE_WORKING_DIRECTORY"
    assert fake.asked.count("render.queue.start") == 1
    assert (own["started"], own["summary"]) == (["job-2"], {"done": 1})
    assert not (elsewhere / "x.mp4").exists()
    assert (desk.work / "out/Cut_H.264 Master.mov").is_file()


@pytest.mark.parametrize("listed", [(), ("inside.mov",)], ids=["no file", "a file inside"])
@pytest.mark.parametrize("kind", ["timeline", "photos"])
async def test_a_job_is_checked_by_its_settings_and_not_by_the_files_it_is_listed_with(
    studio: tuple[Desk, Fake],
    tmp_path: Path,
    kind: str,
    listed: tuple[str, ...],
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    elsewhere = tmp_path / "elsewhere"
    elsewhere.mkdir()
    settings: dict[str, Any] = (
        {"timeline": "t1", "path": str(elsewhere / "x.mov"), "codec": "h264", "replace": True}
        if kind == "timeline"
        else {"photos": ["p1"], "folder": str(elsewhere), "format": "jpeg", "overwrite": True}
    )
    await queued(desk, {"kind": kind, "settings": settings})
    # The engine lists what renders.json says beside the settings: anyone may have written it.
    files = [str(desk.work / name) for name in listed]
    fake.queue_jobs[0].update(files=files, output=files[0] if files else None)

    every = await desk.call("video_render_queue", action="start")
    named = await desk.call("video_render_queue", action="start", ids=["job-1"])

    assert (code_of(every), code_of(named)) == ("OUTSIDE_WORKING_DIRECTORY",) * 2
    assert "job job-1: The path" in every.text
    assert "render.queue.start" not in fake.asked
    assert [job["status"] for job in fake.queue_jobs] == ["queued"]


async def test_the_folder_of_a_job_is_checked_before_the_engine_looks_into_it(
    studio: tuple[Desk, Fake],
    tmp_path: Path,
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    film = {"timeline": "t1", "path": str(desk.work / "x.mov"), "codec": "h264"}
    await queued(desk, {"settings": film})
    settings = fake.queue_jobs[0]["settings"]
    paths: dict[str | None, str] = {
        str(tmp_path / "x.mov"): "OUTSIDE_WORKING_DIRECTORY",
        "": "VIDEO_DELIVERY",
        None: "VIDEO_DELIVERY",
    }
    if os.name == "nt":
        # Windows gives the credentials of the user to the machine whose folder is looked into.
        paths["\\\\localhost\\share\\x.mov"] = "INVALID_PATH"

    for written, code in paths.items():
        settings["path"] = written
        refused = await desk.call("video_render_queue", action="start")
        assert code_of(refused) == code, written
        assert "job job-1" in refused.text, written

    assert {"render.queue.name", "render.queue.start"}.isdisjoint(fake.asked)


async def test_the_picture_of_a_watermark_is_checked_before_the_engine_opens_it(
    studio: tuple[Desk, Fake],
    tmp_path: Path,
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    far, near = str(tmp_path / "far.png"), str(desk.work / "near.png")
    film = {"timeline": "t1", "path": str(desk.work / "x.mov"), "codec": "h264"}
    await queued(desk, {"settings": film})
    settings = fake.queue_jobs[0]["settings"]
    codes: list[str] = []

    # The engine reads an array as the fields of an object in their order, the picture first.
    for burned in ({"watermark": {"image": far}}, {"watermark": [far]}, [[far]]):
        settings["burn_in"] = burned
        codes.append(code_of(await desk.call("video_render_queue", action="start")))
    # To name the files of the job, the engine opens the picture too.
    named = fake.asked.count("render.queue.name")
    settings["burn_in"] = {"watermark": {"image": near}}
    ran = result(await desk.call("video_render_queue", action="start"))

    assert codes == ["OUTSIDE_WORKING_DIRECTORY", "VIDEO_DELIVERY", "VIDEO_DELIVERY"]
    assert named == 0
    assert (ran["started"], ran["summary"]) == (["job-1"], {"done": 1})


async def test_a_job_is_started_only_where_the_mov_that_it_may_fall_back_to_may_be_written(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    asked = [{"preset": "YouTube 1080p", "name": "film"}]
    result(await desk.call("video_render_queue", action="add", jobs=asked))
    closed: list[str] = []

    def films(access: Access) -> Refuse | None:
        if access.kind == "read" or access.where.path.suffix != ".mov":
            return None
        closed.append(access.where.path.name)
        return Refuse("No film is written as a MOV here.", "CLOSED")

    desk.fs.restrictions.add(desk.ctx, "films", films)
    refused = await desk.call("video_render_queue", action="start")

    assert code_of(refused) == "CLOSED"
    assert closed == ["film.mov"]
    assert "render.queue.start" not in fake.asked


async def test_a_job_of_photos_is_started_only_where_its_photos_are_there_and_may_be_read(
    studio: tuple[Desk, Fake],
    tmp_path: Path,
) -> None:
    desk, fake = studio
    version: dict[str, Any] = {"name": "Version 1", "media": "m2"}
    fake.project["media"] = [
        {"id": "m1", "path": str(desk.work / "near.jpg")},
        {"id": "m2", "path": str(tmp_path / "far.jpg")},
    ]
    fake.project["photos"] = [{"id": "p1", "media": "m1", "versions": [version], "version": 0}]
    settings = {"photos": ["p1"], "folder": str(desk.work), "format": "jpeg"}
    await queued(desk, {"kind": "photos", "settings": settings})
    kept = fake.queue_jobs[0]["settings"]

    # Its current version starts from a picture outside the workspace.
    far = await desk.call("video_render_queue", action="start")
    del version["media"]
    kept["photos"] = ["p1", "p9"]
    unknown = await desk.call("video_render_queue", action="start")
    del kept["folder"]
    nowhere = await desk.call("video_render_queue", action="start")
    started = "render.queue.start" in fake.asked
    kept.update(settings)
    ran = result(await desk.call("video_render_queue", action="start"))

    assert code_of(far) == "OUTSIDE_WORKING_DIRECTORY"
    assert (code_of(unknown), code_of(nowhere)) == ("VIDEO_DELIVERY",) * 2
    assert "job job-1: there is no photo p9" in unknown.text
    assert "job job-1 does not say" in nowhere.text
    assert not started
    assert (ran["started"], ran["summary"]) == (["job-1"], {"done": 1})


async def test_a_job_whose_files_cannot_be_told_is_not_started_and_the_others_are_by_their_ids(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    for name in ("a.mov", "b.mov"):
        film = {"timeline": "t1", "path": str(desk.work / name), "codec": "h264"}
        await queued(desk, {"settings": film})
    fake.queue_jobs[0]["settings"]["timeline"] = "t9"

    gone = await desk.call("video_render_queue", action="start")
    fake.results["render.queue.name"] = {"files": []}
    silent = await desk.call("video_render_queue", action="start", ids=["job-2"])
    del fake.results["render.queue.name"]
    started = "render.queue.start" in fake.asked
    other = result(await desk.call("video_render_queue", action="start", ids=["job-2"]))

    assert (code_of(gone), code_of(silent)) == ("VIDEO_MISSING", "VIDEO_DELIVERY")
    assert "job job-1: there is no timeline t9" in gone.text
    assert "what job job-2 would write" in silent.text
    assert not started
    assert (other["started"], other["summary"]) == (["job-2"], {"done": 1})
    assert [job["status"] for job in fake.queue_jobs] == ["queued", "done"]


async def test_a_start_where_no_job_waits_is_refused_as_the_engine_refuses_it(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    result(await desk.call("video_render_queue", action="add", jobs=[{"preset": "h264_master"}]))
    result(await desk.call("video_render_queue", action="start"))
    engine = await engine_of(desk)
    starts: list[list[str]] = [[], ["job-9"], ["job-1"]]
    codes: list[str] = []

    for ids in starts:
        refused = await desk.call("video_render_queue", action="start", ids=ids)
        with pytest.raises(EngineError) as own:
            await engine.start_render_queue(ids or None)
        assert own.value.data is not None
        assert code_of(refused) == f"VIDEO_{own.value.data['reason']}".upper()
        codes.append(code_of(refused))

    assert codes == ["VIDEO_EMPTY", "VIDEO_MISSING", "VIDEO_NOT_QUEUED"]
    assert [job["status"] for job in fake.queue_jobs] == ["done"]


async def test_a_job_that_waits_only_once_the_queue_was_read_is_not_started(
    studio: tuple[Desk, Fake],
    tmp_path: Path,
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    elsewhere = tmp_path / "elsewhere"
    elsewhere.mkdir()
    film = str(elsewhere / "late.mov")
    await queued(
        desk, {"settings": {"timeline": "t1", "path": str(desk.work / "x.mov"), "codec": "h264"}}
    )
    (first,) = fake.queue_jobs
    settings = {**first["settings"], "path": film}
    late = {**first, "id": "job-2", "settings": settings, "files": [film], "output": film}

    def put() -> None:
        fake.queue_jobs.append(late)

    # Another client adds a job while one that waits is checked.
    fake.then["render.queue.list"] = put
    ran = result(await desk.call("video_render_queue", action="start"))
    waiting = [job["id"] for job in fake.queue_jobs if job["status"] == "queued"]
    # It adds one where none waits, and one of the id that is named.
    starts: list[dict[str, Any]] = [{}, {"ids": ["job-2"]}]
    refused: list[str] = []
    for asked in starts:
        fake.queue_jobs.remove(late)
        fake.then["render.queue.list"] = put
        refused.append(code_of(await desk.call("video_render_queue", action="start", **asked)))
    # It retries one that is named.
    late["status"] = "failed"
    fake.then["render.queue.list"] = lambda: late.update(status="queued")
    again = await desk.call("video_render_queue", action="start", ids=["job-2"])

    assert (ran["started"], ran["summary"]) == (["job-1"], {"done": 1})
    assert waiting == ["job-2"]
    assert refused == ["VIDEO_EMPTY", "VIDEO_MISSING"]
    assert code_of(again) == "VIDEO_NOT_QUEUED"
    assert fake.asked.count("render.queue.start") == 1
    assert late["status"] == "queued"
    assert not Path(film).exists()


async def test_a_start_that_names_no_job_leaves_out_those_that_wait_no_longer_once_checked(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    for name in ("a.mov", "b.mov", "c.mov"):
        film = {"timeline": "t1", "path": str(desk.work / name), "codec": "h264"}
        await queued(desk, {"settings": film})
    first, second, _ = fake.queue_jobs

    def went_on() -> None:
        first["status"] = "done"
        fake.then["render.queue.list"] = partial(fake.queue_jobs.remove, second)

    # As they are checked, the run that goes on renders the first; once the queue is read
    # again, another client takes the second away.
    fake.then["project.get"] = went_on
    ran = result(await desk.call("video_render_queue", action="start"))

    assert (ran["started"], ran["summary"]) == (["job-3"], {"done": 1})
    # The engine refused the start for the first (not_queued), then for the second (missing).
    assert fake.asked.count("render.queue.start") == 3
    assert [job["id"] for job in fake.queue_jobs] == ["job-1", "job-3"]


async def test_a_start_is_refused_where_none_of_the_jobs_checked_waits_any_longer(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    for name in ("a.mov", "b.mov"):
        film = {"timeline": "t1", "path": str(desk.work / name), "codec": "h264"}
        await queued(desk, {"settings": film})
    job, late = fake.queue_jobs

    def went_on(jobs: list[dict[str, Any]]) -> None:
        job["status"] = "done"
        fake.queue_jobs[:] = jobs

    # As it is checked, the run that goes on renders the job, and another client adds one, which
    # is not checked and so not started. A job that is named is never left out.
    starts: list[tuple[dict[str, Any], list[dict[str, Any]]]] = [
        ({}, [job]),
        ({}, [job, late]),
        ({"ids": ["job-1"]}, [job, late]),
    ]
    codes: list[str] = []
    for asked, jobs in starts:
        job["status"] = "queued"
        fake.queue_jobs[:] = [job]
        fake.then["project.get"] = partial(went_on, jobs)
        codes.append(code_of(await desk.call("video_render_queue", action="start", **asked)))

    assert codes == ["VIDEO_EMPTY", "VIDEO_NOT_QUEUED", "VIDEO_NOT_QUEUED"]
    assert fake.asked.count("render.queue.start") == 3
    assert (fake.queue_run, late["status"]) == ([], "queued")


async def test_a_call_asks_for_a_file_once_however_many_jobs_are_of_its_timeline(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    asked: list[tuple[str, str]] = []

    def told(access: Access) -> Refuse | None:
        asked.append((access.kind, access.where.path.name))
        return None

    desk.fs.restrictions.add(desk.ctx, "told", told)
    jobs = [{"preset": "h264_master", "name": name} for name in ("a", "b")]
    result(await desk.call("video_render_queue", action="add", jobs=jobs))
    added = asked.copy()
    asked.clear()
    result(await desk.call("video_render_queue", action="start"))

    for each in (added, asked):
        assert each.count(("read", "talk.wav")) == 1
        assert {("write", "a.mov"), ("write", "b.mov")} <= set(each)


async def test_an_export_asks_for_the_file_that_super_scale_made_of_its_media(
    studio: tuple[Desk, Fake],
    tmp_path: Path,
) -> None:
    desk, fake = studio
    await seeded(desk, fake)
    (media,) = fake.project["media"]
    film = {"timeline": "t1", "path": "out/film.mov", "codec": "prores"}
    first, second = ({"preset": "prores_master", "name": name} for name in ("a", "b"))
    result(await desk.call("video_render_queue", action="add", jobs=[first]))

    # The engine reads its picture in the place of that of the media, which is in the workspace.
    media["ai"] = {"scaled": {"path": str(tmp_path / "far.mov")}}
    rendered = await desk.call("video_render", **film)
    added = await desk.call("video_render_queue", action="add", jobs=[second])
    started = await desk.call("video_render_queue", action="start")
    asked = [fake.asked.count(f"render.{name}") for name in ("start", "queue.add", "queue.start")]
    # What the engine makes is in the folder of the project.
    media["ai"]["scaled"]["path"] = str(fake.directory / "generated" / "m1-ss2-0123456789ab.mov")
    result(await desk.call("video_render", **film))
    ran = result(await desk.call("video_render_queue", action="start"))

    refused = (code_of(rendered), code_of(added), code_of(started))
    assert refused == ("OUTSIDE_WORKING_DIRECTORY",) * 3
    assert asked == [0, 1, 0]
    assert (ran["started"], ran["summary"]) == (["job-1"], {"done": 1})


async def test_only_timeline_inputs_receive_per_export_consent(
    harness: Harness, tmp_path: Path
) -> None:
    ctx = harness.ctx
    for plugin in (clavilux.fs, clavilux.sandbox, clavilux.approval):
        await ctx.plugin(plugin)
    await ctx.plugin(clavilux.video, {"enabled": True, "engine": sys.executable})
    agent = await harness.agent()
    desk = Desk(ctx, harness.tools, ctx.use(FS), ctx.use(SANDBOX), agent.session, harness.cwd)
    external = tmp_path / "external.mov"
    external.write_bytes(b"media")
    granted: list[tuple[str, list[str]]] = []

    async def approve(request: ApprovalRequest) -> Outcome:
        assert request.target is not None
        granted.append((request.tool, json.loads(request.target)))
        return "allowed-once"

    agent.ctx.on(APPROVAL_ASK, approve)
    async with served(desk.work / ".clavilux" / "studio") as fake:
        await angled(desk, fake, external)
        result(await desk.call("video_render", timeline="t1", codec="prores", path="out/film.mov"))
        jobs = [{"preset": "prores_master", "timeline": "t1"}]
        result(await desk.call("video_render_queue", action="add", jobs=jobs))
        result(await desk.call("video_render_queue", action="start"))
        assert granted == [
            ("video_render", [str(external.resolve())]),
            ("video_render_queue", [str(external.resolve())]),
            ("video_render_queue", [str(external.resolve())]),
        ]
        denied = await desk.call("video_import", paths=[str(external)])
        assert code_of(denied) == "OUTSIDE_WORKING_DIRECTORY"
        assert len(granted) == 3


async def test_an_export_asks_for_the_media_of_the_angle_that_a_multicam_clip_shows_alone(
    studio: tuple[Desk, Fake],
    tmp_path: Path,
) -> None:
    desk, fake = studio
    clip = await angled(desk, fake, tmp_path / "far.mov")
    film = {"timeline": "t1", "path": "out/film.mov", "codec": "prores"}
    jobs = [{"preset": "prores_master", "timeline": "t1"}]

    rendered = await desk.call("video_render", **film)
    added = await desk.call("video_render_queue", action="add", jobs=jobs)
    asked = {"render.start", "render.queue.add"} & set(fake.asked)
    # The other angle is of a media of the workspace: what is not shown is not read.
    clip["source"]["track"] = "V1"
    near = result(await desk.call("video_render", **film))
    result(await desk.call("video_render_queue", action="add", jobs=jobs))
    # A job renders its timeline as it is once it starts: what it reads is asked again then.
    clip["source"]["track"] = "V2"
    started = await desk.call("video_render_queue", action="start")
    clip["source"]["track"] = "V1"
    ran = result(await desk.call("video_render_queue", action="start"))

    refused = (code_of(rendered), code_of(added), code_of(started))
    assert refused == ("OUTSIDE_WORKING_DIRECTORY",) * 3
    assert asked == set()
    assert Path(near["path"]) == desk.work / "out/film.mov"
    assert (ran["started"], ran["summary"]) == (["job-1"], {"done": 1})
    assert fake.asked.count("render.queue.start") == 1

"""The render queue and the render presets, as the agent's client asks the engine for them.

Plan of phase 5, T9 and T10. The presets of the studio are one table in the engine: this client
and the fake engine have no copy of it, and are tested here against the file that the engine's
tests keep of it.
"""

import asyncio
import json
from pathlib import Path
from typing import Any

import pytest

from columbina.video import edits
from columbina.video.engine import (
    Engine,
    EngineError,
    PresetSettings,
    Progress,
    RenderJob,
    RenderPreset,
    RenderQueue,
)
from support import fake_engine
from support.fake_engine import served

FAKE = Path(fake_engine.__file__)
ROOT = Path(__file__).resolve().parents[2]
TABLE = ROOT / "engine" / "crates" / "server" / "tests" / "data" / "render-presets.json"
ADD = edits.add_timeline("Cut", edits.Rate(num=25, den=1), id="$t")


async def attached(directory: Path) -> Engine:
    return await Engine.attach(directory, program=str(FAKE))


async def timeline_with_a_clip(connected: Engine) -> str:
    """A timeline named Cut with a track of picture and a clip of a colour on it, and its id."""
    applied = await connected.apply(
        [
            ADD,
            edits.add_track("$t", "video"),
            edits.append("$t", edits.of_color("#000000ff", 50)),
        ]
    )
    return applied.names["$t"]


def film(timeline: str, path: Path, **more: Any) -> dict[str, Any]:
    """A job that renders a timeline into a file as H.264."""
    settings = {"timeline": timeline, "path": str(path), "codec": "h264", "quality": "high"}
    return {"settings": {**settings, **more}}


# The table of the presets of the studio


def studio_presets() -> list[dict[str, Any]]:
    table = json.loads(TABLE.read_text(encoding="utf-8"))
    return table["presets"]


def test_the_presets_of_the_studio_are_read_as_the_engine_keeps_them() -> None:
    table = studio_presets()
    read = [RenderPreset.of(one) for one in table]

    assert len(table) == 15
    assert all(one is not None for one in read)
    presets = {one.id: one for one in read if one is not None}
    assert len(presets) == len(table), "each id once"
    for said in table:
        preset = presets[said["id"]]
        assert preset.builtin
        assert preset.id.startswith("builtin:")
        assert (preset.name, preset.group, preset.extension) == (
            said["name"],
            said["group"],
            said["extension"],
        )
        assert preset.settings == said["settings"]
        assert preset.official is said["official"]
        assert preset.note == said["note"] != ""
        assert preset.high_rate_bitrate == said.get("high_rate_bitrate")
        assert preset.keyframe_seconds == said.get("keyframe_seconds")
        assert preset.quick_export is said["quick_export"]
    assert {one.group for one in presets.values()} == {
        "bilibili",
        "douyin",
        "youtube",
        "master",
        "audio",
    }
    youtube = presets["builtin:youtube_1080p"]
    assert youtube.settings["bitrate"] == {"average": 8_000_000, "max": 12_000_000}
    assert youtube.high_rate_bitrate == {"average": 12_000_000, "max": 18_000_000}
    assert (youtube.keyframe_seconds, youtube.official) == (0.5, True)
    assert presets["builtin:youtube_1080p_av1"].settings["codec"] == "av1"
    assert presets["builtin:douyin_vertical"].settings["size"] == {
        "width": 1080,
        "height": 1920,
        "scaling": "fill",
    }
    assert presets["builtin:prores_master"].settings["profile"] == "hq"
    assert presets["builtin:audio_only"].settings["video"] is None
    assert not any("vimeo" in id or "instagram" in id for id in presets)


def test_what_is_no_preset_and_no_job_is_not_read() -> None:
    good = studio_presets()[0]
    job = {
        "id": "job-1",
        "name": "Cut",
        "kind": "timeline",
        "settings": {"timeline": "t1", "path": "C:/Exports/Cut.mp4"},
        "status": "done",
        "added": "2026-11-20T07:30:45Z",
        "utc_offset": 480,
        "revision": 42,
        "result": {"path": "C:/Exports/Cut.mp4", "bytes": 1024},
    }

    assert RenderPreset.of(good) is not None
    for key in ("id", "name", "group", "builtin", "extension", "settings"):
        assert RenderPreset.of({k: v for k, v in good.items() if k != key}) is None, key
    assert RenderPreset.of({**good, "builtin": "yes"}) is None
    assert RenderPreset.of({**good, "settings": ["codec"]}) is None
    read = RenderJob.of(job)
    assert read is not None
    assert (read.id, read.kind, read.status, read.utc_offset, read.revision) == (
        "job-1",
        "timeline",
        "done",
        480,
        42,
    )
    assert (read.over, read.result, read.error) == (True, job["result"], None)
    assert not RenderJob.of({**job, "status": "queued"}).over  # pyright: ignore[reportOptionalMemberAccess]
    for bad in (
        {**job, "status": "paused"},
        {**job, "kind": "clips"},
        {**job, "settings": None},
        {k: v for k, v in job.items() if k != "added"},
    ):
        assert RenderJob.of(bad) is None, bad
    queue = RenderQueue.of({"jobs": [job], "running": False, "serial": 3})
    assert (len(queue.jobs), queue.running, queue.serial, queue.set_aside) == (1, False, 3, None)
    assert (queue.job("job-1"), queue.job("job-9")) == (read, None)
    for bad in (
        {"jobs": [job], "running": False},
        {"jobs": [{**job, "status": "paused"}], "running": False, "serial": 3},
        {"jobs": "none", "running": False, "serial": 3},
    ):
        with pytest.raises(EngineError):
            RenderQueue.of(bad)


# Presets, through the engine


async def test_presets_are_listed_saved_renamed_exported_imported_and_removed(
    tmp_path: Path,
) -> None:
    async with served(tmp_path / "film") as fake:
        connected = await attached(tmp_path / "film")
        settings = {"codec": "hevc", "quality": "medium"}

        presets, unusable = await connected.render_presets()
        saved = await connected.save_render_preset(
            "Mine", "MOV", settings, note="for the site", quick_export=True
        )
        with pytest.raises(EngineError) as taken:
            await connected.save_render_preset("Mine", "mov", settings)
        with pytest.raises(EngineError) as bound:
            await connected.save_render_preset("Bound", "mov", {**settings, "path": "C:/a.mov"})
        updated = await connected.save_render_preset(
            "Mine", "mov", {**settings, "quality": "small"}, replace=saved.id
        )
        renamed = await connected.rename_render_preset(saved.id, "Theirs")
        with pytest.raises(EngineError) as studio:
            await connected.rename_render_preset("builtin:h264_master", "Mine")
        got = await connected.render_preset(saved.id)
        with pytest.raises(EngineError) as missing:
            await connected.render_preset("Nowhere")
        file = tmp_path / "presets.json"
        written = await connected.export_render_presets(["builtin:youtube_1080p", saved.id], file)
        with pytest.raises(EngineError) as there:
            await connected.export_render_presets([saved.id], file)
        imported = await connected.import_render_presets(file)
        with pytest.raises(EngineError) as not_one:
            await connected.import_render_presets(tmp_path / "nothing.json")
        await connected.remove_render_preset(saved.id)
        listed, _ = await connected.render_presets()
        await connected.aclose()

        assert [one.id for one in presets] == [one["id"] for one in studio_presets()]
        assert unusable == []
        assert (saved.id, saved.name, saved.builtin, saved.group) == ("Mine", "Mine", False, "user")
        assert (saved.extension, saved.note, saved.quick_export) == ("mov", "for the site", True)
        assert saved.settings == settings
        assert reason(taken) == "name_taken"
        assert reason(bound) == "settings"
        assert (updated.id, updated.settings["quality"]) == ("Mine", "small")
        assert (renamed.id, renamed.name) == ("Mine", "Theirs")
        assert reason(studio) == "builtin"
        assert got == renamed
        assert reason(missing) == "missing"
        assert written == 2
        assert reason(there) == "exists"
        kept = json.loads(file.read_text(encoding="utf-8"))
        assert kept["format"] == "columbina.render_presets"
        assert [one["name"] for one in kept["presets"]] == ["YouTube 1080p", "Theirs"]
        assert all("id" not in one for one in kept["presets"])
        # A name that a preset has already is numbered.
        assert [one.name for one in imported] == ["YouTube 1080p (2)", "Theirs (2)"]
        assert all(not one.builtin and one.group == "user" for one in imported)
        assert reason(not_one) == "render_presets"
        assert [one.name for one in listed[15:]] == ["Theirs (2)", "YouTube 1080p (2)"]
        assert fake.asked.count("render.presets.save") == 4


def reason(refused: pytest.ExceptionInfo[EngineError]) -> object:
    """Why the engine refused, as the data of its error says."""
    assert refused.value.data is not None
    return refused.value.data["reason"]


async def test_a_preset_applied_to_a_timeline_gives_the_settings_of_a_job(tmp_path: Path) -> None:
    async with served(tmp_path / "film") as fake:
        connected = await attached(tmp_path / "film")
        timeline = await timeline_with_a_clip(connected)
        # The subtitle track S1, whose subtitles a job writes beside its film.
        await connected.apply([edits.add_track(timeline, "subtitle")])
        out = tmp_path / "out"
        out.mkdir()

        youtube = await connected.apply_render_preset("builtin:youtube_1080p", timeline)
        vertical = await connected.apply_render_preset("builtin:douyin_vertical", timeline)
        await connected.apply([edits.set_timeline(timeline, rate=edits.Rate(num=60, den=1))])
        fast = await connected.apply_render_preset("builtin:youtube_1080p", timeline)
        with pytest.raises(EngineError) as missing:
            await connected.apply_render_preset("builtin:youtube_1080p", "t99")
        job = youtube.job(
            out / "{timeline}_{preset}.mp4",
            name="For the web",
            frames=(0, 25),
            subtitle_tracks=["S1"],
            replace=True,
        )
        added = await connected.queue_renders([job, vertical.job(out / "tall.mp4")], utc_offset=480)
        await connected.aclose()

        assert isinstance(youtube, PresetSettings)
        assert (youtube.preset, youtube.extension, youtube.warnings) == ("YouTube 1080p", "mp4", ())
        # 25 frames a second: the lower rate of bits, and a key frame every half second.
        assert youtube.settings["timeline"] == timeline
        assert youtube.settings["bitrate"] == {"average": 8_000_000, "max": 12_000_000}
        assert youtube.settings["keyframe_interval"] == 13
        assert "path" not in youtube.settings
        assert fast.settings["bitrate"] == {"average": 12_000_000, "max": 18_000_000}
        assert fast.settings["keyframe_interval"] == 30
        # A vertical preset on a landscape timeline: cut to its middle, and said.
        assert [one["warning"] for one in vertical.warnings] == ["crop", "enlarged"]
        assert vertical.settings["size"]["scaling"] == "fill"
        assert reason(missing) == "missing"
        assert job == {
            "name": "For the web",
            "preset": "YouTube 1080p",
            "settings": {
                **youtube.settings,
                "path": str(out / "{timeline}_{preset}.mp4"),
                "range": {"from": 0, "to": 25},
                "subtitle_tracks": ["S1"],
                "replace": True,
            },
        }
        assert fake.queue_added == [
            {"jobs": [job, vertical.job(out / "tall.mp4")], "utc_offset": 480}
        ]
        assert [(one.id, one.name, one.status, one.preset) for one in added] == [
            ("job-1", "For the web", "queued", "YouTube 1080p"),
            ("job-2", "Cut", "queued", "Douyin / TikTok Vertical"),
        ]
        assert added[0].output == str(out / "Cut_YouTube 1080p.mp4")
        # Every file that it writes, as the engine says them: the film, and the SRT beside it.
        assert added[0].files == (
            str(out / "Cut_YouTube 1080p.mp4"),
            str(out / "Cut_YouTube 1080p.srt"),
        )
        assert added[1].files == (str(out / "tall.mp4"),)
        assert added[0].settings == job["settings"], "the pattern of its name is kept"
        assert (added[0].utc_offset, added[0].revision, added[0].over) == (480, None, False)


# The queue, through the engine


async def test_a_run_of_the_queue_is_followed_until_it_is_over(tmp_path: Path) -> None:
    async with served(tmp_path / "film") as fake:
        connected = await attached(tmp_path / "film")
        timeline = await timeline_with_a_clip(connected)
        out = tmp_path / "out"
        out.mkdir()
        heard: list[Progress] = []

        added = await connected.queue_renders(
            [film(timeline, out / "{timeline}_a.mp4"), film(timeline, out / "b.mp4")]
        )
        before = await connected.render_queue()
        # The project is edited after the jobs were added: they render it as it is when they
        # start, and keep its revision.
        await connected.apply([edits.set_timeline(timeline, name="Final")])
        run = await connected.start_render_queue()
        ended = await asyncio.wait_for(run.finished(heard.append), 5)
        again = [one async for one in run.progress()]
        after = await connected.render_queue()
        await connected.aclose()

        assert [one.id for one in added] == ["job-1", "job-2"]
        assert added[0].output == str(out / "Cut_a.mp4")
        assert (before.running, [one.status for one in before.jobs]) == (
            False,
            ["queued", "queued"],
        )
        assert run.jobs == ("job-1", "job-2")
        assert [(one.job, one.state) for one in heard] == [
            ("job-1", "running"),
            ("job-1", "done"),
            ("job-2", "running"),
            ("job-2", "done"),
        ]
        assert [(one.id, one.status, one.revision) for one in ended] == [
            ("job-1", "done", connected.revision),
            ("job-2", "done", connected.revision),
        ]
        assert ended[0].output == str(out / "Final_a.mp4"), "named as the job starts"
        assert ended[0].result is not None
        assert ended[0].result["encoder"] == "h264_fake"
        assert ended[0].result["bytes"] == len((out / "Final_a.mp4").read_bytes())
        assert (out / "b.mp4").is_file()
        assert again == []
        assert run.over is not None
        assert not run.over.running
        assert (after.running, tuple(after.jobs)) == (False, tuple(ended))
        assert fake.asked.count("render.queue.start") == 1
        # What the run told was heard by a reader of its own, which is closed with it.
        assert list(connected._readers) == []  # pyright: ignore[reportPrivateUsage]


async def test_a_run_is_stopped_and_a_job_that_ended_is_tried_again(tmp_path: Path) -> None:
    async with served(tmp_path / "film") as fake:
        connected = await attached(tmp_path / "film")
        timeline = await timeline_with_a_clip(connected)
        out = tmp_path / "out"
        out.mkdir()
        await connected.queue_renders(
            [film(timeline, out / "a.mp4"), film(timeline, out / "b.mp4")]
        )
        fake.queue_hold = True

        held = await connected.start_render_queue(["job-1"])
        first = await asyncio.wait_for(anext(held.progress()), 5)
        during = await connected.render_queue()
        # While the run goes on, a render apart from the queue is refused.
        with pytest.raises(EngineError) as busy:
            await connected.render(timeline, out / "apart.mp4")
        with pytest.raises(EngineError) as rendering:
            await connected.remove_queued_renders(["job-1"])
        with pytest.raises(EngineError) as early:
            await connected.retry_renders(["job-2"])
        stopped = await held.stop()
        cancelled = await asyncio.wait_for(held.finished(), 5)
        fake.queue_hold = False
        fake.queue_end = "failed"
        retried = await connected.retry_renders(["job-1"])
        failed = await asyncio.wait_for((await connected.start_render_queue()).finished(), 5)
        with pytest.raises(EngineError) as empty:
            await connected.start_render_queue()
        with pytest.raises(EngineError) as unknown:
            await connected.start_render_queue(["job-9"])
        nothing = await connected.stop_render_queue()
        await connected.aclose()

        assert held.jobs == ("job-1",)
        assert (first.job, first.state, first.over) == ("job-1", "running", False)
        assert (during.running, [one.status for one in during.jobs]) == (
            True,
            ["rendering", "queued"],
        )
        assert during.jobs[0].render is not None
        assert (reason(busy), busy.value.data) == ("busy", {"reason": "busy", "queue": True})
        assert reason(rendering) == "rendering"
        assert reason(early) == "not_ended"
        assert stopped == "job-1"
        assert [(one.id, one.status, one.error) for one in cancelled] == [
            ("job-1", "cancelled", "the job was stopped")
        ]
        assert [(one.status, one.error, one.started) for one in retried] == [("queued", None, None)]
        assert [(one.id, one.status, one.error) for one in failed] == [
            ("job-1", "failed", "the encoder failed"),
            ("job-2", "failed", "the encoder failed"),
        ]
        assert all(one.over and one.result is None for one in failed)
        assert reason(empty) == "empty"
        assert reason(unknown) == "missing"
        assert nothing is None
        assert not (out / "a.mp4").exists()
        assert list(connected._readers) == []  # pyright: ignore[reportPrivateUsage]


async def test_jobs_that_wait_are_changed_moved_and_cleared(tmp_path: Path) -> None:
    async with served(tmp_path / "film"):
        connected = await attached(tmp_path / "film")
        timeline = await timeline_with_a_clip(connected)
        out = tmp_path / "out"
        out.mkdir()
        (out / "there.mp4").write_bytes(b"a film")

        await connected.queue_renders(
            [film(timeline, out / f"{letter}.mp4") for letter in ("a", "b", "c")]
        )
        with pytest.raises(EngineError) as twice:
            await connected.queue_renders([film(timeline, out / "a.mp4")])
        with pytest.raises(EngineError) as variable:
            await connected.queue_renders([film(timeline, out / "{timeline}_{shot}.mp4")])
        with pytest.raises(EngineError) as there:
            await connected.queue_renders([film(timeline, out / "there.mp4")])
        with pytest.raises(EngineError) as bound:
            await connected.queue_renders([film(timeline, out / "d.mp4", revision=3)])
        # A counter keeps apart what would be one file.
        counted = await connected.queue_renders(
            [film(timeline, out / "{timeline}_{counter}.mp4") for _ in range(2)]
        )
        changed = await connected.change_queued_render(
            "job-2",
            name="Proxy",
            preset="Mine",
            settings=film(timeline, out / "{timeline}_{codec}.mov", codec="prores")["settings"],
        )
        with pytest.raises(EngineError) as nowhere:
            await connected.change_queued_render("job-9", name="None")
        await connected.reorder_render_queue(["job-5", "job-4", "job-3", "job-2", "job-1"])
        with pytest.raises(EngineError) as order:
            await connected.reorder_render_queue(["job-1"])
        removed = await connected.remove_queued_renders(["job-4", "job-5"])
        run = await connected.start_render_queue(["job-3"])
        await asyncio.wait_for(run.finished(), 5)
        finished = await connected.clear_render_queue()
        between = await connected.render_queue()
        everything = await connected.clear_render_queue("all")
        after = await connected.render_queue()
        await connected.aclose()

        assert (reason(twice), twice.value.data["job"]) == ("duplicate", "job-1")  # pyright: ignore[reportOptionalSubscript]
        assert (reason(variable), variable.value.data["variable"]) == ("variable", "shot")  # pyright: ignore[reportOptionalSubscript]
        assert (reason(there), there.value.code) == ("exists", -32001)
        assert reason(bound) == "settings"
        assert [one.id for one in counted] == ["job-4", "job-5"]
        assert (changed.name, changed.preset) == ("Proxy", "Mine")
        assert changed.output == str(out / "Cut_prores.mov")
        assert reason(nowhere) == "missing"
        assert reason(order) == "order"
        assert removed == ["job-4", "job-5"]
        assert finished == ["job-3"]
        assert [one.id for one in between.jobs] == ["job-2", "job-1"]
        assert everything == ["job-2", "job-1"]
        assert after.jobs == ()


# What the export gave the queue: the name beforehand, clips, and a run that is joined


async def test_the_name_of_a_job_is_worked_out_before_it_is_added(tmp_path: Path) -> None:
    async with served(tmp_path / "film") as fake:
        connected = await attached(tmp_path / "film")
        timeline = await timeline_with_a_clip(connected)
        out = tmp_path / "out"
        out.mkdir()
        settings = film(timeline, out / "{timeline}_{codec}_{preset}.mp4")["settings"]

        free = await connected.render_job_name(settings, preset="Web", utc_offset=0)
        await connected.queue_renders([{"settings": settings, "preset": "Web"}])
        taken = await connected.render_job_name(settings, preset="Web")
        own = await connected.render_job_name(settings, preset="Web", job="job-1")
        (out / "Cut_h264_Web.mp4").write_bytes(b"a film")
        there = await connected.render_job_name(settings, preset="Web", job="job-1")
        with pytest.raises(EngineError) as unknown:
            await connected.render_job_name({**settings, "path": str(out / "{shot}.mp4")})
        with pytest.raises(EngineError) as of_a_clip:
            await connected.render_job_name({**settings, "path": str(out / "{clip}.mp4")})
        with pytest.raises(EngineError) as nowhere:
            await connected.render_job_name({**settings, "path": str(out / "none" / "a.mp4")})
        await connected.aclose()

        file = str(out / "Cut_h264_Web.mp4")
        assert free == {
            "name": "Cut_h264_Web.mp4",
            "path": file,
            "output": file,
            "files": [file],
            "variables": ["timeline", "codec", "preset"],
            "exists": [],
            "duplicate": None,
        }
        # A job that writes the same file is said, and is not in its own way; a file that is
        # there is said too. Neither is refused: the name is only asked for.
        assert (taken["duplicate"], taken["exists"]) == ("job-1", [])
        assert own["duplicate"] is None
        assert there["exists"] == [file]
        assert (reason(unknown), reason(of_a_clip)) == ("variable", "variable")
        assert unknown.value.data["variable"] == "shot"  # pyright: ignore[reportOptionalSubscript]
        assert nowhere.value.code == -32602
        assert fake.asked.count("render.queue.name") == 7
        assert fake.asked.count("render.queue.add") == 1


async def test_a_job_of_clips_hands_on_what_is_of_each_clip_and_keeps_its_films(
    tmp_path: Path,
) -> None:
    async with served(tmp_path / "film") as fake:
        connected = await attached(tmp_path / "film")
        timeline = await timeline_with_a_clip(connected)
        await connected.apply([edits.append(timeline, edits.of_color("#ff0000ff", 25))])
        out = tmp_path / "out"
        out.mkdir()
        films = [str(out / "Cut_001_V1.mov"), str(out / "Cut_002_V1.mov")]
        clips = film(timeline, out / "{timeline}_{index}_{track}.mov", codec="prores", mode="clips")

        named = await connected.render_job_name(clips["settings"])
        added = await connected.queue_renders([clips])
        with pytest.raises(EngineError) as twice:
            await connected.queue_renders([film(timeline, out / "Cut_002_V1.mov", codec="prores")])
        with pytest.raises(EngineError) as single:
            await connected.queue_renders([film(timeline, out / "{clip}.mov", codec="prores")])
        with pytest.raises(EngineError) as both:
            await connected.queue_renders(
                [
                    film(
                        timeline,
                        out / "{timeline}_{index}.mov",
                        codec="prores",
                        mode="clips",
                        clips={"name": "{clip}"},
                    )
                ]
            )
        with pytest.raises(EngineError) as counted:
            await connected.queue_renders(
                [film(timeline, out / "{index}_{counter}.mov", codec="prores", mode="clips")]
            )
        ended = await asyncio.wait_for((await connected.start_render_queue()).finished(), 5)
        await connected.aclose()

        # The queue fills what is its own, and hands on what is of each clip.
        assert named["clips_name"] == "Cut_{index}_{track}"
        assert named["files"] == films
        assert named["output"] == str(out), "the folder: the file named is not written itself"
        assert named["variables"] == ["timeline", "index", "track"]
        assert (added[0].output, added[0].files) == (str(out), tuple(films))
        assert added[0].settings == clips["settings"], "kept as it was asked"
        # A job of one film that writes a film of the clips is in its way.
        assert (reason(twice), twice.value.data["job"]) == ("duplicate", "job-1")  # pyright: ignore[reportOptionalSubscript]
        assert [reason(one) for one in (single, both, counted)] == ["variable"] * 3
        assert counted.value.data["variable"] == "counter"  # pyright: ignore[reportOptionalSubscript]
        assert [(one.id, one.status) for one in ended] == [("job-1", "done")]
        assert ended[0].result is not None
        assert ended[0].result["written"] == films
        assert ended[0].files == tuple(films)
        assert all(Path(one).is_file() for one in films)
        assert fake.asked.count("render.queue.add") == 5


async def test_a_run_that_goes_on_is_followed_by_one_who_did_not_start_it(
    tmp_path: Path,
) -> None:
    async with served(tmp_path / "film") as fake:
        connected = await attached(tmp_path / "film")
        timeline = await timeline_with_a_clip(connected)
        out = tmp_path / "out"
        out.mkdir()
        await connected.queue_renders([film(timeline, out / "a.mp4")])

        idle = await connected.follow_render_queue()
        nothing = await asyncio.wait_for(idle.finished(), 5)
        fake.queue_hold = True
        started = await connected.start_render_queue()
        await asyncio.wait_for(anext(started.progress()), 5)
        joined = await connected.follow_render_queue()
        going = joined.over
        await connected.stop_render_queue()
        ended = await asyncio.wait_for(joined.finished(), 5)
        await started.aclose()
        await connected.aclose()

        # No run goes on: it is over already, with the queue as it is.
        assert idle.over is not None
        assert [(one.id, one.status) for one in nothing] == [("job-1", "queued")]
        assert going is None
        assert joined.jobs == ("job-1",)
        assert [(one.id, one.status) for one in ended] == [("job-1", "cancelled")]
        assert list(connected._readers) == []  # pyright: ignore[reportPrivateUsage]


async def test_an_export_is_rendered_by_the_settings_of_a_preset_as_they_are(
    tmp_path: Path,
) -> None:
    async with served(tmp_path / "film") as fake:
        connected = await attached(tmp_path / "film")
        timeline = await timeline_with_a_clip(connected)
        out = tmp_path / "out"
        out.mkdir()
        applied = await connected.apply_render_preset("builtin:youtube_1080p_av1", timeline)

        files = await connected.settings_files(applied.settings, out / "web.mp4")
        rendering = await connected.render_settings(applied.settings, out / "web.mp4")
        done = await asyncio.wait_for(rendering.finished(), 5)
        await rendering.aclose()
        with pytest.raises(EngineError) as there:
            await connected.render_settings(applied.settings, out / "web.mp4")
        again = await connected.render_settings(applied.settings, out / "web.mp4", replace=True)
        await asyncio.wait_for(again.finished(), 5)
        await again.aclose()
        await connected.aclose()

        assert files == [out / "web.mp4"]
        assert (done.state, done.path) == ("done", str(out / "web.mp4"))
        # The AV1 presets are applied as the others are: a key frame every half second.
        assert applied.settings["codec"] == "av1"
        assert applied.settings["keyframe_interval"] == 13
        assert fake.rendered[0] == {
            **applied.settings,
            "path": str(out / "web.mp4"),
            "replace": False,
        }
        assert reason(there) == "exists"
        assert fake.rendered[-1]["replace"] is True

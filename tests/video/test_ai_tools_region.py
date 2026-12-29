"""The agent's tools of the region, sound, caption and pan features of video AI, against the fake.

The fake engine keeps video AI simply (``tests/support/fake_engine.py``): a video job ends done
with a result of its kind's shape (a series of 25 frames from the frame that it starts at, or the
frames that it names), what a job commits is one step, and the operations of video AI and of
grades are put in as they are given. Each test says what the project holds and what the tools
ask of the engine: the patches of a node's params, the jobs and their fields, the places given in
output pixels made shares of the clip's upright picture, and the frames of the timeline made
source frames. The track of a window, which the fake does not follow, is answered here.

Bounds that are guesses until the tests run, all here:

| bound | what |
|---|---|
| ``REGION_TOOLS_MOST`` | the characters of the twelve tools on every request |
| ``TOOL_MOST`` | the characters of the largest of them |
"""

import copy
import json
from collections.abc import AsyncIterator
from itertools import pairwise
from pathlib import Path
from typing import Any

import pytest

from clavilux.fs import Access
from clavilux.kernel import Context
from clavilux.video import VIDEOS, Config, RenderProgress, Videos, ai_tools_region, edits, grading
from support.desk import Desk
from support.fake_engine import Fake, served
from support.studio import clip_of, timeline_of, track_of
from support.studio_tools import desk_of, result

pytestmark = pytest.mark.usefixtures("studio_here")

REGION_TOOLS_MOST = 30000
"""The most characters that the twelve tools cost on every request (a guess)."""
TOOL_MOST = 5000
"""The most characters that the largest of them costs (a guess)."""

REGION_TOOLS = (
    "video_magic_mask", "video_depth", "video_relight", "video_remove_object",
    "video_face_refine", "video_sound_ai", "video_dialogue_match", "video_auto_mix",
    "video_music_edit", "video_captions", "video_intellitrack", "video_audio_pan",
)  # fmt: skip

CLIP = {"level": "clip", "timeline": "t1", "clip": "c1"}
"""The grade of ``c1``, as the engine names it."""
PHONE = {"level": "clip", "timeline": "t1", "clip": "c4"}
"""The grade of ``c4``, as the engine names it."""

WINDOW: dict[str, Any] = {
    "id": "w1",
    "label": "",
    "enabled": True,
    "invert": False,
    "combine": "add",
    "opacity": 100,
    "transform": {"size": 50, "aspect": 50, "pan": 50, "tilt": 50, "rotate": 0},
    "shape": {"kind": "circular", "softness": 1},
}
"""A circular window, never tracked."""

DEPTH_MAP: dict[str, Any] = {
    "kind": "depth_map",
    "quality": "better",
    "preview": True,
    "invert": False,
    "far": 0.0,
    "near": 1.0,
    "gamma": 1.0,
    "isolate": None,
    "post_filter": 0.0,
    "contract": 0.0,
    "blur": 0.0,
    "blanking": "automatic",
    "crop": [0.0, 0.0, 0.0, 0.0],
}
"""A Depth Map as the engine makes a new one."""

OBJECT_REMOVAL: dict[str, Any] = {
    "kind": "object_removal",
    "assume_no_motion": False,
    "scene": "background",
    "grow": 4.0,
    "search": 10,
    "blend": "linear",
    "clean_plate": "internal",
    "plate_frame": None,
    "show_mask": False,
    "generation": 0,
}
"""An Object Removal as the engine makes a new one."""


def media_of(
    id: str, digest: str, *, size: tuple[int, int] | None = (1920, 1080)
) -> dict[str, Any]:
    """Media of ten seconds: of a picture of ``size`` at 25 frames a second and its sound, or of
    sound alone where it has no size."""
    facts: dict[str, Any] = {
        "duration": {"ticks": 250, "scale": 25},
        "audio": {"rate": 48000, "channels": 2},
    }
    if size is not None:
        facts["video"] = {
            "width": size[0],
            "height": size[1],
            "rate": {"num": 25, "den": 1},
            "codec": "h264",
            "bits": 8,
            "rotation": 0,
        }
    return {
        "id": id,
        "name": id,
        "path": f"/footage/{id}.mov",
        "bin": None,
        "mark_in": None,
        "mark_out": None,
        "identity": {"size": 1000, "modified_us": 0, "digest": digest},
        "facts": facts,
    }


def corrector(id: str, **params: Any) -> dict[str, Any]:
    """A corrector of a grade: the settings of a new one, and those given."""
    return {
        "id": id,
        "kind": "corrector",
        "label": "",
        "enabled": True,
        "params": {**grading.new_corrector(), **params},
    }


def grade_of(*nodes: dict[str, Any]) -> dict[str, Any]:
    """A grade of correctors one after another, from the source to the output."""
    ends = ["source", *(str(node["id"]) for node in nodes), "output"]
    links = [{"from": one, "to": two, "kind": "rgb", "input": 0} for one, two in pairwise(ends)]
    return {"nodes": list(nodes), "links": links}


def filmed(fake: Fake) -> None:
    """The interview ``m1`` (1920 x 1080), music ``m2`` (sound alone) and ``m3`` (filmed upright
    on a phone, 1080 x 1920), each of ten seconds; and timeline ``t1`` (1920 x 1080, 25 frames a
    second): on V1 ``c1`` of the interview from its first frame for 250 frames, whose grade has the
    corrector ``n1`` with the window ``w1`` after its source, and ``c4`` of the phone's media after
    it for 100 frames, from its first frame; ``c2`` of the interview on A1 and ``c3`` of the music
    on A2, each for 250 frames; and the subtitle track ``S1`` of one subtitle without words."""
    interview = clip_of("c1", 0, 250)
    interview["grade"] = grade_of(corrector("n1", windows=[copy.deepcopy(WINDOW)]))
    subtitles = edits.track("subtitle", id="S1")
    subtitles["cues"] = [{"id": "q1", "start": 0, "length": 50, "text": "Hello world"}]
    fake.project.update(
        next_id=10,
        media=[
            media_of("m1", "a" * 64),
            media_of("m2", "b" * 64, size=None),
            media_of("m3", "c" * 64, size=(1080, 1920)),
        ],
        timelines=[
            timeline_of(
                track_of("V1", [interview, clip_of("c4", 250, 100, media="m3")], kind="video"),
                track_of("A1", [clip_of("c2", 0, 250)]),
                track_of("A2", [clip_of("c3", 0, 250, media="m2")]),
                subtitles,
            )
        ],
    )


@pytest.fixture
async def studio(ctx: Context, tmp_path: Path) -> AsyncIterator[tuple[Desk, Fake]]:
    desk = await desk_of(ctx, tmp_path)
    async with served(desk.work / ".clavilux" / "studio") as fake:
        filmed(fake)
        yield desk, fake


def jobs_of(fake: Fake) -> list[dict[str, Any]]:
    """The video jobs that were asked, each its kind and its fields, in order."""
    return [params["job"] for method, params in fake.video_calls if method == "video.job"]


def asked_of(fake: Fake, method: str) -> list[dict[str, Any]]:
    """What a method of video AI was asked, in order."""
    return [params for told, params in fake.video_calls if told == method]


def track_in(fake: Fake, id: str) -> dict[str, Any]:
    """A track of the timeline of the fake's project."""
    tracks: list[dict[str, Any]] = fake.project["timelines"][0]["tracks"]
    return next(one for one in tracks if one["id"] == id)


def clicked(**more: Any) -> dict[str, Any]:
    """The arguments of a click of a new object in the middle of the frame, at frame 10."""
    return {"clip": "c1", "frame": 10, "objects": [{"clicks": [{"x": 960, "y": 540}]}], **more}


async def refused_all(
    desk: Desk, tool: str, cases: list[tuple[dict[str, Any], str]], **given: Any
) -> None:
    """Call ``tool`` with each case's arguments (beside ``given``), and see each refused, saying
    what it says."""
    for asked, said in cases:
        refused = await desk.call(tool, **given, **asked)
        assert refused.error is not None, asked
        assert said in refused.text, (asked, refused.text)


# The tools offered


def test_the_tools_of_regions_sound_and_captions_are_offered_and_cost_few_characters() -> None:
    tools = {tool.name: tool for tool in ai_tools_region.tools_of(Videos(Config(), None))}
    assert tuple(tools) == REGION_TOOLS
    assert all(tool.effect == "write" for tool in tools.values())
    # None is counted among the tools of grades, colour, media or Shot Match.
    prefixes = ("video_grade", "video_color", "video_media", "video_shot")
    assert not any(name.startswith(prefixes) for name in tools)
    assert "only when the user asks" in tools["video_face_refine"].schema.description
    assert "output px" in tools["video_magic_mask"].schema.description
    sizes = {
        name: len(
            json.dumps(
                {
                    "name": tool.schema.name,
                    "description": tool.schema.description,
                    "parameters": tool.schema.parameters,
                }
            )
        )
        for name, tool in tools.items()
    }
    assert sum(sizes.values()) < REGION_TOOLS_MOST
    assert max(sizes.values()) < TOOL_MOST


async def test_the_tools_of_regions_are_given_beside_the_video_tools(
    studio: tuple[Desk, Fake],
) -> None:
    desk, _ = studio
    assert set(REGION_TOOLS) <= set(desk.tools.registry)
    assert {"video_grade_set", "video_look"} <= set(desk.tools.registry)


async def test_the_sandbox_lets_the_tools_of_regions_reach_the_studio_project(
    ctx: Context, tmp_path: Path
) -> None:
    desk = await desk_of(ctx, tmp_path)
    (desk.work / ".clavilux" / "studio").mkdir(parents=True)
    desk.sandbox.set_mode(desk.session, "workspace-write")
    studio = desk.fs.locate(desk.session, desk.work, ".clavilux/studio")
    settings = desk.fs.locate(desk.session, desk.work, ".clavilux/permissions.yml")

    def access(tool: str, where: Any) -> Access:
        return Access(session=desk.session, cwd=desk.work, where=where, kind="write", tool=tool)

    for tool in REGION_TOOLS:
        assert desk.sandbox.restricts(access(tool, studio)) is None, tool
        refused = desk.sandbox.restricts(access(tool, settings))
        assert refused is not None, tool
        assert refused.code == "PROTECTED"


# video_magic_mask


async def test_clicks_in_output_pixels_make_a_mask_of_shares_at_source_frames_on_a_new_node(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    steps = len(fake.steps)
    clicks = [{"x": 960, "y": 540}, {"x": 480, "y": 270, "add": False}]
    told = result(
        await desk.call("video_magic_mask", clip="c1", frame=10, objects=[{"clicks": clicks}])
    )
    mask = {
        "objects": [
            {
                "id": "o1",
                "clicks": [
                    {"frame": 10, "x": 0.5, "y": 0.5, "add": True},
                    {"frame": 10, "x": 0.25, "y": 0.25, "add": False},
                ],
            }
        ]
    }
    # No node holds a mask: a corrector is added at the end of the grade, in the same step.
    assert fake.transactions[-1] == [
        {"edit": "append_node", "grade": CLIP},
        {"op": "set_node", "grade": CLIP, "id": "n10", "params": {"magic_mask": mask}},
    ]
    assert len(fake.steps) == steps + 1
    assert (told["node"], told["revision"]) == ("n10", fake.revision)
    assert told["magic_mask"] == {
        "objects": [{"id": "o1", "clicks": 2, "frames": [10]}],
        "quality": "faster",
    }
    assert "video_grade_set node n10" in told["note"]
    assert jobs_of(fake) == []


async def test_clicks_go_to_the_object_of_their_id_and_the_mask_is_tracked_from_its_frame(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    result(await desk.call("video_magic_mask", **clicked()))
    objects = [
        {"id": "o1", "clicks": [{"x": 960, "y": 270}]},
        {"id": "car", "clicks": [{"x": 192, "y": 108}]},
    ]
    told = result(
        await desk.call(
            "video_magic_mask",
            clip="c1",
            frame=20,
            objects=objects,
            quality="better",
            refine=0.5,
            track="forward",
        )
    )
    # The node that holds the mask: one operation, the mask whole with the clicks added.
    (op,) = fake.transactions[-1]
    assert (op["op"], op["id"]) == ("set_node", "n10")
    sent = op["params"]["magic_mask"]
    assert [one["id"] for one in sent["objects"]] == ["o1", "car"]
    assert sent["objects"][0]["clicks"] == [
        {"frame": 10, "x": 0.5, "y": 0.5, "add": True},
        {"frame": 20, "x": 0.5, "y": 0.25, "add": True},
    ]
    assert sent["objects"][1]["clicks"] == [{"frame": 20, "x": 0.1, "y": 0.1, "add": True}]
    assert (sent["quality"], sent["refine"]) == ("better", 0.5)
    assert jobs_of(fake) == [
        {
            "kind": "magic_mask",
            "target": {"grade": CLIP, "node": "n10"},
            "direction": "forward",
            "frame": 20,
        }
    ]
    assert told["tracked"]["frames"] == [{"source": [20, 44], "timeline": [20, 44]}]
    assert told["magic_mask"]["objects"][0]["frames"] == [10, 20]
    assert told["magic_mask"]["refine"] == 0.5


async def test_a_click_on_a_picture_of_another_shape_is_a_share_of_it_fitted_to_the_frame(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    # 1080 x 1920 fitted to the frame of 1920 x 1080 is 607.5 wide, from 656.25 to 1263.75; at
    # frame 260 of the timeline c4 shows the source frame 10.
    click = {"x": 808.125, "y": 270}
    result(await desk.call("video_magic_mask", clip="c4", frame=260, objects=[{"clicks": [click]}]))
    (added, op) = fake.transactions[-1]
    assert added == {"edit": "append_node", "grade": PHONE}
    assert op["params"]["magic_mask"]["objects"][0]["clicks"] == [
        {"frame": 10, "x": 0.25, "y": 0.25, "add": True}
    ]
    sent = len(fake.transactions)
    refused = await desk.call(
        "video_magic_mask", clip="c4", frame=260, objects=[{"clicks": [{"x": 100, "y": 270}]}]
    )
    assert refused.error is not None
    assert refused.error.code == "VIDEO_REGION"
    assert "outside the picture of clip c4" in refused.text
    assert "656.25" in refused.text
    assert len(fake.transactions) == sent


async def test_a_mask_that_the_engine_would_refuse_is_refused_before_anything_is_sent(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    result(await desk.call("video_magic_mask", **clicked()))
    sent = len(fake.transactions)
    cases: list[tuple[dict[str, Any], str]] = [
        ({"objects": [{"clicks": [{"x": 960, "y": 540}]}]}, "a click is at a frame"),
        ({"refine": 0.5}, "refine (Smart Refine) is of quality better"),
        ({"clear": True, "quality": "better"}, "give it alone"),
        ({"remove": ["o9"]}, "the mask has no object o9; its objects: o1"),
        ({"remove": ["o1"]}, "holds one object at least"),
        ({"finesse": {"blur": 300}}, "finesse blur is from 0 to 100"),
        ({"finesse": {"glow": 1}}, "not 'glow'"),
        ({"finesse": {"iterations": 2.5}}, "iterations is whole"),
        ({"track": "forward"}, "track starts at frame"),
        ({"frame": 400, "track": "forward"}, "frame 400 is not of clip c1"),
        ({"node": "n1", "track": "forward", "frame": 10}, "holds no Magic Mask"),
        ({}, "give objects"),
    ]
    await refused_all(desk, "video_magic_mask", cases, clip="c1")
    assert len(fake.transactions) == sent
    assert jobs_of(fake) == []


async def test_person_parts_are_found_over_the_frames_tracked_and_clear_takes_the_mask_away(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(
        await desk.call(
            "video_magic_mask", **clicked(parts=["face", "hair", "face"], track="frame")
        )
    )
    (_, op) = fake.transactions[-1]
    assert op["params"]["magic_mask"]["parts"] == ["face", "hair"]
    assert [job["kind"] for job in jobs_of(fake)] == ["magic_mask", "parts"]
    assert jobs_of(fake)[-1] == {
        "kind": "parts",
        "target": {"grade": CLIP, "node": "n10"},
        "frames": [10, 34],
    }
    assert told["parts"]["frames"] == [{"source": [10, 34], "timeline": [10, 34]}]
    told = result(await desk.call("video_magic_mask", clip="c1", clear=True))
    assert fake.transactions[-1] == [
        {"op": "set_node", "grade": CLIP, "id": "n10", "params": {"magic_mask": None}}
    ]
    assert told["magic_mask"] is None
    refused = await desk.call("video_magic_mask", clip="c1", clear=True)
    assert refused.error is not None
    assert "holds a Magic Mask" in refused.text


async def test_a_job_whose_model_is_not_installed_fails_naming_the_model(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    fake.video_job_failure = {
        "reason": "model",
        "message": "EdgeTAM is not installed",
        "result": {"model": "edgetam_video"},
    }
    refused = await desk.call("video_magic_mask", **clicked(track="forward"))
    assert refused.error is not None
    assert refused.error.code == "VIDEO_MODEL"
    assert "edgetam_video" in refused.text
    assert "AI models" in refused.text
    fake.video_job_failure = {"reason": "stale", "message": "the clip changed"}
    refused = await desk.call("video_depth", clip="c1")
    assert refused.error is not None
    assert refused.error.code == "VIDEO_STALE"
    assert "retry only tracking or analysis" in refused.text


async def test_the_progress_of_a_job_is_told_as_the_progress_of_a_render_of_the_call(
    studio: tuple[Desk, Fake],
) -> None:
    desk, _ = studio
    seen: list[RenderProgress] = []
    desk.ctx.use(VIDEOS).progress = seen.append
    result(await desk.call("video_depth", clip="c1"))
    assert [(one.progress.frame, one.progress.frames) for one in seen] == [(0, 100), (50, 100)]
    assert {one.call_id for one in seen} == {"call-1"}


# video_depth, video_relight, video_remove_object


async def test_a_depth_map_is_put_on_a_new_node_with_what_is_given_and_its_depth_made(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(
        await desk.call(
            "video_depth", clip="c1", far=0.2, isolate={"target": 0.3}, range={"from": 5, "to": 15}
        )
    )
    effect = {
        **DEPTH_MAP,
        "far": 0.2,
        "isolate": {"target": 0.3, "tolerance": 0.2, "softness": 0.1},
    }
    assert fake.transactions[-1] == [
        {"edit": "append_node", "grade": CLIP},
        {"op": "set_node", "grade": CLIP, "id": "n10", "params": {"effect": effect}},
    ]
    assert jobs_of(fake) == [
        {"kind": "depth", "target": {"grade": CLIP, "node": "n10"}, "frames": [5, 14]}
    ]
    assert told["made"]["frames"] == [{"source": [5, 14], "timeline": [5, 14]}]
    assert told["depth_map"]["far"] == 0.2
    # Of the node that holds it: what is given put into it, sent whole.
    result(
        await desk.call("video_depth", clip="c1", near=0.9, isolate={"on": False}, analyze=False)
    )
    assert fake.transactions[-1] == [
        {
            "op": "set_node",
            "grade": CLIP,
            "id": "n10",
            "params": {"effect": {**effect, "near": 0.9, "isolate": None}},
        }
    ]
    assert len(jobs_of(fake)) == 1
    sent = len(fake.transactions)
    cases: list[tuple[dict[str, Any], str]] = [
        ({"near": 0.1}, "is to lie above far"),
        ({"crop": [0.6, 0.0, 0.0, 0.0]}, "crop is of four shares"),
        ({"remove": True, "far": 0.1}, "give it alone"),
        ({"range": {"from": 300, "to": 310}}, "frame 300 is not of clip c1"),
    ]
    await refused_all(desk, "video_depth", cases, clip="c1")
    assert len(fake.transactions) == sent
    result(await desk.call("video_depth", clip="c1", remove=True))
    assert fake.transactions[-1] == [
        {"op": "set_node", "grade": CLIP, "id": "n10", "params": {"effect": None}}
    ]
    assert len(jobs_of(fake)) == 1


async def test_a_relight_is_lit_from_a_place_in_output_pixels_and_its_surfaces_made(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(
        await desk.call(
            "video_relight",
            clip="c1",
            light="spot",
            position={"x": 480, "y": 270},
            distance=0.8,
            target={"x": 960, "y": 810},
            brightness=2,
        )
    )
    (_, op) = fake.transactions[-1]
    effect = op["params"]["effect"]
    assert (effect["kind"], effect["light"], effect["brightness"]) == ("relight", "spot", 2.0)
    assert effect["position"] == [0.25, 0.25, 0.8]
    assert effect["target"] == [0.5, 0.75]
    assert effect["azimuth"] == 0.0
    # A spotlight is dimmed by distance: the depth is made beside the surfaces.
    assert [job["kind"] for job in jobs_of(fake)] == ["normals", "depth"]
    assert set(told["made"]) == {"normals", "depth"}
    assert told["light_at"] == [480.0, 270.0]
    # A node has one effect: one of another kind is not put over it.
    result(await desk.call("video_depth", clip="c1", analyze=False))
    sent = len(fake.transactions)
    cases: list[tuple[dict[str, Any], str]] = [
        ({"node": "n11", "brightness": 1}, "node n11 holds a depth_map"),
        ({"node": 1, "remove": True}, "holds no Relight"),
        ({"remove": True, "brightness": 1}, "give it alone"),
    ]
    await refused_all(desk, "video_relight", cases, clip="c1")
    assert len(fake.transactions) == sent


async def test_an_object_removal_is_of_the_node_of_the_mask_and_scene_analysis_made_again(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    # A new node has no key: there is nothing to take away.
    refused = await desk.call("video_remove_object", clip="c1")
    assert refused.error is not None
    assert "whose key is what goes" in refused.text
    result(await desk.call("video_magic_mask", **clicked()))
    told = result(
        await desk.call(
            "video_remove_object", clip="c1", grow=8, clean_plate="external", plate_frame=30
        )
    )
    (op,) = fake.transactions[-1]
    assert op["id"] == "n10"
    effect = {**OBJECT_REMOVAL, "grow": 8.0, "clean_plate": "external", "plate_frame": 30}
    assert op["params"] == {"effect": effect}
    assert jobs_of(fake)[-1] == {"kind": "object_removal", "target": {"grade": CLIP, "node": "n10"}}
    assert told["made"]["unfilled"] == []
    assert told["plate_timeline_frame"] == 30
    # Scene Analysis again: its generation raised, so that the fill is made again.
    result(await desk.call("video_remove_object", clip="c1"))
    (op,) = fake.transactions[-1]
    assert op["params"] == {"effect": {**effect, "generation": 1}}
    assert len(jobs_of(fake)) == 2
    # Without Scene Analysis nothing that is so already is sent.
    sent = len(fake.transactions)
    result(await desk.call("video_remove_object", clip="c1", analyze=False, grow=8))
    assert len(fake.transactions) == sent


# video_face_refine


async def test_faces_are_found_in_output_pixels_and_one_picked_refined_and_tracked(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("video_face_refine", clip="c1", action="detect", frame=20))
    assert asked_of(fake, "face.detect") == [{"timeline": "t1", "clip": "c1", "frame": 20}]
    assert told["faces"] == [
        {"face": 0, "box": {"x": 768.0, "y": 216.0, "width": 384.0, "height": 324.0}, "score": 0.9}
    ]
    # face.detect takes timeline frames, even when c4 shows source frame 10 at frame 260.
    result(await desk.call("video_face_refine", clip="c4", action="detect", frame=260))
    assert asked_of(fake, "face.detect")[-1] == {"timeline": "t1", "clip": "c4", "frame": 260}
    assert fake.transactions == []
    told = result(
        await desk.call(
            "video_face_refine",
            clip="c1",
            frame=20,
            face=0,
            eyes={"brightening": 0.4},
            color={"saturation": -0.2},
            skin={"limit_to_face": False},
            track="both",
        )
    )
    (_, op) = fake.transactions[-1]
    effect = op["params"]["effect"]
    # The middle of the face found, at the source frame shown, tracked anew.
    assert effect["face"] == {"frame": 20, "point": [0.5, 0.35]}
    assert (effect["generation"], effect["corrections"]) == (1, [])
    assert effect["eyes"] == [0.0, 0.4, 0.0, 0.0]
    assert effect["color"] == [0.0, 0.0, 0.0, -0.2]
    assert effect["skin"]["limit_to_face"] is False
    assert effect["skin"]["source"] == "internal"
    assert jobs_of(fake) == [
        {
            "kind": "face_track",
            "target": {"grade": CLIP, "node": "n10"},
            "direction": "both",
            "frame": 20,
        }
    ]
    refined = told["face_refinement"]
    assert refined["face"] == {"timeline_frame": 20, "point": [960.0, 378.0]}
    assert (refined["eyes"], refined["color"]) == ({"brightening": 0.4}, {"saturation": -0.2})
    assert refined["skin"] == {"limit_to_face": False}


async def test_a_face_refinement_that_is_wrong_is_refused_before_anything_is_sent(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    cases: list[tuple[dict[str, Any], str]] = [
        ({"eyes": {"sparkle": 0.2}}, "eyes has sharpening, brightening, light, eyebags"),
        ({"color": {"lift": 2}}, "color lift is from -1 to 1"),
        ({"texture": {"amount": -0.5}}, "texture amount is from 0 to 1"),
        ({"skin": {"source": "magic"}}, "skin source cannot be 'magic'"),
        ({"skin": {"shadow": [0.8, 0.2]}}, "skin shadow cannot be"),
        ({"face": 0}, "a face is picked at frame"),
        ({"face": 3, "frame": 20}, "faces were found at frame 20: face is from 0 to 0"),
        ({"face": 0, "point": {"x": 1, "y": 1}, "frame": 20}, "not both"),
        ({"action": "detect"}, "detect finds the faces at frame"),
        ({"remove": True, "track": "forward"}, "give it alone"),
        ({"track": "forward", "frame": 20}, "pick a face first"),
        # Nothing given adds no Face Refinement where no node holds one.
        ({}, "holds a Face Refinement: pick a face first"),
    ]
    await refused_all(desk, "video_face_refine", cases, clip="c1")
    assert fake.transactions == []
    assert jobs_of(fake) == []


# video_sound_ai, video_dialogue_match, video_auto_mix, video_music_edit


async def test_the_sound_by_models_of_clips_is_set_whole_and_of_a_track_by_its_strip(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(
        await desk.call(
            "video_sound_ai",
            clips=["c2"],
            voice_isolation={"amount": 50},
            dialogue_leveler={"preset": "more_lift"},
        )
    )
    sound = {
        "voice_isolation": {"on": True, "amount": 50.0, "strong": False},
        "dialogue_leveler": {
            "on": True,
            "preset": "more_lift",
            "reduce_loud": True,
            "lift_soft": True,
            "background_reduction": False,
            "output_gain_db": 0.0,
        },
    }
    assert fake.transactions[-1] == [
        {"op": "set_clip_ai", "timeline": "t1", "clip": "c2", "sound": sound}
    ]
    assert told["clips"] == [{"clip": "c2", "sound_ai": sound}]
    # Put into what is set, and an item taken away.
    result(
        await desk.call(
            "video_sound_ai",
            clips=["c2"],
            voice_isolation={"strong": True},
            remove=["dialogue_leveler"],
        )
    )
    isolated = {"voice_isolation": {"on": True, "amount": 50.0, "strong": True}}
    assert fake.transactions[-1] == [
        {"op": "set_clip_ai", "timeline": "t1", "clip": "c2", "sound": isolated}
    ]
    # Of a track: its strip's, the Music Remixer whole where the strip has none.
    result(await desk.call("video_sound_ai", track="A2", music_remixer={"vocals": {"mute": True}}))
    stem: dict[str, Any] = {"gain_db": 0.0, "mute": False}
    remixer: dict[str, Any] = {
        "on": True,
        "vocals": {**stem, "mute": True},
        "drums": stem,
        "bass": stem,
        "other": stem,
    }
    patch = {"strip": {"sound_ai": {"music_remixer": remixer}}}
    assert fake.transactions[-1] == [
        {"op": "set_track_audio", "timeline": "t1", "track": "A2", "patch": patch}
    ]
    assert track_in(fake, "A2")["strip"]["sound_ai"] == {"music_remixer": remixer}
    result(await desk.call("video_sound_ai", track="A2", remove=["music_remixer"]))
    assert fake.transactions[-1] == [
        {
            "op": "set_track_audio",
            "timeline": "t1",
            "track": "A2",
            "patch": {"strip": {"sound_ai": None}},
        }
    ]
    sent = len(fake.transactions)
    told = result(await desk.call("video_sound_ai", track="A2"))
    assert told == {"timeline": "t1", "track": "A2", "sound_ai": None}
    cases: list[tuple[dict[str, Any], str]] = [
        ({"clips": ["c1"], "voice_isolation": {"on": False}}, "a track of picture"),
        ({"clips": ["c2"], "track": "A1"}, "one of them"),
        ({"voice_isolation": {"on": False}}, "one of them"),
        ({"track": "V1", "remove": ["voice_isolation"]}, "not a track of sound"),
        (
            {"clips": ["c2"], "voice_isolation": {}, "remove": ["voice_isolation"]},
            "both given and taken away",
        ),
    ]
    await refused_all(desk, "video_sound_ai", cases)
    assert len(fake.transactions) == sent


async def test_the_dialogue_of_clips_is_matched_to_what_a_reference_clip_sounds_like(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("video_dialogue_match", reference="c2", clips=["c3"]))
    assert asked_of(fake, "sound.dialogue_profile") == [{"timeline": "t1", "clip": "c2"}]
    (matched,) = asked_of(fake, "sound.match_dialogue")
    assert matched["clips"] == ["c3"]
    assert matched["profile"]["loudness"] == -23.0
    # At the revision that the clips were read at; the match is one step after it.
    assert matched["revision"] + 1 == told["revision"] == fake.revision
    assert told["profile"] == {"loudness": -23.0, "rt60": 0.4, "model": "dsp/1"}
    assert told["clips"] == [{"clip": "c3", "gain_db": 0.0}]
    cases: list[tuple[dict[str, Any], str]] = [
        ({"reference": "c1", "clips": ["c3"]}, "a track of picture"),
        ({"reference": "c2", "clips": ["c2"]}, "is the reference"),
        ({"reference": "c2", "clips": ["c9"]}, "there is no clip c9"),
    ]
    await refused_all(desk, "video_dialogue_match", cases)
    assert len(asked_of(fake, "sound.match_dialogue")) == 1


async def test_the_audio_assistant_mixes_a_timeline_to_its_standard_after_the_categories_set(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(
        await desk.call("video_auto_mix", standard="streaming", categories={"A2": "music"})
    )
    assert fake.transactions[-1] == [
        {"op": "set_track_ai", "timeline": "t1", "track": "A2", "category": "music"}
    ]
    (asked,) = [params for method, params in fake.video_calls if method == "video.job"]
    assert asked["job"] == {"kind": "audio_assistant", "timeline": "t1", "standard": "streaming"}
    # Asked at the revision of the categories, and committed as one step after it.
    assert asked["revision"] + 1 == told["revision"] == fake.revision
    assert told["loudness"] == -14.0
    assert {"track": "A2", "name": "A2", "category": "music", "set": True} in told["tracks"]
    assert [one["track"] for one in told["tracks"]] == ["A1", "A2"]
    refused = await desk.call("video_auto_mix", categories={"V1": "dialogue"})
    assert refused.error is not None
    assert "not a track of sound" in refused.text


async def test_the_music_editor_lists_its_options_and_applies_the_one_chosen_as_one_step(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    cut = [{"edit": "blade", "timeline": "t1", "track": "A2", "at": 100}]
    fake.video_job_results["music_edit"] = {
        "options": [
            {"length": 200, "jumps": 1, "ending": True, "changes": cut},
            {"length": 199, "changes": []},
        ],
        "bpm": 120.0,
        "meter": 4,
    }
    told = result(await desk.call("video_music_edit", clip="c3", length=200))
    assert jobs_of(fake)[-1] == {
        "kind": "music_edit",
        "timeline": "t1",
        "clip": "c3",
        "length": 200,
    }
    assert told["options"] == [
        {"option": 0, "length": 200, "jumps": 1, "ending": True, "edits": {"blade": 1}},
        {"option": 1, "length": 199, "edits": {}},
    ]
    assert (told["bpm"], told["meter"]) == (120.0, 4)
    assert fake.transactions == []
    # Applied at the revision that the job read, the job having committed nothing.
    read = fake.revision
    told = result(await desk.call("video_music_edit", clip="c3", length=200, option=0))
    assert fake.transactions[-1] == cut
    (asked,) = [params for method, params in fake.video_calls if method == "video.job"][-1:]
    assert asked["revision"] == read
    assert (told["option"], told["revision"]) == (0, fake.revision)
    cases: list[tuple[dict[str, Any], str]] = [
        ({"clip": "c3", "length": 200, "option": 3}, "there are 2 options"),
        ({"clip": "c1", "length": 200}, "a track of picture"),
    ]
    await refused_all(desk, "video_music_edit", cases)
    assert len(fake.transactions) == 1


# video_captions


async def test_a_caption_style_is_set_whole_on_the_subtitle_track_shown_and_taken_away(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(
        await desk.call(
            "video_captions",
            color="#FFCC00",
            animation="karaoke",
            at={"x": 960, "y": 972},
            outline={"width": 0.2},
        )
    )
    # The style of the plain subtitles that a track is first given, with what is given over it.
    style = {
        "size": 0.05,
        "color": "#ffcc00ff",
        "highlight": "#ffd400ff",
        "x": 0.5,
        "y": 0.9,
        "align": "center",
        "animation": "karaoke",
        "outline": {"color": "#000000ff", "width": 0.2},
    }
    assert fake.transactions[-1] == [
        {"op": "set_track_ai", "timeline": "t1", "track": "S1", "caption_style": style}
    ]
    assert told["caption_style"] == style
    assert (told["track"], told["cues"], told["with_words"]) == ("S1", 1, 0)
    # A subtitle typed by hand has no words: it is drawn whole, and the receipt says so.
    assert "carry them" in told["note"]
    result(await desk.call("video_captions", outline={"on": False}, size=0.1))
    (op,) = fake.transactions[-1]
    assert "outline" not in op["caption_style"]
    assert op["caption_style"]["size"] == 0.1
    result(await desk.call("video_captions", remove=True))
    assert fake.transactions[-1] == [
        {"op": "set_track_ai", "timeline": "t1", "track": "S1", "caption_style": None}
    ]
    sent = len(fake.transactions)
    told = result(await desk.call("video_captions"))
    assert told["caption_style"] is None
    cases: list[tuple[dict[str, Any], str]] = [
        ({"color": "white"}, "#rrggbb or #rrggbbaa"),
        ({"remove": True, "size": 0.1}, "give it alone"),
        ({"track": "A1", "size": 0.1}, "not a subtitle track"),
        ({"at": {"x": 2000, "y": 10}}, "outside the 1920 by 1080 frame"),
    ]
    await refused_all(desk, "video_captions", cases)
    assert len(fake.transactions) == sent


# video_intellitrack, video_audio_pan


async def test_a_window_is_tracked_by_intellitrack_from_crosshairs_given_in_output_pixels(
    studio: tuple[Desk, Fake], monkeypatch: pytest.MonkeyPatch
) -> None:
    desk, fake = studio
    starts: list[dict[str, Any]] = []

    def started(_asking: object, params: dict[str, Any]) -> dict[str, Any]:
        # The track of a window, answered at once and ended a moment after, as the engine does.
        starts.append(copy.deepcopy(params))
        job = f"track-{len(starts)}"
        ended = {
            "job": job,
            "phase": "done",
            "frames": 31,
            "lost": 0,
            "frame": 40,
            "revision": fake.revision,
            "tracked": [10, 40],
            "model": "bootstapir_causal",
        }
        fake.then["track.start"] = lambda: fake.tell("track.state", ended)
        return {
            "job": job,
            "first": 0,
            "last": 249,
            "frame_size": [1280, 720],
            "direction": params["direction"],
        }

    monkeypatch.setattr(fake, "track_start", started)
    told = result(
        await desk.call(
            "video_intellitrack", clip="c1", window="w1", frame=10, points=[{"x": 960, "y": 540}]
        )
    )
    # The crosshairs first, in the window's tracking, its data as of one never tracked.
    (op,) = fake.transactions[-1]
    assert (op["op"], op["id"]) == ("set_node", "n1")
    (window,) = op["params"]["windows"]
    assert window["tracking"]["crosshairs"] == [[0.5, 0.5]]
    assert window["tracking"]["mode"] == "clip"
    assert window["tracking"]["data"]["frame_size"] == [0, 0]
    assert starts == [
        {
            "grade": CLIP,
            "node": "n1",
            "window": "w1",
            "revision": fake.revision,
            "frame": 10,
            "direction": "forward",
            "tracker": "intelli",
        }
    ]
    assert (told["phase"], told["model"], told["frames"]) == ("done", "bootstapir_causal", 31)
    assert told["tracked"] == {"source": [10, 40], "timeline": [10, 40]}
    # By its number, from its own crosshairs: nothing is set first.
    sent = len(fake.transactions)
    result(
        await desk.call(
            "video_intellitrack",
            clip="c1",
            window=1,
            frame=20,
            direction="reverse",
            components={"perspective": True},
        )
    )
    assert len(fake.transactions) == sent
    assert starts[-1]["window"] == "w1"
    assert (starts[-1]["frame"], starts[-1]["direction"]) == (20, "reverse")
    # The five boxes whole, as the engine takes them: those not given as at first.
    assert starts[-1]["components"] == {
        "pan": True,
        "tilt": True,
        "zoom": True,
        "rotate": True,
        "perspective": True,
    }
    cases: list[tuple[dict[str, Any], str]] = [
        ({"window": "w9", "frame": 10}, "holds window w9"),
        ({"window": "w1", "frame": 400}, "frame 400 is not of clip c1"),
        ({"window": "w1", "frame": 10, "components": {"zoom2": True}}, "components are"),
        ({"window": "w1", "frame": 10, "points": [{"x": -500, "y": 0}]}, "outside the picture"),
    ]
    await refused_all(desk, "video_intellitrack", cases, clip="c1")
    assert len(starts) == 2


async def test_a_point_of_the_frame_is_followed_into_the_pan_of_a_track_of_sound(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(
        await desk.call(
            "video_audio_pan", track="A1", range={"from": 0, "to": 100}, point={"x": 480, "y": 540}
        )
    )
    assert jobs_of(fake) == [
        {
            "kind": "audio_pan",
            "timeline": "t1",
            "track": "A1",
            "from": 0,
            "to": 100,
            "axis": "x",
            "point": [0.25, 0.5],
        }
    ]
    assert (told["points"], told["revision"]) == (0, fake.revision)
    assert told["point_shares"] == [0.25, 0.5]
    assert told["point_pixels"] == [480, 540]
    cases: list[tuple[dict[str, Any], str]] = [
        ({"track": "V1", "range": {"from": 0, "to": 100}}, "not a track of sound"),
        ({"track": "A1", "range": {"from": 50, "to": 50}}, "holds no frame"),
        ({"track": "A9", "range": {"from": 0, "to": 100}}, "there is no track A9"),
    ]
    await refused_all(desk, "video_audio_pan", cases, point={"x": 480, "y": 540})
    refused = await desk.call(
        "video_audio_pan", track="A1", range={"from": 0, "to": 100}, point={"x": 2000, "y": 540}
    )
    assert refused.error is not None
    assert "outside the 1920 by 1080 frame" in refused.text
    assert len(jobs_of(fake)) == 1

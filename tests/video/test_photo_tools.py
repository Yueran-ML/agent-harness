"""The agent's tools of the Photo page, against the fake engine.

The methods of photos that the tools call (``photos.list``, ``photo.look``, ``photo.select``,
``photo.empty``, ``photo.job``, ``photo.analysis``) are answered here by handlers of the test, which
keep what each was asked: so each test says what the engine answers, whatever the fake answers of
its own.

Bounds that were guesses until the tests ran, all here, each measured at the first run:

| bound | what | measured |
|---|---|---|
| ``PHOTO_TOOLS_MOST`` | the characters of the twelve tools on a request | 17,522 (guess 16,000) |
| ``LOOK_MOST`` | the characters of ``photo_look`` alone | 1,315 (guess 1,500) |
"""

import base64
import copy
import json
import struct
import zlib
from collections.abc import AsyncIterator, Callable
from itertools import pairwise
from pathlib import Path
from typing import Any

import pytest

from clavilux import pictures
from clavilux.fs import Access
from clavilux.kernel import Context
from clavilux.video import Config, Videos, grading, photo_tools
from support.desk import Desk
from support.fake_engine import Fake, served
from support.studio_tools import desk_of, result

pytestmark = pytest.mark.usefixtures("studio_here")

PHOTO_TOOLS_MOST = 18000
"""The most characters that the twelve tools of photos cost on every request (measured: 17,522,
from 912 for photo_retouch to 2,174 for photo_layers)."""
LOOK_MOST = 1500
"""The most characters that ``photo_look`` costs (measured: 1,315)."""

PHOTO_TOOLS = (
    "photo_list", "photo_adjust", "photo_frame", "photo_copy_settings", "photo_raw",
    "photo_lens", "photo_layers", "photo_select", "photo_retouch", "photo_beauty",
    "photo_export", "photo_look",
)  # fmt: skip

Answer = Callable[[dict[str, Any]], dict[str, Any]]


def grade_of(*nodes: str) -> dict[str, Any]:
    """A grade of correctors of the ids ``nodes``, one after another."""
    ends = ["source", *nodes, "output"]
    return {
        "nodes": [
            {
                "id": node,
                "kind": "corrector",
                "label": "",
                "enabled": True,
                "params": grading.new_corrector(),
            }
            for node in nodes
        ],
        "links": [
            {"from": one, "to": two, "kind": "rgb", "input": 0} for one, two in pairwise(ends)
        ],
    }


def look_of(**more: Any) -> dict[str, Any]:
    """A version of a photo, whole, as the engine writes it."""
    frame = {
        "crop": None,
        "angle": 0.0,
        "turns": 0,
        "flip_horizontal": False,
        "flip_vertical": False,
    }
    return {"name": "Version 1", "grade": grade_of(), "frame": frame, **more}


BEAUTY = {
    "kind": "beauty",
    "analysis": "d" * 64,
    "smoothing": 0.35,
    "texture": 1.0,
    "brighten": 0.15,
    "eyes": 0.25,
    "teeth": 0.3,
    "blemishes": "red",
    "faces": [{"face": "f2", "off": True}],
}
RESHAPE = {"kind": "reshape", "eyes": 0.2, "face": 0.2, "chin": 0.0, "body": 0.0, "legs": 0.0}


def photos(fake: Fake) -> None:
    """m1, a still of 600 x 400, and two photos of it.

    p1 is cropped to 300 x 200 at 100, 50, develops its camera raw with a white balance and a
    tint, has its lens corrections (the Transform set by Upright), its grain, what is selected,
    and layers from the bottom: a beauty layer y5 (face f2 off), a reshape layer y6, an
    adjustment layer y3 named Warm, the grade layer, and a pixel layer y4 with a mask. p2 is as
    a photo is imported.
    """
    lens = {
        "profile": {"kind": "auto"},
        "distortion": 1.0,
        "tca": 1.0,
        "vignetting": 1.0,
        "manual_distortion": 0.0,
        "manual_vignetting": 0.0,
        "transform": {
            "vertical": 0.1,
            "horizontal": 0.0,
            "rotate": 0.5,
            "scale": 1.0,
            "aspect": 0.0,
            "upright": "level",
        },
    }
    first = look_of(
        raw={"white_balance": "custom", "tint": 5.0},
        lens=lens,
        effects={"grain": {"amount": 0.3, "size": 0.25, "roughness": 0.5}},
        selection={"mask": "c" * 64},
        layers=[
            {"id": "y5", "content": copy.deepcopy(BEAUTY)},
            {"id": "y6", "content": copy.deepcopy(RESHAPE)},
            {"id": "y3", "name": "Warm", "content": {"kind": "adjust", "grade": grade_of("n7")}},
            {"id": "grade", "content": {"kind": "grade"}},
            {
                "id": "y4",
                "content": {"kind": "pixel", "pixels": "a" * 64},
                "mask": {"pixels": "b" * 64},
            },
        ],
    )
    first["frame"]["crop"] = {"x": 100.0, "y": 50.0, "width": 300.0, "height": 200.0}
    video = {"width": 600, "height": 400, "rotation": 0, "still": True}
    still = {"id": "m1", "name": "a.jpg", "path": "a.jpg", "bin": None, "facts": {"video": video}}
    fake.project.update(
        schema=6,
        next_id=10,
        media=[still],
        photos=[
            {"id": "p1", "media": "m1", "versions": [first], "version": 0, "rating": 0,
             "flag": "none", "label": None},
            {"id": "p2", "media": "m1", "versions": [look_of()], "version": 0, "rating": 0,
             "flag": "none", "label": None},
        ],
        albums=[{"id": "l1", "name": "Trip", "photos": ["p1", "p2"]}],
    )  # fmt: skip


@pytest.fixture
async def studio(ctx: Context, tmp_path: Path) -> AsyncIterator[tuple[Desk, Fake]]:
    desk = await desk_of(ctx, tmp_path)
    async with served(desk.work / ".clavilux" / "studio") as fake:
        photos(fake)
        yield desk, fake


def answering(fake: Fake, method: str, answer: Answer) -> list[dict[str, Any]]:
    """Make the fake answer ``method`` with what ``answer`` makes of its params; what it is
    asked, in order."""
    asked: list[dict[str, Any]] = []

    def handled(_asking: object, params: dict[str, Any]) -> dict[str, Any]:
        asked.append(copy.deepcopy(params))
        return answer(params)

    setattr(fake, method.replace(".", "_"), handled)
    return asked


def jobs(fake: Fake, results: Answer, *, outcome: str = "done") -> list[dict[str, Any]]:
    """Make the fake run each ``photo.job`` asked: answered with its id, then told queued and
    finished as ``outcome`` (``done`` with what ``results`` makes of the job, else failed for
    want of a model); what each was asked, in order."""
    asked: list[dict[str, Any]] = []

    def job(_asking: object, params: dict[str, Any]) -> dict[str, Any]:
        asked.append(copy.deepcopy(params))
        id, photo, kind = f"pj{len(asked)}", params["photo"], params["job"]["kind"]

        def finish() -> None:
            told = {"job": id, "photo": photo, "kind": kind}
            fake.tell("photo.job.progress", {**told, "stage": "queued", "share": 0.0})
            ended: dict[str, Any]
            if outcome == "done":
                ended = {
                    "outcome": "done",
                    "revision": fake.revision,
                    "result": results(params["job"]),
                }
            else:
                ended = {"outcome": outcome, "reason": "model", "message": "a model is missing"}
            fake.tell("photo.job.finished", {**told, **ended})

        fake.then["photo.job"] = finish
        return {"job": id}

    setattr(fake, "photo_job", job)  # noqa: B010
    return asked


def png_of(side: int, bits: int) -> bytes:
    """A PNG of R'G'B' of ``bits`` a channel, ``side`` pixels a side, stored without compression:
    its size is what its pixels are."""

    def chunk(kind: bytes, body: bytes) -> bytes:
        crc = zlib.crc32(kind + body) & 0xFFFFFFFF
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", crc)

    row = b"\x00" + bytes(side * 3 * bits // 8)
    header = struct.pack(">IIBBBBB", side, side, bits, 2, 0, 0, 0)
    return b"".join(
        (
            b"\x89PNG\r\n\x1a\n",
            chunk(b"IHDR", header),
            chunk(b"IDAT", zlib.compress(row * side, 0)),
            chunk(b"IEND", b""),
        )
    )


STATS = {
    "min": [0.0, 0.0, 0.0],
    "mean": [0.4, 0.4, 0.4],
    "max": [1.0, 1.0, 1.0],
    "clipped": {"shadows": [0.01, 0.0, 0.0], "highlights": [0.0, 0.0, 0.02]},
}


def looks(params: dict[str, Any]) -> dict[str, Any]:
    """What the engine answers of ``photo.look``: a picture of 64 pixels a side at scale 1, of
    the bits asked (16 unless asked), and as many fewer at a smaller scale."""
    bits, scale = int(params.get("bits", 16)), float(params.get("scale") or 1.0)
    side = max(1, round(64 * scale))
    png = base64.b64encode(png_of(side, bits)).decode("ascii")
    area = {"x": 0, "y": 0, "width": 300, "height": 200}
    return {
        "photo": params["photo"], "version": 0, "width": side, "height": side, "area": area,
        "scale": scale, "bits": bits, "png": png, "stats": STATS,
    }  # fmt: skip


def look_in(fake: Fake, photo: str) -> dict[str, Any]:
    """The current version of a photo of the fake's project."""
    found = next(one for one in fake.project["photos"] if one["id"] == photo)
    return found["versions"][found["version"]]


async def test_the_photos_are_listed_by_pages_with_their_albums(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio

    def listed(id: str, layers: int) -> dict[str, Any]:
        return {
            "id": id, "media": "m1", "file": "a.jpg", "width": 300, "height": 200, "rating": 0,
            "flag": "none", "label": None, "version": 0, "versions": 1, "layers": layers,
            "edited": layers > 0, "selection": layers > 0,
        }  # fmt: skip

    page = {
        "albums": [{"id": "l1", "name": "Trip", "photos": ["p1", "p2"]}],
        "photos": [listed("p2", 0)],
        "total": 2,
        "offset": 1,
    }
    asked = answering(fake, "photos.list", lambda params: page)
    told = result(await desk.call("photo_list", offset=1, limit=1))
    assert asked[-1].get("offset") == 1
    assert asked[-1].get("limit") == 1
    assert told["albums"][0]["id"] == "l1"
    assert told["albums"][0]["count"] == 2
    assert "photos" not in told["albums"][0]
    assert told["photos"][0]["id"] == "p2"
    assert told["next"] is None
    first = {**page, "photos": [listed("p1", 5)], "offset": 0}
    answering(fake, "photos.list", lambda params: first)
    told = result(await desk.call("photo_list", limit=1))
    assert told["next"] == {"offset": 1}
    assert (told["photos"][0]["layers"], told["photos"][0]["selection"]) == (5, True)


async def test_the_sliders_and_the_effects_of_a_photo_are_set_in_one_step(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    steps = len(fake.steps)
    told = result(
        await desk.call(
            "photo_adjust",
            photo="p1",
            basic={"exposure": 0.5, "shadows": 30},
            effects={"sharpen": {"amount": 0.8}, "grain": None},
        )
    )
    # The effects whole: a group given in part over what the Effects tab first sets, one taken
    # away, the others kept.
    assert fake.transactions[-1] == [
        {"edit": "set_photo_basic", "photo": "p1", "settings": {"exposure": 0.5, "shadows": 30.0}},
        {
            "op": "set_photo_effects",
            "photo": "p1",
            "effects": {"sharpen": {"amount": 0.8, "radius": 1.0, "detail": 0.25, "masking": 0.0}},
        },
    ]
    assert len(fake.steps) == steps + 1
    assert told["photo"] == "p1"
    # Every group taken away is no effects.
    result(await desk.call("photo_adjust", photo="p1", effects={"grain": None}))
    assert fake.transactions[-1] == [{"op": "set_photo_effects", "photo": "p1", "effects": None}]
    sent = len(fake.transactions)
    cases: list[tuple[dict[str, Any], str]] = [
        ({}, "give basic"),
        ({"basic": {"sharpness": 10}}, "not a slider of the Photo tab"),
        ({"effects": {"bloom": {}}}, "no group of effects"),
        ({"effects": {"grain": {"colour": 1}}}, "is not of grain"),
        ({"layer": "y3", "effects": {"grain": None}}, "layer is of basic"),
    ]
    for asked, said in cases:
        refused = await desk.call("photo_adjust", photo="p1", **asked)
        assert refused.error is not None, asked
        assert said in refused.text, (asked, refused.text)
    assert len(fake.transactions) == sent


async def test_the_sliders_of_an_adjustment_layer_are_set_on_its_own_grade(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("photo_adjust", photo="p1", layer="y3", basic={"contrast": 20}))
    assert fake.transactions[-1] == [
        {"edit": "set_photo_basic", "photo": "p1", "settings": {"contrast": 20.0}, "layer": "y3"}
    ]
    assert told["layer"] == "y3"
    sent = len(fake.transactions)
    refused = await desk.call("photo_adjust", photo="p1", layer="y4", basic={"contrast": 20})
    assert refused.error is not None
    assert "is a pixel layer" in refused.text
    assert "photo_layers" in refused.text
    refused = await desk.call("photo_adjust", photo="p1", layer="y9", basic={"contrast": 20})
    assert refused.error is not None
    assert "has no layer y9" in refused.text
    assert len(fake.transactions) == sent


async def test_a_photo_is_cropped_in_its_output_pixels_and_turned_and_flipped_with_its_crop(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio

    def frame_sent() -> dict[str, Any]:
        (op,) = fake.transactions[-1]
        assert op["op"] == "set_photo_frame"
        assert op["photo"] == "p1"
        return op["frame"]

    # A rectangle of the photo as it is framed: of the crop, from its top left.
    result(
        await desk.call(
            "photo_frame", photo="p1", crop={"x": 10, "y": 20, "width": 100, "height": 50}
        )
    )
    assert frame_sent()["crop"] == {"x": 110.0, "y": 70.0, "width": 100.0, "height": 50.0}
    result(await desk.call("photo_frame", photo="p1", angle=3.5))
    assert frame_sent()["angle"] == 3.5
    assert frame_sent()["crop"] == {"x": 100.0, "y": 50.0, "width": 300.0, "height": 200.0}
    # A quarter turn clockwise turns the crop with the canvas of 600 x 400.
    result(await desk.call("photo_frame", photo="p1", turn="right"))
    assert frame_sent() == {
        "crop": {"x": 150.0, "y": 100.0, "width": 200.0, "height": 300.0},
        "angle": 0.0,
        "turns": 1,
        "flip_horizontal": False,
        "flip_vertical": False,
    }
    result(await desk.call("photo_frame", photo="p1", turn="left"))
    assert frame_sent()["turns"] == 3
    assert frame_sent()["crop"] == {"x": 50.0, "y": 200.0, "width": 200.0, "height": 300.0}
    # Flipped left for right, the crop mirrored.
    result(await desk.call("photo_frame", photo="p1", flip="horizontal"))
    assert frame_sent()["flip_horizontal"] is True
    assert frame_sent()["crop"]["x"] == 200.0
    result(await desk.call("photo_frame", photo="p1", reset=True))
    assert frame_sent() == {
        "crop": None, "angle": 0.0, "turns": 0, "flip_horizontal": False, "flip_vertical": False,
    }  # fmt: skip
    result(await desk.call("photo_frame", photo="p1", whole=True))
    assert frame_sent()["crop"] is None
    sent = len(fake.transactions)
    for asked, said in [
        ({}, "give crop"),
        (
            {"crop": {"x": 0, "y": 0, "width": 10, "height": 10}, "turn": "right"},
            "in a call of its own",
        ),
        ({"angle": 50}, "angle"),
    ]:
        refused = await desk.call("photo_frame", photo="p1", **asked)
        assert refused.error is not None, asked
        assert said in refused.text, (asked, refused.text)
    assert len(fake.transactions) == sent


async def test_settings_of_a_photo_are_pasted_onto_others_in_one_step(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("photo_copy_settings", photo="p1", to=["p2"]))
    (edit,) = fake.transactions[-1]
    assert edit["edit"] == "paste_photo_settings"
    assert edit["photos"] == ["p2"]
    assert set(edit["settings"]) == {"basic", "grade", "lens", "effects"}
    assert edit["settings"]["grade"]["nodes"] == []
    assert told["parts"] == ["basic", "grade", "lens", "effects"]
    # A frame with a crop goes with the size of its canvas.
    result(await desk.call("photo_copy_settings", photo="p1", to=["p2"], parts=["frame"]))
    frame = fake.transactions[-1][0]["settings"]["frame"]
    assert frame["canvas"] == {"width": 600.0, "height": 400.0}
    refused = await desk.call("photo_copy_settings", photo="p1", to=["p1"])
    assert refused.error is not None
    assert "not the one copied" in refused.text
    refused = await desk.call("photo_copy_settings", photo="p1", to=["p9"])
    assert refused.error is not None
    assert "there is no photo p9" in refused.text


async def test_the_camera_raw_of_a_photo_is_told_and_merged_into_its_version(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    refused = await desk.call("photo_raw", photo="p1")
    assert refused.error is not None
    assert "not camera raw" in refused.text
    fake.raw_media = [
        {"id": "m1", "state": "available", "plugin": {"id": "camera-raw", "name": "Camera raw"}}
    ]
    told = result(await desk.call("photo_raw", photo="p1"))
    assert told["media"] == "m1"
    assert told["raw"] == {"white_balance": "custom", "tint": 5.0}
    assert ("raw.get", {"media": "m1"}) in fake.looked
    result(
        await desk.call("photo_raw", photo="p1", action="set", raw={"tint": None, "exposure": 0.5})
    )
    assert fake.transactions[-1] == [
        {"op": "set_photo_raw", "photo": "p1", "raw": {"white_balance": "custom", "exposure": 0.5}}
    ]
    result(await desk.call("photo_raw", photo="p1", action="set", raw={"exposure": 1}, whole=True))
    assert fake.transactions[-1] == [
        {"op": "set_photo_raw", "photo": "p1", "raw": {"exposure": 1.0}}
    ]
    result(await desk.call("photo_raw", photo="p1", action="set", raw={}, whole=True))
    assert fake.transactions[-1] == [{"op": "set_photo_raw", "photo": "p1", "raw": None}]


async def test_lens_corrections_are_merged_into_the_version_and_upright_is_a_job(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    result(await desk.call("photo_lens", photo="p1", distortion=0.5, vertical=0.2, constrain=True))
    (op,) = fake.transactions[-1]
    assert op["op"] == "set_photo_lens"
    lens = op["lens"]
    assert (lens["distortion"], lens["constrain"]) == (0.5, True)
    # A value of the Transform set by hand: the Upright mode that set the others is forgotten.
    assert lens["transform"] == {
        "vertical": 0.2, "horizontal": 0.0, "rotate": 0.5, "scale": 1.0, "aspect": 0.0,
    }  # fmt: skip
    # A version without corrections starts from those that change nothing.
    profile = {"maker": "Canon", "model": "Canon EF 50mm f/1.8"}
    result(await desk.call("photo_lens", photo="p2", profile=profile))
    lens = fake.transactions[-1][0]["lens"]
    assert lens["profile"] == {"kind": "named", **profile}
    assert lens["distortion"] == 1.0
    result(await desk.call("photo_lens", photo="p1", action="clear"))
    assert fake.transactions[-1] == [{"op": "set_photo_lens", "photo": "p1", "lens": None}]
    asked = jobs(fake, lambda job: {"transform": {"vertical": 0.0}})
    told = result(await desk.call("photo_lens", photo="p1", action="upright", mode="vertical"))
    assert asked[-1]["photo"] == "p1"
    assert asked[-1]["job"] == {"kind": "upright", "mode": "vertical"}
    assert told["job"] == "pj1"
    for given, said in [
        ({"action": "upright"}, "upright takes mode"),
        ({}, "set takes a profile"),
        ({"mode": "auto"}, "mode is of upright"),
    ]:
        refused = await desk.call("photo_lens", photo="p1", **given)
        assert refused.error is not None, given
        assert said in refused.text, (given, refused.text)


async def test_layers_are_listed_and_new_ones_start_from_the_empty_set_of_their_size(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("photo_layers", photo="p1"))
    assert [one["id"] for one in told["layers"]] == ["y4", "grade", "y3", "y6", "y5"]
    assert told["layers"][0]["mask"] == "on"
    assert told["layers"][2]["name"] == "Warm"
    assert told["layers"][2]["grade"]["nodes"][0]["id"] == "n7"
    assert told["selection"] is True

    empties = answering(
        fake,
        "photo.empty",
        lambda params: {
            "hash": "e" * 64,
            "width": 600,
            "height": 400,
            "cell": params.get("cell", 1),
        },
    )
    result(await desk.call("photo_layers", photo="p1", action="add", kind="pixel", name="Paint"))
    assert (empties[-1]["format"], empties[-1].get("cell")) == ("rgba16f", 1)
    assert fake.transactions[-1] == [
        {
            "op": "add_layer",
            "photo": "p1",
            "layer": {"id": "", "name": "Paint", "content": {"kind": "pixel", "pixels": "e" * 64}},
        }
    ]
    result(await desk.call("photo_layers", photo="p1", action="add", kind="liquify", index=2))
    assert (empties[-1]["format"], empties[-1].get("cell")) == ("rg16f", 4)
    assert fake.transactions[-1][0]["layer"]["content"] == {"kind": "liquify", "field": "e" * 64}
    assert fake.transactions[-1][0]["index"] == 2
    # An adjustment layer and one of skin smoothing need no set.
    asked = len(empties)
    result(await desk.call("photo_layers", photo="p1", action="add", kind="smooth", strength=0.5))
    assert fake.transactions[-1][0]["layer"]["content"] == {
        "kind": "smooth", "strength": 0.5, "texture": 1.0, "radius": 20.0,
    }  # fmt: skip
    result(await desk.call("photo_layers", photo="p1", action="add", kind="adjust"))
    assert fake.transactions[-1][0]["layer"]["content"]["kind"] == "adjust"
    assert len(empties) == asked


async def test_layers_are_set_moved_duplicated_removed_merged_and_flattened(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    empties = answering(
        fake,
        "photo.empty",
        lambda params: {"hash": "f" * 64, "width": 600, "height": 400, "cell": 1},
    )
    # Masks: Reveal All from the empty mask filled, the selection as it is, one disabled.
    result(await desk.call("photo_layers", photo="p1", action="set", layer="y3", mask="reveal"))
    assert (empties[-1]["format"], empties[-1].get("fill")) == ("r8", 255)
    assert fake.transactions[-1] == [
        {"op": "set_layer", "photo": "p1", "layer": "y3", "mask": {"pixels": "f" * 64}}
    ]
    result(await desk.call("photo_layers", photo="p1", action="set", layer="y3", mask="selection"))
    assert fake.transactions[-1][0]["mask"] == {"pixels": "c" * 64}
    result(await desk.call("photo_layers", photo="p1", action="set", layer="y4", mask="disable"))
    assert fake.transactions[-1][0]["mask"] == {"pixels": "b" * 64, "enabled": False}
    result(await desk.call("photo_layers", photo="p1", action="set", layer="y4", mask="none"))
    assert fake.transactions[-1][0]["mask"] is None
    result(
        await desk.call(
            "photo_layers", photo="p1", action="set", layer="y4", opacity=0.5, blend="screen"
        )
    )
    assert fake.transactions[-1] == [
        {"op": "set_layer", "photo": "p1", "layer": "y4", "opacity": 0.5, "blend": "screen"}
    ]
    result(await desk.call("photo_layers", photo="p1", action="move", layer="y3", index=0))
    assert fake.transactions[-1] == [{"op": "move_layer", "photo": "p1", "layer": "y3", "index": 0}]
    # A copy above the layer, named after it, its id the engine's.
    result(await desk.call("photo_layers", photo="p1", action="duplicate", layer="y3"))
    (added,) = fake.transactions[-1]
    assert (added["op"], added["index"]) == ("add_layer", 3)
    assert (added["layer"]["id"], added["layer"]["name"]) == ("", "Warm copy")
    assert added["layer"]["content"]["grade"] == grade_of("n7")
    result(await desk.call("photo_layers", photo="p1", action="remove", layer="y4"))
    assert fake.transactions[-1] == [{"op": "remove_layer", "photo": "p1", "layer": "y4"}]
    asked = jobs(fake, lambda job: {"layer": "y3"})
    result(await desk.call("photo_layers", photo="p1", action="merge", layer="y4"))
    assert asked[-1]["job"] == {"kind": "merge", "layer": "y4"}
    result(await desk.call("photo_layers", photo="p1", action="flatten"))
    assert asked[-1]["job"] == {"kind": "flatten", "discard_hidden": True}
    sent = len(fake.transactions)
    for given, said in [
        ({"action": "add"}, "add takes kind"),
        ({"action": "add", "kind": "adjust", "mask": "selection"}, "set gives them"),
        ({"action": "remove"}, "remove takes layer"),
        ({"action": "move", "layer": "y3"}, "move takes index"),
        ({"action": "set", "layer": "y3"}, "set takes name"),
        ({"action": "set", "layer": "y4", "strength": 0.2}, "of a layer of skin smoothing"),
        ({"action": "set", "layer": "y3", "mask": "enable"}, "has no mask"),
        ({"action": "duplicate", "layer": "grade"}, "the grade layer is not duplicated"),
        ({"action": "merge"}, "merge takes layer"),
    ]:
        refused = await desk.call("photo_layers", photo="p1", **given)
        assert refused.error is not None, given
        assert said in refused.text, (given, refused.text)
    assert len(fake.transactions) == sent


async def test_a_job_that_fails_is_told_with_its_reason(studio: tuple[Desk, Fake]) -> None:
    desk, fake = studio
    jobs(fake, lambda job: {}, outcome="failed")
    refused = await desk.call("photo_layers", photo="p1", action="flatten")
    assert refused.error is not None
    assert refused.error.code == "VIDEO_MODEL"
    assert "a model is missing" in refused.text
    assert "AI models" in refused.text


async def test_selections_are_made_of_shapes_in_output_pixels_or_by_models(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    selections = answering(
        fake,
        "photo.select",
        lambda params: {"revision": 7, "empty": False, "bounds": [10, 20, 30, 40]},
    )
    shape = {"kind": "rect", "x": 10, "y": 20, "width": 30, "height": 40}
    told = result(await desk.call("photo_select", photo="p1", shape=shape, mode="add", feather=2))
    assert selections[-1]["photo"] == "p1"
    assert selections[-1]["shape"] == shape
    assert selections[-1].get("mode") == "add"
    assert selections[-1].get("feather") == 2.0
    assert (told["empty"], told["bounds"]) == (False, [10, 20, 30, 40])
    asked = jobs(fake, lambda job: {"empty": False})
    told = result(await desk.call("photo_select", photo="p1", shape={"kind": "subject"}))
    assert asked[-1]["job"] == {"kind": "subject"}
    assert told["empty"] is False
    people = {"kind": "people", "parts": ["face_skin", "hair"]}
    result(await desk.call("photo_select", photo="p1", shape=people, mode="subtract"))
    assert asked[-1]["job"] == {**people, "mode": "subtract"}
    for given, said in [
        ({"shape": {"kind": "sky"}, "feather": 3}, "feather and antialias are of shapes"),
        ({"shape": {"kind": "lasso"}}, "kind one of"),
    ]:
        refused = await desk.call("photo_select", photo="p1", **given)
        assert refused.error is not None, given
        assert said in refused.text, (given, refused.text)
    assert len(asked) == 2


async def test_content_aware_fill_needs_a_selection_and_removal_a_selection_or_a_point(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    asked = jobs(fake, lambda job: {"layer": "y11"})
    refused = await desk.call("photo_retouch", photo="p2", action="fill")
    assert refused.error is not None
    assert "has nothing selected" in refused.text
    assert asked == []
    told = result(await desk.call("photo_retouch", photo="p1", action="fill", name="Retouch"))
    assert asked[-1]["job"] == {"kind": "fill"}
    assert asked[-1].get("name") == "Retouch"
    assert told["layer"] == "y11"
    result(await desk.call("photo_retouch", photo="p2", action="remove", point=[12, 34]))
    assert asked[-1]["job"] == {"kind": "remove", "point": [12.0, 34.0]}
    refused = await desk.call("photo_retouch", photo="p1", action="fill", point=[1, 2])
    assert refused.error is not None
    assert "point is of remove" in refused.text


ANALYSIS = {
    "photo": "p1",
    "analysed": True,
    "faces": [
        {"id": "f1", "rect": [10, 10, 120, 140], "width": 120.0, "score": 0.98, "subject": True,
         "yaw": 2.0, "pitch": 1.0, "roll": 0.0},
        {"id": "f2", "rect": [300, 20, 60, 70], "width": 60.0, "score": 0.9, "subject": True,
         "yaw": 5.0, "pitch": 0.0, "roll": 1.0},
    ],
    "people": [{"id": "b1", "rect": [0, 0, 300, 400], "score": 0.95, "band": [300.0, 380.0]}],
}  # fmt: skip


async def test_beauty_tells_its_faces_and_one_click_reports_per_face(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    answering(fake, "photo.analysis", lambda params: ANALYSIS)
    told = result(await desk.call("photo_beauty", photo="p1"))
    assert told["analysed"] is True
    first, second = told["faces"]
    assert first["set"] == {
        "beauty.smoothing": 0.35, "beauty.brighten": 0.15, "beauty.eyes": 0.25,
        "beauty.teeth": 0.3, "beauty.blemishes": "red", "reshape.eyes": 0.2, "reshape.face": 0.2,
    }  # fmt: skip
    # Face f2 has its beauty off: only the reshaping is set of it.
    assert second["set"] == {"reshape.eyes": 0.2, "reshape.face": 0.2}
    assert told["beauty"]["smoothing"] == 0.35
    assert "analysis" not in told["beauty"]
    per_face = [{"face": "f1", "items": ["smoothing", "brighten"]}]
    asked = jobs(fake, lambda job: {"layers": ["y5"], "faces": per_face})
    told = result(await desk.call("photo_beauty", photo="p1", action="auto", style="natural"))
    assert asked[-1]["job"] == {"kind": "beauty", "style": "natural", "deform": False}
    assert told["faces"] == per_face
    result(
        await desk.call(
            "photo_beauty", photo="p1", action="auto", style="refined", deform=True, strength=0.5
        )
    )
    assert asked[-1]["job"] == {
        "kind": "beauty",
        "style": "refined",
        "deform": True,
        "strength": 0.5,
    }
    refused = await desk.call("photo_beauty", photo="p1", action="auto")
    assert refused.error is not None
    assert "auto takes style" in refused.text


async def test_skin_smoothing_runs_through_the_existing_beauty_tool_and_reports_its_layer(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    asked = jobs(fake, lambda job: {"layer": "y90"})
    told = result(await desk.call("photo_beauty", photo="p1", action="skin", strength=0.4))
    assert asked[-1]["job"] == {"kind": "skin", "strength": 0.4}
    assert told["layer"] == "y90"
    assert told["photo"] == "p1"
    result(await desk.call("photo_beauty", photo="p1", action="skin"))
    assert asked[-1]["job"] == {"kind": "skin"}
    jobs(fake, lambda job: {}, outcome="failed")
    refused = await desk.call("photo_beauty", photo="p1", action="skin")
    assert refused.error is not None
    assert "a model is missing" in refused.text


async def test_beauty_items_are_set_and_each_face_told_what_changed(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    answering(fake, "photo.analysis", lambda params: ANALYSIS)
    told = result(
        await desk.call("photo_beauty", photo="p1", action="set", beauty={"smoothing": 0.5})
    )
    (op,) = fake.transactions[-1]
    assert (op["op"], op["layer"]) == ("set_layer", "y5")
    assert op["content"] == {**BEAUTY, "smoothing": 0.5, "edited": ["smoothing"]}
    # f2's beauty is off: nothing of it changed.
    assert told["faces"] == [{"face": "f1", "changed": {"beauty.smoothing": [0.35, 0.5]}}]
    # Of one face alone.
    told = result(
        await desk.call(
            "photo_beauty", photo="p1", action="set", beauty={"eyes": 0.5}, faces=["f1"]
        )
    )
    content = fake.transactions[-1][0]["content"]
    assert content["faces"] == [{"face": "f2", "off": True}, {"face": "f1", "eyes": 0.5}]
    assert "edited" not in content
    assert told["faces"] == [{"face": "f1", "changed": {"beauty.eyes": [0.25, 0.5]}}]
    # A face turned off in both layers.
    told = result(await desk.call("photo_beauty", photo="p1", action="set", off=["f1"]))
    beauty, reshape = fake.transactions[-1]
    assert {"face": "f1", "off": True} in beauty["content"]["faces"]
    assert reshape["content"]["faces"] == [{"face": "f1", "off": True}]
    assert told["faces"][0]["face"] == "f1"
    assert told["faces"][0]["changed"]["reshape.eyes"] == [0.2, None]
    for given, said in [
        ({"beauty": {"texture": 0.9}, "faces": ["f1"]}, "is of the whole beauty"),
        ({"beauty": {"glow": 1}}, "not of beauty"),
        ({"style": "natural"}, "style and strength are of auto"),
        ({}, "set takes beauty or reshape items"),
    ]:
        refused = await desk.call("photo_beauty", photo="p1", action="set", **given)
        assert refused.error is not None, given
        assert said in refused.text, (given, refused.text)


async def test_legs_set_write_the_band_of_the_person_from_the_analysis(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    answering(fake, "photo.analysis", lambda params: ANALYSIS)
    told = result(await desk.call("photo_beauty", photo="p1", action="set", reshape={"legs": 0.5}))
    (op,) = fake.transactions[-1]
    assert (op["op"], op["layer"]) == ("set_layer", "y6")
    assert op["content"] == {
        **RESHAPE, "legs": 0.5, "person": "b1", "band": [300.0, 380.0], "edited": ["legs"],
    }  # fmt: skip
    assert told["legs"] == {"person": "b1", "band": [300.0, 380.0]}
    # The protection of the background at its first level is written, at its second not.
    result(await desk.call("photo_beauty", photo="p1", action="set", reshape={"protect": 1}))
    assert fake.transactions[-1][0]["content"]["protect"] == 1
    # A reshape layer that p2 does not have is added doing nothing but the person and the band.
    result(await desk.call("photo_beauty", photo="p2", action="set", reshape={"person": "b1"}))
    (added,) = fake.transactions[-1]
    assert added["op"] == "add_layer"
    assert added["layer"]["content"] == {
        "kind": "reshape", "eyes": 0.0, "face": 0.0, "chin": 0.0, "body": 0.0, "legs": 0.0,
        "person": "b1", "band": [300.0, 380.0],
    }  # fmt: skip
    refused = await desk.call("photo_beauty", photo="p1", action="set", reshape={"person": "b7"})
    assert refused.error is not None
    assert "there is no person b7" in refused.text


async def test_photos_are_exported_by_a_job_of_the_render_queue_into_a_folder_that_may_be_written(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("photo_export", photos=["p1", "p2"], format="png", bits=16))
    folder = desk.work / "out" / "photos"
    assert folder.is_dir()
    (job,) = fake.queue_added[-1]["jobs"]
    assert job["kind"] == "photos"
    assert job["settings"]["photos"] == ["p1", "p2"]
    assert Path(job["settings"]["folder"]) == folder.resolve()
    assert (job["settings"]["format"], job["settings"]["bits"]) == ("png", 16)
    assert "quality" not in job["settings"]
    assert told["status"] == "done"
    fake.queue_hold = True
    told = result(await desk.call("photo_export", photos=["p1"], wait_seconds=0))
    assert told["status"] == "rendering"
    assert "video_render_queue" in told["note"]
    # A folder that the session may not write is refused before anything is queued.
    added = len(fake.queue_added)
    desk.sandbox.set_mode(desk.session, "workspace-write")
    refused = await desk.call("photo_export", photos=["p1"], folder=".git/photos")
    assert refused.error is not None
    assert len(fake.queue_added) == added


async def test_a_photo_is_exported_only_where_its_media_and_its_version_s_may_be_read(
    studio: tuple[Desk, Fake], tmp_path: Path
) -> None:
    desk, fake = studio
    (own,) = fake.project["media"]
    far = str(tmp_path / "far.jpg")
    fake.project["media"].append({**own, "id": "m2", "path": far})
    version = look_in(fake, "p2")
    version["media"] = "m2"
    of_the_version = await desk.call("photo_export", photos=["p2"])
    del version["media"]
    own["path"] = far
    of_the_photo = await desk.call("photo_export", photos=["p2"])
    for refused in (of_the_version, of_the_photo):
        assert refused.error is not None
        assert refused.error.code == "OUTSIDE_WORKING_DIRECTORY"
    assert fake.queue_added == []


async def test_a_look_is_a_picture_that_a_model_takes_asked_again_at_8_bits_and_then_smaller(
    studio: tuple[Desk, Fake], monkeypatch: pytest.MonkeyPatch
) -> None:
    desk, fake = studio
    asked = answering(fake, "photo.look", looks)
    outcome = await desk.call("photo_look", photo="p1")
    told = result(outcome)
    (picture,) = outcome.pictures
    assert picture.media_type == "image/png"
    assert base64.b64decode(picture.data) == png_of(64, 16)
    assert (told["bits"], told["scale"], told["width"]) == (16, 1.0, 64)
    assert told["stats"] == STATS
    assert "asked_again" not in told
    # Too large at 16 bits: asked again at 8.
    monkeypatch.setattr(pictures, "MOST_BYTES", len(png_of(64, 8)))
    asked.clear()
    outcome = await desk.call(
        "photo_look", photo="p1", area={"x": 0, "y": 0, "width": 300, "height": 200}
    )
    told = result(outcome)
    assert [one.get("bits", 16) for one in asked] == [16, 8]
    assert asked[0]["area"] == {"x": 0, "y": 0, "width": 300, "height": 200}
    assert told["bits"] == 8
    assert told["asked_again"][0]["bits"] == 16
    assert base64.b64decode(outcome.pictures[0].data) == png_of(64, 8)
    # Too large at 8 bits too: asked again at half the scale.
    monkeypatch.setattr(pictures, "MOST_BYTES", len(png_of(32, 8)))
    asked.clear()
    told = result(await desk.call("photo_look", photo="p1"))
    assert [one.get("bits", 16) for one in asked] == [16, 8, 8]
    assert asked[2]["scale"] == 0.5
    assert (told["bits"], told["scale"], told["width"]) == (8, 0.5, 32)
    # Never taken: six asks, then how large the last was.
    monkeypatch.setattr(pictures, "MOST_BYTES", 10)
    asked.clear()
    refused = await desk.call("photo_look", photo="p1")
    assert refused.error is not None
    assert refused.error.code == "VIDEO_LOOK"
    assert "larger than a model takes" in refused.text
    assert f"{len(png_of(4, 8))} bytes" in refused.text
    assert len(asked) == photo_tools.MOST_LOOKS == 6
    assert refused.pictures == ()


async def test_a_tool_of_grades_reaches_a_photo_and_an_adjustment_layer_by_their_levels(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    layer = {"level": "layer", "photo": "p1", "layer": "y3"}
    told = result(await desk.call("video_grade_node", grade=layer, action="append"))
    assert fake.transactions[-1] == [{"edit": "append_node", "grade": layer}]
    nodes = look_in(fake, "p1")["layers"][2]["content"]["grade"]["nodes"]
    assert [one["id"] for one in nodes] == ["n7", "n10"]
    assert told["grades"][0]["grade"] == layer
    info = result(await desk.call("video_grade_info", grade=layer))
    assert [one["id"] for one in info["nodes"]] == ["n7", "n10"]
    photo = {"level": "photo", "photo": "p2"}
    result(await desk.call("video_grade_node", grade=photo, action="append"))
    assert [one["id"] for one in look_in(fake, "p2")["grade"]["nodes"]] == ["n11"]
    for target, said in [
        ({"level": "layer", "photo": "p1", "layer": "y4"}, "photo_layers"),
        ({"level": "layer", "photo": "p1", "layer": "y9"}, "has no layer y9"),
        ({"level": "layer", "photo": "p1"}, "a layer grade needs its layer"),
        ({"level": "photo", "photo": "p9"}, "there is no photo p9"),
        ({"level": "photo", "photo": "p1", "clip": "c1"}, "names no clip"),
    ]:
        refused = await desk.call("video_grade_info", grade=target)
        assert refused.error is not None, target
        assert said in refused.text, (target, refused.text)
    # A level that the tools do not take, as the client might be given it: all six are named.
    with pytest.raises(grading.GradeError, match="timeline, photo or layer"):
        grading.target_of({"level": "track"}, fake.project, None)


async def test_the_sandbox_lets_the_photo_tools_reach_the_studio_project(
    ctx: Context, tmp_path: Path
) -> None:
    desk = await desk_of(ctx, tmp_path)
    (desk.work / ".clavilux" / "studio").mkdir(parents=True)
    desk.sandbox.set_mode(desk.session, "workspace-write")
    studio = desk.fs.locate(desk.session, desk.work, ".clavilux/studio")
    settings = desk.fs.locate(desk.session, desk.work, ".clavilux/permissions.yml")

    def access(tool: str, where: Any) -> Access:
        return Access(session=desk.session, cwd=desk.work, where=where, kind="write", tool=tool)

    for tool in PHOTO_TOOLS:
        assert desk.sandbox.restricts(access(tool, studio)) is None, tool
        refused = desk.sandbox.restricts(access(tool, settings))
        assert refused is not None, tool
        assert refused.code == "PROTECTED"


def test_the_tools_of_photos_are_offered_beside_the_video_tools_and_cost_few_characters() -> None:
    tools = {tool.name: tool for tool in photo_tools.tools_of(Videos(Config(), None))}
    assert tuple(tools) == PHOTO_TOOLS
    reading = {name for name, tool in tools.items() if tool.effect == "read"}
    assert reading == {"photo_list", "photo_look"}
    assert all(tool.effect == "write" for name, tool in tools.items() if name not in reading)
    # None is counted among the tools of grades, colour, media or Shot Match.
    prefixes = ("video_grade", "video_color", "video_media", "video_shot")
    assert not any(name.startswith(prefixes) for name in tools)
    beauty = tools["photo_beauty"].schema.description
    assert "only when the user asks" in beauty
    assert "band" in beauty
    assert "per face" in beauty
    assert '"level": "layer"' in tools["photo_list"].schema.description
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
    assert sum(sizes.values()) < PHOTO_TOOLS_MOST
    assert sizes["photo_look"] < LOOK_MOST

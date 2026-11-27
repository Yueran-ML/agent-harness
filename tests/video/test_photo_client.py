"""The client of the engine reaches photos as the agent asks for them, against the fake engine.

The photos and albums of a project by pages, a look at a photo as a PNG of the bits and the scale
asked, selections and the pixels that they copy into a layer, the empty sets that new layers and
masks start from, jobs on photos followed to their end, cancelled by their id or by the wait given
up on, the analysis of the faces and the people of a photo, and the models of inference; each
answer kept as the engine wrote it, and one that the protocol does not say refused
(``PROTOCOL.md``, Photos, Inference).
"""

import asyncio
import base64
import contextlib
import time
from collections.abc import AsyncIterator, Awaitable, Callable
from pathlib import Path
from typing import Any

import pytest

from columbina import pictures
from columbina.video.engine import UNEXPECTED, Engine, EngineError, PhotoJobProgress, PhotoLook
from support import fake_engine
from support.fake_engine import Fake, served

# The bounds of this file that are guesses until it runs, all of them here:
SECONDS = 5.0
"""How long a test waits for what the fake engine tells a moment after it answers (a guess: it
tells the steps of a job 10 ms apart)."""

FAKE = Path(fake_engine.__file__)
GREY = 128 / 255
"""The grey that the fake draws a photo in, as R'G'B' from 0 to 1."""
PIXELS = "ab" * 32
"""The set of the pixel layer ``y21`` of the second version of ``p2``."""
SELECTED = "cd" * 32
"""The selection of the second version of ``p2``."""
NOT_A_PNG: dict[str, Any] = {
    "photo": "p1",
    "version": 0,
    "width": 1,
    "height": 1,
    "area": {"x": 0, "y": 0, "width": 1, "height": 1},
    "scale": 1.0,
    "bits": 8,
    "png": "bm90IGEgUE5H",
    "stats": {
        "min": [0, 0, 0],
        "mean": [0, 0, 0],
        "max": [0, 0, 0],
        "clipped": {"shadows": [0, 0, 0], "highlights": [0, 0, 0]},
    },
}
"""An answer of ``photo.look`` whose base64 holds no PNG: it says ``not a PNG``."""
A_PNG = base64.b64encode(fake_engine.png_of_grey(1, 1, 128)).decode()
"""A PNG of one grey pixel, in base64."""


def still(id: str, path: str, width: int, height: int, rotation: int = 0) -> dict[str, Any]:
    """Media of the project that is a still, ``width`` by ``height`` as it is stored."""
    video = {
        "width": width,
        "height": height,
        "rate": {"num": 25, "den": 1},
        "codec": "mjpeg",
        "bits": 8,
        "rotation": rotation,
        "still": True,
    }
    return {
        "id": id,
        "name": Path(path).name,
        "path": path,
        "bin": None,
        "facts": {"duration": {"ticks": 1, "scale": 25}, "video": video},
    }


def look(**more: Any) -> dict[str, Any]:
    """A version of a photo as a client writes a first one, of no node and the whole picture, with
    what is given."""
    frame = {
        "crop": None,
        "angle": 0.0,
        "turns": 0,
        "flip_horizontal": False,
        "flip_vertical": False,
    }
    links = [{"from": "source", "to": "output", "kind": "rgb", "input": 0}]
    return {"name": "Version 1", "grade": {"nodes": [], "links": links}, "frame": frame, **more}


def photographed(fake: Fake) -> None:
    """Three photos: ``p1`` of ``m1`` (2048 by 1536), rated, picked and labelled; ``p2`` of ``m2``
    (3000 by 2000, turned a quarter by its EXIF) whose current version, its second, is cropped to
    1200 by 800 and has two pixel layers below its grade layer and a selection; and ``p3`` of
    ``m2``, rejected. ``l1`` holds ``p2`` and ``p1``, and ``l2`` inside it holds ``p3``."""
    layers = [
        {"id": "y20", "content": {"kind": "pixel", "pixels": "ef" * 32}},
        {"id": "y21", "name": "Paint", "content": {"kind": "pixel", "pixels": PIXELS}},
        {"id": "grade", "content": {"kind": "grade"}},
    ]
    cropped = {"crop": {"x": 10, "y": 20, "width": 1200, "height": 800}, "angle": 0.0, "turns": 0,
               "flip_horizontal": False, "flip_vertical": False}  # fmt: skip
    second = look(name="Version 2", layers=layers, selection={"mask": SELECTED}, frame=cropped)
    photos = [
        {"id": "p1", "media": "m1", "versions": [look()], "version": 0, "rating": 4,
         "flag": "pick", "label": "teal"},
        {"id": "p2", "media": "m2", "versions": [look(), second], "version": 1, "rating": 0,
         "flag": "none", "label": None},
        {"id": "p3", "media": "m2", "versions": [look()], "version": 0, "rating": 0,
         "flag": "reject", "label": None},
    ]  # fmt: skip
    fake.project.update(
        next_id=30,
        media=[
            still("m1", "/photos/IMG_0001.JPG", 2048, 1536),
            still("m2", "/photos/IMG_0002.HEIC", 3000, 2000, rotation=90),
        ],
        photos=photos,
        albums=[
            {"id": "l1", "name": "Trip", "photos": ["p2", "p1"]},
            {"id": "l2", "name": "Day one", "parent": "l1", "photos": ["p3"]},
        ],
    )


@pytest.fixture
async def studio(tmp_path: Path) -> AsyncIterator[tuple[Engine, Fake]]:
    """The fake engine with the photos of :func:`photographed`, and a client connected to it."""
    async with served(tmp_path / "studio") as fake:
        photographed(fake)
        engine = await Engine.attach(tmp_path / "studio", program=str(FAKE))
        async with engine:
            yield engine, fake


async def until(done: Callable[[], bool], seconds: float = SECONDS) -> None:
    deadline = time.monotonic() + seconds
    while not done():
        assert time.monotonic() < deadline, "it did not happen in time"
        await asyncio.sleep(0.01)


def png_of(said: PhotoLook) -> bytes:
    """The PNG of what ``photo.look`` answered, out of its base64."""
    return base64.b64decode(said["png"], validate=True)


def depth_of(png: bytes) -> int:
    """The bits of a channel of a PNG, as its header says them."""
    return png[24]


# Photos and albums


async def test_the_photos_are_listed_by_pages_with_every_album(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    page = await engine.photos_list()
    assert fake.photo_calls[-1] == ("photos.list", {})
    assert [one["id"] for one in page["photos"]] == ["p1", "p2", "p3"]
    assert (page["total"], page["offset"]) == (3, 0)
    assert page["albums"] == [
        {"id": "l1", "name": "Trip", "photos": ["p2", "p1"]},
        {"id": "l2", "name": "Day one", "parent": "l1", "photos": ["p3"]},
    ]
    first, second, third = page["photos"]
    assert first == {
        "id": "p1",
        "media": "m1",
        "file": "/photos/IMG_0001.JPG",
        "width": 2048,
        "height": 1536,
        "rating": 4,
        "flag": "pick",
        "label": "teal",
        "version": 0,
        "versions": 1,
        "layers": 0,
        "edited": False,
        "selection": False,
    }
    # The current version of p2 is its second: cropped, of two layers but the grade layer, and
    # with a selection.
    assert (second["width"], second["height"]) == (1200, 800)
    assert (second["version"], second["versions"], second["layers"]) == (1, 2, 2)
    assert (second["edited"], second["selection"]) == (True, True)
    # p3 is as its still is shown, turned upright by its EXIF.
    assert (third["width"], third["height"]) == (2000, 3000)
    assert (third["flag"], third["label"]) == ("reject", None)

    # A page of an album, in the order of the album.
    paged = await engine.photos_list(album="l1", offset=1, limit=1)
    assert fake.photo_calls[-1] == ("photos.list", {"album": "l1", "offset": 1, "limit": 1})
    assert [one["id"] for one in paged["photos"]] == ["p1"]
    assert (paged["total"], paged["offset"]) == (2, 1)
    assert paged["albums"] == page["albums"]
    with pytest.raises(EngineError) as missing:
        await engine.photos_list(album="l9")
    assert missing.value.code == -32602
    assert missing.value.data == {"reason": "missing", "album": "l9"}


# Looking at a photo


async def test_a_look_at_a_photo_is_a_png_of_the_bits_and_the_scale_asked(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    whole = await engine.photo_look("p1")
    assert fake.photo_calls[-1] == ("photo.look", {"photo": "p1"})
    # The whole photo, fitted to 1024, at 16 bits a channel.
    assert (whole["photo"], whole["version"], whole["bits"]) == ("p1", 0, 16)
    assert (whole["width"], whole["height"], whole["scale"]) == (1024, 768, 0.5)
    assert whole["area"] == {"x": 0, "y": 0, "width": 2048, "height": 1536}
    png = png_of(whole)
    assert pictures.size_of(png) == (1024, 768)
    assert depth_of(png) == 16
    assert png == fake_engine.png_of_grey(1024, 768, 128, bits=16)
    unclipped = [0.0] * 3
    assert whole["stats"] == {
        "min": [GREY] * 3,
        "mean": [GREY] * 3,
        "max": [GREY] * 3,
        "clipped": {"shadows": unclipped, "highlights": unclipped},
    }

    # A part of another version, at a scale and bits asked: what the agent's tool asks again
    # where a picture is too large for a model.
    area = {"x": 100, "y": 50, "width": 400, "height": 300}
    part = await engine.photo_look("p2", area=area, scale=0.5, bits=8, version=0)
    assert fake.photo_calls[-1] == (
        "photo.look",
        {"photo": "p2", "area": area, "scale": 0.5, "bits": 8, "version": 0},
    )
    assert (part["version"], part["width"], part["height"]) == (0, 200, 150)
    assert (part["scale"], part["bits"], part["area"]) == (0.5, 8, area)
    assert depth_of(png_of(part)) == 8
    assert len(png_of(part)) < len(fake_engine.png_of_grey(200, 150, 128, bits=16))
    with pytest.raises(EngineError) as refused:
        await engine.photo_look("p1", version=3)
    assert refused.value.code == -32602


# Selections


async def test_a_selection_is_one_step_told_with_its_bounds_and_none_where_nothing_changes(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    steps = len(fake.steps)
    rect = {"kind": "rect", "x": 10, "y": 20, "width": 100, "height": 50}
    made = await engine.photo_select("p1", rect)
    assert fake.photo_calls[-1] == ("photo.select", {"photo": "p1", "shape": rect})
    assert made == {"revision": fake.revision, "empty": False, "bounds": [10.0, 20.0, 100.0, 50.0]}
    assert len(fake.steps) == steps + 1
    assert fake.steps[-1].done[0]["op"] == "set_photo_selection"
    # The same again changes nothing, and makes no step.
    again = await engine.photo_select("p1", rect)
    assert again == made
    assert len(fake.steps) == steps + 1

    # Added to, it lies about both; of nothing, it is none.
    ellipse = {"kind": "ellipse", "x": 200, "y": 20, "width": 50, "height": 50}
    grown = await engine.photo_select("p1", ellipse, mode="add", feather=2.0, antialias=False)
    assert fake.photo_calls[-1][1] == {
        "photo": "p1",
        "shape": ellipse,
        "mode": "add",
        "feather": 2.0,
        "antialias": False,
    }
    assert grown["bounds"] == [10.0, 20.0, 240.0, 50.0]
    cleared = await engine.photo_select("p1", {"kind": "none"}, revision=fake.revision)
    assert cleared == {"revision": fake.revision, "empty": True, "bounds": None}
    assert "selection" not in fake.project["photos"][0]["versions"][0]
    assert len(fake.steps) == steps + 3

    # At a revision that the project is no longer at, it is refused, as a shape that is not one.
    with pytest.raises(EngineError) as stale:
        await engine.photo_select("p1", {"kind": "all"}, revision=fake.revision - 1)
    assert stale.value.code == -32001
    assert stale.value.data is not None
    assert stale.value.data["reason"] == "stale_revision"
    with pytest.raises(EngineError) as unread:
        await engine.photo_select("p1", {"kind": "polygon", "points": [[0, 0], [10, 10]]})
    assert (unread.value.code, unread.value.data) == (-32602, {"reason": "shape"})
    assert len(fake.steps) == steps + 3


async def test_the_pixels_selected_are_copied_into_a_layer_that_is_not_added(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    steps = len(fake.steps)
    copied = await engine.photo_selection_copy("p2", layer="y21")
    assert fake.photo_calls[-1] == ("photo.selection.copy", {"photo": "p2", "layer": "y21"})
    assert "revision" not in copied
    assert (copied["layer"]["id"], copied["layer"]["content"]["kind"]) == ("", "pixel")
    assert copied["layer"]["content"]["pixels"] != PIXELS
    assert len(fake.steps) == steps

    # Cut, they are cleared from their layer as one step.
    cut = await engine.photo_selection_copy("p2", layer="y21", cut=True)
    assert fake.photo_calls[-1][1] == {"photo": "p2", "layer": "y21", "cut": True}
    assert cut.get("revision") == fake.revision
    assert len(fake.steps) == steps + 1
    painted = fake.project["photos"][1]["versions"][1]["layers"][1]
    assert painted["id"] == "y21"
    assert painted["content"]["pixels"] not in (PIXELS, cut["layer"]["content"]["pixels"])

    # Merged, they are of all below the grade layer; of a photo with nothing selected, all of it.
    merged = await engine.photo_selection_copy("p2", merged=True)
    assert fake.photo_calls[-1][1] == {"photo": "p2", "merged": True}
    assert merged["layer"]["content"]["pixels"] != copied["layer"]["content"]["pixels"]
    whole = await engine.photo_selection_copy("p1", merged=True)
    assert whole["layer"]["content"]["kind"] == "pixel"
    # A layer that is not there, or is no pixel layer, has nothing to copy.
    with pytest.raises(EngineError) as missing:
        await engine.photo_selection_copy("p2", layer="y99")
    assert missing.value.data == {"reason": "missing", "layer": "y99"}
    with pytest.raises(EngineError) as graded:
        await engine.photo_selection_copy("p2", layer="grade")
    assert (graded.value.code, graded.value.data) == (-32602, {"reason": "layer"})
    assert len(fake.steps) == steps + 1


# The pixel store


async def test_the_empty_set_of_a_new_layer_or_mask_is_of_the_picture_and_of_its_cell(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    pixels = await engine.photo_empty("p1", "rgba16f")
    assert fake.photo_calls[-1] == ("photo.empty", {"photo": "p1", "format": "rgba16f"})
    assert (pixels["width"], pixels["height"], pixels["cell"]) == (2048, 1536, 1)
    assert len(pixels["hash"]) == 64
    # A field, and a freeze mask, have a sample on each corner of cells of 4 pixels.
    field = await engine.photo_empty("p1", "rg16f")
    assert (field["width"], field["height"], field["cell"]) == (513, 385, 4)
    freeze = await engine.photo_empty("p1", "r8", cell=4)
    assert fake.photo_calls[-1][1] == {"photo": "p1", "format": "r8", "cell": 4}
    assert (freeze["width"], freeze["height"], freeze["cell"]) == (513, 385, 4)
    # A mask that shows the whole layer is another set than one that hides it, and one of a
    # size is one set.
    shown = await engine.photo_empty("p1", "r8", fill=255)
    assert fake.photo_calls[-1][1] == {"photo": "p1", "format": "r8", "fill": 255}
    hidden = await engine.photo_empty("p1", "r8")
    assert shown["hash"] != hidden["hash"]
    assert (await engine.photo_empty("p1", "r8"))["hash"] == hidden["hash"]
    assert (await engine.photo_empty("p3", "r8"))["hash"] != hidden["hash"]
    with pytest.raises(EngineError) as filled:
        await engine.photo_empty("p1", "rgba16f", fill=255)
    assert filled.value.code == -32602
    assert filled.value.data == {"reason": "fill"}


# Jobs on photos


async def test_a_job_is_followed_through_its_progress_until_it_is_done(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    told: list[PhotoJobProgress] = []
    steps = len(fake.steps)
    finished = await asyncio.wait_for(
        engine.photo_job(
            "p1", {"kind": "subject", "mode": "add"}, name="Subject", told=told.append
        ),
        SECONDS,
    )
    assert fake.photo_calls[-1] == (
        "photo.job",
        {"photo": "p1", "job": {"kind": "subject", "mode": "add"}, "name": "Subject"},
    )
    assert [(one["stage"], one["share"]) for one in told] == [("queued", 0.0), ("reading", 0.5)]
    job = finished["job"]
    assert {(one["job"], one["photo"], one["kind"]) for one in told} == {(job, "p1", "subject")}
    assert (finished["photo"], finished["kind"], finished["outcome"]) == ("p1", "subject", "done")
    assert finished.get("result") == {"empty": False}
    # A selection by AI is one step, whose revision it tells.
    assert finished.get("revision") == fake.revision
    assert len(fake.steps) == steps + 1
    assert fake.steps[-1].done[0]["op"] == "set_photo_selection"
    # It ended, and what was heard of it was heard by a reader that is closed with it.
    assert engine.photo_jobs == {}
    assert list(engine._readers) == []  # pyright: ignore[reportPrivateUsage]


async def test_a_job_of_each_kind_tells_what_it_made(studio: tuple[Engine, Fake]) -> None:
    engine, fake = studio
    face = {"id": "f1", "rect": [100, 80, 60, 70], "width": 58.0, "score": 0.98, "subject": True,
            "yaw": 0.0, "pitch": 0.0, "roll": 0.0}  # fmt: skip
    fake.analyses["p2"] = {"faces": [face, {**face, "id": "f2", "subject": False}], "people": []}
    merged = await asyncio.wait_for(
        engine.photo_job("p2", {"kind": "merge", "layer": "y21"}), SECONDS
    )
    assert (merged["outcome"], merged.get("result")) == ("done", {"layer": "y20"})
    assert "revision" not in merged
    beautified = await asyncio.wait_for(
        engine.photo_job("p2", {"kind": "beauty", "style": "natural"}), SECONDS
    )
    assert beautified.get("result") == {
        "layers": ["y30"],
        "faces": [{"face": "f1", "items": ["smoothing", "brighten", "eyes", "teeth"]}],
    }
    analysed = await asyncio.wait_for(engine.photo_job("p2", {"kind": "analyze"}), SECONDS)
    result = analysed.get("result")
    assert result is not None
    assert (result["faces"], result["people"]) == (2, 0)
    # What a test says a kind makes is told in place of the fake's own.
    fake.photo_job_results["upright"] = {"transform": {"vertical": 12.5}}
    upright = await asyncio.wait_for(
        engine.photo_job("p1", {"kind": "upright", "mode": "auto"}), SECONDS
    )
    assert upright.get("result") == {"transform": {"vertical": 12.5}}
    assert [one["kind"] for one in fake.photo_job_plans.values()] == [
        "merge",
        "beauty",
        "analyze",
        "upright",
    ]
    # A kind that is none of the protocol is refused, and nothing is run.
    with pytest.raises(EngineError) as unknown:
        await engine.photo_job("p1", {"kind": "sharpen"})
    assert unknown.value.code == -32602
    assert unknown.value.data == {"reason": "job_kind", "kind": "sharpen"}
    assert len(fake.photo_job_plans) == 4


async def test_a_job_that_fails_is_returned_with_why_and_nothing_is_applied(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    fake.photo_job_failure = {
        "reason": "model",
        "message": "BiRefNet lite is not installed",
        "result": {"model": "birefnet_lite"},
    }
    steps = len(fake.steps)
    failed = await asyncio.wait_for(engine.photo_job("p1", {"kind": "subject"}), SECONDS)
    assert (failed["outcome"], failed.get("reason"), failed.get("revision")) == (
        "failed",
        "model",
        None,
    )
    assert failed.get("message") == "BiRefNet lite is not installed"
    assert failed.get("result") == {"model": "birefnet_lite"}
    assert len(fake.steps) == steps
    assert engine.photo_jobs == {}


async def test_a_wait_given_up_on_cancels_the_job_and_nothing_is_applied(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    fake.photo_job_hold = True
    steps = len(fake.steps)
    told: list[PhotoJobProgress] = []
    waiting = asyncio.create_task(engine.photo_job("p1", {"kind": "sky"}, told=told.append))
    await until(lambda: len(told) == 2)
    job = told[0]["job"]
    # While it runs, the client knows it by what it told last.
    assert list(engine.photo_jobs) == [job]
    assert engine.photo_jobs[job]["stage"] == "reading"
    waiting.cancel()
    with pytest.raises(asyncio.CancelledError):
        await waiting
    await until(lambda: fake.jobs[job] == "cancelled")
    assert ("photo.job.cancel", {"job": job}) in fake.photo_calls
    assert len(fake.steps) == steps
    # The engine tells that it ended cancelled, and the client knows it no more.
    await until(lambda: engine.photo_jobs == {})


async def test_a_job_cancelled_by_its_id_ends_cancelled_for_whoever_waits_on_it(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    fake.photo_job_hold = True
    told: list[PhotoJobProgress] = []
    points = {"kind": "object", "points": [[100.0, 200.0]]}
    waiting = asyncio.create_task(engine.photo_job("p1", points, told=told.append))
    await until(lambda: len(told) == 2)
    job = told[0]["job"]
    await engine.photo_job_cancel(job)
    ended = await asyncio.wait_for(waiting, SECONDS)
    assert (ended["job"], ended["outcome"], ended.get("reason")) == (job, "cancelled", "cancelled")
    assert "revision" not in ended
    assert "result" not in ended
    # A job that ended is not cancelled again, and one that never was is refused.
    await engine.photo_job_cancel(job)
    assert fake.jobs[job] == "cancelled"
    with pytest.raises(EngineError) as unknown:
        await engine.photo_job_cancel("pj99")
    assert unknown.value.data == {"reason": "missing", "job": "pj99"}


async def test_a_job_given_up_on_before_it_is_named_is_cancelled(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    fake.photo_job_hold = True
    # Its answer is held until another request comes.
    fake.hold = 2
    waiting = asyncio.create_task(engine.photo_job("p1", {"kind": "fill"}))
    await until(lambda: "photo.job" in fake.asked)
    waiting.cancel()
    with contextlib.suppress(EngineError):
        await engine.photo_analysis("p9")
    with pytest.raises(asyncio.CancelledError):
        await waiting
    await until(lambda: fake.jobs.get("pj1") == "cancelled")
    assert ("photo.job.cancel", {"job": "pj1"}) in fake.photo_calls


async def test_a_request_read_in_another_session_is_refused_before_it_is_sent(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    other = engine.session + 1
    asked = len(fake.asked)
    calls: list[Callable[[], Awaitable[object]]] = [
        lambda: engine.photo_select("p1", {"kind": "all"}, revision=0, session=other),
        lambda: engine.photo_selection_copy("p2", layer="y21", revision=0, session=other),
        lambda: engine.photo_job("p1", {"kind": "subject"}, revision=0, session=other),
    ]
    for call in calls:
        with pytest.raises(EngineError) as stale:
            await call()
        assert stale.value.code == -32001
        assert stale.value.data == {"reason": "stale_revision", "session": engine.session}
    assert len(fake.asked) == asked


# Analyses and models


async def test_the_analysis_of_a_photo_is_read_as_it_is_kept_and_none_is_made(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    none = await engine.photo_analysis("p1")
    assert fake.photo_calls[-1] == ("photo.analysis", {"photo": "p1"})
    assert none == {"photo": "p1", "analysed": False, "faces": [], "people": []}
    planted: dict[str, Any] = {
        "faces": [
            {"id": "f1", "rect": [100, 80, 60, 70], "width": 58.5, "score": 0.98,
             "subject": True, "yaw": -4.0, "pitch": 2.5, "roll": 0.5}
        ],
        "people": [
            {"id": "b1", "rect": [40, 60, 300, 700], "score": 0.9, "band": [420.0, 690.0]},
            {"id": "b2", "rect": [500, 60, 100, 300], "score": 0.6},
        ],
        "reshape": {"bent": 2, "legs_faces": 1},
    }  # fmt: skip
    fake.analyses["p2"] = planted
    told = await engine.photo_analysis("p2")
    assert told == {"photo": "p2", "analysed": True, **planted}
    assert told["people"][0].get("band") == [420.0, 690.0]
    assert told.get("reshape") == {"bent": 2, "legs_faces": 1}
    with pytest.raises(EngineError) as missing:
        await engine.photo_analysis("p9")
    assert missing.value.data == {"reason": "missing", "photo": "p9"}


async def test_the_models_of_inference_are_read_with_how_each_stands_here(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    models = await engine.ai_models()
    assert fake.photo_calls[-1] == ("ai.models", {})
    runtime = models["runtime"]
    assert (runtime["available"], runtime["device"], runtime["wanted"]) == (False, "cpu", "cpu")
    assert (runtime.get("problem"), runtime.get("detail")) == (
        "no_runtime",
        "there is no onnxruntime.dll beside the engine",
    )
    assert (runtime["loaded"], runtime["cpu"], runtime["memory"]) == (None, None, {"models": 0})
    assert runtime["gpu"] == {"installed": False, "version": "1.24.4"}
    assert [one["id"] for one in models["runtimes"]] == ["onnxruntime-directml"]
    assert [one["id"] for one in models["models"]] == ["birefnet_lite", "migan"]
    subject, remove = models["models"]
    assert (subject["state"], subject["loaded"], subject.get("purpose")) == (
        "unpinned",
        False,
        ["subject"],
    )
    assert (subject["licence"], subject.get("memory")) == ("Apache-2.0", 2 << 30)
    assert [one.get("role") for one in subject["files"]] == [None, "licence"]
    assert (remove.get("purpose"), remove.get("licence_missing")) == (["remove"], None)
    # A model taken in by hand is told where its licence is not with it.
    fake.ai["models"][1].update(state="imported", licence_missing=True)
    taken = (await engine.ai_models())["models"][1]
    assert (taken["state"], taken.get("licence_missing")) == ("imported", True)
    # The registry leaves out the purpose of a model that no job needs: it is read all the same.
    del fake.ai["models"][0]["purpose"]
    assert "purpose" not in (await engine.ai_models())["models"][0]


# What the protocol does not say


async def test_an_answer_that_the_protocol_does_not_say_is_refused_as_unexpected(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    cases: list[tuple[str, dict[str, Any], Callable[[], Awaitable[object]]]] = [
        (
            "photos.list",
            {"albums": [], "photos": [{"id": "p1"}], "total": 1, "offset": 0},
            lambda: engine.photos_list(),
        ),
        ("photo.look", NOT_A_PNG, lambda: engine.photo_look("p1")),
        (
            "photo.look",
            {**NOT_A_PNG, "png": A_PNG, "area": {"x": 0.5, "y": 0, "width": 1, "height": 1}},
            lambda: engine.photo_look("p1"),
        ),
        (
            "photo.select",
            {"revision": 1, "empty": "no", "bounds": None},
            lambda: engine.photo_select("p1", {"kind": "all"}),
        ),
        (
            "photo.selection.copy",
            {"layer": {"id": "", "content": {"kind": "adjust"}}},
            lambda: engine.photo_selection_copy("p2", merged=True),
        ),
        (
            "photo.empty",
            {"hash": "AB" * 32, "width": 1, "height": 1, "cell": 1},
            lambda: engine.photo_empty("p1", "r8"),
        ),
        (
            "photo.analysis",
            {"photo": "p1", "analysed": True, "faces": [{"id": "f1"}], "people": []},
            lambda: engine.photo_analysis("p1"),
        ),
        (
            "ai.models",
            {"runtime": {"available": True, "device": "tpu", "wanted": "cpu"}, "runtimes": []},
            lambda: engine.ai_models(),
        ),
    ]
    for method, said, call in cases:
        fake.results[method] = said
        with pytest.raises(EngineError) as odd:
            await call()
        assert odd.value.code == UNEXPECTED, method
        del fake.results[method]

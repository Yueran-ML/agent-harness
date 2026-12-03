"""The agent exchanges a timeline with other editors (``video_exchange``).

An export is written only where the session may write, an import reads only what it may read,
its media included; what a file does not carry is told in short; and what is wrong with what
was asked is said before the engine is asked anything.
"""

import re
from collections.abc import AsyncIterator
from pathlib import Path
from typing import Any, cast

import pytest

from columbina.fs import Access
from columbina.kernel import Context
from columbina.video import Config, Videos, exchange, tools_of
from support.desk import Desk
from support.fake_engine import Fake, served
from support.studio import clip_of, timeline_of, track_of
from support.studio_tools import desk_of, result

# The studio's own platforms are tested in tests/video/test_platform.py.
pytestmark = pytest.mark.usefixtures("studio_here")

ROOT = Path(__file__).resolve().parents[2]


@pytest.fixture
async def studio(ctx: Context, tmp_path: Path) -> AsyncIterator[tuple[Desk, Fake]]:
    desk = await desk_of(ctx, tmp_path)
    async with served(desk.work / ".columbina" / "studio") as fake:
        yield desk, fake


def note(kind: str, place: dict[str, Any], reason: str = "why") -> dict[str, Any]:
    return {"kind": kind, "place": place, "reason": reason}


async def seed(desk: Desk, fake: Fake) -> str:
    """The timeline ``Cut``: on ``V1`` a graded clip and a plain one, on ``A1`` a clip of sound."""
    (desk.work / "talk.mp4").write_bytes(b"fake media")
    media = result(await desk.call("video_import", paths=["talk.mp4"]))["added"][0]
    graded = clip_of("c20", 0, 50, media=media)
    graded["grade"] = {"nodes": [{"id": "n1"}], "links": []}
    plain = clip_of("c21", 50, 25, media=media)
    fake.project["timelines"] = [
        timeline_of(
            track_of("V1", [graded, plain], kind="video"),
            track_of("A1", [clip_of("c22", 0, 50, media=media)]),
        )
    ]
    return media


def edl(title: str, *files: Path, cdls: int = 0) -> str:
    """A list as the fake engine reads one: its title, the files of its media, and CDLs."""
    lines = [f"TITLE: {title}", *(f"* SOURCE FILE: {file}" for file in files)]
    lines += ["*ASC_SOP (1 1 1)(0 0 0)(1 1 1)"] * cdls
    return "\n".join(lines) + "\n"


def test_the_formats_are_those_of_the_engine_and_of_the_desktop() -> None:
    written = exchange._WRITTEN  # pyright: ignore[reportPrivateUsage]
    read = exchange._READ  # pyright: ignore[reportPrivateUsage]
    server = (ROOT / "engine/crates/server/src/session/interchange.rs").read_text(encoding="utf-8")
    takes = {
        name: re.search(rf'const {name}: &str = r#"(.*?)"#;', server)
        for name in ("EXPORT_TAKES", "IMPORT_TAKES")
    }
    exported = cast("re.Match[str]", takes["EXPORT_TAKES"]).group(1)
    imported = cast("re.Match[str]", takes["IMPORT_TAKES"]).group(1)
    assert set(re.findall(r'"([a-z_]+)"', exported.split('"format":')[1].split(",")[0])) == set(
        written
    )
    assert set(re.findall(r'"([a-z_]+)"', imported.split('"format"?:')[1].split(",")[0])) == set(
        read
    )
    # Save As of the desktop gives each format the same ending.
    shell = (ROOT / "desktop/electron/main.cjs").read_text(encoding="utf-8")
    assert dict(re.findall(r"(\w+): \{ ending: '(\w+)'", shell)) == written
    assert [exchange.ending_of(one) for one in ("marker_edl", "marker_csv")] == ["edl", "csv"]
    # What a file is written as: the format that is named, else what its ending says, else OTIO.
    assert exchange.written_as(None, None) == "otio"
    assert exchange.written_as(None, Path("cuts/Reel.EDL")) == "edl"
    assert exchange.written_as(None, Path("markers.csv")) == "marker_csv"
    assert exchange.written_as("marker_edl", Path("markers.edl")) == "marker_edl"
    assert exchange.written_as("ccc", Path("grades.xml")) == "ccc"
    with pytest.raises(exchange.ExchangeError, match="otioz is read and not written"):
        exchange.written_as("otioz", Path("cut.otioz"))
    with pytest.raises(exchange.ExchangeError, match=r"cut\.txt does not say what to write"):
        exchange.written_as(None, Path("cut.txt"))
    # What a file is read as is the engine's to say, but for an .xml.
    assert exchange.read_as(None, Path("cut.otio")) is None
    assert exchange.read_as(None, Path("Info.fcpxmld")) is None
    assert exchange.read_as(None, Path("Cut.XML")) == "fcpxml"
    assert exchange.read_as("edl", Path("cut.txt")) == "edl"
    with pytest.raises(exchange.ExchangeError, match="marker_csv is written and not read"):
        exchange.read_as("marker_csv", Path("markers.csv"))


def test_notes_are_told_in_short_by_their_kind() -> None:
    notes = [
        note("transition", {"track": "V1", "item": "x1"}, "a wipe is put as a dissolve"),
        note("grade", {"track": "V1", "item": "c1"}),
        *(note("transition", {"track": "V1", "item": f"x{at}"}) for at in range(2, 6)),
        note("mixer", {"timeline": True}),
        note("track_sound", {"track": "A2"}),
        note("offline", {"media": "m4"}),
        "no note",
    ]
    told = exchange.told(notes)
    assert told["count"] == 9
    assert list(told["kinds"]) == ["transition", "grade", "mixer", "track_sound", "offline"]
    assert told["kinds"]["transition"] == {
        "count": 5,
        "first": [
            {"at": "V1/x1", "why": "a wipe is put as a dissolve"},
            {"at": "V1/x2", "why": "why"},
            {"at": "V1/x3", "why": "why"},
        ],
    }
    assert told["kinds"]["mixer"] == {"count": 1, "first": [{"at": "timeline", "why": "why"}]}
    assert told["kinds"]["track_sound"]["first"][0]["at"] == "A2"
    assert told["kinds"]["offline"]["first"][0]["at"] == "media m4"
    assert exchange.told(notes, first=1)["kinds"]["transition"]["first"] == [
        {"at": "V1/x1", "why": "a wipe is put as a dissolve"}
    ]
    assert exchange.told(None) == {"count": 0, "kinds": {}}
    assert exchange.place_text("nowhere") == "timeline"


async def test_an_export_is_written_where_asked_and_tells_what_it_does_not_carry(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seed(desk, fake)
    steps = len(fake.steps)
    fake.exchange_notes = [
        *(note("transition", {"track": "V1", "item": f"x{at}"}) for at in range(4)),
        note("marker", {"timeline": True}, "the markers are written apart"),
    ]
    fake.exchange_beyond = [note("grade", {"track": "V1", "item": "c20"}, "kept by the project")]
    # Where nothing is named: the whole timeline as OTIO, under out/, by the name of the timeline.
    told = result(await desk.call("video_exchange", action="export"))
    file = desk.work / "out/Cut.otio"
    assert Path(told["path"]) == file
    assert (told["format"], told["timeline"]) == ("otio", "t1")
    assert file.read_text(encoding="utf-8").startswith("TITLE: Cut\n* SOURCE FILE: ")
    assert told["not_carried"]["count"] == 5
    assert told["not_carried"]["kinds"]["transition"]["count"] == 4
    assert len(told["not_carried"]["kinds"]["transition"]["first"]) == exchange.FIRST
    assert told["not_carried"]["kinds"]["marker"]["first"] == [
        {"at": "timeline", "why": "the markers are written apart"}
    ]
    assert told["project_only"] == {
        "count": 1,
        "kinds": {"grade": {"count": 1, "first": [{"at": "V1/c20", "why": "kept by the project"}]}},
    }
    assert "luts" not in told
    method, asked = fake.exchanged[-1]
    assert method == "timeline.export"
    assert Path(asked.pop("path")) == file
    assert asked == {"timeline": "t1", "format": "otio"}
    # Nothing of the project changes.
    assert len(fake.steps) == steps
    # A file that is there is written over only where that is asked for.
    refused = await desk.call("video_exchange", action="export")
    assert refused.error is not None
    assert refused.error.code == "VIDEO_EXISTS"
    result(await desk.call("video_exchange", action="export", replace=True))
    assert fake.exchanged[-1][1]["replace"] is True


async def test_an_edl_takes_its_track_and_its_cdls_and_the_luts_of_its_clips_go_beside_it(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seed(desk, fake)
    told = result(
        await desk.call(
            "video_exchange",
            action="export",
            path="cuts/reel.edl",
            track="V1",
            cdl="comments",
            luts="cuts/luts",
        )
    )
    folder = desk.work / "cuts/luts"
    assert Path(told["path"]) == desk.work / "cuts/reel.edl"
    assert told["format"] == "edl"
    # The cube of the one clip of the track that is graded, in a folder that was made for it.
    assert Path(told["luts"].pop("folder")) == folder
    assert told["luts"] == {"count": 1, "first": ["Cut.c20.cube"]}
    assert [one.name for one in folder.iterdir()] == ["Cut.c20.cube"]
    asked = fake.exchanged[-1][1]
    assert Path(asked.pop("path")) == desk.work / "cuts/reel.edl"
    assert Path(asked.pop("luts")["folder"]) == folder
    assert asked == {"timeline": "t1", "format": "edl", "track": "V1", "cdl": "comments"}
    # A list of markers is named by its ending, or in so many words; it has nothing of the
    # project that no format exchanges to tell.
    listed = result(await desk.call("video_exchange", action="export", path="cuts/markers.csv"))
    assert listed["format"] == "marker_csv"
    assert "project_only" not in listed
    named = result(
        await desk.call(
            "video_exchange", action="export", path="cuts/markers.edl", format="marker_edl"
        )
    )
    assert named["format"] == "marker_edl"
    assert [one[1]["format"] for one in fake.exchanged[-2:]] == ["marker_csv", "marker_edl"]
    # What the engine refuses keeps its reason: a track that is not one of picture.
    refused = await desk.call("video_exchange", action="export", path="cuts/sound.edl", track="A1")
    assert refused.error is not None
    assert refused.error.code == "VIDEO_EDL"


async def test_replace_writes_over_the_file_alone_and_replace_luts_over_the_cubes(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    await seed(desk, fake)
    result(await desk.call("video_exchange", action="export", path="cuts/a.otio", luts="looks"))
    cube = desk.work / "looks/Cut.c20.cube"
    cube.write_text("a LUT of the user", encoding="utf-8")
    # The replace of the export does not reach the cube that is there: the engine names it, and
    # neither it nor the file is written.
    (desk.work / "cuts/a.otio").write_text("what was there", encoding="utf-8")
    refused = await desk.call(
        "video_exchange", action="export", path="cuts/a.otio", luts="looks", replace=True
    )
    assert refused.error is not None
    assert refused.error.code == "VIDEO_LUTS_EXIST", refused.text
    assert "luts" in fake.exchanged[-1][1]
    assert "replace" not in fake.exchanged[-1][1]["luts"]
    assert cube.read_text(encoding="utf-8") == "a LUT of the user"
    assert (desk.work / "cuts/a.otio").read_text(encoding="utf-8") == "what was there"
    # replace_luts asks for it, and only then is the cube written over.
    told = result(
        await desk.call(
            "video_exchange",
            action="export",
            path="cuts/a.otio",
            luts="looks",
            replace=True,
            replace_luts=True,
        )
    )
    assert told["luts"]["first"] == ["Cut.c20.cube"]
    assert fake.exchanged[-1][1]["luts"]["replace"] is True
    assert cube.read_text(encoding="utf-8").startswith("LUT_3D_SIZE 33")
    # It is of the cubes of luts alone, and of no import.
    asked = len(fake.exchanged)
    for wrong, said in [
        ({"action": "export", "replace_luts": True}, "name luts too"),
        ({"action": "import", "path": "cut.xml", "replace_luts": True}, "replace_luts: of an"),
    ]:
        failed = await desk.call("video_exchange", **wrong)
        assert failed.error is not None, wrong
        assert failed.error.code == "VIDEO_EXCHANGE", failed.text
        assert said in failed.text, failed.text
    assert len(fake.exchanged) == asked


async def test_what_is_wrong_with_an_export_is_said_before_the_engine_is_asked(
    studio: tuple[Desk, Fake], tmp_path: Path
) -> None:
    desk, fake = studio
    await seed(desk, fake)
    for wrong, said in [
        ({"cdl": "comments"}, "goes into an EDL"),
        ({"path": "cut.edl", "cdl": "apply"}, "goes into an EDL"),
        ({"format": "otioz"}, "read and not written"),
        ({"path": "cut.txt"}, "does not say what to write"),
        ({"name": "Reel 2"}, "name: of an import, not of an export"),
        ({"rate": {"num": 25, "den": 1}, "start": 0}, "rate, start: of an import"),
    ]:
        failed = await desk.call("video_exchange", action="export", **wrong)
        assert failed.error is not None, wrong
        assert failed.error.code == "VIDEO_EXCHANGE", failed.text
        assert said in failed.text, failed.text
    # Neither the file nor the folder of the LUTs is outside what the session may write.
    for outside in ({"path": str(tmp_path / "elsewhere.otio")}, {"luts": str(tmp_path / "luts")}):
        failed = await desk.call("video_exchange", action="export", **outside)
        assert failed.error is not None
        assert failed.error.code == "OUTSIDE_WORKING_DIRECTORY"
    assert fake.exchanged == []
    assert not (tmp_path / "luts").exists()


async def test_an_import_adds_the_timeline_and_its_media_as_one_step_and_tells_what_it_left(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    there, gone = desk.work / "b.mp4", desk.work / "gone.mp4"
    there.write_bytes(b"fake media")
    (desk.work / "cuts").mkdir()
    (desk.work / "cuts/reel.edl").write_text(edl("Reel", there, gone, cdls=2), encoding="utf-8")
    fake.exchange_notes = [note("transition", {"track": "V1", "item": "x1"}, "a wipe")]
    told = result(
        await desk.call(
            "video_exchange",
            action="import",
            path="cuts/reel.edl",
            name="Reel 2",
            rate={"num": 30000, "den": 1001},
            start=107892,
            cdl="apply",
        )
    )
    [timeline] = fake.project["timelines"]
    assert told["timeline"] == timeline["id"]
    assert told["name"] == "Reel 2"
    assert (timeline["name"], timeline["rate"]) == ("Reel 2", {"num": 30000, "den": 1001})
    assert timeline["start_timecode"]["frame"] == 107892
    assert told["revision"] == fake.revision
    assert told["not_carried"] == {
        "count": 1,
        "kinds": {"transition": {"count": 1, "first": [{"at": "V1/x1", "why": "a wipe"}]}},
    }
    assert told["offline"] == {"count": 1, "first": [{"name": "gone.mp4", "file": str(gone)}]}
    assert told["left_out"] == {
        "count": 1,
        "first": [{"track": "V1", "at": 0, "name": "gone.mp4"}],
    }
    assert told["cdls"] == {"count": 2, "applied": True}
    # The file that is there is media of the project now; the import was one step.
    assert [Path(one["path"]) for one in fake.project["media"]] == [there]
    assert len(fake.steps) == 1
    # The engine was asked first what the file would bring, then to bring it.
    (first, dry), (second, real) = fake.exchanged
    assert (first, second) == ("timeline.import", "timeline.import")
    assert Path(dry.pop("path")) == Path(real.pop("path")) == desk.work / "cuts/reel.edl"
    asked = {"name": "Reel 2", "rate": {"num": 30000, "den": 1001}, "start": 107892}
    assert dry == {**asked, "dry": True}
    assert real == {**asked, "cdl": "apply"}
    result(await desk.call("video_undo"))
    assert (fake.project["timelines"], fake.project["media"]) == ([], [])


async def test_an_import_reads_no_media_that_the_session_may_not_read(
    studio: tuple[Desk, Fake], tmp_path: Path
) -> None:
    desk, fake = studio
    secret = tmp_path / "elsewhere.mp4"
    secret.write_bytes(b"not for the session")
    inside = desk.work / "b.mp4"
    inside.write_bytes(b"fake media")
    file = desk.work / "reel.otio"
    # A file of the timeline that is outside is not read at all.
    (tmp_path / "outside.otio").write_text(edl("Outside"), encoding="utf-8")
    failed = await desk.call("video_exchange", action="import", path=str(tmp_path / "outside.otio"))
    assert failed.error is not None
    assert failed.error.code == "OUTSIDE_WORKING_DIRECTORY"
    assert fake.exchanged == []
    # Media that the file names outside is asked about, and nothing is imported.
    file.write_text(edl("Reel", inside, secret), encoding="utf-8")
    failed = await desk.call("video_exchange", action="import", path="reel.otio")
    assert failed.error is not None
    assert failed.error.code == "OUTSIDE_WORKING_DIRECTORY"
    assert [asked.get("dry") for _, asked in fake.exchanged] == [True]
    assert (fake.steps, fake.project["media"]) == ([], [])
    # A file that names other media once it was asked about: what came in is taken back.
    file.write_text(edl("Reel", inside), encoding="utf-8")

    def changed() -> None:
        file.write_text(edl("Reel", inside, secret), encoding="utf-8")

    fake.then["timeline.import"] = changed
    failed = await desk.call("video_exchange", action="import", path="reel.otio")
    assert failed.error is not None
    assert failed.error.code == "OUTSIDE_WORKING_DIRECTORY"
    assert fake.asked[-1] == "history.undo"
    assert (fake.project["timelines"], fake.project["media"]) == ([], [])


async def test_what_is_wrong_with_an_import_is_said(studio: tuple[Desk, Fake]) -> None:
    desk, fake = studio
    (desk.work / "cut.xml").write_text(edl("Cut"), encoding="utf-8")
    (desk.work / "empty.edl").write_text("nothing\n", encoding="utf-8")
    for wrong, said in [
        ({}, "an import takes path"),
        ({"path": "cut.xml", "luts": "luts"}, "luts: of an export, not of an import"),
        ({"path": "cut.xml", "track": "V1", "replace": True}, "track, replace: of an export"),
        ({"path": "cut.xml", "cdl": "comments"}, 'cdl of an import is "apply"'),
        ({"path": "cut.xml", "format": "marker_csv"}, "written and not read"),
    ]:
        failed = await desk.call("video_exchange", action="import", **wrong)
        assert failed.error is not None, wrong
        assert failed.error.code == "VIDEO_EXCHANGE", failed.text
        assert said in failed.text, failed.text
    assert fake.exchanged == []
    # An .xml is said to be FCPXML, which the engine does not read from its name.
    result(await desk.call("video_exchange", action="import", path="cut.xml"))
    assert [asked["format"] for _, asked in fake.exchanged] == ["fcpxml", "fcpxml"]
    # What the engine refuses keeps its reason.
    refused = await desk.call("video_exchange", action="import", path="empty.edl")
    assert refused.error is not None
    assert refused.error.code == "VIDEO_NOT_A_TIMELINE"


async def test_the_tool_reaches_the_studio_and_says_what_it_does(studio: tuple[Desk, Fake]) -> None:
    desk, _fake = studio
    where = desk.fs.locate(desk.session, desk.work, ".columbina/studio")
    access = Access(
        session=desk.session, cwd=desk.work, where=where, kind="write", tool="video_exchange"
    )
    assert desk.sandbox.restricts(access) is None
    tool = {one.name: one for one in tools_of(Videos(Config(), None))}["video_exchange"]
    for word in ("otio", "fcpxml", "edl", "marker_csv", "ccc", ".otioz", "not carried", "undo"):
        assert word in tool.schema.description, word
    properties = cast("dict[str, Any]", tool.schema.parameters["properties"])
    assert {"action", "path", "format", "track", "cdl", "luts", "name", "rate", "start"} <= set(
        properties
    )
    assert properties["action"]["enum"] == ["export", "import"]
    assert properties["cdl"]["enum"] == ["comments", "reference", "apply"]
    # A field that may be left out is not told twice.
    assert "anyOf" not in properties["path"]

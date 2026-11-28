"""The operations on photos, their versions and their albums (schema 6) are written as the engine
reads them: each is one of the protocol, with the fields that its row names, and a photo written
here is one as the engine writes a new one."""

import json
import re
from pathlib import Path
from typing import Any, get_args

import pytest

from columbina.video import edits, grading

ROOT = Path(__file__).resolve().parents[2]
PROTOCOL = (ROOT / "engine" / "PROTOCOL.md").read_text(encoding="utf-8")
EXAMPLES = ROOT / "engine" / "crates" / "model" / "tests" / "data" / "ops-examples.json"


def _rows_of_operations() -> dict[str, str]:
    """The rows of the tables of operations of the protocol: each name, and its cell of fields."""
    rows: dict[str, str] = {}
    lines = PROTOCOL.splitlines()
    for at, line in enumerate(lines):
        if not re.match(r"^\| op \| fields( \| inverse)? \|$", line.strip()):
            continue
        for row in lines[at + 2 :]:
            if not row.startswith("|"):
                break
            cells = [cell.strip() for cell in re.split(r"(?<!\\)\|", row.strip()[1:-1])]
            for name in re.findall(r"`([^`]+)`", cells[0]):
                rows[name] = cells[1]
    return rows


def _fields_of(row: str) -> set[str]:
    """The fields that a row names: `` `index?` ``, `` `photos: [id, ...]` ``."""
    return {re.split(r"[?: ]", quote, maxsplit=1)[0] for quote in re.findall(r"`([^`]+)`", row)}


def _written() -> list[dict[str, Any]]:
    """One of each operation on photos and albums, as the builders write them."""
    return [
        edits.add_photos(["m1", "m2"], album="l3", at=0, names=["$a", "$b"]),
        edits.remove_photos(["p1"]),
        edits.set_photos(["p1", "p2"], rating=3, flag="pick", label=None),
        edits.set_photo_frame("p1", crop=(0, 10, 300, 200), angle=2.5, turns=1),
        edits.set_photo_lens("p1", edits.photo_lens(profile="none", rotate=1.5)),
        edits.add_version("p1", look=edits.new_look("Warm"), index=0),
        edits.remove_version("p1", 1),
        edits.rename_version("p1", 0, "Final"),
        edits.set_version("p1", 1, name="Edit", media="m4", live_video=None),
        edits.set_version("p1", 0, preset=None),
        edits.set_photos(
            ["p1"],
            keywords=["Lake"],
            title="Geneva",
            caption="Dusk",
            time=edits.taken(1_700_000_000, 60),
            place=edits.location(46.2, 6.15),
            live_video="m3",
        ),
        edits.choose_version("p1", 1),
        edits.set_photo_raw("p1", {"white_balance": "custom", "temperature": 4300.0}),
        edits.add_album("Trip", photos=["p1"], parent="l2", id="$t", index=0),
        edits.remove_album("l3"),
        edits.set_album("l3", name="Picks", photos=["p2", "p1"]),
        edits.move_album("l3", 0, parent="l4"),
        edits.put_photos("l3", ["p1"], at=1),
        edits.take_photos("l3", ["p1"]),
        edits.move_photos("l3", ["p1"], 0),
        edits.add_layer("p1", edits.pixel_layer("a" * 64), index=0),
        edits.remove_layer("p1", "y20"),
        edits.set_layer("p1", "y20", opacity=0.5, mask=None),
        edits.move_layer("p1", "y20", 1),
        edits.set_photo_selection("p1", "b" * 64),
        edits.set_photo_effects("p1", {"grain": {"amount": 0.2, "size": 0.25, "roughness": 0.5}}),
    ]


def test_every_operation_on_photos_is_of_the_protocol_with_the_fields_of_its_row() -> None:
    rows = _rows_of_operations()
    written = _written()
    assert len({one["op"] for one in written}) == 23
    wrong: list[str] = []
    for one in written:
        name = one["op"]
        assert name in rows, name
        taken = _fields_of(rows[name]) | {"op"}
        wrong += [f"{name}: {key}" for key in one if key not in taken]
    assert wrong == []
    # The settings of a photo that `set_photos` takes are those of its row.
    assert (
        "{id, rating?, flag?, label?, keywords?, title?, caption?, time?, place?, live_video?}"
        in rows["set_photos"]
    )


def test_how_a_version_develops_its_camera_raw_is_set_whole_as_the_engine_reads_it() -> None:
    assert edits.set_photo_raw("p1", {"exposure": 1.0, "highlight_recovery": True}) == {
        "op": "set_photo_raw",
        "photo": "p1",
        "raw": {"exposure": 1.0, "highlight_recovery": True},
    }
    assert edits.set_photo_raw("p1", None) == {"op": "set_photo_raw", "photo": "p1", "raw": None}
    # As the engine applies it, in its examples: on the current version, taken back to none.
    examples = json.loads(EXAMPLES.read_text(encoding="utf-8"))
    example = next(one for one in examples if one["op"]["op"] == "set_photo_raw")
    written = edits.set_photo_raw(example["op"]["photo"], example["op"]["raw"])
    assert written == example["op"]
    assert example["inverse"] == edits.set_photo_raw(example["op"]["photo"], None)
    photo = next(one for one in example["after"]["photos"] if one["id"] == written["photo"])
    assert photo["versions"][photo["version"]]["raw"] == written["raw"]


def test_a_photo_is_added_as_the_engine_writes_a_new_one_into_an_album_in_a_row() -> None:
    op = edits.add_photos(["m1", "m2"], album="l3", at=2)
    assert [one["albums"] for one in op["photos"]] == [
        [{"album": "l3", "at": 2}],
        [{"album": "l3", "at": 3}],
    ]
    assert edits.add_photos(["m1"]) == {
        "op": "add_photos",
        "photos": [{"photo": edits.new_photo("m1")}],
    }
    assert edits.add_photos(["m1"], album="l3")["photos"][0]["albums"] == [{"album": "l3"}]
    with pytest.raises(ValueError, match="one name"):
        edits.add_photos(["m1", "m2"], names=["$a"])
    photo = edits.new_photo("m9", id="$p")
    assert photo["id"] == "$p"
    assert photo["versions"][0]["name"] == edits.FIRST_VERSION == "Version 1"
    # What the engine writes of a new photo in its examples, but for its id.
    examples = json.loads(EXAMPLES.read_text(encoding="utf-8"))
    added = next(one for one in examples if one["op"]["op"] == "add_photos")
    for placed in added["done"]["photos"]:
        written = {**edits.new_photo(placed["photo"]["media"]), "id": placed["photo"]["id"]}
        for key in ("rating", "flag", "label"):
            written[key] = placed["photo"][key]
        assert written == placed["photo"]


def test_the_settings_of_photos_are_written_only_where_they_are_given() -> None:
    assert edits.set_photos(["p1"], rating=4) == {
        "op": "set_photos",
        "photos": [{"id": "p1", "rating": 4}],
    }
    assert edits.set_photos(["p1", "p2"], label=None)["photos"] == [
        {"id": "p1", "label": None},
        {"id": "p2", "label": None},
    ]
    assert edits.set_photos(["p1"], flag="reject", label="teal")["photos"] == [
        {"id": "p1", "flag": "reject", "label": "teal"}
    ]
    assert edits.add_version("p1") == {"op": "add_version", "photo": "p1"}
    assert edits.set_album("l1", name="Trip") == {"op": "set_album", "id": "l1", "name": "Trip"}
    assert edits.put_photos("l1", ["p1"]) == {"op": "put_photos", "album": "l1", "photos": ["p1"]}
    assert edits.add_album("Trip") == {
        "op": "add_album",
        "album": {"id": "", "name": "Trip", "photos": []},
    }
    frame = edits.set_photo_frame("p1")["frame"]
    assert frame == edits.whole_frame()
    assert edits.set_photo_frame("p1", crop=(1, 2, 3, 4))["frame"]["crop"] == {
        "x": 1,
        "y": 2,
        "width": 3,
        "height": 4,
    }


def test_the_lens_corrections_of_a_photo_are_set_whole_or_taken_away() -> None:
    assert edits.photo_lens() == {
        "profile": {"kind": "auto"},
        "distortion": 1.0,
        "tca": 1.0,
        "vignetting": 1.0,
        "manual_distortion": 0.0,
        "manual_vignetting": 0.0,
        "transform": {
            "vertical": 0.0,
            "horizontal": 0.0,
            "rotate": 0.0,
            "scale": 1.0,
            "aspect": 0.0,
        },
    }
    assert edits.photo_lens(profile="none")["profile"] == {"kind": "none"}
    assert edits.set_photo_lens("p1", None) == {"op": "set_photo_lens", "photo": "p1", "lens": None}
    # As the engine writes it in its examples, and its inverse where the version had none.
    examples = json.loads(EXAMPLES.read_text(encoding="utf-8"))
    row = next(one for one in examples if one["op"]["op"] == "set_photo_lens")
    written = row["op"]
    lens = written["lens"]
    built = edits.photo_lens(
        profile=(lens["profile"]["maker"], lens["profile"]["model"]),
        distortion=lens["distortion"],
        tca=lens["tca"],
        vignetting=lens["vignetting"],
        manual_distortion=lens["manual_distortion"],
        manual_vignetting=lens["manual_vignetting"],
        **lens["transform"],
    )
    assert edits.set_photo_lens(written["photo"], built) == written
    assert edits.set_photo_lens(written["photo"], None) == row["inverse"]
    with pytest.raises(ValueError, match="rotate is from -10 to 10, not 12"):
        edits.photo_lens(rotate=12)
    with pytest.raises(ValueError, match=r"scale is from 0.5 to 1.5"):
        edits.photo_lens(scale=0.4)
    with pytest.raises(ValueError, match="tca is from 0 to 2"):
        edits.photo_lens(tca=-0.1)
    with pytest.raises(ValueError, match="the profile is 'auto', 'none' or"):
        edits.photo_lens(profile="Canon")
    with pytest.raises(ValueError, match="a maker and a model"):
        edits.photo_lens(profile=("Canon", " "))


def test_the_labels_are_the_sixteen_clip_colours_in_the_order_of_the_menu() -> None:
    assert get_args(edits.PhotoLabel) == edits.PHOTO_LABELS
    assert len(edits.PHOTO_LABELS) == 16
    assert (edits.PHOTO_LABELS[0], edits.PHOTO_LABELS[-1]) == ("orange", "chocolate")
    assert get_args(edits.PhotoFlag) == ("none", "pick", "reject")


def test_the_grade_of_a_photo_is_that_of_its_current_version() -> None:
    warm = edits.new_look("Warm")
    warm["grade"] = {"nodes": [{"id": "n3"}], "links": []}
    photo = {**edits.new_photo("m1", id="p1"), "versions": [edits.new_look("Version 1"), warm]}
    project: dict[str, Any] = {"photos": [photo], "timelines": [], "groups": []}
    target = edits.photo_grade("p1")
    assert target == {"level": "photo", "photo": "p1"}
    assert grading.grade_at(project, target) == edits.new_look("x")["grade"]
    photo["version"] = 1
    assert grading.grade_at(project, target) == warm["grade"]
    photo["version"] = 2
    with pytest.raises(grading.GradeError, match="no version 2"):
        grading.grade_at(project, target)
    with pytest.raises(grading.GradeError, match="no photo p9"):
        grading.grade_at(project, edits.photo_grade("p9"))


def test_an_album_is_added_inside_another_and_moved_into_one_or_to_the_top() -> None:
    assert edits.add_album("Paris", parent="$trip", id="$paris") == {
        "op": "add_album",
        "album": {"id": "$paris", "name": "Paris", "photos": [], "parent": "$trip"},
    }
    assert "parent" not in edits.add_album("Trip")["album"]
    assert edits.move_album("l5", 1) == {"op": "move_album", "id": "l5", "index": 1}
    assert edits.move_album("l5", 0, parent="l2") == {
        "op": "move_album",
        "id": "l5",
        "parent": "l2",
        "index": 0,
    }
    assert edits.move_album("l5", 0, parent=None) == {
        "op": "move_album",
        "id": "l5",
        "parent": None,
        "index": 0,
    }


def test_a_live_photo_and_what_is_written_of_photos_are_written_as_the_engine_reads_them() -> None:
    photo = edits.new_photo("m1", live_video="m2")
    assert photo["live_video"] == "m2"
    assert "live_video" not in edits.new_photo("m1")
    edit = edits.new_look("Apple edit", media="m3", live_video="m4")
    assert (edit["media"], edit["live_video"]) == ("m3", "m4")
    assert "media" not in edits.new_look("Version 1")
    assert edits.taken(1_700_000_000) == {"utc": 1_700_000_000}
    assert edits.taken(0, -300) == {"utc": 0, "offset": -300}
    assert edits.location(46.2, 6.15, 372.0) == {
        "latitude": 46.2,
        "longitude": 6.15,
        "altitude": 372.0,
    }
    assert edits.set_photos(
        ["p1"], keywords=[], title="", time=None, place=None, live_video=None
    ) == {
        "op": "set_photos",
        "photos": [
            {
                "id": "p1",
                "keywords": [],
                "title": "",
                "time": None,
                "place": None,
                "live_video": None,
            }
        ],
    }
    assert edits.set_photos(["p1"], caption="Dusk") == {
        "op": "set_photos",
        "photos": [{"id": "p1", "caption": "Dusk"}],
    }
    assert edits.set_version("p1", 0, media=None) == {
        "op": "set_version",
        "photo": "p1",
        "index": 0,
        "media": None,
    }
    assert edits.set_version("p1", 0, name="A") == {
        "op": "set_version",
        "photo": "p1",
        "index": 0,
        "name": "A",
    }


def test_the_sliders_of_the_photo_tab_are_written_as_the_engine_reads_them() -> None:
    names = [name for name, _, _ in edits.PHOTO_BASIC]
    assert names == [
        "temperature", "tint", "exposure", "contrast", "highlights", "shadows", "whites",
        "blacks", "texture", "clarity", "dehaze", "vibrance", "saturation",
    ]  # fmt: skip
    # The protocol shows the node of the Photo tab with every slider, in this order.
    shown = re.search(r'"params": \{"temperature".*?\}\}', PROTOCOL, re.S)
    assert shown is not None
    assert re.findall(r'"([a-z]+)": 0\.0', shown.group(0)) == names
    params = edits.photo_basic(exposure=1.5, dehaze=-20)
    assert list(params) == names
    assert params["exposure"] == 1.5
    assert params["dehaze"] == -20.0
    assert all(value == 0.0 for name, value in params.items() if name not in ("exposure", "dehaze"))
    assert edits.set_photo_basic("p1", shadows=40, exposure=0.5) == {
        "edit": "set_photo_basic",
        "photo": "p1",
        "settings": {"exposure": 0.5, "shadows": 40.0},
    }
    with pytest.raises(ValueError, match="exposure is from -5 to 5"):
        edits.set_photo_basic("p1", exposure=5.5)
    with pytest.raises(ValueError, match="not a slider of the Photo tab"):
        edits.set_photo_basic("p1", sharpness=10)
    with pytest.raises(ValueError, match="one slider"):
        edits.set_photo_basic("p1")
    # The protocol lists the edit with its fields.
    assert re.search(
        r"^\| `set_photo_basic` \| `photo`, `settings: \{temperature\?", PROTOCOL, re.M
    )


def test_a_grade_with_the_node_of_the_photo_tab_is_told_with_its_sliders_that_are_moved() -> None:
    grade = {
        "nodes": [
            {
                "id": "n3",
                "kind": "photo",
                "label": "",
                "enabled": True,
                "params": edits.photo_basic(exposure=0.5, clarity=20),
            }
        ],
        "links": [
            {"from": "source", "to": "n3", "kind": "rgb", "input": 0},
            {"from": "n3", "to": "output", "kind": "rgb", "input": 0},
        ],
    }
    told = grading.summary(grade)
    assert told["complete"] is True
    assert told["nodes"][0]["kind"] == "photo"
    assert told["nodes"][0]["input"] == "source"
    assert told["nodes"][0]["settings"] == {"exposure": 0.5, "clarity": 20.0}


def _rows_of_edits() -> dict[str, str]:
    """The rows of the tables of edits of the protocol: each name, and its cell of fields."""
    rows: dict[str, str] = {}
    lines = PROTOCOL.splitlines()
    for at, line in enumerate(lines):
        if line.strip() != "| edit | fields | behavior |":
            continue
        for row in lines[at + 2 :]:
            if not row.startswith("|"):
                break
            cells = [cell.strip() for cell in re.split(r"(?<!\\)\|", row.strip()[1:-1])]
            for name in re.findall(r"`([^`]+)`", cells[0]):
                rows[name] = cells[1]
    return rows


def test_a_preset_of_the_photo_page_is_applied_and_its_amount_moved_as_the_protocol_says() -> None:
    look = edits.preset_look(basic={"exposure": 1, "contrast": 40})
    assert look == {"basic": {"exposure": 1.0, "contrast": 40.0}}
    applied = edits.apply_photo_preset(["p1", "p2"], "builtin:film_warm", look, name="Warm Film")
    assert applied == {
        "edit": "apply_photo_preset",
        "photos": ["p1", "p2"],
        "preset": {"id": "builtin:film_warm", "name": "Warm Film", "look": look},
        "amount": 100.0,
    }
    moved = edits.set_photo_preset_amount(["p1"], 40)
    assert moved == {"edit": "set_photo_preset_amount", "photos": ["p1"], "amount": 40.0}
    rows = _rows_of_edits()
    for written in (applied, moved):
        taken = _fields_of(rows[written["edit"]]) | {"edit"}
        assert set(written) <= taken, written
    with pytest.raises(ValueError, match="from 0 to 100"):
        edits.set_photo_preset_amount(["p1"], 100.5)
    with pytest.raises(ValueError, match="from 0 to 100"):
        edits.apply_photo_preset(["p1"], "pp1", look, amount=-1)
    with pytest.raises(ValueError, match="each once"):
        edits.apply_photo_preset(["p1", "p1"], "pp1", look)
    with pytest.raises(ValueError, match="each once"):
        edits.set_photo_preset_amount([], 50)
    with pytest.raises(ValueError, match="sets sliders, nodes, or both"):
        edits.preset_look()
    with pytest.raises(ValueError, match="exposure is from -5 to 5"):
        edits.preset_look(basic={"exposure": 6})
    grade = {"nodes": [], "links": [{"from": "source", "to": "output", "kind": "rgb", "input": 0}]}
    assert edits.preset_look(grade=grade) == {"grade": grade}


def test_the_last_preset_of_a_version_is_set_whole_or_taken_away() -> None:
    kept = {
        "preset": "builtin:film_warm",
        "name": "Warm Film",
        "amount": 60.0,
        "look": {"basic": {"exposure": 0.5}},
        "base": {"exposure": 0.0},
    }
    assert edits.set_version("p1", 0, preset=kept) == {
        "op": "set_version",
        "photo": "p1",
        "index": 0,
        "preset": kept,
    }
    assert edits.set_version("p1", 0, preset=None) == {
        "op": "set_version",
        "photo": "p1",
        "index": 0,
        "preset": None,
    }
    assert "preset" not in edits.set_version("p1", 0, name="Final")
    # As the engine writes it in its examples.
    examples = json.loads(EXAMPLES.read_text(encoding="utf-8"))
    written = next(
        one["op"]
        for one in examples
        if one["op"]["op"] == "set_version" and one["op"].get("preset") is not None
    )
    again = edits.set_version(written["photo"], written["index"], preset=written["preset"])
    assert again == written


def _photo_with_settings() -> dict[str, Any]:
    """A photo of m1 turned a quarter and cropped, with Exposure 0.5 and Clarity 20, a corrector
    after them, a last preset, a rating, a flag, a label, a keyword and a title."""
    tab = {
        "id": "n3",
        "kind": "photo",
        "label": "",
        "enabled": True,
        "params": edits.photo_basic(exposure=0.5, clarity=20),
    }
    corrector: dict[str, Any] = {
        "id": "n4",
        "kind": "corrector",
        "label": "",
        "enabled": True,
        "params": {},
    }
    grade = {
        "nodes": [tab, corrector],
        "links": [
            {"from": "source", "to": "n3", "kind": "rgb", "input": 0},
            {"from": "n4", "to": "output", "kind": "rgb", "input": 0},
            {"from": "n3", "to": "n4", "kind": "rgb", "input": 0},
        ],
    }
    frame = {
        "crop": {"x": 10.0, "y": 20.0, "width": 300.0, "height": 200.0},
        "angle": 2.5,
        "turns": 1,
        "flip_horizontal": False,
        "flip_vertical": True,
    }
    preset = {
        "preset": "builtin:film_warm",
        "name": "Warm Film",
        "amount": 60.0,
        "look": {"basic": {"exposure": 1.0}},
        "base": {"exposure": 0.0},
    }
    photo = edits.new_photo("m1", id="p1")
    photo["versions"][0] |= {"grade": grade, "frame": frame, "preset": preset}
    return photo | {
        "rating": 4,
        "flag": "pick",
        "label": "teal",
        "keywords": ["Lake"],
        "title": "Geneva",
    }


def test_the_settings_of_a_photo_are_copied_pasted_and_reset_as_the_protocol_says() -> None:
    photo = _photo_with_settings()
    copied = edits.photo_settings(photo, upright=(600, 400), parts=edits.PHOTO_SETTING_PARTS)
    assert list(copied) == list(edits.PHOTO_SETTING_PARTS)
    # The canvas of a picture turned a quarter is upright.
    assert copied["frame"]["canvas"] == {"width": 400.0, "height": 600.0}
    assert copied["frame"]["crop"] == photo["versions"][0]["frame"]["crop"]
    assert copied["basic"] == edits.photo_basic(exposure=0.5, clarity=20)
    # The nodes after the node of the Photo tab, fed by the source.
    assert copied["grade"] == {
        "nodes": [photo["versions"][0]["grade"]["nodes"][1]],
        "links": [
            {"from": "source", "to": "n4", "kind": "rgb", "input": 0},
            {"from": "n4", "to": "output", "kind": "rgb", "input": 0},
        ],
    }
    assert copied["preset"]["preset"] == "builtin:film_warm"
    # A version that sets nothing of its camera raw is copied as none, as its file says.
    assert copied["raw"] is None
    developed = {**photo, "versions": [{**photo["versions"][0], "raw": {"exposure": 1.0}}]}
    assert edits.photo_settings(developed, parts=["raw"]) == {"raw": {"exposure": 1.0}}
    assert edits.reset_photo_settings(["raw"]) == {"raw": None}
    assert (copied["rating"], copied["flag"], copied["label"]) == (4, "pick", "teal")
    assert (copied["keywords"], copied["title"], copied["caption"]) == (["Lake"], "Geneva", "")
    # The look alone, of two sliders.
    look = edits.photo_settings(photo, sliders=["clarity", "exposure"])
    assert look["basic"] == {"exposure": 0.5, "clarity": 20.0}
    assert set(look) == {"basic", "grade", "preset"}
    pasted = edits.paste_photo_settings(["p2", "p3"], copied)
    assert pasted == {"edit": "paste_photo_settings", "photos": ["p2", "p3"], "settings": copied}
    assert set(pasted) <= _fields_of(_rows_of_edits()["paste_photo_settings"]) | {"edit"}
    # Reset Settings: the whole picture, the sliders named at 0, no node, no preset.
    assert edits.reset_photo_settings(["frame", "basic", "grade", "preset"], sliders=["tint"]) == {
        "frame": edits.whole_frame(),
        "basic": {"tint": 0.0},
        "grade": {
            "nodes": [],
            "links": [{"from": "source", "to": "output", "kind": "rgb", "input": 0}],
        },
        "preset": None,
    }
    assert edits.reset_photo_settings(["rating", "keywords", "title"]) == {
        "rating": 0,
        "keywords": [],
        "title": "",
    }
    # The protocol names every part.
    table = PROTOCOL[PROTOCOL.index("### Copying the settings of photos") :]
    table = table[: table.index("### Refusals")]
    assert all(f"`{part}`" in table for part in edits.PHOTO_SETTING_PARTS)
    with pytest.raises(ValueError, match="upright size"):
        edits.photo_settings(photo, parts=["frame"])
    with pytest.raises(ValueError, match="not a part"):
        edits.photo_settings(photo, parts=["stars"])
    with pytest.raises(ValueError, match="not a slider"):
        edits.reset_photo_settings(["basic"], sliders=["sharpness"])
    with pytest.raises(ValueError, match="each once"):
        edits.paste_photo_settings(["p1", "p1"], copied)
    with pytest.raises(ValueError, match="one part"):
        edits.paste_photo_settings(["p1"], {})
    with pytest.raises(ValueError, match="not a part"):
        edits.paste_photo_settings(["p1"], {"stars": 3})
    with pytest.raises(ValueError, match="exposure is from -5 to 5"):
        edits.paste_photo_settings(["p1"], {"basic": {"exposure": 6}})
    with pytest.raises(ValueError, match="one slider"):
        edits.paste_photo_settings(["p1"], {"basic": {}})


def test_the_lens_the_effects_the_beauty_and_the_reshaping_are_copied_and_reset_whole() -> None:
    photo = _photo_with_settings()
    lens: dict[str, Any] = edits.photo_lens(profile="none", rotate=1.5) | {"constrain": True}
    effects = {"grain": {"amount": 0.2, "size": 0.25, "roughness": 0.5}}
    beauty = {
        "kind": "beauty",
        "analysis": "e" * 64,
        "style": "natural",
        "smoothing": 0.4,
        "texture": 0.9,
        "brighten": 0.2,
        "eyes": 0.3,
        "teeth": 0.1,
        "blemishes": "red",
        "faces": [{"face": "f1", "off": True}],
        "spots": [{"x": 10.0, "y": 20.0, "radius": 3.0}],
        "rejected": [{"x": 5.0, "y": 5.0, "radius": 2.0}],
    }
    reshape = {
        "kind": "reshape",
        "analysis": "e" * 64,
        "eyes": 0.2,
        "face": 0.1,
        "chin": 0.0,
        "body": 0.3,
        "legs": 0.1,
        "protect": 1,
        "band": [100.0, 400.0],
        "person": "b1",
        "faces": [{"face": "f1", "eyes": 0.5}],
    }
    photo["versions"][0] |= {
        "lens": lens,
        "effects": effects,
        "layers": [
            {"id": "y1", "content": beauty},
            {"id": "y2", "content": reshape},
            {"id": "grade", "content": {"kind": "grade"}},
        ],
    }
    parts = ["lens", "effects", "beauty", "reshape"]
    copied = edits.photo_settings(photo, parts=parts)
    assert list(copied) == parts
    assert copied["lens"] == lens
    assert copied["effects"] == effects
    # Of the beauty and the reshaping, the settings alone: not what is of the picture copied.
    assert copied["beauty"] == {
        "style": "natural",
        "smoothing": 0.4,
        "texture": 0.9,
        "brighten": 0.2,
        "eyes": 0.3,
        "teeth": 0.1,
        "blemishes": "red",
    }
    assert copied["reshape"] == {
        "eyes": 0.2,
        "face": 0.1,
        "chin": 0.0,
        "body": 0.3,
        "legs": 0.1,
        "protect": 1,
    }
    # A copy: changing it changes nothing of the photo.
    copied["lens"]["transform"]["rotate"] = 5.0
    assert lens["transform"]["rotate"] == 1.5
    # A version that has none of them copies none, and a reset takes them away.
    assert edits.photo_settings(edits.new_photo("m1", id="p2"), parts=parts) == dict.fromkeys(parts)
    assert edits.reset_photo_settings(parts) == dict.fromkeys(parts)
    pasted = edits.paste_photo_settings(["p2"], copied)
    assert pasted == {"edit": "paste_photo_settings", "photos": ["p2"], "settings": copied}

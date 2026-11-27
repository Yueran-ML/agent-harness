"""The layers, the selection and the effects of a version of a photo are written as the engine
reads them: each operation with the fields that its row of the protocol names, the rows read as
``test_protocol`` reads them, each layer as the engine writes a new one, and the operations of
the engine's examples as the builders write them."""

import json
import re
from pathlib import Path
from typing import Any

import pytest

from columbina.video import edits

ROOT = Path(__file__).resolve().parents[2]
PROTOCOL = (ROOT / "engine" / "PROTOCOL.md").read_text(encoding="utf-8")
EXAMPLES = ROOT / "engine" / "crates" / "model" / "tests" / "data" / "ops-examples.json"
HASH = "a" * 64
FIELD = "b" * 64


def _cells(line: str) -> list[str] | None:
    row = line.strip()
    if not (row.startswith("|") and row.endswith("|")):
        return None
    return [cell.strip() for cell in re.split(r"(?<!\\)\|", row[1:-1])]


def _rows(header: list[str]) -> dict[str, str]:
    """The first column of the tables whose header is ``header``: each name, and its second cell
    (a row whose second cell is ``same`` takes that of the row above it)."""
    rows: dict[str, str] = {}
    lines = PROTOCOL.splitlines()
    at = 0
    while at < len(lines):
        head = _cells(lines[at])
        at += 1
        if head != header:
            continue
        at += 1
        before = ""
        while at < len(lines) and (row := _cells(lines[at])) is not None:
            second = before if row[1] == "same" else row[1]
            for name in re.findall(r"`([^`]+)`", row[0]):
                rows[name] = second
            before = second
            at += 1
    return rows


def _fields_of(row: str) -> set[str]:
    """The fields that a row names: `` `index?` ``, `` `layer` (an id) ``."""
    return {re.split(r"[?: ]", quote, maxsplit=1)[0] for quote in re.findall(r"`([^`]+)`", row)}


def _section(heading: str) -> str:
    """The text under ``heading`` of the protocol, up to the next heading."""
    start = PROTOCOL.index(f"\n{heading}\n") + len(heading) + 2
    rest = PROTOCOL[start:]
    ends = [at for at in (rest.find("\n### "), rest.find("\n## ")) if at >= 0]
    return rest[: min(ends)] if ends else rest


OPERATIONS = _rows(["op", "fields"]) | _rows(["op", "fields", "inverse"])
EDITS = _rows(["edit", "fields", "behavior"])
METHODS = _rows(["method", "params", "result"])
NOTIFICATIONS = _rows(["method", "params"])


def _written() -> list[dict[str, Any]]:
    """One of each operation on the layers, the selection and the effects, every field given."""
    return [
        edits.add_layer("p1", edits.pixel_layer(HASH, name="Paint"), index=0),
        edits.remove_layer("p1", "y20"),
        edits.set_layer(
            "p1",
            "y20",
            name="Paint",
            opacity=0.5,
            blend="multiply",
            visible=False,
            locked=True,
            mask=edits.layer_mask(HASH),
            content=edits.pixel_layer(FIELD)["content"],
        ),
        edits.move_layer("p1", "y20", 1),
        edits.set_photo_selection("p1", HASH),
        edits.set_photo_effects("p1", {"grain": {"amount": 0.2, "size": 0.25, "roughness": 0.5}}),
    ]


def test_every_operation_of_layers_is_of_the_protocol_with_the_fields_of_its_row() -> None:
    written = _written()
    assert {one["op"] for one in written} == {
        "add_layer", "remove_layer", "set_layer", "move_layer", "set_photo_selection",
        "set_photo_effects",
    }  # fmt: skip
    wrong: list[str] = []
    for one in written:
        name = one["op"]
        assert name in OPERATIONS, name
        taken = _fields_of(OPERATIONS[name]) | {"op"}
        wrong += [f"{name}: {key}" for key in one if key not in taken]
    assert wrong == []
    # The row of `set_layer` names every setting that it takes, and none of them names a timeline.
    assert _fields_of(OPERATIONS["set_layer"]) >= {
        "photo", "layer", "name", "opacity", "blend", "visible", "locked", "mask", "content",
    }  # fmt: skip
    assert [one["op"] for one in written if "`timeline`" in OPERATIONS[one["op"]]] == []


def test_the_edit_of_the_photo_tab_of_an_adjustment_layer_names_the_layer_as_its_row_does() -> None:
    edit = edits.set_photo_basic("p1", layer="y21", exposure=0.5)
    assert edit == {
        "edit": "set_photo_basic",
        "photo": "p1",
        "settings": {"exposure": 0.5},
        "layer": "y21",
    }
    assert set(edit) <= _fields_of(EDITS["set_photo_basic"]) | {"edit"}
    assert "layer" not in edits.set_photo_basic("p1", exposure=0.5)
    assert edits.layer_grade("p1", "y21") == {"level": "layer", "photo": "p1", "layer": "y21"}
    # The protocol shows the target of the grade of a layer beside the others.
    assert '{"level": "layer", "photo": "p12", "layer": "y30"}' in _section("## Grades")


def test_a_layer_is_written_as_the_engine_writes_a_new_one_with_an_empty_id() -> None:
    assert edits.pixel_layer(HASH) == {"id": "", "content": {"kind": "pixel", "pixels": HASH}}
    assert edits.pixel_layer(HASH, transform=edits.IDENTITY_TRANSFORM) == edits.pixel_layer(HASH)
    moved = edits.pixel_layer(HASH, name="Moved", transform=[1, 0, 0, 1, 12, -4], retouch=True)
    assert moved == {
        "id": "",
        "name": "Moved",
        "content": {
            "kind": "pixel",
            "pixels": HASH,
            "transform": [1.0, 0.0, 0.0, 1.0, 12.0, -4.0],
            "retouch": True,
        },
    }
    with pytest.raises(ValueError, match="six numbers"):
        edits.pixel_layer(HASH, transform=[1, 0, 0, 1])
    no_node = {
        "nodes": [],
        "links": [{"from": "source", "to": "output", "kind": "rgb", "input": 0}],
    }
    assert edits.adjust_layer() == {"id": "", "content": {"kind": "adjust", "grade": no_node}}
    assert edits.smooth_layer() == {
        "id": "",
        "content": {"kind": "smooth", "strength": 0.35, "texture": 1.0, "radius": 20.0},
    }
    with pytest.raises(ValueError, match=r"radius is from 0\.5 to 500"):
        edits.smooth_layer(radius=0.1)
    with pytest.raises(ValueError, match="strength is from 0 to 1"):
        edits.smooth_layer(strength=1.2)
    assert edits.liquify_layer(FIELD, freeze=HASH, name="Liquify") == {
        "id": "",
        "name": "Liquify",
        "content": {"kind": "liquify", "field": FIELD, "freeze": HASH},
    }
    assert edits.layer_mask(HASH) == {"pixels": HASH}
    assert edits.layer_mask(HASH, enabled=False) == {"pixels": HASH, "enabled": False}
    # Every kind of layer is one that the protocol names where it says what a layer is.
    layers = _section("### Layers of photos")
    kinds = ("grade", "pixel", "adjust", "smooth", "liquify", "beauty", "reshape")
    assert [kind for kind in kinds if f"`{kind}`" not in layers] == []


def test_only_what_is_given_of_a_layer_is_set_and_a_mask_of_none_takes_it_away() -> None:
    assert edits.set_layer("p1", "y20", opacity=0.25) == {
        "op": "set_layer",
        "photo": "p1",
        "layer": "y20",
        "opacity": 0.25,
    }
    assert edits.set_layer("p1", "y20", mask=None) == {
        "op": "set_layer",
        "photo": "p1",
        "layer": "y20",
        "mask": None,
    }
    assert edits.set_layer("p1", edits.GRADE_LAYER, visible=False) == {
        "op": "set_layer",
        "photo": "p1",
        "layer": "grade",
        "visible": False,
    }
    assert "mask" not in edits.set_layer("p1", "y20", name="")
    with pytest.raises(ValueError, match="opacity is from 0 to 1"):
        edits.set_layer("p1", "y20", opacity=1.5)
    assert edits.add_layer("p1", edits.adjust_layer()) == {
        "op": "add_layer",
        "photo": "p1",
        "layer": edits.adjust_layer(),
    }
    assert edits.move_layer("p1", "grade", 0) == {
        "op": "move_layer",
        "photo": "p1",
        "layer": "grade",
        "index": 0,
    }


def test_the_selection_and_the_effects_are_set_whole_or_taken_away() -> None:
    assert edits.set_photo_selection("p1", HASH) == {
        "op": "set_photo_selection",
        "photo": "p1",
        "selection": {"mask": HASH},
    }
    assert edits.set_photo_selection("p1", None)["selection"] is None
    sharpen = {"amount": 0.4, "radius": 1.0, "detail": 0.25, "masking": 0.0}
    assert edits.set_photo_effects("p1", {"sharpen": sharpen, "grain": None}) == {
        "op": "set_photo_effects",
        "photo": "p1",
        "effects": {"sharpen": sharpen},
    }
    # Effects of no group are none, as the engine keeps them.
    assert edits.set_photo_effects("p1", {})["effects"] is None
    assert edits.set_photo_effects("p1", {"noise": None})["effects"] is None
    assert edits.set_photo_effects("p1", None)["effects"] is None


def test_the_operations_of_the_examples_of_the_engine_are_those_that_the_builders_write() -> None:
    examples = json.loads(EXAMPLES.read_text(encoding="utf-8"))
    # A pixel layer added with an empty id, and taken away again by the id that it was given. The
    # engine writes the place that the operation was not given as null.
    added = next(
        one
        for one in examples
        if one["op"]["op"] == "add_layer" and one["op"]["layer"]["content"]["kind"] == "pixel"
    )
    op = added["op"]
    given = {key: value for key, value in op.items() if value is not None}
    layer = edits.pixel_layer(op["layer"]["content"]["pixels"])
    assert edits.add_layer(op["photo"], layer) == given
    assert added["inverse"] == edits.remove_layer(op["photo"], added["done"]["layer"]["id"])
    # The settings of a layer, and those that it had before as its inverse sets them.
    named = next(one for one in examples if one["op"]["op"] == "set_layer" and "mask" in one["op"])
    op = named["op"]
    written = edits.set_layer(
        op["photo"],
        op["layer"],
        name=op["name"],
        opacity=op["opacity"],
        blend=op["blend"],
        mask=edits.layer_mask(op["mask"]["pixels"]),
    )
    assert written == op
    before = edits.set_layer(
        op["photo"], op["layer"], name="", opacity=1.0, blend="normal", mask=None
    )
    assert named["inverse"] == before
    # The selection and the effects set whole on a version that had none, and taken away again.
    selected = next(one for one in examples if one["op"]["op"] == "set_photo_selection")
    op = selected["op"]
    assert edits.set_photo_selection(op["photo"], op["selection"]["mask"]) == op
    assert selected["inverse"] == edits.set_photo_selection(op["photo"], None)
    effected = next(one for one in examples if one["op"]["op"] == "set_photo_effects")
    op = effected["op"]
    assert edits.set_photo_effects(op["photo"], op["effects"]) == op
    assert effected["inverse"] == edits.set_photo_effects(op["photo"], None)


def test_the_methods_notifications_and_sections_of_the_photo_tiers_are_in_the_protocol() -> None:
    methods = {
        "photo.tool", "photo.tool.set", "photo.tool.action", "photo.select", "photo.selection.copy",
        "photo.empty", "photo.job", "photo.job.cancel", "photo.analysis", "photo.layer_thumbnails",
        "photo.look", "photos.list", "ai.models", "ai.configure", "ai.import", "ai.remove",
        "ai.verify",
    }  # fmt: skip
    assert sorted(methods - set(METHODS)) == []
    notifications = {"photo.tool.state", "photo.job.progress", "photo.job.finished", "ai.changed"}
    assert sorted(notifications - set(NOTIFICATIONS)) == []
    # What `viewer.photo` answers says where some pixels of the photo shown could not be read.
    shown = _cells(
        next(line for line in PROTOCOL.splitlines() if line.startswith("| `viewer.photo` |"))
    )
    assert shown is not None
    assert '"missing_pixels"?' in shown[2]
    headings = [
        "### Layers of photos",
        "### The pixel store of a project",
        "### Selections of photos",
        "### Tools on photos",
        "### Jobs on photos",
        "### Effects of photos",
        "### Beauty of photos",
        "### The agent's look at photos",
        "## Inference",
    ]
    assert [heading for heading in headings if PROTOCOL.count(f"\n{heading}\n") != 1] == []
    # Each heading has a line of its own after a blank one, and its sections are in this order.
    assert [heading for heading in headings if f"\n\n{heading}\n" not in PROTOCOL] == []
    places = [PROTOCOL.index(f"\n{heading}\n") for heading in headings]
    assert places == sorted(places)
    assert PROTOCOL.index("\n### Exporting photos\n") < places[0]
    assert places[-1] < PROTOCOL.index("\n## The transport\n")
    # The tools of photos are each listed under their heading.
    tools = _section("### Tools on photos")
    kinds = (
        "brush", "eraser", "fill", "gradient", "move", "transform", "marquee", "lasso", "wand",
        "heal", "spot_heal", "clone", "patch", "red_eye", "remove", "liquify", "blemish",
        "ai_select", "faces",
    )  # fmt: skip
    assert [kind for kind in kinds if f"`{kind}`" not in tools] == []

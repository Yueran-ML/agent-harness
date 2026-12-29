"""``clavilux video import-photos``: what the desktop runs to import photos into its studio."""

import json
from pathlib import Path
from typing import Any

import pytest

from clavilux.apps import video_command
from clavilux.apps.launcher import main
from clavilux.video.engine import Engine
from support.apple_library import CATALINA, made
from support.photo_studio import PhotoStudio

pytestmark = pytest.mark.usefixtures("studio_here")


@pytest.fixture
def studio(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> PhotoStudio:
    """The engine of the project of a folder, which the command reaches as it reaches one."""
    studio = PhotoStudio()
    workspace = tmp_path / "film"
    workspace.mkdir()

    async def attach(project: Path, *, program: str, client: str = "agent", **_: Any) -> Any:
        assert project == workspace.resolve() / ".clavilux/studio"
        assert (program, client) == ("engine.exe", "cli")
        return studio

    monkeypatch.setattr(Engine, "attach", attach)

    def program_of(*_: object) -> str:
        return "engine.exe"

    monkeypatch.setattr(video_command, "program_of", program_of)
    return studio


def lines(capsys: pytest.CaptureFixture[str]) -> list[dict[str, Any]]:
    return [json.loads(line) for line in capsys.readouterr().out.splitlines() if line]


def test_a_folder_is_imported_and_told_line_by_line(
    home: Path,
    tmp_path: Path,
    studio: PhotoStudio,
    capsys: pytest.CaptureFixture[str],
) -> None:
    folder = tmp_path / "From iPhone"
    folder.mkdir()
    for name in ("IMG_0001.JPG", "IMG_0002.JPG", "IMG_0002.MOV", "IMG_0003.CR2"):
        (folder / name).write_bytes(b"made by a test")
    workspace = str(tmp_path / "film")

    assert main(["video", "import-photos", "--workspace", workspace, "--folder", str(folder),
                 "--batch", "1", "--json"]) == 0  # fmt: skip
    told = lines(capsys)

    assert told[:-1] == [
        {"progress": {"phase": "scan", "done": 0, "total": 0}},
        {"progress": {"phase": "scan", "done": 4, "total": 0}},
        {"progress": {"phase": "albums", "done": 1, "total": 1}},
        {"progress": {"phase": "photos", "done": 0, "total": 3}},
        {"progress": {"phase": "photos", "done": 1, "total": 3}},
        {"progress": {"phase": "photos", "done": 2, "total": 3}},
        {"progress": {"phase": "photos", "done": 3, "total": 3}},
        {"progress": {"phase": "order", "done": 1, "total": 1}},
    ]
    imported = told[-1]["imported"]
    assert (imported["photos"], imported["albums"], imported["left_out_count"]) == (2, 1, 1)
    assert imported["left_out"][0]["name"] == "IMG_0003.CR2"
    assert imported["left_out"][0]["kind"] == "unreadable"
    assert studio.photo_of(folder.resolve() / "IMG_0002.JPG")["live_video"]
    # Again: nothing new.
    assert main(["video", "import-photos", "--workspace", workspace, "--folder", str(folder),
                 "--json"]) == 0  # fmt: skip
    again = lines(capsys)[-1]["imported"]
    assert (again["photos"], again["already"], again["steps"]) == (0, 2, 0)


def test_a_library_is_imported_with_its_hidden_photos_and_people_when_asked(
    home: Path,
    tmp_path: Path,
    studio: PhotoStudio,
    capsys: pytest.CaptureFixture[str],
) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, CATALINA) as library:
        shown = library.asset()
        hidden = library.asset(hidden=True)
        library.face(library.person("Ada"), shown)
        for uuid in (shown, hidden):
            library.put(f"originals/{uuid[0]}/{uuid}.jpeg")
    workspace = str(tmp_path / "film")

    assert main(["video", "import-photos", "--workspace", workspace, "--library", str(root),
                 "--language","zh-CN","--hidden", "--people", "--json"]) == 0  # fmt: skip

    imported = lines(capsys)[-1]["imported"]
    assert imported["photos"] == 2
    assert studio.photo_of(root.resolve() / f"originals/{shown[0]}/{shown}.jpeg")["keywords"] == [
        "人物/Ada"
    ]
    assert [album["name"] for album in studio.albums()] == ["已隐藏（Apple）"]  # noqa: RUF001


def test_what_cannot_be_imported_is_said(
    home: Path,
    tmp_path: Path,
    studio: PhotoStudio,
    capsys: pytest.CaptureFixture[str],
) -> None:
    workspace = str(tmp_path / "film")
    plain = tmp_path / "Pictures"
    plain.mkdir()

    assert main(["video", "import-photos", "--workspace", workspace, "--library", str(plain),
                 "--json"]) == 2  # fmt: skip
    assert "not a Photos library" in lines(capsys)[-1]["error"]
    assert main(["video", "import-photos", "--workspace", str(tmp_path / "nowhere"),
                 "--folder", str(plain)]) == 2  # fmt: skip
    assert capsys.readouterr().err.startswith("clavilux: workspace does not exist")
    with pytest.raises(SystemExit):
        main(["video", "import-photos", "--workspace", workspace, "--library", str(plain),
              "--folder", str(plain)])  # fmt: skip
    assert studio.transactions == []

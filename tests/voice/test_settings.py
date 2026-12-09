"""What the user chose for the voice, kept in ``voice.json``."""

import json
from datetime import UTC, datetime
from pathlib import Path

import pytest

from clavilux.voice import settings
from clavilux.voice.settings import Settings, VoiceError

NOW = datetime(2026, 12, 9, 10, 30, tzinfo=UTC)


def test_nothing_chosen_is_the_defaults(tmp_path: Path) -> None:
    assert settings.read(tmp_path) == Settings()
    assert Settings().address() == "http://127.0.0.1:7860"


def test_what_is_chosen_is_kept_and_read_back(tmp_path: Path) -> None:
    chosen = settings.changed(
        Settings(),
        {"distro": "Ubuntu-24.04", "port": 7861, "idle_minutes": 10, "licence_accepted": True},
        now=NOW,
    )
    settings.write(tmp_path, chosen)

    assert settings.read(tmp_path) == chosen
    assert chosen.licence_accepted == "2026-12-09T10:30:00+00:00"
    assert json.loads((tmp_path / "voice.json").read_text("utf-8")) == {
        "port": 7861,
        "idle_minutes": 10,
        "distro": "Ubuntu-24.04",
        "licence_accepted": "2026-12-09T10:30:00+00:00",
    }


def test_the_licence_is_taken_back_and_an_address_cleared() -> None:
    accepted = Settings(url="http://box:7860", licence_accepted="2026-12-01T00:00:00+00:00")

    cleared = settings.changed(accepted, {"licence_accepted": False, "url": ""})

    assert cleared.licence_accepted is None
    assert cleared.url is None


def test_a_server_of_ones_own_is_reached_at_its_address() -> None:
    chosen = settings.changed(Settings(), {"url": "http://192.168.1.5:7860/"})

    assert chosen.address() == "http://192.168.1.5:7860"


@pytest.mark.parametrize(
    "given",
    [
        {"idle_minutes": 0},
        {"idle_minutes": 61},
        {"port": 80},
        {"port": "7860"},
        {"url": "ftp://x"},
        {"distro": "two words"},
        {"licence_accepted": "yes"},
        {"colour": "red"},
    ],
)
def test_what_no_setting_can_be_is_refused(given: dict[str, object]) -> None:
    with pytest.raises(VoiceError) as raised:
        settings.changed(Settings(), given)

    assert raised.value.code == "settings"


def test_a_file_that_is_no_json_is_said_to_be_so(tmp_path: Path) -> None:
    (tmp_path / "voice.json").write_text("{", "utf-8")

    with pytest.raises(VoiceError, match="not JSON"):
        settings.read(tmp_path)


def test_a_file_that_is_no_object_is_said_to_be_so(tmp_path: Path) -> None:
    (tmp_path / "voice.json").write_text("[]", "utf-8")

    with pytest.raises(VoiceError, match="no object"):
        settings.read(tmp_path)


def test_an_error_is_told_as_the_command_line_answers_it() -> None:
    assert VoiceError("licence", "accept it").told() == {
        "error": {"code": "licence", "message": "accept it"}
    }

"""``clavilux voice``: every line that it writes with ``--json`` is one document of JSON."""

import argparse
import io
import json
from pathlib import Path
from typing import Any

import pytest

from clavilux.apps import voice_command
from clavilux.apps.launcher import main
from clavilux.voice import settings, voices
from clavilux.voice.breeze import CODE_COMMIT, WEIGHTS_REVISION
from clavilux.voice.host import Ran
from clavilux.voice.service import Voice
from clavilux.voice.settings import Settings
from clavilux.voice.speech import wav_of
from support.breeze import Breeze, FakeRunner, listed, silent_port, wav


def parsed(*argv: str) -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    voice_command.arguments(parser)
    return parser.parse_args(argv)


async def cut(path: Path, start: float, seconds: float) -> bytes:
    return wav_of(b"\x01\x00" * 24000)


class Run:
    """``clavilux voice`` run with a fake WSL: what it answered, and what it said in words."""

    def __init__(self, home: Path, runner: FakeRunner | None = None) -> None:
        self.home = home
        self.runner = runner or FakeRunner()
        self.answers: list[dict[str, Any]] = []
        self.said: list[str] = []

    def __call__(self, *argv: str, given: object = None) -> int:
        text = "" if given is None else given if isinstance(given, str) else json.dumps(given)
        return voice_command.run(
            parsed(*argv),
            home=self.home,
            env={},
            answer=lambda document: self.answers.append(json.loads(json.dumps(document))),
            say=self.said.append,
            read_input=lambda most: text[:most],
            voice=Voice(self.home, runner=self.runner, platform="wsl"),
            cut=cut,
        )


def test_say_writes_progress_lines_and_then_its_result(tmp_path: Path, breeze: Breeze) -> None:
    settings.write(tmp_path, Settings(url=breeze.url))
    run = Run(tmp_path)
    out = tmp_path / "take.wav"

    code = run("say", "--json", given={"text": "One. Two.", "out": str(out)})

    assert code == 0
    *progress, result = run.answers
    assert result == {"result": {"path": str(out), "seconds": 1.25, "sample_rate": 24000}}
    assert all(set(one) == {"step", "sentence", "sentences", "seconds"} for one in progress)
    assert progress[-1] == {"step": "say", "sentence": 2, "sentences": 2, "seconds": 1.25}


def test_a_clone_that_is_not_confirmed_is_an_error_line_and_exit_code_1(
    tmp_path: Path, breeze: Breeze
) -> None:
    settings.write(tmp_path, Settings(url=breeze.url))
    run = Run(tmp_path)
    asked = {
        "text": "Hi.",
        "out": str(tmp_path / "x.wav"),
        "reference": {"path": str(tmp_path / "me.wav"), "transcript": "Me."},
    }

    assert run("say", "--json", given=asked) == 1

    assert run.answers == [
        {"error": {"code": "clone_unconfirmed", "message": run.answers[0]["error"]["message"]}}
    ]
    assert breeze.asked == []


def test_settings_are_read_from_the_standard_input_and_the_status_answered(
    tmp_path: Path, breeze: Breeze
) -> None:
    run = Run(tmp_path)

    assert run("settings", "--json", given={"url": breeze.url, "licence_accepted": True}) == 0

    (status,) = run.answers
    assert status["external"] is True
    assert status["running"] is True
    assert status["licence_accepted"]
    assert settings.read(tmp_path).url == breeze.url


@pytest.mark.parametrize("given", ["not json", "[1, 2]"])
def test_a_standard_input_that_holds_no_document_is_refused(tmp_path: Path, given: str) -> None:
    run = Run(tmp_path)

    assert run("settings", "--json", given=given) == 1

    assert run.answers[0]["error"]["code"] == "request"


def test_install_start_stop_and_uninstall_answer_their_results(tmp_path: Path) -> None:
    installed = json.dumps({"code": CODE_COMMIT, "weights": WEIGHTS_REVISION, "finished": "x"})
    runner = FakeRunner()
    runner.on("wsl.exe -l -v", Ran(0, listed("* Ubuntu   Running   2")))
    runner.on(
        "@@missing",
        Ran(
            0,
            b"@@free 100000000\n"
            + b"".join(
                f"@@done {step}\n".encode()
                for step in ("uv", "code", "python", "packages", "weights")
            ),
        ),
    )
    runner.on("--query-gpu", Ran(0, f"@@gpu RTX, 12000, 11000\n@@install {installed}\n".encode()))
    settings.write(
        tmp_path, Settings(port=silent_port(), licence_accepted="2026-12-09T00:00:00+00:00")
    )
    run = Run(tmp_path, runner)

    assert run("install", "--json") == 0
    assert run.answers[0]["step"] == "check"
    assert run.answers[-1] == {"result": "installed"}

    run.answers.clear()
    assert run("stop", "--json") == 0
    assert run("uninstall", "--json") == 0
    assert run.answers == [{"result": "stopped"}, {"result": "removed"}]


def test_start_answers_running_once_the_server_answers(tmp_path: Path, breeze: Breeze) -> None:
    settings.write(tmp_path, Settings(url=breeze.url))
    run = Run(tmp_path)

    assert run("start", "--json") == 0

    assert run.answers == [{"result": "running"}]


def test_voices_are_listed_saved_and_deleted(tmp_path: Path) -> None:
    run = Run(tmp_path)
    recording = {"path": str(wav(tmp_path / "me.wav", 1.0)), "transcript": "Mine."}

    assert run("voices", "--save", "--json", given={"name": "Calm", "instruction": "Calm."}) == 0
    assert run(
        "voices", "--save", "--json",
        given={"name": "Me", "reference": recording, "confirmed_clone": True},
    ) == 0  # fmt: skip
    assert run("voices", "--json") == 0
    assert run("voices", "--delete", "Calm", "--json") == 0
    assert run("voices", "--delete", "Calm", "--json") == 1

    calm = {"name": "Calm", "kind": "design", "instruction": "Calm."}
    me = {"name": "Me", "kind": "recording", "transcript": "Mine.", "seconds": 1.0}
    assert run.answers[:4] == [
        {"voices": [calm]},
        {"voices": [calm, me]},
        {"voices": [calm, me]},
        {"voices": [me]},
    ]
    assert run.answers[4]["error"]["code"] == "voice"


def test_without_json_the_same_is_said_in_words(tmp_path: Path, breeze: Breeze) -> None:
    settings.write(tmp_path, Settings(url=breeze.url))
    voices.saved(tmp_path, "Calm", instruction="Calm.")
    run = Run(tmp_path)

    run("status")
    run("voices")
    run("say", given={"text": "One.", "out": str(tmp_path / "x.wav")})
    run("start")
    run("voices", "--delete", "Calm")
    run("voices")
    run("say", given={"text": "One.", "out": "x.mp3"})

    assert run.answers == []
    assert run.said[0] == f"running at {breeze.url}\ninstalled: no"
    assert run.said[1] == "Calm (design)"
    assert run.said[2].startswith("Sentence 1 of 1: ")
    assert run.said[-5] == f"{tmp_path / 'x.wav'}: 0.5 s"
    assert run.said[-4] == "Breeze is running."
    assert run.said[-2] == "No voice is saved."
    assert run.said[-1].startswith("clavilux: out is")


def test_progress_and_problems_in_words(tmp_path: Path) -> None:
    documents: list[dict[str, Any]] = [
        {"step": "weights", "message": "Downloading the weights", "done": 1.2e9, "total": 7.2e9},
        {"step": "uv", "message": "uv is installed"},
        {"platform": "unsupported", "url": "u", "running": False, "installed": False,
         "problems": [{"code": "unsupported", "message": "Not here."}]},
    ]  # fmt: skip
    plain = voice_command._plain  # pyright: ignore[reportPrivateUsage]

    said = [plain(document) for document in documents]

    assert said == [
        "Downloading the weights: 1.2 of 7.2 GB",
        "uv is installed",
        "not running at u\ninstalled: no\nNot here.",
    ]


def test_the_command_is_given_by_the_program_and_answers_lines_of_json(
    tmp_path: Path,
    breeze: Breeze,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    home = tmp_path / "home"
    monkeypatch.setenv("CLAVILUX_HOME", str(home))
    settings.write(home, Settings(url=breeze.url))
    # As a pipe on Windows is: bytes of UTF-8 under a text wrapper of the code page of the system.
    document = json.dumps({"name": "Calm", "instruction": "温和"}, ensure_ascii=False)
    pipe = io.TextIOWrapper(io.BytesIO(document.encode("utf-8")), encoding="cp1252")
    monkeypatch.setattr("sys.stdin", pipe)

    assert main(["voice", "voices", "--save", "--json"]) == 0
    assert main(["voice", "status", "--json"]) == 0

    lines = capsys.readouterr().out.splitlines()
    documents = [json.loads(line) for line in lines]
    assert documents[0] == {"voices": [{"name": "Calm", "kind": "design", "instruction": "温和"}]}
    assert documents[1]["external"] is True
    assert documents[1]["running"] is True

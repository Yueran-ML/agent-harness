"""What ``clavilux voice`` does: Breeze installed, started, stopped and asked for speech.

The desktop runs these, each with ``--json``, and reads every line of its output as one document
of JSON: ``status``; ``settings``, which reads what changes on its standard input; ``install``
and ``uninstall``; ``start`` and ``stop``; ``say``, which reads what is to be said on its standard
input; and ``voices``, with ``--save`` (a document on the standard input) or ``--delete NAME``.
Progress comes as ``{"step": ...}``, the end as ``{"result": ...}`` (or the status, or the
voices), a failure as ``{"error": {"code", "message"}}`` with the exit code 1. Without ``--json``
the same is said in words.

See :mod:`clavilux.voice.service`.
"""

import argparse
import asyncio
import json
import tempfile
from collections.abc import Callable, Mapping
from pathlib import Path
from typing import Any, cast

from clavilux.voice.reference import Cutter, ffmpeg_cutter
from clavilux.voice.service import Voice, wanted
from clavilux.voice.settings import VoiceError

__all__ = ["VOICE", "arguments", "run"]

VOICE = "voice"
"""The name of the command."""
_MOST = 1 << 20
"""How many characters of the standard input are read at most: a document, not a file."""
_WHATS = (
    ("status", "say where Breeze stands: installed, running, or why not"),
    ("settings", "change what a document of JSON on the standard input names, and say the status"),
    ("install", "install Breeze into WSL or Linux, or go on with an install that stopped"),
    ("uninstall", "stop Breeze and take its install away"),
    ("start", "start the server of Breeze, and wait until it is ready"),
    ("stop", "stop the server of Breeze"),
    ("say", "say what a document of JSON on the standard input asks, into a WAV file"),
    ("voices", "list the saved voices, or save or delete one"),
)


def arguments(parser: argparse.ArgumentParser) -> None:
    """The commands of ``clavilux voice``."""
    whats = parser.add_subparsers(dest="what", metavar="WHAT", required=True)
    for name, said in _WHATS:
        one = whats.add_parser(name, help=said)
        one.add_argument(
            "--json", action="store_true", help="answer in lines of JSON, for another program"
        )
        if name == "install":
            one.add_argument(
                "--accept-licence",
                action="store_true",
                help="accept the Breeze weight licence for research and non-commercial use",
            )
        if name == "voices":
            either = one.add_mutually_exclusive_group()
            either.add_argument(
                "--save",
                action="store_true",
                help="save the voice that a document of JSON on the standard input describes",
            )
            either.add_argument("--delete", metavar="NAME", help="delete a saved voice")


def _given(read_input: Callable[[int], str]) -> dict[str, object]:
    """The document of JSON on the standard input.

    Raises:
        VoiceError: There is none (``request``).
    """
    text = read_input(_MOST)
    try:
        document: object = json.loads(text)
    except ValueError as error:
        raise VoiceError(
            "request", f"the standard input holds no document of JSON: {error}"
        ) from None
    if not isinstance(document, dict):
        raise VoiceError("request", "the standard input holds no object of JSON")
    return cast("dict[str, object]", document)


def _plain(document: Mapping[str, Any]) -> str:
    """What a document says, in words."""
    if "error" in document:
        return f"clavilux: {document['error']['message']}"
    if "total" in document:
        done, total = document["done"] / 1e9, document["total"] / 1e9
        return f"{document['message']}: {done:.1f} of {total:.1f} GB"
    if "message" in document:
        return str(document["message"])
    if "sentence" in document:
        return (
            f"Sentence {document['sentence']} of {document['sentences']}: "
            f"{document['seconds']:.1f} s of speech"
        )
    if "result" in document:
        result = document["result"]
        if isinstance(result, dict):
            told = cast("dict[str, Any]", result)
            return f"{told['path']}: {told['seconds']:.1f} s"
        return f"Breeze is {result}."
    if "voices" in document:
        voices = cast("list[dict[str, Any]]", document["voices"])
        if not voices:
            return "No voice is saved."
        return "\n".join(f"{one['name']} ({one['kind']})" for one in voices)
    lines = [
        f"{'running' if document['running'] else 'not running'} at {document['url']}",
        f"installed: {'yes' if document['installed'] else 'no'}",
    ]
    lines += [problem["message"] for problem in document["problems"]]
    return "\n".join(lines)


def run(
    args: argparse.Namespace,
    *,
    home: Path,
    env: Mapping[str, str],
    answer: Callable[[Mapping[str, Any]], None],
    say: Callable[[str], None],
    tell: Callable[[str], None] | None = None,
    read_input: Callable[[int], str],
    voice: Voice | None = None,
    cut: Cutter | None = None,
) -> int:
    """Carry out ``clavilux voice``, and return its exit code.

    Args:
        args: The command line.
        home: The home of the program.
        env: The environment of the program.
        answer: Writes a document of JSON on a line of its own.
        say: Says a line to a person.
        tell: Reports failures outside the JSON response.
        read_input: Reads at most so many characters of the standard input.
        voice: Breeze, as the user set it up; that of ``home`` where none is given.
        cut: What cuts the reference of a cloned voice; ffmpeg where none is given.
    """
    voice = voice or Voice(home, env=env)
    cut = cut or ffmpeg_cutter(Path.cwd(), Path(tempfile.gettempdir()) / "clavilux-voice")

    def told(document: Mapping[str, Any]) -> None:
        if args.json:
            answer(document)
        else:
            say(_plain(document))

    try:
        what = args.what
        if what == "status":
            told(voice.status())
        elif what == "settings":
            told(voice.changed(_given(read_input)))
        elif what == "install":
            if getattr(args, "accept_licence", False):
                voice.changed({"licence_accepted": True})
            voice.install(told)
        elif what == "uninstall":
            voice.uninstall()
            told({"result": "removed"})
        elif what == "start":
            voice.start(told)
            told({"result": "running"})
        elif what == "stop":
            voice.stop()
            told({"result": "stopped"})
        elif what == "say":
            asked = wanted(_given(read_input))
            told({"result": asyncio.run(voice.say(asked, told, cut))})
        elif args.save:
            told(asyncio.run(voice.saved(_given(read_input), cut)))
        elif args.delete is not None:
            told(voice.deleted(args.delete))
        else:
            told(voice.voices())
    except VoiceError as error:
        if args.json:
            told(error.told())
        else:
            (tell or say)(_plain(error.told()))
        return 1
    return 0

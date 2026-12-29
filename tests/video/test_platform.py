"""The editing studio runs on Windows and macOS; elsewhere it says so instead of failing."""

import argparse
import json
import logging
import sys
from pathlib import Path
from typing import cast

import pytest

import clavilux.tools
import clavilux.video
from clavilux.agent import RUNTIME_FACTS, Agent, Facts
from clavilux.apps import video_command
from clavilux.kernel import Context
from clavilux.tools import TOOLS
from clavilux.video.engine import NOT_FOUND, NOT_HERE

HERE = ["win32", "darwin"]
"""Where the studio runs: their packages bring the engine."""

ELSEWHERE = ["linux"]

VIDEO_TOOLS = {"video_info", "video_edit", "video_render", "video_apply", "video_loudness"}


def parsed(*argv: str) -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    video_command.arguments(parser)
    return parser.parse_args(argv)


def told(ctx: Context) -> dict[str, str]:
    facts = Facts(cast("Agent", object()))
    ctx.emit(RUNTIME_FACTS, facts)
    return facts.lines


@pytest.mark.parametrize("platform", HERE)
async def test_on_windows_and_macos_the_tools_are_offered(
    ctx: Context, monkeypatch: pytest.MonkeyPatch, platform: str
) -> None:
    monkeypatch.setattr(sys, "platform", platform)
    await ctx.plugin(clavilux.tools)
    await ctx.plugin(clavilux.video, {"enabled": True})
    assert set(ctx.use(TOOLS).registry) >= VIDEO_TOOLS
    assert "video editing" not in told(ctx)


@pytest.mark.parametrize("platform", ELSEWHERE)
async def test_elsewhere_no_tool_is_offered_and_the_model_is_told_why(
    ctx: Context,
    monkeypatch: pytest.MonkeyPatch,
    caplog: pytest.LogCaptureFixture,
    platform: str,
) -> None:
    monkeypatch.setattr(sys, "platform", platform)
    await ctx.plugin(clavilux.tools)
    with caplog.at_level(logging.WARNING, logger="clavilux.video"):
        await ctx.plugin(clavilux.video, {"enabled": True})
    assert not [name for name in ctx.use(TOOLS).registry if name.startswith("video_")]
    assert told(ctx)["video editing"] == (
        "not here: video editing currently needs Windows or macOS; there are no video tools"
    )
    assert caplog.messages == [f"clavilux: {NOT_HERE}"]


async def test_a_plugin_that_is_not_enabled_explains_how_to_turn_it_on(
    ctx: Context, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(sys, "platform", "linux")
    await ctx.plugin(clavilux.tools)
    await ctx.plugin(clavilux.video, {"enabled": False})
    assert "Studio tools are off." in told(ctx)["video editing"]


@pytest.mark.parametrize("platform", ELSEWHERE)
@pytest.mark.parametrize(
    "argv",
    [
        ("info", "film"),
        ("render", "film"),
        ("engine", "--project", "film"),
        ("migrate", "--workspace", "."),
    ],
)
def test_elsewhere_every_command_says_windows_or_macos_is_needed(
    monkeypatch: pytest.MonkeyPatch,
    platform: str,
    argv: tuple[str, ...],
    capsys: pytest.CaptureFixture[str],
) -> None:
    monkeypatch.setattr(sys, "platform", platform)
    said: list[str] = []
    assert video_command.run(parsed(*argv), said.append) == 2
    assert said == []
    assert (
        capsys.readouterr().err.strip()
        == "clavilux: video editing currently needs Windows or macOS"
    )


@pytest.mark.parametrize("what", ["engine", "migrate"])
def test_elsewhere_a_command_that_answers_in_json_says_it_in_json(
    monkeypatch: pytest.MonkeyPatch, what: str
) -> None:
    monkeypatch.setattr(sys, "platform", "linux")
    said: list[str] = []
    argv = ("--project", "film") if what == "engine" else ("--workspace", ".")
    assert video_command.run(parsed(what, *argv, "--json"), said.append) == 2
    assert [json.loads(line) for line in said] == [{"error": NOT_HERE}]


@pytest.mark.parametrize("platform", HERE)
def test_on_windows_and_macos_a_command_goes_on_to_look_for_the_engine(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    platform: str,
    capsys: pytest.CaptureFixture[str],
) -> None:
    monkeypatch.setattr(sys, "platform", platform)
    monkeypatch.chdir(tmp_path)
    monkeypatch.delenv("CLAVILUX_ENGINE", raising=False)
    monkeypatch.setenv("PATH", "")
    said: list[str] = []
    assert video_command.run(parsed("engine", "--project", "film"), said.append) == 2
    assert said == []
    assert capsys.readouterr().err.strip() == f"clavilux: {NOT_FOUND}"

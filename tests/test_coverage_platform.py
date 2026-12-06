"""Which lines coverage counts on each platform: ``tests/support/coverage_platform.py``."""

import ast
import re
import sys
from pathlib import Path

import pytest
from coverage.config import CoverageConfig
from coverage.misc import join_regex
from coverage.parser import PythonParser
from coverage.plugin_support import Plugins

BEGINNINGS = {
    "windows": 'if sys.platform == "win32":  # pragma: windows only',
    "posix": "else:  # pragma: posix only",
    "macos": 'if sys.platform == "darwin":  # pragma: macos only',
    "every": "if found is None:",
}
"""Lines that begin a block of code, by the platforms that the block is marked for."""

SOURCE = Path(__file__).resolve().parents[1] / "src" / "columbina"
"""The package whose lines are counted."""

DONE_MORE_ON_MACOS = {
    "spelled": (SOURCE / "spelling.py", ["def spelled(path: Path) -> Path:", "return path"]),
    "synced": (
        SOURCE / "files.py",
        ["def synced(descriptor: int) -> None:", "os.fsync(descriptor)"],
    ),
    "_room": (
        SOURCE / "worktrees.py",
        ["def _room(directory: Path, free: int, needed: int) -> int:", "return free"],
    ),
    "_as_on_the_disk": (
        SOURCE / "video" / "grading.py",
        [
            "def _as_on_the_disk(roots: Sequence[LutRoot], name: str) -> str:",
            'name = name.replace("\\\\", "/")',
            "return name",
        ],
    ),
}
"""Functions that do more on macOS than elsewhere: their files, and the lines that run anywhere."""


def left_out_on(platform: str, monkeypatch: pytest.MonkeyPatch) -> list[str]:
    """The patterns of the lines that coverage leaves out on a platform, with the plugin loaded."""
    config = CoverageConfig()
    plugins = Plugins()
    with monkeypatch.context() as running:
        running.setattr(sys, "platform", platform)
        # As coverage loads the plugins that it is told of, and has them change what it is told.
        plugins.load_from_config(["support.coverage_platform"], config)
        for plugin in plugins.configurers:
            plugin.configure(config)
    excluded = config.get_option("report:exclude_lines")
    assert isinstance(excluded, list)
    return [str(one) for one in excluded]


def counted_of(path: Path, function: str, left_out: list[str]) -> list[str]:
    """The statements of a function that coverage counts, as they are written, without indent."""
    source = path.read_text(encoding="utf-8")
    parser = PythonParser(text=source, filename=str(path), exclude=join_regex(left_out))
    parser.parse_source()
    defined = next(
        node
        for node in ast.walk(ast.parse(source))
        if isinstance(node, ast.FunctionDef) and node.name == function
    )
    lines = source.splitlines()
    within = range(defined.lineno, (defined.end_lineno or defined.lineno) + 1)
    return [lines[number - 1].strip() for number in sorted(parser.statements) if number in within]


@pytest.mark.parametrize(
    ("platform", "counted"),
    [
        ("darwin", ["posix", "macos", "every"]),
        ("linux", ["posix", "every"]),
        ("win32", ["windows", "every"]),
    ],
)
def test_a_block_is_counted_on_the_platforms_that_it_is_marked_for_or_on_every_one(
    monkeypatch: pytest.MonkeyPatch, platform: str, counted: list[str]
) -> None:
    patterns = left_out_on(platform, monkeypatch)

    assert [
        name
        for name, line in BEGINNINGS.items()
        if not any(re.search(pattern, line) for pattern in patterns)
    ] == counted


@pytest.mark.parametrize("function", list(DONE_MORE_ON_MACOS))
def test_a_function_that_does_more_on_macos_is_counted_whole_there(
    monkeypatch: pytest.MonkeyPatch, function: str
) -> None:
    path, _ = DONE_MORE_ON_MACOS[function]

    counted = counted_of(path, function, left_out_on("darwin", monkeypatch))

    assert counted == counted_of(path, function, CoverageConfig().exclude_list)


@pytest.mark.parametrize("platform", ["linux", "win32"])
@pytest.mark.parametrize("function", list(DONE_MORE_ON_MACOS))
def test_what_macos_alone_runs_of_a_function_is_left_out_on_the_other_platforms(
    monkeypatch: pytest.MonkeyPatch, platform: str, function: str
) -> None:
    path, anywhere = DONE_MORE_ON_MACOS[function]

    counted = counted_of(path, function, left_out_on(platform, monkeypatch))

    assert counted == anywhere

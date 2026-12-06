"""Tells coverage which lines cannot run on the platform it is measuring.

Code that only one platform can run says so on the line that begins it::

    if sys.platform == "win32":  # pragma: windows only
        ...
    else:  # pragma: posix only
        ...
        if sys.platform == "darwin":  # pragma: macos only
            ...

Each block is counted where it can run and left out where it cannot: a block
of POSIX is counted on Linux and on macOS, and one of macOS on macOS alone.
Without this, every such block would have to be left out everywhere, and a line
that no test reaches on its own platform would go unnoticed.

Coverage loads this module before it measures anything, so it imports nothing
of the package under test. It is found by its dotted name from the root of the
repository, which is why coverage is run as ``python -m coverage``.
"""

import sys
from typing import Any

from coverage import CoveragePlugin
from coverage.plugin_support import Plugins
from coverage.types import TConfigurable

__all__ = ["coverage_init"]


def _elsewhere(platform: str) -> tuple[str, ...]:
    """Return the marks of the lines that cannot run on a platform that ``sys.platform`` names."""
    if platform == "win32":
        return ("posix", "macos")
    if platform == "darwin":
        return ("windows",)
    return ("windows", "macos")


class _Platform(CoveragePlugin):
    """Leaves out the lines that are marked for another platform."""

    def configure(self, config: TConfigurable) -> None:
        excluded = config.get_option("report:exclude_lines")
        assert isinstance(excluded, list)
        marks = [rf"#\s*pragma: {name} only" for name in _elsewhere(sys.platform)]
        config.set_option("report:exclude_lines", [*excluded, *marks])


def coverage_init(reg: Plugins, options: dict[str, Any]) -> None:
    """Register the plugin. Coverage calls this by name."""
    reg.add_configurer(_Platform())

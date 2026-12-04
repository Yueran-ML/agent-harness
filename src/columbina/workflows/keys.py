"""Stable call identities prevent reuse of a result for different requested work."""

import hashlib
import json
from dataclasses import asdict, dataclass

from pydantic import JsonValue

KEY_VERSION = "v1"
MERGES = f"{KEY_VERSION}m:"
"""How the key of every merge() call begins (see digest)."""


@dataclass(frozen=True, slots=True)
class CallContent:
    """Only semantic inputs belong to a key; labels and resolved models do not."""

    prompt: str
    schema: JsonValue
    model: str | None
    effort: str | None
    agent_type: str | None
    isolation: str | None
    read: tuple[str, ...]
    cwd: str | None

    def canonical(self) -> str:
        """Use the eight named fields with stable JSON key order and Unicode text."""
        return json.dumps(asdict(self), sort_keys=True, separators=(",", ":"), ensure_ascii=False)


@dataclass(frozen=True, slots=True)
class WorktreeContent:
    """A script's worktree is named by what the script asked: its name and requested base."""

    name: str
    base: str | None

    def canonical(self) -> str:
        """Use both fields with stable JSON key order and Unicode text."""
        return json.dumps(asdict(self), sort_keys=True, separators=(",", ":"), ensure_ascii=False)


@dataclass(frozen=True, slots=True)
class MergeContent:
    """A merge is named by the worktree merged and the worktree it goes into, if any."""

    worktree: str
    into: str | None

    def canonical(self) -> str:
        """Use both fields with stable JSON key order and Unicode text."""
        return json.dumps(asdict(self), sort_keys=True, separators=(",", ":"), ensure_ascii=False)


Content = CallContent | WorktreeContent | MergeContent


def digest(content: Content) -> str:
    """Hash canonical inputs so changed work cannot receive an old cached result.

    Agent calls are "v1:", worktree() calls "v1w:" and merge() calls "v1m:": a call of
    one kind can never take the recorded value of another.
    """
    if isinstance(content, WorktreeContent):
        kind = "w"
    elif isinstance(content, MergeContent):
        kind = "m"
    else:
        kind = ""
    return f"{KEY_VERSION}{kind}:" + hashlib.sha256(content.canonical().encode("utf-8")).hexdigest()


class Keys:
    """Number identical calls independently in the order this run issues them."""

    def __init__(self) -> None:
        self._counts: dict[str, int] = {}

    def preview(self, content: Content) -> str:
        """Read the next identity without counting a call that admission may refuse."""
        identity = digest(content)
        return f"{identity}#{self._counts.get(identity, 0)}"

    def key(self, content: Content) -> str:
        """Return the content identity followed by its zero-based occurrence."""
        identity = digest(content)
        index = self._counts.get(identity, 0)
        self._counts[identity] = index + 1
        return f"{identity}#{index}"

"""Stable call identities prevent reuse of a result for different requested work."""

import hashlib
import json
from dataclasses import asdict, dataclass

from pydantic import JsonValue

KEY_VERSION = "v1"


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


def digest(content: CallContent) -> str:
    """Hash canonical call inputs so changed work cannot receive an old cached result."""
    return f"{KEY_VERSION}:" + hashlib.sha256(content.canonical().encode("utf-8")).hexdigest()


class Keys:
    """Number identical calls independently in the order this run issues them."""

    def __init__(self) -> None:
        self._counts: dict[str, int] = {}

    def preview(self, content: CallContent) -> str:
        """Read the next identity without counting a call that admission may refuse."""
        identity = digest(content)
        return f"{identity}#{self._counts.get(identity, 0)}"

    def key(self, content: CallContent) -> str:
        """Return the content identity followed by its zero-based occurrence."""
        identity = digest(content)
        index = self._counts.get(identity, 0)
        self._counts[identity] = index + 1
        return f"{identity}#{index}"

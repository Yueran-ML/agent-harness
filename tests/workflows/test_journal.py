"""Replay uses only complete, valid journal lines and retains checkout identity."""

import asyncio
import io
import json
import threading
from pathlib import Path
from typing import BinaryIO, cast

import pytest

from clavilux.workflows.journal import (
    BegunLine,
    DeliveredLine,
    EndedLine,
    FinishedLine,
    IssuedLine,
    JournalError,
    JournalFile,
    JournalLine,
    StartedLine,
    read_journal,
)
from clavilux.workflows.records import UsageRecord, WorktreeLine


def issued(key: str = "k", index: int = 0) -> IssuedLine:
    return IssuedLine(key=key, index=index, label=key, phase=None, cached=False, at=1)


def ended(key: str = "k", **changes: object) -> EndedLine:
    return EndedLine.model_validate(
        {
            "key": key,
            "outcome": "done",
            "value": "你好",
            "usage": {"output_tokens": 3},
            "money": {"USD": 1},
            "unpriced": ["fake/m"],
            "steps": 2,
            "reason": None,
            "session_id": "s",
            "cwd": "cwd",
            "worktree": None,
            "changed": [],
            "taken_from": None,
            "at": 3,
            **changes,
        }
    )


def lines() -> list[JournalLine]:
    tree = WorktreeLine(name="n", branch="b", path="p", base="base", head=None, kept=False)
    return [
        BegunLine(run="run", resumed_from=None, at=0),
        issued(),
        StartedLine(key="k", session_id="s", cwd="cwd", worktree=tree, model="m", at=2),
        ended(worktree=tree.model_dump()),
        DeliveredLine(key="k", order=0, at=4),
        FinishedLine(status="completed", at=5),
    ]


async def test_append_flush_sync_and_round_trip(tmp_path: Path) -> None:
    path = tmp_path / "journal.jsonl"
    journal = JournalFile.create(path)
    for line in lines():
        journal.append(line)
        assert path.read_bytes().endswith(b"\n")
    await journal.sync()
    journal.close()
    journal.close()
    replay = read_journal(path, "run")
    assert replay.run_id == "run"
    assert replay.finished == "completed"
    assert replay.order == ("k",)
    recorded = replay.calls["k"]
    assert recorded.key == recorded.label == "k"
    assert recorded.index == 0
    assert recorded.phase is None
    assert recorded.order == 0
    assert recorded.started is not None
    assert recorded.started.worktree is not None
    assert recorded.started.worktree.base == "base"
    assert recorded.ended is not None
    assert recorded.ended.usage == UsageRecord(output_tokens=3)
    with pytest.raises(JournalError, match="cannot create"):
        JournalFile.create(path)
    with pytest.raises(JournalError, match="cannot append"):
        journal.append(issued("second"))
    with pytest.raises(JournalError, match="cannot sync"):
        await journal.sync()


def test_every_byte_cut_of_last_unicode_line_keeps_only_complete_lines(tmp_path: Path) -> None:
    path = tmp_path / "journal.jsonl"
    prefix = (issued().model_dump_json() + "\n").encode()
    tail = (ended().model_dump_json() + "\n").encode()
    for cut in range(len(tail)):
        path.write_bytes(prefix + tail[:cut])
        replay = read_journal(path, "run")
        assert replay.calls["k"].ended is None
    path.write_bytes(prefix + tail)
    assert read_journal(path, "run").calls["k"].ended == ended()


def test_unknown_fields_and_line_types_are_skipped_recursively(tmp_path: Path) -> None:
    path = tmp_path / "journal.jsonl"
    raw = ended().model_dump()
    raw["extra"] = 1
    raw["usage"]["extra"] = 1
    raw["worktree"] = {
        "name": "n",
        "branch": "b",
        "path": "p",
        "base": "h",
        "head": None,
        "kept": True,
        "extra": 1,
    }
    path.write_text(
        issued().model_dump_json()
        + '\n{"type":"future","at":2,"data":{}}\n'
        + json.dumps(raw)
        + "\n",
        encoding="utf-8",
    )
    recorded = read_journal(path, "run").calls["k"]
    assert recorded.ended is not None
    assert recorded.ended.worktree is not None
    assert recorded.ended.worktree.kept
    assert recorded.ended.usage.runtime().output_tokens == 3


@pytest.mark.parametrize(
    "bad",
    [
        b"{bad\n",
        b"\xff\n",
        b"[]\n",
        b'{"type":"ended","at":2}\n',
        b'{"type":"finished","status":"future","at":3}\n',
        b'{"type":"begun","v":2,"run":"run","resumed_from":null,"at":0}\n',
        b'{"type":"begun","run":"other","resumed_from":null,"at":0}\n',
    ],
)
def test_malformed_known_lines_stop_at_the_valid_prefix(
    tmp_path: Path, caplog: pytest.LogCaptureFixture, bad: bytes
) -> None:
    path = tmp_path / "journal.jsonl"
    path.write_bytes(
        (issued().model_dump_json() + "\n").encode()
        + bad
        + (ended().model_dump_json() + "\n").encode()
    )
    assert read_journal(path, "run").calls["k"].ended is None
    assert "stops at line 2" in caplog.text


def test_unissued_progress_duplicate_issue_and_premature_delivery_stop_recovery(
    tmp_path: Path,
) -> None:
    path = tmp_path / "journal.jsonl"
    for sequence in (
        [ended()],
        [issued(), issued()],
        [issued(), DeliveredLine(key="k", order=0, at=2)],
    ):
        path.write_text(
            "".join(line.model_dump_json() + "\n" for line in sequence), encoding="utf-8"
        )
        replay = read_journal(path, "run")
        assert replay.order == ()
        assert all(call.ended is None for call in replay.calls.values())


def test_latest_end_and_recorded_delivery_order_are_recovered(tmp_path: Path) -> None:
    path = tmp_path / "journal.jsonl"
    sequence = [
        issued(),
        issued("b", 1),
        ended(),
        ended("b"),
        ended(value="latest"),
        DeliveredLine(key="b", order=0, at=4),
        DeliveredLine(key="k", order=1, at=5),
    ]
    path.write_text("".join(line.model_dump_json() + "\n" for line in sequence), encoding="utf-8")
    replay = read_journal(path, "run")
    assert replay.order == ("b", "k")
    assert replay.calls["k"].ended == ended(value="latest")
    assert replay.finished is None


def test_missing_journal_is_an_error(tmp_path: Path) -> None:
    with pytest.raises(JournalError, match="cannot read"):
        read_journal(tmp_path / "missing", "run")


class Broken(io.BytesIO):
    def close(self) -> None:
        super().close()
        raise OSError("close failed")


def test_close_errors_are_reported() -> None:
    journal = JournalFile(Path("memory"), cast(BinaryIO, Broken()))
    with pytest.raises(JournalError, match="close failed"):
        journal.close()


async def test_sync_waits_for_worker_after_repeated_cancellation(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    entered = threading.Event()
    released = threading.Event()

    def sync(descriptor: int) -> None:
        entered.set()
        released.wait(5)

    monkeypatch.setattr("clavilux.workflows.journal.synced", sync)
    journal = JournalFile.create(tmp_path / "journal")
    running = asyncio.create_task(journal.sync())
    await asyncio.to_thread(entered.wait, 5)
    running.cancel()
    await asyncio.sleep(0)
    running.cancel()
    await asyncio.sleep(0)
    assert not running.done()
    released.set()
    with pytest.raises(asyncio.CancelledError):
        await running
    journal.close()


async def test_sync_worker_error_is_reported(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def sync(descriptor: int) -> None:
        raise OSError("disk failure")

    monkeypatch.setattr("clavilux.workflows.journal.synced", sync)
    journal = JournalFile.create(tmp_path / "journal")
    with pytest.raises(JournalError, match="disk failure"):
        await journal.sync()
    journal.close()

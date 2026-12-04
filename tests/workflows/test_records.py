"""Disk compatibility, policy snapshots, atomic records and crash ownership."""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path
from typing import Literal

import pytest
from pydantic import ValidationError

from columbina.llm import CallConfig, Usage
from columbina.permissions import PolicyLease, RuleSet
from columbina.permissions.rules import Rule
from columbina.prices import Money
from columbina.project_policy import ProjectOrigins
from columbina.workflows.records import (
    RUN_ID,
    AgentRecord,
    CallRecord,
    CountsRecord,
    LimitsRecord,
    MoneyRecord,
    PolicyLeaseRecord,
    RuleRecord,
    RunRecord,
    RunStore,
    RunStoreError,
    SourceRecord,
    UsageRecord,
    WorktreeLine,
    new_run_id,
)
from columbina.workflows.types import WorktreeNote
from support.links import link_directory


def sample(cwd: Path, suffix: str = "12345678", *, created: int = 1000) -> RunRecord:
    return RunRecord(
        id=f"wr-20261130T000000-{suffix}",
        name="review",
        description="Review changes.",
        status="running",
        parent_session="parent",
        cwd=str(cwd),
        source=SourceRecord(kind="inline"),
        chain_id="chain",
        task_seq=7,
        created_at=created,
        call=CallRecord(provider="fake", model="small"),
        sandbox="workspace-write",
        limits=LimitsRecord(
            concurrent=2, agents=10, items=30, agent_steps=20, agent_seconds=60, run_seconds=120
        ),
    )


def lease(root: Path) -> PolicyLease:
    return PolicyLease(
        "parent",
        ProjectOrigins(root / "sub", root, root, root / "child"),
        "workspace-write",
        True,
        RuleSet((Rule("read", ".env"),), (Rule("read", "private/**"),), (Rule("read"),)),
    )


def test_runtime_models_round_trip_without_unknown_disk_fields(tmp_path: Path) -> None:
    usage = Usage(input_tokens=1, output_tokens=2, cache_read_tokens=3, cache_write_tokens=4)
    call = CallConfig(provider="fake", model="m", reasoning="max", options={"future": [1]})
    money = Money(currency="USD", amount=1.25)
    assert UsageRecord.of(usage).runtime() == usage
    assert CallRecord.of(call).runtime() == call
    assert MoneyRecord.of(money).runtime() == money
    assert UsageRecord.model_validate({"output_tokens": 3, "extra": True}).runtime() == Usage(
        output_tokens=3
    )
    assert CallRecord.model_validate({"provider": "a", "model": "b", "extra": {}}).runtime() == (
        CallConfig(provider="a", model="b")
    )
    assert MoneyRecord.model_validate({"currency": "EUR", "amount": 3, "future": 1}).runtime() == (
        Money(currency="EUR", amount=3)
    )
    note = WorktreeNote("n", "b", str(tmp_path), "base", None, False)
    assert WorktreeLine.of(note).runtime() == note
    assert PolicyLeaseRecord.of(lease(tmp_path)).runtime() == lease(tmp_path)


def test_nested_unknown_fields_are_tolerated_without_strict_runtime_models(tmp_path: Path) -> None:
    raw = sample(tmp_path).model_dump()
    raw.update(
        {
            "unknown": 42,
            "usage": {"input_tokens": 2, "unknown": 1},
            "call": {"provider": "fake", "model": "m", "unknown": 1},
            "phases": [{"title": "Find", "unknown": 1}],
            "held": {"why": "limit", "said": "wait", "code": "USAGE_LIMIT", "unknown": 1},
            "agents": [
                {
                    "key": "k",
                    "index": 0,
                    "label": "find",
                    "state": "interrupted",
                    "queued_at": 2,
                    "usage": {"output_tokens": 3, "unknown": 1},
                    "unknown": 1,
                }
            ],
            "kept": [{"name": "n", "branch": "b", "path": "p", "label": "l", "key": "k", "u": 1}],
            "counts": {"interrupted": 1, "unknown": 1},
            "notice": {"text": "done", "delivered": False, "unknown": 1},
            "fallback": {"chain_used": 9, "task_used": 10, "unknown": True, "extra": 1},
        }
    )
    raw["source"]["unknown"] = 1
    raw["limits"]["unknown"] = 1
    policy = PolicyLeaseRecord.of(lease(tmp_path)).model_dump()
    policy["extra"] = True
    policy["origins"]["extra"] = True
    policy["rules"]["extra"] = True
    policy["rules"]["deny"][0]["extra"] = True
    raw["policy"] = policy
    record = RunRecord.model_validate_json(json.dumps(raw))
    assert record.policy is not None
    assert record.policy.runtime() == lease(tmp_path)
    assert record.call.runtime().model == "m"
    assert record.agents[0].usage.runtime().output_tokens == 3
    assert record.fallback.unknown
    assert "extra" not in record.model_dump_json()


@pytest.mark.parametrize(
    ("field", "value"),
    [
        ("sandbox", "future-mode"),
        ("plan", "false"),
        ("parent_session_id", ""),
        ("rules", {"allow": []}),
        ("origins", {"parent_cwd": "relative"}),
    ],
)
def test_malformed_or_unknown_policy_never_becomes_authority(
    tmp_path: Path, field: str, value: object
) -> None:
    raw = PolicyLeaseRecord.of(lease(tmp_path)).model_dump()
    raw[field] = value
    with pytest.raises(ValidationError):
        PolicyLeaseRecord.model_validate(raw)


@pytest.mark.parametrize(
    ("tool", "pattern"),
    [
        ("", None),
        ("read(x)", None),
        ("read ", None),
        ("bad?", None),
        ("read", " "),
    ],
)
def test_bad_rule_fields_do_not_lose_their_restrictions(tool: str, pattern: str | None) -> None:
    with pytest.raises(ValidationError):
        RuleRecord(tool=tool, pattern=pattern)


def test_relative_policy_origin_is_refused(tmp_path: Path) -> None:
    raw = PolicyLeaseRecord.of(lease(tmp_path)).model_dump()
    raw["origins"]["mapped_cwd"] = "relative"
    with pytest.raises(ValidationError, match="absolute"):
        PolicyLeaseRecord.model_validate(raw)


@pytest.mark.parametrize(
    ("field", "value"),
    [
        ("v", 2),
        ("status", "future-state"),
        ("delivery", "future-delivery"),
        ("stop_cause", "future-cause"),
        ("sandbox", "future-mode"),
        ("agents", [{"key": "k", "index": 0, "label": "l", "queued_at": 0, "state": "future"}]),
    ],
)
def test_future_states_and_versions_fail_closed(tmp_path: Path, field: str, value: object) -> None:
    raw = sample(tmp_path).model_dump()
    raw[field] = value
    with pytest.raises(ValidationError):
        RunRecord.model_validate(raw)


def test_legacy_absent_policy_is_absent_not_an_allow_all_lease(tmp_path: Path) -> None:
    assert sample(tmp_path).policy is None
    with pytest.raises(ValidationError):
        sample(tmp_path).__setattr__("name", "changed")


def test_identifiers_are_utc_unique_and_cannot_escape_the_store(tmp_path: Path) -> None:
    first, second = new_run_id(0), new_run_id(0)
    assert first != second
    assert first.startswith("wr-19700101T000000-")
    assert RUN_ID.fullmatch(first)
    store = RunStore(tmp_path)
    for bad in ("../outside", "wr-20261130T000000-12345678/next", first + "\n"):
        with pytest.raises(RunStoreError, match="not a run id"):
            store.files(tmp_path, bad)


def test_create_atomic_write_and_once_only_files(tmp_path: Path) -> None:
    store = RunStore(tmp_path / "runs")
    record = sample(tmp_path / "project")
    files = store.create(record, "META = {}\n", {"text": "你好"})
    assert files.directory.parent == store.workspace(Path(record.cwd))
    assert files.script.read_text(encoding="utf-8") == "META = {}\n"
    assert json.loads(files.args.read_text(encoding="utf-8")) == {"text": "你好"}
    assert store.read(files).script == str(files.script)
    changed = record.model_copy(update={"status": "completed", "resumed_by": "successor"})
    store.write(files, changed)
    assert store.read(files).resumed_by == "successor"
    assert not files.record.with_name("run.json.tmp").exists()
    with pytest.raises(RunStoreError, match="cannot create"):
        store.create(record, "replacement", None)
    store.result(files, [1, {"answer": True}])
    with pytest.raises(RunStoreError, match="cannot save"):
        store.result(files, "replacement")
    assert json.loads(files.result.read_text(encoding="utf-8")) == [1, {"answer": True}]
    store.log(files, "first")
    store.log(files, "second")
    lines = files.log.read_text(encoding="utf-8").splitlines()
    assert len(lines) == 2
    assert lines[0].endswith(" first")
    assert lines[1].endswith(" second")


def test_failed_replace_keeps_the_last_complete_record(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    store = RunStore(tmp_path / "runs")
    record = sample(tmp_path)
    files = store.create(record, "script", None)

    def failed(self: Path, target: str | Path) -> Path:
        raise OSError("replace failed")

    monkeypatch.setattr(Path, "replace", failed)
    with pytest.raises(RunStoreError, match="replace failed"):
        store.write(files, record.model_copy(update={"status": "failed"}))
    assert store.read(files).status == "running"
    assert files.record.with_name("run.json.tmp").exists()


@pytest.mark.parametrize("operation", ["read", "write", "log", "lock", "result"])
def test_storage_errors_name_the_operation(tmp_path: Path, operation: str) -> None:
    store = RunStore(tmp_path / "absent")
    record = sample(tmp_path)
    files = store.files(tmp_path, record.id)
    actions = {
        "read": lambda: store.read(files),
        "write": lambda: store.write(files, record),
        "log": lambda: store.log(files, "line"),
        "lock": lambda: store.lock(files),
        "result": lambda: store.result(files, None),
    }
    with pytest.raises(RunStoreError):
        actions[operation]()


def test_non_json_result_is_rejected_before_opening_the_output(tmp_path: Path) -> None:
    store = RunStore(tmp_path / "runs")
    files = store.create(sample(tmp_path), "script", None)
    with pytest.raises(RunStoreError):
        store.result(files, float("nan"))
    assert not files.result.exists()


def test_reader_rejects_corruption_and_mismatched_identity(tmp_path: Path) -> None:
    store = RunStore(tmp_path / "runs")
    record = sample(tmp_path)
    files = store.create(record, "script", None)
    for content in (b"\xff", b"{bad", b"{}"):
        files.record.write_bytes(content)
        with pytest.raises(RunStoreError, match="cannot read"):
            store.read(files)
    files.record.write_text(record.model_copy(update={"id": "another"}).model_dump_json())
    with pytest.raises(RunStoreError, match="does not match"):
        store.read(files)


def test_listing_warns_skips_unreadable_and_sorts_newest_first(
    tmp_path: Path, caplog: pytest.LogCaptureFixture
) -> None:
    store = RunStore(tmp_path / "runs")
    assert store.listed(tmp_path) == []
    older = sample(tmp_path, "11111111", created=1).model_copy(update={"status": "completed"})
    newer = sample(tmp_path, "22222222", created=2).model_copy(update={"status": "stopped"})
    store.create(older, "a", None)
    store.create(newer, "b", None)
    invalid = store.workspace(tmp_path) / "bad-id"
    invalid.mkdir()
    (invalid / "run.json").write_text("{}")
    assert [record.id for _, record in store.listed(tmp_path)] == [newer.id, older.id]
    assert "not a run id" in caplog.text


def test_crash_marking_requires_lock_and_preserves_lineage(tmp_path: Path) -> None:
    store = RunStore(tmp_path / "runs")
    states: tuple[Literal["running", "starting", "waiting", "held", "queued", "done"], ...] = (
        "running",
        "starting",
        "waiting",
        "held",
        "queued",
        "done",
    )
    rows = tuple(
        AgentRecord(key=str(i), index=i, label=state, state=state, queued_at=1)
        for i, state in enumerate(states)
    )
    record = sample(tmp_path).model_copy(
        update={
            "agents": rows,
            "resumed_from": "previous",
            "spend_cursors": {"child": 19},
            "counts": CountsRecord(running=2, waiting=1, held=1, queued=1, done=1),
        }
    )
    files = store.create(record, "script", None)
    lock = store.lock(files)
    assert lock is not None
    assert store.lock(files) is None
    assert store.interrupted(files, record) is record
    lock.release()
    stopped = store.interrupted(files, record)
    assert stopped.status == "interrupted"
    assert stopped.stop_cause == "crash"
    assert [row.state for row in stopped.agents] == ["interrupted"] * 4 + ["queued", "done"]
    assert stopped.counts == CountsRecord(interrupted=4, queued=1, done=1)
    assert stopped.chain_id == "chain"
    assert stopped.task_seq == 7
    assert stopped.resumed_from == "previous"
    assert stopped.spend_cursors == {"child": 19}
    assert stopped.ended_at is not None
    assert stopped.held is None
    assert store.interrupted(files, stopped) is stopped
    # A stale live snapshot must not overwrite a completion written before acquiring the lock.
    complete = stopped.model_copy(update={"status": "completed"})
    store.write(files, complete)
    assert store.interrupted(files, record).status == "completed"
    acquired = store.lock(files)
    assert acquired is not None
    acquired.release()


@pytest.mark.parametrize("cause", ["user", "process", "spend", "failure"])
def test_a_crash_while_stopping_keeps_who_stopped_the_run(
    tmp_path: Path, cause: Literal["user", "process", "spend", "failure"]
) -> None:
    store = RunStore(tmp_path / "runs")
    record = sample(tmp_path).model_copy(update={"status": "stopping", "stop_cause": cause})
    files = store.create(record, "script", None)
    repaired = store.interrupted(files, record)
    assert (repaired.status, repaired.stop_cause) == ("interrupted", cause)
    assert store.read(files).stop_cause == cause


def test_crash_write_failure_releases_the_lock(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    store = RunStore(tmp_path / "runs")
    record = sample(tmp_path)
    files = store.create(record, "script", None)

    def fail(files: object, record: object) -> None:
        raise RunStoreError("write failed")

    monkeypatch.setattr(store, "write", fail)
    with pytest.raises(RunStoreError, match="write failed"):
        store.interrupted(files, record)
    lock = store.lock(files)
    assert lock is not None
    lock.release()


def test_another_process_holding_the_lock_prevents_crash_marking(tmp_path: Path) -> None:
    store = RunStore(tmp_path / "runs")
    record = sample(tmp_path)
    files = store.create(record, "script", None)
    program = (
        "import sys\nfrom pathlib import Path\n"
        "from columbina.session.lock import acquire\n"
        "lock = acquire(Path(sys.argv[1]))\n"
        "assert lock is not None\nprint('held', flush=True)\n"
        "input()\nlock.release()\n"
    )
    with subprocess.Popen(
        [sys.executable, "-c", program, str(files.lock)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    ) as child:
        assert child.stdout is not None
        assert child.stdout.readline().strip() == "held"
        assert store.interrupted(files, record) is record
        _, errors = child.communicate("release\n", timeout=10)
        assert child.returncode == 0, errors
    assert store.interrupted(files, record).status == "interrupted"


def chain_of(store: RunStore, cwd: Path, count: int = 3) -> tuple[RunRecord, ...]:
    identifiers = [f"wr-20261130T000000-{index:08x}" for index in range(count)]
    records = tuple(
        sample(cwd, f"{index:08x}").model_copy(
            update={
                "chain_id": identifiers[0],
                "parent_session": "parent",
                "resumed_from": identifiers[index - 1] if index else None,
                "resumed_by": identifiers[index + 1] if index + 1 < count else None,
            }
        )
        for index in range(count)
    )
    for record in records:
        store.create(record, "return 1", None)
    return records


def test_artifact_authority_follows_the_whole_bidirectional_chain_without_writes(
    tmp_path: Path,
) -> None:
    store = RunStore(tmp_path / "runs")
    records = chain_of(store, tmp_path)
    before = {record.id: store.files(tmp_path, record.id).record.read_bytes() for record in records}
    for record in records:
        assert store.owns(tmp_path, record.id, "parent")
        assert store.owns(tmp_path, record.id, "parent", owner_run_id=records[-1].id)
        assert store.owns(tmp_path, record.id, "parent", owner_run_id=records[0].id)
        assert not store.owns(tmp_path, record.id, "stranger")
        assert not store.owns(tmp_path, record.id, "stranger", owner_run_id=records[-1].id)
    assert before == {
        record.id: store.files(tmp_path, record.id).record.read_bytes() for record in records
    }
    assert not any(store.files(tmp_path, record.id).lock.exists() for record in records)


def test_matching_chain_strings_do_not_grant_an_unlinked_owner(tmp_path: Path) -> None:
    store = RunStore(tmp_path / "runs")
    records = chain_of(store, tmp_path)
    other = sample(tmp_path, "abcdef01").model_copy(
        update={"chain_id": records[0].chain_id, "parent_session": "parent"}
    )
    store.create(other, "return 2", None)
    assert not store.owns(tmp_path, records[0].id, "parent", owner_run_id=other.id)
    assert not store.owns(tmp_path, other.id, "parent", owner_run_id=records[-1].id)


@pytest.mark.parametrize(
    ("index", "field", "value"),
    [
        (0, "resumed_by", None),
        (1, "resumed_from", None),
        (1, "resumed_by", "not-an-id"),
        (2, "resumed_from", "wr-20261130T000000-ffffffff"),
        (0, "chain_id", "other-chain"),
        (2, "chain_id", "other-chain"),
        (0, "parent_session", "another-parent"),
        (2, "parent_session", "another-parent"),
        (2, "cwd", "relative"),
    ],
)
def test_broken_links_carry_no_authority_even_after_a_matching_parent(
    tmp_path: Path, index: int, field: str, value: str | None
) -> None:
    store = RunStore(tmp_path / "runs")
    records = chain_of(store, tmp_path)
    changed = records[index].model_copy(update={field: value})
    store.write(store.files(tmp_path, changed.id), changed)
    anchor = records[0] if index == 1 and field == "resumed_from" else records[1]
    assert not store.owns(tmp_path, anchor.id, "parent")


def test_an_unrelated_workspace_and_malformed_records_have_no_artifact_authority(
    tmp_path: Path,
) -> None:
    store = RunStore(tmp_path / "runs")
    record = chain_of(store, tmp_path, 1)[0]
    files = store.files(tmp_path, record.id)
    wrong = record.model_copy(update={"cwd": str(tmp_path / "elsewhere")})
    store.write(files, wrong)
    assert not store.owns(tmp_path, record.id, "parent")
    files.record.write_text("{broken", encoding="utf-8")
    assert not store.owns(tmp_path, record.id, "parent")
    assert not store.owns(tmp_path, "../elsewhere", "parent")
    assert not store.owns(Path("relative"), record.id, "parent")
    assert not RunStore(Path("relative")).owns(tmp_path, record.id, "parent")


def test_a_cyclic_resume_chain_is_refused_without_a_length_limit(tmp_path: Path) -> None:
    store = RunStore(tmp_path / "runs")
    # More than 64 legitimate resumes must not lose their artifacts.
    records = chain_of(store, tmp_path, 66)
    assert store.owns(tmp_path, records[-1].id, "parent")
    head = records[0].model_copy(update={"resumed_from": records[-1].id})
    tail = records[-1].model_copy(update={"resumed_by": head.id})
    store.write(store.files(tmp_path, head.id), head)
    store.write(store.files(tmp_path, tail.id), tail)
    assert not store.owns(tmp_path, records[0].id, "parent")


def test_a_linked_run_directory_cannot_borrow_a_record_identity(tmp_path: Path) -> None:
    store = RunStore(tmp_path / "runs")
    actual = RunStore(tmp_path / "elsewhere")
    record = chain_of(actual, tmp_path, 1)[0]
    wanted = store.files(tmp_path, record.id)
    wanted.directory.parent.mkdir(parents=True)
    link_directory(wanted.directory, actual.files(tmp_path, record.id).directory)
    assert not store.owns(tmp_path, record.id, "parent")


def test_a_linked_workspace_directory_has_no_artifact_authority(tmp_path: Path) -> None:
    store = RunStore(tmp_path / "runs")
    actual = RunStore(tmp_path / "elsewhere")
    record = chain_of(actual, tmp_path, 1)[0]
    assert actual.owns(tmp_path, record.id, "parent")
    store.home.mkdir()
    link_directory(store.workspace(tmp_path), actual.workspace(tmp_path))
    assert store.files(tmp_path, record.id).record.exists()
    assert not store.owns(tmp_path, record.id, "parent")


def test_the_overflow_summary_replaces_only_its_own_tail(tmp_path: Path) -> None:
    store = RunStore(tmp_path / "runs")
    files = store.create(sample(tmp_path), "script", None)
    store.log(files, "kept")
    at = store.replace_log_tail(files, "the log is full: 1 more lines were dropped")
    store.replace_log_tail(files, "the log is full: 2 more lines were dropped", after=at)
    lines = files.log.read_text(encoding="utf-8").splitlines()
    assert [line.split(" ", 1)[1] for line in lines] == [
        "kept",
        "the log is full: 2 more lines were dropped",
    ]
    with pytest.raises(RunStoreError, match="outside the file"):
        store.replace_log_tail(files, "the log is full", after=files.log.stat().st_size + 1)
    assert len(files.log.read_text(encoding="utf-8").splitlines()) == 2

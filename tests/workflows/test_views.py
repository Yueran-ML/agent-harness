"""Disk snapshots keep the published JSON shape and deterministic script budget."""

import json
from dataclasses import replace
from pathlib import Path

from clavilux.llm import Usage
from clavilux.prices import Money
from clavilux.workflows.records import (
    AgentRecord,
    CountsRecord,
    FallbackRecord,
    HeldRecord,
    PhaseRecord,
    UsageRecord,
)
from clavilux.workflows.views import AgentRow, BudgetView, PhaseView, summary_of
from workflows.test_records import sample


def test_summary_has_exact_protocol_fields_currency_maps_and_json_arrays(tmp_path: Path) -> None:
    record = sample(tmp_path).model_copy(
        update={
            "status": "held",
            "held": HeldRecord(
                why="limit", service="fake", said="wait", resets_at=12, code="USAGE_LIMIT"
            ),
            "usage": UsageRecord(input_tokens=1, output_tokens=99, cache_read_tokens=2),
            "money": {"USD": 1.2},
            "caps": {"USD": 20},
            "chain_spent": {"USD": 3},
            "task_spent": {"USD": 5},
            "task_caps": {"USD": 10},
            "fallback_tokens": 100,
            "fallback": FallbackRecord(chain_used=6, task_used=7, unknown=True),
            "budget_total": 1000,
            "spent0": 10,
            "delivered_output": 20,
            "log_tail": tuple(str(i) for i in range(60)),
            "unpriced": ("fake/m",),
            "script": str(tmp_path / "script.py"),
            "resumed_from": "old",
            "resumed_by": "next",
        }
    )
    view = summary_of(record, here=True)
    assert view.budget == BudgetView(1000, 30)
    assert view.started_at == record.created_at
    data = view.to_json()
    assert set(data) == {
        "run_id",
        "archived",
        "cause",
        "session_id",
        "call_id",
        "name",
        "description",
        "status",
        "held",
        "detail",
        "started_at",
        "ended_at",
        "phases",
        "counts",
        "agents",
        "usage",
        "spent",
        "unpriced",
        "caps",
        "chain_spent",
        "task_spent",
        "task_caps",
        "fallback",
        "budget",
        "log",
        "here",
        "resumed_from",
        "resumed_by",
        "script",
    }
    assert data["spent"] == {"USD": 1.2}
    assert data["chain_spent"] == {"USD": 3.0}
    assert data["task_spent"] == {"USD": 5.0}
    assert data["fallback"] == {"limit": 100, "chain_used": 6, "task_used": 7, "unknown": True}
    assert data["held"] == {
        "why": "limit",
        "service": "fake",
        "said": "wait",
        "resets_at": 12,
        "code": "USAGE_LIMIT",
    }
    assert data["log"] == [str(i) for i in range(10, 60)]
    assert data["phases"] == []
    assert data["unpriced"] == ["fake/m"]
    assert json.loads(json.dumps(data)) == data
    assert replace(view, held=None).to_json()["held"] is None


def test_phases_follow_meta_then_first_use_then_unphased(tmp_path: Path) -> None:
    rows = (
        AgentRecord(key="a", index=0, label="a", phase="Dynamic", state="done", queued_at=1),
        AgentRecord(key="b", index=1, label="b", phase="Find", state="running", queued_at=1),
        AgentRecord(key="c", index=2, label="c", phase="Dynamic", state="cached", queued_at=1),
        AgentRecord(key="d", index=3, label="d", state="interrupted", queued_at=1),
        AgentRecord(key="e", index=4, label="e", phase="Next", state="queued", queued_at=1),
        AgentRecord(key="f", index=5, label="f", phase="Dynamic", state="skipped", queued_at=1),
    )
    record = sample(tmp_path).model_copy(
        update={
            "phases": (PhaseRecord(title="Find", detail="Inspect"), PhaseRecord(title="Empty")),
            "agents": rows,
            "started_at": 0,
            "status": "interrupted",
            "counts": CountsRecord(done=1, running=1, cached=1, interrupted=1, queued=1, skipped=1),
        }
    )
    view = summary_of(record, here=False)
    assert view.started_at == 0
    assert view.agents == 6
    assert not view.here
    assert view.phases == (
        PhaseView("Find", "Inspect", 1, 0, 1, 0, 0),
        PhaseView("Empty", "", 0, 0, 0, 0, 0),
        PhaseView("Dynamic", "", 3, 3, 0, 0, 0),
        PhaseView("Next", "", 1, 0, 0, 0, 1),
        PhaseView("Agents", "", 1, 0, 0, 0, 0, interrupted=1),
    )
    assert view.counts.interrupted == 1
    assert view.to_json()["status"] == "interrupted"


def test_agent_row_serializes_all_fields_and_no_runtime_objects() -> None:
    row = AgentRow(
        "v1:key#0",
        4,
        "find",
        "Find",
        "running",
        "fake/m",
        "child",
        "cwd",
        None,
        12,
        40,
        "grep",
        "grep: TODO",
        100,
        110,
        None,
        Usage(output_tokens=2, cache_read_tokens=3),
        (Money(currency="EUR", amount=0.1),),
        None,
        None,
    )
    data = row.to_json()
    assert set(data) == {
        "key",
        "index",
        "label",
        "phase",
        "state",
        "model",
        "session_id",
        "cwd",
        "worktree",
        "steps",
        "calls",
        "tool",
        "doing",
        "queued_at",
        "started_at",
        "ended_at",
        "usage",
        "spent",
        "result",
        "why",
    }
    assert data["spent"] == {"EUR": 0.1}
    assert data["usage"] == {
        "input_tokens": 0,
        "output_tokens": 2,
        "cache_read_tokens": 3,
        "cache_write_tokens": 0,
    }
    assert json.loads(json.dumps(data)) == data

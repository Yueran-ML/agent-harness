"""Tolerant disk records and atomic, exclusively owned workflow storage."""

from __future__ import annotations

import json
import logging
import os
import re
import time
import uuid
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path
from typing import TYPE_CHECKING, Literal, Self

from pydantic import BaseModel, ConfigDict, Field, JsonValue, ValidationError, field_validator

from clavilux import former
from clavilux.files import synced
from clavilux.llm import CallConfig, Usage
from clavilux.permissions import RuleSet
from clavilux.permissions.rules import Rule, parse_rule
from clavilux.project_policy import ProjectOrigins
from clavilux.sandbox import Mode
from clavilux.session.lock import FileLock, acquire
from clavilux.session.store import workspace_key

from .types import LIVE, AgentState, HeldWhy, RunStatus, StopCause, WorktreeNote

if TYPE_CHECKING:
    from clavilux.permissions import PolicyLease
    from clavilux.prices import Money

logger = logging.getLogger(__name__)
RUN_ID: re.Pattern[str] = re.compile(r"wr-[0-9]{8}T[0-9]{6}-[0-9a-f]{8}\Z")


class DiskRecord(BaseModel, frozen=True):
    """Keep known fields of newer records without admitting new authority or states."""

    model_config = ConfigDict(frozen=True, extra="ignore")


class UsageRecord(DiskRecord, frozen=True):
    """The four disjoint token counters."""

    input_tokens: int = 0
    output_tokens: int = 0
    cache_read_tokens: int = 0
    cache_write_tokens: int = 0

    @classmethod
    def of(cls, usage: Usage) -> Self:
        """Keep just the counters of a runtime usage."""
        return cls.model_validate(usage.model_dump())

    def runtime(self) -> Usage:
        """Construct strict usage only from known fields."""
        return Usage(**self.model_dump())


class CallRecord(DiskRecord, frozen=True):
    """A provider call config whose future fields can be read by older clients."""

    provider: str
    model: str
    context_window: int | None = None
    max_output_tokens: int | None = None
    temperature: float | None = None
    top_p: float | None = None
    seed: int | None = None
    reasoning: Literal["off", "low", "high", "max"] | None = None
    options: dict[str, JsonValue] = Field(default_factory=dict)

    @classmethod
    def of(cls, call: CallConfig) -> Self:
        """Record a runtime call."""
        return cls.model_validate(call.model_dump())

    def runtime(self) -> CallConfig:
        """Construct a strict runtime call with its known options."""
        return CallConfig(**self.model_dump())


class MoneyRecord(DiskRecord, frozen=True):
    """An amount in one currency."""

    currency: str
    amount: float

    @classmethod
    def of(cls, money: Money) -> Self:
        """Record an amount."""
        return cls(currency=money.currency, amount=money.amount)

    def runtime(self) -> Money:
        """Construct the strict runtime amount."""
        from clavilux.prices import Money

        return Money(currency=self.currency, amount=self.amount)


class PhaseRecord(DiskRecord, frozen=True):
    """A phase declared in META or named while the script runs."""

    title: str
    detail: str = ""
    model: str | None = None


class HeldRecord(DiskRecord, frozen=True):
    """Why a run cannot continue yet."""

    why: HeldWhy
    service: str | None = None
    said: str
    resets_at: int | None = None
    code: str | None = None


class SourceRecord(DiskRecord, frozen=True):
    """The source and model choice authority of a script."""

    # A path that a version written as Columbina recorded under .columbina, which is renamed.
    _now = field_validator("path")(former.path_now_of)

    kind: Literal["inline", "file", "saved", "resumed"]
    path: str | None = None
    name: str | None = None
    may_choose_model: bool = False


class ConsentedRecord(DiskRecord, frozen=True):
    """A saved workflow's name as the consent to a run showed it: its place and file then.

    Both are ``None`` where no saved workflow had the name; the file is ``None`` for a built-in
    one, as the preview tells it (``nested_saved``).
    """

    # A path that a version written as Columbina recorded under .columbina, which is renamed.
    _now = field_validator("path")(former.path_now_of)

    name: str
    place: Literal["project", "home", "builtin"] | None = None
    path: str | None = None


class OriginsRecord(DiskRecord, frozen=True):
    """Absolute policy origins, independent of a live parent session."""

    # A path that a version written as Columbina recorded under .columbina, which is renamed.
    _now = field_validator("mapped_cwd")(former.path_now_of)

    parent_cwd: str
    parent_top: str
    common_top: str
    mapped_cwd: str

    @field_validator("parent_cwd", "parent_top", "common_top", "mapped_cwd")
    @classmethod
    def _absolute(cls, path: str) -> str:
        if not Path(path).is_absolute():
            raise ValueError("a policy origin must be an absolute path")
        return path

    def runtime(self) -> ProjectOrigins:
        """Recover the four origin paths."""
        return ProjectOrigins(
            Path(self.parent_cwd),
            Path(self.parent_top),
            Path(self.common_top),
            Path(self.mapped_cwd),
        )


class RuleRecord(DiskRecord, frozen=True):
    """One known tool rule; malformed rules cannot silently become grants."""

    tool: str
    pattern: str | None = None

    @field_validator("tool")
    @classmethod
    def _tool(cls, tool: str) -> str:
        if parse_rule(tool) != Rule(tool):
            raise ValueError("a rule tool must contain only its tool name")
        return tool

    @field_validator("pattern")
    @classmethod
    def _pattern(cls, pattern: str | None) -> str | None:
        if pattern is not None and not pattern.strip():
            raise ValueError("a rule pattern must not be empty")
        return pattern

    def runtime(self) -> Rule:
        """Recover a validated rule without broadening it."""
        return Rule(self.tool, self.pattern)


class RulesRecord(DiskRecord, frozen=True):
    """All three rule groups are required when authority is persisted."""

    deny: tuple[RuleRecord, ...]
    ask: tuple[RuleRecord, ...]
    allow: tuple[RuleRecord, ...]

    def runtime(self) -> RuleSet:
        """Recover immutable rule tuples."""
        return RuleSet(
            tuple(rule.runtime() for rule in self.deny),
            tuple(rule.runtime() for rule in self.ask),
            tuple(rule.runtime() for rule in self.allow),
        )


class PolicyLeaseRecord(DiskRecord, frozen=True):
    """The known parent policy; missing authority requires a fresh parent lease."""

    parent_session_id: str = Field(min_length=1)
    origins: OriginsRecord
    sandbox: Mode
    plan: bool = Field(strict=True)
    rules: RulesRecord

    @classmethod
    def of(cls, lease: PolicyLease) -> Self:
        """Capture a lease without retaining its parent session."""
        origins = lease.origins
        return cls(
            parent_session_id=lease.parent_session_id,
            origins=OriginsRecord(
                parent_cwd=str(origins.parent_cwd),
                parent_top=str(origins.parent_top),
                common_top=str(origins.common_top),
                mapped_cwd=str(origins.mapped_cwd),
            ),
            sandbox=lease.sandbox,
            plan=lease.plan,
            rules=RulesRecord(
                deny=tuple(RuleRecord(tool=r.tool, pattern=r.pattern) for r in lease.rules.deny),
                ask=tuple(RuleRecord(tool=r.tool, pattern=r.pattern) for r in lease.rules.ask),
                allow=tuple(RuleRecord(tool=r.tool, pattern=r.pattern) for r in lease.rules.allow),
            ),
        )

    def runtime(self) -> PolicyLease:
        """Recover the captured ceiling, to intersect with current authority on resume."""
        from clavilux.permissions import PolicyLease

        return PolicyLease(
            self.parent_session_id,
            self.origins.runtime(),
            self.sandbox,
            self.plan,
            self.rules.runtime(),
        )


class LimitsRecord(DiskRecord, frozen=True):
    """Limits fixed when a run starts."""

    concurrent: int
    agents: int
    items: int
    agent_steps: int
    agent_seconds: float
    run_seconds: float


class CountsRecord(DiskRecord, frozen=True):
    """Counts displayed without opening every agent log."""

    queued: int = 0
    running: int = 0
    waiting: int = 0
    held: int = 0
    done: int = 0
    failed: int = 0
    skipped: int = 0
    stopped: int = 0
    cached: int = 0
    interrupted: int = 0


class AgentRecord(DiskRecord, frozen=True):
    """The persisted form of an agent row."""

    # A path that a version written as Columbina recorded under .columbina, which is renamed.
    _now = field_validator("cwd", "worktree")(former.path_now_of)

    key: str
    index: int
    label: str
    phase: str | None = None
    state: AgentState
    model: str | None = None
    session_id: str | None = None
    cwd: str | None = None
    worktree: str | None = None
    steps: int = 0
    calls: int = 0
    tool: str | None = None
    doing: str | None = None
    queued_at: int
    started_at: int | None = None
    ended_at: int | None = None
    usage: UsageRecord = UsageRecord()
    spent: dict[str, float] = Field(default_factory=dict)
    result: str | None = None
    why: str | None = None


class KeptRecord(DiskRecord, frozen=True):
    """An isolated checkout retained for its changes."""

    # A path that a version written as Columbina recorded under .columbina, which is renamed.
    _now = field_validator("path")(former.path_now_of)

    name: str
    branch: str
    path: str
    label: str
    key: str


class WorktreeLine(DiskRecord, frozen=True):
    """Full checkout identity written at both agent start and agent end."""

    # A path that a version written as Columbina recorded under .columbina, which is renamed.
    _now = field_validator("path")(former.path_now_of)

    name: str
    branch: str
    path: str
    base: str
    head: str | None
    kept: bool
    ref: str | None = None

    @classmethod
    def of(cls, note: WorktreeNote) -> Self:
        """Record a runtime checkout note."""
        return cls(
            name=note.name,
            branch=note.branch,
            path=note.path,
            base=note.base,
            head=note.head,
            kept=note.kept,
            ref=note.ref,
        )

    def runtime(self) -> WorktreeNote:
        """Recover a checkout note."""
        return WorktreeNote(
            self.name, self.branch, self.path, self.base, self.head, self.kept, self.ref
        )


class NoticeRecord(DiskRecord, frozen=True):
    """The notice still owed to the parent conversation."""

    text: str
    delivered: bool


class IsolationRecord(DiskRecord, frozen=True):
    """Cumulative checkout consumption, carried into every successor run."""

    calls: int = Field(default=0, ge=0)
    copied_bytes: int = Field(default=0, ge=0)
    kept: tuple[WorktreeLine, ...] = ()


class FallbackRecord(DiskRecord, frozen=True):
    """The last durable allowance snapshot shown in a run summary."""

    limit: int = 1_000_000
    chain_used: int = 0
    task_used: int = 0
    unknown: bool = False


class RunRecord(DiskRecord, frozen=True):
    """A complete version-one run snapshot, with tolerant nested records."""

    # A path that a version written as Columbina recorded under .columbina, which is renamed.
    _now = field_validator("cwd")(former.path_now_of)

    v: Literal[1] = 1
    id: str
    name: str
    description: str
    when_to_use: str | None = None
    phases: tuple[PhaseRecord, ...] = ()
    status: RunStatus
    detail: str | None = None
    held: HeldRecord | None = None
    parent_session: str
    call_id: str | None = None
    cwd: str
    top: str | None = None
    common_top: str | None = None
    policy: PolicyLeaseRecord | None = None
    base: str | None = None
    task_seq: int = -1
    request: str = ""
    source: SourceRecord
    chain_id: str
    stop_cause: StopCause | None = None
    task_caps: dict[str, float] = Field(default_factory=dict)
    raised_task_caps: dict[str, float] = Field(
        default_factory=dict, exclude_if=lambda value: not value
    )
    """The task ceilings that a person raised by continuing a run of this task, by currency;
    a resume within the task keeps them over lower ones. Written if any: older records have
    none, and their resume applies the present ceilings alone."""
    fallback_tokens: int = 1_000_000
    raised_fallback_tokens: int | None = Field(default=None, exclude_if=lambda value: value is None)
    spend_cursors: dict[str, int] = Field(default_factory=dict)
    delivery: Literal["foreground", "background", "silent"] = "background"
    resumed_from: str | None = None
    resumed_by: str | None = None
    archived: bool = False
    reuse_all: bool = Field(default=False, exclude_if=lambda value: not value)
    """A resume that reuses every finished call whose key comes again (§17.4); written if so."""
    ask_merge: bool = Field(default=False, exclude_if=lambda value: not value)
    """A person agreed to the run where approvals ask, so a merge() into the parent checkout
    asks them first; written if so. Older records have none and merge without asking."""
    consented: tuple[ConsentedRecord, ...] | None = Field(
        default=None, exclude_if=lambda value: not value
    )
    """Where each saved workflow that the script names as text lay when the run was agreed to;
    a nested call of another place is refused. Written if there is any: older records, and
    runs of scripts that name none, have none and check nothing."""
    created_at: int
    started_at: int | None = None
    ended_at: int | None = None
    call: CallRecord
    system_prompt: str = ""
    tools: tuple[str, ...] | None = None
    loop: str = "default"
    sandbox: Mode
    plan: bool = False
    approvals: Literal["ask", "never"] = "ask"
    limits: LimitsRecord
    budget_total: int | None = None
    spent0: int = 0
    delivered_output: int = 0
    script: str = ""
    caps: dict[str, float] = Field(default_factory=dict)
    usage: UsageRecord = UsageRecord()
    money: dict[str, float] = Field(default_factory=dict)
    unpriced: tuple[str, ...] = ()
    chain_spent: dict[str, float] = Field(default_factory=dict)
    task_spent: dict[str, float] = Field(default_factory=dict)
    fallback: FallbackRecord = FallbackRecord()
    counts: CountsRecord = CountsRecord()
    agents: tuple[AgentRecord, ...] = ()
    kept: tuple[KeptRecord, ...] = ()
    isolation: IsolationRecord = IsolationRecord()
    log_tail: tuple[str, ...] = ()
    returned: bool = False
    notice: NoticeRecord | None = None

    @property
    def all_kept(self) -> tuple[KeptRecord, ...]:
        """Return visible records and additional paths retained on disk."""
        paths = {item.path for item in self.kept}
        return self.kept + tuple(
            KeptRecord(
                name=item.name,
                branch=item.branch,
                path=item.path,
                label=f"worktree:{item.name}",
                key=f"worktree:{item.name}",
            )
            for item in self.isolation.kept
            if item.path not in paths
        )


def new_run_id(now_ms: int) -> str:
    """Name a run by UTC time and a random suffix, without hashing script contents."""
    return f"wr-{datetime.fromtimestamp(now_ms / 1000, UTC):%Y%m%dT%H%M%S}-{uuid.uuid4().hex[:8]}"


@dataclass(frozen=True, slots=True)
class RunFiles:
    """The files owned by one run."""

    directory: Path
    record: Path
    script: Path
    args: Path
    journal: Path
    log: Path
    result: Path
    lock: Path


class RunStoreError(Exception):
    """A run could not be read or written safely."""


class RunStore:
    """Store runs under their parent workspace, with one writer holding each lock."""

    def __init__(self, home: Path) -> None:
        self.home = home

    def workspace(self, cwd: Path) -> Path:
        """Locate the same workspace identity used by session storage."""
        return self.home / workspace_key(cwd)

    def files(self, cwd: Path, run_id: str) -> RunFiles:
        """Locate a run; a supplied identifier cannot traverse outside the store."""
        if RUN_ID.fullmatch(run_id) is None:
            raise RunStoreError(f"{run_id!r} is not a run id")
        return self.at(self.workspace(cwd) / run_id)

    @staticmethod
    def at(directory: Path) -> RunFiles:
        """Address files in an existing run directory found under the workflow store."""
        return RunFiles(
            directory,
            directory / "run.json",
            directory / "script.py",
            directory / "args.json",
            directory / "journal.jsonl",
            directory / "log.txt",
            directory / "result.json",
            directory / "run.lock",
        )

    def create(self, record: RunRecord, script: str, args: JsonValue) -> RunFiles:
        """Create a new run without replacing any existing script or arguments."""
        files = self.files(Path(record.cwd), record.id)
        try:
            files.directory.mkdir(parents=True, exist_ok=False)
            with files.script.open("x", encoding="utf-8", newline="\n") as output:
                output.write(script)
            with files.args.open("x", encoding="utf-8", newline="\n") as output:
                json.dump(args, output, ensure_ascii=False, allow_nan=False)
            self.write(files, record)
        except (OSError, ValueError) as error:
            raise RunStoreError(f"cannot create run {record.id}: {error}") from error
        return files

    def write(self, files: RunFiles, record: RunRecord) -> None:
        """Flush a complete snapshot before replacing the previous one atomically."""
        temporary = files.record.with_name("run.json.tmp")
        try:
            with temporary.open("w", encoding="utf-8", newline="\n") as output:
                output.write(
                    record.model_copy(update={"script": str(files.script)}).model_dump_json()
                )
                output.flush()
                synced(output.fileno())
            # A Windows reader can briefly block replacement of the snapshot.
            # Keep ownership and the already synced contents while it closes.
            for delay in (0.01, 0.02, 0.04, 0.08, 0.16, 0.32, 0.4, 0):
                try:
                    temporary.replace(files.record)
                    break
                except PermissionError:
                    if os.name != "nt" or not delay:
                        raise
                    time.sleep(delay)
        except OSError as error:
            raise RunStoreError(f"cannot write run {record.id}: {error}") from error

    def read(self, files: RunFiles) -> RunRecord:
        """Read only a known record version and known states."""
        try:
            record = RunRecord.model_validate_json(files.record.read_text(encoding="utf-8"))
        except (OSError, UnicodeError, ValidationError) as error:
            raise RunStoreError(f"cannot read run at {files.directory}: {error}") from error
        if record.id != files.directory.name:
            raise RunStoreError(f"run id {record.id} does not match {files.directory.name}")
        return record

    def owns(
        self,
        cwd: Path,
        run_id: str,
        parent_session_id: str,
        *,
        owner_run_id: str | None = None,
    ) -> bool:
        """Judge one conversation's validated resume chain without changing records.

        A live child supplies its owner's run id as well as that run's parent.
        Neither a known run id nor a matching chain-id string grants access.
        Every link is checked in both directions, including the part beyond the
        first matching parent, so a damaged chain never silently grants a root.
        """
        if not cwd.is_absolute() or not self.home.is_absolute():
            return False
        try:
            workspace = self.workspace(cwd)
            expected = self.home.resolve() / workspace.name
            if workspace.resolve() != expected:
                return False
            normalized = os.path.normcase(os.path.abspath(cwd))  # noqa: PTH100
            records: dict[str, RunRecord] = {}

            def record_of(identifier: str) -> RunRecord:
                if identifier not in records:
                    files = self.files(cwd, identifier)
                    if (
                        files.directory.resolve() != expected / identifier
                        or files.record.resolve() != expected / identifier / "run.json"
                    ):
                        raise RunStoreError("the run's files leave their own directory")
                    record = self.read(files)
                    if (
                        not Path(record.cwd).is_absolute()
                        or os.path.normcase(os.path.abspath(record.cwd)) != normalized  # noqa: PTH100
                        or self.workspace(Path(record.cwd)) != workspace
                    ):
                        raise RunStoreError("the run belongs to another workspace")
                    records[identifier] = record
                return records[identifier]

            first = record_of(run_id)
            if first.parent_session != parent_session_id:
                return False
            chain = first.chain_id
            current = first
            seen: set[str] = set()
            while current.resumed_from is not None:
                if current.id in seen:
                    return False
                seen.add(current.id)
                previous = record_of(current.resumed_from)
                if (
                    previous.chain_id != chain
                    or previous.parent_session != parent_session_id
                    or previous.resumed_by != current.id
                ):
                    return False
                current = previous
            # Each step forward is checked against the step back to it, and the walk begins
            # at the root, which nothing resumes from: so it cannot come round to a run again.
            allowed = False
            while True:
                if current.parent_session == parent_session_id and (
                    owner_run_id is None or current.id == owner_run_id
                ):
                    allowed = True
                if current.resumed_by is None:
                    return allowed
                following = record_of(current.resumed_by)
                if (
                    following.chain_id != chain
                    or following.parent_session != parent_session_id
                    or following.resumed_from != current.id
                ):
                    return False
                current = following
        except (RunStoreError, OSError, RuntimeError, ValueError):
            # Missing, malformed, linked or concurrently replaced records carry
            # no authority. Listing would also mark interrupted runs, so this
            # read path deliberately never calls listed/interrupted or locks.
            return False

    def listed(self, cwd: Path) -> list[tuple[RunFiles, RunRecord]]:
        """List newest first, leaving unreadable directories out with a warning."""
        found: list[tuple[RunFiles, RunRecord]] = []
        for path in self.workspace(cwd).glob("*/run.json"):
            try:
                files = self.files(cwd, path.parent.name)
                record = self.interrupted(files, self.read(files))
            except RunStoreError as error:
                logger.warning("%s", error)
            else:
                found.append((files, record))
        found.sort(key=lambda item: (item[1].created_at, item[1].id), reverse=True)
        return found

    def lock(self, files: RunFiles) -> FileLock | None:
        """Acquire this run's OS lock; None means another owner holds it."""
        try:
            return acquire(files.lock)
        except OSError as error:
            raise RunStoreError(f"cannot lock run at {files.directory}: {error}") from error

    def interrupted(self, files: RunFiles, record: RunRecord) -> RunRecord:
        """Mark abandoned live work only while holding its exclusive lock."""
        if record.status not in LIVE:
            return record
        lock = self.lock(files)
        if lock is None:
            return record
        try:
            current = self.read(files)
            if current.status not in LIVE:
                return current
            now = int(time.time() * 1000)
            rows = tuple(
                row.model_copy(update={"state": "interrupted", "ended_at": now})
                if row.state in {"queued", "starting", "running", "waiting", "held"}
                else row
                for row in current.agents
            )
            counts: dict[str, int] = dict.fromkeys(CountsRecord.model_fields, 0)
            for row in rows:
                counts[row.state] += 1
            changed = current.model_copy(
                update={
                    "status": "interrupted",
                    # A run that a person or the program was stopping stays theirs.
                    "stop_cause": current.stop_cause or "crash",
                    "ended_at": now,
                    "held": None,
                    "agents": rows,
                    "counts": CountsRecord(**counts),
                }
            )
            self.write(files, changed)
            return changed
        finally:
            lock.release()

    def log(self, files: RunFiles, line: str) -> None:
        """Append and flush every complete log line, keeping the full run history."""
        try:
            with files.log.open("a", encoding="utf-8", newline="\n") as output:
                output.write(f"{datetime.now(UTC):%H:%M:%S} {line}\n")
                output.flush()
        except OSError as error:
            raise RunStoreError(
                f"cannot append the log of {files.directory.name}: {error}"
            ) from error

    def replace_log_tail(self, files: RunFiles, line: str, *, after: int | None = None) -> int:
        """Maintain one overflow summary while the caller holds the run's exclusive lock.

        Return its byte offset on first use. Subsequent calls replace only that tail;
        no retained line of the bounded log is read or rewritten.
        """
        try:
            with files.log.open("r+b") as output:
                end = output.seek(0, os.SEEK_END)
                position = end if after is None else after
                if not 0 <= position <= end:
                    raise ValueError("the log tail is outside the file")
                output.seek(position)
                output.write(f"{datetime.now(UTC):%H:%M:%S} {line}\n".encode())
                output.truncate()
                output.flush()
                synced(output.fileno())
            return position
        except (OSError, ValueError) as error:
            raise RunStoreError(f"cannot replace the log tail: {error}") from error

    def result(self, files: RunFiles, value: JsonValue) -> None:
        """Write the returned value once; a second writer cannot replace it."""
        try:
            text = json.dumps(value, ensure_ascii=False, allow_nan=False)
            with files.result.open("x", encoding="utf-8", newline="\n") as output:
                output.write(text)
                output.flush()
                synced(output.fileno())
        except (OSError, ValueError) as error:
            raise RunStoreError(
                f"cannot save the result of {files.directory.name}: {error}"
            ) from error

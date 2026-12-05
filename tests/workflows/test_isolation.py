"""Run-owned worktree lifetimes, cumulative allowances and cancellation at the Git boundary."""

import asyncio
import threading
from collections.abc import Callable
from dataclasses import replace
from pathlib import Path
from typing import Protocol, cast

import pytest

from columbina import worktrees
from columbina.workflows.config import Config
from columbina.workflows.isolation import Isolation, IsolationError, IsolationUsage
from columbina.workflows.types import WorktreeNote
from support.git_repos import GIT, apart, git, needs_git
from support.links import link_directory

pytestmark = needs_git
RUN = "wr-20261130T120000-0123abcd"
OTHER = "wr-20261130T120001-4567abcd"


class GitCommand(Protocol):
    def __call__(self, git: str, where: Path, *arguments: str) -> str: ...


@pytest.fixture
def project(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> Path:
    apart(monkeypatch, tmp_path)
    top = tmp_path / "project"
    (top / "src").mkdir(parents=True)
    git(top, "init", "--quiet")
    (top / "src" / "one.py").write_text("old\n", encoding="utf-8")
    (top / ".gitignore").write_text("cache/\n", encoding="utf-8")
    git(top, "add", "--all")
    git(top, "commit", "--quiet", "-m", "first")
    return top


def manager(tmp_path: Path, **limits: int) -> Isolation:
    return Isolation(lambda path: GIT).for_run(
        RUN,
        Config.model_validate({"home": tmp_path, "min_free_bytes": 0, **limits}),
        changed=lambda usage: None,
    )


async def make(service: Isolation, top: Path, number: int = 1) -> WorktreeNote:
    return await service.made(top, f"0123abcd-{number:03d}", git(top, "rev-parse", "HEAD"))


async def test_issued_numbers_survive_reverse_creation_and_restart(
    project: Path, tmp_path: Path
) -> None:
    saved: list[IsolationUsage] = []
    service = Isolation(lambda path: GIT).for_run(
        RUN, Config(home=tmp_path, min_free_bytes=0), changed=saved.append
    )
    first, second = service.reserve(), service.reserve()
    assert (first, second) == (1, 2)
    assert saved[-1].calls == 2
    later = await make(service, project, second)
    earlier = await make(service, project, first)
    assert service.usage.calls == 2
    assert {note.name for note in service.usage.kept} == {earlier.name, later.name}
    resumed = service.for_run(
        RUN, Config(home=tmp_path, min_free_bytes=0), usage=saved[-1], changed=saved.append
    )
    assert resumed.reserve() == 3
    third = await make(resumed, project, 3)
    assert Path(third.path).is_dir()
    assert resumed.usage.calls == 3


def test_unstarted_isolated_call_reservation_is_durable_and_not_refunded(tmp_path: Path) -> None:
    saved: list[IsolationUsage] = []
    service = Isolation(lambda path: GIT).for_run(
        RUN, Config(home=tmp_path, isolated_calls=2), changed=saved.append
    )
    assert service.reserve() == 1
    resumed = service.for_run(
        RUN, Config(home=tmp_path, isolated_calls=2), usage=saved[-1], changed=saved.append
    )
    assert resumed.reserve() == 2
    with pytest.raises(IsolationError, match="reached 2 isolated calls"):
        resumed.reserve()
    assert saved[-1] == IsolationUsage(2)


def test_failed_reservation_persistence_prevents_further_isolation(tmp_path: Path) -> None:
    def failed(usage: IsolationUsage) -> None:
        raise OSError("reservation disk full")

    service = Isolation(lambda path: GIT).for_run(RUN, Config(home=tmp_path), changed=failed)
    with pytest.raises(IsolationError, match="reservation disk full"):
        service.reserve()
    with pytest.raises(IsolationError, match="no further checkout"):
        service.reserve()
    assert service.usage.calls == 1


@pytest.mark.parametrize("phase", ["estimate", "create"])
async def test_reserving_while_filesystem_work_waits_keeps_the_latest_durable_number(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, phase: str
) -> None:
    service = manager(tmp_path)
    entered, release = threading.Event(), threading.Event()
    copy_size, create = worktrees.copy_size, worktrees.made

    def hold() -> None:
        entered.set()
        assert release.wait(10)

    def estimate(program: str, top: Path) -> int:
        hold()
        return copy_size(program, top)

    def made(program: str, top: Path, name: str, **kwargs: object) -> worktrees.Worktree:
        hold()
        return create(program, top, name, **kwargs)  # pyright: ignore[reportArgumentType]

    if phase == "estimate":
        monkeypatch.setattr(worktrees, "copy_size", estimate)
    else:
        monkeypatch.setattr(worktrees, "made", made)
    assert service.reserve() == 1
    task = asyncio.create_task(make(service, project))
    try:
        assert await asyncio.to_thread(entered.wait, 10)
        assert service.reserve() == 2
    finally:
        release.set()
    note = await task
    assert service.usage == IsolationUsage(2, 0, (note,))


async def test_clean_checkout_is_removed_and_allowance_survives_resume(
    project: Path, tmp_path: Path
) -> None:
    saved: list[IsolationUsage] = []
    service = Isolation(lambda path: GIT).for_run(
        RUN, Config(home=tmp_path, min_free_bytes=0, isolated_calls=1), changed=saved.append
    )
    note = await make(service, project)
    assert note.base == git(project, "rev-parse", "HEAD")
    assert service.usage == IsolationUsage(1, 0, (note,))
    assert saved == [IsolationUsage(1), service.usage]
    assert service.cwd_in(note, project, project / "src") == Path(note.path) / "src"
    ended = await service.finished(note, message="label: work of workflow")
    assert ended == note
    assert not Path(note.path).exists()
    assert service.usage == IsolationUsage(1)
    resumed = service.for_run(
        RUN,
        Config(home=tmp_path, min_free_bytes=0, isolated_calls=1),
        usage=service.usage,
        changed=saved.append,
    )
    with pytest.raises(IsolationError, match="reached 1 isolated calls"):
        await make(resumed, project, 2)
    assert saved[-1] == IsolationUsage(1)


async def test_changed_work_is_committed_with_user_identity_and_never_merged(
    project: Path, tmp_path: Path
) -> None:
    service = manager(tmp_path)
    note = await make(service, project)
    path = Path(note.path)
    (path / "src" / "one.py").write_text("new\n", encoding="utf-8")
    (path / "added").write_text("more\n", encoding="utf-8")
    ended = await service.finished(note, message="editor: the work of the workflow example")
    assert ended.kept
    assert ended.head == git(path, "rev-parse", "HEAD") != note.base
    assert git(path, "status", "--porcelain") == ""
    assert git(path, "log", "-1", "--format=%an <%ae>") == "Test <test@example.com>"
    assert git(path, "log", "-1", "--format=%s") == "editor: the work of the workflow example"
    assert (project / "src" / "one.py").read_text(encoding="utf-8") == "old\n"
    assert not (project / "added").exists()
    resumed = service.for_run(
        RUN, Config(home=tmp_path, min_free_bytes=0), usage=service.usage, changed=lambda use: None
    )
    again = await resumed.finished(ended, message="not another commit")
    assert again == ended
    assert resumed.usage.calls == 1
    assert resumed.usage.kept == (ended,)


async def test_a_retained_checkout_stays_even_after_user_restores_its_base(
    project: Path, tmp_path: Path
) -> None:
    service = manager(tmp_path)
    note = await make(service, project)
    retained = replace(note, kept=True)
    restored = service.for_run(
        RUN,
        Config(home=tmp_path, min_free_bytes=0),
        usage=replace(service.usage, kept=(retained,)),
        changed=lambda usage: None,
    )
    result = await restored.finished(note, message="clean retained checkout")
    assert result.kept
    assert result.head == note.base
    assert Path(note.path).is_dir()


async def test_existing_agent_commit_is_retained_without_an_extra_commit(
    project: Path, tmp_path: Path
) -> None:
    service = manager(tmp_path)
    note = await make(service, project)
    path = Path(note.path)
    git(path, "commit", "--quiet", "--allow-empty", "-m", "agent commit")
    ended = await service.finished(note, message="nothing new")
    assert ended.kept
    assert ended.head == git(path, "rev-parse", "HEAD")
    assert git(path, "log", "-1", "--format=%s") == "agent commit"


async def test_commit_failure_keeps_uncommitted_work_and_reports_the_path(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    service = manager(tmp_path)
    note = await make(service, project)
    path = Path(note.path)
    (path / "new").write_text("valuable", encoding="utf-8")

    def failed(*args: object) -> str:
        raise worktrees.WorktreeError("user.name is missing")

    monkeypatch.setattr(worktrees, "committed", failed)
    with pytest.raises(IsolationError, match=r"user.name is missing") as caught:
        await service.finished(note, message="work")
    assert caught.value.note == replace(note, kept=True)
    assert service.usage.kept == (caught.value.note,)
    assert (path / "new").read_text(encoding="utf-8") == "valuable"
    assert git(path, "rev-parse", "HEAD") == note.base


@pytest.mark.parametrize("failures", [1, 3, 4])
async def test_remove_retries_three_times_then_keeps_the_checkout(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, failures: int
) -> None:
    service = manager(tmp_path)
    note = await make(service, project)
    original = worktrees.removed
    attempts: list[str] = []
    waits: list[float] = []

    def removing(git: str, cwd: Path, name: str, *, force: bool = False) -> worktrees.Worktree:
        attempts.append(name)
        if len(attempts) <= failures:
            raise worktrees.WorktreeError("file is held open")
        return original(git, cwd, name, force=force)

    async def delay(seconds: float) -> None:
        waits.append(seconds)

    monkeypatch.setattr(worktrees, "removed", removing)
    monkeypatch.setattr(asyncio, "sleep", delay)
    if failures == 4:
        with pytest.raises(IsolationError, match="the worktree could not be removed") as caught:
            await service.finished(note, message="work")
        assert caught.value.note == replace(note, kept=True)
        assert Path(note.path).is_dir()
        assert service.usage.kept == (caught.value.note,)
    else:
        assert not (await service.finished(note, message="work")).kept
        assert not Path(note.path).exists()
        assert service.usage.kept == ()
    assert len(attempts) == min(failures + 1, 4)
    assert waits == [1] * min(failures, 3)


async def test_copies_are_cumulative_even_after_explicit_cleanup(
    project: Path, tmp_path: Path
) -> None:
    (project / "cache").mkdir()
    (project / "cache" / "data").write_bytes(b"abcd")
    (project / ".worktreeinclude").write_text("cache\n", encoding="utf-8")
    service = manager(tmp_path, copied_bytes=7)
    note = await make(service, project)
    assert service.usage.copied_bytes == 4
    assert (Path(note.path) / "cache" / "data").read_bytes() == b"abcd"
    assert await service.cleanup((note,)) == (note,)
    assert service.usage == IsolationUsage(1, 4)
    with pytest.raises(IsolationError, match="need 4 bytes; only 3 of 7 remain"):
        await make(service, project, 2)
    assert service.usage.calls == 1


async def test_retention_slots_include_running_agents_and_cleanup_selects_exact_targets(
    project: Path, tmp_path: Path
) -> None:
    service = manager(tmp_path, kept_worktrees=1)
    note = await make(service, project)
    with pytest.raises(IsolationError, match="retains 1 worktrees"):
        await make(service, project, 2)
    with pytest.raises(IsolationError, match="more than once"):
        await service.cleanup((note, note))
    with pytest.raises(IsolationError, match="listed cleanup targets"):
        await service.cleanup((replace(note, head="different"),))
    (Path(note.path) / "new").write_text("kept", encoding="utf-8")
    ended = await service.finished(note, message="keep")
    with pytest.raises(IsolationError, match="listed cleanup targets"):
        await service.cleanup((note,))
    assert await service.cleanup((ended,)) == (replace(ended, kept=False),)
    assert service.usage.kept == ()
    assert service.usage.calls == 1
    again = await make(service, project, 2)
    assert again.name == "0123abcd-002"


async def test_linked_parent_maps_its_own_subdirectory_and_shares_the_repository_lock(
    project: Path, tmp_path: Path
) -> None:
    parent = tmp_path / "linked"
    git(project, "worktree", "add", "--quiet", "-b", "parent", str(parent))
    (parent / "src" / "one.py").write_text("linked", encoding="utf-8")
    git(parent, "commit", "--quiet", "-am", "linked base")
    first = manager(tmp_path)
    second = Isolation(lambda path: GIT).for_run(
        OTHER, Config(home=tmp_path, min_free_bytes=0), changed=lambda usage: None
    )
    note = await make(first, parent)
    assert Path(note.path).parent == project / worktrees.PLACE
    assert first.cwd_in(note, parent, parent / "src") == Path(note.path) / "src"
    assert (Path(note.path) / "src" / "one.py").read_text(encoding="utf-8") == "linked"
    assert await first.repository(parent / "src") is await second.repository(project)
    assert first.usage.calls == 1
    assert second.usage.calls == 0
    with pytest.raises(IsolationError, match="cannot be mapped"):
        first.cwd_in(note, parent, project / "src")
    with pytest.raises(IsolationError, match="absent or is a link"):
        first.cwd_in(note, parent, parent / "absent")
    link_directory(Path(note.path) / "link", parent / "src")
    with pytest.raises(IsolationError, match="absent or is a link"):
        first.cwd_in(note, parent, parent / "link")


async def test_concurrent_runs_serialize_git_without_sharing_allowances(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    first = manager(tmp_path, isolated_calls=1)
    second = first.for_run(
        OTHER, Config(home=tmp_path, min_free_bytes=0, isolated_calls=1), changed=lambda use: None
    )
    original = worktrees.made
    entered = threading.Event()
    release = threading.Event()
    calls: list[tuple[str, int]] = []

    def held(program: str, cwd: Path, task: str, **kwargs: object) -> worktrees.Worktree:
        calls.append((task, threading.get_ident()))
        if len(calls) == 1:
            entered.set()
            assert release.wait(10)
        return original(program, cwd, task, **kwargs)  # pyright: ignore[reportArgumentType]

    monkeypatch.setattr(worktrees, "made", held)
    a = asyncio.create_task(make(first, project))
    assert await asyncio.to_thread(entered.wait, 10)
    base = git(project, "rev-parse", "HEAD")
    b = asyncio.create_task(second.made(project, "4567abcd-001", base))
    try:
        await asyncio.sleep(0)
        assert len(calls) == 1
    finally:
        release.set()
    one, two = await asyncio.gather(a, b)
    assert one.path != two.path
    assert first.usage.calls == second.usage.calls == 1
    assert first.usage.kept == (one,)
    assert second.usage.kept == (two,)
    assert all(thread != threading.get_ident() for _, thread in calls)


async def test_cancelled_creation_waits_for_thread_and_persists_the_existing_checkout(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    service = manager(tmp_path)
    original = worktrees.made
    entered = threading.Event()
    release = threading.Event()

    def held(program: str, cwd: Path, task: str, **kwargs: object) -> worktrees.Worktree:
        entered.set()
        assert release.wait(10)
        return original(program, cwd, task, **kwargs)  # pyright: ignore[reportArgumentType]

    monkeypatch.setattr(worktrees, "made", held)
    task = asyncio.create_task(make(service, project))
    assert await asyncio.to_thread(entered.wait, 10)
    lock = await service.repository(project)
    task.cancel()
    await asyncio.sleep(0)
    task.cancel()
    await asyncio.sleep(0)
    assert lock.locked()
    assert not task.done()
    release.set()
    with pytest.raises(asyncio.CancelledError):
        await task
    assert not lock.locked()
    (note,) = service.usage.kept
    assert Path(note.path).is_dir()
    assert service.usage.calls == 1


async def test_creation_failure_wins_when_cancellation_arrives_at_worker_completion(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    service = manager(tmp_path)
    original_made = worktrees.made
    original_thread = asyncio.to_thread
    retained: list[worktrees.Worktree] = []

    def failed_after_creation(
        program: str,
        cwd: Path,
        task: str,
        *,
        base: str = "HEAD",
        max_copied_bytes: int | None = None,
        min_free_bytes: int = 0,
    ) -> worktrees.Worktree:
        result = original_made(
            program,
            cwd,
            task,
            base=base,
            max_copied_bytes=max_copied_bytes,
            min_free_bytes=min_free_bytes,
        )
        retained.append(result)
        raise worktrees.WorktreeError("worker completed with a retained checkout", retained=result)

    async def cancel_at_completion(function: Callable[[], object]) -> object:
        try:
            return await original_thread(function)
        except worktrees.WorktreeError:
            # The real worker has finished. Cancel its owner before this wrapper's
            # completed task can wake the shield, reproducing the completion race.
            operation.cancel()
            raise

    monkeypatch.setattr(worktrees, "made", failed_after_creation)
    monkeypatch.setattr(asyncio, "to_thread", cancel_at_completion)
    operation = asyncio.create_task(make(service, project))
    with pytest.raises(IsolationError, match="worker completed with a retained checkout") as caught:
        await operation
    assert operation.cancelling() == 1
    assert not operation.cancelled()
    assert caught.value.note is not None
    assert caught.value.note.kept
    assert Path(caught.value.note.path) == retained[0].path
    assert retained[0].path.is_dir()
    assert service.usage.kept == (caught.value.note,)
    assert service.usage.calls == 1
    assert not (await service.repository(project)).locked()


async def test_worker_cancellation_releases_locks_without_reserving_a_checkout(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    service = manager(tmp_path)

    def cancelled_copy_estimate(program: str, cwd: Path) -> int:
        raise asyncio.CancelledError("copy estimation cancelled")

    monkeypatch.setattr(worktrees, "copy_size", cancelled_copy_estimate)
    operation = asyncio.create_task(make(service, project))
    with pytest.raises(asyncio.CancelledError):
        await operation
    assert operation.cancelled()
    assert service.usage == IsolationUsage()
    assert not (await service.repository(project)).locked()


async def test_cancelled_removal_waits_for_cleanup_and_records_its_completion(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    service = manager(tmp_path)
    note = await make(service, project)
    original = worktrees.removed
    entered = threading.Event()
    release = threading.Event()

    def held(program: str, cwd: Path, name: str, *, force: bool = False) -> worktrees.Worktree:
        entered.set()
        assert release.wait(10)
        return original(program, cwd, name, force=force)

    monkeypatch.setattr(worktrees, "removed", held)
    task = asyncio.create_task(service.finished(note, message="work"))
    assert await asyncio.to_thread(entered.wait, 10)
    lock = await service.repository(project)
    task.cancel()
    await asyncio.sleep(0)
    assert lock.locked()
    release.set()
    with pytest.raises(asyncio.CancelledError):
        await task
    assert service.usage == IsolationUsage(1)
    assert not Path(note.path).exists()
    assert not lock.locked()


async def test_cancelled_commit_keeps_the_checkout_and_does_not_release_the_lock_early(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    service = manager(tmp_path)
    note = await make(service, project)
    (Path(note.path) / "new").write_text("important", encoding="utf-8")
    original = worktrees.committed
    entered = threading.Event()
    release = threading.Event()

    def held(program: str, path: Path, message: str) -> str | None:
        entered.set()
        assert release.wait(10)
        return original(program, path, message)

    monkeypatch.setattr(worktrees, "committed", held)
    task = asyncio.create_task(service.finished(note, message="work"))
    assert await asyncio.to_thread(entered.wait, 10)
    task.cancel()
    await asyncio.sleep(0)
    assert (await service.repository(project)).locked()
    release.set()
    with pytest.raises(asyncio.CancelledError):
        await task
    assert service.usage.kept == (replace(note, kept=True),)
    assert (Path(note.path) / "new").read_text(encoding="utf-8") == "important"


@pytest.mark.parametrize("failed_snapshot", [1, 2])
async def test_persistence_failure_stops_new_creations_and_exposes_existing_reservations(
    project: Path, tmp_path: Path, failed_snapshot: int
) -> None:
    snapshots: list[IsolationUsage] = []

    def save(usage: IsolationUsage) -> None:
        snapshots.append(usage)
        if len(snapshots) == failed_snapshot:
            raise OSError("record disk full")

    service = Isolation(lambda path: GIT).for_run(
        RUN, Config(home=tmp_path, min_free_bytes=0), changed=save
    )
    with pytest.raises(IsolationError, match="record disk full") as caught:
        await make(service, project)
    assert service.usage.calls == 1
    if failed_snapshot == 2:
        assert caught.value.note is not None
        assert caught.value.note.path == service.usage.kept[0].path
        assert Path(caught.value.note.path).is_dir()
    else:
        assert caught.value.note is None
        assert service.usage.kept == ()
    with pytest.raises(IsolationError, match="no further checkout"):
        await make(service, project, 2)


async def test_copy_and_cleanup_failure_keeps_a_record_of_the_partial_tree(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    service = manager(tmp_path)

    def copy_failed(*args: object, **kwargs: object) -> int:
        raise worktrees.WorktreeError("copy failed")

    def remove_failed(*args: object, **kwargs: object) -> worktrees.Worktree:
        raise worktrees.WorktreeError("file held open")

    monkeypatch.setattr(worktrees, "_copied", copy_failed)
    monkeypatch.setattr(worktrees, "removed", remove_failed)
    with pytest.raises(IsolationError, match="cleanup also failed") as caught:
        await make(service, project)
    assert caught.value.note is not None
    assert caught.value.note.kept
    assert Path(caught.value.note.path).is_dir()
    assert service.usage.kept == (caught.value.note,)
    assert service.usage.calls == 1


async def test_git_failures_before_creation_do_not_leave_a_checkout_reservation(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    service = manager(tmp_path)

    def failed(*args: object) -> int:
        raise OSError("cannot inspect copies")

    monkeypatch.setattr(worktrees, "copy_size", failed)
    with pytest.raises(IsolationError, match="cannot inspect copies"):
        await make(service, project)
    assert service.usage == IsolationUsage()


@pytest.mark.parametrize("name", ["other-001", "0123abcd-000", "0123abcd-1", "0123abcd-001/x"])
async def test_run_names_cannot_be_replaced_by_arbitrary_paths(
    project: Path, tmp_path: Path, name: str
) -> None:
    with pytest.raises(IsolationError, match="suffix and index"):
        await manager(tmp_path).made(project, name, "HEAD")


def test_restored_counters_and_run_ids_are_validated(tmp_path: Path) -> None:
    service = Isolation(lambda path: GIT)
    config = Config(home=tmp_path)
    with pytest.raises(IsolationError, match="run id"):
        service.for_run("other", config, changed=lambda use: None)
    for usage in (IsolationUsage(-1), IsolationUsage(copied_bytes=-1)):
        with pytest.raises(IsolationError, match="negative"):
            service.for_run(RUN, config, usage=usage, changed=lambda use: None)
    note = WorktreeNote("one", "columbina/one", str(tmp_path / "one"), "base", None, False)
    with pytest.raises(IsolationError, match="duplicates"):
        service.for_run(
            RUN, config, usage=IsolationUsage(kept=(note, note)), changed=lambda u: None
        )


async def test_absent_git_and_nonrepositories_are_actionable(tmp_path: Path) -> None:
    with pytest.raises(IsolationError, match="Git is not available"):
        await Isolation(lambda path: None).repository(tmp_path)
    with pytest.raises(IsolationError, match="not in a Git repository"):
        await manager(tmp_path).repository(tmp_path)


async def test_foreign_and_retargeted_worktrees_cannot_be_finished_or_cleaned(
    project: Path, tmp_path: Path
) -> None:
    service = manager(tmp_path)
    note = await make(service, project)
    other = manager(tmp_path)
    with pytest.raises(IsolationError, match="not owned by this run"):
        await other.finished(note, message="foreign")
    with pytest.raises(IsolationError, match="registered worktree named"):
        service.cwd_in(replace(note, branch="main"), project, project)
    with pytest.raises(IsolationError, match="not owned by this run"):
        await service.finished(replace(note, base="different"), message="forged base")
    git(Path(note.path), "checkout", "--quiet", "-b", "different")
    with pytest.raises(IsolationError, match=r"registered branch.*changed"):
        await service.finished(note, message="retargeted")
    assert Path(note.path).is_dir()


async def test_default_constructor_still_reserves_and_enforces_standard_limits(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    service = Isolation(lambda path: GIT)
    # No run-specific bind is required by older callers. A full restored counter
    # exercises the same default limit without starting sixty-four Git processes.
    monkeypatch.setattr(service, "_usage", IsolationUsage(64))
    with pytest.raises(IsolationError, match="reached 64 isolated calls"):
        await service.made(project, "ordinary", "HEAD")
    monkeypatch.setattr(service, "_usage", IsolationUsage())
    monkeypatch.setattr(service, "_minimum", 0)
    note = await service.made(project, "ordinary", git(project, "rev-parse", "HEAD"))
    assert service.usage.kept == (note,)
    assert not (await service.finished(note, message="ordinary")).kept


async def test_a_missing_registration_is_reported_from_repository_lookup(
    project: Path, tmp_path: Path
) -> None:
    service = manager(tmp_path)
    note = await make(service, project)
    # Preserve Git's hidden Windows file attribute while corrupting its contents.
    with (Path(note.path) / ".git").open("r+b") as pointer:
        pointer.write(b"not git")
        pointer.truncate()
    with pytest.raises(IsolationError, match="not a Git worktree pointer"):
        await service.repository(Path(note.path))
    with pytest.raises(IsolationError, match="registered worktree named"):
        await service.finished(note, message="not registered")


@pytest.mark.parametrize("cleanup", [False, True])
async def test_branch_cleanup_failure_does_not_record_a_deleted_checkout_as_retained(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, cleanup: bool
) -> None:
    service = manager(tmp_path)
    note = await make(service, project)
    original = cast("GitCommand", vars(worktrees)["_git"])

    def command(program: str, cwd: Path, *args: str) -> str:
        if args[:2] == ("branch", "-D"):
            raise worktrees.WorktreeError("cannot delete branch ref")
        return original(program, cwd, *args)

    monkeypatch.setattr(worktrees, "_git", command)
    action = service.cleanup((note,)) if cleanup else service.finished(note, message="work")
    with pytest.raises(IsolationError, match="cannot delete branch ref") as caught:
        await action
    assert caught.value.note is None
    assert not Path(note.path).exists()
    assert service.usage == IsolationUsage(1)


async def test_failed_explicit_cleanup_keeps_the_selected_target_in_the_list(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    service = manager(tmp_path)
    note = await make(service, project)

    def failed(*args: object, **kwargs: object) -> worktrees.Worktree:
        raise worktrees.WorktreeError("locked checkout")

    monkeypatch.setattr(worktrees, "removed", failed)
    with pytest.raises(IsolationError, match="locked checkout") as caught:
        await service.cleanup((note,))
    assert caught.value.note == note
    assert service.usage.kept == (note,)


@pytest.mark.parametrize("phase", ["copy", "finish"])
async def test_a_persistence_failure_during_error_reporting_keeps_both_reasons_and_note(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, phase: str
) -> None:
    saves = 0

    def save(usage: IsolationUsage) -> None:
        nonlocal saves
        saves += 1
        if saves >= (2 if phase == "copy" else 3):
            raise OSError("cannot save")

    service = Isolation(lambda path: GIT).for_run(
        RUN, Config(home=tmp_path, min_free_bytes=0), changed=save
    )

    def failed(*args: object, **kwargs: object) -> int:
        raise worktrees.WorktreeError("operation failed")

    if phase == "copy":
        monkeypatch.setattr(worktrees, "_copied", failed)
        monkeypatch.setattr(worktrees, "removed", failed)
        with pytest.raises(IsolationError, match=r"operation failed.*cannot save") as caught:
            await make(service, project)
    else:
        note = await make(service, project)
        monkeypatch.setattr(worktrees, "changed", failed)
        with pytest.raises(IsolationError, match=r"operation failed.*cannot save") as caught:
            await service.finished(note, message="work")
    assert caught.value.note is not None
    assert caught.value.note.kept
    assert Path(caught.value.note.path).exists()
    assert service.usage.kept == (caught.value.note,)


async def test_concurrent_requests_cannot_bypass_one_runs_call_or_retention_limit(
    project: Path, tmp_path: Path
) -> None:
    service = manager(tmp_path, isolated_calls=1, kept_worktrees=1)
    answers = await asyncio.gather(
        make(service, project), make(service, project, 2), return_exceptions=True
    )
    assert sum(isinstance(answer, WorktreeNote) for answer in answers) == 1
    assert sum(isinstance(answer, IsolationError) for answer in answers) == 1
    assert service.usage.calls == 1
    assert len(service.usage.kept) == 1


async def test_record_failure_after_a_commit_preserves_the_known_head_in_the_error(
    project: Path, tmp_path: Path
) -> None:
    saves = 0

    def save(usage: IsolationUsage) -> None:
        nonlocal saves
        saves += 1
        if saves >= 3:
            raise OSError("cannot record completed checkout")

    service = Isolation(lambda path: GIT).for_run(
        RUN, Config(home=tmp_path, min_free_bytes=0), changed=save
    )
    note = await make(service, project)
    (Path(note.path) / "new").write_text("keep this", encoding="utf-8")
    with pytest.raises(IsolationError, match="cannot record completed checkout") as caught:
        await service.finished(note, message="work")
    assert caught.value.note is not None
    assert caught.value.note.head == git(Path(note.path), "rev-parse", "HEAD")
    assert caught.value.note.head != note.base
    assert service.usage.kept == (caught.value.note,)

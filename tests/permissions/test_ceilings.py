"""Captured authority intersects current rules at actual tool and file boundaries."""

from __future__ import annotations

from dataclasses import replace
from pathlib import Path

import pytest

from columbina.fs import Access, Refuse, locate
from columbina.kernel import Context
from columbina.permissions import LeaseAdapter, Permissions, PolicyLease, Rule, RuleSet
from columbina.project_policy import ORIGINS
from columbina.session import Session
from columbina.tools import Tool, ToolFailure, ToolRun
from permissions.test_guard import PROJECT_FILE, Bench, NoteArgs, bench
from support.links import link_directory


async def captured(at: Bench) -> PolicyLease:
    await at.permissions.prepare(at.session, at.work)
    return await at.permissions.lease(at.session)


async def child(at: Bench, lease: PolicyLease) -> Bench:
    directory = at.work.parent / "checkout"
    directory.mkdir()
    session = at.sessions.create(at.ctx, directory)
    at.sandbox.set_mode(session, "workspace-write")
    at.approval.set_policy(session, "ask")
    remove_origins = ORIGINS.install(session, replace(lease.origins, mapped_cwd=directory))
    at.ctx.effect(lambda: remove_origins)
    remove_lease = at.permissions.install_lease(session, lease)
    at.ctx.effect(lambda: remove_lease)
    await at.permissions.share(session, at.work)
    return replace(at, work=directory, session=session)


async def test_closed_parent_old_deny_survives_share_and_current_rules_relaxation(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)
    at.put(PROJECT_FILE, "deny: [read(src/private.txt), shell(rm *)]\n")
    lease = await captured(at)
    at.put(PROJECT_FILE, "{}\n")
    at.session.close()
    under = await child(at, lease)
    under.put("src/private.txt", "secret")
    under.put("src/public.txt", "public")
    assert await under.code("read", path="src/private.txt") == "DENIED"
    assert await under.shell("rm -rf .") == "DENIED"
    assert await under.code("read", path="src/public.txt") is None
    assert not under.asked
    assert not under.ran
    assert Permissions.lease_readable(lease, at.work, "src/private.txt") is not None
    assert Permissions.lease_readable(lease, at.work, "src/public.txt") is None
    assert at.session.closed


@pytest.mark.parametrize("old", [True, False])
async def test_current_and_captured_explicit_asks_get_one_approval(
    ctx: Context, tmp_path: Path, old: bool
) -> None:
    at = await bench(ctx, tmp_path, allow=["shell"])
    at.put(PROJECT_FILE, "ask: [shell(git status)]\n" if old else "{}\n")
    lease = await captured(at)
    at.put(PROJECT_FILE, "{}\n" if old else "ask: [shell(git status)]\n")
    under = await child(at, lease)
    at.answer = "allowed-once"
    assert await under.shell("git status") is None
    assert len(under.asked) == 1
    assert under.asked[0].target == "git status"
    assert under.ran == ["git status"]


async def test_current_allow_cannot_supply_permission_absent_from_old_lease(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path, allow=["shell"])
    lease = replace(await captured(at), rules=RuleSet())
    under = await child(at, lease)
    # A plain captured command with no allow still needs a yes, even though
    # today's user rules allow it. The two allow lists are not unioned.
    assert await under.shell("git status") == "APPROVAL_UNAVAILABLE"
    assert len(under.asked) == 1
    assert not under.ran


async def test_current_deny_still_wins_when_old_rules_allow(ctx: Context, tmp_path: Path) -> None:
    at = await bench(ctx, tmp_path, allow=["shell"])
    lease = await captured(at)
    at.put(PROJECT_FILE, "deny: [shell(git status)]\n")
    under = await child(at, lease)
    assert await under.shell("git status") == "DENIED"
    assert not under.ran
    assert not under.asked


async def test_captured_non_file_tool_and_command_patterns_are_not_path_mapped(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path, allow=["shell"])
    lease = replace(
        await captured(at),
        rules=RuleSet(deny=(Rule("note"), Rule("shell", "git status *"))),
    )
    under = await child(at, lease)
    assert await under.code("note", text="outside/path") == "DENIED"
    assert await under.shell("git status src/file") == "DENIED"
    assert not under.ran
    assert not under.asked


async def test_session_grant_cannot_bypass_captured_deny(ctx: Context, tmp_path: Path) -> None:
    at = await bench(ctx, tmp_path)
    lease = replace(await captured(at), rules=RuleSet(deny=(Rule("shell", "rm *"),)))
    under = await child(at, lease)
    under.permissions.grant(under.session, "shell", "rm -rf .")
    assert await under.shell("rm -rf .") == "DENIED"
    assert not under.asked
    assert not under.ran


async def test_non_file_read_target_keeps_tool_rules_without_applying_file_patterns(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)

    async def lookup(args: NoteArgs, run: ToolRun) -> str:
        return "looked"

    at.tools.add(
        ctx,
        Tool(
            name="lookup",
            description="Look up a non-file item",
            parameters=NoteArgs,
            execute=lookup,
            effect="read",
            target=lambda args, run: chr(0),
        ),
    )
    lease = replace(await captured(at), rules=RuleSet(deny=(Rule("read", "*"),)))
    under = await child(at, lease)
    assert await under.code("lookup") is None
    remove = at.permissions.install_lease(
        under.session, replace(lease, rules=RuleSet(deny=(Rule("lookup"),)))
    )
    assert await under.code("lookup") == "DENIED"
    remove()


async def test_captured_ask_not_bypassed_by_non_command_consent(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)

    async def action(args: NoteArgs, run: ToolRun) -> str:
        return "called"

    at.tools.add(
        ctx,
        Tool(
            name="remote",
            description="Remote",
            parameters=NoteArgs,
            execute=action,
            asks_first="Ask first",
        ),
    )
    at.permissions.consents.add(ctx, "test", lambda invocation: True)
    lease = replace(await captured(at), rules=RuleSet(ask=(Rule("remote"),)))
    under = await child(at, lease)
    assert await under.code("remote") == "APPROVAL_UNAVAILABLE"
    assert len(under.asked) == 1


async def test_file_seam_rechecks_mapped_deny_and_unnamed_ask(ctx: Context, tmp_path: Path) -> None:
    at = await bench(ctx, tmp_path)
    lease = replace(
        await captured(at),
        rules=RuleSet(deny=(Rule("read", "src/private"),), ask=(Rule("read", "src/review"),)),
    )
    under = await child(at, lease)
    for path in ("src/private/a.txt", "src/review/a.txt", "src/public/a.txt"):
        under.put(path)
    for path, named, refused in (
        ("src/private/a.txt", True, True),
        ("src/review/a.txt", False, True),
        ("src/review/a.txt", True, False),
        ("src/public/a.txt", False, False),
    ):
        access = Access(
            under.session, under.work, locate(under.work, path), "read", "read", named=named
        )
        assert (under.fs.judge(access) is not None) is refused


async def test_mapped_link_that_leaves_checkout_keeps_its_external_identity(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)
    outside = tmp_path / "outside"
    outside.mkdir()
    (outside / "private.txt").write_text("secret", encoding="utf-8")
    lease = replace(await captured(at), rules=RuleSet(deny=(Rule("read", outside.as_posix()),)))
    under = await child(at, lease)
    link_directory(under.work / "linked", outside)
    access = Access(
        under.session, under.work, locate(under.work, "linked/private.txt"), "read", "read"
    )
    refusal = under.permissions.restricts(access)
    assert refusal is not None
    assert "outside" in refusal.reason
    assert Permissions.lease_readable(lease, under.work, "linked/private.txt") is not None


async def test_repeat_binding_and_old_disposer_cannot_remove_new_ceiling(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)
    base = await captured(at)
    first = at.permissions.install_lease(
        at.session, replace(base, rules=RuleSet(deny=(Rule("note"),)))
    )
    second = at.permissions.install_lease(
        at.session, replace(base, rules=RuleSet(deny=(Rule("shell"),)))
    )
    first()
    first()
    assert await at.code("note") is None
    assert await at.shell("git status") == "DENIED"
    second()
    second()
    assert await at.shell("git status") == "APPROVAL_UNAVAILABLE"


@pytest.mark.parametrize("plan", [True, False])
async def test_closed_parent_write_ceiling_remains_at_tool_and_file_seam(
    ctx: Context, tmp_path: Path, plan: bool
) -> None:
    at = await bench(ctx, tmp_path, allow=["shell"])
    lease = replace(
        await captured(at), plan=plan, sandbox="read-only" if not plan else "workspace-write"
    )
    at.session.close()
    under = await child(at, lease)
    assert await under.code("write", path="created.txt", content="not allowed") == "DENIED"
    assert not (under.work / "created.txt").exists()
    access = Access(under.session, under.work, locate(under.work, "created.txt"), "write", "write")
    assert under.permissions.restricts(access) is not None
    assert await under.shell("git status") == "DENIED"
    assert not under.asked
    assert not under.ran


async def test_no_lease_keeps_ordinary_permission_behavior(ctx: Context, tmp_path: Path) -> None:
    at = await bench(ctx, tmp_path, allow=["shell"])
    await captured(at)
    assert await at.shell("git status") is None
    assert await at.code("note") is None
    assert not at.asked
    assert at.ran == ["git status"]


async def test_wider_child_sandbox_keeps_captured_file_bounds_and_allows_common_files(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)
    lease = await captured(at)
    under = await child(at, lease)
    under.sandbox.set_mode(under.session, "danger-full-access")
    under.put("ordinary.txt", "ordinary")
    at.put("parent-readable.txt", "parent")
    outside = tmp_path / "outside.txt"
    outside.write_text("external", encoding="utf-8")

    assert await under.code("read", path="ordinary.txt") is None
    assert await under.code("write", path="new.txt", content="allowed") is None
    assert (under.work / "new.txt").read_text(encoding="utf-8") == "allowed"
    assert await under.code("read", path=str(at.work / "parent-readable.txt")) is None
    assert await under.code("read", path=str(outside)) == "DENIED"
    assert await under.code("write", path=str(outside), content="replaced") == (
        "OUTSIDE_WORKING_DIRECTORY"
    )
    assert outside.read_text(encoding="utf-8") == "external"
    for path in (".git/config", ".columbina/permissions.yml"):
        assert await under.code("write", path=path, content="protected") == "PROTECTED"
        assert not (under.work / path).exists()
    # The existing Studio story exception is applied by the same Sandbox code.
    story = ".columbina/studio/story/t1.md"
    assert await under.code("write", path=story, content="story") is None
    assert (under.work / story).read_text(encoding="utf-8") == "story"
    assert not under.asked


async def test_captured_file_sandbox_rechecks_the_actual_access_after_guard(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)
    under = await child(at, await captured(at))
    under.sandbox.set_mode(under.session, "danger-full-access")
    for written, code in (
        (".columbina/permissions.yml", "PROTECTED"),
        (str(tmp_path / "outside.txt"), "OUTSIDE_WORKING_DIRECTORY"),
    ):
        access = Access(under.session, under.work, locate(under.work, written), "write", "write")
        refused = under.fs.judge(access)
        assert refused is not None
        assert refused.code == code


async def test_same_read_only_ceiling_still_allows_reads(ctx: Context, tmp_path: Path) -> None:
    at = await bench(ctx, tmp_path)
    lease = replace(await captured(at), sandbox="read-only")
    under = await child(at, lease)
    under.put("ordinary.txt", "ordinary")
    under.sandbox.set_mode(under.session, "read-only")
    assert await under.code("read", path="ordinary.txt") is None
    assert await under.code("write", path="new.txt", content="refused") == "DENIED"
    assert not (under.work / "new.txt").exists()


class OwnedRestriction:
    def __init__(self, owned: Session) -> None:
        self.owned = owned

    def check(self, access: Access) -> Refuse | None:
        return Refuse("owned", "DENIED") if access.session is self.owned else None

    def inactive(self, session: Session) -> bool:
        return session is not self.owned


async def test_lease_adapter_matches_exact_bound_owner_and_rejects_active_parent(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)
    await captured(at)
    owned = at.sessions.create(ctx, at.work)
    restriction = OwnedRestriction(owned)
    at.fs.restrictions.add(ctx, "owned", restriction.check)
    adapter_scope = ctx.scope("adapter")
    adapter = LeaseAdapter(restriction.check, restriction.inactive)
    at.permissions.lease_adapters.add(adapter_scope, "unrelated-registry-key", adapter)
    assert (await at.permissions.lease(at.session)).parent_session_id == at.session.id
    await at.permissions.prepare(owned, at.work)
    with pytest.raises(ToolFailure, match="adapter"):
        await at.permissions.lease(owned)
    # A different object's method with the same function is not this adapter.
    other = OwnedRestriction(owned)
    at.fs.restrictions.add(ctx, "another-owner", other.check)
    with pytest.raises(ToolFailure, match="adapter"):
        await at.permissions.lease(at.session)
    await adapter_scope.fiber.dispose()
    with pytest.raises(ToolFailure, match="adapter"):
        await at.permissions.lease(at.session)


async def test_same_registry_name_does_not_authorize_an_unknown_restriction(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)
    await captured(at)

    def known(access: Access) -> Refuse | None:
        return None

    def unknown(access: Access) -> Refuse | None:
        return None

    at.permissions.lease_adapters.add(
        ctx, "workflow-read-roots", LeaseAdapter(known, lambda session: True)
    )
    at.fs.restrictions.add(ctx, "workflow-read-roots", unknown)
    with pytest.raises(ToolFailure, match="adapter"):
        await at.permissions.lease(at.session)


async def test_broken_lease_adapter_does_not_omit_its_restriction(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)

    def restriction(access: Access) -> Refuse | None:
        return None

    def broken(session: Session) -> bool:
        raise RuntimeError("adapter failed")

    at.fs.restrictions.add(ctx, "unknown", restriction)
    at.permissions.lease_adapters.add(ctx, "unknown", LeaseAdapter(restriction, broken))
    with pytest.raises(ToolFailure, match="could not be checked") as caught:
        await captured(at)
    assert caught.value.code == "POLICY_UNAVAILABLE"


@pytest.mark.parametrize("rule", [None, "deny", "ask"])
async def test_explicit_artifact_authority_crosses_only_the_captured_sandbox_directory(
    ctx: Context, tmp_path: Path, rule: str | None
) -> None:
    at = await bench(ctx, tmp_path)
    artifacts = tmp_path / "artifacts"
    artifacts.mkdir()
    target = artifacts / "result.txt"
    target.write_text("owned result", encoding="utf-8")
    lease = await captured(at)
    if rule is not None:
        lease = replace(
            lease,
            rules=RuleSet(
                deny=(Rule("read", target.as_posix()),) if rule == "deny" else (),
                ask=(Rule("read", target.as_posix()),) if rule == "ask" else (),
            ),
        )
    under = await child(at, lease)

    def owned(access: Access) -> bool:
        return (
            access.session is under.session
            and access.kind == "read"
            and locate(access.cwd, access.where.written).path.is_relative_to(artifacts)
        )

    scope = ctx.scope("artifact authority")
    under.fs.grants.add(scope, "owned", owned)
    # An ordinary Fs grant on its own cannot widen the captured sandbox.
    assert await under.code("read", path=str(target)) == "DENIED"
    under.permissions.lease_read_grants.add(scope, "owned", owned)
    assert await at.code("read", path=str(target)) == "OUTSIDE_WORKING_DIRECTORY"
    expected = {None: None, "deny": "DENIED", "ask": "APPROVAL_UNAVAILABLE"}
    assert await under.code("read", path=str(target)) == expected[rule]
    access = Access(
        under.session, under.work, locate(under.work, str(target)), "read", "grep", False
    )
    assert (under.fs.judge(access) is None) is (rule is None)
    assert await under.code("write", path=str(target), content="overwrite") == (
        "OUTSIDE_WORKING_DIRECTORY"
    )
    assert target.read_text(encoding="utf-8") == "owned result"
    await scope.fiber.dispose()
    assert await under.code("read", path=str(target)) == "DENIED"


async def test_an_artifact_read_adapter_cannot_authorize_a_link_that_leaves_its_root(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)
    under = await child(at, await captured(at))
    artifacts, outside = tmp_path / "artifacts", tmp_path / "private"
    artifacts.mkdir()
    outside.mkdir()
    (outside / "secret.txt").write_text("secret", encoding="utf-8")
    link_directory(artifacts / "linked", outside)

    def owned(access: Access) -> bool:
        return locate(access.cwd, access.where.written).path.is_relative_to(artifacts)

    under.fs.grants.add(ctx, "owned", owned)
    under.permissions.lease_read_grants.add(ctx, "owned", owned)
    assert await under.code("read", path=str(artifacts / "linked" / "secret.txt")) == "DENIED"


async def test_a_failed_artifact_adapter_refuses_the_read_instead_of_trying_a_later_grant(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)
    under = await child(at, await captured(at))
    target = tmp_path / "outside.txt"
    target.write_text("outside", encoding="utf-8")

    def broken(access: Access) -> bool:
        raise RuntimeError("ownership unavailable")

    under.permissions.lease_read_grants.add(ctx, "broken", broken)
    under.permissions.lease_read_grants.add(ctx, "later", lambda access: True)
    outcome = await under.call("read", path=str(target))
    assert outcome.error is not None
    assert outcome.error.code == "CHECK_FAILED"
    assert "ownership unavailable" in outcome.error.reason


async def test_a_parent_directory_that_cannot_be_named_refuses_every_mapped_file(
    ctx: Context, tmp_path: Path
) -> None:
    at = await bench(ctx, tmp_path)
    lease = await captured(at)
    directory = at.work.parent / "checkout"
    directory.mkdir()
    session = at.sessions.create(at.ctx, directory)
    at.sandbox.set_mode(session, "workspace-write")
    at.approval.set_policy(session, "ask")
    # No path holds this character. It stands for any name of the parent's directory
    # that this machine refuses, such as a link on Windows that leads to another machine.
    unnamed = replace(
        lease.origins, parent_cwd=Path(f"{at.work}{chr(0)}gone"), mapped_cwd=directory
    )
    remove_origins = ORIGINS.install(session, unnamed)
    at.ctx.effect(lambda: remove_origins)
    remove_lease = at.permissions.install_lease(session, lease)
    at.ctx.effect(lambda: remove_lease)
    await at.permissions.share(session, at.work)
    under = replace(at, work=directory, session=session)
    under.put("src/a.txt")
    # Neither the call nor the file seam judges the file by a place it cannot find.
    assert await under.code("read", path="src/a.txt") == "INVALID_PATH"
    access = Access(session, directory, locate(directory, "src/a.txt"), "read", "read")
    refusal = under.permissions.restricts(access)
    assert refusal is not None
    assert refusal.code == "INVALID_PATH"
    assert not under.ran

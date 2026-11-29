"""Policy origins survive a parent and leave with their owning child scope."""

import gc
import weakref
from dataclasses import FrozenInstanceError
from pathlib import Path

import pytest

from columbina import hooks, project
from columbina.context import instructions
from columbina.kernel import Context
from columbina.project_policy import ORIGINS, ProjectOriginRegistry, ProjectOrigins
from columbina.session import Session


def origins_at(root: Path) -> ProjectOrigins:
    return ProjectOrigins(
        parent_cwd=root / "linked" / "src",
        parent_top=root / "linked",
        common_top=root / "common",
        mapped_cwd=root / "child" / "src",
    )


@pytest.mark.parametrize("attribute", ["parent_cwd", "parent_top", "common_top", "mapped_cwd"])
def test_origins_keep_the_actual_parent_checkout_apart_from_shared_storage(
    tmp_path: Path, attribute: str
) -> None:
    origins = origins_at(tmp_path)

    assert origins.parent_cwd == tmp_path / "linked" / "src"
    assert origins.parent_top == tmp_path / "linked"
    assert origins.common_top == tmp_path / "common"
    assert origins.mapped_cwd == tmp_path / "child" / "src"
    with pytest.raises(FrozenInstanceError):
        setattr(origins, attribute, tmp_path)


def test_every_policy_consumer_exports_the_one_registry() -> None:
    assert project.ORIGINS is hooks.ORIGINS is instructions.ORIGINS is ORIGINS


async def test_installing_an_origin_does_not_change_path_based_project_lookup(
    ctx: Context, tmp_path: Path
) -> None:
    origins = origins_at(tmp_path)
    origins.mapped_cwd.mkdir(parents=True)
    (origins.mapped_cwd.parent / ".git").write_text("gitdir: elsewhere\n", encoding="utf-8")
    child = Session(ctx, "child", {})
    registry = ProjectOriginRegistry()
    assert registry.get(child) is None

    remove = registry.install(child, origins)
    assert registry.get(child) is origins
    assert project.root_of(origins.mapped_cwd) == origins.mapped_cwd.parent
    assert project.way_down(origins.mapped_cwd) == [origins.mapped_cwd.parent, origins.mapped_cwd]
    remove()
    assert registry.get(child) is None
    remove()
    assert registry.get(child) is None


async def test_removing_an_old_installation_keeps_its_replacement(
    ctx: Context, tmp_path: Path
) -> None:
    registry = ProjectOriginRegistry()
    child = Session(ctx, "child", {})
    origins = origins_at(tmp_path)
    remove_old = registry.install(child, origins)
    # Even reinstalling the exact same value is a different owning scope.
    remove_new = registry.install(child, origins)

    remove_old()
    assert registry.get(child) is origins
    remove_new()
    assert registry.get(child) is None


async def test_two_sessions_with_the_same_id_keep_their_own_policy(
    ctx: Context, tmp_path: Path
) -> None:
    registry = ProjectOriginRegistry()
    one, two = Session(ctx, "same", {}), Session(ctx, "same", {})
    origins = origins_at(tmp_path)
    remove = registry.install(one, origins)

    assert registry.get(one) is origins
    assert registry.get(two) is None
    remove()


async def test_the_registry_and_disposer_do_not_keep_a_child_session_alive(
    ctx: Context, tmp_path: Path
) -> None:
    registry = ProjectOriginRegistry()
    child = Session(ctx, "child", {})
    reference = weakref.ref(child)
    remove = registry.install(child, origins_at(tmp_path))

    del child
    gc.collect()

    assert reference() is None
    remove()


async def test_the_owning_scope_removes_its_policy_when_it_ends(
    ctx: Context, tmp_path: Path
) -> None:
    owner = ctx.scope("child")
    child = Session(owner, "child", {})
    registry = ProjectOriginRegistry()
    origins = origins_at(tmp_path)
    owner.effect(lambda: registry.install(child, origins))
    assert registry.get(child) is origins

    await owner.fiber.dispose()

    assert registry.get(child) is None

"""The sandbox: how much a session may change, and who runs its commands so that they are held.

This module is a plugin. Loading it provides :data:`SANDBOX`.

A session has a mode, which is written into its log and so comes back when
the session is taken up again.

``read-only``
    Nothing is written.
``workspace-write``
    Files in the working directory are written, except what belongs to the
    repository and to this program: ``.git`` and ``.clavilux``. That is
    what lies in a directory of such a name, wherever on the path the name
    comes, and what such a name at the top of the working directory leads
    to if it is a link. A repository that keeps its history in a directory
    of another name, and points to it from a file, is not found this way.
``danger-full-access``
    Everything is read and written, wherever it is.

For the tools that work on files, the mode is enforced here, through the seam
of the file system: the plugin registers one grant and one restriction, which
come from the same table. Without this plugin nothing registers a grant, and
then no tool writes a file.

A command is another matter. What a program does once it runs cannot be
checked from in here, so it is run inside something that holds it. That is
the job of a provider, and the provider runs the command itself: what holds
a command may have to be made before the command runs, and what the command
left has to be stopped after it. The provider ``none`` runs a command on
this machine as it is. It holds nothing and says so by its strength, and
whoever decides about commands goes by that.

A provider may run commands in another place than this machine, and that
place has a shell of its own. The provider names it, and the tool that takes
commands from a model writes for that shell.

The provider ``docker`` comes with the sandbox, and is described where it is
written, in :mod:`clavilux.sandbox.docker`. It runs the commands of a
session in a container that has the working directory and nothing else of
this machine. It is registered whether or not the config chooses it, and
asks nothing of Docker before a command is to run in a container.
"""

import logging
import os
import weakref
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path
from typing import ClassVar

from pydantic import BaseModel, Field

from clavilux import former, process, shells, worktrees
from clavilux.agent import RUNTIME_FACTS, Facts
from clavilux.fs import FS, Access, Refuse
from clavilux.kernel import Context, Registry, ServiceKey
from clavilux.process import Completed, Writable
from clavilux.sandbox.base import (
    PROTECTED,
    Mode,
    SandboxProvider,
    SandboxUnavailableError,
    Strength,
    held_less_well,
)
from clavilux.sandbox.docker import Docker, DockerConfig, absent
from clavilux.session import SESSIONS, EventData, Projection, Session, SessionEvent
from clavilux.spelling import real

__all__ = [
    "PROTECTED",
    "SANDBOX",
    "Config",
    "Docker",
    "DockerConfig",
    "Mode",
    "Sandbox",
    "SandboxModeEvent",
    "SandboxProvider",
    "SandboxUnavailableError",
    "Strength",
    "apply",
    "held_less_well",
    "inject",
    "name",
]

name = "sandbox"
inject = (FS, SESSIONS)

logger = logging.getLogger(__name__)


class SandboxModeEvent(EventData):
    """The mode of a session was set."""

    event_type: ClassVar[str] = "sandbox/mode"
    ignorable: ClassVar[bool] = True

    mode: Mode


class _Unconfined:
    """The provider that holds nothing. A command runs on this machine, as it is."""

    shell: str | None = None

    def strength(self, session: Session) -> Strength:
        return "none"

    def facts(self, session: Session) -> Mapping[str, str]:
        return {}

    def workdir(self, session: Session) -> str | None:
        return None

    async def run(
        self,
        argv: Sequence[str],
        *,
        session: Session,
        mode: Mode,
        cwd: Path,
        stdin: bytes | None,
        timeout_seconds: float,
        overflow: Callable[[], Writable] | None,
        max_overflow_bytes: int,
        expected: Strength,
    ) -> Completed:
        if expected != "none":
            # Whatever held commands when this one was let through, it is not here.
            raise held_less_well()
        return await process.run(
            argv,
            cwd=cwd,
            env=shells.environment(),
            stdin=stdin,
            timeout_seconds=timeout_seconds,
            overflow=overflow,
            max_overflow_bytes=max_overflow_bytes,
        )


_MODES: dict[Mode, str] = {
    "read-only": "read-only. No file can be written.",
    "workspace-write": (
        "workspace-write. Files in the working directory can be written, except in .git and "
        ".clavilux. Studio video tools may manage .clavilux/studio, and edit/write may change "
        "its story/t<N>.md files. Outside the working directory no file can be read or written."
    ),
    "danger-full-access": "danger-full-access. Files anywhere can be read and written.",
}
"""What a model is told about each mode."""

_STRENGTHS: dict[Strength, str] = {
    "none": "not at all. A command can do whatever the user of this machine can do.",
    "partial": "in part. A command may still reach more than the mode of the sandbox allows.",
    "full": "fully. A command can do no more than the mode of the sandbox allows.",
}
"""What a model is told about how well commands are held."""


def _last_mode(mode: Mode | None, event: SessionEvent[EventData]) -> Mode | None:
    data = event.data
    return data.mode if isinstance(data, SandboxModeEvent) else mode


_MODE: Projection[Mode | None] = Projection("sandbox-mode", None, _last_mode)


def _protected(access: Access) -> str | None:
    """Return the protected directory that a file lies in or is, if there is one.

    The whole path counts, and not only the part below the working
    directory: a session that was started inside ``.git`` writes nothing
    there either. A protected name at the top of the working directory may
    be a link, and then the directory that it leads to is protected under
    its own name too.
    """
    where = access.where
    root = worktrees.registered_root(where.root)
    parts = (
        where.path.relative_to(root).parts
        if root is not None and where.path.is_relative_to(root)
        else where.path.parts
    )
    for part in parts:
        # The disk may not tell upper case from lower, so neither does this.
        if part.casefold() in PROTECTED:
            return part
    for name in PROTECTED:
        # Spelled as the disk spells it, as the path is, whatever case a link writes it in.
        led = real((root or where.root) / name)
        if led == where.path or led in where.path.parents:
            return name
    return None


def _studio_file(access: Access) -> bool:
    """Allow Studio's project tools and editable stories, without exposing agent settings.

    The resolved destination must still have the literal workspace/studio location: a link
    to permissions, Git data or another project does not get this exception.
    """
    root = access.where.root
    registered = worktrees.registered_root(root)
    parts = root.relative_to(registered).parts if registered is not None else root.parts
    if any(part.casefold() in PROTECTED for part in parts):
        return False
    # The folder of the program has the name that Columbina gave it, where it could not be
    # renamed (:func:`clavilux.former.folder`).
    for name in former.FOLDERS:
        studio = root / name / "studio"
        if Path(os.path.realpath(studio)) == studio and _in_studio(access, studio):
            return True
    return False


def _in_studio(access: Access, studio: Path) -> bool:
    """Tell whether Studio's tools may change this file of the studio in a working directory."""
    path = access.where.path
    if path == studio and access.tool in {
        "video_import",
        "video_transcribe",
        "video_story",
        "video_apply",
        "video_correct",
        "video_transcript",
        "video_transcript_edit",
        "video_speakers",
        "video_subtitles",
        "video_scene_cuts",
        "video_people",
        "video_smart_bins",
        "video_classify_sound",
        "video_beats",
        "video_reframe",
        "video_smart_switch",
        "video_motion",
        "video_super_scale",
        "video_denoise",
        "video_ai_jobs",
        "video_ai_models",
        "video_edit",
        "video_clip_keys",
        "video_stabilize",
        "video_render",
        "video_render_queue",
        "video_loudness",
        "video_duck",
        "video_undo",
        "video_info",
        "video_grade_info",
        "video_grade_set",
        "video_grade_keys",
        "video_grade_node",
        "video_grade_copy",
        "video_grade_lut",
        "video_grade_group",
        "video_grade_scopes",
        "video_color_settings",
        "video_media_color",
        "video_camera_raw",
        "video_sync",
        "video_shot_match",
        "video_magic_mask",
        "video_depth",
        "video_relight",
        "video_remove_object",
        "video_face_refine",
        "video_sound_ai",
        "video_dialogue_match",
        "video_auto_mix",
        "video_music_edit",
        "video_captions",
        "video_intellitrack",
        "video_audio_pan",
        "video_voiceover",
        "video_fusion_info",
        "video_fusion_node",
        "video_fusion_keys",
        "video_fusion_track",
        "video_text_animate",
        "video_look",
        "video_exchange",
        "photo_list",
        "photo_adjust",
        "photo_frame",
        "photo_copy_settings",
        "photo_raw",
        "photo_lens",
        "photo_layers",
        "photo_select",
        "photo_retouch",
        "photo_beauty",
        "photo_export",
        "photo_look",
    }:
        return True
    return (
        access.tool in {"edit", "write"}
        and path.parent == studio / "story"
        and path.suffix == ".md"
        and path.stem.startswith("t")
        and path.stem[1:].isascii()
        and path.stem[1:].isdigit()
    )


class Config(BaseModel):
    """The config of the sandbox.

    Attributes:
        mode: The mode of a session whose log names none.
        provider: The name of the provider that runs commands: ``none``, for
            this machine as it is, ``docker``, for a container, or one that
            another plugin brings.
        docker: The config of the provider ``docker``.
    """

    mode: Mode = "workspace-write"
    provider: str = "none"
    docker: DockerConfig = Field(default_factory=DockerConfig)


class Sandbox:
    """The mode of each session, and the provider that runs commands.

    Attributes:
        providers: The providers, by name.
    """

    __slots__ = ("_default", "_expected", "_provider", "providers")

    def __init__(self, default: Mode, provider: str) -> None:
        self.providers: Registry[SandboxProvider] = Registry("sandbox provider")
        self._default: Mode = default
        self._provider = provider
        self._expected: weakref.WeakKeyDictionary[Session, set[str]] = weakref.WeakKeyDictionary()

    def recorded(self, session: Session) -> Mode | None:
        """Return the mode that the log of a session names, or ``None`` if it names none."""
        return _MODE.of(session)

    def mode(self, session: Session) -> Mode:
        """Return the mode of a session: the one in its log, or else the one of the config."""
        return _MODE.of(session) or self._default

    def set_mode(self, session: Session, mode: Mode) -> None:
        """Write the mode of a session into its log, unless the log names that mode already."""
        if _MODE.of(session) != mode:
            session.append(SandboxModeEvent(mode=mode))

    def strength(self, session: Session) -> Strength:
        """Return how well the commands of a session are held, as the provider says it.

        A provider that is not there holds nothing.
        """
        provider = self.providers.get(self._provider)
        return "none" if provider is None else provider.strength(session)

    def facts(self, session: Session) -> Mapping[str, str]:
        """Return what the provider says of the place where the commands of a session run.

        A provider that is not there says nothing.
        """
        provider = self.providers.get(self._provider)
        return {} if provider is None else provider.facts(session)

    def workdir(self, session: Session) -> str | None:
        """Return where that place has the working directory, if not under its own path."""
        provider = self.providers.get(self._provider)
        return None if provider is None else provider.workdir(session)

    def permits_host_process(self, session: Session) -> bool:
        """An unmanaged local process cannot run under a missing or remote provider."""
        return self._provider == "none" and self.mode(session) != "read-only"

    def shell(self) -> str | None:
        """Return the shell of the place where commands run, if that is not this machine.

        ``None`` means the shell of this machine. That is also the answer
        while the provider is not there: nothing runs then.
        """
        provider = self.providers.get(self._provider)
        return None if provider is None else provider.shell

    def expect(self, session: Session, call_id: str) -> None:
        """Note that a call was let through only because its command is held fully.

        What was known when the call was decided may not be so when its
        command is run: the provider may have found a door open in the
        working directory, or be another one. So the command is run only if
        it is still held fully then. Whoever runs it says which call it is
        for, with :meth:`run`.
        """
        self._expected.setdefault(session, set()).add(call_id)

    async def run(
        self,
        argv: Sequence[str],
        *,
        session: Session,
        cwd: Path,
        stdin: bytes | None = None,
        timeout_seconds: float,
        overflow: Callable[[], Writable] | None = None,
        max_overflow_bytes: int = 64 * 1024 * 1024,
        call_id: str | None = None,
    ) -> Completed:
        """Run a command to its end, held in the mode of the session.

        The arguments from ``stdin`` to ``max_overflow_bytes`` are those of
        :func:`clavilux.process.run`.

        ``call_id`` names the call that the command is run for, if it is run
        for one. A call that was let through because its command is held
        fully, see :meth:`expect`, is run only if that is still so.

        Raises:
            SandboxUnavailableError: The provider that the config names is not
                there, or it could not hold the command, or not as well as
                was expected of it. A command is not run unconfined in its
                place.
            OSError: The command could not be started.
        """
        expected: Strength = "none"
        if call_id is not None and call_id in self._expected.get(session, ()):
            self._expected[session].discard(call_id)
            expected = "full"
        provider = self.providers.get(self._provider)
        if provider is None:
            raise SandboxUnavailableError(
                f"the sandbox provider {self._provider!r} is not there, so no command can be run"
            )
        return await provider.run(
            argv,
            session=session,
            mode=self.mode(session),
            cwd=cwd,
            stdin=stdin,
            timeout_seconds=timeout_seconds,
            overflow=overflow,
            max_overflow_bytes=max_overflow_bytes,
            expected=expected,
        )

    def grants(self, access: Access) -> bool:
        """Tell whether the mode of the session allows what the seam does not allow by itself."""
        mode = self.mode(access.session)
        if mode == "danger-full-access":
            return True
        return mode == "workspace-write" and access.kind == "write" and access.where.inside

    def restricts(self, access: Access) -> Refuse | None:
        """Refuse a write that the mode of the session does not allow, and say why."""
        return self.restricts_mode(access, self.mode(access.session))

    @staticmethod
    def restricts_mode(access: Access, mode: Mode) -> Refuse | None:
        """Apply the same file restrictions to an immutable captured mode."""
        if access.kind != "write":
            return None
        written = access.where.written
        if mode == "read-only":
            return Refuse(f"The session is read-only, so {written} cannot be written.", "READ_ONLY")
        protected = _protected(access) if mode == "workspace-write" else None
        if protected is not None and not _studio_file(access):
            return Refuse(
                f"{written} is in {protected}, which is not written in this mode.", "PROTECTED"
            )
        return None


SANDBOX = ServiceKey[Sandbox]("sandbox")
"""The sandbox."""


def apply(ctx: Context, config: Config) -> None:
    """Provide the sandbox, and let the mode of a session decide about its files."""
    sandbox = Sandbox(config.mode, config.provider)
    ctx.use(SESSIONS).declare(ctx, SandboxModeEvent)
    sandbox.providers.add(ctx, "none", _Unconfined())
    # The provider for containers comes with the sandbox, so that it is there when the tool
    # for commands asks which shell it is to write for. It touches nothing until it is used.
    container = Docker(config.docker)
    sandbox.providers.add(ctx, "docker", container)
    ctx.effect(lambda: container.close)
    if config.provider == "docker":
        # The engine is asked when the first command comes: it may come up later than this
        # program. A program that is not there will not come, so that is said now.
        missing = absent(config.docker, os.environ.get("PATH", ""), [Path.cwd()])
        if missing is not None:
            logger.warning(missing)
    seam = ctx.use(FS)
    seam.grants.add(ctx, "sandbox", sandbox.grants)
    seam.restrictions.add(ctx, "sandbox", sandbox.restricts)
    # A model reads the paths of the place where its commands run, and hands them on.
    seam.names.add(ctx, "sandbox", sandbox.workdir)

    def facts(gathered: Facts) -> None:
        gathered.lines["sandbox mode"] = _MODES[sandbox.mode(gathered.agent.session)]
        held = sandbox.strength(gathered.agent.session)
        gathered.lines["commands are held"] = _STRENGTHS[held]
        gathered.lines.update(sandbox.facts(gathered.agent.session))

    ctx.on(RUNTIME_FACTS, facts)
    ctx.provide(SANDBOX, sandbox)

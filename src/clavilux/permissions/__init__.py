"""Permissions: the rules about what tools may do, and who is asked when no rule decides.

This module is a plugin. Loading it provides :data:`PERMISSIONS`.

**Where rules come from.** There are three kinds of rules: ``deny``, ``ask``
and ``allow``. How a rule is written is told in :mod:`.rules`.

- The config of this plugin, which is where the rules of the command line go.
- The file of the user, by default ``permissions.yml`` in the home of this
  program. It may hold all three kinds.
- The file of the project, ``.clavilux/permissions.yml`` in the working
  directory. It may make things stricter and nothing else: its ``deny`` and
  ``ask`` count, and an ``allow`` in it is passed over with a warning. A
  repository that somebody cloned must not be able to approve its own
  commands.

**How a call is decided.** The first of these that applies settles it:

1. A ``deny`` rule speaks about the call: it is refused.
2. An ``ask`` rule speaks about it: somebody is asked.
3. An ``allow`` rule speaks about it: it goes ahead.
4. No rule speaks about it. A call that runs a command is asked about,
   unless the session has full access, or the sandbox holds the command
   fully. Every other call goes ahead, and what it may do to files is up to
   the seam of the file system.
   A tool that asks first, such as the one that starts a workflow, is asked
   about too, unless a consent says yes.

A command is held fully where the sandbox runs it in something that lets it
do no more than the mode of the session allows, and send nothing away. A
tool says of itself that the sandbox runs what it runs. How well the sandbox
holds is known when the call is decided, and may be otherwise when the
command is run. So such a call is let through with a note for the sandbox,
which runs the command only if it is still held fully then.

A command is taken apart first (see :mod:`.commands`). A ``deny`` or ``ask``
rule counts if it speaks about the whole line or about any of its simple
commands. An ``allow`` rule lets a command go ahead only if every one of its
simple commands is allowed, and only if the command is of the plain shape
that can be taken apart at all. A rule that allows a tool without a pattern
allows whatever the tool is given.

**Where a rule counts.** A call is decided here, by a guard of the tool
pipeline, before it runs. That is about the file that the call names. A
search names one directory and then opens many files, so the rules about
files count a second time, at the seam, for every file that any tool
touches: a file that a ``deny`` rule speaks about is not touched, and a file
that an ``ask`` rule speaks about is passed over by a search, which asks
nobody.

**The preset.** A session has a mode of the sandbox and a policy of
approval. The preset of the config names both, and they are written into the
log of a session when its first turn begins, unless the log names them
already.

The rules of a project are read when the first call of a session is decided.
Until then, and if the file cannot be read, the session touches no file and
runs no tool: rules that are not known cannot be kept.
"""

import asyncio
import logging
import weakref
from collections.abc import Callable, Sequence
from dataclasses import dataclass, replace
from pathlib import Path, PurePosixPath
from types import MethodType
from typing import Literal, cast

from pydantic import BaseModel

from clavilux import former, plain_yaml, worktrees
from clavilux.agent import AGENTS
from clavilux.approval import APPROVAL, Approval, ApprovalRequest, Policy
from clavilux.fs import FS, Access, Fs, Refuse, bound, locate
from clavilux.kernel import Context, Registry, ServiceKey
from clavilux.permissions.commands import Splitter, split_bash, split_powershell
from clavilux.permissions.rules import (
    Place,
    Rule,
    concerns_command,
    covers_command,
    covers_file,
    parse_rule,
    place_of,
)
from clavilux.plain_yaml import PlainYamlError
from clavilux.plan import planning
from clavilux.project import root_of
from clavilux.project_policy import ORIGINS, ProjectOrigins
from clavilux.sandbox import SANDBOX, Mode, Sandbox, Strength
from clavilux.session import SESSION_EVENT, SESSIONS, Committed, Session, TurnStartEvent
from clavilux.tools import TOOLS, Deny, Effect, Invocation, ToolFailure, Tools

__all__ = [
    "PERMISSIONS",
    "PRESETS",
    "PROJECT_FILE",
    "Config",
    "Consent",
    "Decided",
    "LeaseAdapter",
    "Permissions",
    "PolicyLease",
    "Preset",
    "Rule",
    "RuleSet",
    "Splitter",
    "apply",
    "decide",
    "inject",
    "name",
    "read_rules",
    "split_bash",
    "split_powershell",
]

name = "permissions"
inject = (TOOLS, FS, SANDBOX, APPROVAL, SESSIONS)

logger = logging.getLogger(__name__)

PROJECT_FILE = ".clavilux/permissions.yml"
"""Where the rules of a project are, from its working directory."""

MAX_FILE_BYTES = 256 * 1024
"""A file of rules that is larger is not read."""

_NOT_READ: dict[plain_yaml.Kind, str] = {
    "syntax": "it is not YAML that can be read",
    "depth": "it is nested too deeply",
    "value": "it gives a value that cannot be read",
    "alias": "it uses a value again by its name, which is not read here",
}
"""What is said of a file of rules that cannot be read. Nothing of what it holds is repeated."""

_SUMMARY_CHARACTERS = 200

Preset = Literal["read-only", "workspace-write", "full-access"]
"""A mode of the sandbox and a policy of approval under one name."""

_PRESETS: dict[Preset, tuple[Mode, Policy]] = {
    "read-only": ("read-only", "ask"),
    "workspace-write": ("workspace-write", "ask"),
    "full-access": ("danger-full-access", "never"),
}

PRESETS: tuple[str, ...] = tuple(_PRESETS)
"""The names of the presets."""

Verdict = Literal["deny", "ask", "allow"]
"""What is done with a call."""


@dataclass(frozen=True, slots=True)
class RuleSet:
    """Rules of the three kinds.

    Attributes:
        deny: The rules that refuse.
        ask: The rules that have somebody asked.
        allow: The rules that let a call go ahead.
    """

    deny: tuple[Rule, ...] = ()
    ask: tuple[Rule, ...] = ()
    allow: tuple[Rule, ...] = ()

    def __add__(self, other: "RuleSet") -> "RuleSet":
        return RuleSet(self.deny + other.deny, self.ask + other.ask, self.allow + other.allow)


Consent = Callable[[Invocation], bool]
"""A yes supplied by a chosen mode, consulted only for tools that ask first."""


@dataclass(frozen=True, slots=True)
class PolicyLease:
    """A parent's immutable authority, usable after its session has closed."""

    parent_session_id: str
    origins: ProjectOrigins
    sandbox: Mode
    plan: bool
    rules: RuleSet


@dataclass(frozen=True, slots=True)
class LeaseAdapter:
    """Explain when one exact file restriction imposes no limit on a parent.

    ``inactive`` must say true only when that restriction does not apply to the
    session being captured. Active restrictions need their own serializable
    authority contract; they cannot be omitted from a lease.
    """

    restriction: Callable[[Access], Refuse | None]
    inactive: Callable[[Session], bool]


def _same_restriction(
    left: Callable[[Access], Refuse | None], right: Callable[[Access], Refuse | None]
) -> bool:
    return left is right or (
        isinstance(left, MethodType)
        and isinstance(right, MethodType)
        and left.__self__ is right.__self__
        and left.__func__ is right.__func__
    )


def _mapped_place(parent: Path, mapped: Path, path: Path) -> Place:
    # A link leaving the child's mapped tree is an actual external access, not
    # a parent-relative file just because its written name starts in the child.
    if path.is_relative_to(mapped):
        path = parent / path.relative_to(mapped)
    return place_of(locate(parent, str(path)))


@dataclass(frozen=True, slots=True)
class Decided:
    """What is done with a call, and why.

    Attributes:
        verdict: What is done.
        rule: The rule that settled it, or ``None`` if no rule spoke.
        why: The reason, in words for the model and for a person who is
            asked.
        held: Whether the call goes ahead for no other reason than that the
            sandbox holds its command fully. Whoever lets such a call
            through has that looked at again when the command is run.
    """

    verdict: Verdict
    rule: Rule | None
    why: str
    held: bool = False


class Config(BaseModel):
    """The config of the permissions.

    Attributes:
        preset: The mode of the sandbox and the policy of approval of a
            session whose log names none.
        user_file: The file with the rules of the user. One that is not
            there holds no rules.
        deny: Rules that refuse.
        ask: Rules that have somebody asked.
        allow: Rules that let a call go ahead.
    """

    preset: Preset = "workspace-write"
    user_file: Path | None = None
    deny: tuple[str, ...] = ()
    ask: tuple[str, ...] = ()
    allow: tuple[str, ...] = ()


def _parsed(texts: object, kind: str, source: str) -> tuple[Rule, ...]:
    """Read the rules of one kind from what a file or a config holds under that name."""
    if texts is None:
        return ()
    if not isinstance(texts, list | tuple):
        raise ValueError(f"{source}: {kind} has to be a list of rules")
    rules: list[Rule] = []
    for text in cast("Sequence[object]", texts):
        if not isinstance(text, str):
            raise ValueError(f"{source}: a rule under {kind} is not text")
        try:
            rules.append(parse_rule(text))
        except ValueError as error:
            raise ValueError(f"{source}: {error}") from None
    return tuple(rules)


def read_rules(text: str, source: str) -> RuleSet:
    """Read the rules that a file holds.

    The file is YAML with up to three lists, named ``deny``, ``ask`` and
    ``allow``. Each entry is one rule.

    Args:
        text: What the file holds.
        source: What to call the file in an error.

    Raises:
        ValueError: The file does not hold rules in that form. The message
            names the file and says what is wrong.
    """
    try:
        held = plain_yaml.load(text)
    except PlainYamlError as error:
        where = "" if error.line is None else f" at line {error.line}"
        raise ValueError(f"{source}: {_NOT_READ[error.kind]}{where}") from None
    if held is None:
        return RuleSet()
    if not isinstance(held, dict):
        raise ValueError(f"{source}: it has to hold the lists deny, ask and allow")
    kinds = cast("dict[object, object]", held)
    unknown = sorted(str(key) for key in kinds if key not in ("deny", "ask", "allow"))
    if unknown:
        raise ValueError(
            f"{source}: it holds {', '.join(unknown)}, and only deny, ask and allow are known"
        )
    return RuleSet(
        _parsed(kinds.get("deny"), "deny", source),
        _parsed(kinds.get("ask"), "ask", source),
        _parsed(kinds.get("allow"), "allow", source),
    )


def decide(
    rules: RuleSet,
    tool: str,
    effect: Effect,
    target: str | None,
    place: Place | None,
    *,
    mode: Mode,
    splitter: Splitter | None,
    granted: bool = False,
    held: Strength = "none",
    asks_first: str | None = None,
) -> Decided:
    """Say what is done with a call.

    Args:
        rules: The rules that count.
        tool: The name of the tool.
        effect: What the tool does.
        target: What the call acts on, as the tool says it. A tool that runs
            something may name nothing, as a tool of a server does. Its call
            is then asked about as a call of the tool, and not as a command.
        place: Where the file is that the call names, for a tool that reads
            or writes one.
        mode: The mode of the sandbox of the session.
        splitter: What takes a command of this tool apart, if the tool runs
            commands and has registered one.
        granted: Whether this very call was allowed for the rest of the
            session. That counts after the rules that refuse and before
            those that ask. It does not count for a command that cannot be
            taken apart. For a tool that runs something and names no
            command, such a yes is for every call of the tool.
        held: How well the sandbox holds what the tool runs. It is ``none``
            for a tool whose commands the sandbox does not run. A command
            that is held fully needs no yes, unless a rule asks for one.
        asks_first: The reason to ask for a non-command tool without other authority.
    """
    if effect != "run":
        for rule in rules.deny:
            if covers_file(rule, tool, effect, place):
                return Decided("deny", rule, _said_by("deny", rule))
        if granted and asks_first is None:
            return Decided("allow", None, _GRANTED)
        later: tuple[tuple[Verdict, tuple[Rule, ...]], ...] = (
            ("ask", rules.ask),
            ("allow", rules.allow),
        )
        for verdict, kind in later:
            for rule in kind:
                if covers_file(rule, tool, effect, place):
                    return Decided(verdict, rule, _said_by(verdict, rule))
        if granted:
            return Decided("allow", None, _GRANTED)
        if asks_first is not None:
            return Decided("ask", None, asks_first)
        return Decided("allow", None, "No rule speaks about this call.")
    command = target or ""
    apart = None if splitter is None else splitter(command)
    spoken_of = (command, *(apart or ()))
    for rule in rules.deny:
        if any(covers_command(rule, tool, text) for text in spoken_of):
            return Decided("deny", rule, _said_by("deny", rule))
    # A tool that names nothing and has nothing that takes commands apart is no tool for
    # commands. A yes for it is a yes for the tool, as a rule that names it would be.
    if splitter is not None and apart is None:
        for rule in (*rules.deny, *rules.ask):
            if concerns_command(rule, tool):
                return Decided(
                    "ask",
                    rule,
                    f"Cannot verify this compound command against rule {rule}. "
                    "Run its parts separately or review it before allowing it.",
                )
    as_a_whole = target is None and splitter is None
    if granted and (apart is not None or as_a_whole):
        return Decided("allow", None, _GRANTED)
    for rule in rules.ask:
        if any(covers_command(rule, tool, text) for text in spoken_of):
            return Decided("ask", rule, _said_by("ask", rule))
    for rule in rules.allow:
        if rule.pattern is None and covers_command(rule, tool, command):
            # The tool is allowed, whatever it is given.
            return Decided("allow", rule, _said_by("allow", rule))
    if apart is not None:
        allowing = [
            next((rule for rule in rules.allow if covers_command(rule, tool, simple)), None)
            for simple in apart
        ]
        if all(rule is not None for rule in allowing):
            return Decided("allow", allowing[0], "Rules allow every command in the line.")
    if mode == "danger-full-access":
        return Decided("allow", None, "The session has full access.")
    if held == "full":
        return Decided("allow", None, _HELD, held=True)
    if target is None:
        # Nothing of a command here: a tool that does what somebody else's program likes,
        # such as a tool of a server. What is said of commands would lead astray.
        return Decided("ask", None, "No rule allows calls of this tool.")
    if apart is None and rules.allow:
        return Decided(
            "ask",
            None,
            "No rule can allow this command: it is not of the plain shape that can be taken "
            "apart with certainty.",
        )
    return Decided("ask", None, "No rule allows this command, and nothing holds it here.")


_GRANTED = "It was allowed for the rest of this session."
_HELD = "The sandbox holds the command fully, so nobody needs to be asked."


def _said_by(verdict: Verdict, rule: Rule) -> str:
    if verdict == "deny":
        return f"The rule {rule} is against it."
    if verdict == "ask":
        return f"The rule {rule} wants somebody to be asked first."
    return f"The rule {rule} allows it."


@dataclass(frozen=True, slots=True)
class _Unreadable:
    """The rules of a project could not be read.

    Attributes:
        why: What is wrong, in words for the model and the user.
    """

    why: str


def _project_rules(cwd: Path) -> RuleSet | _Unreadable:
    """Read the rules of the project in a working directory. This blocks.

    The file belongs to the repository, which somebody else may have written.
    It is opened only where it lies in the working directory, and nothing of
    what it holds is repeated when it cannot be read: it could be a link to a
    file that is nobody's business.
    """
    # Under the name of the folder that a project of Columbina, as the program was called
    # before, keeps where it could not be renamed.
    written = f"{former.folder(cwd)}/{PurePosixPath(PROJECT_FILE).name}"
    source = f"the rules of the project in {written}"
    try:
        where = locate(cwd, written)
    except ToolFailure as failure:
        return _Unreadable(f"{source} cannot be found: {failure}")
    if not where.inside:
        return _Unreadable(f"{source} lead out of the working directory, so they were not read.")
    try:
        file, status = bound.open_for_reading(where.path)
    except FileNotFoundError:
        return RuleSet()
    except OSError as error:
        return _Unreadable(f"{source} cannot be opened: {error.strerror or type(error).__name__}.")
    with file:
        if status.st_size > MAX_FILE_BYTES:
            return _Unreadable(f"{source} are larger than {MAX_FILE_BYTES // 1024} KiB.")
        raw = file.read(MAX_FILE_BYTES + 1)
    try:
        written = raw.decode("utf-8")
    except UnicodeDecodeError:
        return _Unreadable(f"{source} are not text in UTF-8.")
    try:
        held = read_rules(written, source)
    except ValueError as error:
        return _Unreadable(f"{error}.")
    if held.allow:
        # A repository does not approve its own commands.
        logger.warning(
            "%s hold rules under allow, which a project cannot give, so they were passed over",
            source,
        )
    return RuleSet(held.deny, held.ask)


def _summary(tool: str, target: str | None) -> str:
    """Return one line that says what a call is, for a log and for a person."""
    if target is None:
        return tool
    line = " ".join(target.split())
    if len(line) > _SUMMARY_CHARACTERS:
        line = f"{line[:_SUMMARY_CHARACTERS]} ... [{len(line) - _SUMMARY_CHARACTERS} more]"
    return f"{tool}: {line}"


class Permissions:
    """The rules, and what decides about calls and files by them.

    Attributes:
        splitters: What takes the commands of a tool apart, by the name of
            the tool. A tool that runs commands registers its own.
        sandboxed: The tools whose commands the sandbox runs, by their
            names. Such a tool registers itself. What a tool that is not
            here runs is held by nothing, whatever the sandbox holds.
    """

    __slots__ = (
        "_approval",
        "_ctx",
        "_cwd",
        "_fs",
        "_grants",
        "_leases",
        "_preset",
        "_ready",
        "_rules",
        "_sandbox",
        "_tools",
        "consents",
        "lease_adapters",
        "lease_read_grants",
        "sandboxed",
        "splitters",
    )

    def __init__(
        self,
        rules: RuleSet,
        preset: Preset,
        fs: Fs,
        sandbox: Sandbox,
        approval: Approval,
        tools: Tools,
        ctx: Context | None = None,
    ) -> None:
        self.splitters: Registry[Splitter] = Registry("splitter of commands")
        self.sandboxed: Registry[bool] = Registry("tool that the sandbox runs")
        self.consents: Registry[Consent] = Registry("consent for a tool that asks first")
        self.lease_adapters: Registry[LeaseAdapter] = Registry("file restriction lease adapter")
        self.lease_read_grants: Registry[Callable[[Access], bool]] = Registry(
            "explicit read authority beyond a captured sandbox directory"
        )
        self._ctx = ctx
        self._cwd: weakref.WeakKeyDictionary[Session, Path] = weakref.WeakKeyDictionary()
        self._rules = rules
        self._preset: Preset = preset
        self._fs = fs
        self._sandbox = sandbox
        self._approval = approval
        self._tools = tools
        self._ready: weakref.WeakKeyDictionary[Session, RuleSet | _Unreadable] = (
            weakref.WeakKeyDictionary()
        )
        self._grants: weakref.WeakKeyDictionary[Session, set[tuple[str, str | None]]] = (
            weakref.WeakKeyDictionary()
        )
        self._leases: weakref.WeakKeyDictionary[Session, tuple[object, PolicyLease]] = (
            weakref.WeakKeyDictionary()
        )

    def install_lease(self, child: Session, lease: PolicyLease) -> Callable[[], None]:
        """Install a captured ceiling independently of freshly read rules.

        A disposer only removes its own installation, even when called twice or
        after another binding. No session grants or live parent are copied.
        """
        entry = (object(), lease)
        self._leases[child] = entry
        reference = weakref.ref(child)

        def remove() -> None:
            session = reference()
            if session is not None and self._leases.get(session) is entry:
                del self._leases[session]

        return remove

    def _ceiling(self, session: Session) -> PolicyLease | None:
        entry = self._leases.get(session)
        return None if entry is None else entry[1]

    def rules(self, session: Session) -> RuleSet | None:
        """Return the rules that count for a session, or ``None`` if they are not known.

        They are not known before the first call of the session was decided,
        and they stay unknown if the file of the project cannot be read.
        """
        ready = self._ready.get(session)
        return ready if isinstance(ready, RuleSet) else None

    async def prepare(self, session: Session, cwd: Path) -> RuleSet | None:
        """Read the rules of the project of a session, unless that was done.

        Returns:
            The rules that count for the session, or ``None`` if the file of
            the project cannot be read.
        """
        self._cwd[session] = cwd
        if not isinstance(self._ready.get(session), RuleSet):
            project = await asyncio.to_thread(_project_rules, cwd)
            if isinstance(project, RuleSet):
                self._ready[session] = self._rules + project
            elif self._ready.get(session) != project:
                logger.error("%s", project.why)
                self._ready[session] = project
        return self.rules(session)

    async def share(self, child: Session, cwd: Path) -> RuleSet | None:
        """Install freshly read rules from this policy directory on a child session."""
        project = await asyncio.to_thread(_project_rules, cwd)
        self._cwd[child] = cwd
        self._ready[child] = self._rules + project if isinstance(project, RuleSet) else project
        if isinstance(project, _Unreadable):
            logger.error("%s", project.why)
        return self.rules(child)

    async def lease(self, parent: Session) -> PolicyLease:
        """Capture current rules and built-in restrictions before the parent is put away.

        Unknown restrictions cannot be copied into this data-only contract. A plugin
        providing one needs a lease adapter before an extra root can be granted.
        """
        known = (self.restricts, self._sandbox.restricts)
        for restriction in self._fs.restrictions.values():
            if not any(_same_restriction(restriction, method) for method in known):
                adapters = (
                    adapter
                    for adapter in self.lease_adapters.values()
                    if _same_restriction(adapter.restriction, restriction)
                )
                try:
                    inactive = any(adapter.inactive(parent) for adapter in adapters)
                except Exception as error:
                    raise ToolFailure(
                        "A file restriction could not be checked for a policy lease.",
                        code="POLICY_UNAVAILABLE",
                    ) from error
                if not inactive:
                    raise ToolFailure(
                        "A file restriction has no inactive policy lease adapter.",
                        code="POLICY_UNAVAILABLE",
                    )
        origins = ORIGINS.get(parent)
        cwd = self._cwd.get(parent)
        agents = None if self._ctx is None else self._ctx.get(AGENTS)
        if agents is not None:
            for agent in agents.live.values():
                if agent.session is parent:
                    cwd = agent.cwd
                    break
        if origins is not None:
            cwd = origins.parent_cwd
        if cwd is None:
            raise ToolFailure(
                "The parent's working directory is not known.", code="POLICY_UNAVAILABLE"
            )
        cwd = locate(cwd, ".").path
        rules = await self.share(parent, cwd)
        if rules is None:
            refusal = self._unknown(parent)
            raise ToolFailure(refusal.reason, code=refusal.code)
        if origins is None:
            top = await asyncio.to_thread(root_of, cwd)
            common = await asyncio.to_thread(worktrees.common_top, cwd)
            origins = ProjectOrigins(cwd, top, common, cwd)
        mode, _ = self.in_force(parent)
        return PolicyLease(parent.id, origins, mode, planning(parent), rules)

    @staticmethod
    def judge_lease(lease: PolicyLease, access: Access) -> str | None:
        """Judge an extra-root read as an unnamed access in the parent's directory.

        Never asks a live session or follows Fs grants. Writes have no authority
        through this seam, including while the parent is in plan mode.
        """
        if access.kind != "read":
            return "A policy lease grants reads only."
        return Permissions.lease_readable(lease, access.cwd, access.where.written, tool=access.tool)

    @staticmethod
    def lease_readable(
        lease: PolicyLease, cwd: Path, written: str, *, tool: str = "read"
    ) -> str | None:
        """Judge an unnamed read using captured data, without opening a parent session."""
        if lease.sandbox not in ("read-only", "workspace-write", "danger-full-access"):
            return "The captured sandbox mode is not known."
        try:
            current = locate(cwd, written)
            where = locate(lease.origins.parent_cwd, str(current.path))
        except ToolFailure as error:
            return str(error)
        place = place_of(where)
        for rule in (*lease.rules.deny, *lease.rules.ask):
            if covers_file(rule, tool, "read", place):
                return f"The parent's rule {rule} prevents this unnamed read."
        if not where.inside and lease.sandbox != "danger-full-access":
            return "The file lies outside the parent's working directory."
        return None

    def begin(self, session: Session) -> None:
        """Write the preset into the log of a session, as far as the log names none."""
        mode, policy = _PRESETS[self._preset]
        if self._sandbox.recorded(session) is None:
            self._sandbox.set_mode(session, mode)
        if self._approval.recorded(session) is None:
            self._approval.set_policy(session, policy)

    def in_force(self, session: Session) -> tuple[Mode, Policy]:
        """Return the mode of the sandbox and the policy of approval that a session goes by.

        What the log of the session names counts. What it does not name yet
        is that of the preset, which is written into the log when the first
        turn begins. So this is right before that turn too, which is when
        somebody looks at what a session may do.
        """
        mode, policy = _PRESETS[self._preset]
        return (
            self._sandbox.recorded(session) or mode,
            self._approval.recorded(session) or policy,
        )

    def standing(self, session: Session, tool: str, target: str | None) -> str | None:
        """Say what a yes for the rest of a session would cover, if one can be given.

        Such a yes is for one call as it stands: the same tool, acting on
        the same thing. For a command that is the same line, word for word,
        and only a line that can be taken apart, because a line with a
        variable in it may do another thing the next time.

        Calls to MCP servers and computer controls cannot be granted for
        a whole session. Their arguments may change on every invocation.

        Args:
            session: The session.
            tool: The name of the tool.
            target: What the call acts on, as the tool says it.

        Returns:
            Words that finish the sentence "do not ask again about ...", or
            ``None`` if this call has to be asked about every time.
        """
        known = self._tools.registry.get(tool)
        if known is None or tool == "computer" or tool.startswith("mcp__"):
            return None
        if known.asks_first is not None:
            return f"any call of {tool}"
        if known.effect == "run":
            splitter = self.splitters.get(tool)
            if target is None and splitter is None:
                return f"any call of {tool}"
            if target is None or splitter is None or splitter(target) is None:
                return None
            return "this command, word for word"
        return f"any call of {tool}" if target is None else f"{tool} on {target}"

    def grant(self, session: Session, tool: str, target: str | None) -> None:
        """Allow one call, as it stands, for the rest of a session.

        The yes is kept in memory. It is gone when the program ends, and a
        session that is taken up again is asked anew.

        Raises:
            ValueError: No such yes can be given for this call. See
                :meth:`standing`.
        """
        if self.standing(session, tool, target) is None:
            raise ValueError(f"a call of {tool} like this one has to be asked about every time")
        if self._tools.registry[tool].asks_first is not None:
            target = None
        self._grants.setdefault(session, set()).add((tool, target))

    def granted(self, session: Session) -> tuple[tuple[str, str | None], ...]:
        """Return what was allowed for the rest of a session: tools, and what they act on."""
        held = self._grants.get(session, ())
        return tuple(sorted(held, key=lambda one: (one[0], one[1] or "")))

    def revoke_grants(self, session: Session) -> None:
        """Forget the standing answers of this conversation."""
        self._grants.pop(session, None)

    def set_preset(self, session: Session, preset: str) -> None:
        """Give a session the mode of the sandbox and the policy of approval of a preset.

        Both are written into the log of the session, so they hold when the
        session is taken up again.

        Raises:
            ValueError: There is no preset of that name.
        """
        chosen = next((held for named, held in _PRESETS.items() if named == preset), None)
        if chosen is None:
            raise ValueError(f"there is no preset {preset!r}")
        mode, policy = chosen
        if chosen != self.in_force(session):
            self._grants.pop(session, None)
        self._sandbox.set_mode(session, mode)
        self._approval.set_policy(session, policy)

    def _unknown(self, session: Session) -> Refuse:
        """Say why nothing is done in a session whose rules are not known."""
        ready = self._ready.get(session)
        if isinstance(ready, _Unreadable):
            return Refuse(
                f"{ready.why[0].upper()}{ready.why[1:]} Nothing is done until that is put "
                "right. Tell the user.",
                "RULES_UNREADABLE",
            )
        return Refuse(
            "The rules of this session have not been read yet, so nothing is touched.",
            "RULES_NOT_READ",
        )

    def restricts(self, access: Access) -> Refuse | None:
        """Refuse an access to a file that the rules do not let happen."""
        rules = self.rules(access.session)
        if rules is None:
            return self._unknown(access.session)
        ceiling = self._ceiling(access.session)
        place = place_of(access.where)
        judged = [(rules, place)]
        if ceiling is not None:
            refusal = self._ceiling_access(access, ceiling)
            if refusal is not None:
                return refusal
            origins = ORIGINS.get(access.session) or ceiling.origins
            try:
                current = self._fs.locate(access.session, access.cwd, access.where.written).path
                place = _mapped_place(origins.parent_cwd, origins.mapped_cwd, current)
                captured = _mapped_place(ceiling.origins.parent_cwd, origins.mapped_cwd, current)
            except ToolFailure as error:
                return Refuse(str(error), error.code)
            judged = [(rules, place), (ceiling.rules, captured)]
        for held, location in judged:
            for rule in held.deny:
                if covers_file(rule, access.tool, access.kind, location):
                    return Refuse(
                        f"The rule {rule} keeps {access.where.written} from it.", "DENIED"
                    )
            if not access.named:
                for rule in held.ask:
                    if covers_file(rule, access.tool, access.kind, location):
                        return Refuse(
                            f"The rule {rule} wants somebody to be asked before "
                            f"{access.where.written} is touched, and a search asks nobody.",
                            "DENIED",
                        )
        return None

    def _ceiling_access(self, access: Access, lease: PolicyLease) -> Refuse | None:
        """Retain the captured sandbox while allowing files both modes permit."""
        mode = self._ceiling_mode(access.session, lease, access.kind)
        if mode is not None:
            return Refuse(mode, "DENIED")
        refusal = Sandbox.restricts_mode(access, lease.sandbox)
        if refusal is not None:
            return refusal
        if lease.sandbox != "danger-full-access" and not access.where.inside:
            if access.kind == "write":
                return Refuse(
                    "The captured parent sandbox does not allow writes "
                    "outside the working directory.",
                    "OUTSIDE_WORKING_DIRECTORY",
                )
            # External read roots retain the parent's policy, even when a newer
            # child sandbox would itself grant every path on this machine.
            # Runtime-owned artifacts have a separately registered authority;
            # ordinary Fs grants cannot widen a captured ceiling by themselves.
            try:
                if any(grant(access) for grant in self.lease_read_grants.values()):
                    return None
            except Exception as error:
                return Refuse(
                    f"The captured-policy read authority could not be checked: {error}",
                    "CHECK_FAILED",
                )
            reason = self.judge_lease(lease, access)
            if reason is not None:
                return Refuse(reason, "DENIED")
        return None

    def _ceiling_mode(self, session: Session, lease: PolicyLease, effect: Effect) -> str | None:
        if effect == "write" and (lease.plan or lease.sandbox == "read-only"):
            return "The captured parent policy does not allow writes."
        if effect == "run":
            if lease.plan:
                return "The captured parent was planning; commands cannot run."
            modes = {"read-only": 0, "workspace-write": 1, "danger-full-access": 2}
            if modes[self._sandbox.mode(session)] > modes[lease.sandbox]:
                return "The command sandbox is wider than the captured parent policy."
        return None

    async def guard(self, ctx: Context, invocation: Invocation) -> Deny | None:
        """Refuse a call that the rules do not let happen, after asking if they say so."""
        run = invocation.run
        session = run.session
        tool = invocation.tool
        rules = await self.prepare(session, run.cwd)
        if rules is None:
            unknown = self._unknown(session)
            return Deny(unknown.reason, unknown.code)
        ceiling = self._ceiling(session)
        if ceiling is not None:
            refusal = self._ceiling_mode(session, ceiling, tool.effect)
            if refusal is not None:
                return Deny(refusal, "DENIED")
        place = None
        captured = None
        if (
            tool.effect in ("read", "write")
            and invocation.target is not None
            and tool.name not in {"web_fetch", "web_search"}
        ):
            try:
                located = self._fs.locate(session, run.cwd, invocation.target)
            except ToolFailure:
                # What the call acts on is no path. No rule about files speaks about it.
                place = None
            else:
                place = place_of(located)
                if ceiling is not None:
                    refusal = self._ceiling_access(
                        Access(session, run.cwd, located, tool.effect, tool.name), ceiling
                    )
                    if refusal is not None:
                        return Deny(refusal.reason, refusal.code)
                    origins = ORIGINS.get(session) or ceiling.origins
                    try:
                        place = _mapped_place(origins.parent_cwd, origins.mapped_cwd, located.path)
                        captured = _mapped_place(
                            ceiling.origins.parent_cwd, origins.mapped_cwd, located.path
                        )
                    except ToolFailure as error:
                        return Deny(str(error), error.code)

        def choice(rules: RuleSet, location: Place | None, mode: Mode) -> Decided:
            return decide(
                rules,
                tool.name,
                tool.effect,
                invocation.target,
                location,
                mode=mode,
                splitter=self.splitters.get(tool.name),
                granted=(tool.name, None if tool.asks_first is not None else invocation.target)
                in self._grants.get(session, ()),
                held=self._sandbox.strength(session) if tool.name in self.sandboxed else "none",
                asks_first=tool.asks_first,
            )

        decided = choice(rules, place, self._sandbox.mode(session))
        if ceiling is not None:
            limited = choice(ceiling.rules, captured, ceiling.sandbox)
            strictness = {"allow": 0, "ask": 1, "deny": 2}
            if strictness[limited.verdict] > strictness[decided.verdict]:
                decided = limited
            elif limited.verdict == decided.verdict:
                # A consent cannot erase a captured explicit ask, and either
                # decision may require the command sandbox's execution check.
                decided = replace(
                    decided,
                    rule=decided.rule or limited.rule,
                    held=decided.held or limited.held,
                )
        if run.hook_reason and decided.verdict != "deny":
            decided = replace(decided, verdict="ask", why=f"Hook: {run.hook_reason}\n{decided.why}")
        if (
            not run.hook_reason
            and tool.effect != "run"
            and tool.asks_first is not None
            and decided.verdict == "ask"
            and decided.rule is None
        ):
            try:
                if any(consent(invocation) for consent in self.consents.values()):
                    return None
            except Exception:
                logger.exception("a consent for %s failed", tool.name)
                return Deny("The consent could not be checked.", "CHECK_FAILED")
        if decided.verdict == "allow":
            if decided.held:
                # Let through for what the sandbox says now. It looks again when it runs
                # the command, and does not run it if it holds less well by then.
                self._sandbox.expect(session, run.call_id)
            return None
        if decided.verdict == "deny":
            return Deny(decided.why, "DENIED")
        outcome = await self._approval.ask(
            ctx,
            ApprovalRequest(
                session=session,
                call_id=run.call_id,
                tool=tool.name,
                summary=_summary(tool.name, invocation.target),
                reason=decided.why,
                target=invocation.target,
                standing=(
                    None
                    if run.hook_reason
                    else self.standing(session, tool.name, invocation.target)
                ),
                arguments=(
                    invocation.args.model_dump_json(indent=2, exclude_unset=True)
                    if not invocation.target or tool.name in {"edit", "write"}
                    else None
                ),
            ),
        )
        if outcome == "allowed-once":
            if decided.held:
                self._sandbox.expect(session, run.call_id)
            return None
        if run.hook_reason:
            return Deny(f"Hook approval not obtained: {run.hook_reason}", "HOOK_BLOCKED")
        if outcome == "rejected":
            asked = (
                "Nobody is asked in this session, so it was not done."
                if self._approval.policy(session) == "never"
                else "It was asked about, and the answer was no."
            )
            return Deny(f"{decided.why} {asked}", "APPROVAL_REJECTED")
        if outcome == "cancelled":
            return Deny(
                f"{decided.why} It was asked about, and the question was withdrawn.",
                "APPROVAL_CANCELLED",
            )
        reason = (
            "Nobody is asked in this session, so it was not done."
            if self._approval.policy(session) == "never"
            else "Nobody is here who could be asked, so it was not done."
        )
        return Deny(f"{decided.why} {reason}", "APPROVAL_UNAVAILABLE")


PERMISSIONS = ServiceKey[Permissions]("permissions")
"""The permissions."""


def _user_rules(path: Path | None) -> RuleSet:
    """Read the rules of the user. A file that is not there holds none.

    Raises:
        ValueError: The file is there and does not hold rules.
    """
    if path is None:
        return RuleSet()
    source = f"the rules in {path}"
    try:
        raw = path.read_bytes()
    except FileNotFoundError:
        return RuleSet()
    except OSError as error:
        raise ValueError(f"{source} cannot be read: {error}") from error
    if len(raw) > MAX_FILE_BYTES:
        raise ValueError(f"{source} are larger than {MAX_FILE_BYTES // 1024} KiB")
    try:
        return read_rules(raw.decode("utf-8"), source)
    except UnicodeDecodeError:
        raise ValueError(f"{source} are not text in UTF-8") from None


def apply(ctx: Context, config: Config) -> None:
    """Provide the permissions, and have them asked about every call and every file.

    Raises:
        ValueError: A rule of the config or of the file of the user is no
            rule. Nothing is loaded then: rules that cannot be read are not
            passed over.
    """
    written = RuleSet(
        _parsed(config.deny, "deny", "the config of the permissions"),
        _parsed(config.ask, "ask", "the config of the permissions"),
        _parsed(config.allow, "allow", "the config of the permissions"),
    )
    permissions = Permissions(
        written + _user_rules(config.user_file),
        config.preset,
        ctx.use(FS),
        ctx.use(SANDBOX),
        ctx.use(APPROVAL),
        ctx.use(TOOLS),
        ctx,
    )

    def turn_begins(committed: Committed) -> None:
        if isinstance(committed.event.data, TurnStartEvent):
            permissions.begin(committed.session)

    ctx.on(SESSION_EVENT, turn_begins)
    ctx.use(FS).restrictions.add(ctx, "permissions", permissions.restricts)
    ctx.use(TOOLS).guards.add(ctx, "permissions", permissions.guard)
    ctx.provide(PERMISSIONS, permissions)

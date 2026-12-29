"""The session service: where sessions are created and reopened."""

import logging
import os
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path

from clavilux.kernel import Context, Registry, ServiceKey
from clavilux.session.codec import SessionHeader
from clavilux.session.errors import SessionError, SessionStoreError, UnreadableSessionError
from clavilux.session.events import EndSeedEvent, EventData, SessionEvent
from clavilux.session.log import Session, now_ms
from clavilux.session.marks import Mark, marked, read_marks
from clavilux.session.repair import CloseReason, closing_events
from clavilux.session.store import (
    SESSION_FILE,
    Listed,
    SessionFile,
    StoredSession,
    check_session_id,
    delegated_from,
    new_session_id,
    read_session,
    removed_session,
    stored_sessions,
    workspaces,
)

logger = logging.getLogger("clavilux.session")


class Sessions:
    """Creates sessions and reopens stored ones.

    Attributes:
        kinds: The event types that sessions accept, by name.
        root: The directory under which sessions are stored, or ``None`` when
            sessions live in memory only.
        clock: Tells the time in milliseconds since the epoch.
    """

    __slots__ = ("clock", "kinds", "root")

    def __init__(self, root: Path | None) -> None:
        self.kinds: Registry[type[EventData]] = Registry("event type")
        self.root = root
        self.clock: Callable[[], int] = now_ms

    def declare(self, ctx: Context, *kinds: type[EventData]) -> None:
        """Register event types. They leave when the fiber of ``ctx`` unloads.

        Raises:
            RegistryConflictError: A type of the same name is registered.
        """
        for kind in kinds:
            self.kinds.add(ctx, kind.event_type, kind)

    def directory(self, cwd: str | Path, session_id: str) -> Path:
        """Return the directory that holds, or would hold, the session ``session_id``.

        Raises:
            SessionError: Sessions are kept in memory.
            ValueError: The id cannot name a directory.
        """
        if self.root is None:
            raise SessionError(
                "sessions are kept in memory and cannot be resumed or read back, "
                "because the session plugin was given no root"
            )
        identity = check_session_id(session_id)
        places = workspaces(self.root, cwd)
        for place in places:
            if (place / identity).exists():
                return place / identity
        return places[0] / identity

    def stored(self, cwd: str | Path, *, delegated: bool = False) -> list[Listed]:
        """List the sessions that are stored for a working directory, the last used first.

        Sessions that are kept in memory are not listed. This reads the
        beginning of every session file, so it takes the time that takes.

        Args:
            cwd: The working directory.
            delegated: Whether the sessions of subagents are listed as well.
                By default only conversations are.
        """
        if self.root is None:
            return []
        found: dict[str, Listed] = {}
        for place in workspaces(self.root, cwd):
            for item in stored_sessions(place, delegated=delegated):
                found.setdefault(item.id, item)
        return sorted(found.values(), key=lambda one: (one.modified_ms, one.id), reverse=True)

    def marks(self, cwd: str | Path) -> Mapping[str, Mark]:
        """Return what the person said of the stored sessions of a working directory, by their ids.

        A session that nothing is said of has no entry. This reads a file.
        """
        if self.root is None:
            return {}
        result: dict[str, Mark] = {}
        for place in reversed(workspaces(self.root, cwd)):
            result.update(read_marks(place).sessions)
        return result

    def mark(self, cwd: str | Path, session_id: str, change: Callable[[Mark], Mark]) -> Mark:
        """Change what is said of a stored session, and return it as it is now. This writes a file.

        Raises:
            SessionError: Sessions are kept in memory.
            UnreadableSessionError: No such session is stored.
            SessionStoreError: What is said cannot be written down.
            ValueError: The id cannot name a directory.
        """
        directory = self._stored_directory(cwd, session_id)
        return marked(directory.parent, directory.name, change)

    def delete(self, cwd: str | Path, session_id: str) -> tuple[str, ...]:
        """Take a stored session off the disk, with the sessions of its subagents.

        A session that is open for writing, in this process or in another one, is not taken. A
        subagent's session that is open is left where it is, and the log says so. What was said
        of the session goes with it.

        Returns:
            The ids of the sessions that were taken, the one that was named first.

        Raises:
            SessionError: Sessions are kept in memory.
            UnreadableSessionError: No such session is stored.
            SessionLockedError: The session is open for writing.
            SessionStoreError: The session cannot be taken off the disk.
            ValueError: The id cannot name a directory.
        """
        directory = self._stored_directory(cwd, session_id)
        place = directory.parent
        delegated = delegated_from(place, directory.name)
        removed_session(directory)
        gone = [directory.name]
        for child in delegated:
            try:
                removed_session(place / child)
            except SessionStoreError as error:
                logger.warning("a session of a subagent of %s stays: %s", session_id, error)
            else:
                gone.append(child)
        try:
            marked(place, directory.name, lambda _: Mark())
        except SessionStoreError as error:
            logger.warning("what was said of the session %s stays written: %s", session_id, error)
        return tuple(gone)

    def _stored_directory(self, cwd: str | Path, session_id: str) -> Path:
        directory = self.directory(cwd, session_id)
        if not (directory / SESSION_FILE).is_file():
            raise UnreadableSessionError(f"there is no stored session {session_id!r}")
        return directory

    def create(
        self,
        ctx: Context,
        cwd: str | Path,
        *,
        session_id: str | None = None,
        parent: str | None = None,
        delegation_depth: int = 0,
    ) -> Session:
        """Start a session that belongs to the fiber of ``ctx``.

        The session announces its events through ``ctx`` and closes when that
        fiber unloads. With a root, it is stored under ``cwd`` from its first
        event on.

        Args:
            ctx: The context of the owner.
            cwd: The working directory that the session belongs to.
            session_id: The id of the session. One is made up by default.
            parent: The id of the session that this one comes from.
            delegation_depth: How deep the session is delegated: 0 for a
                conversation, and one more than that of the parent for the
                session of a subagent.

        Raises:
            ValueError: The id cannot name a directory.
        """
        return self._start(ctx, cwd, session_id, parent, delegation_depth, ())

    def fork(
        self,
        ctx: Context,
        cwd: str | Path,
        source: Session | str,
        *,
        upto: int | None = None,
        session_id: str | None = None,
    ) -> Session:
        """Start a session that continues from a copy of another one.

        The new session begins with the events of ``source``, which are copied
        as they are and not announced. After them it gets a
        ``session/end-seed`` event, and a turn that the copy leaves open is
        closed with the reason ``forked``. The source is not changed.

        Args:
            ctx: The context of the owner of the new session.
            cwd: The working directory that both sessions belong to.
            source: The session to copy: one that is open, or the id of a
                stored one.
            upto: The position of the last event to copy. By default every
                event is copied.
            session_id: The id of the new session. One is made up by default.

        Raises:
            ValueError: ``upto`` is not a position in the source, or an id
                cannot name a directory.
            UnreadableSessionError: The stored source cannot be loaded.
        """
        events: Sequence[SessionEvent[EventData]]
        if isinstance(source, Session):
            parent, events = source.id, source.events
        else:
            parent, events = source, self.read(cwd, source).events
        if upto is not None:
            if not 0 <= upto < len(events):
                raise ValueError(f"the session {parent!r} has no event {upto}")
            events = events[: upto + 1]
        # A copy is a conversation of its own, whatever it is a copy of.
        session = self._start(ctx, cwd, session_id, parent, 0, events)
        self._take_over(session, inherited=True, reason="forked")
        return session

    def resume(self, ctx: Context, cwd: str | Path, session_id: str) -> Session:
        """Reopen a stored session to go on writing it. It belongs to the fiber of ``ctx``.

        The session gets a ``session/end-seed`` event, which marks where this
        lifetime begins. A turn that a crash left open is closed with the
        reason ``interrupted``.

        Raises:
            SessionError: Sessions are kept in memory.
            UnreadableSessionError: There is no such session, or it cannot be
                loaded without losing something.
            SessionLockedError: The session is open for writing already.
            ValueError: The id cannot name a directory.
        """
        store, events = SessionFile.open(self.directory(cwd, session_id), self.kinds)
        header = store.header
        session = Session(
            ctx,
            header.id,
            self.kinds,
            clock=self._now,
            store=store,
            events=events,
            parent=header.parent_session,
            delegation_depth=header.delegation_depth,
            created_at=header.created_at,
        )
        self._adopt(ctx, session)
        self._take_over(session, inherited=False, reason="interrupted")
        return session

    def read(self, cwd: str | Path, session_id: str) -> StoredSession:
        """Read a stored session without opening it for writing.

        Raises:
            SessionError: Sessions are kept in memory.
            UnreadableSessionError: There is no such session, or it cannot be
                loaded without losing something.
            ValueError: The id cannot name a directory.
        """
        return read_session(self.directory(cwd, session_id), self.kinds)

    def _now(self) -> int:
        return self.clock()

    def _start(
        self,
        ctx: Context,
        cwd: str | Path,
        session_id: str | None,
        parent: str | None,
        depth: int,
        events: Sequence[SessionEvent[EventData]],
    ) -> Session:
        """Start a session that begins with ``events``, and store those first."""
        created = self.clock()
        identity = new_session_id(created) if session_id is None else check_session_id(session_id)
        store: SessionFile | None = None
        if self.root is not None:
            header = SessionHeader(
                id=identity,
                created_at=created,
                cwd=os.path.abspath(cwd),  # noqa: PTH100
                parent_session=parent,
                delegation_depth=depth,
            )
            store = SessionFile.create(self.directory(cwd, identity), header)
            for event in events:
                store.write(event)
        session = Session(
            ctx,
            identity,
            self.kinds,
            clock=self._now,
            store=store,
            events=events,
            parent=parent,
            delegation_depth=depth,
            created_at=created,
        )
        return self._adopt(ctx, session)

    def _take_over(self, session: Session, *, inherited: bool, reason: CloseReason) -> None:
        """Mark what ``session`` holds as taken over, and close a turn that it leaves open."""
        session.append(EndSeedEvent(inherited=inherited))
        for data in closing_events(session.events, reason):
            session.append(data)

    def _adopt(self, ctx: Context, session: Session) -> Session:
        ctx.effect(lambda: session.close)
        return session


SESSIONS = ServiceKey[Sessions]("sessions")
"""The session service."""

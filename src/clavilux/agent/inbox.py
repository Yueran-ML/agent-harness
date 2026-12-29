"""The inbox: input that waits for an agent.

The inbox is not kept beside the session log, it is in it. Every change is an
event, and the queues are a projection of those events, so input that was
waiting when a run ended is still waiting when the session is resumed.

An input that waits is known by where it was given: the place in the log of
the event that added it, and its place among what that event added. Whoever
reads the log knows that of each input without being told. By it, an input
that waits can be taken back, or given other words, before anything reads it.
"""

from typing import ClassVar, Literal, TypeVar

from pydantic import Field

from clavilux.data import Data
from clavilux.llm.types import TextBlock, UserMessage
from clavilux.session import EventData, Projection, Session, SessionEvent
from clavilux.text import whole

Queue = Literal["next-turn", "next-step"]
"""The two queues: tasks that each open a turn, and input for the next step of a turn."""


class InboxItem(Data):
    """One input that waits for an agent.

    Attributes:
        message: What the model will read.
        source: Where the input comes from, as in ``UserMessageEvent``.
    """

    message: UserMessage
    source: str = "user"


class InboxSplicedEvent(EventData):
    """A queue of the inbox changed: items left at its front, or joined at its end."""

    event_type: ClassVar[str] = "agent/inbox/spliced"

    queue: Queue
    removed: int = 0
    added: tuple[InboxItem, ...] = ()


class InboxEditedEvent(EventData):
    """An input that waits was taken back, or given other words, before anything read it.

    Attributes:
        queue: The queue it waits in.
        at: Its place in the queue when this was written, the first being 0.
        item: What waits there from now on, or ``None`` where it was taken back.
    """

    event_type: ClassVar[str] = "agent/inbox/edited"

    queue: Queue
    at: int = Field(ge=0)
    item: InboxItem | None = None


class Inbox(Data):
    """The input that waits for an agent.

    Attributes:
        next_turn: Tasks. Each one opens a turn of its own.
        next_step: Input for the next step. A turn that is running reads it at
            its next step, and a turn that begins reads all of it.
    """

    next_turn: tuple[InboxItem, ...] = ()
    next_step: tuple[InboxItem, ...] = ()

    def __bool__(self) -> bool:
        return bool(self.next_turn or self.next_step)


_T = TypeVar("_T")


def _edited(items: tuple[_T, ...], at: int, now: _T | None) -> tuple[_T, ...]:
    """Put ``now`` in the place ``at``, or leave the place out where it is ``None``."""
    if at >= len(items):
        return items
    return (*items[:at], *(() if now is None else (now,)), *items[at + 1 :])


def _kept(places: tuple[_T, ...], edit: InboxEditedEvent) -> tuple[_T, ...]:
    """Follow an edit in what is kept of each input that waits: the place goes with the input."""
    same = places[edit.at] if edit.item is not None and edit.at < len(places) else None
    return _edited(places, edit.at, same)


def _fold(state: Inbox, event: SessionEvent[EventData]) -> Inbox:
    data = event.data
    if isinstance(data, InboxEditedEvent):
        if data.queue == "next-turn":
            return Inbox(
                next_turn=_edited(state.next_turn, data.at, data.item), next_step=state.next_step
            )
        return Inbox(
            next_turn=state.next_turn, next_step=_edited(state.next_step, data.at, data.item)
        )
    if not isinstance(data, InboxSplicedEvent):
        return state
    if data.queue == "next-turn":
        return Inbox(
            next_turn=(*state.next_turn[data.removed :], *data.added), next_step=state.next_step
        )
    return Inbox(
        next_turn=state.next_turn, next_step=(*state.next_step[data.removed :], *data.added)
    )


INBOX = Projection("inbox", Inbox(), _fold)
"""The input that waits for the agent of a session."""


class Arrivals(Data):
    """When each input that waits was given: the place in the log of the event that added it.

    The two queues say what waits. This says in which order it came, which
    the queues alone cannot say of an input in one and an input in the other.

    Attributes:
        next_turn: A place for each task that waits, in the order of the queue.
        next_step: A place for each input for the next step, in the order of
            the queue.
    """

    next_turn: tuple[int, ...] = ()
    next_step: tuple[int, ...] = ()


def _came(state: Arrivals, event: SessionEvent[EventData]) -> Arrivals:
    data = event.data
    if isinstance(data, InboxEditedEvent):
        # Other words keep the place in the order of those that they stand for.
        if data.queue == "next-turn":
            return Arrivals(next_turn=_kept(state.next_turn, data), next_step=state.next_step)
        return Arrivals(next_turn=state.next_turn, next_step=_kept(state.next_step, data))
    if not isinstance(data, InboxSplicedEvent):
        return state
    added = (event.seq,) * len(data.added)
    if data.queue == "next-turn":
        return Arrivals(
            next_turn=(*state.next_turn[data.removed :], *added), next_step=state.next_step
        )
    return Arrivals(next_turn=state.next_turn, next_step=(*state.next_step[data.removed :], *added))


_ARRIVALS = Projection("inbox-arrivals", Arrivals(), _came)


def arrivals(session: Session) -> Arrivals:
    """Return when each input that waits in the inbox of a session was given."""
    return _ARRIVALS.of(session)


Given = tuple[int, int]
"""What an input that waits is known by: the place in the log of the event that added it, and
its place among what that event added, the first being 0."""


class _Given(Data):
    next_turn: tuple[Given, ...] = ()
    next_step: tuple[Given, ...] = ()


def _given(state: _Given, event: SessionEvent[EventData]) -> _Given:
    data = event.data
    if isinstance(data, InboxEditedEvent):
        if data.queue == "next-turn":
            return _Given(next_turn=_kept(state.next_turn, data), next_step=state.next_step)
        return _Given(next_turn=state.next_turn, next_step=_kept(state.next_step, data))
    if not isinstance(data, InboxSplicedEvent):
        return state
    added = tuple((event.seq, index) for index in range(len(data.added)))
    if data.queue == "next-turn":
        return _Given(
            next_turn=(*state.next_turn[data.removed :], *added), next_step=state.next_step
        )
    return _Given(next_turn=state.next_turn, next_step=(*state.next_step[data.removed :], *added))


_GIVEN = Projection("inbox-given", _Given(), _given)


def waiting(session: Session, given: Given) -> tuple[Queue, int, InboxItem] | None:
    """Find an input that waits by what it is known by: its queue, its place there, and itself.

    Returns:
        Where it waits, or ``None`` where it does not wait: it was taken, or taken back, or
        there never was such an input.
    """
    places = _GIVEN.of(session)
    inbox = INBOX.of(session)
    queues: tuple[tuple[Queue, tuple[Given, ...], tuple[InboxItem, ...]], ...] = (
        ("next-turn", places.next_turn, inbox.next_turn),
        ("next-step", places.next_step, inbox.next_step),
    )
    for queue, known, items in queues:
        if given in known:
            at = known.index(given)
            return queue, at, items[at]
    return None


def take_back(session: Session, given: Given) -> InboxItem | None:
    """Take an input that waits out of its queue, before anything reads it.

    Returns:
        What was taken back, or ``None`` where nothing waits that is known so.
    """
    found = waiting(session, given)
    if found is None:
        return None
    queue, at, item = found
    session.append(InboxEditedEvent(queue=queue, at=at))
    return item


def reword(session: Session, given: Given, text: str) -> InboxItem | None:
    """Give an input that waits other words. It keeps its place, its source and what it is known by.

    Returns:
        What it said before, or ``None`` where nothing waits that is known so.
    """
    found = waiting(session, given)
    if found is None:
        return None
    queue, at, item = found
    now = InboxItem(message=UserMessage(content=(TextBlock(text=whole(text)),)), source=item.source)
    session.append(InboxEditedEvent(queue=queue, at=at, item=now))
    return item


def enqueue(session: Session, queue: Queue, item: InboxItem) -> None:
    """Put ``item`` at the end of a queue."""
    session.append(InboxSplicedEvent(queue=queue, added=(item,)))


def claim_for_step(session: Session) -> tuple[InboxItem, ...]:
    """Take all input for the next step. Every step of a turn begins with this."""
    inbox = INBOX.of(session)
    if inbox.next_step:
        session.append(InboxSplicedEvent(queue="next-step", removed=len(inbox.next_step)))
    return inbox.next_step


def claim_task(session: Session) -> tuple[InboxItem, ...]:
    """Take the task that has waited longest, if one waits.

    A turn begins with the input for its first step and with one task, read
    in the order in which they came, see :func:`arrivals`.
    The two are taken by two calls, because taking the first writes an event,
    and a listener of that event may have changed what waits. It may also have
    cancelled the agent, which the caller has to look at before it goes on.
    """
    task = INBOX.of(session).next_turn[:1]
    if task:
        session.append(InboxSplicedEvent(queue="next-turn", removed=1))
    return task


def clear_inbox(session: Session) -> None:
    """Drop pending human input while preserving background notices as context.

    Dropping from the first queue writes an event, and a listener of that
    event may take tasks away or give new ones. Of the tasks, only those are
    dropped that waited when this began and still do. What is given after a
    cancellation has begun is not lost to it.
    """
    waiting = INBOX.of(session)
    context = tuple(item for item in waiting.next_step if item.source == "workflow")
    if context != waiting.next_step:
        session.append(
            InboxSplicedEvent(queue="next-step", removed=len(waiting.next_step), added=context)
        )
    tasks = _still_first(INBOX.of(session).next_turn, waiting.next_turn)
    if tasks:
        notices = tuple(item for item in waiting.next_turn[:tasks] if item.source == "workflow")
        session.append(InboxSplicedEvent(queue="next-turn", removed=tasks))
        if notices:
            session.append(InboxSplicedEvent(queue="next-step", removed=0, added=notices))


def _still_first(now: tuple[InboxItem, ...], before: tuple[InboxItem, ...]) -> int:
    """Count the items at the head of a queue that were already in it ``before``.

    Input leaves a queue at its head and enters at its end, so what is left
    of the earlier items stands first. Items are told apart by identity,
    because the same words may be given twice.
    """
    earlier = {id(item) for item in before}
    count = 0
    for item in now:
        if id(item) not in earlier:
            break
        count += 1
    return count

"""One reminder about acceptance during work, without starting a step or a tool.

Only facts about calls are counted. Neither text returned by tools nor filenames
are instructions. A command may only have inspected the workspace, so it is
never treated as evidence of a change or of a successful test.
"""

from dataclasses import dataclass
from weakref import WeakKeyDictionary

from clavilux.agent import CONTEXT_PREFIX, PRE_STEP, Enter, StepDecision, StepInfo
from clavilux.kernel import Context, Next
from clavilux.llm import TextBlock, UserMessage
from clavilux.session import (
    SESSION_EVENT,
    Committed,
    Session,
    TurnEndEvent,
    TurnStartEvent,
    UserMessageEvent,
)
from clavilux.tools import POST_EXECUTE, Accept, Executed, Verdict

REVIEW = CONTEXT_PREFIX + "review"
_COMMANDS = 6
"""Allow a few exploratory commands before a reminder in command-only workflows."""


@dataclass(slots=True)
class _Work:
    writes: int = 0
    commands: int = 0


def listen(ctx: Context) -> None:
    """Offer a check for multi-edit work or sustained command use. Leave quick edits alone."""
    active: WeakKeyDictionary[Session, _Work] = WeakKeyDictionary()

    def boundary(committed: Committed) -> None:
        data = committed.event.data
        if isinstance(data, TurnStartEvent):
            active[committed.session] = _Work()
        elif isinstance(data, TurnEndEvent):
            active.pop(committed.session, None)
        elif (
            isinstance(data, UserMessageEvent)
            and not data.source.startswith(CONTEXT_PREFIX)
            and committed.session in active
        ):
            # A steer may replace the task. Count only work since that instruction.
            active[committed.session] = _Work()

    async def count(done: Executed, proceed: Next[Executed, Verdict]) -> Verdict:
        verdict = await proceed(done)
        call = done.invocation
        work = active.get(call.run.session)
        if work is not None and isinstance(verdict, Accept):
            if call.tool.effect == "write":
                work.writes += 1
            elif call.tool.effect == "run":
                work.commands += 1
        return verdict

    async def remind(info: StepInfo, proceed: Next[StepInfo, StepDecision]) -> StepDecision:
        decision = await proceed(info)
        session = info.agent.session
        work = active.get(session)
        if (
            isinstance(decision, Enter)
            and work is not None
            and (work.writes >= 2 or work.commands >= _COMMANDS)
            # Give priority to a fresh message, including a last-step warning.
            and not isinstance(session.events[-1].data, UserMessageEvent)
        ):
            del active[session]
            fact = (
                f"{work.writes} write calls have run this turn."
                if work.writes >= 2
                else f"{work.commands} commands have run this turn."
            )
            text = (
                f'<context source="review">\n{fact} '
                "If delivering a change, compare each requested result with evidence from "
                "the final version. Where allowed, try the user's entry point with an "
                "independent example and a case that should stay unchanged. Respect any "
                "limits on testing. Report what remains unverified."
                "\n</context>"
            )
            note = UserMessage(content=(TextBlock(text=text),))
            session.append(UserMessageEvent(message=note, source=REVIEW))
        return decision

    ctx.on(SESSION_EVENT, boundary)
    ctx.on(POST_EXECUTE, count, prepend=True)
    ctx.on(PRE_STEP, remind)

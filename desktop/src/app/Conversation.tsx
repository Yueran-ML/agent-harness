import { useReturnFocus } from './useReturnFocus';
import { createContext, memo, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { ArrowDown, ChevronRight, CornerDownRight, PencilLine, RotateCcw, SquareTerminal, ThumbsDown, ThumbsUp } from 'lucide-react';
import type { Listed } from '../key/form';
import { classifyModelFailure, turnOutcome, type ActionKey, type TurnOutcome } from '../outcomes';
import type { AssistantItem, ConversationItem, StreamPreview, UserItem } from '../state';
import { foldsAway, goingOn, groupTurns, lastThought, placed, type Turn } from '../turns';
import type { CommandOutput, Workspace } from '../useWorkspace';
import { en } from '../messages/en';
import { ja } from '../messages/ja';
import { zhCN } from '../messages/zh-CN';
import { sayModelFailure, sayTurn } from '../words';
import { CopyButton, Markdown } from './Markdown';
import { Thumbnail } from './Thumbnail';
import { keptPicturesOf } from './attachments';
import { ToolRow } from './ToolRow';
import { useWords } from './locale';
import { keyAtHand, serviceTitle, skillNamed } from './tell';
import { RunCard } from './workflows/RunCard';
import { runsOfCalls } from './workflows/runs';

/**
 * The services that are set up and the one that the service process talks to, for whatever
 * part names the service of a request or asks whether a key is there for the next one.
 */
const Services = createContext<{ listed: Listed | null; inUse: string | null }>({ listed: null, inUse: null });
const WorkflowCards = createContext<{ workspace: Workspace; calls: Record<string, string>; onOpen(id: string): void } | null>(null);

/**
 * What the user can do with a turn that has ended: say whether it did what was asked, and put
 * the files back as they were before it. Null for each where it cannot be done now.
 */
interface TurnActs {
  verdicts: Record<number, boolean>;
  kept: readonly number[];
  judge: ((turn: number, right: boolean) => void) | null;
  rewind: ((turn: number) => void) | null;
}
const Acts = createContext<TurnActs>({ verdicts: {}, kept: [], judge: null, rewind: null });

/** Put what a person said into the field again, to be changed and sent anew. Null where there is no field to put it in. */
const EditFrom = createContext<((text: string) => void) | null>(null);

/** The thought that the model is thinking now, before it is in the log. */
const LIVE_THOUGHT = 'live';
/**
 * Which thoughts the user opened or closed, by the id of the reply that they belong to, and
 * by `LIVE_THOUGHT` the one that is being written. A thought that nobody chose for is closed.
 */
const Thoughts = createContext<{ open: Record<string, boolean>; choose(id: string, open: boolean): void }>({
  open: {}, choose: () => {},
});

/** What the model thought, put away under one line that the user can open. */
function Thought({ id, text }: { id: string; text: string }) {
  const words = useWords();
  const { open, choose } = useContext(Thoughts);
  const opened = open[id] ?? false;
  return <details
    className="aside"
    open={opened}
    onToggle={event => { if (event.currentTarget.open !== opened) choose(id, event.currentTarget.open); }}
    data-test="thought"
  >
    <summary><ChevronRight size={13} aria-hidden="true" />{words.label.thought}</summary>
    <p className="thought">{text}</p>
  </details>;
}

/** The tools under a turn that has ended. They show where the turn is pointed at, as the copy of an answer does. */
function TurnTools({ number }: { number: number }) {
  const words = useWords();
  const { verdicts, kept, judge, rewind } = useContext(Acts);
  const [asking, setAsking] = useState(false);
  const returnTo = useReturnFocus(asking ? 'rewind' : null);
  const workspace = useContext(WorkflowCards)?.workspace;
  const [files, setFiles] = useState<string[] | null>(null);
  const session = workspace?.sessionId;
  useEffect(() => {
    if (!asking || !workspace || !session) return;
    let current = true;
    setFiles(null);
    void workspace.rewindPreview(session, number).then(list => {
      if (current) setFiles(list);
    }).catch(problem => {
      if (current) { setAsking(false); workspace.fail(problem); }
    });
    return () => { current = false; };
  }, [asking, session, number, workspace?.rewindPreview]);
  const said = verdicts[number];
  const canRewind = rewind !== null && kept.includes(number);
  if (judge === null && !canRewind && said === undefined) return null;
  if (asking && canRewind) {
    return <div className="turn-ask" role="group" data-test="rewind-ask">
      <p className="caption">{words.hint.work.rewindAsk(number)} {words.hint.work.rewindScope}</p>
      {files && <pre className="block consent-target" tabIndex={0}>{files.join('\n')}</pre>}
      <button type="button" className="btn" disabled={!files?.length} onClick={() => { setAsking(false); rewind!(number); }} data-test="rewind-yes">
        {words.label.work.rewindYes}
      </button>
      <button type="button" className="btn btn-quiet" autoFocus onClick={() => setAsking(false)}>{words.label.work.keep}</button>
    </div>;
  }
  return <div className="turn-tools" data-said={said === undefined ? undefined : ''} data-test="turn-tools">
    {([true, false] as const).map(right => <button
      key={String(right)}
      type="button"
      className="icon-btn"
      aria-pressed={said === right}
      aria-label={right ? words.label.work.right : words.label.work.wrong}
      title={right ? words.label.work.right : words.label.work.wrong}
      disabled={judge === null}
      onClick={() => judge?.(number, right)}
      data-test={right ? 'verdict-right' : 'verdict-wrong'}
    >
      {right ? <ThumbsUp size={14} /> : <ThumbsDown size={14} />}
    </button>)}
    {canRewind && <button
      type="button"
      className="icon-btn"
      aria-label={words.label.work.rewind}
      title={words.label.work.rewind}
      onClick={() => { setFiles(null); setAsking(true); }}
      ref={returnTo('rewind')} data-test="rewind"
    >
      <RotateCcw size={14} />
    </button>}
  </div>;
}

/** After this long, a wait says how long it has lasted. */
const SAY_HOW_LONG_AFTER = 5;

function readableOutput(text: string): string {
  return text.replace(/<workflow-output>\s*([\s\S]*?)\s*<\/workflow-output>/g, (raw: string, json: string) => {
    try {
      const data = JSON.parse(json);
      if (typeof data.result === 'string') {
        try { data.result = JSON.parse(data.result); } catch { /* Plain text. */ }
      }
      return JSON.stringify(data, null, 2);
    } catch { return raw; }
  });
}

/** What a person said, as the block that a turn opens with. */
function Said({ item }: { item: UserItem }) {
  const words = useWords();
  // What a plugin or a hook put in is of interest to few, and is kept folded.
  if (item.source !== 'user' && item.source !== 'steer') {
    // A skill that the user handed over is known by its name, not by where the message came from.
    const title = item.source === 'skill' ? words.label.skillGiven(skillNamed(item.text))
      : item.source === 'workflow' ? words.label.workflows['Result of a workflow']
        : item.source.startsWith('hook/') ? `${words.label.trace.kinds.input} · ${item.source.slice(5)}` : words.label.trace.kinds.input;
    return <details className="aside">
      <summary><ChevronRight size={13} aria-hidden="true" />{title}</summary>
      <pre className="block" tabIndex={0}>{item.source === 'workflow' ? readableOutput(item.text) : item.text}</pre>
    </details>;
  }
  return <SaidByUser text={item.text} />;
}

/** The lines that a list of files at the end of a message begins with, in each language that it was sent in. */
const ATTACHED_HEADINGS = [en, zhCN, ja].map(words => words.label.attachments.heading);

/** What the user said, with the pictures that went with it, a copy of it and a way to say it again in other words. */
function SaidByUser({ text }: { text: string }) {
  const words = useWords();
  const editFrom = useContext(EditFrom);
  const pictures = useMemo(() => keptPicturesOf(text, ATTACHED_HEADINGS), [text]);
  return <div className="said-wrap" data-test="said-wrap">
    <div className="said" data-test="said">{text}</div>
    {pictures.length > 0 && <div className="said-pictures" data-test="said-pictures">
      {pictures.map(where => <Thumbnail key={where} source={{ kept: where }} alt={where.split('/').at(-1) ?? where} className="said-picture" />)}
    </div>}
    <div className="said-tools" data-test="said-tools">
      <CopyButton text={text} />
      {editFrom && <button
        type="button"
        className="icon-btn"
        aria-label={words.label.talk.said.editFrom}
        title={words.label.talk.said.editFrom}
        onClick={() => editFrom(text)}
        data-test="said-edit"
      >
        <PencilLine size={14} />
      </button>}
    </div>
  </div>;
}

function Summary({ text }: { text: string }) {
  const words = useWords();
  return <details className="aside summary">
    <summary><ChevronRight size={13} aria-hidden="true" />{words.label.summary}</summary>
    <pre className="block" tabIndex={0}>{text}</pre>
  </details>;
}

/**
 * The line of a request that is tried again. While the wait lasts it counts
 * down, and afterwards it tells what happened.
 */
function Retry({ at, delayMs, attempt, live, came }: {
  at: number;
  delayMs: number;
  attempt: number;
  live: boolean;
  /** Whether the request was made again. A turn that is stopped while it waits makes none. */
  came: boolean;
}) {
  const words = useWords();
  const [now, setNow] = useState(Date.now);
  const left = Math.max(0, Math.ceil((at + delayMs - now) / 1000));
  useEffect(() => {
    if (!live || left === 0) return;
    const timer = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(timer);
  }, [live, left === 0]);
  if (!live) return <p className="note">{came ? words.wait.retried(delayMs / 1000, attempt) : words.wait.gaveUp}</p>;
  return <p className="note" role="status" data-test="retrying">
    <span className="moon" aria-hidden="true" />{words.wait.retry(left, attempt)}
  </p>;
}

/**
 * One thing that happened on the way of a turn.
 *
 * Args:
 *   live: Whether this is the last thing of a turn that is under way.
 *   last: Whether nothing came after this in its turn.
 */
function Step({ item, live = false, last = false, onLink }: {
  item: ConversationItem;
  live?: boolean;
  last?: boolean;
  onLink: (url: string) => void;
}) {
  const words = useWords();
  const services = useContext(Services).listed;
  const workflows = useContext(WorkflowCards);
  switch (item.type) {
    case 'tool': {
      const run = item.name === 'workflow' && workflows
        ? workflows.workspace.runs.runs[workflows.calls[item.callId]] : undefined;
      return <><ToolRow item={item} progress={workflows?.workspace.videoProgress?.[item.callId]} />{run && workflows && <RunCard
        run={run}
        onOpen={workflows.onOpen}
        onStop={id => void workflows.workspace.stopRun(id).catch(workflows.workspace.fail)}
        onContinue={id => {
          if (run.held?.why === 'spend') workflows.onOpen(id);
          else void workflows.workspace.continueRun(id).catch(workflows.workspace.fail);
        }}
      />}</>;
    }
    case 'assistant':
      return <div className="step-text">
        {item.reasoning && <Thought id={item.id} text={item.reasoning} />}
        {item.text && <Markdown text={item.text} onLink={onLink} />}
        {item.steered && <p className="caption" data-test="steered">{words.label.steeredAway}</p>}
      </div>;
    case 'user':
      if (item.source === 'steer') {
        return <div className="steer">
          <span className="caption"><CornerDownRight size={12} aria-hidden="true" />{words.label.saidOnTheWay}</span>
          <div className="said said-small">{item.text}</div>
        </div>;
      }
      return <Said item={item} />;
    case 'compaction':
      return <Summary text={item.text} />;
    case 'notice': {
      const cause = item.cause;
      if (cause.kind === 'attempt') {
        // Of the service that the request went to. Another one may be in use by now.
        const saying = sayModelFailure(words, classifyModelFailure(cause.failure), serviceTitle(cause.provider, services));
        return <p className="note" data-tone="warn">{saying.what}</p>;
      }
      if (cause.kind === 'retry') {
        return <Retry at={item.time} delayMs={cause.delayMs} attempt={cause.attempt} live={live} came={!last} />;
      }
      if (cause.kind === 'compaction-failed') return <div className="note" data-tone="warn">
        <p>{words.notice.compactionFailed.what} {words.hint.compactAction}</p>
        {cause.detail && <details><summary>{words.label.details}</summary><pre className="block">{cause.detail}</pre></details>}
      </div>;
      if (cause.kind === 'compaction-interrupted') return <p className="note" data-tone="warn">{words.notice.compactionInterrupted.what}</p>;
      // The end of a turn has a place of its own, below the turn.
      return null;
    }
  }
}

/** A line that says what is waited for, and after a while for how long. */
function Waiting({ children }: { children: string }) {
  const words = useWords();
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    const began = Date.now();
    const timer = setInterval(() => setSeconds(Math.floor((Date.now() - began) / 1000)), 1000);
    return () => clearInterval(timer);
  }, []);
  return <p className="working" role="status" data-test="working">
    <span className="moon" aria-hidden="true" />
    {children}
    {seconds >= SAY_HOW_LONG_AFTER && <span className="working-time" aria-hidden="true">{words.duration(seconds)}</span>}
  </p>;
}

/**
 * What the model is writing at this moment. It is gone when the reply is in the log.
 *
 * Where the model goes on from a reply that reached the limit on its length, that reply is
 * shown here with what is being written, as the one text that the two are: a block of code
 * that the limit fell into is one block only when they are put together. It is shown also
 * before anything of the next part has come.
 */
function Live({ preview, before, onLink }: {
  /** What is being written, or null while nothing is. */
  preview: StreamPreview | null;
  /** The reply that is gone on from, or null. */
  before: AssistantItem | null;
  onLink: (url: string) => void;
}) {
  const words = useWords();
  const text = (before?.text ?? '') + (preview?.text ?? '');
  const busy = preview === null ? null
    : preview.tools.length > 0 ? words.label.preparing
      : preview.text ? words.label.writing : words.label.thinking;
  return <div className="live" data-test="live">
    {before?.reasoning && <Thought id={before.id} text={before.reasoning} />}
    {/* What the model thinks stands above what it writes for as long as the step lasts. */}
    {preview?.reasoning && <Thought id={LIVE_THOUGHT} text={preview.reasoning} />}
    {text && (text.length > 8192 ? <div className="block" style={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{text}</div> : <Markdown text={text} onLink={onLink} />)}
    {/* While nothing is being written, the turn says below what it waits for. */}
    {busy !== null && <Waiting>{busy}</Waiting>}
  </div>;
}

/** How a turn ended that did not come to its end as turns are meant to. */
function Ending({ turn, outcome, onAction }: {
  turn: Turn;
  outcome: TurnOutcome;
  /** Null where nothing can be done about this end any more. */
  onAction: ((action: ActionKey, turn: Turn) => void) | null;
}) {
  const words = useWords();
  const services = useContext(Services);
  const saying = sayTurn(words, outcome, serviceTitle(turn.provider, services.listed));
  if (saying === null) return null;
  // Somebody stopping a turn is no failure. Everything else here is something that went wrong.
  const calm = outcome.kind === 'stopped' || outcome.kind === 'interrupted' || outcome.kind === 'forked';
  const action = outcome.next === 'none' ? null : outcome.next;
  // A turn that failed for its key leads to the settings. Once a key is there it can be tried
  // again as well, without the task being typed a second time.
  const again = action === 'compact' || (action === 'openModelSettings' && keyAtHand(services.inUse, services.listed));
  return <div className="ending" data-tone={calm ? 'calm' : 'bad'} data-test="ending" role={calm ? undefined : 'alert'}>
    <div className="ending-words">
      <p className="ending-what">{saying.what}</p>
      {saying.why && <p className="ending-why">{saying.why}</p>}
      {/* The reason of the hook, as the hook gave it. */}
      {outcome.kind === 'inputStopped' && outcome.said && <p className="ending-why">{outcome.said}</p>}
      {!calm && outcome.kind !== 'inputStopped' && outcome.detail && <details className="aside">
        <summary><ChevronRight size={13} aria-hidden="true" />{words.label.details}</summary>
        <p className="tool-code mono">{outcome.detail}</p>
      </details>}
    </div>
    {action && onAction && <div className="ending-actions">
      <button type="button" className="btn" onClick={() => onAction(action, turn)} data-test="ending-action">
        {words.actions[action]}
      </button>
      {again && <button type="button" className="btn" onClick={() => onAction('retry', turn)} data-test="ending-again">
        {words.actions.retry}
      </button>}
    </div>}
  </div>;
}

const TurnView = memo(function TurnView({ turn, preview, goesOn, waiting, onLink, onAction }: {
  turn: Turn;
  preview: StreamPreview | null;
  /** The reply that the model is going on from, by its id, or null. It is of one turn at most. */
  goesOn: string | null;
  /** What the turn waits for while nothing of it is being written, or null. */
  waiting: string | null;
  onLink: (url: string) => void;
  onAction: ((action: ActionKey, turn: Turn) => void) | null;
}) {
  const words = useWords();
  const outcome = turnOutcome(turn);
  // What the model thought before it wrote its answer stands at the end of the steps.
  const thought = lastThought(turn);
  // With an answer below them, the steps fold into one line. The user may unfold them,
  // and what the user chose stays.
  const folds = foldsAway(turn);
  const [chosen, setChosen] = useState<boolean | null>(null);
  const open = chosen ?? !folds;
  const seconds = turn.end ? Math.max(0, (turn.end.time - turn.startedAt) / 1000) : 0;
  // The request that failed last is what the turn ended with, and the end says it.
  const lastStep = turn.steps.at(-1);
  const toldAtEnd = outcome?.kind === 'modelFailed' && lastStep?.type === 'notice' && lastStep.cause.kind === 'attempt'
    ? lastStep : null;
  // A reply that the model is going on from is shown with what is being written, below.
  const { steps: standing, before } = goingOn(turn, goesOn);
  const steps = toldAtEnd ? standing.slice(0, -1) : standing;

  return <section className="turn" data-test="turn" data-running={turn.running || undefined}>
    {turn.opening.map(item => <Said key={item.id} item={item} />)}

    {folds && <button type="button" className="steps-toggle" aria-expanded={open} onClick={() => setChosen(!open)} data-test="steps-toggle">
      <ChevronRight size={13} aria-hidden="true" />
      {words.turn.took(seconds, turn.rounds)}
    </button>}
    {open && (steps.length > 0 || thought !== '') && <div className="steps">
      {steps.map((item, index) => <Step
        key={item.id}
        item={item}
        live={turn.running && index === steps.length - 1}
        // What the end of the turn tells of came after it all the same.
        last={item === turn.steps.at(-1)}
        onLink={onLink}
      />)}
      {thought !== '' && turn.answer && <div className="step-text" data-test="last-thought">
        <Thought id={turn.answer.id} text={thought} />
      </div>}
    </div>}

    {(preview || before) && <Live preview={preview} before={before} onLink={onLink} />}
    {waiting !== null && <Waiting>{waiting}</Waiting>}

    {turn.answer && <div className="answer" data-test="answer">
      <Markdown text={turn.answer.text} onLink={onLink} />
      <div className="answer-tools">
        <CopyButton text={turn.answer.text} />
        {turn.end && <TurnTools number={turn.number} />}
      </div>
    </div>}

    {outcome && <Ending turn={turn} outcome={outcome} onAction={onAction} />}
    {/* A turn with an answer has them beside the copy of the answer. */}
    {turn.end && !turn.answer && <TurnTools number={turn.number} />}
  </section>;
});

const readingPositions = new Map<string, { top: number; follow: boolean; thoughts: Record<string, boolean> }>();

/**
 * The conversation of a task, turn by turn.
 *
 * It follows what is written for as long as the user stays at its end. Whoever
 * scrolls up to read is left there, and is offered a way back.
 */
function CommandAnswer({ output, workspace }: { output: CommandOutput; workspace: Workspace }) {
  const words = useWords();
  const result = output.result;
  const undo = async () => {
    const session = workspace.sessionId;
    if (!session) return;
    const paths = await workspace.rewindPreview(session, 'back');
    if (paths.length > 0 && window.confirm([words.hint.work.rewindBackAsk, ...paths].join('\n'))) {
      await workspace.send('/rewind back');
    }
  };
  if (!result) return <pre className="block" tabIndex={0}>{output.text}</pre>;
  switch (result.kind) {
    case 'export':
      return <><p>{words.hint.exportDone}</p><pre className="block">{result.path}</pre>
        {window.clavilux?.revealExport && <button type="button" className="btn"
          onClick={() => void window.clavilux!.revealExport!(result.path).catch(workspace.fail)}>{words.hint.showExport}</button>}</>;
    case 'undo': return <p>{words.hint.undoFilesDone}</p>;
    case 'restore':
      return <><p>{result.changed ? words.hint.filesRestored : words.hint.filesSame} · {result.turn}</p>
        {result.changed && <button type="button" className="btn"
          disabled={workspace.sending || workspace.status?.status === 'running' || !workspace.connected ||
            workspace.outputs.some(item => item.id > output.id && ['restore', 'undo'].includes(item.result?.kind ?? ''))}
          onClick={() => void undo().catch(workspace.fail)}>{words.hint.undoFiles}</button>}</>;
    case 'compact':
      return <><p>{result.changed ? words.hint.compacted : words.hint.notCompacted} · {result.before} → {result.after} tokens</p>
        {result.dropped > 0 && <p data-tone="warn">{words.hint.omittedMessages} {result.dropped}</p>}
        {result.error && <details><summary>{words.notice.compactionFailed.what}</summary><pre>{result.error}</pre></details>}</>;
  }
}

export function Conversation({ workspace, onLink, onAction, onOpenRun, onEditFrom }: {
  workspace: Workspace;
  onLink: (url: string) => void;
  onAction: (action: ActionKey, turn: Turn) => void;
  onOpenRun?: (id: string) => void;
  /** Put what the user said into the field again. Without it, what the user said has only its copy. */
  onEditFrom?: (text: string) => void;
}) {
  const words = useWords();
  const { projection, preview, outputs, status } = workspace;
  const runCalls = useMemo(() => runsOfCalls(workspace.events), [workspace.events]);
  const failedCheckpoint = useMemo(() => {
    for (let i = workspace.events.length - 1; i >= 0; --i) {
      const event = workspace.events[i];
      if (event.type === 'checkpoint') break;
      if (event.type === 'checkpoint/failed') return String(event.data.reason ?? '');
    }
    return null;
  }, [workspace.events]);
  const workflowCards = useMemo(() => ({
    workspace, calls: runCalls, onOpen: onOpenRun ?? ((id: string) => void workspace.getRun(id).catch(workspace.fail)),
  }), [runCalls, onOpenRun, workspace.videoProgress, workspace.runs, workspace.sessionId, workspace.getRun, workspace.fail,
    workspace.continueRun, workspace.stopRun, workspace.rewindPreview]);
  const entries = useMemo(() => groupTurns(projection), [projection]);
  // What commands answered stands where it was asked, between the turns.
  const drawn = useMemo(() => placed(entries, outputs), [entries, outputs]);
  const scroller = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const follows = useRef(true);
  const lastTop = useRef(0);
  const [away, setAway] = useState(false);

  const lastInput = useMemo(() => {
    for (let i = projection.items.length - 1; i >= 0; --i) {
      const item = projection.items[i];
      if (item.type === 'user' && item.source === 'user') return item.id;
    }
    return null;
  }, [projection.items]);
  const writing = preview.text !== '' || preview.reasoning !== '' || preview.tools.length > 0;
  const running = status?.status === 'running';
  const inUse = status?.model.provider ?? null;
  const services = useMemo(() => ({ listed: workspace.services, inUse }), [workspace.services, inUse]);
  // What the user says of a turn, and going back, are commands: they wait until the agent is at rest.
  const atRest = workspace.connected && !running && !workspace.sending;
  const acts = useMemo<TurnActs>(() => ({
    verdicts: projection.verdicts,
    kept: projection.kept,
    judge: atRest ? (turn, right) => void workspace.send(`/verdict ${right ? 'right' : 'wrong'} #${turn}`, true) : null,
    // A conversation in no project has no files to put back.
    rewind: atRest && !workspace.chat ? turn => void workspace.send(`/rewind ${turn} files`) : null,
  }), [projection.verdicts, projection.kept, atRest, workspace.chat, workspace.send]);
  const last = [...entries].reverse().find(entry => entry.kind === 'turn');
  const liveTurn = last?.kind === 'turn' && last.running ? last : null;
  const lastItem = projection.items.at(-1);

  // Whether the user opened what the model thinks stays so once the step is in the log: the
  // choice for the thought that was being written goes to the reply that came of it.
  const [thoughts, setThoughts] = useState<Record<string, boolean>>({});
  const thoughtsOf = useMemo(() => ({
    open: thoughts,
    choose: (id: string, open: boolean) => setThoughts(was => ({ ...was, [id]: open })),
  }), [thoughts]);
  const lastReply = useMemo(() => {
    for (let at = projection.items.length - 1; at >= 0; at -= 1) {
      if (projection.items[at].type === 'assistant') return projection.items[at].id;
    }
    return null;
  }, [projection.items]);
  const landed = useRef(lastReply);
  useEffect(() => {
    if (landed.current === lastReply) return;
    landed.current = lastReply;
    setThoughts(was => {
      if (!(LIVE_THOUGHT in was)) return was;
      const { [LIVE_THOUGHT]: chosen, ...rest } = was;
      return lastReply === null ? rest : { ...rest, [lastReply]: chosen };
    });
  }, [lastReply]);
  // A call that runs, or waits for a yes, says so in its own row, and so does a request
  // that is about to be tried again.
  const callOpen = lastItem?.type === 'tool' && lastItem.result === null && !lastItem.interrupted;
  const retrying = lastItem?.type === 'notice' && lastItem.cause.kind === 'retry';
  const quiet = running && !writing && !callOpen && !retrying && !workspace.approval;
  const waiting = !quiet ? null : projection.compacting ? words.hint.compacting : words.label.thinking;

  // Whatever makes the conversation longer or its window smaller: stay at the end
  // for as long as the user has not left it.
  useEffect(() => {
    const node = scroller.current;
    const inner = content.current;
    if (!node || !inner) return;
    const stay = () => { if (follows.current && node.clientHeight) node.scrollTop = node.scrollHeight; };
    const observer = new ResizeObserver(stay);
    observer.observe(node);
    observer.observe(inner);
    return () => observer.disconnect();
  }, []);
  const thoughtState = useRef(thoughts);
  thoughtState.current = thoughts;
  const inputSeen = useRef(lastInput);
  useLayoutEffect(() => {
    const key = JSON.stringify([workspace.folder, workspace.sessionId]);
    const previous = readingPositions.get(key);
    const node = scroller.current;
    setThoughts(previous?.thoughts ?? {});
    follows.current = !previous || previous.follow;
    setAway(!follows.current);
    if (node) {
      node.scrollTop = previous && !previous.follow ? previous.top : node.scrollHeight;
      lastTop.current = node.scrollTop;
    }
    inputSeen.current = lastInput;
    return () => {
      readingPositions.delete(key);
      if (readingPositions.size >= 32) readingPositions.delete(readingPositions.keys().next().value!);
      readingPositions.set(key, { top: lastTop.current, follow: follows.current, thoughts: thoughtState.current });
    };
  }, [workspace.folder, workspace.sessionId]);
  useEffect(() => {
    if (lastInput !== null && inputSeen.current !== lastInput && scroller.current) {
      follows.current = true;
      setAway(false);
      scroller.current.scrollTop = scroller.current.scrollHeight;
    }
    inputSeen.current = lastInput;
  }, [lastInput]);

  const toLatest = () => {
    const node = scroller.current;
    if (!node) return;
    const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
    node.scrollTo({ top: node.scrollHeight, behavior: still ? 'instant' : 'smooth' });
    follows.current = true;
    setAway(false);
  };

  return <div className="talk-wrap">
    <div
      className="talk-scroll"
      ref={scroller}
      data-test="talk-scroll"
      onClickCapture={event => {
        if (event.target instanceof Element && event.target.closest('summary,[data-test="steps-toggle"]')) follows.current = false;
      }}
      onScroll={() => {
        const node = scroller.current;
        if (!node) return;
        if (node.scrollHeight - node.scrollTop - node.clientHeight < 80) follows.current = true;
        else if (node.scrollTop < lastTop.current) follows.current = false;
        lastTop.current = node.scrollTop;
        setAway(!follows.current);
      }}
    >
      <div className="talk" ref={content} data-test="talk">
        <span className="sr-only" aria-live="polite" aria-atomic="true">{!running && last?.kind === 'turn' ? last.answer?.text : ''}</span>
        {failedCheckpoint !== null && <p className="caption" role="alert" data-tone="warn">
          {words.hint.work.noCheckpoint} {failedCheckpoint}
        </p>}
        <Services.Provider value={services}>
        <WorkflowCards.Provider value={workflowCards}>
        <Acts.Provider value={acts}>
        <Thoughts.Provider value={thoughtsOf}>
        <EditFrom.Provider value={onEditFrom ?? null}>
        {drawn.map(entry => entry.kind === 'beside'
          ? <div className="command-said" key={`said-${entry.said.id}`} data-test="command-said">
              <div className="caption"><SquareTerminal size={12} aria-hidden="true" /><code>{entry.said.line}</code></div>
              <CommandAnswer output={entry.said} workspace={workspace} />
            </div>
          : entry.kind === 'turn'
          ? <TurnView
              key={`turn-${entry.number}`}
              turn={entry}
              preview={entry === liveTurn && writing ? preview : null}
              goesOn={projection.goesOn}
              waiting={entry === liveTurn ? waiting : null}
              onLink={onLink}
              // Only about the end of the last turn can something be done, and only at rest.
              // Nothing can be tried again while the service is gone.
              onAction={entry === last && !running && workspace.connected ? onAction : null}
            />
          : entry.item.type === 'compaction'
            ? <Summary key={entry.item.id} text={entry.item.text} />
            : <Step key={entry.item.id} item={entry.item} onLink={onLink} />)}
        </EditFrom.Provider>
        </Thoughts.Provider>
        </Acts.Provider>
        </WorkflowCards.Provider>
        </Services.Provider>

        {/* Between a task and the turn that takes it, the agent is at work and no turn shows it. */}
        {waiting !== null && !liveTurn && <Waiting>{waiting}</Waiting>}
      </div>
    </div>
    {away && <button type="button" className="btn latest" onClick={toLatest} data-test="latest">
      <ArrowDown size={14} aria-hidden="true" />{words.label.latest}
    </button>}
  </div>;
}

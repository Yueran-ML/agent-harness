import { ModelSetup } from '../../ai/ModelSetup';
/**
 * What the AI Audio Assistant, the Dialogue Matcher and the AI Music Editor share (spec of the video AI round, §7.1, §15.5–§15.7,
 * §17.2): a video job asked and followed to its end, what is installed of the models that a kind of job runs, a transaction sent at
 * the revision that it was worked out at, the latest step taken back, what the engine said of a refusal, and how a job stands, in the
 * words of the video jobs (`messages/videoAi.ts`).
 */
import { useCallback, useEffect, useRef, useState, type CSSProperties } from 'react';
import { useWords } from '../../../app/locale';
import { VIDEO_AI_REASONS, type VideoAiReason } from '../../../messages/videoAi';
import { problemOf, type AiBridge, type AiContext } from '../../ai/context';
import { jobKindLabel, jobStageLabel, outcomeLabel, reasonHint, reasonOf, timeLeft, type VideoAiHints } from '../../ai/reasons';
import { subjectMatches, type VideoJob, type VideoJobQuery } from '../../ai/useVideoJobs';
import { callEngine, type Applied } from '../../engine';
import type { AiModels } from '../../photoEngine';
import type { Change } from '../../timeline/commands';
import type { VideoJobAsk, VideoJobKind } from '../../videoAiEngine';

/** No video jobs: outside the AI context of the studio. */
const NO_JOBS: readonly VideoJob[] = [];

// --- A video job asked and followed.

/** A video job that a dialog or a section asked, or one of its kind and subject that it follows. */
export interface SoundJob {
  /** The id of the job followed; null before one is asked or found, and where the engine refused the one asked. */
  id: string | null;
  /**
   * How it stands as the jobs of the project told it last; null while it is asked and before they tell of it. Once it has ended it
   * stays as it ended, after the jobs of the project have let it go.
   */
  job: VideoJob | null;
  /** Asked and not answered yet, or waiting or running. */
  running: boolean;
  /**
   * Ask for a job (`video.job`, through the jobs of the project, which shows it in the job bar too), at a revision where one is given:
   * its id, or null where it was refused, which the studio says. The job followed before is let go.
   */
  ask(job: VideoJobAsk, revision?: number): Promise<string | null>;
  /** Stop the job followed: it ends as cancelled. */
  cancel(): void;
}

/** How a dialog or a section follows its jobs. */
export interface SoundJobOptions {
  /**
   * Follow a job of the kind and the subject that waits or runs while none was asked here: one that the agent asked, or that the
   * dialog asked before it was closed.
   */
  adopt?: boolean;
  /** Told once of each job followed, as it ends. */
  onEnded?: (job: VideoJob) => void;
}

/**
 * The video job of a kind that a part of a page asks and follows to its end (spec §7.1): by its id, from the jobs of the project
 * (`ctx.jobs`), which tell its progress and its end to every connection; what they told last is kept once they let an ended job go.
 * Another session of the engine lets it go. Without an AI context nothing is asked.
 */
export function useSoundJob(ctx: AiContext | null, kind: VideoJobKind, subject: VideoJobQuery, options: SoundJobOptions = {}): SoundJob {
  const [id, setId] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  const kept = useRef<VideoJob | null>(null);
  const ended = useRef<string | null>(null);
  const now = useRef({ ctx, options });
  now.current = { ctx, options };
  const jobs = ctx?.jobs.jobs ?? NO_JOBS;
  const listed = id === null ? null : jobs.find(each => each.job === id) ?? null;
  const job = listed ?? (kept.current !== null && kept.current.job === id ? kept.current : null);
  // A job of the kind and the subject that waits or runs, whoever asked it, where none was asked here.
  const adopted = options.adopt === true && id === null && !asking
    ? jobs.find(each => each.kind === kind && each.outcome === null && subjectMatches(each.subject, subject))?.job ?? null
    : null;

  // The jobs of another session are not this part's: what it followed is let go (not at its first drawing, which is of this session).
  const session = ctx?.session ?? 0;
  const seenSession = useRef(session);
  useEffect(() => {
    if (seenSession.current === session) return;
    seenSession.current = session;
    kept.current = null;
    ended.current = null;
    setId(null);
    setAsking(false);
  }, [session]);

  useEffect(() => {
    if (listed !== null) kept.current = listed;
  }, [listed]);

  useEffect(() => {
    if (adopted !== null) setId(adopted);
  }, [adopted]);

  useEffect(() => {
    if (job === null || job.outcome === null || ended.current === job.job) return;
    ended.current = job.job;
    now.current.options.onEnded?.(job);
  }, [job]);

  const ask = useCallback(async (wanted: VideoJobAsk, revision?: number): Promise<string | null> => {
    const at = now.current.ctx;
    if (at === null) return null;
    kept.current = null;
    ended.current = null;
    setId(null);
    setAsking(true);
    const named = await at.jobs.ask(wanted, revision);
    // An answer of the engine of a session that is no longer open names no job of this one.
    if (now.current.ctx?.session !== at.session) return null;
    setAsking(false);
    setId(named);
    return named;
  }, []);

  const cancel = useCallback(() => {
    const at = now.current.ctx;
    if (at !== null && id !== null) at.jobs.cancel(id);
  }, [id]);

  const running = asking || (id !== null && (job === null || job.outcome === null));
  return { id, job, running, ask, cancel };
}

// --- The models that a kind of job runs (spec §8.2, §17.2).

/** The states of a model in which it runs: installed, or imported by hand. */
const PRESENT: ReadonlySet<string> = new Set(['installed', 'imported']);

/** A model that a feature runs and that is not installed: its id, and its title as the registry gives it. */
export interface MissingModel { id: string; title: string }

/**
 * The models of the registry that a kind of job runs (their purpose `video:<kind>`, spec §8.2) and that are not installed or
 * imported, in the order of the listing: none before `ai.models` answers, and none of a listing that tells no purposes.
 */
export function missingFor(listed: AiModels | null, kind: VideoJobKind): MissingModel[] {
  const models = listed !== null && Array.isArray(listed.models) ? listed.models : [];
  const purpose = `video:${kind}`;
  return models
    .filter(model => Array.isArray(model.purpose) && model.purpose.includes(purpose) && !PRESENT.has(model.state))
    .map(model => ({ id: model.id, title: typeof model.title === 'string' && model.title !== '' ? model.title : model.id }));
}

/**
 * What `ai.models` answers, read while `wanted` holds (spec §17.2: once for a window, which says above its controls what is
 * missing), and again each time the engine says that what is installed changed (`ai.changed`); null before it answers, or where
 * it is refused.
 */
export function useModelsListed(bridge: AiBridge, session: number, wanted: boolean): AiModels | null {
  const [listed, setListed] = useState<AiModels | null>(null);
  const [changes, setChanges] = useState(0);
  useEffect(() => bridge.onEvent((event) => {
    if (event.kind === 'notification' && event.session === session && event.method === 'ai.changed') setChanges(count => count + 1);
  }), [bridge, session]);
  useEffect(() => {
    if (!wanted) return undefined;
    let live = true;
    callEngine(bridge, 'ai.models', {}, { expectedSession: session })
      .then((answer) => { if (live) setListed(answer); }, () => { if (live) setListed(null); });
    return () => { live = false; };
  }, [bridge, session, changes, wanted]);
  return listed;
}

// --- What is sent, and what is refused.

/** What a transaction that was sent came to: what the engine did, or why it refused it. */
export type Sent = { ok: true; applied: Applied } | { ok: false; failure: unknown };

/**
 * Send edits as one transaction bound to the revision that they were worked out at (`transaction.apply {revision}`): a project at
 * another refuses them whole (`stale_revision`), and nothing is applied, so that ids worked out on one snapshot never land on another.
 */
export async function sendAt(bridge: AiBridge, session: number, revision: number, ops: readonly Change[]): Promise<Sent> {
  try {
    const applied = await callEngine(bridge, 'transaction.apply', { revision, ops: [...ops] }, { expectedSession: session });
    return { ok: true, applied };
  } catch (failure) {
    return { ok: false, failure };
  }
}

/** Whether the engine refused something because the project is no longer at the revision that it was asked at. */
export function isStale(failure: unknown): boolean {
  const reason = reasonOf(failure);
  return reason === 'stale_revision' || reason === 'stale';
}

/**
 * What a refusal of the engine says, in the words of a catalogue: the sentence of its reason where the words of the video jobs have
 * one (a revision that is not the project's said as `stale`), else the engine's own message.
 */
export function refusalText(failure: unknown, hints: VideoAiHints): string {
  const told = reasonOf(failure);
  const reason = told === 'stale_revision' ? 'stale' : told;
  return reason !== null && Object.hasOwn(VIDEO_AI_REASONS, reason) ? hints[VIDEO_AI_REASONS[reason as VideoAiReason]] : problemOf(failure);
}

/**
 * Use the original commit revision even after background analysis. The engine checks the latest undoable
 * step under its lock and rejects intervening edits. Return 'stale' for the caller's feature-specific warning.
 */
export async function undoLast(bridge: AiBridge, session: number, revision: number, hints: VideoAiHints, onProblem: (problem: string) => void): Promise<number | 'stale' | null> {
  try {
    const stepped = await callEngine(bridge, 'history.undo', { revision }, { expectedSession: session });
    return stepped.done === null ? null : stepped.revision;
  } catch (failure) {
    if (isStale(failure)) return 'stale';
    onProblem(refusalText(failure, hints));
    return null;
  }
}

// --- How a job stands, and the models missing.

/** The line of a job: its parts side by side, wrapped where the place is narrow. */
const LINE: CSSProperties = { display: 'flex', alignItems: 'center', flexWrap: 'wrap', gap: 'var(--s1)' };
/** Its bar takes what is left of the line. */
const BAR: CSSProperties = { flex: '1 1 60px', minWidth: 60, accentColor: 'var(--accent)' };

/**
 * How a job stands, in the words of the job bar (`ai/reasons.ts`): while it is asked, waits or runs, its kind, its stage (`queued`
 * before it is told of), how far it has come and the time it has left, with Cancel where it may be stopped here; once it has failed
 * or was canceled, how it ended and why, with Download where a model is missing. Nothing for a job that ended well, whose result the
 * part shows itself, nor where there is no job.
 */
export function JobState({ job, running, test, onCancel, onDownload }: {
  job: VideoJob | null;
  running: boolean;
  /** The name that the tests find it by (`data-test`), and its parts by `<test>-stage`, `<test>-share` and so on. */
  test: string;
  onCancel?: () => void;
  onDownload: (id?: string) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.videoAi;
  const hints = words.hint.studio.videoAi;
  if (job === null && !running) return null;
  const kind = jobKindLabel(job?.kind ?? null);
  const name = kind === null ? null : labels[kind];
  if (job === null || job.outcome === null) {
    const share = job?.share ?? 0;
    const stage = labels[jobStageLabel(job?.stage ?? 'queued')];
    const left = timeLeft(job?.eta, labels);
    return <div className="sound-ai-job" role="status" aria-live="polite" data-test={test} data-state={job?.state ?? 'queued'} style={LINE}>
      {name !== null && <strong className="caption" data-test={`${test}-kind`}>{name}</strong>}
      <span className="caption" data-test={`${test}-stage`}>{stage}</span>
      <progress max={1} value={share} aria-label={name ?? stage} style={BAR} data-test={`${test}-progress`} />
      <span className="caption" data-test={`${test}-share`}>{`${Math.round(share * 100)}%`}</span>
      {left !== null && <span className="caption" data-test={`${test}-left`}>{left}</span>}
      {onCancel !== undefined && <button type="button" className="btn btn-quiet" disabled={job === null || job.cancelling} onClick={onCancel}
        data-test={`${test}-cancel`}>{labels.Cancel}</button>}
    </div>;
  }
  if (job.outcome === 'done') return null;
  const failed = job.outcome === 'failed';
  const why = hints[reasonHint(failed ? job.reason : 'cancelled')];
  return <div className="inspector-problem" role={failed ? 'alert' : 'status'} data-outcome={job.outcome} data-test={`${test}-ended`}>
    <p title={job.message} data-test={`${test}-why`}>{`${name === null ? '' : `${name} · `}${labels[outcomeLabel(job.outcome)]} · ${why}`}</p>
    {failed && job?.reason?.startsWith('model_') && job.message && <p className="caption" lang="en">{job.message}</p>}
    {failed && job.reason === 'model' && <ModelSetup ids={typeof job.result?.model === 'string' ? [job.result.model] : []} open={onDownload} test={`${test}-download`} />}
  </div>;
}

/**
 * The models that a feature runs and that are not installed, said above its controls with Download, which opens the AI models panel
 * (spec §17.2): a sentence (that a model is missing, unless the part says more), their titles, and the button. Nothing where none is
 * missing, or where the engine has not said yet what is installed.
 */
export function MissingModels({ missing, sentence, test, onDownload }: {
  missing: readonly MissingModel[];
  sentence?: string;
  test: string;
  onDownload: (id?: string) => void;
}) {
  const words = useWords();
  if (missing.length === 0) return null;
  return <div className="inspector-problem" role="note" data-test={test}>
    <p>{sentence ?? words.hint.studio.soundAi['A model that this needs is not installed.']}</p>
    <p className="caption" data-test={`${test}-missing`}>{missing.map(model => model.title).join(' · ')}</p>
    <ModelSetup ids={missing.map(model => model.id)} open={onDownload} test={`${test}-download`} />
  </div>;
}

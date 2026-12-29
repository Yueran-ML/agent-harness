import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { EngineBridge } from '../../bridge';
import { callEngine } from '../engine';
import type {
  ItemRuns, VideoJobAsk, VideoJobAsker, VideoJobFinished, VideoJobLane, VideoJobListed, VideoJobOutcome, VideoJobProgress, VideoJobResult,
  VideoJobSubject, VideoJobTarget,
} from '../videoAiEngine';

/** How long a job that has ended goes on being shown (and given to a panel that asks for its subject's): six seconds (spec §17.1). */
export const ENDED_SHOWN_MS = 6000;

/** A video job as the page shows it: what it is of, how far it has come, and how it ended. */
export interface VideoJob {
  job: string;
  /** Its kind and its subject, once the engine has told them (or the page asked for it); null before. */
  kind: string | null;
  subject: VideoJobSubject | null;
  /** Its lane, where `video.jobs` told it. */
  lane: VideoJobLane | null;
  /** Whether it waits, runs, or has ended. */
  state: 'queued' | 'running' | 'ended';
  /** The stage it is in (`queued` first) and how far it has come, 0..1. */
  stage: string;
  share: number;
  /** The runs of the items made, where its kind makes a series. */
  done?: ItemRuns;
  /** The kind's estimate of the seconds left. */
  eta?: number;
  /** Whether it is the engine's own (asked by no client, spec §7.6). */
  own: boolean;
  asker?: VideoJobAsker;
  /** How it ended; null while it waits or runs. */
  outcome: VideoJobOutcome | null;
  reason?: string;
  message?: string;
  result?: VideoJobResult;
  revision?: number;
  /** Whether it was asked to stop, and has not ended yet. */
  cancelling: boolean;
}

/** What a panel asks the jobs of: of media (a job of it, or of several media among them), of a timeline, a clip of it, or a node of the clip. */
export interface VideoJobQuery { media?: string; timeline?: string; clip?: string; node?: string; track?: string; transition?: string }

/**
 * The video jobs of the project, as the studio follows them (`useVideoJobs`): those that wait or run, whoever asked them, and those
 * that ended in the last six seconds; asking one (`ask`: its id, or null where it was refused and said so), stopping one, putting one
 * that ended away, those of a subject (`of`), and hearing each as it ends (`onFinished`, which gives what stops hearing).
 */
export interface VideoJobsHandle {
  jobs: readonly VideoJob[];
  ask(job: VideoJobAsk, revision?: number): Promise<string | null>;
  cancel(id: string): void;
  dismiss(id: string): void;
  of(subject: VideoJobQuery): readonly VideoJob[];
  onFinished(listener: (finished: VideoJobFinished) => void): () => void;
}

/** A job heard of before anything is known of it. */
function heardOf(job: string): VideoJob {
  return { job, kind: null, subject: null, lane: null, state: 'queued', stage: 'queued', share: 0, own: false, outcome: null, cancelling: false };
}

/** A share told by the engine, within 0 and 1 (0 where it is no number). */
function shareOf(share: unknown): number {
  return typeof share === 'number' && Number.isFinite(share) ? Math.min(1, Math.max(0, share)) : 0;
}

/** Whether something told is an object of a job: of its id. */
function isJobTold(told: unknown): told is { job: string } {
  return told !== null && typeof told === 'object' && typeof (told as { job?: unknown }).job === 'string';
}

/** A job that `video.jobs` listed, as the page shows it. */
function fromListed(listed: VideoJobListed): VideoJob {
  return {
    ...heardOf(listed.job), kind: listed.kind, subject: listed.subject, lane: listed.lane, state: listed.state === 'running' ? 'running' : 'queued',
    stage: typeof listed.stage === 'string' ? listed.stage : 'queued', share: shareOf(listed.share), own: listed.own === true,
    ...(listed.asker === undefined ? {} : { asker: listed.asker }),
  };
}

/** A job as a notification of its progress tells it. The estimate is kept within a stage where a progress tells none. */
function progressed(old: VideoJob, told: VideoJobProgress): VideoJob {
  const stage = typeof told.stage === 'string' ? told.stage : old.stage;
  const eta = typeof told.eta === 'number' && Number.isFinite(told.eta) ? told.eta : stage === old.stage ? old.eta : undefined;
  const done = Array.isArray(told.done) ? told.done : old.done;
  return {
    ...old, kind: told.kind ?? old.kind, subject: told.subject ?? old.subject, stage, share: shareOf(told.share),
    state: stage === 'queued' ? 'queued' : 'running', own: told.own === true,
    done, eta,
  };
}

/** A job as the notification of its end tells it. */
function finishedJob(old: VideoJob, told: VideoJobFinished): VideoJob {
  return {
    ...old, kind: told.kind ?? old.kind, subject: told.subject ?? old.subject, state: 'ended', outcome: told.outcome,
    share: told.outcome === 'done' ? 1 : old.share, reason: told.reason, message: told.message, result: told.result, revision: told.revision,
    own: told.own === true, cancelling: false,
  };
}

/** The media that a subject is of: one, several, or none for a subject of a timeline. */
export function subjectMedia(subject: VideoJobSubject | null): readonly string[] {
  if (subject === null || !('media' in subject)) return [];
  return typeof subject.media === 'string' ? [subject.media] : subject.media;
}

/** The timeline, the clip and the node that a subject is of, where it names them. */
const timelineOf = (subject: VideoJobSubject) => ('timeline' in subject ? subject.timeline : undefined);
const clipOf = (subject: VideoJobSubject) => ('clip' in subject ? subject.clip : undefined);
const nodeOf = (subject: VideoJobSubject) => ('node' in subject ? subject.node : undefined);

/** Whether a job's subject is of what a panel asks for: of every field asked (the media among those of the subject). */
export function subjectMatches(subject: VideoJobSubject | null, query: VideoJobQuery): boolean {
  if (subject === null) return false;
  if (query.media !== undefined && !subjectMedia(subject).includes(query.media)) return false;
  if (query.timeline !== undefined && timelineOf(subject) !== query.timeline) return false;
  if (query.clip !== undefined && clipOf(subject) !== query.clip) return false;
  if (query.track !== undefined && (!('track' in subject) || subject.track !== query.track)) return false;
  if (query.transition !== undefined && (!('transition' in subject) || subject.transition !== query.transition)) return false;
  return query.node === undefined || nodeOf(subject) === query.node;
}

/** What a job of a node is of: the clip and the node of its grade or composition, or its timeline (none of a group's or a photo's). */
function targetSubject(target: VideoJobTarget): VideoJobSubject | null {
  if ('fusion' in target) return { timeline: target.fusion.timeline, clip: target.fusion.clip, node: target.fusion.node };
  const grade = target.grade;
  if (grade.level === 'clip') return { timeline: grade.timeline, clip: grade.clip, node: target.node };
  return grade.level === 'timeline' ? { timeline: grade.timeline } : null;
}

/**
 * What a job is of, as it is asked, before the engine tells it: its media, the node that it works on, or its timeline (and clip);
 * none where it names none of them (Speaker Detection of every media).
 */
export function subjectOfAsk(job: VideoJobAsk): VideoJobSubject | null {
  if ('media' in job && job.media !== undefined) return typeof job.media === 'string' ? { media: job.media } : { media: [...job.media] };
  if ('target' in job) return targetSubject(job.target);
  if ('timeline' in job) {
    if ('clip' in job) return { timeline: job.timeline, clip: job.clip };
    if ('track' in job && job.track !== undefined) return { timeline: job.timeline, track: job.track };
    if ('transition' in job) return { timeline: job.timeline, transition: job.transition };
    return { timeline: job.timeline };
  }
  return null;
}

/**
 * The video jobs of the project (spec §7.1 and §17.1), for the studio to follow: first those that wait or run as `video.jobs` lists
 * them, then each as `video.job.progress` and `video.job.finished` tell it, which the engine tells every connection, so that the jobs
 * that the agent asked and the engine's own are shown too. News of the engine of another session is not this one's; another session
 * begins with nothing and asks again. A job that ended is shown for `ENDED_SHOWN_MS`, then let go. A refused ask or cancel is said
 * by `onFailure`.
 */
export function useVideoJobs({ bridge, session, onFailure }: {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  /** The session of the engine open; 0 where none is. */
  session: number;
  onFailure: (failure: unknown) => void;
}): VideoJobsHandle {
  const [jobs, setJobs] = useState<VideoJob[]>([]);
  const now = useRef({ bridge, session, onFailure });
  now.current = { bridge, session, onFailure };
  const listeners = useRef(new Set<(finished: VideoJobFinished) => void>());
  // The jobs that ended, each with the timer that lets it go.
  const timers = useRef(new Map<string, ReturnType<typeof setTimeout>>());

  const stopTimers = useCallback(() => {
    for (const timer of timers.current.values()) clearTimeout(timer);
    timers.current.clear();
  }, []);
  useEffect(() => stopTimers, [stopTimers]);

  /** Change the job `job`, heard of now where it was not. */
  const heard = useCallback((job: string, change: (old: VideoJob) => VideoJob) => {
    setJobs((old) => {
      const at = old.findIndex(each => each.job === job);
      const next = change(at < 0 ? heardOf(job) : old[at]);
      return at < 0 ? [...old, next] : old.map((each, place) => (place === at ? next : each));
    });
  }, []);

  /** Let go of a job that has ended, now. */
  const letGo = useCallback((job: string) => {
    const timer = timers.current.get(job);
    if (timer !== undefined) clearTimeout(timer);
    timers.current.delete(job);
    setJobs(old => (old.some(each => each.job === job && each.outcome !== null) ? old.filter(each => each.job !== job) : old));
  }, []);

  // The jobs of the engine of this session, as it lists them at first: those heard of already are as they were told, which is newer.
  useEffect(() => {
    setJobs(old => (old.length === 0 ? old : []));
    stopTimers();
    if (session <= 0) return undefined;
    let gone = false;
    callEngine(bridge, 'video.jobs', {}, { expectedSession: session }).then((answer) => {
      if (gone) return;
      const listed = Array.isArray(answer?.jobs) ? answer.jobs.filter(each => isJobTold(each)) : [];
      setJobs((old) => {
        const known = new Set(old.map(each => each.job));
        const added = listed.filter(each => !known.has(each.job)).map(fromListed);
        return added.length === 0 ? old : [...old, ...added];
      });
    }, () => { /* An engine of before the video AI round has no video jobs to list. */ });
    return () => { gone = true; };
  }, [bridge, session, stopTimers]);

  useEffect(() => bridge.onEvent((event) => {
    if (event.kind === 'exited' && event.session === now.current.session) {
      setJobs(old => old.map(job => job.outcome !== null ? job : { ...job, outcome: 'failed', state: 'ended', reason: 'disconnected', cancelling: false }));
      return;
    }
    if (event.kind !== 'notification' || event.session !== now.current.session) return;
    if (event.method === 'video.job.progress') {
      if (!isJobTold(event.params)) return;
      const told = event.params as VideoJobProgress;
      // News that comes after the end, out of its order, changes nothing.
      heard(told.job, old => (old.outcome !== null ? old : progressed(old, told)));
    } else if (event.method === 'video.job.finished') {
      if (!isJobTold(event.params)) return;
      const told = event.params as VideoJobFinished;
      heard(told.job, old => finishedJob(old, told));
      const before = timers.current.get(told.job);
      if (before !== undefined) clearTimeout(before);
      // Failures remain actionable until dismissed; successes and cancellations expire.
      if (told.outcome === 'failed') timers.current.delete(told.job);
      else timers.current.set(told.job, setTimeout(() => {
        timers.current.delete(told.job);
        setJobs(old => old.filter(each => each.job !== told.job));
      }, ENDED_SHOWN_MS));
      for (const listener of [...listeners.current]) listener(told);
    }
  }), [bridge, heard]);

  const pending = useRef(new Map<string, Promise<string | null>>());
  const ask = useCallback((job: VideoJobAsk, revision?: number): Promise<string | null> => {
    const at = now.current;
    const key = JSON.stringify([at.session, job, revision]);
    const previous = pending.current.get(key);
    if (previous) return previous;
    const send = async (): Promise<string | null> => {
    try {
      const answer = await callEngine(at.bridge, 'video.job', { job, ...(revision === undefined ? {} : { revision }) }, { expectedSession: at.session });
      if (typeof answer?.job !== 'string') return null;
      heard(answer.job, old => ({ ...old, kind: old.kind ?? job.kind, subject: old.subject ?? subjectOfAsk(job) }));
      return answer.job;
    } catch (failure) {
      now.current.onFailure(failure);
      return null;
    }
    };
    const request = send().finally(() => { pending.current.delete(key); });
    pending.current.set(key, request);
    return request;
  }, [heard]);

  const cancel = useCallback((id: string) => {
    const at = now.current;
    heard(id, old => (old.outcome === null ? { ...old, cancelling: true } : old));
    callEngine(at.bridge, 'video.job.cancel', { job: id }, { expectedSession: at.session }).catch((failure: unknown) => {
      heard(id, old => ({ ...old, cancelling: false }));
      now.current.onFailure(failure);
    });
  }, [heard]);

  const of = useCallback((query: VideoJobQuery): readonly VideoJob[] => jobs.filter(each => subjectMatches(each.subject, query)), [jobs]);

  const onFinished = useCallback((listener: (finished: VideoJobFinished) => void) => {
    listeners.current.add(listener);
    return () => { listeners.current.delete(listener); };
  }, []);

  return useMemo(() => ({ jobs, ask, cancel, dismiss: letGo, of, onFinished }), [jobs, ask, cancel, letGo, of, onFinished]);
}

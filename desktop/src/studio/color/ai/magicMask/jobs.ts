/**
 * The jobs of a Magic Mask (video spec §7.2 and §14.1; PROTOCOL.md, "Magic Mask"), asked through the video jobs of the studio (the AI
 * context's `jobs`, which follows them for every page): its tracking (`magic_mask {target, direction, frame}`, `frame` its frame alone,
 * asked at once as a click changes), the parts of the people (`parts {target, frames}`), and the runs of source frames that its
 * tracking holds, which the page reads by `video.series {job}` and by the progress of the jobs that run. And which of its models are
 * installed (`ai.models`, read as the palette opens and again as the engine says that they changed).
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { callEngine } from '../../../engine';
import type { AiBridge, AiContext } from '../../../ai/context';
import { subjectMatches, type VideoJob, type VideoJobQuery } from '../../../ai/useVideoJobs';
import type { FrameRange, TrackDirection, VideoJobTarget } from '../../../videoAiEngine';
import type { MaskQuality } from '../../../videoAiModel';
import { mergeRuns, type Run } from './runs';

/** The model that tracks a mask of each quality (the registry's ids, video spec §8.2): EdgeTAM for Faster, SAM 2.1-T for Better. */
export const QUALITY_MODELS: Readonly<Record<MaskQuality, string>> = { faster: 'edgetam_video', better: 'sam21_tiny_video' };
/** The models that find the parts of a person (video spec §14.2): the six classes of the selfie, the mesh of a face, the pose. */
export const PARTS_MODELS: readonly string[] = ['selfie_multiclass', 'face_mesh', 'pose_full'];

/** Why a job of the mask failed, as its ending told it: its reason, and the model that it needs where it needs one. */
export interface MaskFailure { reason: string; model: string | null }

/** The span of runs: from the first frame of the first to the last of the last; none of no run. */
export function spanOf(runs: readonly Run[]): FrameRange | null {
  return runs.length === 0 ? null : [runs[0][0], runs[runs.length - 1][1]];
}

/**
 * How long what was read of the models installed is taken as it is: the palette is drawn anew whenever the playhead is moved, and does
 * not ask the engine again each time.
 */
export const MODELS_KEPT_MS = 10_000;
/** What was read last of the models installed, of each engine's bridge: of which session, when, and what. */
const lastRead = new WeakMap<AiBridge, { session: number; at: number; installed: ReadonlySet<string> }>();

/**
 * Which models of the registry are installed and can be run (`installed`, or `imported` by hand): read as the palette opens (what was
 * read in the last `MODELS_KEPT_MS` of the same session is taken as it is), and again as the engine says that what is installed changed
 * (`ai.changed`). None while it is not known (an engine that has no AI).
 */
export function useInstalledModels(bridge: AiBridge, session: number): ReadonlySet<string> | null {
  const kept = lastRead.get(bridge);
  const fresh = kept !== undefined && kept.session === session && Date.now() - kept.at < MODELS_KEPT_MS ? kept.installed : null;
  const [installed, setInstalled] = useState<ReadonlySet<string> | null>(fresh);
  const [asked, setAsked] = useState(0);
  useEffect(() => bridge.onEvent((event) => {
    if (event.kind === 'notification' && event.session === session && event.method === 'ai.changed') setAsked(count => count + 1);
  }), [bridge, session]);
  useEffect(() => {
    if (session <= 0) return undefined;
    const known = lastRead.get(bridge);
    if (asked === 0 && known !== undefined && known.session === session && Date.now() - known.at < MODELS_KEPT_MS) return undefined;
    let gone = false;
    callEngine(bridge, 'ai.models', {}, { expectedSession: session }).then((answer) => {
      const models = Array.isArray(answer?.models) ? answer.models : [];
      const read = new Set(models.filter(model => model.state === 'installed' || model.state === 'imported').map(model => model.id));
      lastRead.set(bridge, { session, at: Date.now(), installed: read });
      if (!gone) setInstalled(read);
    }, () => { if (!gone) setInstalled(null); });
    return () => { gone = true; };
  }, [bridge, session, asked]);
  return installed;
}

/** What the jobs of a mask are asked with and of: the node and its subject, the source frame at the playhead, and the key of its tracks. */
export interface MaskJobsGiven {
  ctx: AiContext | null;
  bridge: AiBridge;
  session: number;
  /** The corrector that the mask is of, as a job names it; none where the palette works on nothing. */
  target: VideoJobTarget | null;
  /** What the jobs of the node are of: its timeline, clip and node. */
  subject: VideoJobQuery | null;
  /** The source frame at the playhead. */
  frame: number | null;
  /** What the mask's tracks are made by (`seriesKey`): its runs are read again as it changes. Empty where there is no mask. */
  key: string;
  /** Whether the mask keeps parts of people: a tracking that ends asks for the parts of the frames that it reached. */
  parts: boolean;
}

/** The jobs of a mask as the palette uses them. */
export interface MaskJobs {
  known: boolean;
  /** The source frames tracked: what `video.series` holds and what the jobs that run have made since. */
  runs: Run[];
  /** The tracking of the node that waits or runs, if one does. */
  running: VideoJob | null;
  /** Track the mask from a source frame, in a direction. */
  track(direction: TrackDirection, from: number): void;
  /** The frame alone, at once (a click changed): its parts follow as it ends, where the mask keeps parts. */
  askFrame(frame: number): void;
  /** The parts of the people of the frames given. */
  askParts(frames: FrameRange): void;
  /** Stop every tracking of the node. */
  stop(): void;
  /** Why the last job of the node failed, until one goes well or it is put away. */
  failure: MaskFailure | null;
  dismiss(): void;
}

/** Whether a job is of the node's tracking. */
const isTracking = (job: VideoJob) => job.kind === 'magic_mask';

/** The jobs of a mask: see `MaskJobs`. */
export function useMaskJobs({ ctx, bridge, session, target, subject, frame, key, parts }: MaskJobsGiven): MaskJobs {
  const jobs = ctx?.jobs ?? null;
  const targetKey = JSON.stringify(target);
  const subjectKey = JSON.stringify(subject);
  const now = useRef({ jobs, target, subject, frame, parts });
  now.current = { jobs, target, subject, frame, parts };
  const [series, setSeries] = useState<Run[]>([]);
  const [knownKey, setKnownKey] = useState('');
  const identity = JSON.stringify([session, targetKey, key]);
  const [asked, setAsked] = useState(0);
  const [failure, setFailure] = useState<MaskFailure | null>(null);

  // The runs that the tracks hold, read again as the mask's key changes and as a job of the node ends.
  useEffect(() => {
    const at = now.current;
    if (at.target === null || key === '' || session <= 0) { setSeries(old => (old.length === 0 ? old : [])); return undefined; }
    let gone = false;
    setKnownKey('');
    const job = { kind: 'magic_mask', target: at.target, direction: 'both', frame: at.frame ?? 0 };
    callEngine(bridge, 'video.series', { job }, { expectedSession: session }).then((answer) => {
      if (gone) return;
      const found = Array.isArray(answer?.series) ? answer.series : [];
      setSeries(mergeRuns(...found.map(each => each.done)));
      setKnownKey(identity);
    }, () => { if (!gone) setSeries([]); });
    return () => { gone = true; };
  }, [bridge, session, targetKey, key, asked]);

  const askParts = useCallback((frames: FrameRange) => {
    const at = now.current;
    if (at.jobs === null || at.target === null) return;
    void at.jobs.ask({ kind: 'parts', target: at.target, frames });
  }, []);

  // How each job of the node ends: its runs read again; a failure kept to say; a tracking that ended with parts asks for their parts.
  useEffect(() => {
    if (jobs === null) return undefined;
    return jobs.onFinished((finished) => {
      const of = now.current.subject;
      if (of === null || !subjectMatches(finished.subject, of) || (finished.kind !== 'magic_mask' && finished.kind !== 'parts')) return;
      setAsked(count => count + 1);
      if (finished.outcome === 'failed' && finished.reason !== 'yielded') {
        setFailure({ reason: finished.reason ?? 'failed', model: typeof finished.result?.model === 'string' ? finished.result.model : null });
      } else if (finished.outcome === 'done') {
        setFailure(null);
        const reached = spanOf(mergeRuns(finished.result?.done));
        if (finished.kind === 'magic_mask' && now.current.parts && reached !== null) askParts(reached);
      }
    });
  }, [jobs, subjectKey, askParts]);
  useEffect(() => { setFailure(null); }, [targetKey]);

  const ofNode = useMemo(() => (jobs === null || subject === null ? [] : jobs.of(subject)), [jobs, subjectKey]);
  const tracking = ofNode.filter(isTracking);
  const running = tracking.find(job => job.outcome === null) ?? null;
  const runs = mergeRuns(series, ...tracking.map(job => job.done));

  const track = useCallback((direction: TrackDirection, from: number) => {
    const at = now.current;
    if (at.jobs === null || at.target === null) return;
    void at.jobs.ask({ kind: 'magic_mask', target: at.target, direction, frame: from });
  }, []);
  // The frame alone; its parts, where the mask keeps parts, are asked as it ends (above), as those of any tracking are.
  const askFrame = useCallback((at: number) => track('frame', at), [track]);
  const stop = useCallback(() => {
    const at = now.current;
    if (at.jobs === null || at.subject === null) return;
    for (const job of at.jobs.of(at.subject)) if (isTracking(job) && job.outcome === null && !job.cancelling) at.jobs.cancel(job.job);
  }, []);
  const dismiss = useCallback(() => setFailure(null), []);
  return { known: knownKey === identity, runs, running, track, askFrame, askParts, stop, failure, dismiss };
}

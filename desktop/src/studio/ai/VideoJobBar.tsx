import { memo, useEffect, useRef, useState } from 'react';
import { X } from 'lucide-react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import { callEngine, type Clip, type Project } from '../engine';
import { clipLocations } from '../timeline/selection';
import type { VideoJobSubject } from '../videoAiEngine';
import type { AiContext } from './context';
import { jobKindLabel, jobStageLabel, outcomeLabel, reasonHint, timeLeft } from './reasons';
import { subjectMedia, type VideoJob } from './useVideoJobs';
import './ai.css';

/** How far a job has come, as a share of a hundred. */
const percent = (share: number) => `${Math.round(share * 100)}%`;
/** The most names of media that the bar says of a job of several, before the rest is left out. */
export const MOST_NAMES = 3;

/** What a clip is called: its own name, else the name of its media, else its id. */
function clipName(project: Project, clip: Clip): string {
  if (clip.name !== undefined) return clip.name;
  const source = clip.source;
  if (source.kind !== 'media') return clip.id;
  return project.media.find(each => each.id === source.media)?.name ?? clip.id;
}

/**
 * What a job is of, by the names of the project: its media (the first `MOST_NAMES`, then an ellipsis), its timeline, or its
 * timeline and its clip; an id that the project no longer has is said as it is. Null where the job is of nothing told yet.
 */
export function subjectName(project: Project, subject: VideoJobSubject | null): string | null {
  if (subject === null) return null;
  const media = subjectMedia(subject);
  if (media.length > 0) {
    const names = media.map(id => project.media.find(each => each.id === id)?.name ?? id);
    return names.length > MOST_NAMES ? `${names.slice(0, MOST_NAMES).join(', ')}, …` : names.join(', ');
  }
  if (!('timeline' in subject)) return null;
  const timeline = project.timelines.find(each => each.id === subject.timeline);
  if (timeline === undefined) return subject.timeline;
  if (!('clip' in subject)) return timeline.name;
  const clip = clipLocations(timeline).get(subject.clip)?.clip;
  return `${timeline.name} · ${clip === undefined ? subject.clip : clipName(project, clip)}`;
}

/** The model that a job that failed says is missing (reason `model`), or null. */
export function missingModel(job: VideoJob): string | null {
  return job.outcome === 'failed' && job.reason === 'model' && typeof job.result?.model === 'string' ? job.result.model : null;
}

/**
 * The titles of the AI models that failed jobs say are missing (`missing`, their ids): `ai.models` asked once for each model not
 * asked of before. A model that the list does not name, or a list that could not be had, leaves the id to be said.
 */
export function useModelTitles(bridge: Pick<EngineBridge, 'call'>, session: number, missing: readonly (string | null)[]): Readonly<Record<string, string>> {
  const [titles, setTitles] = useState<Readonly<Record<string, string>>>({});
  const asked = useRef(new Set<string>());
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    return () => { live.current = false; };
  }, []);
  const wanted = [...new Set(missing.filter((model): model is string => model !== null && !asked.current.has(model)))].join(' ');
  useEffect(() => {
    if (wanted === '') return;
    for (const model of wanted.split(' ')) asked.current.add(model);
    callEngine(bridge, 'ai.models', {}, { expectedSession: session }).then((listed) => {
      if (!live.current) return;
      const entries = [...(listed.runtimes ?? []), ...(listed.models ?? [])];
      setTitles(old => ({ ...old, ...Object.fromEntries(entries.map(entry => [entry.id, entry.title])) }));
    }, () => { /* Without the list, the model is said by its id. */ });
  }, [wanted, bridge, session]);
  return titles;
}

/**
 * The video jobs of the project in the status area of the studio (spec of the video AI round, §17.1 and §17.2), whoever asked them:
 * each that waits or runs with its kind, what it is of, its stage, how far it has come, the time it has left by its estimate, and
 * Cancel; each that ended, for six seconds (`ENDED_SHOWN_MS`) or until it is put away, with how it ended and, where it failed, why.
 * One that failed for a model that is not installed names the model and has AI models…, which opens the AI models panel of the
 * Project Settings at that model (most models are imported there, a few downloaded). Nothing where there is no job. Drawn again
 * only as the AI context changes (the jobs, the project), not with the studio.
 */
export const VideoJobBar = memo(function VideoJobBar({ ctx }: { ctx: AiContext }) {
  const words = useWords();
  const labels = words.label.studio.videoAi;
  const hints = words.hint.studio.videoAi;
  const jobs = ctx.jobs.jobs;
  const titles = useModelTitles(ctx.bridge, ctx.session, jobs.flatMap(job => job.result?.models ?? [missingModel(job)]));
  if (jobs.length === 0) return null;
  return <div className="video-jobs" role="status" aria-live="polite" data-test="video-jobs">
    {jobs.map((each) => {
      const kind = jobKindLabel(each.kind);
      const name = kind === null ? undefined : labels[kind];
      const subject = subjectName(ctx.project, each.subject);
      const omitted = [each.result?.unread, each.result?.skipped].flatMap(ids => Array.isArray(ids) ? ids : []);
      const names = [...new Set(omitted)].map(id => ctx.project?.media.find(media => media.id === id)?.name ?? id);
      const model = missingModel(each);
      const left = each.outcome === null ? timeLeft(each.eta, labels) : null;
      return <div key={each.job} className="video-job" data-job={each.job} data-state={each.state} data-outcome={each.outcome ?? undefined}
        data-own={each.own || undefined} data-test="video-job">
        {name !== undefined && <span className="video-job-kind" data-test="video-job-kind">{name}</span>}
        {subject !== null && <span className="caption video-job-subject" title={subject} data-test="video-job-subject">{subject}</span>}
        {each.outcome === null ? <>
          <span className="caption video-job-stage" data-test="video-job-stage">{labels[jobStageLabel(each.stage)]}</span>
          <progress className="video-job-progress" max={1} value={each.share} aria-label={name} data-test="video-job-progress" />
          <span className="caption video-job-share" data-test="video-job-share">{percent(each.share)}</span>
          {left !== null && <span className="caption video-job-left" data-test="video-job-left">{left}</span>}
          <button type="button" className="btn btn-quiet" disabled={each.cancelling} onClick={() => ctx.jobs.cancel(each.job)}
            data-test="video-job-cancel">{labels.Cancel}</button>
        </> : <>
          <span className="caption video-job-outcome" data-test="video-job-outcome">{labels[outcomeLabel(each.outcome)]}</span>
          {each.kind === 'face_track' && Array.isArray(each.result?.lost) && each.result.lost.length > 0 &&
            <span className="caption">{labels['Frames without a tracked face']} · {each.result.lost.length}</span>}
          {!!each.result?.flow_failures && <span className="caption" title={each.result.flow_error}>
            {labels['Optical flow failures']} · {each.result.flow_failures}</span>}
          {!!each.result?.short_by_db && <span className="caption">{labels['Below target']} · {each.result.short_by_db.toFixed(1)} dB</span>}
          {each.result?.reason === 'weak_beat' && <span className="caption">{hints[reasonHint('weak_beat')]}</span>}
          {each.result?.reason === 'no_room' && <span className="caption">{hints[reasonHint('no_room')]}</span>}
          {names.length > 0 && <span className="caption" title={names.join(', ')}>{labels['Skipped items']} · {names.slice(0, MOST_NAMES).join(', ')} ({names.length})</span>}
          {each.outcome === 'done' && ['level/1', 'dsp/1'].includes(each.result?.model ?? '') &&
            <span className="caption" title={each.result?.model ?? undefined}>{hints['Used signal analysis without an AI model.']}</span>}
          {each.outcome === 'failed' && <span className="caption video-job-why" title={each.message} data-test="video-job-why">
            {each.reason === 'disk_space' && each.result ? <>
              {hints[each.result.reason === 'limit' ? 'Clear AI cache or raise its limit.' : each.result.reason === 'reserved'
                ? 'Free disk space beyond the reserve.' : each.result.reason === 'unknown'
                ? 'Disk space could not be determined.' : reasonHint(each.reason)]}
              {' '}{labels['Free / reserved / cache limit']} · {[each.result.free, each.result.keep_free, each.result.room]
                .map(bytes => typeof bytes === 'number' ? (bytes / 1048576).toFixed(1) + ' MiB' : '—').join(' / ')}
            </> : hints[reasonHint(each.reason)]}
            {each.reason?.startsWith('model_') && each.message && <span lang="en"> · {each.message}</span>}
          </span>}
          {model !== null && <>
            <span className="caption video-job-model" data-test="video-job-model">{(each.result?.models ?? [model]).map(id => titles[id] ?? id).join(', ')}</span>
            <button type="button" className="btn btn-quiet" onClick={() => ctx.openSettings('ai', model)} data-model={model} data-test="video-job-download">
              {words.label.studio.photoAi['AI models…']}
            </button>
          </>}
          <span className="video-job-gap" />
          <button type="button" className="icon-btn" aria-label={words.label.close} title={words.label.close} onClick={() => ctx.jobs.dismiss(each.job)}
            data-test="video-job-dismiss"><X size={12} aria-hidden="true" /></button>
        </>}
      </div>;
    })}
  </div>;
});

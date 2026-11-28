import { Download, TriangleAlert } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useWords } from '../../../app/locale';
import type { EngineBridge } from '../../../bridge';
import type { AiContext } from '../../ai/context';
import { jobStageLabel, outcomeLabel, reasonHint, timeLeft } from '../../ai/reasons';
import type { VideoJob, VideoJobQuery } from '../../ai/useVideoJobs';
import { callEngine } from '../../engine';
import type { AiModels } from '../../photoEngine';
import type { VideoJobKind } from '../../videoAiEngine';
import type { ModelStanding } from './picture';
import './picture.css';

/**
 * The parts that the pages of the pictures that models make share (spec of the video AI round, §17.2, §17.6): what is installed of
 * the AI models, asked once and again whenever the engine says it changed; the sentence and the Download of a model that is missing;
 * the warning that a model runs on the processor; and the line of a video job of what a section shows, with Cancel.
 */

/**
 * What `ai.models` answers, while `wanted`: asked once, and again whenever the engine says that what is installed changed
 * (`ai.changed`). Null before it answers, where it refused (an engine of before the AI models), and while not wanted.
 */
export function useAiModels(bridge: Pick<EngineBridge, 'call' | 'onEvent'>, session: number, wanted: boolean): AiModels | null {
  const [models, setModels] = useState<AiModels | null>(null);
  const [changed, setChanged] = useState(0);
  useEffect(() => {
    if (!wanted || session <= 0) return undefined;
    return bridge.onEvent((event) => {
      if (event.kind === 'notification' && event.session === session && event.method === 'ai.changed') setChanged(count => count + 1);
    });
  }, [bridge, session, wanted]);
  useEffect(() => {
    if (!wanted || session <= 0) {
      setModels(null);
      return undefined;
    }
    let live = true;
    callEngine(bridge, 'ai.models', {}, { expectedSession: session }).then((listed) => {
      if (live) setModels(listed);
    }, () => {
      if (live) setModels(null);
    });
    return () => { live = false; };
  }, [bridge, session, wanted, changed]);
  return models;
}

/** The video jobs of a kind whose subject is what a section shows, those that ended in the last seconds among them; none without an AI context. */
export function jobsOf(ctx: AiContext | null, query: VideoJobQuery, kind: VideoJobKind): readonly VideoJob[] {
  return ctx === null ? [] : ctx.jobs.of(query).filter(each => each.kind === kind);
}

/**
 * That a model a feature needs is not installed (spec §17.2): the sentence of the reason `model`, the model's title, and Download,
 * which opens the AI models panel of the Project Settings. Nothing where it is installed or nothing is known of it.
 */
export function ModelNotice({ standing, ctx }: { standing: ModelStanding | null; ctx: AiContext | null }) {
  const words = useWords();
  if (standing === null || standing.installed) return null;
  return <div className="picture-ai-notice" role="note" data-model={standing.id} data-test="picture-model-missing">
    <span className="caption">{words.hint.studio.videoAi[reasonHint('model')]}</span>
    <span className="caption picture-ai-model">{standing.title}</span>
    {ctx !== null && <button type="button" className="btn btn-quiet" onClick={() => ctx.openSettings('ai')} data-test="picture-model-download">
      <Download size={13} aria-hidden="true" />{words.label.studio.photoAi.Download}
    </button>}
  </div>;
}

/** That a model that is installed runs on the processor, which takes minutes for each second of a clip (research Q-V4). */
export function ProcessorWarning({ standing }: { standing: ModelStanding | null }) {
  const said = useWords().hint.studio.pictureAi;
  if (standing === null || !standing.installed || !standing.onProcessor) return null;
  return <p className="caption picture-ai-warning" role="note" data-test="picture-processor">
    <TriangleAlert size={12} aria-hidden="true" />{said['On the processor this takes minutes for each second of the clip.']}
  </p>;
}

/**
 * A video job of what a section shows, as the job bar shows it: while it waits or runs its stage, how far it has come, the time it
 * has left and Cancel; once it ended (for the few seconds that the jobs keep it), how, and why where it failed.
 */
export function JobLine({ job, ctx }: { job: VideoJob; ctx: AiContext }) {
  const words = useWords();
  const labels = words.label.studio.videoAi;
  const hints = words.hint.studio.videoAi;
  const stage = labels[jobStageLabel(job.stage)];
  const left = job.outcome === null ? timeLeft(job.eta, labels) : null;
  return <div className="picture-ai-job" data-job={job.job} data-state={job.state} data-outcome={job.outcome ?? undefined} data-test="picture-job">
    {job.outcome === null ? <>
      <span className="caption" data-test="picture-job-stage">{stage}</span>
      <progress className="picture-ai-progress" max={1} value={job.share} aria-label={stage} />
      <span className="caption picture-ai-share">{`${Math.round(job.share * 100)}%`}</span>
      {left !== null && <span className="caption" data-test="picture-job-left">{left}</span>}
      <button type="button" className="btn btn-quiet" disabled={job.cancelling} onClick={() => ctx.jobs.cancel(job.job)} data-test="picture-job-cancel">
        {labels.Cancel}
      </button>
    </> : <>
      <span className="caption" data-test="picture-job-outcome">{labels[outcomeLabel(job.outcome)]}</span>
      {job.outcome === 'failed' && <span className="caption picture-ai-why" title={job.message}>{hints[reasonHint(job.reason)]}</span>}
    </>}
  </div>;
}

/** The lines of the jobs given, none where there are none or no AI context. */
export function JobLines({ jobs, ctx }: { jobs: readonly VideoJob[]; ctx: AiContext | null }) {
  if (ctx === null || jobs.length === 0) return null;
  return <div className="picture-ai-jobs" data-test="picture-jobs">{jobs.map(job => <JobLine key={job.job} job={job} ctx={ctx} />)}</div>;
}

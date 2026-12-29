import { X } from 'lucide-react';
import { useWords } from '../../../app/locale';
import type { EngineBridge } from '../../../bridge';
import { useModelTitles } from '../../ai/VideoJobBar';
import { OTHER_REASON, jobKindLabel, jobStageLabel, outcomeLabel, reasonHint } from './reasons';
import type { PhotoJob } from './useJobs';

/** How far a job has come, as a share of a hundred. */
const percent = (share: number) => `${Math.round(share * 100)}%`;

/** The model that a job that failed says is missing (reason `model`), or null. */
export function missingPhotoModel(job: PhotoJob): string | null {
  return job.outcome === 'failed' && job.reason === 'model' && typeof job.result?.model === 'string' ? job.result.model : null;
}

/**
 * The jobs on photos of the page, beneath the viewer (`useJobs`): each that runs with its kind, its stage, how far it has come and
 * Cancel; each that has ended with how it ended and, where it failed, why, until it is put away. One that failed for a model that
 * is not installed names the model, by its title where the engine says it, and has AI models…, which opens the AI models panel at
 * it (`onModels`). Nothing where there is none.
 */
export function JobBar({ jobs, bridge, session, onCancel, onDismiss, onModels }: {
  jobs: readonly PhotoJob[];
  /** The engine, asked for the titles of the models that are missing. */
  bridge: Pick<EngineBridge, 'call'>;
  session: number;
  onCancel: (job: string) => void;
  onDismiss: (job: string) => void;
  onModels?: (model: string) => void;
}) {
  const words = useWords();
  const titles = useModelTitles(bridge, session, jobs.map(missingPhotoModel));
  const labels = words.label.studio.photoJobs;
  const hints = words.hint.studio.photoJobs;
  if (jobs.length === 0) return null;
  return <div className="photo-jobs" role="status" aria-live="polite" data-test="photo-jobs">
    {jobs.map((each) => {
      const kind = jobKindLabel(each.kind);
      const name = kind === null ? undefined : labels[kind];
      const stage = each.outcome === null ? jobStageLabel(each.stage) : null;
      const model = missingPhotoModel(each);
      const running = jobKindLabel(each.running?.kind ?? null);
      return <div key={each.job} className="photo-job" data-job={each.job} data-outcome={each.outcome ?? undefined} data-test="photo-job">
        {name !== undefined && <span className="photo-job-kind" data-test="photo-job-kind">{name}</span>}
        {each.outcome === null ? <>
          {stage !== null && <span className="caption photo-job-stage" data-test="photo-job-stage">{labels[stage]}</span>}
          {each.stage === 'queued' && !!each.ahead && <span className="caption">
            {labels['Jobs ahead']} {each.ahead}
            {each.running && <> · {running ? labels[running] : each.running.kind} ({each.running.asker})</>}
          </span>}
          <progress className="photo-job-progress" max={1} value={each.share} aria-label={name} data-test="photo-job-progress" />
          <span className="caption photo-job-share" data-test="photo-job-share">{percent(each.share)}</span>
          <button type="button" className="btn btn-quiet" disabled={each.cancelling} onClick={() => onCancel(each.job)}
            data-test="photo-job-cancel">{labels.Cancel}</button>
        </> : <>
          <span className="caption photo-job-outcome" data-test="photo-job-outcome">{labels[outcomeLabel(each.outcome)]}</span>
          {each.outcome === 'done' && (each.result?.omitted_layers ?? 0) > 0 && <span className="caption">
            {hints['The enlarged version does not include the original layers.']}
          </span>}
          {each.outcome === 'done' && each.kind === 'flatten' && <span className="caption">
            {hints['Flatten bakes in Camera Raw and lens corrections.']}
          </span>}
          {each.outcome === 'failed' && <span className="caption photo-job-why" title={each.message} data-test="photo-job-why">
            {hints[reasonHint(each.reason)]}
            {(each.reason?.startsWith('model_') || reasonHint(each.reason) === OTHER_REASON) && each.message && <span lang="en"> · {each.message}</span>}
          </span>}
          {model !== null && <span className="caption photo-job-model" data-test="photo-job-model">{Array.isArray(each.result?.models)
            ? each.result.models.map((id: string) => titles[id] ?? id).join(', ') : titles[model] ?? model}</span>}
          {model !== null && onModels !== undefined && <button type="button" className="btn btn-quiet" onClick={() => onModels(model)}
            data-model={model} data-test="photo-job-models">{words.label.studio.photoAi['AI models…']}</button>}
          <span className="photo-gap" />
          <button type="button" className="icon-btn" aria-label={words.label.close} title={words.label.close} onClick={() => onDismiss(each.job)}
            data-test="photo-job-dismiss"><X size={12} aria-hidden="true" /></button>
        </>}
      </div>;
    })}
  </div>;
}

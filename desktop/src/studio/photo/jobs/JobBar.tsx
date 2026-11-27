import { X } from 'lucide-react';
import { useWords } from '../../../app/locale';
import { jobKindLabel, jobStageLabel, outcomeLabel, reasonHint } from './reasons';
import type { PhotoJob } from './useJobs';

/** How far a job has come, as a share of a hundred. */
const percent = (share: number) => `${Math.round(share * 100)}%`;

/**
 * The jobs on photos of the page, beneath the viewer (`useJobs`): each that runs with its kind, its stage, how far it has come and
 * Cancel; each that has ended with how it ended and, where it failed, why, until it is put away. Nothing where there is none.
 */
export function JobBar({ jobs, onCancel, onDismiss }: {
  jobs: readonly PhotoJob[];
  onCancel: (job: string) => void;
  onDismiss: (job: string) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoJobs;
  const hints = words.hint.studio.photoJobs;
  if (jobs.length === 0) return null;
  return <div className="photo-jobs" role="status" aria-live="polite" data-test="photo-jobs">
    {jobs.map((each) => {
      const kind = jobKindLabel(each.kind);
      const name = kind === null ? undefined : labels[kind];
      const stage = each.outcome === null ? jobStageLabel(each.stage) : null;
      return <div key={each.job} className="photo-job" data-job={each.job} data-outcome={each.outcome ?? undefined} data-test="photo-job">
        {name !== undefined && <span className="photo-job-kind" data-test="photo-job-kind">{name}</span>}
        {each.outcome === null ? <>
          {stage !== null && <span className="caption photo-job-stage" data-test="photo-job-stage">{labels[stage]}</span>}
          <progress className="photo-job-progress" max={1} value={each.share} aria-label={name} data-test="photo-job-progress" />
          <span className="caption photo-job-share" data-test="photo-job-share">{percent(each.share)}</span>
          <button type="button" className="btn btn-quiet" disabled={each.cancelling} onClick={() => onCancel(each.job)}
            data-test="photo-job-cancel">{labels.Cancel}</button>
        </> : <>
          <span className="caption photo-job-outcome" data-test="photo-job-outcome">{labels[outcomeLabel(each.outcome)]}</span>
          {each.outcome === 'failed' && <span className="caption photo-job-why" title={each.message} data-test="photo-job-why">
            {hints[reasonHint(each.reason)]}
          </span>}
          <span className="photo-gap" />
          <button type="button" className="icon-btn" aria-label={words.label.close} title={words.label.close} onClick={() => onDismiss(each.job)}
            data-test="photo-job-dismiss"><X size={12} aria-hidden="true" /></button>
        </>}
      </div>;
    })}
  </div>;
}

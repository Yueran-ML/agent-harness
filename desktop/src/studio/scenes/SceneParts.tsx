import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { Check, ChevronDown, Download } from 'lucide-react';
import { jobStageLabel, outcomeLabel, reasonHint, timeLeft } from '../ai/reasons';
import type { VideoJob } from '../ai/useVideoJobs';
import type { SceneWords } from './words';

/** How far a job has come, as a share of a hundred. */
const percent = (share: number) => `${Math.round(Math.min(1, Math.max(0, share)) * 100)}%`;

/**
 * How a job that waits or runs goes, in the words of the job bar (`ai/reasons.ts`): its stage, how far it has come, the time it
 * has left by its estimate, and Cancel where it can be stopped. A job not told of yet is queued.
 */
export function JobProgress({ job, words, onCancel, test }: { job: VideoJob | null; words: SceneWords; onCancel?: () => void; test: string }) {
  const { jobLabels } = words;
  const share = job?.share ?? 0;
  const stage = jobLabels[jobStageLabel(job?.stage ?? 'queued')];
  const left = timeLeft(job?.eta, jobLabels);
  return <div className="scene-job" role="status" aria-live="polite" data-test={`${test}-progress`}>
    <span className="caption" data-test={`${test}-stage`}>{stage}</span>
    <progress className="scene-job-share" max={1} value={share} aria-label={stage} data-test={`${test}-share`} />
    <span className="caption scene-job-percent" data-test={`${test}-percent`}>{percent(share)}</span>
    {left !== null && <span className="caption" data-test={`${test}-eta`}>{left}</span>}
    {onCancel !== undefined && <button type="button" className="btn btn-quiet" disabled={job === null || job.cancelling} onClick={onCancel}
      data-test={`${test}-cancel`}>{jobLabels.Cancel}</button>}
  </div>;
}

/**
 * How a job ended that did not end well: cancelled, or failed and why, in the sentence of its reason, the engine's own words as its
 * tooltip; with Download, which opens the AI models panel, where a model was missing. Nothing of a job that is done.
 */
export function JobEnded({ job, words, onDownload, test }: { job: VideoJob; words: SceneWords; onDownload: () => void; test: string }) {
  const { jobLabels, jobHints } = words;
  if (job.outcome === null || job.outcome === 'done') return null;
  const failed = job.outcome === 'failed';
  return <div className={failed ? 'scene-note scene-note-problem' : 'scene-note'} role={failed ? 'alert' : 'status'} data-outcome={job.outcome}
    data-test={`${test}-ended`}>
    <p title={job.message} data-test={`${test}-ended-text`}>
      {`${jobLabels[outcomeLabel(job.outcome)]} · ${jobHints[reasonHint(failed ? job.reason : 'cancelled')]}`}
    </p>
    {failed && job.reason === 'model' && <button type="button" className="btn" onClick={onDownload} data-test={`${test}-ended-download`}>
      <Download size={13} aria-hidden="true" />{words.download}
    </button>}
  </div>;
}

/**
 * What a window says above its controls where the model of scene cuts is not installed (spec §17.2): the classic method finds the
 * cuts then, and Download opens the AI models panel on it. Nothing where it is installed, or before the engine said.
 */
export function ModelNote({ installed, words, onDownload, test }: { installed: boolean | null; words: SceneWords; onDownload: () => void; test: string }) {
  if (installed !== false) return null;
  return <div className="scene-note" role="note" data-test={`${test}-model`}>
    <p>{words.hints['TransNetV2 is not installed, so the cuts are found by the classic method, which needs no model.']}</p>
    <button type="button" className="btn" onClick={onDownload} data-test={`${test}-model-download`}>
      <Download size={13} aria-hidden="true" />{words.download}
    </button>
  </div>;
}

/** An item of the Options menu: a command, or a choice that is on or off (`checked`). */
export interface OptionItem { id: string; label: string; disabled?: boolean; checked?: boolean; run: () => void }

/**
 * The Options menu of the Scene Detect window (Reference Manual 20, p. 463), at its upper right: a button that opens a list of its
 * items under it, inside the window (a window above the window holds its own menus). A choice, Escape or a press elsewhere puts it
 * away; the arrows go along it.
 */
export function OptionsMenu({ label, items }: { label: string; items: readonly OptionItem[] }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return undefined;
    box.current?.querySelector<HTMLElement>('[role^="menuitem"]:not([disabled])')?.focus();
    const away = (event: Event) => { if (!(event.target instanceof Node) || !box.current?.contains(event.target)) setOpen(false); };
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [open]);
  const key = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
      box.current?.querySelector<HTMLElement>('[aria-haspopup="menu"]')?.focus();
      return;
    }
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    event.preventDefault();
    event.stopPropagation();
    const all = [...(box.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]:not([disabled])') ?? [])];
    const at = all.indexOf(document.activeElement as HTMLElement);
    const to = event.key === 'ArrowDown' ? at + 1 : at < 0 ? all.length - 1 : at - 1;
    all[(to + all.length) % Math.max(1, all.length)]?.focus();
  };
  return <div ref={box} className="scene-options" onKeyDown={open ? key : undefined}>
    <button type="button" className="btn btn-quiet" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(was => !was)}
      data-test="scene-options">{label}<ChevronDown size={13} aria-hidden="true" /></button>
    {open && <div className="scene-options-menu" role="menu" aria-label={label} data-test="scene-options-menu">
      {items.map(item => <button key={item.id} type="button" role={item.checked === undefined ? 'menuitem' : 'menuitemcheckbox'}
        aria-checked={item.checked} disabled={item.disabled} onClick={() => { setOpen(false); item.run(); }} data-test={`scene-option-${item.id}`}>
        <span className="scene-options-check" aria-hidden="true">{item.checked === true ? <Check size={12} /> : null}</span>
        <span>{item.label}</span>
      </button>)}
    </div>}
  </div>;
}

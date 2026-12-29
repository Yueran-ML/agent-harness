import { useEffect, useState } from 'react';
import { ChevronDown, ChevronUp, FolderOpen, Pencil, Play, RotateCcw, Square, Trash2, X } from 'lucide-react';
import { VIDEO_AI_STAGES } from '../../messages/videoAi';
import { useWords } from '../../app/locale';
import { colonAfter } from '../../messages/spacing';
import { onMac } from '../../app/system';
import { EngineError } from '../engine';
import { fileSize } from '../photo/library';
import { jobEnded, type RenderJob, type RenderJobStatus, type RenderQueue as Queue, type RenderQueueProgress } from '../render/queue';
import { useDeliverText } from './fields';
import { leafOf } from './form';

const STATUS_WORDS = {
  queued: 'Waiting', rendering: 'Rendering', done: 'Rendered', failed: 'Failed', cancelled: 'Stopped', interrupted: 'Interrupted: the engine ended while it rendered',
} as const satisfies Record<RenderJobStatus, string>;
/** What the engine refuses of the queue, by its reason, as the page says it. */
const REASON_WORDS = {
  source: 'An output would overwrite source media',
  stopping: 'Wait for the current export to stop',
  settings: 'Check the export settings and the selected format',
  profile: 'Check the export settings and the selected format',
  size: 'Check the export settings and the selected format',
  alpha: 'Check the export settings and the selected format',
  video_bitrate: 'Check the export settings and the selected format',
  keyframe_interval: 'Check the export settings and the selected format',
  start_timecode: 'Check the export settings and the selected format',
  frame_rate: 'Check the export settings and the selected format',
  hdr: 'Check the export settings and the selected format',
  hdr_metadata: 'Check the export settings and the selected format',
  hdr_vivid: 'Check the export settings and the selected format',
  subtitle_track: 'Check subtitle tracks and burn-in settings',
  burn_in: 'Check subtitle tracks and burn-in settings',
  subtitles: 'Check subtitle tracks and burn-in settings',
  relative: 'Choose a writable output folder and a different filename',
  not_a_folder: 'Choose a writable output folder and a different filename',
  folder: 'Choose a writable output folder and a different filename',
  path: 'Choose a writable output folder and a different filename',
  output_busy: 'Choose a writable output folder and a different filename',
  stale_revision: 'The project changed. Review the settings and try again.',
  name_taken: 'A preset with that name already exists',
  hdr_codec: 'HDR requires 10-bit HEVC, AV1, ProRes or DNxHR (HQX or 444)',
  encoder: 'This encoder does not support the selected settings',
  b_frames: 'This encoder does not support the selected settings',
  exists: 'A file of that name is there already: check Replace, or name the file otherwise',
  part_exists: 'A partial file of that name is there already',
  duplicate: 'Another job that waits writes the same file: name it otherwise, or add a counter to the name',
  not_queued: 'That job no longer waits',
  rendering: 'A job that is rendering is not taken away: stop it first',
  not_ended: 'That job has not ended yet',
  empty: 'No job waits to be rendered',
  too_many: 'The render queue is full',
  name: 'A brace in the name is not of a variable',
  variable: 'The name holds a variable that the queue does not fill',
  missing: 'The timeline or the job is no longer there',
  busy: 'Another export of this project is running',
  renders: 'The render queue could not be written beside the project',
} as const;
type Reason = keyof typeof REASON_WORDS;

/** What is said of a refusal of the engine or of the shell: by its reason in the words of the page, else as it was said. */
export function refusalWords(failure: unknown, t: ReturnType<typeof useDeliverText>): string {
  const data = failure instanceof EngineError ? failure.data : (failure as { data?: unknown } | null)?.data;
  const reason = typeof data === 'object' && data !== null && typeof (data as { reason?: unknown }).reason === 'string' ? (data as { reason: string }).reason : null;
  if (reason !== null && Object.prototype.hasOwnProperty.call(REASON_WORDS, reason)) return t(REASON_WORDS[reason as Reason]);
  const said = failure instanceof Error ? failure.message : typeof (failure as { message?: unknown } | null)?.message === 'string' ? (failure as { message: string }).message : String(failure);
  return colonAfter(t('The export could not be completed')) + said.replace(/^Error invoking remote method '[^']*': (?:[A-Za-z]*Error: )?/, '').trim();
}

/** A time that is left, as a clock shows it: `1:02:03`, or `02:03` below an hour. */
export function clockText(seconds: number): string {
  const whole = Math.max(0, Math.round(seconds));
  const two = (value: number) => String(value).padStart(2, '0');
  const [hours, minutes, rest] = [Math.floor(whole / 3600), Math.floor(whole / 60) % 60, whole % 60];
  return hours > 0 ? `${hours}:${two(minutes)}:${two(rest)}` : `${two(minutes)}:${two(rest)}`;
}

/**
 * The size of the file that a job wrote, so that it is as large here as the system says it is: in MB of 1024 × 1024 bytes on
 * Windows, as File Explorer counts them, and on a Mac as the Finder writes it, in KB, MB or GB of 1000 (`fileSize`).
 */
export function writtenSize(bytes: number): string {
  return fileSize(bytes);
}

/** How far a job that renders is: the frames done of how many, a share of 0 to 1, how fast, and the seconds left; null of each that is not known. */
export function progressOf(job: RenderJob, told: RenderQueueProgress | undefined): { frame: number; frames: number; share: number; fps: number; left: number | null; measuring: boolean } | null {
  if (job.status !== 'rendering') return null;
  // While the video is drawn once to be measured, or its sound is measured, no frame of it is written yet.
  const pass = told?.light_pass;
  const sound = told?.measuring;
  if (pass || sound) {
    const of = pass ?? sound!;
    return { frame: of.frame, frames: of.frames, share: of.frames > 0 ? Math.min(1, of.frame / of.frames) : 0, fps: 0, left: null, measuring: true };
  }
  const at = told ?? job.progress;
  if (!at) return { frame: 0, frames: 0, share: 0, fps: 0, left: null, measuring: false };
  // Of each clip as a file of its own, the frames of all the videos.
  const all = told?.clips ?? at;
  const share = all.frames > 0 ? Math.min(1, all.frame / all.frames) : 0;
  return { frame: all.frame, frames: all.frames, share, fps: at.fps, left: at.fps > 0 && all.frames > 0 ? (all.frames - all.frame) / at.fps : null, measuring: false };
}

/** The ids of a queue in the order that a job dragged onto another leaves them in: before the one it is dropped on. */
export function movedBefore(ids: readonly string[], moved: string, before: string): string[] {
  if (moved === before || !ids.includes(moved) || !ids.includes(before)) return [...ids];
  const rest = ids.filter(id => id !== moved);
  rest.splice(rest.indexOf(before), 0, moved);
  return rest;
}
/** The ids of a queue with one moved a place up or down. */
export function movedBy(ids: readonly string[], moved: string, by: -1 | 1): string[] {
  const at = ids.indexOf(moved);
  const to = at + by;
  if (at < 0 || to < 0 || to >= ids.length) return [...ids];
  const next = [...ids];
  [next[at], next[to]] = [next[to], next[at]];
  return next;
}

/**
 * The Render Queue of the Deliver page (DaVinci Resolve's, Reference Manual 20, pp. 4031–4032 and 4061–4063): the jobs of the
 * project in the order that they are rendered in, each with its name, the preset it was made from, the file it writes, where
 * it stands and, while it renders, how far it is, how fast, how long it has left, and the encoder that writes it (said where
 * the engine fell back to another than the one of the graphics card). A job that ended says why where it did not end well; one
 * whose engine ended while it rendered says that it was interrupted. A job that renders each clip as a file of its own writes
 * into a folder, which is what it is shown to write: with it, how many films it writes and, once it has written any, which.
 *
 * Start renders every job that waits, or those that are ticked alone; Stop ends the run. A job that waits is changed (it is
 * loaded into the Render Settings), one that ended is tried again, any but the one that renders is taken away, and the file of
 * one is shown in its folder. The jobs are put in another order by dragging one onto another, or by the arrows of each.
 */
export function RenderQueue({ queue, reload, progress, following, onFollow, editing, problem, onDismiss, onStart, onStop, onRetry, onRemove, onClear, onReorder, onEdit, onReveal }: {
  queue: Queue | null; progress: ReadonlyMap<string, RenderQueueProgress>;
  /** The job that is loaded into the Render Settings, where one is. */
  editing: string | null;
  reload?: (() => void) | undefined;
  following?: readonly string[]; onFollow?: (jobs: string[]) => void;
  problem: string | null; onDismiss: () => void;
  /** Start a run of every job that waits, or of those named alone. */
  onStart: (jobs?: string[]) => void; onStop: () => void; onRetry: (jobs: string[]) => void; onRemove: (jobs: string[]) => void;
  onClear: (which: 'finished' | 'all') => void; onReorder: (jobs: string[]) => void; onEdit: (job: RenderJob) => void; onReveal: (job: RenderJob) => void;
}) {
  const t = useDeliverText();
  const words = useWords();
  // The file of a job is shown in its folder, in the Finder on a Mac.
  const reveal = onMac() ? words.label.studio.render.revealMac : words.label.studio.render.reveal;
  const jobs = queue?.jobs ?? [];
  const ids = jobs.map(job => job.id);
  const [ticked, setTicked] = useState<ReadonlySet<string>>(() => new Set());
  const [dragged, setDragged] = useState<string | null>(null);
  // A job that is gone is ticked no more.
  const listed = ids.join(' ');
  useEffect(() => { setTicked(old => (old.size === 0 ? old : new Set(ids.filter(id => old.has(id))))); }, [listed]);
  const chosen = jobs.filter(job => ticked.has(job.id));
  const waiting = (chosen.length > 0 ? chosen : jobs).filter(job => job.status === 'queued' && !queue?.run?.includes(job.id));
  const ended = chosen.filter(jobEnded);
  const removable = chosen.filter(job => job.status !== 'rendering');
  const tick = (id: string, on: boolean) => setTicked((old) => { const next = new Set(old); if (on) next.add(id); else next.delete(id); return next; });
  return <section className="deliver-queue" aria-label={t('Render queue')} aria-busy={queue?.running || undefined} data-test="deliver-queue">
    <header className="pool-head">
      <h2 className="overline">{t('Render queue')}</h2>
      <span className="caption" data-test="deliver-queue-count">{chosen.length > 0 ? words.label.studio.media.selected(chosen.length) : ''}</span>
    </header>
    {jobs.some(job => job.status === 'queued') && <p className="caption">{t('Queued jobs use the project as it is when each job starts')}</p>}
    <div className="deliver-queue-bar"  role="toolbar" aria-label={t('Render queue')}>
      {queue?.running
        ? <button type="button" className="btn" onClick={() => { if (window.confirm(t('Stop') + '?')) onStop(); }} data-test="deliver-stop"><Square size={13} aria-hidden="true" />{t('Stop')}</button>
        : <button type="button" className="btn btn-main" disabled={waiting.length === 0} onClick={() => onStart(chosen.length > 0 ? waiting.map(job => job.id) : undefined)} data-test="deliver-start">
          <Play size={13} aria-hidden="true" />{chosen.length > 0 ? t('Render selected') : t('Render all')}
        </button>}
      {queue?.running && queue.run && chosen.length > 0 && <button type="button" className="btn" disabled={!waiting.length}
        onClick={() => onStart(waiting.map(job => job.id))} data-test="deliver-add-to-run">{t('Add selected to current batch')}</button>}
      {queue?.running && onFollow && <button type="button" className="btn" disabled={!following?.length && !waiting.length}
        onClick={() => onFollow(following?.length ? [] : waiting.map(job => job.id))}>
        {following?.length ? t('Cancel next batch') + ' (' + following.length + ')' : t('Render waiting jobs after this batch') + ' (' + waiting.length + ')'}
      </button>}
      <button type="button" className="btn btn-quiet" disabled={ended.length === 0} onClick={() => onRetry(ended.map(job => job.id))} data-test="deliver-retry-selected">{t('Render again')}</button>
      <button type="button" className="btn btn-quiet" disabled={removable.length === 0} onClick={() => { if (window.confirm(t('Remove') + ' · ' + removable.length + '?')) onRemove(removable.map(job => job.id)); }} data-test="deliver-remove-selected">{t('Remove')}</button>
      <button type="button" className="btn btn-quiet" disabled={!jobs.some(jobEnded)} onClick={() => onClear('finished')} data-test="deliver-clear-finished">{t('Clear finished')}</button>
      <button type="button" className="btn btn-quiet" disabled={jobs.length === 0} onClick={() => { if (window.confirm(t('Clear all') + ' · ' + jobs.length + '?')) onClear('all'); }} data-test="deliver-clear-all">{t('Clear all')}</button>
    </div>
    {problem !== null && <div className="inspector-problem" role="alert" data-test="deliver-queue-problem">
      <p>{problem}</p>
      <button type="button" className="icon-btn" aria-label={words.label.close} onClick={onDismiss}><X size={14} /></button>
    </div>}
    {queue?.read_error && <p className="deliver-job-error" role="alert">{words.hint.studio.edit.queue_unreadable} · {queue.read_error}</p>}
    {queue?.set_aside && <p className="caption deliver-note" role="note" data-test="deliver-set-aside">{t('The file of the queue could not be read, and was set aside as')} <span className="mono">{leafOf(queue.set_aside)}</span></p>}
    {jobs.length === 0
      ? <p className="caption deliver-queue-none" data-test="deliver-queue-none">{queue === null && reload ? <>{words.label.studio.queueUnavailable}
        <button type="button" className="btn" onClick={reload}>{words.label.studio.retry}</button></> : queue === null ? t('Reading the render queue') : t('No job in the render queue')}</p>
      : <ol className="deliver-jobs" data-test="deliver-jobs">
        {jobs.map((job, at) => {
          const told = progress.get(job.id);
          const going = progressOf(job, told);
          const encoder = told?.encoder ?? job.result?.encoder;
          const missingFonts = told?.missing_fonts ?? job.result?.missing_fonts;
          const flowError = told?.flow_error ?? job.result?.flow_error;
          const missingLuts = told?.missing_luts ?? job.result?.missing_luts;
          const message = told?.message ?? job.result?.message;
            const fallback = told?.fallback ?? job.result?.fallback;
            const explain = !fallback ? null : encoder?.endsWith('_videotoolbox') ? words.hint.studio.render.fallbackSystemMac
              : encoder?.endsWith('_mf') ? words.hint.studio.render.fallbackSystem
              : encoder?.startsWith('prores') ? words.hint.studio.render.fallback : t('Not the encoder that was asked for');
          // Of a job of clips: the folder of its films is its output (never the last film that it wrote), with the videos that it
          // writes and those that it has written, by their names.
          const ofClips = job.kind === 'timeline' && (job.settings as { mode?: unknown }).mode === 'clips';
          const output = ofClips ? job.output : job.result?.path ?? job.output;
          const films = ofClips ? job.files ?? [] : [];
          // While it renders, what its export tells; once it ended, what it came to.
          const written = ofClips ? (job.status === 'rendering' ? told?.written : job.result?.written) ?? [] : [];
          return <li key={job.id} className="deliver-job" data-job={job.id} data-status={job.status} data-editing={editing === job.id || undefined} data-dragged={dragged === job.id || undefined}
            draggable onDragStart={(event) => { setDragged(job.id); event.dataTransfer.effectAllowed = 'move'; event.dataTransfer.setData('text/plain', job.id); }}
            onDragEnd={() => setDragged(null)} data-studio-drop="" onDragOver={(event) => { if (dragged !== null && dragged !== job.id) { event.preventDefault(); event.dataTransfer.dropEffect = 'move'; } }}
            onDrop={(event) => { if (dragged !== null && dragged !== job.id) { event.preventDefault(); const box = event.currentTarget.getBoundingClientRect();
              const below = event.clientY >= box.top + box.height / 2;
              const rest = ids.filter(id => id !== dragged);
              rest.splice(rest.indexOf(job.id) + (below ? 1 : 0), 0, dragged);
              onReorder(rest); } setDragged(null); }}>
            <div className="deliver-job-head">
              <input type="checkbox" aria-label={`${t('Select job')} ${job.name}`} checked={ticked.has(job.id)} onChange={event => tick(job.id, event.target.checked)} data-test="deliver-job-tick" />
              <strong className="deliver-job-name" title={job.name}>{job.name}</strong>
              <span className="deliver-job-status" data-test="deliver-job-status">{job.status === 'queued' && queue?.run ? t(queue.run.includes(job.id) ? 'Waiting in this batch' : 'Not started') : t(STATUS_WORDS[job.status])}{job.status === 'queued' && !queue?.run?.includes(job.id) && following?.includes(job.id) && ' · ' + t('Next batch')}</span>
            </div>
            <p className="caption deliver-job-file" title={output}>
              {job.preset !== undefined && <span data-test="deliver-job-preset">{job.preset} · </span>}
              <span className="mono" data-test="deliver-job-output">{output === undefined ? '' : leafOf(output)}</span>
              {ofClips && films.length > 0 && <span data-test="deliver-job-files"> · {films.length} {films.length === 1 ? t('file') : t('files')}</span>}
            </p>
            {ofClips && (written.length > 0 || (films.length > 0 && job.status === 'queued')) && <details className="deliver-job-films" data-test="deliver-job-films">
              <summary className="caption">{written.length > 0 ? (() => {
                const countText = films.length > 0 ? `${written.length} / ${films.length}` : String(written.length);
                return words.label.studio.queueFilesWritten.replace('{n}', countText);
              })() : t('The files of each clip')}</summary>
              <ul>{(written.length > 0 ? written : films).map(file => <li key={file} className="caption mono" title={file}>{leafOf(file)}</li>)}</ul>
            </details>}
            {going !== null && <div className="deliver-job-progress" data-test="deliver-job-progress">
              <progress value={going.share} max={1} aria-label={`${t('Rendering')} ${job.name}`} />
              <span className="caption mono">
                {Math.round(going.share * 100)}%
                {(told?.stage === 'vivid_patch' || told?.stage === 'vivid_check') && <span> · {t(told.stage === 'vivid_patch' ? 'Writing HDR Vivid metadata' : 'Checking HDR Vivid metadata')}
                  {told.stage_total ? ' ' + Math.floor(100 * (told.stage_done ?? 0) / told.stage_total) + '%' : ''}</span>}
                {told?.stage === 'finishing' ? <span> · {words.hint.studio.edit.finishing}</span> : (told?.stage === 'super_scale' || told?.stage === 'stems') && <span> · {words.label.studio.videoAi[VIDEO_AI_STAGES[told.stage]]}</span>}
                {going.measuring ? ` · ${words.hint.studio.measurePass[told?.light_pass ? 'light' : 'audio']}` : going.fps > 0 ? ` · ${going.fps.toFixed(1)} fps` : ''}
                {told?.clips !== undefined && !going.measuring && ` · ${t('Clip')} ${told.clips.index} / ${told.clips.count}`}
                {going.left !== null && ` · ${t('Time left')} ${clockText(going.left)}`}
              </span>
            </div>}
            {!!missingFonts?.length && <p className="caption" data-tone="warn" role="status">
              {words.hint.studio.edit.font_fallback} {missingFonts.join(' · ')}
            </p>}
            {flowError && <p className="caption" data-tone="warn" role="status" title={flowError}>{words.hint.studio.edit.flow_fallback}</p>}
            {!!missingLuts?.length && <p className="caption" data-tone="warn" role="status">
              {colonAfter(t('The export skipped missing LUTs'))}{missingLuts.map(lut => lut.name).join(' · ')}
            </p>}
            {encoder !== undefined && <p className="caption" data-test="deliver-job-encoder">
              {colonAfter(words.label.studio.render.encoder)}<span className="mono">{encoder}</span>{fallback && <span data-test="deliver-job-fallback"> · {t('Not the encoder that was asked for')}</span>}
            </p>}
            {job.status !== 'failed' && (message || explain) && <p className="caption" data-test="deliver-job-message">
              {explain} {message && <span lang="en">{message}</span>}
            </p>}
            {job.status === 'done' && job.result !== undefined && <p className="caption mono" data-test="deliver-job-result">
              {words.label.studio.render.frames(job.result.frame, job.result.frames)}{typeof job.result.bytes === 'number' ? ` · ${writtenSize(job.result.bytes)}` : ''}
            </p>}
            {job.status === 'failed' && <p className="deliver-job-error" data-test="deliver-job-error">
              {job.result?.reason && Object.prototype.hasOwnProperty.call(REASON_WORDS, job.result.reason)
                ? t(REASON_WORDS[job.result.reason as Reason]) : t('The export could not be completed')}
              {(job.error || message) && <span lang="en"> · {job.error || message}</span>}
              {job.result?.path && <span className="mono"> · {job.result.path}</span>}
            </p>}
            <div className="deliver-job-actions" role="group" aria-label={job.name}>
              <button type="button" className="icon-btn" aria-label={`${t('Change job')} ${job.name}`} title={t('Change job')} disabled={job.status !== 'queued' || job.kind !== 'timeline'}
                onClick={() => onEdit(job)} data-test="deliver-job-edit"><Pencil size={13} /></button>
              <button type="button" className="icon-btn" aria-label={`${t('Render again')} ${job.name}`} title={t('Render again')} disabled={!jobEnded(job)}
                onClick={() => onRetry([job.id])} data-test="deliver-job-retry"><RotateCcw size={13} /></button>
              <button type="button" className="icon-btn" aria-label={`${reveal} ${job.name}`} title={reveal} disabled={output === undefined}
                onClick={() => onReveal(job)} data-test="deliver-job-reveal"><FolderOpen size={13} /></button>
              <button type="button" className="icon-btn" aria-label={`${t('Move up')} ${job.name}`} title={t('Move up')} disabled={at === 0}
                onClick={() => onReorder(movedBy(ids, job.id, -1))} data-test="deliver-job-up"><ChevronUp size={13} /></button>
              <button type="button" className="icon-btn" aria-label={`${t('Move down')} ${job.name}`} title={t('Move down')} disabled={at === jobs.length - 1}
                onClick={() => onReorder(movedBy(ids, job.id, 1))} data-test="deliver-job-down"><ChevronDown size={13} /></button>
              <button type="button" className="icon-btn" aria-label={`${t('Remove')} ${job.name}`} title={t('Remove')} disabled={job.status === 'rendering'}
                onClick={() => { if (window.confirm(t('Remove') + ' · ' + job.name + '?')) onRemove([job.id]); }} data-test="deliver-job-remove"><Trash2 size={13} /></button>
            </div>
          </li>;
        })}
      </ol>}
  </section>;
}

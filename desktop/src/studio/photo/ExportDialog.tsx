import { useId, useState, useSyncExternalStore } from 'react';
import { FolderOpen, X } from 'lucide-react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import { onMac } from '../../app/system';
import type { Media, Photo } from '../engine';
import {
  choicesProblem, exportAsked, failuresByReason, FORMAT_NAMES, keepChoices, keptChoices, LONGEST_SUFFIX, MOST_SIDE, NAME_TOKENS, PHOTO_FORMATS,
  PHOTO_SPACES, SIZE_MODES, SPACE_NAMES, type ExportChoices, type PhotoExportJob, type PhotoExports, type SizeMode,
} from './exports';

/** The photos that the dialog can export: those chosen, or those of the album shown (all the project's in All Photos). */
export interface ExportSets { chosen: readonly Photo[]; album: readonly Photo[]; inAlbum: boolean }

/**
 * The dialog of an export of photos (PROTOCOL.md, "Exporting photos"), as Lightroom's Export dialog and the Deliver of a still have
 * it: which photos, their format, quality and bit depth, the space of their colours, their size, whether the location is left out,
 * and how their files are named. It offers everything that `photo.export` takes; the folder is chosen after it, in the dialog of
 * the system. What it chose is kept for the next time. A refusal of the engine is said in it, and it stays open.
 */
export function ExportDialog({ sets, exports, session, language, onClose }: {
  sets: ExportSets;
  exports: PhotoExports;
  session: number;
  language: string;
  onClose: () => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage.export;
  const said = words.hint.studio.photoPage.export;
  const id = useId();
  const [choices, setChoices] = useState<ExportChoices>(() => keptChoices());
  const [which, setWhich] = useState<'chosen' | 'album'>(sets.chosen.length > 0 ? 'chosen' : 'album');
  const [refusal, setRefusal] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  const photos = which === 'chosen' && sets.chosen.length > 0 ? sets.chosen : sets.album;
  const problem = choicesProblem(choices);
  const set = (change: Partial<ExportChoices>) => { setChoices(old => ({ ...old, ...change })); setRefusal(null); };
  const number = (text: string) => (text.trim() === '' ? Number.NaN : Number(text.normalize('NFKC').trim().replace('−', '-').replace(/[,。、]/g, '.')));
  const insert = (token: string) => set({ name: `${choices.name}{${token}}` });
  const start = async () => {
    if (problem !== null || photos.length === 0) return;
    keepChoices(choices);
    setAsking(true);
    const started = await exports.start(exportAsked(photos.map(photo => photo.id), choices, language), session);
    setAsking(false);
    if (started.kind === 'started') onClose();
    else if (started.kind === 'refused') {
      const reason = started.reason;
      setRefusal(reason === 'name' ? said.name : reason === 'size' ? said.size : reason === 'quality' ? said.qualityRange
        : reason === 'busy' ? said.busy : reason === 'folder' ? said.folder : reason === 'missing' ? said.missing : started.message);
    }
  };
  return <Sheet title={labels.title} wide onClose={onClose} foot={<>
    <button type="button" className="btn" onClick={onClose} data-first>{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={problem !== null || photos.length === 0 || asking} onClick={() => void start()}
      data-test="export-confirm">{labels.confirm}</button>
  </>}>
    <div className="photo-export" data-test="export-dialog">
      <p className="caption">{said.about}</p>
      <fieldset className="photo-export-group">
        <legend>{labels.which}</legend>
        {sets.chosen.length > 0 && <label><input type="radio" name={`${id}-which`} checked={which === 'chosen'} onChange={() => setWhich('chosen')}
          data-test="export-which-chosen" />{labels.chosen}<span className="photo-export-count mono">{sets.chosen.length}</span></label>}
        <label><input type="radio" name={`${id}-which`} checked={which === 'album' || sets.chosen.length === 0} onChange={() => setWhich('album')}
          data-test="export-which-album" />{sets.inAlbum ? labels.album : labels.all}<span className="photo-export-count mono">{sets.album.length}</span></label>
      </fieldset>
      <fieldset className="photo-export-group">
        <legend>{labels.format}</legend>
        <div className="photo-export-row">
          <label htmlFor={`${id}-format`}>{labels.format}</label>
          <select id={`${id}-format`} value={choices.format} onChange={event => set({ format: event.target.value as ExportChoices['format'] })}
            data-test="export-format">
            {PHOTO_FORMATS.map(format => <option key={format} value={format}>{FORMAT_NAMES[format]}</option>)}
          </select>
        </div>
        {choices.format === 'jpeg' && <div className="photo-export-row">
          <label htmlFor={`${id}-quality`}>{labels.quality}</label>
          <input id={`${id}-quality-range`} type="range" min={1} max={100} step={1} value={Number.isFinite(choices.quality) ? choices.quality : 90}
            aria-label={labels.quality} onChange={event => set({ quality: Number(event.target.value) })} data-test="export-quality-range" />
          <input id={`${id}-quality`} className="field photo-export-number" type="number" min={1} max={100} step={1}
            value={Number.isFinite(choices.quality) ? choices.quality : ''} aria-invalid={problem === 'quality' || undefined}
            aria-describedby={`${id}-quality-said`} onChange={event => set({ quality: number(event.target.value) })} data-test="export-quality" />
        </div>}
        {choices.format === 'jpeg' && <p id={`${id}-quality-said`} className="caption" data-test="export-quality-said">
          {problem === 'quality' ? said.qualityRange : said.quality}</p>}
        <div className="photo-export-row">
          <label htmlFor={`${id}-bits`}>{labels.bits}</label>
          <select id={`${id}-bits`} value={choices.format === 'jpeg' ? 8 : choices.bits} disabled={choices.format === 'jpeg'}
            onChange={event => set({ bits: Number(event.target.value) === 16 ? 16 : 8 })} data-test="export-bits">
            {[8, 16].map(bits => <option key={bits} value={bits}>{words.label.studio.bits(bits)}</option>)}
          </select>
        </div>
        <div className="photo-export-row">
          <label htmlFor={`${id}-space`}>{labels.space}</label>
          <select id={`${id}-space`} value={choices.space} onChange={event => set({ space: event.target.value as ExportChoices['space'] })}
            data-test="export-space">
            {PHOTO_SPACES.map(space => <option key={space} value={space}>{SPACE_NAMES[space]}</option>)}
          </select>
        </div>
      </fieldset>
      <fieldset className="photo-export-group">
        <legend>{labels.size}</legend>
        <div className="photo-export-row">
          <label htmlFor={`${id}-mode`}>{labels.size}</label>
          <select id={`${id}-mode`} value={choices.mode} onChange={event => set({ mode: event.target.value as SizeMode })} data-test="export-size-mode">
            {SIZE_MODES.map(mode => <option key={mode} value={mode}>{labels.sizes[mode]}</option>)}
          </select>
        </div>
        {(choices.mode === 'long_edge' || choices.mode === 'short_edge') && <div className="photo-export-row">
          <label htmlFor={`${id}-pixels`}>{labels.pixels}</label>
          <input id={`${id}-pixels`} className="field photo-export-number" type="number" min={1} max={MOST_SIDE} step={1}
            value={Number.isFinite(choices.pixels) ? choices.pixels : ''} aria-invalid={problem === 'size' || undefined}
            onChange={event => set({ pixels: number(event.target.value) })} data-test="export-pixels" />
        </div>}
        {choices.mode === 'fit' && <div className="photo-export-row">
          <label htmlFor={`${id}-width`}>{labels.width}</label>
          <input id={`${id}-width`} className="field photo-export-number" type="number" min={1} max={MOST_SIDE} step={1}
            value={Number.isFinite(choices.width) ? choices.width : ''} aria-invalid={problem === 'size' || undefined}
            onChange={event => set({ width: number(event.target.value) })} data-test="export-width" />
          <label htmlFor={`${id}-height`}>{labels.height}</label>
          <input id={`${id}-height`} className="field photo-export-number" type="number" min={1} max={MOST_SIDE} step={1}
            value={Number.isFinite(choices.height) ? choices.height : ''} aria-invalid={problem === 'size' || undefined}
            onChange={event => set({ height: number(event.target.value) })} data-test="export-height" />
        </div>}
        {choices.mode === 'percent' && <div className="photo-export-row">
          <label htmlFor={`${id}-percent`}>{labels.percent}</label>
          <input id={`${id}-percent`} className="field photo-export-number" type="number" min={1} max={1000} step={1}
            value={Number.isFinite(choices.percent) ? choices.percent : ''} aria-invalid={problem === 'size' || undefined}
            onChange={event => set({ percent: number(event.target.value) })} data-test="export-percent" />
        </div>}
        {problem === 'size' && <p className="caption" role="alert" data-test="export-size-said">{said.size}</p>}
        <label className="photo-export-check"><input type="checkbox" checked={choices.enlarge} disabled={choices.mode === 'original'}
          onChange={event => set({ enlarge: event.target.checked })} data-test="export-enlarge" />{labels.enlarge}</label>
      </fieldset>
      <fieldset className="photo-export-group">
        <legend>{labels.metadata}</legend>
        <label className="photo-export-check"><input type="checkbox" checked={choices.strip_gps}
          onChange={event => set({ strip_gps: event.target.checked })} data-test="export-strip-gps" />{labels.stripGps}</label>
        {/* Mark as retouched (spec of 2026-11-27 §13.6.6): the XMP says how each version was made, off unless ticked. */}
        <label className="photo-export-check"><input type="checkbox" checked={choices.retouched_flag} aria-describedby={`${id}-retouched-said`}
          onChange={event => set({ retouched_flag: event.target.checked })} data-test="export-retouched" />
          {words.label.studio.photoBeauty['Mark as retouched']}</label>
        <p id={`${id}-retouched-said`} className="caption" data-test="export-retouched-said">
          {words.hint.studio.photoBeauty['The file says in its XMP that the photo was retouched, by hand or with generative AI.']}</p>
      </fieldset>
      <fieldset className="photo-export-group">
        <legend>{labels.names}</legend>
        <div className="photo-export-row">
          <label htmlFor={`${id}-pattern`}>{labels.pattern}</label>
          <input id={`${id}-pattern`} className="field photo-export-text mono" type="text" value={choices.name} spellCheck={false} autoComplete="off"
            aria-invalid={problem === 'name' || undefined} aria-describedby={`${id}-pattern-said`}
            onChange={event => set({ name: event.target.value })} data-test="export-pattern" />
        </div>
        <div className="photo-export-tokens" role="group" aria-label={labels.insert}>
          {NAME_TOKENS.map(token => <button key={token} type="button" className="btn btn-quiet" title={`{${token}}`}
            onClick={() => insert(token)} data-test={`export-token-${token}`}>{labels.tokens[token]}</button>)}
        </div>
        <p id={`${id}-pattern-said`} className="caption" data-test="export-pattern-said">{problem === 'name' ? said.name : said.pattern}</p>
        <div className="photo-export-row">
          <label htmlFor={`${id}-suffix`}>{labels.suffix}</label>
          <input id={`${id}-suffix`} className="field photo-export-text mono" type="text" value={choices.suffix} maxLength={LONGEST_SUFFIX * 2}
            spellCheck={false} autoComplete="off" aria-invalid={problem === 'name' || undefined}
            onChange={event => set({ suffix: event.target.value })} data-test="export-suffix" />
        </div>
        <label className="photo-export-check"><input type="checkbox" checked={choices.overwrite}
          onChange={event => set({ overwrite: event.target.checked })} data-test="export-overwrite" />{labels.overwrite}</label>
      </fieldset>
      {refusal !== null && <p className="caption photo-export-refusal" role="alert" data-test="export-refusal">{refusal}</p>}
    </div>
  </Sheet>;
}

/**
 * How the export of photos of the page goes, in the bar of the page: how many are done of how many and how much of the one being
 * written, with Cancel; once it has ended, how many were written and how many were not, the folder shown, and a summary of why
 * those that were not written were not, by reason.
 */
export function PhotoExportStatus({ exports, mediaById, photos }: {
  exports: PhotoExports;
  mediaById: ReadonlyMap<string, Media>;
  photos: readonly Photo[];
}) {
  const { job } = useSyncExternalStore(exports.subscribe, exports.getSnapshot, exports.getSnapshot);
  const [details, setDetails] = useState(false);
  const [unrevealed, setUnrevealed] = useState(false);
  const words = useWords();
  if (job === null) return null;
  return <ExportStatus job={job} details={details} unrevealed={unrevealed} names={nameOf(mediaById, photos)} onDetails={setDetails}
    onCancel={() => void exports.cancel()}
    onReveal={() => void exports.reveal().then(shown => setUnrevealed(!shown), () => setUnrevealed(true))}
    onDismiss={() => { setDetails(false); setUnrevealed(false); exports.dismiss(); }} close={words.label.close} />;
}

/** The name of a photo as the summary says it: the name of its file, or its id where it is gone. */
function nameOf(mediaById: ReadonlyMap<string, Media>, photos: readonly Photo[]): (photo: string) => string {
  const byId = new Map(photos.map(photo => [photo.id, photo]));
  return (photo) => {
    const found = byId.get(photo);
    return (found === undefined ? undefined : mediaById.get(found.media)?.name) ?? photo;
  };
}

function ExportStatus({ job, details, unrevealed, names, onDetails, onCancel, onReveal, onDismiss, close }: {
  job: PhotoExportJob; details: boolean; unrevealed: boolean; names: (photo: string) => string;
  onDetails: (open: boolean) => void; onCancel: () => void; onReveal: () => void; onDismiss: () => void; close: string;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage.export;
  const said = words.hint.studio.photoPage.export;
  const cancellationFailure = useWords().label.studio.cancelNotSent;
  const going = job.state === 'running' || job.state === 'cancelling';
  const part = job.total > 0 ? Math.min(1, (job.done + job.part) / job.total) : 0;
  const state = job.state === 'cancelling' ? labels.cancelling : job.state === 'running' ? labels.exporting : labels[job.state];
  const written = job.files.filter(file => !('error' in file)).length;
  const failures = failuresByReason(job.files);
  const notWritten = failures.reduce((count, group) => count + group.photos.length, 0);
  return <div className="photo-export-status" role="group" aria-label={labels.exporting} data-state={job.state} data-test="export-status">
    <span className="sr-only" role="status">{going ? state : `${state} ${labels.written} ${written}`}</span>
    <strong>{state}</strong>
    {going && <>
      <span className="render-bar photo-export-bar" role="progressbar" aria-label={labels.exporting} aria-valuemin={0} aria-valuemax={100}
        aria-valuenow={Math.round(part * 100)} data-test="export-bar"><span style={{ width: `${(part * 100).toFixed(1)}%` }} /></span>
      <span className="mono caption" data-test="export-numbers">{job.done} / {job.total}</span>
      <button type="button" className="btn btn-quiet" disabled={job.state === 'cancelling'} onClick={onCancel} data-test="export-cancel">
        {words.label.cancel}</button>
    </>}
    {!going && <>
      <span className="caption" data-test="export-written">{labels.written} {written}</span>
      {job.message && <span role="alert">{job.state === 'running' && cancellationFailure + ' · '}{job.message}</span>}
    {notWritten > 0 && <span className="caption photo-export-failed" data-test="export-not-written">{labels.notWritten} {notWritten}</span>}
      {job.files.length > 0 && <button type="button" className="btn btn-quiet" onClick={() => onDetails(true)} data-test="export-details">{labels.details}</button>}
      {written > 0 && <button type="button" className="btn btn-quiet" onClick={onReveal} data-test="export-reveal">
        <FolderOpen size={14} aria-hidden="true" />{onMac() ? labels.revealMac : labels.reveal}</button>}
      {unrevealed && job.folder !== null && <span className="caption" lang="en">{job.folder}</span>}
      <button type="button" className="icon-btn" onClick={onDismiss} aria-label={close} title={close} data-test="export-dismiss"><X size={14} /></button>
    </>}
    {details && <Sheet title={labels.summaryTitle} onClose={() => onDetails(false)} foot={
      <button type="button" className="btn" onClick={() => onDetails(false)} data-first>{close}</button>}>
      <p data-test="export-summary-said">{notWritten === 0 ? said.allWritten : said.someFailed}</p>
      {job.folder !== null && <p className="caption mono" lang="en" data-test="export-summary-folder">{job.folder}</p>}
      <dl className="photo-facts" data-test="export-summary">
        <div><dt>{labels.written}</dt><dd data-test="export-summary-written">{written}</dd></div>
        {failures.map(group => <div key={group.reason} data-reason={group.reason} data-test="export-failure">
          <dt>{labels.reasons[group.reason]} <span className="mono">{group.photos.length}</span></dt>
          <dd>{group.photos.map(names).join(', ')}</dd>
        </div>)}
      </dl>
    </Sheet>}
  </div>;
}

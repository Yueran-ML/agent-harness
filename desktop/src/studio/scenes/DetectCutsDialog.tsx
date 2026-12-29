import { useMemo, useState } from 'react';
import { Sheet } from '../../app/Sheet';
import { SCENE_METHODS } from '../../messages/scenes';
import type { AiWindowProps } from '../ai/context';
import type { SceneMethod } from '../videoAiEngine';
import {
  clipsToCut, DEFAULT_THRESHOLD, detectCutsJob, detectedOf, givenRange, pictureTracks, tracksOnAtFirst, typedThreshold,
} from './model';
import { JobEnded, JobProgress, ModelNote } from './SceneParts';
import { SCENE_MODEL, useAskedJob, useModelInstalled } from './useScene';
import { useWords } from '../../app/locale';
import { counted, useSceneWords } from './words';
import './scenes.css';

/**
 * What the windows of the AI tools give the dialog of Detect Scene Cuts: the timeline whose clips are cut (media kept for the props'
 * shape), and the In to Out of the timeline where the page gave it (`from` in it, `to` the frame after its last).
 */
export type DetectCutsDialogProps = AiWindowProps & { media?: string; timeline?: string; from?: number; to?: number };

/** The methods offered, the model's first. */
const METHODS: readonly SceneMethod[] = ['model', 'classic'];

/**
 * The dialog of Detect Scene Cuts (Timeline > Detect Scene Cuts of the Edit page, Timeline Actions of the Cut page; Reference Manual 20,
 * p. 458; spec of the video AI round, §13.1, §17.6): how likely a cut must be (the threshold, 0.5 at first), the method (TransNetV2,
 * which falls back to the classic method where it is not installed, or the classic method), the tracks of picture whose clips are cut
 * (the Auto Track Selector of each: those not locked at first; a locked one is left as it is), and In to Out only where the page gave
 * the In and Out points. Detect asks the job `detect_cuts`, which cuts every clip at the frames where a new shot begins, as one step;
 * the dialog then shows its progress, with Cancel, and how many cuts it made.
 */
export function DetectCutsDialog({ ctx, onClose, timeline, from, to }: DetectCutsDialogProps) {
  const words = useSceneWords();
  const badThreshold = useWords().label.studio.sceneThresholdRange;
  const { labels, hints, jobLabels } = words;
  const shown = timeline === undefined ? null : ctx.project.timelines.find(each => each.id === timeline) ?? null;
  const tracks = useMemo(() => (shown === null ? [] : pictureTracks(ctx.project, shown)), [ctx.project, shown]);
  const [chosen, setChosen] = useState<ReadonlySet<string>>(() => new Set(tracksOnAtFirst(tracks)));
  const [threshold, setThreshold] = useState(String(DEFAULT_THRESHOLD));
  const [method, setMethod] = useState<SceneMethod>('model');
  const range = givenRange(from, to);
  const [inOut, setInOut] = useState(range !== null);
  const installed = useModelInstalled(ctx, SCENE_MODEL);
  const job = useAskedJob(ctx);
  const value = typedThreshold(threshold);
  const cuttable = clipsToCut(tracks, chosen);
  const anyToCut = tracks.some(track => !track.locked && track.clips > 0);
  const openModels = () => ctx.openSettings('ai', 'transnetv2');
  const ended = !job.running && job.job !== null && job.job.outcome !== null ? job.job : null;
  const made = ended !== null && ended.outcome === 'done' ? detectedOf(ended.result) : null;

  const toggle = (track: string, on: boolean) => setChosen((old) => {
    const next = new Set(old);
    if (on) next.add(track);
    else next.delete(track);
    return next;
  });
  const detect = () => {
    if (shown === null || value === null || cuttable === 0 || job.running) return;
    void job.ask(detectCutsJob(shown.id, {
      tracks: tracks.filter(track => chosen.has(track.id) && !track.locked).map(track => track.id),
      threshold: value, method, range: inOut ? range : null,
    }));
  };

  const foot = job.running ? <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="detect-cuts-close">{words.close}</button>
    <button type="button" className="btn" disabled={job.id === null || job.job?.cancelling === true} onClick={job.cancel} data-test="detect-cuts-stop">
      {words.cancel}
    </button>
  </> : <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="detect-cuts-cancel">{ended === null ? words.cancel : words.close}</button>
    <button type="button" className="btn btn-main" disabled={shown === null || value === null || cuttable === 0} onClick={detect}
      data-test="detect-cuts-detect">{labels.Detect}</button>
  </>;

  return <Sheet title={jobLabels['Detect Scene Cuts']} onClose={onClose} foot={foot}>
    <div className="detect-cuts" data-timeline={timeline} data-test="detect-cuts-dialog">
      {shown === null ? <p className="scene-note scene-note-problem" role="alert" data-test="detect-cuts-no-timeline">
        {hints['This timeline is not in the project.']}</p>
        : job.running ? <JobProgress job={job.job} words={words} test="detect-cuts-job" /> : <>
          {made !== null && <p className="scene-note" role="status" data-test="detect-cuts-made">
            {made.cuts === 0 ? hints['No cuts were made.'] : counted(hints['{n} cuts were made.'], made.cuts)}
            {made.unread > 0 && ` ${hints['The files of some media could not be read, so their clips were left as they are.']}`}
          </p>}
          {ended !== null && <JobEnded job={ended} words={words} onDownload={openModels} test="detect-cuts-job" />}
          {!anyToCut && <p className="scene-note scene-note-problem" role="alert" data-test="detect-cuts-nothing">
            {hints['This timeline has no video clips to cut.']}</p>}
          {method === 'model' && <ModelNote installed={installed} words={words} onDownload={openModels} test="detect-cuts" />}
          <p className="caption">{hints['Each clip of the selected tracks is cut where a new shot begins, at the frames whose probability of a cut is the threshold or more.']}</p>
          <div className="detect-cuts-row">
            <label className="setting-name" htmlFor="detect-cuts-threshold">{labels.Threshold}</label>
            <div className="detect-cuts-threshold">
              <input type="range" min={0} max={1} step={0.01} value={value ?? DEFAULT_THRESHOLD} aria-label={labels.Threshold}
                onChange={event => setThreshold(event.target.value)} data-test="detect-cuts-threshold-slider" />
              <input id="detect-cuts-threshold" className="field" type="number" min={0} max={1} step={0.01} value={threshold}
                aria-invalid={value === null} aria-describedby={value === null ? 'threshold-invalid' : undefined}
                style={value === null ? { borderColor: 'var(--bad)' } : undefined} onChange={event => setThreshold(event.target.value)} data-test="detect-cuts-threshold" />
              {value === null && <span className="caption" role="alert" id="threshold-invalid">{badThreshold}</span>}
            </div>
          </div>
          <div className="detect-cuts-row">
            <label className="setting-name" htmlFor="detect-cuts-method">{labels.Method}</label>
            <select id="detect-cuts-method" className="field" value={method} onChange={event => setMethod(event.target.value === 'classic' ? 'classic' : 'model')}
              data-test="detect-cuts-method">
              {METHODS.map(each => <option key={each} value={each}>{labels[SCENE_METHODS[each]]}</option>)}
            </select>
          </div>
          <div className="detect-cuts-row">
            <span className="setting-name">{labels['Auto Track Selector']}</span>
            <ul className="detect-cuts-tracks" data-test="detect-cuts-tracks">
              {tracks.map(track => <li key={track.id} className="detect-cuts-track-item">
                <label className="detect-cuts-track">
                  <input type="checkbox" checked={chosen.has(track.id) && !track.locked} disabled={track.locked}
                    onChange={event => toggle(track.id, event.target.checked)} data-track={track.id} data-test="detect-cuts-track" />
                  <span>{track.name}</span>
                </label>
                {track.locked && <span className="caption" data-test="detect-cuts-locked">{labels.Locked}</span>}
              </li>)}
            </ul>
          </div>
          {anyToCut && cuttable === 0 && <p className="scene-note scene-note-problem" role="alert" data-test="detect-cuts-no-track">
            {hints['Choose at least one video track.']}</p>}
          {tracks.some(track => track.locked) && <p className="caption" data-test="detect-cuts-locked-note">{hints['Clips on locked tracks are left as they are.']}</p>}
          <label className="detect-cuts-track" data-test="detect-cuts-row-in-out">
            <input type="checkbox" checked={inOut && range !== null} disabled={range === null} onChange={event => setInOut(event.target.checked)}
              data-test="detect-cuts-in-out" />
            <span>{labels['Between In and Out only']}</span>
          </label>
          {range === null && <p className="caption" data-test="detect-cuts-whole">{hints['The timeline has no In and Out points, so the whole timeline is used.']}</p>}
        </>}
    </div>
  </Sheet>;
}

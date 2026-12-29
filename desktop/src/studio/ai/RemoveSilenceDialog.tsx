import { pageState, usePageState } from '../pageState';
import { useState } from 'react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import { JobState, MissingModels, SpeechRow } from '../subtitles/SubtitlesDialog';
import {
  currentTranscript, mediaOfClips, NEEDS_VAD, removeSilenceJob, SILENCE_BOUNDS, SILENCE_DEFAULTS, soundClips, timelineOf, typedNumber,
  unmetNeeds, useModels, useSpeechJob, type SilenceBy,
} from './actions/speech';
import type { AiWindowProps } from './context';
import '../settings/settings.css';

/** A field of milliseconds or decibels of the dialog. */
function NumberField({ id, value, bounds, step, disabled, onChange, test }: {
  id: string; value: string; bounds: readonly [number, number]; step: number; disabled?: boolean; onChange: (value: string) => void; test: string;
}) {
  const invalid = !disabled && typedNumber(value, bounds, step >= 1) === null;
  return <input id={id} className="field project-nits" type="number" min={bounds[0]} max={bounds[1]} step={step} value={value} disabled={disabled}
    aria-invalid={invalid} onChange={event => onChange(event.target.value)} data-test={test} />;
}

/**
 * Remove Silence of IntelliCut (Reference Manual 20, pp. 3791–3792; spec of 2026-11-28 §12.7, D36), on the clips of sound chosen
 * on the timeline: silence is found by the level of the sound (below Threshold) or where no one speaks; Pre Head and Post Tail keep
 * that much of each silence beside the sound; Minimum to Strip leaves the shorter silences; Fade Head and Tail fades each piece
 * left in and out over them. The silences are cut out of the clips, which leaves gaps ("non-destructively": every piece can be
 * trimmed back), unless Ripple, which is off as the manual's Remove Silence leaves them, closes them. Remove asks the job
 * `remove_silence`, one step that one undo takes back; the dialog shows its progress and closes when it is done. Where silence is
 * found by speech in clips whose media has no transcript, the model that finds speech is needed, and the dialog says where it is
 * missing.
 */
export function RemoveSilenceDialog({ ctx, onClose, timeline, clips }: AiWindowProps & {
  timeline?: string;
  /** The selected clips on the timeline. */
  clips?: string[];
  media?: string[];
  track?: string;
}) {
  const words = useWords();
  const labels = words.label.studio.subtitles;
  const said = words.hint.studio.subtitles;
  const shown = timelineOf(ctx.project, timeline);
  const targets = soundClips(shown, clips ?? []);
  const saved = pageState(ctx.bridge, ctx.session, 'remove-silence', timeline);
  const [empty, setEmpty] = useState(false);
  const [by, setBy] = usePageState<SilenceBy>(saved, 'by', SILENCE_DEFAULTS.by);
  const [threshold, setThreshold] = usePageState(saved, 'thresholdDb', String(SILENCE_DEFAULTS.thresholdDb));
  const [preHead, setPreHead] = usePageState(saved, 'preHeadMs', String(SILENCE_DEFAULTS.preHeadMs));
  const [postTail, setPostTail] = usePageState(saved, 'postTailMs', String(SILENCE_DEFAULTS.postTailMs));
  const [minimum, setMinimum] = usePageState(saved, 'minimumMs', String(SILENCE_DEFAULTS.minimumMs));
  const [fades, setFades] = usePageState(saved, 'fades', SILENCE_DEFAULTS.fades);
  const [ripple, setRipple] = usePageState(saved, 'ripple', SILENCE_DEFAULTS.ripple);
  const listed = useModels(ctx);
  const reset = () => {
    setEmpty(false);
    setBy(SILENCE_DEFAULTS.by);
    setThreshold(String(SILENCE_DEFAULTS.thresholdDb));
    setPreHead(String(SILENCE_DEFAULTS.preHeadMs));
    setPostTail(String(SILENCE_DEFAULTS.postTailMs));
    setMinimum(String(SILENCE_DEFAULTS.minimumMs));
    setFades(SILENCE_DEFAULTS.fades);
    setRipple(SILENCE_DEFAULTS.ripple);
  };
  const job = useSpeechJob(ctx, (ended) => { if (ended.outcome === 'done') { if (ended.result?.removed === 0) setEmpty(true); else onClose(); } });
  const thresholdDb = typedNumber(threshold, SILENCE_BOUNDS.thresholdDb, false);
  const preHeadMs = typedNumber(preHead, SILENCE_BOUNDS.preHeadMs);
  const postTailMs = typedNumber(postTail, SILENCE_BOUNDS.postTailMs);
  const minimumMs = typedNumber(minimum, SILENCE_BOUNDS.minimumMs);
  const valid = shown !== null && targets.length > 0 && (by === 'speech' || thresholdDb !== null) && preHeadMs !== null && postTailMs !== null
    && minimumMs !== null;
  const needs = by === 'speech' && mediaOfClips(ctx.project, targets).some(each => currentTranscript(each) === null) ? [NEEDS_VAD] : [];
  const ended = !job.running && job.job !== null && job.job.outcome !== 'done' ? job.job : null;
  const openModels = (id?: string) => ctx.openSettings('ai', id);

  const remove = () => {
    if (shown === null || targets.length === 0 || preHeadMs === null || postTailMs === null || minimumMs === null || job.running) return;
    if (by === 'level' && thresholdDb === null) return;
    setEmpty(false);
    void job.ask(removeSilenceJob(shown.id, targets.map(clip => clip.id), {
      by, thresholdDb: thresholdDb ?? SILENCE_DEFAULTS.thresholdDb, preHeadMs, postTailMs, minimumMs, fades, ripple,
    }));
  };

  return <Sheet title={words.label.studio.videoAi['Remove Silence']} onClose={onClose} foot={!job.running ? <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="remove-silence-cancel">{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={unmetNeeds(listed, needs).length > 0 || !valid} onClick={remove} data-test="remove-silence-remove">{labels.Remove}</button>
  </> : <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="remove-silence-close">{words.label.close}</button>
    <button type="button" className="btn" disabled={job.id === null || job.job?.cancelling === true} onClick={job.cancel}
      data-test="remove-silence-stop">{words.label.cancel}</button>
  </>}>
    <div className="project-settings-panel" data-test="remove-silence-dialog">
      {empty && <p role="status">{words.hint.studio.videoAi['No silence met the current settings.']}</p>}
      {job.running ? <JobState job={job.job} onDownload={openModels} /> : <>
        {ended !== null && <JobState job={ended} onDownload={openModels} />}
        {targets.length === 0 && <p className="project-settings-problem" role="alert" data-test="remove-silence-no-clips">
          {said['Choose one or more clips of sound on the timeline.']}</p>}
        <MissingModels listed={listed} needs={needs} onDownload={openModels} />
        <button type="button" className="btn" onClick={reset} data-test="remove-silence-reset">{labels['Reset to defaults']}</button>
        <SpeechRow label={labels.Clips} test="clips"><span data-test="remove-silence-count">{targets.length}</span></SpeechRow>
        <SpeechRow label={labels['Find silence by']} test="by">
          <div role="radiogroup" aria-label={labels['Find silence by']}>
            {(['level', 'speech'] as const).map(each => <label key={each} className="project-check">
              <input type="radio" name="remove-silence-by" value={each} checked={by === each} onChange={() => setBy(each)} data-test={`remove-silence-by-${each}`} />
              <span>{each === 'level' ? labels['Sound level'] : labels.Speech}</span>
            </label>)}
          </div>
        </SpeechRow>
        <SpeechRow label={labels.Threshold} htmlFor="remove-silence-threshold" test="threshold">
          <NumberField id="remove-silence-threshold" value={threshold} bounds={SILENCE_BOUNDS.thresholdDb} step={0.1} disabled={by === 'speech'}
            onChange={setThreshold} test="remove-silence-threshold" />
          <span className="caption">dB</span>
        </SpeechRow>
        {by === 'speech' && <p className="caption project-setting-hint">{said['By speech, silence is wherever no one speaks, and the threshold is not used.']}</p>}
        <SpeechRow label={labels['Pre Head']} htmlFor="remove-silence-pre-head" test="pre-head">
          <NumberField id="remove-silence-pre-head" value={preHead} bounds={SILENCE_BOUNDS.preHeadMs} step={1} onChange={setPreHead} test="remove-silence-pre-head" />
          <span className="caption">ms</span>
        </SpeechRow>
        <SpeechRow label={labels['Post Tail']} htmlFor="remove-silence-post-tail" test="post-tail">
          <NumberField id="remove-silence-post-tail" value={postTail} bounds={SILENCE_BOUNDS.postTailMs} step={1} onChange={setPostTail} test="remove-silence-post-tail" />
          <span className="caption">ms</span>
        </SpeechRow>
        <SpeechRow label={labels['Minimum to Strip']} htmlFor="remove-silence-minimum" test="minimum">
          <NumberField id="remove-silence-minimum" value={minimum} bounds={SILENCE_BOUNDS.minimumMs} step={1} onChange={setMinimum} test="remove-silence-minimum" />
          <span className="caption">ms</span>
        </SpeechRow>
        <label className="project-setting project-check" data-test="speech-row-fades">
          <input type="checkbox" checked={fades} onChange={event => setFades(event.target.checked)} data-test="remove-silence-fades" />
          <span>{labels['Fade Head and Tail']}</span>
        </label>
        <label className="project-setting project-check" data-test="speech-row-ripple">
          <input type="checkbox" checked={ripple} onChange={event => setRipple(event.target.checked)} data-test="remove-silence-ripple" />
          <span>{labels.Ripple}</span>
        </label>
        <p className="caption">{said['The silences are cut out of the selected clips and leave gaps, which Ripple closes. Every piece can be trimmed back.']}</p>
      </>}
    </div>
  </Sheet>;
}

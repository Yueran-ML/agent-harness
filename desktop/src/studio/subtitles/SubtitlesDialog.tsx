import { useState, type ReactNode } from 'react';
import { ModelSetup } from '../ai/ModelSetup';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { AiModels } from '../photoEngine';
import {
  givenRange, languageNames, languagesWith, missingTranscripts, NEEDS_ASR, NEEDS_VAD, needTitles, pageLocale, SUBTITLE_BOUNDS,
  subtitlesJob, subtitleSetupOf, timelineOf, typedNumber, unmetNeeds, useModels, useSpeechJob, type ModelNeed,
} from '../ai/actions/speech';
import type { AiWindowProps } from '../ai/context';
import { jobStageLabel, outcomeLabel, reasonHint, timeLeft } from '../ai/reasons';
import type { VideoJob } from '../ai/useVideoJobs';
import '../settings/settings.css';

/** A row of a dialog of speech: its name, and what sets it, as the rows of the Project Settings are laid out. */
export function SpeechRow({ label, htmlFor, children, test }: { label: string; htmlFor?: string; children: ReactNode; test: string }) {
  return <div className="project-setting" data-test={`speech-row-${test}`}>
    {htmlFor ? <label className="setting-name" htmlFor={htmlFor}>{label}</label> : <span className="setting-name">{label}</span>}
    <div className="project-setting-value">{children}</div>
  </div>;
}

/**
 * The models that the feature of a window needs and that are not installed, said above its controls with Download, which opens
 * the AI models panel (spec of 2026-11-28 §17.2). Each need is one line: the models of each of its choices, the choices joined by
 * "or". Nothing where every need is met, or where the engine has not said yet what is installed.
 */
export function MissingModels({ listed, needs, onDownload }: { listed: AiModels | null; needs: readonly ModelNeed[]; onDownload: (id?: string) => void }) {
  const words = useWords();
  const labels = words.label.studio.subtitles;
  const unmet = unmetNeeds(listed, needs);
  if (unmet.length === 0) return null;
  return <div className="project-setting-hint" role="note" data-test="speech-models">
    <p className="project-settings-problem">{words.hint.studio.videoAi[reasonHint('model')]}</p>
    <ul className="caption">
      {unmet.map(need => <li key={need.map(option => option.join('+')).join('|')} data-test="speech-model">
        {needTitles(listed, need).map(option => option.join(' + ')).join(` ${labels.or} `)}
      </li>)}
    </ul>
    <ModelSetup ids={unmet.flat(2)} listed={listed} open={onDownload} test="speech-models-download" />
  </div>;
}

/**
 * How the job that a dialog asked goes, in the words of the job bar (`ai/reasons.ts`): under a title (Transcribing Audio,
 * p. 3793), its stage, how far it has come and the time left; or how it ended, and why where it did not end well, with Download
 * where a model was missing. A job not told of yet is queued. A failure's own words from the engine are its tooltip.
 */
export function JobState({ job, title, onDownload }: { job: VideoJob | null; title?: string; onDownload: (id?: string) => void }) {
  const words = useWords();
  const labels = words.label.studio.videoAi;
  const said = words.hint.studio.videoAi;
  const outcome = job?.outcome ?? null;
  if (outcome === null) {
    const share = job?.share ?? 0;
    const stage = labels[jobStageLabel(job?.stage ?? 'queued')];
    const left = timeLeft(job?.eta, labels);
    return <div className="project-setting-hint" role="status" aria-live="polite" data-test="speech-progress">
      {title !== undefined && <p data-test="speech-progress-title">{title}</p>}
      <p className="caption" data-test="speech-stage">{stage}</p>
      <progress max={1} value={share} aria-label={title ?? stage} data-test="speech-share" />
      <span className="caption" data-test="speech-percent">{` ${Math.round(share * 100)}%`}</span>
      {left !== null && <p className="caption" data-test="speech-eta">{left}</p>}
    </div>;
  }
  const failed = outcome === 'failed';
  return <div className="project-setting-hint" role={failed ? 'alert' : 'status'} data-outcome={outcome} data-test="speech-ended">
    <p className={failed ? 'project-settings-problem' : 'caption'} title={job?.message} data-test="speech-ended-text">
      {outcome === 'done' ? labels.Done : `${labels[outcomeLabel(outcome)]} · ${said[reasonHint(failed ? job?.reason : 'cancelled')]}`}
    </p>
    {failed && job?.reason?.startsWith('model_') && job.message && <p className="caption" lang="en">{job.message}</p>}
    {failed && job?.reason === 'model' && <ModelSetup
      ids={typeof job.result?.model === 'string' ? [job.result.model] : []} open={onDownload} test="speech-ended-download" />}
  </div>;
}

/**
 * The choice of the language spoken, by its name in the language of the page. Auto is offered where the project sets no language,
 * as the job takes no language for the project's (§12.1): the project's language is where the choice starts otherwise.
 */
export function LanguageChoice({ id, value, project, onChange, disabled, test }: {
  id: string; value: string;
  /** The language that the project sets (empty for Auto). */
  project: string;
  onChange: (language: string) => void; disabled?: boolean; test: string;
}) {
  const labels = useWords().label.studio.subtitles;
  const named = languageNames(pageLocale());
  return <select id={id} className="field" value={value} disabled={disabled} onChange={event => onChange(event.target.value)} data-test={test}>
    {project === '' && <option value="">{labels.Auto}</option>}
    {languagesWith(value === '' ? project : value).map(tag => <option key={tag} value={tag}>{named(tag)}</option>)}
  </select>;
}

/**
 * Create Subtitles from Audio (Timeline > AI Tools, Reference Manual 20, pp. 1090–1092; spec of 2026-11-28 §12.5, §17.6): the
 * language spoken, Max Characters per Line, Lines and Gap Between Subtitles, each starting from the project's Subtitles and
 * Transcription settings (the one preset: the Caption Preset of Resolve is not made), and In to Out only where the page gave the
 * In and Out points of the timeline (`from`, `to`). Create asks the job `subtitles`, whose progress the dialog then shows, with
 * Cancel; it closes when the subtitles are made. The media of the timeline that are not transcribed yet are transcribed by the
 * job: where the models for that are missing, it says so above its controls.
 */
export function SubtitlesDialog({ ctx, onClose, timeline, from, to }: AiWindowProps & {
  timeline: string;
  /** The In to Out range of the timeline, where the page has In and Out points. */
  from?: number;
  to?: number;
}) {
  const words = useWords();
  const labels = words.label.studio.subtitles;
  const said = words.hint.studio.subtitles;
  const setup = subtitleSetupOf(ctx.project);
  const shown = timelineOf(ctx.project, timeline);
  const range = givenRange(from, to);
  const [language, setLanguage] = useState(setup.language);
  const fit = shown && shown.height > 0 ? Math.min(60, Math.max(1, Math.floor(18 * shown.width / shown.height))) : 32;
  const [maxLine, setMaxLine] = useState(String(ctx.project?.ai?.subtitles?.max_line ?? fit));
  const [lines, setLines] = useState<1 | 2>(ctx.project?.ai?.subtitles?.lines === 1 ? 1 : 2);
  const [gap, setGap] = useState(String(setup.gap_frames));
  const [inOut, setInOut] = useState(range !== null);
  const listed = useModels(ctx);
  const job = useSpeechJob(ctx, (ended) => { if (ended.outcome === 'done') onClose(); });
  const maxLineValue = typedNumber(maxLine, SUBTITLE_BOUNDS.max_line);
  const gapValue = typedNumber(gap, SUBTITLE_BOUNDS.gap_frames);
  // The job transcribes first the media of the clips that it works on that have no transcript (§12.5).
  const needs = shown !== null && missingTranscripts(ctx.project, shown, inOut ? range : null).length > 0 ? [NEEDS_ASR, NEEDS_VAD] : [];
  const ended = !job.running && job.job !== null && job.job.outcome !== 'done' ? job.job : null;
  const openModels = (id?: string) => ctx.openSettings('ai', id);

  const create = () => {
    if (shown === null || maxLineValue === null || gapValue === null || job.running) return;
    const affected = shown.tracks.filter(track => track.kind === 'subtitle' && track.cues.some(cue =>
      !inOut || !range || (cue.start < range.to && cue.start + cue.length > range.from)));
    if (affected.length && !window.confirm(said['This replaces existing subtitles in the selected range.'] + '\n' +
      affected.map(track => track.name).join(', '))) return;
    void job.ask(subtitlesJob(shown.id, { language, maxLine: maxLineValue, lines, gapFrames: gapValue, range: inOut ? range : null }));
  };

  return <Sheet title={words.label.studio.videoAi['Create Subtitles from Audio']} onClose={onClose} foot={!job.running ? <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="subtitles-cancel">{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={unmetNeeds(listed, needs).length > 0 || shown === null || maxLineValue === null || gapValue === null} onClick={create}
      data-test="subtitles-create">{labels.Create}</button>
  </> : <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="subtitles-close">{words.label.close}</button>
    <button type="button" className="btn" disabled={job.id === null || job.job?.cancelling === true} onClick={job.cancel}
      data-test="subtitles-stop">{words.label.cancel}</button>
  </>}>
    <div className="project-settings-panel" data-test="subtitles-dialog">
      {job.running ? <JobState job={job.job} onDownload={openModels} /> : <>
        {ended !== null && <JobState job={ended} onDownload={openModels} />}
        {shown === null && <p className="project-settings-problem" role="alert" data-test="subtitles-no-timeline">{said['This timeline is not in the project.']}</p>}
        <MissingModels listed={listed} needs={needs} onDownload={openModels} />
        <p className="caption">{said['Subtitles are made of what is said on the audio tracks that are turned on, and go into the highest subtitle track, or a new one.']}</p>
        <SpeechRow label={labels.Language} htmlFor="subtitles-language" test="language">
          <LanguageChoice id="subtitles-language" value={language} project={setup.language} onChange={setLanguage} test="subtitles-language" />
        </SpeechRow>
        <SpeechRow label={labels['Max Characters per Line']} htmlFor="subtitles-max-line" test="max-line">
          <input id="subtitles-max-line" className="field project-nits" type="number" min={SUBTITLE_BOUNDS.max_line[0]} max={SUBTITLE_BOUNDS.max_line[1]}
            step={1} value={maxLine} aria-invalid={maxLineValue === null} onChange={event => setMaxLine(event.target.value)} data-test="subtitles-max-line" />
        </SpeechRow>
        <SpeechRow label={labels.Lines} htmlFor="subtitles-lines" test="lines">
          <select id="subtitles-lines" className="field" value={String(lines)} onChange={event => setLines(event.target.value === '2' ? 2 : 1)}
            data-test="subtitles-lines">
            <option value="1">{labels.Single}</option>
            <option value="2">{labels.Double}</option>
          </select>
        </SpeechRow>
        <SpeechRow label={labels['Gap Between Subtitles']} htmlFor="subtitles-gap" test="gap">
          <input id="subtitles-gap" className="field project-nits" type="number" min={SUBTITLE_BOUNDS.gap_frames[0]} max={SUBTITLE_BOUNDS.gap_frames[1]}
            step={1} value={gap} aria-invalid={gapValue === null} onChange={event => setGap(event.target.value)} data-test="subtitles-gap" />
          <span className="caption">{labels.frames}</span>
        </SpeechRow>
        <label className="project-setting project-check" data-test="speech-row-in-out">
          <input type="checkbox" checked={inOut && range !== null} disabled={range === null} onChange={event => setInOut(event.target.checked)}
            data-test="subtitles-in-out" />
          <span>{labels['Between In and Out only']}</span>
        </label>
        {range === null && <p className="caption project-setting-hint" data-test="subtitles-whole">
          {said['The timeline has no In and Out points, so the whole timeline is used.']}</p>}
        <p className="caption">{said['Dialogue that overlaps on several tracks is not told apart: turn off the audio tracks that should not be heard.']}</p>
      </>}
    </div>
  </Sheet>;
}

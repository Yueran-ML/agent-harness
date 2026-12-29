import { useEffect, useRef, useState } from 'react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import { callEngine, type Project } from '../engine';
import { refusalText } from '../inspector/refusal';
import {
  sameSubtitleSetup, SUBTITLE_BOUNDS, subtitleSetupOf, typedNumber, writtenSubtitleSetup, type SubtitleSetup,
} from '../ai/actions/speech';
import { LanguageChoice } from '../subtitles/SubtitlesDialog';
import './settings.css';

/** A number of the panel, sent when it is left or Enter is pressed where it is one within its bounds; Escape puts it back. */
function NumberSetting({ id, label, value, bounds, step, scale = 1, unit, onCommit, test }: {
  id: string; label: string;
  /** What the project sets, in the unit that the engine keeps. */
  value: number;
  bounds: readonly [number, number];
  step: number;
  /** How many of the engine's unit make one of the field's: 1000 for seconds shown of milliseconds. */
  scale?: number;
  unit?: string;
  onCommit: (value: number) => void; test: string;
}) {
  const [typed, setTyped] = useState<string | null>(null);
  const commit = () => {
    if (typed === null) return;
    setTyped(null);
    if (!typed.trim()) return;
    const parsed = Number(typed.normalize('NFKC').replace(',', '.'));
    if (!Number.isFinite(parsed)) return;
    const clamped = Math.min(bounds[1] / scale, Math.max(bounds[0] / scale, parsed));
    const number = typedNumber(String(scale === 1 && step >= 1 ? Math.round(clamped) : clamped), [bounds[0] / scale, bounds[1] / scale], scale === 1 && step >= 1);
    if (number === null) return;
    const kept = Math.round(number * scale);
    if (kept !== value) onCommit(kept);
  };
  return <div className="project-setting" data-test={`setting-${test}`}>
    <label className="setting-name" htmlFor={id}>{label}</label>
    <div className="project-setting-value">
      <input id={id} className="field project-nits" type="number" min={bounds[0] / scale} max={bounds[1] / scale} step={step}
        value={typed ?? String(value / scale)} onChange={event => setTyped(event.target.value)} onBlur={commit}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === 'Enter') { event.preventDefault(); commit(); }
          else if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); setTyped(null); }
        }} data-test={test} />
      {typed !== null && (!typed.trim() || Number(typed) < bounds[0] / scale || Number(typed) > bounds[1] / scale) &&
        <span role="alert" className="caption">{bounds[0] / scale} – {bounds[1] / scale}</span>}
      {unit !== undefined && <span className="caption">{unit}</span>}
    </div>
  </div>;
}

/**
 * The Subtitles and Transcription panel of the Project Settings (Reference Manual 20, p. 161; spec of 2026-11-28 §3.8): Max
 * Characters per Line, Minimum Caption Duration, Maximum Characters per Second, Lines and Gap Between Subtitles, which Create
 * Subtitles from Audio and Export Subtitles start from, and the language that transcription takes (Auto, or one that the models
 * transcribe).
 *
 * As the Render Cache panel, it does not wait for Save: each change is one `set_project_ai` of the settings whole, sent as it is
 * made, which one undo takes back. A change made before the project has shown the one before it is made on top of that one, so
 * that two changes in a row never undo each other; what is the same as the project's is not sent, as the engine refuses a change
 * that changes nothing. What the engine refuses is said through `onProblem`.
 */
export function SubtitlesPanel({ bridge, session, project, onProblem }: {
  bridge: Pick<EngineBridge, 'call'>;
  session: number;
  revision: number;
  project: Project | null;
  onProblem: (problem: string | null) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.subtitles;
  const said = words.hint.studio.subtitles;
  // What was sent last, shown until the project shows the settings again.
  const request = useRef(0);
  useEffect(() => () => { request.current++; }, [session]);
  const [sent, setSent] = useState<SubtitleSetup | null>(null);
  const kept = project?.ai?.subtitles;
  useEffect(() => { setSent(null); }, [kept]);
  const setup = sent ?? subtitleSetupOf(project);

  const change = (patch: Partial<SubtitleSetup>) => {
    if (project === null) return;
    const next: SubtitleSetup = { ...setup, ...patch };
    if (sameSubtitleSetup(next, setup)) return;
    const asked = ++request.current;
    onProblem(null);
    setSent(next);
    callEngine(bridge, 'transaction.apply', { ops: [{ op: 'set_project_ai', subtitles: writtenSubtitleSetup(next) }] }, { expectedSession: session })
      .catch((error: unknown) => {
      if (asked !== request.current) return;
        setSent(null);
        onProblem(refusalText(error, words.hint.studio));
      });
  };

  if (project === null) return <p className="caption" data-test="subtitles-panel-none">{words.hint.studio.settings.noProject}</p>;
  return <div data-test="subtitles-panel">
    <section aria-label={labels.Subtitles}>
      <h3 className="overline">{labels.Subtitles}</h3>
      <NumberSetting id="subtitles-max-line-setting" label={labels['Max Characters per Line']} value={setup.max_line} bounds={SUBTITLE_BOUNDS.max_line}
        step={1} onCommit={max_line => change({ max_line })} test="subtitles-max-line" />
      <NumberSetting id="subtitles-min-duration-setting" label={labels['Minimum Caption Duration']} value={setup.min_duration_ms}
        bounds={SUBTITLE_BOUNDS.min_duration_ms} step={0.1} scale={1000} unit={labels.seconds}
        onCommit={min_duration_ms => change({ min_duration_ms })} test="subtitles-min-duration" />
      <NumberSetting id="subtitles-per-second-setting" label={labels['Maximum Characters per Second']} value={setup.max_per_second}
        bounds={SUBTITLE_BOUNDS.max_per_second} step={1} onCommit={max_per_second => change({ max_per_second })} test="subtitles-per-second" />
      <div className="project-setting" data-test="setting-subtitles-lines">
        <label className="setting-name" htmlFor="subtitles-lines-setting">{labels.Lines}</label>
        <div className="project-setting-value">
          <select id="subtitles-lines-setting" className="field" value={String(setup.lines)} onChange={event => change({ lines: event.target.value === '2' ? 2 : 1 })}
            data-test="subtitles-lines">
            <option value="1">{labels.Single}</option>
            <option value="2">{labels.Double}</option>
          </select>
        </div>
      </div>
      <NumberSetting id="subtitles-gap-setting" label={labels['Gap Between Subtitles']} value={setup.gap_frames} bounds={SUBTITLE_BOUNDS.gap_frames}
        step={1} unit={labels.frames} onCommit={gap_frames => change({ gap_frames })} test="subtitles-gap" />
      <p className="caption project-setting-hint">{said['Create Subtitles from Audio and Export Subtitles start from these settings.']}</p>
    </section>
    <section aria-label={labels.Transcription}>
      <h3 className="overline">{labels.Transcription}</h3>
      <div className="project-setting" data-test="setting-subtitles-language">
        <label className="setting-name" htmlFor="subtitles-language-setting">{labels['Transcription Language']}</label>
        <div className="project-setting-value">
          <LanguageChoice id="subtitles-language-setting" value={setup.language} project="" onChange={language => change({ language })}
            test="subtitles-language" />
        </div>
      </div>
      <p className="caption project-setting-hint">{said['Auto lets the engine find the language that is spoken.']}</p>
    </section>
  </div>;
}

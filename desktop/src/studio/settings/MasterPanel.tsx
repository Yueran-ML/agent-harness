import { useEffect, useRef, useState } from 'react';
import { useWords } from '../../app/locale';
import type { AiSettingsPanelProps } from '../ai/context';
import { callEngine, type Op } from '../engine';
import { refusalText } from '../inspector/refusal';
import {
  ESTIMATION_WORDS, LEVELS, MOTION_ESTIMATIONS, MOTION_RANGES, OUTPUT_SCALES, OUTPUT_WORDS, RANGE_WORDS, masterOf, nearestLevel, outputScaleWith,
  sameSuperScale, shareKept, writtenAutoBins, writtenFrameInterpolation, type MasterSetup, type OutputChange,
} from '../inspector/ai/picture';
import type { MotionEstimation, MotionRange, OutputScale } from '../videoAiModel';
import './settings.css';

/** What the menu of Output Scaling's Super Scale says of a project that sets none: None. */
const NONE = 'none';
type OutputChoice = OutputScale | typeof NONE;

/** A share of 0 to 1 of the panel, sent when it is left or Enter is pressed where it is one; Escape puts it back. */
function ShareSetting({ id, label, value, onCommit, test }: {
  id: string; label: string; value: number; onCommit: (value: number) => void; test: string;
}) {
  const [typed, setTyped] = useState<string | null>(null);
  const commit = () => {
    if (typed === null) return;
    setTyped(null);
    const number = Number(typed.trim().replace(',', '.'));
    if (typed.trim() === '' || !Number.isFinite(number)) return;
    const kept = shareKept(number);
    if (kept !== value) onCommit(kept);
  };
  return <div className="project-setting" data-test={`setting-${test}`}>
    <label className="setting-name" htmlFor={id}>{label}</label>
    <div className="project-setting-value">
      <input id={id} className="field project-nits" type="number" min={0} max={1} step={0.01} value={typed ?? String(value)}
        onChange={event => setTyped(event.target.value)} onBlur={commit}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === 'Enter') { event.preventDefault(); commit(); }
          else if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); setTyped(null); }
        }} data-test={test} />
      {typed !== null && (!typed.trim() || Number(typed) < 0 || Number(typed) > 1) &&
        <span role="alert" className="caption">{0} – {1}</span>}
    </div>
  </div>;
}

/** A menu of the panel. */
function ChoiceSetting<T extends string>({ id, label, value, options, onChange, test, disabled = false }: {
  id: string; label: string; value: T; options: readonly { value: T; label: string }[]; onChange: (value: T) => void; test: string; disabled?: boolean;
}) {
  return <div className="project-setting" data-test={`setting-${test}`}>
    <label className="setting-name" htmlFor={id}>{label}</label>
    <div className="project-setting-value">
      <select id={id} className="field" value={value} disabled={disabled} onChange={event => onChange(event.target.value as T)} data-test={test}>
        {options.map(each => <option key={each.value} value={each.value}>{each.label}</option>)}
      </select>
    </div>
  </div>;
}

/** A switch of the panel. */
function CheckSetting({ label, checked, onChange, test, disabled = false }: {
  label: string; checked: boolean; onChange: (on: boolean) => void; test: string; disabled?: boolean;
}) {
  return <label className="project-setting project-check" data-test={`setting-${test}`}>
    <input type="checkbox" checked={checked} disabled={disabled} onChange={event => onChange(event.target.checked)} data-test={test} />
    <span>{label}</span>
  </label>;
}

/**
 * The Master Settings panel of the Project Settings, as the AI features of video fill it (spec of the video AI round, §3.1, §3.6,
 * §3.7, §17.6; Reference Manual 20, pp. 141–149): Frame Interpolation (the motion estimation mode and the motion range of every clip
 * that sets none of its own; each clip keeps its own Retime Process, D32), Output Scaling's Super Scale (None, 2x, 3x, 4x or Auto, of
 * every media that sets none, with Enhanced, Sharpness and Noise Reduction as a media's own), Speaker Detection, and the Automatic
 * Smart Bins of people and of sound categories.
 *
 * As the Render Cache panel, it does not wait for Save: each change is one `set_project_ai` of the setting it changes, whole, sent
 * as it is made, which one undo takes back. What was sent is shown until the project shows it, so that a change made before the
 * project has shown the one before it is made on top of that one; what is the same as the project's is not sent, as the engine
 * refuses a change that changes nothing. What the engine refuses is said through `onProblem`.
 */
export function MasterPanel({ bridge, session, project, onProblem }: Omit<AiSettingsPanelProps, 'onProblem'> & { onProblem: (problem: string | null) => void }) {
  const words = useWords();
  const labels = words.label.studio.pictureAi;
  const said = words.hint.studio.pictureAi;
  // What was sent last, shown until the project shows the settings again.
  const request = useRef(0);
  useEffect(() => () => { request.current++; }, [session]);
  const [sent, setSent] = useState<MasterSetup | null>(null);
  const kept = project.ai;
  useEffect(() => { setSent(null); }, [kept]);
  const setup = sent ?? masterOf(project);

  const apply = (next: MasterSetup, op: Op) => {
    const asked = ++request.current;
    onProblem(null);
    setSent(next);
    callEngine(bridge, 'transaction.apply', { ops: [op] }, { expectedSession: session }).catch((error: unknown) => {
      if (asked !== request.current) return;
      setSent(null);
      onProblem(refusalText(error, words.hint.studio));
    });
  };
  const interpolate = (change: { motion?: MotionEstimation; range?: MotionRange }) => {
    const interpolation = { ...setup.interpolation, ...change };
    if (interpolation.motion === setup.interpolation.motion && interpolation.range === setup.interpolation.range) return;
    apply({ ...setup, interpolation }, { op: 'set_project_ai', frame_interpolation: writtenFrameInterpolation(interpolation) });
  };
  const scaleOutput = (change: OutputChange) => {
    const output = outputScaleWith(setup.output, change);
    if (sameSuperScale(setup.output, output)) return;
    apply({ ...setup, output }, { op: 'set_project_ai', output_super_scale: output });
  };
  const detectSpeakers = (speakers: boolean) => {
    if (speakers === setup.speakers) return;
    apply({ ...setup, speakers }, { op: 'set_project_ai', speaker_detection: speakers });
  };
  const binsOf = (change: { people?: boolean; sound?: boolean }) => {
    const bins = { ...setup.bins, ...change };
    if (bins.people === setup.bins.people && bins.sound === setup.bins.sound) return;
    apply({ ...setup, bins }, { op: 'set_project_ai', auto_bins: writtenAutoBins(bins) });
  };

  const output = setup.output;
  const enhanced = output?.enhanced === true;
  const outputs: { value: OutputChoice; label: string }[] = [
    { value: NONE, label: labels.None }, ...OUTPUT_SCALES.map(each => ({ value: each, label: labels[OUTPUT_WORDS[each]] })),
  ];
  const levels = LEVELS.map(each => ({ value: String(each.value), label: labels[each.label] }));
  /** Sharpness or Noise Reduction of the output: a share with Enhanced, else one of the three levels. */
  const level = (key: 'sharpness' | 'noise', label: string) => {
    if (output === null) return null;
    const set = (value: number) => scaleOutput(key === 'sharpness' ? { sharpness: value } : { noise: value });
    return enhanced
      ? <ShareSetting id={`master-output-${key}-setting`} label={label} value={output[key]} onCommit={set} test={`master-output-${key}`} />
      : <ChoiceSetting id={`master-output-${key}-setting`} label={label} value={String(nearestLevel(output[key]))} options={levels}
        onChange={value => set(Number(value))} test={`master-output-${key}`} />;
  };

  return <div className="project-ai-panel" data-test="master-panel">
    <section aria-label={labels['Frame Interpolation']} data-test="master-frame-interpolation">
      <h3 className="overline">{labels['Frame Interpolation']}</h3>
      <ChoiceSetting<MotionEstimation> id="master-motion-setting" label={labels['Motion estimation mode']} value={setup.interpolation.motion}
        options={MOTION_ESTIMATIONS.map(each => ({ value: each, label: labels[ESTIMATION_WORDS[each]] }))} onChange={motion => interpolate({ motion })}
        test="master-motion" />
      <ChoiceSetting<MotionRange> id="master-range-setting" label={labels['Motion range']} value={setup.interpolation.range}
        options={MOTION_RANGES.map(each => ({ value: each, label: labels[RANGE_WORDS[each]] }))} onChange={range => interpolate({ range })}
        test="master-range" />
      <p className="caption project-setting-hint">
        {said['The motion estimation and range of every clip that sets none of its own. Each clip keeps its own Retime Process.']}
      </p>
    </section>
    <section aria-label={labels['Output Scaling']} data-test="master-output-scaling">
      <h3 className="overline">{labels['Output Scaling']}</h3>
      <ChoiceSetting<OutputChoice> id="master-output-setting" label={labels['Super Scale']} value={output === null ? NONE : output.mode} options={outputs}
        onChange={chosen => scaleOutput({ mode: chosen === NONE ? null : chosen })} test="master-output" />
      <CheckSetting label={labels.Enhanced} checked={enhanced} disabled={output === null} onChange={on => scaleOutput({ enhanced: on })}
        test="master-output-enhanced" />
      {level('sharpness', labels.Sharpness)}
      {level('noise', labels['Noise Reduction'])}
      <p className="caption project-setting-hint">
        {said['Default Super Scale for media without its own setting. Auto scales media that is at most half as wide and as high as its timeline.']}
      </p>
    </section>
    <section aria-label={labels['Speaker Detection']} data-test="master-speakers">
      <h3 className="overline">{labels['Speaker Detection']}</h3>
      <CheckSetting label={labels['Speaker Detection']} checked={setup.speakers} onChange={detectSpeakers} test="master-speaker-detection" />
      <p className="caption project-setting-hint">{said['Transcripts made from now on tell who speaks.']}</p>
    </section>
    <section aria-label={labels['Automatic Smart Bins']} data-test="master-auto-bins">
      <h3 className="overline">{labels['Automatic Smart Bins']}</h3>
      <CheckSetting label={labels['Smart Bins for People']} checked={setup.bins.people} onChange={people => binsOf({ people })} test="master-bins-people" />
      <CheckSetting label={labels['Smart Bins for Sound Categories']} checked={setup.bins.sound} onChange={sound => binsOf({ sound })} test="master-bins-sound" />
      <p className="caption project-setting-hint">{said['Collections of the people named and of the categories of sound are made by themselves.']}</p>
    </section>
  </div>;
}

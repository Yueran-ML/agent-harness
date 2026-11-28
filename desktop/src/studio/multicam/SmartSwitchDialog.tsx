import { useEffect, useId, useState, type FormEvent } from 'react';
import { Download } from 'lucide-react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { EditAiLabel } from '../../messages/editAi';
import {
  DEFAULT_SMART_SWITCH, LEAST_EDIT_S, MOST_DELAY_S, MOST_EDIT_S, multicamAngles, smartSwitchJob, switchModels, useAskedJob, useInstalledModels,
} from '../ai/actions/editTools';
import type { AiWindowProps } from '../ai/context';
import { jobStageLabel, reasonHint } from '../ai/reasons';
import type { SmartSwitchSettings } from '../videoAiEngine';
import '../ai/editAi.css';

/** What the windows of the AI tools give the dialog of Multicam SmartSwitch: the timeline, and the clip of a multicam clip on it. */
export type SmartSwitchDialogProps = AiWindowProps & { timeline: string; clip: string };

/** Wide Angle Frequency, in the order of Resolve's menu, with its words. */
const FREQUENCIES: readonly { value: SmartSwitchSettings['wide_frequency']; label: EditAiLabel }[] = [
  { value: 'low', label: 'Low' }, { value: 'medium', label: 'Medium' }, { value: 'high', label: 'High' },
];
/** Switch: what changes angle, with its words. */
const SWITCHES: readonly { value: SmartSwitchSettings['switch']; label: EditAiLabel }[] = [
  { value: 'video', label: 'Video Only' }, { value: 'both', label: 'Video and Audio' },
];

/**
 * A number of seconds of the dialog: the text typed, which sets the setting whenever it is a number, kept within the bounds that the
 * engine takes when it is asked (`heldSwitchSettings`), and shown again as the setting is once the field is left.
 */
function SecondsField({ name, label, unit, value, low, high, onChange }: {
  name: string; label: string; unit: string; value: number; low: number; high: number; onChange: (seconds: number) => void;
}) {
  const id = useId();
  const [text, setText] = useState(String(value));
  return <div className="smart-switch-row" data-field={name}>
    <label htmlFor={id} className="smart-switch-name">{label}</label>
    <input id={id} className="field" type="number" inputMode="decimal" min={low} max={high} step={0.1} value={text}
      onChange={(event) => {
        setText(event.target.value);
        const seconds = Number(event.target.value);
        if (event.target.value.trim() !== '' && Number.isFinite(seconds)) onChange(seconds);
      }}
      onBlur={() => setText(String(Math.min(high, Math.max(low, value))))} data-test={`smart-switch-${name}`} />
    <span className="caption">{unit}</span>
  </div>;
}

/**
 * The dialog of Multicam SmartSwitch (spec of the video AI round, §13.7 and §17.6; Reference Manual 20, pp. 900–902), opened from the
 * right click of a clip of a multicam clip: its settings in Resolve's three groups (Angle Switching: Minimum Edit Duration and Edit
 * Change Delay; Wide Angle Setup: Automatically detect wide angles, the Wide Angle, its Frequency, and wide angles for the intro and
 * outro and for silence; SmartSwitch Setup: Switch and Use Audio Only Fast Analysis), each beginning at Resolve's default, and
 * Analyze, which asks the job `smart_switch` of the clip with them, as one step of edits once it is done.
 *
 * The Wide Angle names the angles of the multicam clip that are wide besides those found; several may be. Where `ai.models` says
 * that a model that the analysis reads with is not there (Silero VAD, and BlazeFace and Face Mesh unless the analysis is of the
 * sound alone), the dialog says so with Download, which opens the AI models panel. While the job waits or runs the dialog shows its
 * stage, how far it has come and Cancel, and the settings are off; once it is done the dialog closes, and where it failed it says
 * why. Closed while the job runs, the job goes on, in the bar of the video jobs.
 */
export function SmartSwitchDialog({ ctx, onClose, timeline, clip }: SmartSwitchDialogProps) {
  const words = useWords();
  const labels = words.label.studio.editAi;
  const hints = words.hint.studio.editAi;
  const jobLabels = words.label.studio.videoAi;
  const jobHints = words.hint.studio.videoAi;
  const id = useId();
  const angles = multicamAngles(ctx.project, timeline, clip);
  const [settings, setSettings] = useState<SmartSwitchSettings>(() => ({ ...DEFAULT_SMART_SWITCH, wide: [] }));
  const installed = useInstalledModels(ctx.bridge, ctx.session);
  const missing = installed !== null && switchModels(settings.fast).some(model => !installed.has(model));
  const asked = useAskedJob(ctx);
  const job = asked.job;
  const running = asked.asking || (job !== null && job.outcome === null);
  const done = job !== null && job.outcome === 'done';
  useEffect(() => { if (done) onClose(); }, [done, onClose]);

  const set = <K extends keyof SmartSwitchSettings>(key: K, value: SmartSwitchSettings[K]) => setSettings(old => ({ ...old, [key]: value }));
  const wide = (angle: number, on: boolean) => setSettings(old => ({
    ...old, wide: on ? [...old.wide.filter(each => each !== angle), angle].sort((a, b) => a - b) : old.wide.filter(each => each !== angle),
  }));
  const analyze = (event?: FormEvent) => {
    event?.preventDefault();
    if (angles === null || running) return;
    asked.ask(smartSwitchJob(timeline, clip, settings, angles.length));
  };
  /** A box to tick of the dialog. */
  const check = (name: string, label: string, checked: boolean, onChange: (on: boolean) => void) => <label className="smart-switch-check" data-field={name}>
    <input type="checkbox" checked={checked} onChange={event => onChange(event.target.checked)} data-test={`smart-switch-${name}`} />{label}
  </label>;

  return <Sheet title={labels['Multicam SmartSwitch']} onClose={onClose} foot={<>
    <button type="button" className="btn" onClick={onClose} data-first data-test="smart-switch-close">{running ? words.label.close : words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={angles === null || running} onClick={() => analyze()}
      data-test="smart-switch-analyze">{labels.Analyze}</button>
  </>}>
    <form className="smart-switch" data-timeline={timeline} data-clip={clip} onSubmit={analyze} data-test="smart-switch-dialog">
      {angles === null ? <p className="caption" role="alert" data-test="smart-switch-none">{hints['Choose a clip of a multicam clip on the timeline.']}</p> : <>
        <fieldset className="smart-switch-group" disabled={running}>
          <legend>{labels['Angle Switching']}</legend>
          <SecondsField name="min-edit" label={labels['Minimum Edit Duration']} unit={labels.sec} value={settings.min_edit_s} low={LEAST_EDIT_S}
            high={MOST_EDIT_S} onChange={seconds => set('min_edit_s', seconds)} />
          <SecondsField name="delay" label={labels['Edit Change Delay']} unit={labels.sec} value={settings.delay_s} low={0} high={MOST_DELAY_S}
            onChange={seconds => set('delay_s', seconds)} />
        </fieldset>
        <fieldset className="smart-switch-group" disabled={running}>
          <legend>{labels['Wide Angle Setup']}</legend>
          {check('auto-wide', labels['Automatically detect wide angles'], settings.auto_wide, on => set('auto_wide', on))}
          <div className="smart-switch-row" role="group" aria-label={labels['Wide Angle']} data-field="wide">
            <span className="smart-switch-name">{labels['Wide Angle']}</span>
            <span className="smart-switch-angles">
              {angles.map((angle, at) => <label key={`${at}:${angle.name}`} className="smart-switch-check">
                <input type="checkbox" checked={settings.wide.includes(at)} onChange={event => wide(at, event.target.checked)}
                  data-test={`smart-switch-wide-${at}`} />{angle.name}
              </label>)}
            </span>
          </div>
          <div className="smart-switch-row" data-field="wide-frequency">
            <label htmlFor={`${id}-frequency`} className="smart-switch-name">{labels['Wide Angle Frequency']}</label>
            <select id={`${id}-frequency`} className="field" value={settings.wide_frequency} data-test="smart-switch-frequency"
              onChange={event => set('wide_frequency', FREQUENCIES.find(each => each.value === event.target.value)?.value ?? 'medium')}>
              {FREQUENCIES.map(each => <option key={each.value} value={each.value}>{labels[each.label]}</option>)}
            </select>
          </div>
          {check('ends', labels['Use wide angle for intro and outro'], settings.wide_at_ends, on => set('wide_at_ends', on))}
          {check('silence', labels['Use wide angle for silence'], settings.wide_in_silence, on => set('wide_in_silence', on))}
        </fieldset>
        <fieldset className="smart-switch-group" disabled={running}>
          <legend>{labels['SmartSwitch Setup']}</legend>
          <div className="smart-switch-row" data-field="switch">
            <label htmlFor={`${id}-switch`} className="smart-switch-name">{labels.Switch}</label>
            <select id={`${id}-switch`} className="field" value={settings.switch} data-test="smart-switch-switch"
              onChange={event => set('switch', SWITCHES.find(each => each.value === event.target.value)?.value ?? 'video')}>
              {SWITCHES.map(each => <option key={each.value} value={each.value}>{labels[each.label]}</option>)}
            </select>
          </div>
          {check('fast', labels['Use Audio Only Fast Analysis'], settings.fast, on => set('fast', on))}
        </fieldset>
        {missing && <p className="caption smart-reframe-line" role="note" data-test="smart-switch-models">
          {hints['Some of the models that this needs are not installed.']}
          <button type="button" className="btn btn-quiet" onClick={() => ctx.openSettings('ai')} data-test="smart-switch-download">
            <Download size={13} aria-hidden="true" />{words.label.studio.photoAi.Download}
          </button>
        </p>}
        {job !== null && job.outcome === null && <div className="smart-switch-progress" role="status" data-test="smart-switch-progress">
          <span className="caption">{jobLabels[jobStageLabel(job.stage)]}</span>
          <progress max={1} value={job.share} aria-label={labels['Multicam SmartSwitch']} />
          <button type="button" className="btn btn-quiet" disabled={job.cancelling} onClick={() => ctx.jobs.cancel(job.job)}
            data-test="smart-switch-cancel">{jobLabels.Cancel}</button>
        </div>}
        {job !== null && job.outcome === 'failed' && <p className="caption" role="alert" title={job.message} data-test="smart-switch-failed">
          {jobHints[reasonHint(job.reason)]}
        </p>}
      </>}
    </form>
  </Sheet>;
}

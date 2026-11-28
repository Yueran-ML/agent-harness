/**
 * What the panels of the effects of nodes share (video spec §17.6, §17.2, §6.2): the props that the Effects palette gives each
 * panel, the rows of their controls (a number that drags, a switch, a choice of buttons, a menu), the line that says a model that
 * the effect needs is not installed, and the analysis of an effect: what its series hold of the clip's frames (`video.series`), the
 * jobs that make the rest (`video.job` through the studio's video jobs) and how far they have come.
 *
 * Every control sends its change through the node's editing, as a `set_node` of `effect.<setting>` put whole: a number dragged is
 * shown at once and sent again and again as one gesture (a wire gesture), sent once more where it is let go, and put back by Escape;
 * a switch, a choice and a menu are one step each.
 */
import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { Download, Sparkles } from 'lucide-react';
import { useWords } from '../../../../app/locale';
import type { AiBridge, AiContext } from '../../../ai/context';
import { jobStageLabel, reasonHint } from '../../../ai/reasons';
import { subjectMatches } from '../../../ai/useVideoJobs';
import { callEngine } from '../../../engine';
import type { AiModels } from '../../../photoEngine';
import type { ItemRuns, VideoJobAsk } from '../../../videoAiEngine';
import type { NodeEffect } from '../../../videoAiModel';
import { NumberControl } from '../../controls';
import type { Edits, NodeEdit } from '../../useNodeEdit';
import {
  analysesOf, analysisJob, effectEdit, heldIn, installedModels, isHeld, mergedRuns, missingModels, runParts, seriesSettings,
  type AnalysisKind, type EffectKind, type EffectOf, type EffectPlace, type NumberSpec,
} from './settings';
import './effects.css';

/**
 * What the Effects palette gives the panel of a node's effect (V3-10 fixes it; the panels of Object Removal and Face Refinement of
 * wave 4 take the same):
 *
 * - `edit`: the current node's editing, which every control sends its change through (`effectEdit`), one step each, a number
 *   dragged as one gesture;
 * - `effect`: the node's effect, as the node holds it (its settings left out are read as a new one has them: `fullDepthMap` and
 *   the others of `./settings`);
 * - `place`: where the node is, as its jobs name it (`place.target`), with the clip, its media, the source frames that the clip
 *   shows and the one at the playhead; null where the palette was not told, and then nothing is asked of the engine of it;
 * - `bridge` and `session`: the engine of the session, which `video.series`, `face.detect` and the like are asked of;
 * - `ctx`: the AI context of the studio (its video jobs, its project, the AI models panel); null outside the studio;
 * - `disabled`: the controls take no change (the node's grade is not of a clip).
 */
export interface EffectPanelProps<K extends EffectKind> {
  edit: NodeEdit;
  effect: EffectOf<K>;
  place: EffectPlace | null;
  bridge: AiBridge;
  session: number;
  ctx: AiContext | null;
  disabled: boolean;
}

/**
 * A share as a hundredth, rounded down, so that a hundred is said only of what is whole; a millionth is added first, so that a share
 * such as 29 of 100, which the processor holds a hair below 0.29, is said as 29.
 */
export const percent = (share: number): string => `${Math.floor(Math.max(0, Math.min(1, share)) * 100 + 1e-6)}%`;

// --- The rows of the controls.

/** A group of a panel's controls under its name, as DaVinci Resolve groups them (Main Controls, Map Finesse, Light Position…). */
export function Group({ title, children, test }: { title: string; children: ReactNode; test?: string }) {
  return <section className="effects-group" aria-label={title} data-test={test}>
    <h4 className="overline effects-group-title">{title}</h4>
    <div className="effects-controls">{children}</div>
  </section>;
}

/**
 * A number of the effect: its name and its box, both of which drag (`NumberControl`), sent at `effect.<path>`. `low` and `high`
 * narrow its range where another setting bounds it (Near Limit above Far Limit).
 */
export function NumberRow({ edit, path, name, spec, value, disabled, low = spec.low, high = spec.high }: {
  edit: NodeEdit; path: string; name: string; spec: NumberSpec; value: number; disabled: boolean; low?: number; high?: number;
}) {
  const edits = (next: number): Edits => effectEdit(path, next);
  return <NumberControl key={edit.controlKey([`effect.${path}`])} name={name} field={`effect.${path}`} value={value} neutral={spec.neutral}
    low={low} high={high} digits={spec.digits} perPx={spec.perPx} disabled={disabled}
    onPreview={next => edit.preview(edits(next))} onCommit={next => edit.commit(edits(next))} onCancel={edit.cancel} />;
}

/** One number of a list of the effect (a side of the crop, a coordinate of the light): the list is sent whole, with that number changed. */
export function ListNumberRow({ edit, path, index, values, name, spec, disabled }: {
  edit: NodeEdit; path: string; index: number; values: readonly number[]; name: string; spec: NumberSpec; disabled: boolean;
}) {
  const edits = (next: number): Edits => effectEdit(path, values.map((each, at) => (at === index ? next : each)));
  return <NumberControl key={edit.controlKey([`effect.${path}`])} name={name} field={`effect.${path}.${index}`} value={values[index] ?? spec.neutral}
    neutral={spec.neutral} low={spec.low} high={spec.high} digits={spec.digits} perPx={spec.perPx} disabled={disabled}
    onPreview={next => edit.preview(edits(next))} onCommit={next => edit.commit(edits(next))} onCancel={edit.cancel} />;
}

/** A switch of the effect: a check box and its name. */
export function SwitchRow({ name, checked, disabled, onChange, test }: {
  name: string; checked: boolean; disabled: boolean; onChange: (checked: boolean) => void; test: string;
}) {
  return <label className="effects-switch" data-test={test}>
    <input type="checkbox" checked={checked} disabled={disabled} onChange={event => onChange(event.currentTarget.checked)} />
    <span>{name}</span>
  </label>;
}

/** A choice of the effect among a few: its name, and a button for each, the one chosen pressed. Choosing it again sends nothing. */
export function ChoiceRow<T extends string>({ name, value, choices, disabled, onChange, test }: {
  name: string; value: T; choices: readonly (readonly [T, string])[]; disabled: boolean; onChange: (value: T) => void; test: string;
}) {
  return <div className="effects-choice" data-test={test}>
    <span className="caption effects-choice-name">{name}</span>
    <span className="color-modes" role="radiogroup" aria-label={name}>
      {choices.map(([each, label]) => <button key={each} type="button" role="radio" aria-checked={each === value} className="color-mode"
        disabled={disabled} data-value={each} onClick={() => { if (each !== value) onChange(each); }}>{label}</button>)}
    </span>
  </div>;
}

/** A choice of the effect among several, in a menu. */
export function SelectRow<T extends string>({ name, value, choices, disabled, onChange, test }: {
  name: string; value: T; choices: readonly (readonly [T, string])[]; disabled: boolean; onChange: (value: T) => void; test: string;
}) {
  const id = useId();
  return <div className="effects-choice" data-test={test}>
    <label className="caption effects-choice-name" htmlFor={id}>{name}</label>
    <select id={id} className="field" value={value} disabled={disabled}
      onChange={(event) => { const next = event.currentTarget.value as T; if (next !== value) onChange(next); }}>
      {choices.map(([each, label]) => <option key={each} value={each}>{label}</option>)}
    </select>
  </div>;
}

// --- The models of an effect (spec §17.2): `ai.models` read once for the engine of a session, and again once it says they changed.

const modelsAsked = new WeakMap<object, Map<number, Promise<AiModels>>>();

/** What `ai.models` answers for the engine of a session, asked once while the answer holds. */
function modelsOf(bridge: AiBridge, session: number): Promise<AiModels> {
  const bySession = modelsAsked.get(bridge) ?? new Map<number, Promise<AiModels>>();
  modelsAsked.set(bridge, bySession);
  const asked = bySession.get(session);
  if (asked !== undefined) return asked;
  const made = callEngine(bridge, 'ai.models', {}, { expectedSession: session });
  bySession.set(session, made);
  // An answer that failed is asked again by the next panel.
  made.catch(() => { bySession.delete(session); });
  return made;
}

/** The AI models as the engine of the session lists them, or null until it has; asked again where `ai.changed` is told. */
export function useModels(bridge: AiBridge, session: number): AiModels | null {
  const [listed, setListed] = useState<AiModels | null>(null);
  const [changed, setChanged] = useState(0);
  useEffect(() => bridge.onEvent((event) => {
    if (event.kind !== 'notification' || event.session !== session || event.method !== 'ai.changed') return;
    modelsAsked.get(bridge)?.delete(session);
    setChanged(count => count + 1);
  }), [bridge, session]);
  useEffect(() => {
    if (session <= 0) return undefined;
    let gone = false;
    modelsOf(bridge, session).then((answer) => { if (!gone) setListed(answer); }, () => { /* Without the list, nothing is said of the models. */ });
    return () => { gone = true; };
  }, [bridge, session, changed]);
  return listed;
}

/**
 * Above a panel's controls, where a model that its analysis cannot do without is not installed (`missingModels`): that it is not,
 * the models by their titles, and Download, which opens the AI models panel of the Project Settings. Nothing where all are there,
 * or until `ai.models` has answered.
 */
export function ModelsWanted({ effect, bridge, session, ctx }: { effect: NodeEffect; bridge: AiBridge; session: number; ctx: AiContext | null }) {
  const words = useWords();
  const listed = useModels(bridge, session);
  if (listed === null || !Array.isArray(listed.models)) return null;
  const missing = missingModels(effect, listed.runtime?.device ?? null, installedModels(listed));
  if (missing.length === 0) return null;
  const titles = missing.map(id => listed.models.find(each => each.id === id)?.title ?? id);
  return <div className="effects-models" role="note" data-test="effects-models">
    <span className="caption">{words.hint.studio.colorAi['A model that this effect needs is not installed.']}</span>
    <span className="caption effects-models-names" data-test="effects-models-names">{titles.join(', ')}</span>
    {ctx !== null && <button type="button" className="btn btn-quiet" onClick={() => ctx.openSettings('ai')} data-test="effects-models-download">
      <Download size={13} aria-hidden="true" />{words.label.studio.photoAi.Download}
    </button>}
  </div>;
}

// --- The analysis of an effect.

/** How long a panel waits after it is drawn, or after what decides its series changed, before it asks what they hold: a playhead dragged across frames draws it anew at each. */
export const SERIES_DELAY_MS = 120;
/** The most answers of `video.series` kept for a panel drawn anew, the oldest let go first. */
const MOST_REMEMBERED = 64;
const seriesHeld = new WeakMap<object, Map<string, ItemRuns>>();

/** The answers of `video.series` kept for the engine of a bridge, by what was asked. */
function remembered(bridge: object): Map<string, ItemRuns> {
  const made = seriesHeld.get(bridge) ?? new Map<string, ItemRuns>();
  seriesHeld.set(bridge, made);
  return made;
}

/** Keep an answer, the oldest let go beyond `MOST_REMEMBERED`. */
function remember(memo: Map<string, ItemRuns>, key: string, runs: ItemRuns): void {
  memo.delete(key);
  memo.set(key, runs);
  while (memo.size > MOST_REMEMBERED) {
    const oldest = memo.keys().next();
    if (oldest.done === true) break;
    memo.delete(oldest.value);
  }
}

/**
 * The runs that the series of a job hold of the clip's media (`video.series {job}`, of the media of the clip, else the first
 * answered), asked `SERIES_DELAY_MS` after the panel is drawn, again where what decides them (`again`) changes and where `refresh`
 * is called; not while a change of the node is on its way (`settled` false), since the engine may not hold the effect yet. Until it
 * answers, what it answered last for the same job; null where it never has. The panels of wave 4 read the series of Scene Analysis
 * and of a face's tracking by it too.
 */
export function useSeriesRuns(bridge: AiBridge, session: number, job: VideoJobAsk, media: string | null, again: string, settled: boolean): [ItemRuns | null, () => void] {
  const key = `${session}:${JSON.stringify(job)}:${again}`;
  const [held, setHeld] = useState<{ key: string; runs: ItemRuns } | null>(null);
  const [asked, setAsked] = useState(0);
  const latest = useRef({ job, media });
  latest.current = { job, media };
  useEffect(() => {
    if (!settled || session <= 0) return undefined;
    let gone = false;
    const timer = setTimeout(() => {
      const now = latest.current;
      callEngine(bridge, 'video.series', { job: now.job }, { expectedSession: session }).then((answer) => {
        if (gone) return;
        const series = Array.isArray(answer?.series) ? answer.series : [];
        const found = series.find(each => each.media === now.media) ?? series[0];
        const runs = found !== undefined && Array.isArray(found.done) ? found.done : [];
        remember(remembered(bridge), key, runs);
        setHeld({ key, runs });
      }, () => { /* An engine that cannot say (a node that it does not hold yet, an engine of before) leaves the runs as they were. */ });
    }, SERIES_DELAY_MS);
    return () => { gone = true; clearTimeout(timer); };
  }, [bridge, session, key, settled, asked]);
  const refresh = useCallback(() => setAsked(count => count + 1), []);
  return [held !== null && held.key === key ? held.runs : remembered(bridge).get(key) ?? null, refresh];
}

/**
 * One analysis of an effect (the depth, or the surfaces): its name, a bar of the source frames that the clip shows with those held
 * and the playhead's, how much of them is analysed, and a job of it of this node that waits or runs, with its stage, how far it has
 * come and Cancel; where one just ended with a reason (a failure, or Better made on the processor), its sentence. The series are
 * asked again as such a job ends.
 */
function AnalysisRow({ kind, place, bridge, session, ctx, settled, again, primary }: {
  kind: AnalysisKind; place: EffectPlace; bridge: AiBridge; session: number; ctx: AiContext | null; settled: boolean; again: string;
  /** Whether it is the analysis whose frames say whether the node draws its effect at the playhead. */
  primary: boolean;
}) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  const jobLabels = words.label.studio.videoAi;
  const jobHints = words.hint.studio.videoAi;
  const job = analysisJob(kind, place.target);
  const [series, refresh] = useSeriesRuns(bridge, session, job, place.media, again, settled);
  const handle = ctx === null ? null : ctx.jobs;
  const { timeline, clip, node } = place;
  useEffect(() => {
    if (handle === null) return undefined;
    return handle.onFinished((finished) => {
      if (finished.kind === kind && subjectMatches(finished.subject, { timeline, clip, node })) refresh();
    });
  }, [handle, kind, timeline, clip, node, refresh]);
  const jobs = handle === null ? [] : handle.of({ timeline: place.timeline, clip: place.clip, node: place.node }).filter(each => each.kind === kind);
  const running = jobs.find(each => each.outcome === null) ?? null;
  const ended = [...jobs].reverse().find(each => each.outcome !== null) ?? null;
  const runs = mergedRuns(series, running?.done);
  const known = series !== null || running?.done !== undefined;
  const span = place.span;
  const frames = span === null ? 0 : span[1] - span[0] + 1;
  const share = span === null || frames <= 0 ? null : heldIn(runs, span) / frames;
  const atPlayhead = span !== null && place.frame >= span[0] && place.frame <= span[1];
  const name = labels[kind === 'depth' ? 'Depth Map' : 'Surface Map'];
  const why = running === null && ended !== null && ended.reason !== undefined && ended.outcome !== 'cancelled' ? ended : null;
  return <div className="effects-analysis-row" data-kind={kind} data-test={`effects-analysis-${kind}`}>
    <div className="effects-analysis-line">
      <span className="effects-analysis-name">{name}</span>
      {span !== null && <div className="effects-runs" role="img" aria-label={share === null ? name : `${name}: ${labels.Analysed} ${percent(share)}`}
        data-test={`effects-runs-${kind}`}>
        {runParts(runs, span).map((part, at) => <span key={at} className="effects-run" data-test="effects-run"
          style={{ left: `${part.left * 100}%`, width: `${part.width * 100}%` }} />)}
        {atPlayhead && <span className="effects-playhead" style={{ left: `${((place.frame - span[0] + 0.5) / frames) * 100}%` }} />}
      </div>}
      {known && share !== null && <span className="caption effects-analysed" data-test={`effects-analysed-${kind}`}>
        {`${labels.Analysed} ${percent(share)}`}
      </span>}
    </div>
    {running !== null && <div className="effects-analysis-line" data-test={`effects-job-${kind}`}>
      <span className="caption">{jobLabels[jobStageLabel(running.stage)]}</span>
      <progress className="effects-progress" max={1} value={running.share} aria-label={name} />
      <span className="caption">{percent(running.share)}</span>
      <button type="button" className="btn btn-quiet" disabled={running.cancelling} onClick={() => handle?.cancel(running.job)}
        data-test={`effects-cancel-${kind}`}>{jobLabels.Cancel}</button>
    </div>}
    {why !== null && <p className="caption effects-why" title={why.message} data-test={`effects-why-${kind}`}>{jobHints[reasonHint(why.reason)]}</p>}
    {primary && known && atPlayhead && !isHeld(runs, place.frame) && <p className="caption effects-note" data-test="effects-not-at-playhead">
      {hints['The frame at the playhead is not analysed yet, so the node is drawn without its effect there.']}
    </p>}
  </div>;
}

/**
 * The analysis of an effect (the Depth Map's depth; the Relight's surfaces, and its depth where its light reads it): a row of each,
 * and Generate, which asks the jobs that make them now, as the client's (the engine makes them by itself, as its own, while the user
 * is idle: spec §7.6). Where the palette was not told where the node is, or the clip shows no media, a sentence says why it is not
 * analysed from here.
 */
export function Analysis({ effect, place, edit, bridge, session, ctx }: {
  effect: NodeEffect; place: EffectPlace | null; edit: NodeEdit; bridge: AiBridge; session: number; ctx: AiContext | null;
}) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  const kinds = analysesOf(effect);
  if (kinds.length === 0) return null;
  if (place === null) {
    return <Group title={labels.Analysis} test="effects-analysis">
      <p className="caption" data-test="effects-no-place">{hints['The palette is not told where this node is, so it cannot ask for its analysis.']}</p>
    </Group>;
  }
  if (place.found && place.media === null) {
    return <Group title={labels.Analysis} test="effects-analysis">
      <p className="caption" data-test="effects-no-media">{hints['This clip is cut from no media, so there is nothing to analyse.']}</p>
    </Group>;
  }
  const settled = !edit.pending();
  const again = seriesSettings(effect);
  const generate = () => {
    if (ctx === null) return;
    for (const kind of kinds) void ctx.jobs.ask(analysisJob(kind, place.target));
  };
  return <section className="effects-group effects-analysis" aria-label={labels.Analysis} data-test="effects-analysis">
    <h4 className="overline effects-group-title">{labels.Analysis}</h4>
    {kinds.map((kind, at) => <AnalysisRow key={kind} kind={kind} place={place} bridge={bridge} session={session} ctx={ctx} settled={settled}
      again={again} primary={at === 0} />)}
    <div className="effects-generate">
      {ctx !== null && <button type="button" className="btn" disabled={!settled} onClick={generate} data-test="effects-generate">
        <Sparkles size={13} aria-hidden="true" />{labels.Generate}
      </button>}
      <span className="caption">{hints['The engine analyses the clip by itself while you are idle; Generate does it now.']}</span>
    </div>
  </section>;
}

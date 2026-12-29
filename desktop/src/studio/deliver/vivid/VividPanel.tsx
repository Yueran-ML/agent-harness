import { useId, useState, type ReactNode } from 'react';
import type { EngineBridge } from '../../../bridge';
import { NumberControl } from '../../color/controls';
import type { RenderVivid, RenderVividBase, RenderVividSet, RenderVividSpline } from '../../engine';
import '../../color/palettes.css';
import './vivid.css';
import {
  BASE_FIELDS, BASE_ORDER, FIRST_TARGET, GAIN, MB_BITS, MOST_GAINS, MOST_SETS, MOST_SPLINES, SDR_TARGET, SPLINE_FIELDS, SPLINE_ORDER, TARGET_NITS,
  carriesMb, copyFromFirst, draftOf, faultsByField, firstSpline, mbValues, mostCode, previewParams, referenceOf, resetToReference, sameValue,
  toCode, toNumber, valueOf, withMode, withSet, withTarget, withTargetNits, withoutBase, withoutTarget, type FieldSpec, type VividDraft,
} from './model';
import { useVividPreview } from './useVividPreview';
import { VividPlot, basisStatistics } from './VividPlot';
import { useVividText, type VividText } from './words';

export interface VividPanelProps {
  bridge: Pick<EngineBridge, 'call'>;
  /** The `vivid` of the `hdr` of `render.start`, as the page holds it; none where it holds none yet. */
  value: RenderVivid | undefined;
  /** The `vivid` that the panel now shows, for the page to keep. */
  onChange: (value: RenderVivid) => void;
  /** The timeline that is exported, and the frame of it that the playhead is at: the frame that is measured. */
  timeline: string;
  frame: number;
  /**
   * Why the export as it is set cannot carry HDR Vivid (it is not HEVC of 10 bits of an output of
   * PQ into `.mp4` or `.mov`), in the reader's language: shown, with everything disabled.
   */
  disabledReason?: string | null;
  /** The session of the page and the revision of its project, where it has them: a project that changed is measured again. */
  session?: number;
  revision?: number;
}

const noop = () => {};
/** Light as it is read: whole nits from 100, a decimal from 1, three below. */
const nits = (value: number) => value >= 100 ? value.toFixed(0) : value >= 1 ? value.toFixed(1) : value.toFixed(3);
const SPLINE_NAMES: Record<keyof typeof SPLINE_FIELDS, string> = { th: 'TH', delta1: 'Delta1', delta2: 'Delta2', strength: 'Strength' };

/**
 * The panel of HDR Vivid of the Deliver page: whether its metadata is written, of which
 * statistics, with which curve, for which displays, and of a curve of the user's own the
 * parameters of each set as the syntax has them (T/UWA 005.1, 7.3), each as a number with its
 * code beside it. Its plot is drawn from what the engine measures of the frame at the playhead
 * and makes of it (`render.hdr.preview`); what the engine says wrong is marked at its field.
 *
 * It is named "HDR Vivid metadata (uncertified)", says that the bitstream alone was checked, and
 * shows no logo.
 */
export function VividPanel(props: VividPanelProps) {
  const t = useVividText();
  const id = useId();
  // What the page holds is what is shown. A value changed from outside is taken, with what the
  // panel held beside it: the displays and the sets of a curve that is not chosen now.
  const [held, setHeld] = useState(() => ({ value: props.value, draft: draftOf(props.value) }));
  let draft = held.draft;
  if (!sameValue(held.value, props.value)) {
    draft = sameValue(props.value, valueOf(held.draft)) ? held.draft : draftOf(props.value, held.draft);
    setHeld({ value: props.value, draft });
  }
  const change = (next: VividDraft) => {
    const value = valueOf(next);
    setHeld({ value, draft: next });
    props.onChange(value);
  };
  const disabled = Boolean(props.disabledReason);
  const off = disabled || !draft.enabled;
  const { preview, problem, pending } = useVividPreview(props.bridge,
    off ? null : previewParams(draft, props.timeline, props.frame), { session: props.session, revision: props.revision });
  const faults = faultsByField(preview?.faults);
  const fault = (path: string) => faults.has(path) && <span className="vivid-fault" role="alert" data-fault={path}>{faults.get(path)}</span>;

  /** A number of the syntax: shown as the number that its code is, with the code beside it. */
  const number = (path: string, label: string, field: FieldSpec, code: number, neutral: number, commit: (code: number) => void, sign = 1) =>
    <div className="vivid-field" key={path} data-invalid={faults.has(path) || undefined}>
      <NumberControl name={label} field={`vivid-${path}`} value={code} neutral={neutral} low={0} high={mostCode(field)}
        digits={field.digits} perPx={Math.max(mostCode(field) / 400, 0.05)} disabled={off}
        shown={{ to: each => sign * toNumber(field, each), from: each => toCode(field, sign * each) }}
        onPreview={noop} onCommit={value => commit(Math.round(value))} onCancel={noop} />
      <span className="vivid-code mono" title={t('Code')} data-code={path}>{code}</span>
      {fault(path)}
    </div>;
  /** A choice of the syntax among a few values; a value that is none of them is shown as it is. */
  const select = (path: string, label: string, value: number, options: readonly (readonly [number, string])[], commit: (value: number) => void) =>
    <label className="vivid-field" key={path} data-invalid={faults.has(path) || undefined}>
      <span className="vivid-name">{label}</span>
      <select aria-label={label} data-field={`vivid-${path}`} value={String(value)} disabled={off} onChange={event => commit(Number(event.target.value))}>
        {!options.some(([each]) => each === value) && <option value={String(value)}>{value}</option>}
        {options.map(([each, name]) => <option key={each} value={String(each)}>{name}</option>)}
      </select>
      {fault(path)}
    </label>;
  const choice = <K extends string>(name: VividText, group: string, options: readonly (readonly [K, VividText])[], chosen: K, choose: (key: K) => void) =>
    <div className="vivid-row" role="radiogroup" aria-label={t(name)}>
      <span className="vivid-name">{t(name)}</span>
      {options.map(([key, label]) => <label key={key} className="vivid-choice">
        <input type="radio" name={`${id}-${group}`} value={key} checked={chosen === key} disabled={off} onChange={() => choose(key)} />{t(label)}
      </label>)}
    </div>;

  const chooseCurve = (curve: VividDraft['curve']) => {
    let next: VividDraft = { ...draft, curve };
    // A set that says nothing yet begins as the curve of its display, where the engine told it.
    if (curve === 'given') {
      draft.sets.forEach((set, at) => {
        if (!set.base && !set.splines?.length) next = resetToReference(next, at, referenceOf(preview, at)?.base);
      });
    }
    change(next);
  };
  const setBase = (at: number, patch: Partial<RenderVividBase>) =>
    change(withSet(draft, at, set => set.base ? { ...set, base: { ...set.base, ...patch } } : set));
  const setSplines = (at: number, make: (splines: RenderVividSpline[]) => RenderVividSpline[]) =>
    change(withSet(draft, at, set => ({ ...set, splines: make(set.splines ?? []) })));
  const setSpline = (at: number, which: number, make: (spline: RenderVividSpline) => RenderVividSpline) =>
    setSplines(at, splines => splines.map((spline, index) => index === which ? make(spline) : spline));

  const base = (at: number, set: RenderVividSet, values: RenderVividBase) => {
    const reference = referenceOf(preview, at)?.base;
    const path = (field: string) => `sets[${at}].base.${field}`;
    // The factor of adjustment is negative of the modes 2 and 6 (7.4.19).
    const sign = values.delta_mode === 2 || values.delta_mode === 6 ? -1 : 1;
    return <div className="vivid-base" role="group" aria-label={`${t('Base curve')} ${at + 1}`}>
      {BASE_ORDER.map(field => number(path(field), field, BASE_FIELDS[field], values[field] ?? 0, reference?.[field] ?? values[field] ?? 0, code => setBase(at, { [field]: code } as Partial<RenderVividBase>)))}
      {select(path('k1'), 'K1', values.k1, [[0, '0'], [1, '1']], k1 => setBase(at, { k1: k1 as 0 | 1 }))}
      {select(path('k2'), 'K2', values.k2, [[0, '0'], [1, '1']], k2 => setBase(at, { k2: k2 as 0 | 1 }))}
      {select(path('k3'), 'K3', values.k3, [[1, '1'], [2, t('Maximum of the frame')]], k3 => setBase(at, { k3: k3 as 1 | 2 }))}
      {select(path('delta_mode'), t('Adjustment mode'), values.delta_mode ?? 0, [0, 1, 2, 3, 4, 5, 6, 7].map(mode => [mode, String(mode)] as const),
        delta_mode => setBase(at, { delta_mode }))}
      {number(path('delta'), 'Delta', BASE_FIELDS.delta, values.delta ?? 0, 0, delta => setBase(at, { delta }), sign)}
      <button type="button" className="vivid-button" disabled={off} onClick={() => change(withSet(draft, at, withoutBase))}>{t('Remove base curve')}</button>
      {set.target === SDR_TARGET && <p className="vivid-hint">{t('A set for SDR is checked and not drawn.')}</p>}
    </div>;
  };

  const spline = (at: number, which: number, values: RenderVividSpline) => {
    const path = (field: string) => `sets[${at}].splines[${which}].${field}`;
    const mb = values.mb === undefined ? null : mbValues(values.mode, values.mb);
    return <div className="vivid-spline" key={which} role="group" aria-label={`${t('Spline')} ${which + 1}`} data-spline={which}>
      {select(path('mode'), t('Mode'), values.mode, [0, 1, 2, 3].map(mode => [mode, String(mode)] as const),
        mode => setSpline(at, which, each => withMode(each, mode as RenderVividSpline['mode'])))}
      {(carriesMb(values.mode) || values.mb !== undefined) && <div className="vivid-field" data-invalid={faults.has(path('mb')) || undefined}>
        <NumberControl name="MB" field={`vivid-${path('mb')}`} value={values.mb ?? 0} neutral={0} low={0} high={2 ** MB_BITS - 1} digits={0} perPx={0.6} disabled={off}
          onPreview={noop} onCommit={code => setSpline(at, which, each => ({ ...each, mb: Math.round(code) }))} onCancel={noop} />
        {mb && <span className="vivid-code mono">{t('Slope')} {mb.slope.toFixed(3)}{mb.offset !== null && ` · ${t('Offset')} ${mb.offset.toFixed(3)}`}</span>}
        {fault(path('mb'))}
      </div>}
      {SPLINE_ORDER.map(field => number(path(field), field === 'strength' ? t('Strength') : SPLINE_NAMES[field], SPLINE_FIELDS[field], values[field],
        field === 'strength' ? 128 : 0, code => setSpline(at, which, each => ({ ...each, [field]: code }) as RenderVividSpline)))}
      <button type="button" className="vivid-button" disabled={off} aria-label={`${t('Remove spline')} ${which + 1}`}
        onClick={() => setSplines(at, splines => splines.filter((_, index) => index !== which))}>{t('Remove spline')}</button>
    </div>;
  };

  const sets: ReactNode = draft.curve === 'given' && draft.sets.map((set, at) => {
    const reference = referenceOf(preview, at)?.base;
    return <fieldset key={at} className="vivid-set" data-set={at} disabled={off}>
      <legend>{t('Display')} {at + 1} · {draft.targets[at]} nits <span className="vivid-code mono" data-code={`sets[${at}].target`}>{valueOf(draft).sets?.[at]?.target}</span></legend>
      {fault(`sets[${at}].target`)}
      <div className="vivid-actions">
        <button type="button" className="vivid-button" disabled={off || !reference} onClick={() => change(resetToReference(draft, at, reference))}>{t('Reset to reference')}</button>
        {at > 0 && <button type="button" className="vivid-button" disabled={off} onClick={() => change(copyFromFirst(draft, at))}>{t('Copy from the first set')}</button>}
      </div>
      {set.base ? base(at, set, set.base) : <p className="vivid-hint">{t('No base curve: the display makes its own.')}</p>}
      {fault(`sets[${at}].base`)}
      <div className="vivid-splines" role="group" aria-label={`${t('Splines')} ${at + 1}`}>
        <span className="vivid-name">{t('Splines')}</span>
        {(set.splines ?? []).map((each, which) => spline(at, which, each))}
        {fault(`sets[${at}].splines`)}
        {(set.splines?.length ?? 0) < MOST_SPLINES && <button type="button" className="vivid-button" disabled={off}
          onClick={() => setSplines(at, splines => [...splines, firstSpline()])}>{t('Add spline')}</button>}
      </div>
    </fieldset>;
  });

  const statistics = preview ? basisStatistics(preview) : null;
  return <section className="vivid-panel" aria-label={t('HDR Vivid metadata (uncertified)')} data-disabled={disabled || undefined}>
    <h3 className="vivid-title">{t('HDR Vivid metadata (uncertified)')}</h3>
    <p className="vivid-note">{t('Only the bitstream is checked here: no HDR Vivid display was used.')}</p>
    {props.disabledReason && <p className="vivid-disabled" role="note">{props.disabledReason}</p>}
    <fieldset className="vivid-body" disabled={disabled}>
      <label className="vivid-choice vivid-enable">
        <input type="checkbox" checked={draft.enabled} disabled={disabled} onChange={event => change({ ...draft, enabled: event.target.checked })} />{t('Write HDR Vivid metadata')}
      </label>
      <fieldset className="vivid-settings" disabled={off}>
        {choice('Statistics', 'statistics', [['frame', 'Per frame'], ['scene', 'Per scene']] as const, draft.statistics, statistics => change({ ...draft, statistics }))}
        {draft.statistics === 'scene' && <p className="vivid-hint">{t('Per scene draws the video once more before it is written.')}</p>}
        {choice('Curve', 'curve', [['display', "Display's own"], ['base', 'Base'], ['given', 'Custom']] as const, draft.curve, chooseCurve)}
        <div className="vivid-row vivid-targets" role="group" aria-label={t('Target displays')}>
          <span className="vivid-name">{t('Target displays')}</span>
          {draft.targets.map((each, at) => <span key={at} className="vivid-target" data-set={at}>
            <NumberControl name={`${t('Display')} ${at + 1} ${t('Peak')}`} label={`${t('Display')} ${at + 1}`} field={`vivid-target-${at}`} value={each} neutral={FIRST_TARGET}
              low={TARGET_NITS.low} high={TARGET_NITS.high} digits={0} perPx={5} disabled={off}
              onPreview={noop} onCommit={value => change(withTargetNits(draft, at, value))} onCancel={noop} />
            <span className="vivid-unit">nits</span>
            {draft.targets.length > 1 && <button type="button" className="vivid-button" disabled={off} aria-label={`${t('Remove display')} ${at + 1}`}
              onClick={() => change(withoutTarget(draft, at))}>−</button>}
          </span>)}
          {draft.targets.length < MOST_SETS && <button type="button" className="vivid-button" disabled={off} onClick={() => change(withTarget(draft))}>{t('Add display')}</button>}
          {fault('targets')}
        </div>
        {preview
          ? <VividPlot preview={preview} custom={draft.curve === 'given'} t={t} />
          : <p className="vivid-waiting" role={problem ? 'alert' : 'status'}>{problem ?? (off ? '' : t(pending ? 'Measuring' : 'The preview is not available.'))}</p>}
        {preview && <p className="vivid-hint">{t('Only the base curve is drawn: the splines that a display adds are not.')}</p>}
        {preview && statistics && <dl className="vivid-readout" data-pending={pending || undefined}>
          {([['Minimum', statistics.minimum], ['Average', statistics.average], ['Maximum', statistics.maximum]] as const).map(([name, level]) =>
            <div key={name} data-statistic={name.toLowerCase()}><dt>{t(name)}</dt><dd>{nits(level.nits)} nits <span className="vivid-code mono">{level.code}</span></dd></div>)}
          <div data-statistic="variance"><dt>{t('Variance')}</dt><dd>PQ {statistics.variance.pq.toFixed(3)} <span className="vivid-code mono">{statistics.variance.code}</span></dd></div>
          <div data-statistic="light"><dt>{t('Frame light')}</dt><dd>{nits(preview.light.max)} / {nits(preview.light.average)} nits</dd></div>
          <div data-statistic="scene"><dt>{t('Scene')}</dt><dd>{preview.scene.index + 1} · {preview.scene.from}–{preview.scene.to - 1}
            {preview.scene.drawn !== undefined && ` · ${preview.scene.drawn} ${t('Frames')}`}</dd></div>
          <div data-statistic="size"><dt>{t('Measured at')}</dt><dd>{preview.width} × {preview.height}</dd></div>
        </dl>}
        {sets}
        {fault('sets')}
        <div className="vivid-row vivid-gains" role="group" aria-label={t('Saturation gains')}>
          <span className="vivid-name">{t('Saturation gains')}</span>
          {draft.saturation.map((code, at) => <span key={at} className="vivid-gain">
            {number(`saturation[${at}]`, `${t('Gain')} ${at + 1}`, GAIN, code, 128, next => change({ ...draft, saturation: draft.saturation.map((each, index) => index === at ? next : each) }))}
            <button type="button" className="vivid-button" disabled={off} aria-label={`${t('Remove gain')} ${at + 1}`}
              onClick={() => change({ ...draft, saturation: draft.saturation.filter((_, index) => index !== at) })}>−</button>
          </span>)}
          {draft.saturation.length < MOST_GAINS && <button type="button" className="vivid-button" disabled={off} onClick={() => change({ ...draft, saturation: [...draft.saturation, 128] })}>{t('Add gain')}</button>}
          {fault('saturation')}
        </div>
      </fieldset>
    </fieldset>
  </section>;
}

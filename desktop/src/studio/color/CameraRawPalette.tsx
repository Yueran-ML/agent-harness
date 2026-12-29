import { useId, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { RotateCcw } from 'lucide-react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import { callEngine, type CameraRaw, type Clip, type Media, type PluginSettingValue, type RawGot, type RawLevel, type Timeline } from '../engine';
import { RawStatusContext, rawTooltip } from '../media/rawStatus';
import { useAudioGesture } from '../timeline/useAudioGesture';
import {
  forceOf, fromOf, mediaOfClip, numberOf, placeOp, placesOf, rawControls, rawGroups, resetOp, setOp, settableNow, settingsForClips,
  valueOf, type RawControl, type RawFrom, type RawPlaces, type RawSaid, type RawSubject,
} from './cameraRaw';
import './cameraRaw.css';

/** How long the palette waits after the project last changed before it asks the engine again what the project sets for the source. */
const ASK_AGAIN_MS = 400;

/** What a control does with what is done to it: a slider's drag is begun, moved and ended; a click or a key changes it at once. */
export interface RawFieldEvents {
  begin: (id: string) => void;
  move: (id: string, value: number) => void;
  end: () => void;
  set: (id: string, value: PluginSettingValue) => void;
}

/**
 * One control of camera raw, made of a setting that the plugin describes: a slider (with its number
 * beside it), a check box or a menu. `from` is where its value comes from, which is shown beside its
 * name; where it is set at a place of the project, the button beside it takes it away from there.
 */
export function RawField({ control, value, from, disabled, events, onReset }: {
  control: RawControl; value: PluginSettingValue | undefined; from: RawFrom | null; disabled: boolean;
  events: RawFieldEvents; onReset: (() => void) | null;
}) {
  const words = useWords();
  const labels = words.label.studio.cameraRaw;
  const { spec } = control;
  const name = spec.label ?? spec.id;
  const id = 'camera-raw-' + useId() + '-' + spec.id;
  let input: ReactNode;
  if (control.kind === 'slider') {
    const number = numberOf(value, control.min, control.max);
    input = <>
      <input id={id} type="range" min={control.min} max={control.max} step={control.step} value={number} disabled={disabled}
        data-test={`raw-slider-${spec.id}`}
        onKeyDown={event => { if (!event.repeat && /^(Arrow|Home|End|Page)/.test(event.key)) events.begin(spec.id); }}
        onKeyUp={event => { if (/^(Arrow|Home|End|Page)/.test(event.key)) events.end(); }}
        onPointerDown={() => events.begin(spec.id)} onChange={event => events.move(spec.id, Number(event.currentTarget.value))}
        onPointerUp={events.end} onPointerCancel={events.end} onLostPointerCapture={events.end} onBlur={events.end} />
      <output className="camera-raw-number" htmlFor={id}>{`${Number(number.toFixed(3))}${spec.unit ? ` ${spec.unit}` : ''}`}</output>
    </>;
  } else if (control.kind === 'check') {
    input = <input id={id} type="checkbox" checked={value === true} disabled={disabled} data-test={`raw-check-${spec.id}`}
      onChange={event => events.set(spec.id, event.currentTarget.checked)} />;
  } else {
    const chosen = typeof value === 'string' ? value : '';
    input = <select id={id} className="field" value={chosen} disabled={disabled} data-test={`raw-menu-${spec.id}`}
      onChange={event => events.set(spec.id, event.currentTarget.value)}>
      {!control.options.some(option => option.value === chosen) && <option value="" disabled>{chosen}</option>}
      {control.options.map(option => <option key={option.value} value={option.value}>{option.label}</option>)}
    </select>;
  }
  return <div className="camera-raw-field" data-test={`raw-field-${spec.id}`} data-from={from ?? undefined}>
    <label className="camera-raw-name" htmlFor={id}>{name}</label>
    <div className="camera-raw-input">{input}</div>
    {from !== null && <span className="camera-raw-level" data-level={from} data-test={`raw-level-${spec.id}`}>{labels.levels[from]}</span>}
    {onReset !== null && <button type="button" className="icon-btn camera-raw-reset" disabled={disabled} title={words.hint.studio.cameraRaw.reset}
      aria-label={`${labels.reset} ${name}`} data-test={`raw-reset-${spec.id}`} onClick={onReset}><RotateCcw size={12} /></button>}
  </div>;
}

/** What the palette asks the engine of the current clip: what its source says of the file, and what the project sets for that source. */
function useRawGot(bridge: Pick<EngineBridge, 'call'>, session: number, revision: number, clip: string | null, raw: boolean, state: string | undefined,
  onFailure: (failure: unknown) => void) {
  const [got, setGot] = useState<RawGot | null>(null);
  const [asking, setAsking] = useState(false);
  const latest = useRef(0);
  const failed = useRef(onFailure);
  failed.current = onFailure;
  // Asked at once of a clip that becomes current, and of one whose plugin changed state; after a pause in the project's changes, again.
  const ask = (delay: number) => {
    const mine = ++latest.current;
    if (clip === null || !raw) { setGot(null); setAsking(false); return undefined; }
    setAsking(true);
    const run = () => {
      void callEngine(bridge, 'raw.get', { clip }, { expectedSession: session }).then(
        // An engine that answers something else (an older one, a stand-in of a test) is taken as one whose plugin says nothing.
        answer => { if (latest.current === mine) { setGot(answer?.settings === undefined ? null : answer); setAsking(false); } },
        failure => { if (latest.current === mine) { setGot(null); setAsking(false); failed.current(failure); } },
      );
    };
    if (delay === 0) { run(); return undefined; }
    const timer = setTimeout(run, delay);
    return () => clearTimeout(timer);
  };
  useEffect(() => { setGot(null); return ask(0); }, [bridge, session, clip, raw, state]);
  const first = useRef(true);
  useEffect(() => {
    if (first.current) { first.current = false; return undefined; }
    return ask(ASK_AGAIN_MS);
  }, [revision]);
  return { got: got !== null && got.clip === clip ? got : null, asking };
}

/**
 * The Camera Raw palette of the Color page (Reference Manual 20, pp. 3052–3057), the first of the
 * left palettes, for the current clip where it is camera raw. Its controls are made of what the
 * plugin of the clip says it can set (`said.specs` of `raw.get`); each shows where its value comes
 * from (the clip, its media, the project's default for the source, or the file), and is set at the
 * place chosen at the top: the clip (as Resolve keeps these settings with the clip), all the clips
 * of its media (written into the sidecar beside the file), or the project's default for its source.
 * The button beside a value takes it away from the place it is set at, so that the place below it
 * shows. A slider dragged is one gesture and one step to undo; a check box, a menu and a key are one
 * transaction each. Use Settings gives the settings of the clip to the selected clips with it whose
 * media the same plugin reads, as one transaction.
 *
 * Where the plugin cannot be used, the palette says why, as `raw.status` tells it, and shows what the
 * project keeps, which cannot be changed until the plugin is there. Decode Quality is shown as the
 * engine does it: the timeline monitor picks the tier by the size of the timeline (no method sets it).
 */
export function CameraRawPalette({ bridge, session, revision, timeline, clip, chosen, media, onFailure, photo = false }: {
  bridge: Pick<EngineBridge, 'call'>; session: number; revision: number;
  timeline: Timeline | null; clip: Clip | null;
  /** The selected clips on the page with the current one, which Use Settings gives its settings to. */
  chosen: readonly Clip[];
  media: ReadonlyMap<string, Media>;
  onFailure: (failure: unknown) => void;
  /** Whether the page grades photos, which have no camera raw here. */
  photo?: boolean;
}) {
  const words = useWords();
  const labels = words.label.studio.cameraRaw;
  const said = words.hint.studio.cameraRaw;
  const { states } = useContext(RawStatusContext);
  const mediaId = photo ? null : mediaOfClip(clip);
  const state = mediaId === null ? undefined : states.get(mediaId);
  const raw = state !== undefined;
  const { got, asking } = useRawGot(bridge, session, revision, photo ? null : clip?.id ?? null, raw, state?.state, onFailure);
  const [target, setTarget] = useState<RawLevel>('clip');
  const [dragged, setDragged] = useState<{ id: string; value: number } | null>(null);
  const gesture = useAudioGesture({
    bridge, session, revision, identity: JSON.stringify(['camera-raw', timeline?.id ?? null, clip?.id ?? null, target]), locked: false, onFailure,
  });
  const places: RawPlaces = placesOf(clip, mediaId === null ? undefined : media.get(mediaId), got?.settings.project);
  const blocked = useRef(false);
  const begun = useRef<CameraRaw | null>(null);
  const saidNow: RawSaid | null = got?.said ?? null;
  const controls = useMemo(() => rawControls(saidNow?.specs ?? [], saidNow?.format ?? null), [saidNow]);

  if (photo) return <p className="caption color-empty" data-test="raw-photo">{said.photo}</p>;
  if (clip === null || timeline === null) return <p className="caption color-empty" data-test="raw-no-clip">{said.noClip}</p>;
  if (state === undefined || mediaId === null) return <p className="caption color-empty" data-test="raw-not-raw">{said.notRaw}</p>;

  const source = got?.source ?? state.plugin.id;
  const subject: RawSubject = { timeline: timeline.id, clip: clip.id, media: mediaId, source };
  const usable = state.state === 'available' && saidNow !== null;

  if (!usable) {
    // What the project keeps, by the ids of the settings, since the plugin cannot say their names.
    const force = forceOf(places);
    const ids = Object.keys(force).sort();
    return <div className="camera-raw" data-test="raw-unavailable">
      {asking && got === null && state.state === 'available'
        ? <p className="caption" role="status" data-test="raw-asking">{said.asking}</p>
        : <>
          <p className="caption" role="status">{said.unavailable}</p>
          {(state.state !== 'available' || state.sound) && <p className="caption camera-raw-why" data-test="raw-why">{rawTooltip(words, state)}</p>}
        </>}
      <h4 className="overline">{labels.stored}</h4>
      <dl className="camera-raw-stored" data-test="raw-stored">
        {ids.map(id => <div key={id} data-test={`raw-stored-${id}`}>
          <dt>{id}</dt><dd>{String(force[id])}</dd>
          <span className="camera-raw-level" data-level={fromOf(places, id)}>{labels.levels[fromOf(places, id)]}</span>
        </div>)}
      </dl>
    </div>;
  }

  const events: RawFieldEvents = {
    begin: () => {
      // What the place held as the drag began, which a cancel puts back.
      begun.current = places[target];
      blocked.current = !gesture.start([placeOp(subject, target, places[target])]);
    },
    move: (id, value) => {
      if (blocked.current) return;
      if (gesture.active()) {
        // Each move sets the place whole, from what it held as the drag began.
        gesture.preview([setOp(subject, { ...places, [target]: begun.current }, target, id, value)]);
        setDragged({ id, value });
      } else gesture.commit([setOp(subject, places, target, id, value)]);
    },
    end: () => { if (!blocked.current && gesture.active()) gesture.end(); blocked.current = false; setDragged(null); },
    set: (id, value) => gesture.commit([setOp(subject, places, target, id, value)]),
  };
  const others = chosen.filter(each => each.id !== clip.id && states.get(mediaOfClip(each) ?? '')?.plugin.id === source);
  const sizes = saidNow.sizes;

  return <div className="camera-raw" data-test="raw-palette">
    <div className="color-palette-head camera-raw-head">
      <span className="caption">{labels.setAt}</span>
      <div className="color-modes" role="radiogroup" aria-label={labels.setAt}>
        {(['clip', 'media', 'project'] as const).map(each => <button key={each} type="button" role="radio" aria-checked={target === each}
          className="color-mode" data-test={`raw-target-${each}`} title={said[each]} onClick={() => setTarget(each)}>{labels.targets[each]}</button>)}
      </div>
      <button type="button" className="btn camera-raw-use" disabled={others.length === 0} title={said.useSettings} data-test="raw-use-settings"
        onClick={() => gesture.commit(settingsForClips(timeline.id, forceOf(places), others))}>
        {others.length > 0 ? `${labels.useSettings} (${others.length})` : labels.useSettings}
      </button>
    </div>
    {controls.length === 0 && <p className="caption color-empty">{said.noSettings}</p>}
    {rawGroups(controls).map(({ group, controls: inGroup }) => <section key={group} className="camera-raw-group" aria-label={group || labels.settings}>
      {group !== '' && <h4 className="overline">{group}</h4>}
      {inGroup.map(control => {
        const { spec } = control;
        const from = fromOf(places, spec.id);
        const value = dragged?.id === spec.id ? dragged.value : valueOf(places, saidNow, spec);
        const reset = resetOp(subject, places, from, spec.id);
        return <RawField key={spec.id} control={control} value={value} from={from} disabled={!settableNow(spec, places, saidNow)}
          events={events} onReset={reset === null ? null : () => gesture.commit([reset])} />;
      })}
    </section>)}
    {sizes.length > 0 && <section className="camera-raw-group" aria-label={labels.decodeQuality} data-test="raw-decode">
      <div className="camera-raw-field">
        <span className="camera-raw-name">{labels.decodeQuality}</span>
        <div className="camera-raw-input"><span>{labels.automatic}</span></div>
      </div>
      <p className="caption">{sizes.map(size => `${labels.tiers[size.tier]} ${size.width}×${size.height}`).join(' · ')}</p>
      <p className="caption">{said.decode}</p>
    </section>}
  </div>;
}

import { contextClick } from '../clicks';
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import { RotateCcw } from 'lucide-react';
import { useWords } from '../../app/locale';
import { joinWords } from '../../messages/spacing';
import { Sheet } from '../../app/Sheet';
import type { EngineBridge } from '../../bridge';
import {
  callEngine, newPhotoBasic, PHOTO_BASIC, photoBasicNode, photoBasicOf, presetIsLive, setPhotoBasic, type Op, type Photo,
  type PhotoBasic, type PhotoBasicSetting, type ScopeStatistics,
} from '../engine';
import type { Change } from '../timeline/commands';
import { useAudioGesture } from '../timeline/useAudioGesture';
import { adjustLayerOf, filled, layerName } from './layers/layers';
import { appliedName } from './presets';
import { SLIDER_GROUPS } from './settings';
import './layers/layers.css';

/** How a slider of the Photo tab is shown and stepped: its decimals, and what an arrow key adds (a tenth of it with Shift). */
export const SLIDER_STEPS: Readonly<Record<PhotoBasicSetting, { digits: number; step: number }>> = Object.fromEntries(
  PHOTO_BASIC.map(slider => [slider.name, slider.name === 'exposure' ? { digits: 2, step: 0.05 } : { digits: 0, step: 1 }]),
) as Record<PhotoBasicSetting, { digits: number; step: number }>;
/** How much finer a drag or an arrow key goes with Shift held, as the faders of the studio go. */
export const FINE = 0.1;
/** How many bins the histogram has, and how long after the look of the photo changes it is asked for. */
export const HISTOGRAM_BINS = 64;
export const HISTOGRAM_MS = 250;

const BOUNDS = new Map(PHOTO_BASIC.map(slider => [slider.name, slider]));

/** A value of slider `name` kept to its bounds and to the hundredth (Exposure) or the tenth (the others) that it is moved by. */
export function keptValue(name: PhotoBasicSetting, value: number): number {
  const { low, high } = BOUNDS.get(name)!;
  const places = name === 'exposure' ? 100 : 10;
  const kept = Math.round(Math.min(high, Math.max(low, value)) * places) / places;
  // −0 is not 0 to the engine's bits.
  return kept === 0 ? 0 : kept;
}

/** A value of slider `name` as the Photo tab writes it: Exposure to the hundredth with its sign, the others whole, or to the tenth. */
export function sliderText(name: PhotoBasicSetting, value: number): string {
  const { digits } = SLIDER_STEPS[name];
  const shown = digits > 0 || Number.isInteger(value) ? value.toFixed(digits) : value.toFixed(1);
  return value > 0 ? `+${shown}` : shown === '-0' || shown === '-0.00' ? shown.slice(1) : shown;
}

/** What an arrow or a page key does to a slider: the value it goes to, or null where it does nothing. */
export function keyed(name: PhotoBasicSetting, value: number, key: string, shift: boolean): number | null {
  const { low, high } = BOUNDS.get(name)!;
  const step = SLIDER_STEPS[name].step * (shift ? FINE : 1);
  switch (key) {
    case 'ArrowRight': case 'ArrowUp': return keptValue(name, value + step);
    case 'ArrowLeft': case 'ArrowDown': return keptValue(name, value - step);
    case 'PageUp': return keptValue(name, value + step * 10);
    case 'PageDown': return keptValue(name, value - step * 10);
    case 'Home': return low;
    case 'End': return high;
    default: return null;
  }
}

/** The sliders of `basic` that are not 0. */
function moved(basic: PhotoBasic): PhotoBasicSetting[] {
  return PHOTO_BASIC.filter(slider => basic[slider.name] !== 0).map(slider => slider.name);
}

/**
 * A slider of the Photo tab, as Lightroom's Basic panel has one: its name, a field with its value, and a track. The track is dragged
 * (finer with Shift held, as the faders of the studio are) or clicked where the value is to go; the arrow keys step it (a tenth with
 * Shift), Page Up and Page Down ten steps, Home and End to its ends; a double click on the name or the track puts it back to 0, and
 * the field takes a value typed (Enter sets it, Escape puts it back). A drag, or a run of keys, is one step to undo.
 */
function BasicSlider({ name, label, value, disabled, mark, onStart, onPreview, onEnd, onCancel, onCommit }: {
  name: PhotoBasicSetting; label: string; value: number; disabled: boolean;
  /** Where the last preset applied set it, and is as it left it: what is said of that. */
  mark: string | null;
  onStart: () => boolean; onPreview: (value: number) => void; onEnd: () => void; onCancel: () => void; onCommit: (value: number) => void;
}) {
  const words = useWords();
  const id = useId();
  const { low, high, default: neutral } = BOUNDS.get(name)!;
  const track = useRef<HTMLDivElement>(null);
  const drag = useRef<{ pointer: number; x: number; value: number } | null>(null);
  const keys = useRef<{ value: number } | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const shown = draft ?? sliderText(name, value);
  const share = (each: number) => (Math.min(high, Math.max(low, each)) - low) / (high - low);
  const fromX = (x: number) => {
    const box = track.current?.getBoundingClientRect();
    return box === undefined || box.width <= 0 ? value : keptValue(name, low + ((x - box.left) / box.width) * (high - low));
  };
  const perPixel = () => (high - low) / Math.max(1, track.current?.getBoundingClientRect().width || 200);
  const down = (event: PointerEvent<HTMLDivElement>) => {
    if (disabled || event.button !== 0 || contextClick(event) || drag.current !== null) return;
    event.preventDefault();
    event.currentTarget.focus();
    if (!onStart()) return;
    // A click on the track away from the thumb puts the value there; a drag goes on from it.
    const onThumb = event.target instanceof Element && event.target.closest('.photo-slider-thumb') !== null;
    const start = onThumb ? value : fromX(event.clientX);
    drag.current = { pointer: event.pointerId, x: event.clientX, value: start };
    event.currentTarget.setPointerCapture?.(event.pointerId);
    if (start !== value) onPreview(start);
  };
  const move = (event: PointerEvent<HTMLDivElement>) => {
    const now = drag.current;
    if (now === null || now.pointer !== event.pointerId) return;
    const next = keptValue(name, now.value + (event.clientX - now.x) * perPixel() * (event.shiftKey ? FINE : 1));
    drag.current = { ...now, x: event.clientX, value: next };
    if (next !== value) onPreview(next);
  };
  const up = (event: PointerEvent<HTMLDivElement>) => {
    const now = drag.current;
    if (now === null || now.pointer !== event.pointerId) return;
    drag.current = null;
    if (event.currentTarget.hasPointerCapture?.(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    onEnd();
  };
  // The pointer taken away otherwise (another window, a touch that stopped) ends the drag where it is.
  const lost = () => {
    if (drag.current === null) return;
    drag.current = null;
    onEnd();
  };
  const cancel = () => {
    if (drag.current === null && keys.current === null) return;
    drag.current = null;
    keys.current = null;
    onCancel();
  };
  const keyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (disabled || event.nativeEvent.isComposing) return;
    if (event.key === 'Escape' && (drag.current !== null || keys.current !== null)) {
      event.preventDefault();
      event.stopPropagation();
      cancel();
      return;
    }
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    const next = keyed(name, keys.current?.value ?? value, event.key, event.shiftKey);
    if (next === null) return;
    // The key is the slider's: the arrows and Home and End do not go along the videostrip meanwhile.
    event.preventDefault();
    if (keys.current === null) {
      if (drag.current !== null || !onStart()) return;
      keys.current = { value };
    }
    keys.current.value = next;
    onPreview(next);
  };
  const keyUp = () => {
    if (keys.current === null) return;
    keys.current = null;
    onEnd();
  };
  const send = () => {
    if (draft === null) return;
    const read = Number(draft.normalize('NFKC').trim().replace('−', '-').replace(/[,。、]/g, '.').replace(/^\+/, ''));
    setDraft(null);
    if (draft.trim() === '' || !Number.isFinite(read)) return;
    const next = keptValue(name, read);
    if (next !== value) onCommit(next);
  };
  const from = share(neutral);
  const to = share(value);
  return <div className="photo-slider" data-slider={name} data-changed={value !== neutral || undefined} data-test={`basic-${name}`}>
    <label className="photo-slider-name" htmlFor={`${id}-value`} onDoubleClick={(event) => {
      event.preventDefault();
      if (!disabled && value !== neutral) onCommit(neutral);
    }}>
      <span>{label}</span>
      {mark !== null && <span className="photo-slider-mark" role="img" aria-label={mark} title={mark} data-test={`basic-mark-${name}`} />}
    </label>
    <input id={`${id}-value`} className="photo-slider-value mono" type="text" inputMode="decimal" autoComplete="off" spellCheck={false}
      aria-label={joinWords(label, words.label.studio.photoPage.basic.value)} value={shown} disabled={disabled}
      onFocus={event => event.currentTarget.select()} onChange={event => setDraft(event.target.value)} onBlur={send}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (event.key === 'Enter' && !event.nativeEvent.isComposing) { event.preventDefault(); event.currentTarget.blur(); }
        else if (event.key === 'Escape' && draft !== null) { event.preventDefault(); event.stopPropagation(); setDraft(null); }
      }} data-test={`basic-value-${name}`} />
    <div ref={track} className="photo-slider-track" role="slider" tabIndex={disabled ? -1 : 0} aria-label={label}
      aria-valuemin={low} aria-valuemax={high} aria-valuenow={value} aria-valuetext={sliderText(name, value)}
      aria-disabled={disabled || undefined} data-disabled={disabled || undefined}
      onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={cancel} onLostPointerCapture={lost}
      onKeyDown={keyDown} onKeyUp={keyUp} onBlur={keyUp}
      onDoubleClick={event => {
          event.preventDefault();
          if (!disabled && value !== neutral && event.target instanceof Element && event.target.closest('.photo-slider-thumb')) onCommit(neutral);
        }}
      data-test={`basic-slider-${name}`}>
      <span className="photo-slider-fill" style={{ left: `${Math.min(from, to) * 100}%`, width: `${Math.abs(to - from) * 100}%` }} />
      <span className="photo-slider-thumb" style={{ left: `${to * 100}%` }} />
    </div>
  </div>;
}

/** The histogram of the photo as its look makes it (`scopes.statistics` of the photo), or nothing where the engine draws none. */
function useHistogram(bridge: Pick<EngineBridge, 'call'>, session: number, photo: string | null, look: string | null) {
  const [figures, setFigures] = useState<{ photo: string; session: number; histogram: ScopeStatistics['histogram'] } | null>(null);
  const latest = useRef(look);
  latest.current = look;
  const [sampled, setSampled] = useState(look);
  const changed = sampled !== look;
  useEffect(() => {
    if (!changed) return;
    const timer = setTimeout(() => setSampled(latest.current), HISTOGRAM_MS);
    return () => clearTimeout(timer);
  }, [changed, sampled]);
  useEffect(() => {
    if (photo === null || sampled === null) return;
    let over = false;
    callEngine(bridge, 'scopes.statistics', { photo, bins: HISTOGRAM_BINS }, { expectedSession: session }).then((answer) => {
      if (!over && answer?.histogram && Array.isArray(answer.histogram.luma)) setFigures({ photo, session, histogram: answer.histogram });
    }, () => {});
    return () => { over = true; };
  }, [bridge, session, photo, sampled]);
  return figures && figures.photo === photo && figures.session === session ? figures : null;
}

/** The outline of a channel of the histogram, in a box 100 wide and 40 high, its counts over `most`. */
function outline(counts: readonly number[], most: number): string {
  if (counts.length === 0) return '';
  const step = 100 / Math.max(1, counts.length - 1);
  return counts.map((count, at) => `${(at * step).toFixed(2)},${(40 - Math.min(1, count / most) * 38).toFixed(2)}`).join(' ');
}

function Histogram({ histogram, label }: { histogram: ScopeStatistics['histogram']; label: string }) {
  const channels = ['red', 'green', 'blue'] as const;
  // Scaled by the most of a bin within the ends, so that a picture clipped at black or white keeps its shape; the ends run over.
  const inner = [...channels, 'luma' as const].flatMap(channel => histogram[channel].slice(1, -1));
  const most = Math.max(1, ...inner);
  const luma = outline(histogram.luma, most);
  return <svg className="photo-histogram" viewBox="0 0 100 40" preserveAspectRatio="none" role="img" aria-label={label} data-test="basic-histogram">
    <polygon className="photo-histogram-luma" points={`0,40 ${luma} 100,40`} />
    {channels.map(channel => <polyline key={channel} className="photo-histogram-line" data-channel={channel} points={outline(histogram[channel], most)} />)}
  </svg>;
}

/**
 * The Photo tab of the inspector of the Photo page: Lightroom's Basic panel, which DaVinci Resolve 21 puts on the first node of a
 * photo (PROTOCOL.md, "The Photo tab"). White balance (Temperature and Tint), tone (Exposure, Contrast, Highlights, Shadows, Whites
 * and Blacks) and presence (Texture, Clarity, Dehaze, Vibrance and Saturation), with a histogram of the photo above them where the
 * engine draws one. The values are those of the node of the Photo tab of the current version of the current photo, or 0 where it
 * has none; a change goes to every photo chosen, the same value to each, by `set_photo_basic` (a drag, or a run of keys, one step
 * to undo however many photos). The sliders that the last preset applied set, while it is as it left them, are marked. Reset All
 * puts every slider of the photos chosen back to 0, once that is confirmed.
 *
 * Where the layer chosen in the Layers panel is an adjustment layer of the current version, the sliders are those of the node of the
 * Photo tab of that layer's grade (`set_photo_basic` with `layer`; the engine makes the node, first, where the grade has none), of
 * this photo alone, under a line that names the layer, with Open in Color page, which opens the Color page on that layer's grade.
 */
export function PhotoTab({ bridge, session, revision, photo, look, chosen, onApply, onProblem, layer = null, onOpenInColor }: {
  bridge: Pick<EngineBridge, 'call'>;
  session: number;
  revision: number;
  /** The current photo, whose sliders are shown, and what tells its look from another (for the histogram). */
  photo: Photo | null;
  look: string | null;
  /** The photos that a change goes to: those chosen, or the current one. */
  chosen: readonly Photo[];
  onApply: (ops: Op[]) => Promise<boolean>;
  onProblem: (failure: unknown) => void;
  /** The layer chosen in the Layers panel, which the page keeps: an adjustment layer's sliders are shown in place of the photo's. */
  layer?: string | null;
  /**
   * Open in Color page, where the studio has the Color page: the Color page grades `photo`, or its adjustment layer `layer`, among the
   * photos of an album (none here: the one that the page shows).
   */
  onOpenInColor?: (photo: string, album: string | null, layer?: string) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage.basic;
  const said = words.hint.studio.photoPage.basic;
  const id = useId();
  const [resetting, setResetting] = useState(false);
  const figures = useHistogram(bridge, session, photo?.id ?? null, look);
  const version = photo === null ? undefined : photo.versions[photo.version];
  // The adjustment layer whose sliders these are, where one is chosen; else those of the grade of the version.
  const adjust = adjustLayerOf(photo, layer);
  const adjusted = adjust?.id;
  const grade = adjust !== null ? adjust.content.grade : version?.grade;
  const basic = grade === undefined ? newPhotoBasic() : photoBasicOf(grade);
  const locked = grade !== undefined && photoBasicNode(grade)?.locked === true;
  const layerLocked = adjust?.locked === true;
  const targets = useMemo(() => (adjusted !== undefined ? (photo === null ? [] : [photo]) : chosen.length > 0 ? chosen : photo === null ? [] : [photo]),
    [adjusted, chosen, photo]);
  // The values dragged or typed, shown until the copy is told of them.
  const [live, setLive] = useState<Partial<PhotoBasic>>({});
  const holding = useRef(false);
  useEffect(() => { if (!holding.current) setLive({}); }, [revision, photo?.id, adjusted]);
  const gesture = useAudioGesture({
    bridge, session, revision, identity: `photo-basic/${targets.map(each => each.id).join(',')}${adjusted === undefined ? '' : `/${adjusted}`}`,
    locked: locked || layerLocked || targets.length === 0, onFailure: (failure) => { setLive({}); onProblem(failure); },
  });
  useEffect(() => {
    if (holding.current && !gesture.active()) { holding.current = false; setLive({}); }
  });
  const edits = (name: PhotoBasicSetting, value: number): Change[] => targets.map(each => setPhotoBasic(each.id, { [name]: value }, adjusted) as unknown as Change);
  const restore = (name: PhotoBasicSetting): Change[] => targets.map((each) => {
    if (adjusted !== undefined) return setPhotoBasic(each.id, { [name]: basic[name] }, adjusted) as unknown as Change;
    const look = each.versions[each.version];
    return setPhotoBasic(each.id, { [name]: look === undefined ? 0 : photoBasicOf(look.grade)[name] }) as unknown as Change;
  });
  // The last preset applied, as it left its sliders: those are marked. A preset sets the version's grade, never a layer's.
  const applied = adjust === null ? version?.preset : undefined;
  const presetMark = version !== undefined && applied !== undefined && presetIsLive(version.grade, applied)
    ? `${labels.setByPreset}: ${appliedName(applied.preset, applied.name, words.label.studio.photoPage.presets.names)}` : null;
  const presetSliders = new Set(applied !== undefined && presetMark !== null ? Object.keys(applied.look.basic ?? {}) : []);
  const resettable = adjust !== null ? (moved(basic).length > 0 ? targets : []) : targets.filter((each) => {
    const look = each.versions[each.version];
    return look !== undefined && moved(photoBasicOf(look.grade)).length > 0;
  });
  if (photo === null) return <p className="caption" data-test="basic-empty">{words.hint.studio.photoPage.noPhoto}</p>;
  const disabled = locked || layerLocked;
  const layerWords = words.label.studio.photoLayers;
  return <div className="photo-basic" data-test="photo-tab" data-layer={adjusted}>
    {adjust !== null && <div className="photo-basic-layer" role="status" data-test="basic-layer">
      <p>{filled(words.hint.studio.photoLayers['These sliders change the adjustment layer “{name}”.'], { name: layerName(adjust, layerWords) })}</p>
      {onOpenInColor !== undefined && <button type="button" className="btn" onClick={() => onOpenInColor(photo.id, null, adjust.id)}
        data-test="basic-layer-color">{words.label.studio.colorPage.photos.openInColor}</button>}
    </div>}
    <div style={{ height: 72, flex: 'none' }}>
      {figures !== null && <Histogram histogram={figures.histogram} label={labels.histogram} />}
    </div>
    {targets.length > 1 && <p className="caption" data-test="basic-chosen">{words.label.studio.media.selected(targets.length)}</p>}
    {layerLocked && <p className="caption" data-test="basic-layer-locked">{words.hint.studio.photoJobs['The layer is locked.']}</p>}
    {locked && <p className="caption" data-test="basic-locked">{said.locked}</p>}
    <p id={`${id}-keys`} className="sr-only">{said.keys}</p>
    {SLIDER_GROUPS.map(group => <section key={group.id} className="photo-basic-group" aria-labelledby={`${id}-${group.id}`}
      aria-describedby={`${id}-keys`} data-test={`basic-group-${group.id}`}>
      <h3 id={`${id}-${group.id}`} className="overline">{labels.groups[group.id]}</h3>
      {group.sliders.map((name) => {
        const value = live[name] ?? basic[name];
        return <BasicSlider key={name} name={name} label={labels.sliders[name]} value={value} disabled={disabled}
          mark={presetSliders.has(name) ? presetMark : null}
          onStart={() => {
            const started = gesture.start(restore(name));
            holding.current = started;
            return started;
          }}
          onPreview={(next) => { if (!gesture.active()) return; setLive(old => ({ ...old, [name]: next })); gesture.preview(edits(name, next)); }}
          onEnd={() => { holding.current = false; gesture.end(); }}
          onCancel={() => { holding.current = false; gesture.cancel(); setLive((old) => { const rest = { ...old }; delete rest[name]; return rest; }); }}
          onCommit={(next) => { setLive(old => ({ ...old, [name]: next })); gesture.commit(edits(name, next)); }} />;
      })}
    </section>)}
    <button type="button" className="btn photo-basic-reset" disabled={disabled || resettable.length === 0} onClick={() => setResetting(true)}
      data-test="basic-reset-all"><RotateCcw size={14} aria-hidden="true" /><span>{labels.resetAll}</span></button>
    {resetting && <Sheet title={labels.resetAllTitle} onClose={() => setResetting(false)} foot={<>
      <button type="button" className="btn" onClick={() => setResetting(false)} data-first>{words.label.cancel}</button>
      <button type="button" className="btn btn-bad" onClick={() => {
        setResetting(false);
        setLive({});
        void onApply(resettable.map(each => setPhotoBasic(each.id, newPhotoBasic(), adjusted) as unknown as Op));
      }} data-test="basic-reset-confirm">{labels.resetConfirm}</button>
    </>}>
      <p data-test="basic-reset-words">{said.resetAll}</p>
    </Sheet>}
  </div>;
}

import { contextClick } from '../../clicks';
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import { RotateCcw } from 'lucide-react';
import { useWords } from '../../../app/locale';
import type { EngineBridge } from '../../../bridge';
import type { PhotoEffectsText } from '../../../messages/photoEffects';
import type { Photo, VignetteStyle } from '../../engine';
import { setPhotoEffects } from '../../photos';
import type { Change } from '../../timeline/commands';
import { useAudioGesture } from '../../timeline/useAudioGesture';
import {
  EFFECT_GROUPS, EFFECT_SLIDERS, effectsOf, groupIsSet, keptShown, keyedShown, neutralOf, readShown, shownOf, shownText, styleOf,
  testName, VIGNETTE_STYLES, withShown, withStyle, type EffectGroup, type EffectSetting,
} from './effects';

/** What the inspector gives the Effects tab. */
export interface EffectsTabProps {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  session: number;
  revision: number;
  /** The current photo, and what tells its look from another (`lookKey`). */
  photo: Photo | null;
  look: string | null;
  /** The photos that its settings go to: those chosen, or the current one. */
  chosen: readonly Photo[];
  /** Say that a change was refused. */
  onProblem: (failure: unknown) => void;
}

/** How much finer a drag or an arrow key goes with Shift held, as the sliders of the Photo tab go. */
const FINE = 0.1;

const GROUP_WORDS: Readonly<Record<EffectGroup, PhotoEffectsText>> = {
  sharpen: 'Sharpening', noise: 'Noise Reduction', vignette: 'Post-Crop Vignetting', grain: 'Grain',
};
const SLIDER_WORDS: Readonly<Record<EffectSetting, PhotoEffectsText>> = {
  'sharpen.amount': 'Amount', 'sharpen.radius': 'Radius', 'sharpen.detail': 'Detail', 'sharpen.masking': 'Masking',
  'noise.luminance': 'Luminance', 'noise.luminance_detail': 'Detail', 'noise.luminance_contrast': 'Contrast', 'noise.color': 'Color',
  'noise.color_detail': 'Detail', 'noise.color_smoothness': 'Smoothness',
  'vignette.amount': 'Amount', 'vignette.midpoint': 'Midpoint', 'vignette.roundness': 'Roundness', 'vignette.feather': 'Feather',
  'vignette.highlights': 'Highlights',
  'grain.amount': 'Amount', 'grain.size': 'Size', 'grain.roughness': 'Roughness',
};
const STYLE_WORDS: Readonly<Record<VignetteStyle, PhotoEffectsText>> = {
  highlight_priority: 'Highlight Priority', color_priority: 'Color Priority', paint_overlay: 'Paint Overlay',
};

/** The words of the tab in the language in use: its labels and its sentences, as one. */
function useEffectsText() {
  const words = useWords();
  const labels = words.label.studio.photoEffects;
  const sentences = words.hint.studio.photoEffects;
  return useMemo(() => {
    const all: Record<PhotoEffectsText, string> = { ...labels, ...sentences };
    return (key: PhotoEffectsText) => all[key];
  }, [labels, sentences]);
}

/**
 * A slider of the Effects tab, as a slider of the Photo tab is (`PhotoTab`, `LensSection`): its name, a field with its value, and a
 * track. The track is dragged (finer with Shift held) or clicked where the value is to go; the arrow keys step it (a tenth with
 * Shift), Page Up and Page Down ten steps, Home and End to its ends; a double click on the name or the track puts it back to where its
 * group starts, and the field takes a value typed (Enter sets it, Escape puts it back). A drag, or a run of keys, is one step to undo.
 */
function EffectSliderView({ setting, label, value, onStart, onPreview, onEnd, onCancel, onCommit }: {
  setting: EffectSetting; label: string; value: number;
  onStart: () => boolean; onPreview: (value: number) => void; onEnd: () => void; onCancel: () => void; onCommit: (value: number) => void;
}) {
  const words = useWords();
  const id = useId();
  const { low, high } = EFFECT_SLIDERS[setting];
  const neutral = neutralOf(setting);
  const name = testName(setting);
  const track = useRef<HTMLDivElement>(null);
  const drag = useRef<{ pointer: number; x: number; value: number } | null>(null);
  const keys = useRef<{ value: number } | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const shown = draft ?? shownText(setting, value);
  const share = (each: number) => (Math.min(high, Math.max(low, each)) - low) / (high - low);
  const fromX = (x: number) => {
    const box = track.current?.getBoundingClientRect();
    return box === undefined || box.width <= 0 ? value : keptShown(setting, low + ((x - box.left) / box.width) * (high - low));
  };
  const perPixel = () => (high - low) / Math.max(1, track.current?.getBoundingClientRect().width || 200);
  const down = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || contextClick(event) || drag.current !== null) return;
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
    const next = keptShown(setting, now.value + (event.clientX - now.x) * perPixel() * (event.shiftKey ? FINE : 1));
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
    if (event.nativeEvent.isComposing) return;
    if (event.key === 'Escape' && (drag.current !== null || keys.current !== null)) {
      event.preventDefault();
      event.stopPropagation();
      cancel();
      return;
    }
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    const next = keyedShown(setting, keys.current?.value ?? value, event.key, event.shiftKey);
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
    const read = readShown(setting, draft);
    setDraft(null);
    if (read !== null && read !== value) onCommit(read);
  };
  const back = () => { if (value !== neutral) onCommit(neutral); };
  const from = share(Math.min(high, Math.max(low, 0)));
  const to = share(value);
  return <div className="photo-slider" data-slider={name} data-changed={value !== neutral || undefined} data-test={`effect-${name}`}>
    <label className="photo-slider-name" htmlFor={`${id}-value`} onDoubleClick={(event) => { event.preventDefault(); back(); }}>
      <span>{label}</span>
    </label>
    <input id={`${id}-value`} className="photo-slider-value mono" type="text" inputMode="decimal" autoComplete="off" spellCheck={false}
      aria-label={`${label} ${words.label.studio.photoPage.basic.value}`} value={shown}
      onFocus={event => event.currentTarget.select()} onChange={event => setDraft(event.target.value)} onBlur={send}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (event.key === 'Enter' && !event.nativeEvent.isComposing) { event.preventDefault(); event.currentTarget.blur(); }
        else if (event.key === 'Escape' && draft !== null) { event.preventDefault(); event.stopPropagation(); setDraft(null); }
      }} data-test={`effect-value-${name}`} />
    <div ref={track} className="photo-slider-track" role="slider" tabIndex={0} aria-label={label}
      aria-valuemin={low} aria-valuemax={high} aria-valuenow={value} aria-valuetext={shownText(setting, value)}
      onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={cancel} onLostPointerCapture={lost}
      onKeyDown={keyDown} onKeyUp={keyUp} onBlur={keyUp}
      onDoubleClick={(event) => { event.preventDefault(); back(); }}
      data-test={`effect-slider-${name}`}>
      <span className="photo-slider-fill" style={{ left: `${Math.min(from, to) * 100}%`, width: `${Math.abs(to - from) * 100}%` }} />
      <span className="photo-slider-thumb" style={{ left: `${to * 100}%` }} />
    </div>
  </div>;
}

/**
 * The Effects tab of the inspector of the Photo page (spec of 2026-11-27 §14.1), as Lightroom's Detail and Effects panels: Sharpening
 * (Amount 0 to 150, Radius 0.5 to 3, Detail and Masking), Noise Reduction (Luminance with its Detail and Contrast, Color with its
 * Detail and Smoothness), Post-Crop Vignetting (its Style; Amount and Roundness −100 to 100, Midpoint, Feather and Highlights) and
 * Grain (Amount, Size, Roughness), the others 0 to 100. The values shown are those of the current version of the current photo; a
 * group that it does not set shows the values that it starts from (Lightroom's), which the first change of one of its sliders sets
 * it from. A change goes to every photo chosen, each with its own effects otherwise as they were, by `set_photo_effects` with the
 * effects whole: a drag, or a run of keys, is one gesture and one step to undo. Reset takes the effects of the photos chosen away.
 */
export function EffectsTab({ bridge, session, revision, photo, chosen, onProblem }: EffectsTabProps) {
  const words = useWords();
  const text = useEffectsText();
  const id = useId();
  const version = photo === null ? undefined : photo.versions[photo.version];
  const effects = effectsOf(version);
  const targets = useMemo(() => (chosen.length > 0 ? chosen : photo === null ? [] : [photo]), [chosen, photo]);
  // The values dragged or typed, shown until the copy is told of them.
  const [live, setLive] = useState<Partial<Record<EffectSetting, number>>>({});
  const holding = useRef(false);
  useEffect(() => { if (!holding.current) setLive({}); }, [revision, photo?.id]);
  const gesture = useAudioGesture({
    bridge, session, revision, identity: `photo-effects/${targets.map(each => each.id).join(',')}`, locked: targets.length === 0,
    onFailure: (failure) => { setLive({}); onProblem(failure); },
  });
  useEffect(() => {
    if (holding.current && !gesture.active()) { holding.current = false; setLive({}); }
  });
  const effectsOfPhoto = (each: Photo) => effectsOf(each.versions[each.version]);
  const restore = (): Change[] =>
    targets.map(each => setPhotoEffects(each.id, each.versions[each.version]?.effects ?? null) as unknown as Change);
  const edits = (setting: EffectSetting, shown: number): Change[] =>
    targets.map(each => setPhotoEffects(each.id, withShown(effectsOfPhoto(each), setting, shown)) as unknown as Change);
  const withEffects = targets.filter(each => each.versions[each.version]?.effects !== undefined);
  if (photo === null) return <p className="caption" data-test="effects-empty">{words.hint.studio.photoPage.noPhoto}</p>;
  const choose = (style: VignetteStyle) => {
    gesture.commit(targets.map(each => setPhotoEffects(each.id, withStyle(effectsOfPhoto(each), style)) as unknown as Change));
  };
  const reset = () => {
    if (!window.confirm(words.label.studio.confirmPhotoReset.replace('{name}', text('Reset effects')).replace('{n}', String(withEffects.length)))) return;
    setLive({});
    gesture.commit(withEffects.map(each => setPhotoEffects(each.id, null) as unknown as Change));
  };
  return <div className="photo-basic photo-effects" data-photo={photo.id} data-test="effects-tab">
    {targets.length > 1 && <p className="caption" data-test="effects-chosen">{words.label.studio.media.selected(targets.length)}</p>}
    <p id={`${id}-keys`} className="sr-only">
      {text('Drag a slider, with Shift held for finer steps, or use the arrow keys. Double-click a slider or its name to set it back to where it starts.')}
    </p>
    <p className="caption" data-test="effects-order">
      {text('Sharpening and noise reduction are done before the grade, and the vignette and the grain after it.')}
    </p>
    {EFFECT_GROUPS.map((group) => {
      const set = groupIsSet(effects, group.id);
      return <section key={group.id} className="photo-basic-group" aria-labelledby={`${id}-${group.id}`} aria-describedby={`${id}-keys`}
        data-set={set || undefined} data-test={`effects-group-${group.id}`}>
        <h3 id={`${id}-${group.id}`} className="overline">
          {text(GROUP_WORDS[group.id])}
          {!set && <span className="caption" title={text('A group that is not set shows the values that it starts from, and the first change of one of its sliders sets it.')}
            data-test={`effects-unset-${group.id}`}>{` · ${text('Not set')}`}</span>}
        </h3>
        {group.id === 'vignette' && <label className="photo-lens-choice">
          <span className="caption">{text('Style')}</span>
          <select value={styleOf(effects)} onChange={event => choose(event.target.value as VignetteStyle)} data-test="effects-vignette-style">
            {VIGNETTE_STYLES.map(style => <option key={style} value={style}>{text(STYLE_WORDS[style])}</option>)}
          </select>
        </label>}
        {group.sliders.map((setting) => {
          const value = live[setting] ?? shownOf(effects, setting);
          return <EffectSliderView key={setting} setting={setting} label={text(SLIDER_WORDS[setting])} value={value}
            onStart={() => {
              const started = gesture.start(restore());
              holding.current = started;
              return started;
            }}
            onPreview={(next) => { if (!gesture.active()) return; setLive(old => ({ ...old, [setting]: next })); gesture.preview(edits(setting, next)); }}
            onEnd={() => { holding.current = false; gesture.end(); }}
            onCancel={() => {
              holding.current = false;
              gesture.cancel();
              setLive((old) => { const rest = { ...old }; delete rest[setting]; return rest; });
            }}
            onCommit={(next) => { setLive(old => ({ ...old, [setting]: next })); gesture.commit(edits(setting, next)); }} />;
        })}
      </section>;
    })}
    <button type="button" className="btn photo-basic-reset" disabled={withEffects.length === 0} onClick={reset} data-test="effects-reset">
      <RotateCcw size={14} aria-hidden="true" /><span>{text('Reset effects')}</span>
    </button>
  </div>;
}

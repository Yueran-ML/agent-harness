import { RotateCcw } from 'lucide-react';
import type { MagicMaskLabel } from '../../../../messages/magicMask';
import type { Messages } from '../../../../messages/en';
import type { FinesseShape, MaskFinesse, MaskQuality, PersonPart } from '../../../videoAiModel';
import { NumberControl } from '../../controls';
import { DEFAULT_FINESSE, FINESSE_NUMBERS, FINESSE_SHAPES, PERSON_PARTS, REFINE, finesseRange, isDefaultFinesse, type FinesseNumber } from './mask';
import type { MaskLabels } from './Toolbar';

/** The sentences of the palette. */
export type MaskHints = Messages['hint']['studio']['magicMask'];

const SHAPE_LABELS: Readonly<Record<FinesseShape, MagicMaskLabel>> = { none: 'None', shrink: 'Shrink', grow: 'Grow', opening: 'Opening', closing: 'Closing' };
const NUMBER_LABELS: Readonly<Record<FinesseNumber, MagicMaskLabel>> = {
  radius: 'Radius', smoothing: 'Smoothing', blur: 'Blur Radius', clean_black: 'Clean Black', clean_white: 'Clean White', iterations: 'Iterations',
  denoise: 'Denoise', in_out_ratio: 'In/Out Ratio', black_clip: 'Black Clip', white_clip: 'White Clip', post_filter: 'Post Filter',
  consistency: 'Consistency',
};
const PART_LABELS: Readonly<Record<PersonPart, MagicMaskLabel>> = {
  face: 'Face', hair: 'Hair', torso: 'Torso', clothing_top: 'Clothing (Top)', clothing_bottom: 'Clothing (Bottom)', arms: 'Arms', shoes: 'Shoes',
  legs: 'Legs', hat: 'Hat',
};
/** How the numbers are shown and dragged: Iterations in whole steps, the others to a tenth. */
const NUMBER_FEEL = (name: FinesseNumber) => (name === 'iterations' ? { digits: 0, perPx: 0.05 } : { digits: 1, perPx: name === 'in_out_ratio' ? 0.5 : 0.25 });

/** What a number of the settings sends: as it is dragged (a gesture), when it is let go, or put back by Escape. */
export interface NumberSends { preview: (path: string, value: number) => void; commit: (path: string, value: number) => void; cancel: () => void }

/**
 * Quality (Faster or Better) and Smart Refine, of Better alone (p. 3207). Before the mask has an object, Quality is the one its first
 * object is made with.
 */
export function QualityControls({ labels, hints, quality, refine, hasMask, disabled, onQuality, sends }: {
  labels: MaskLabels; hints: MaskHints; quality: MaskQuality; refine: number; hasMask: boolean; disabled: boolean;
  onQuality: (quality: MaskQuality) => void; sends: NumberSends;
}) {
  const better = quality === 'better';
  return <div className="magic-mask-quality" role="group" aria-label={labels.Quality}>
    <span className="overline">{labels.Quality}</span>
    <span className="color-modes" role="radiogroup" aria-label={labels.Quality}>
      {(['faster', 'better'] as const).map(each => <button key={each} type="button" role="radio" aria-checked={quality === each} className="color-mode"
        disabled={disabled} onClick={() => { if (each !== quality) onQuality(each); }} data-quality={each}>
        {each === 'faster' ? labels.Faster : labels.Better}</button>)}
    </span>
    <NumberControl name={labels['Smart Refine']} field="magic_mask.refine" value={refine} neutral={0} low={REFINE[0]} high={REFINE[1]} digits={2}
      perPx={0.005} disabled={disabled || !hasMask || !better}
      onPreview={value => sends.preview('magic_mask.refine', value)} onCommit={value => sends.commit('magic_mask.refine', value)} onCancel={sends.cancel} />
    {hasMask && !better && <span className="caption" data-test="magic-mask-refine-hint">{hints['Smart Refine works with Better only.']}</span>}
  </div>;
}

/** Matte Finesse (pp. 3207–3208): Mode/Shape and its Radius, and the controls after the matte is made, with a reset of all. */
export function FinesseControls({ labels, finesse, disabled, onShape, onReset, sends }: {
  labels: MaskLabels; finesse: MaskFinesse; disabled: boolean;
  onShape: (shape: FinesseShape) => void; onReset: () => void; sends: NumberSends;
}) {
  const number = (name: FinesseNumber) => {
    const [low, high] = finesseRange(name);
    const feel = NUMBER_FEEL(name);
    const path = `magic_mask.finesse.${name}`;
    const whole = (value: number) => (name === 'iterations' ? Math.round(value) : value);
    return <NumberControl key={name} name={labels[NUMBER_LABELS[name]]} field={path} value={finesse[name]} neutral={DEFAULT_FINESSE[name]}
      low={low} high={high} digits={feel.digits} perPx={feel.perPx} disabled={disabled}
      onPreview={value => sends.preview(path, whole(value))} onCommit={value => sends.commit(path, whole(value))} onCancel={sends.cancel} />;
  };
  return <div className="magic-mask-finesse" role="group" aria-label={labels['Matte Finesse']}>
    <div className="magic-mask-finesse-head">
      <span className="overline">{labels['Matte Finesse']}</span>
      <button type="button" className="icon-btn" aria-label={labels['Reset Matte Finesse']} title={labels['Reset Matte Finesse']}
        disabled={disabled || isDefaultFinesse(finesse)} onClick={onReset} data-test="magic-mask-finesse-reset"><RotateCcw size={11} /></button>
    </div>
    <div className="color-settings">
      <label className="color-number">
        <span className="color-number-name">{labels.Shape}</span>
        <select className="field" value={finesse.shape} disabled={disabled} aria-label={labels.Shape} data-test="magic-mask-shape"
          onChange={(event) => { onShape(event.currentTarget.value as FinesseShape); event.currentTarget.blur(); }}>
          {FINESSE_SHAPES.map(each => <option key={each} value={each}>{labels[SHAPE_LABELS[each]]}</option>)}
        </select>
      </label>
      {FINESSE_NUMBERS.map(number)}
    </div>
  </div>;
}

/** The parts of the people that the mask keeps (the Features of the first Magic Mask, pp. 3216–3217): none keeps the objects whole. */
export function PartsControls({ labels, hints, parts, disabled, onParts }: {
  labels: MaskLabels; hints: MaskHints; parts: readonly PersonPart[] | null; disabled: boolean; onParts: (parts: PersonPart[] | null) => void;
}) {
  const kept = new Set(parts ?? []);
  const toggled = (part: PersonPart): PersonPart[] | null => {
    const next = PERSON_PARTS.filter(each => (each === part ? !kept.has(each) : kept.has(each)));
    return next.length === 0 ? null : next;
  };
  return <div className="magic-mask-parts" role="group" aria-label={labels['Person Parts']} data-test="magic-mask-parts">
    <span className="overline" title={hints['Choose the parts of the people that the mask keeps. With none chosen, it keeps the objects whole.']}>
      {labels['Person Parts']}</span>
    <div className="magic-mask-part-boxes">
      {PERSON_PARTS.map(part => <label key={part} className="magic-mask-part">
        <input type="checkbox" checked={kept.has(part)} disabled={disabled} onChange={() => onParts(toggled(part))} data-test={`magic-mask-part-${part}`} />
        <span>{labels[PART_LABELS[part]]}</span>
      </label>)}
    </div>
  </div>;
}

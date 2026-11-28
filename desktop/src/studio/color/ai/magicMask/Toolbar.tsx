import { Eraser, Minus, Pencil, Plus } from 'lucide-react';
import type { ReactNode } from 'react';
import type { Messages } from '../../../../messages/en';
import type { MagicMaskLabel } from '../../../../messages/magicMask';
import { BRUSH, MASK_TOOLS, isPaint, type MaskTool } from './viewer';

/** The labels of the palette. */
export type MaskLabels = Messages['label']['studio']['magicMask'];

/** A tracking control of the toolbar (p. 3206). */
export type TrackButton = 'reference' | 'first' | 'one_reverse' | 'reverse' | 'stop' | 'both' | 'forward' | 'one_forward' | 'last';
/** The tracking controls from left to right, as the manual lists them (p. 3206). */
export const TRACK_BUTTONS: readonly TrackButton[] = ['reference', 'first', 'one_reverse', 'reverse', 'stop', 'both', 'forward', 'one_forward', 'last'];
const TRACK_FACES: Readonly<Record<TrackButton, { glyph: string; label: MagicMaskLabel }>> = {
  reference: { glyph: '◆', label: 'Go To Reference Frame' },
  first: { glyph: '⇤', label: 'Go To First Frame of Tracked Area' },
  one_reverse: { glyph: '◀|', label: 'Track One Frame Reverse' },
  reverse: { glyph: '◀', label: 'Track Reverse' },
  stop: { glyph: '■', label: 'Stop Tracking' },
  both: { glyph: '◀▶', label: 'Track Forward and Reverse' },
  forward: { glyph: '▶', label: 'Track Forward' },
  one_forward: { glyph: '|▶', label: 'Track One Frame Forward' },
  last: { glyph: '⇥', label: 'Go To Last Frame of Tracked Area' },
};
const TOOL_LABELS: Readonly<Record<MaskTool, MagicMaskLabel>> = {
  click_add: 'Click to Add', click_subtract: 'Click to Subtract', paint_add: 'Paint to Add', paint_subtract: 'Paint to Subtract',
};
/** The face of a tool: the plus and minus eyedroppers, and the plus and minus brushes. */
function toolIcon(tool: MaskTool): ReactNode {
  if (tool === 'click_add') return <Plus size={13} aria-hidden="true" />;
  if (tool === 'click_subtract') return <Minus size={13} aria-hidden="true" />;
  return tool === 'paint_add' ? <Pencil size={13} aria-hidden="true" /> : <Eraser size={13} aria-hidden="true" />;
}

/** A command of the options menu (p. 3227). */
export type MaskOption = 'clear_all' | 'clear_clicks' | 'clear_paint' | 'clear_tracking';
const OPTIONS: Readonly<Record<MaskOption, MagicMaskLabel>> = {
  clear_all: 'Clear All', clear_clicks: 'Clear Clicks of Current Frame', clear_paint: 'Clear Paint of Current Frame', clear_tracking: 'Clear Tracking',
};

/**
 * The toolbar of the palette (pp. 3206–3207): the tracking controls, the click tools and the paint tools with the size of the brush,
 * Invert Mask and Mask Overlay, and the options menu. The tracking controls are on where `can` says (Stop while a tracking waits or
 * runs, the others while none does); a tool chosen again is put away, and the viewer is the page's again.
 */
export function MaskToolbar({ labels, can, onTrack, tool, onTool, brush, onBrush, invert, onInvert, overlay, onOverlay, options, onOption, disabled }: {
  labels: MaskLabels;
  can: (button: TrackButton) => boolean;
  onTrack: (button: TrackButton) => void;
  tool: MaskTool | null;
  onTool: (tool: MaskTool | null) => void;
  brush: number;
  onBrush: (size: number) => void;
  invert: boolean;
  onInvert: () => void;
  overlay: boolean;
  onOverlay: () => void;
  /** The commands of the options menu that may be given now. */
  options: ReadonlySet<MaskOption>;
  onOption: (option: MaskOption) => void;
  /** Whether nothing of the mask may be changed (a clip that cannot be masked): the tools and the switches are off. */
  disabled: boolean;
}) {
  return <div className="color-palette-head magic-mask-head" data-test="magic-mask-toolbar">
    <span className="magic-mask-track" role="group" aria-label={labels.Tracking}>
      {TRACK_BUTTONS.map((button) => {
        const face = TRACK_FACES[button];
        return <button key={button} type="button" className="icon-btn" aria-label={labels[face.label]} title={labels[face.label]}
          disabled={disabled || !can(button)} onClick={() => onTrack(button)} data-test={`magic-mask-${button}`}>{face.glyph}</button>;
      })}
    </span>
    <span className="magic-mask-tools" role="radiogroup" aria-label={labels.Tools}>
      {MASK_TOOLS.map(each => <button key={each} type="button" role="radio" aria-checked={tool === each} className="icon-btn magic-mask-tool"
        data-tool={each} aria-label={labels[TOOL_LABELS[each]]} title={labels[TOOL_LABELS[each]]} disabled={disabled}
        onClick={() => onTool(tool === each ? null : each)}>{toolIcon(each)}</button>)}
    </span>
    {tool !== null && isPaint(tool) && <label className="magic-mask-brush">
      <span>{labels['Brush Size']}</span>
      <input type="range" min={BRUSH.low} max={BRUSH.high} step={0.005} value={brush} aria-label={labels['Brush Size']}
        onChange={event => onBrush(Number(event.currentTarget.value))} data-test="magic-mask-brush" />
    </label>}
    <span className="color-gap" />
    <button type="button" className="color-tool" aria-pressed={invert} disabled={disabled} onClick={onInvert} data-test="magic-mask-invert">
      {labels['Invert Mask']}</button>
    <button type="button" className="color-tool" aria-pressed={overlay} disabled={disabled} onClick={onOverlay} data-test="magic-mask-overlay">
      {labels['Mask Overlay']}</button>
    <select className="field magic-mask-options" aria-label={labels.Options} value="" disabled={disabled} data-test="magic-mask-options"
      onChange={(event) => {
        const asked = event.currentTarget.value as MaskOption | '';
        event.currentTarget.value = '';
        if (asked !== '') onOption(asked);
      }}>
      <option value="" disabled>{labels.Options}</option>
      {(Object.keys(OPTIONS) as MaskOption[]).map(each => <option key={each} value={each} disabled={!options.has(each)}>{labels[OPTIONS[each]]}</option>)}
    </select>
  </div>;
}

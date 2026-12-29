import { useEffect, useRef, useState } from 'react';
import { ArrowLeftToLine, Check, Expand, Flame, Pointer, RotateCcw, RotateCw, Shrink, Snowflake, Undo2, Waves, X, type LucideIcon } from 'lucide-react';
import { shortcutOf } from '../../../app/system';
import { useWords } from '../../../app/locale';
import type { PhotoToolsLabel } from '../../../messages/photoTools';
import type { AnyToolOptions, LiquifyBrush, ToolAction, ToolColour, ToolKind, ToolOptionsPatch, ToolTarget } from '../../photoEngine';
import type { PhotoJobs } from '../jobs/useJobs';
import { AiSelectActions } from './AiActions';
import {
  colourOf, controlsOf, FIRST_RATIO, fitted, hexOf, isColour, modeOf, optionPatch, placeOf, ratioOf, shownOf, SLIDER_PLACES, typedValue, valueAt,
  type NumberControl, type OptionControl,
} from './optionControls';
import { isSelectionTool, optionOf, takesTarget, TOOL_NAMES, WHITE } from './tools';
import type { PhotoTool } from './usePhotoTool';
import './tools.css';

/** What the page gives the options bar. */
export interface ToolOptionsProps {
  /** The tool chosen and its options, or none. */
  tool: ToolKind | null;
  options: AnyToolOptions | null;
  /** Change some options of the tool chosen. */
  onOptions: (patch: ToolOptionsPatch) => void;
  /** Ask the tool bound to cancel, apply, forget its source or start again. */
  onAction: (action: ToolAction) => void;
  /** The tool of the page whole: its target, the AI selections that it binds, the selection and the layers made of it. */
  control: PhotoTool;
  /** The jobs of the page: Content-Aware Fill, Remove, the AI selections. */
  jobs: PhotoJobs;
}

/** The icon of each brush of the liquify tool. */
const BRUSH_ICONS: Readonly<Record<LiquifyBrush, LucideIcon>> = {
  forward: Pointer, reconstruct: Undo2, smooth: Waves, twirl_cw: RotateCw, twirl_ccw: RotateCcw, pucker: Shrink, bloat: Expand,
  push_left: ArrowLeftToLine, freeze: Snowflake, thaw: Flame,
};

/** The bounds of a side of the fixed ratio of a marquee. */
const RATIO_SIDE: NumberControl = { name: 'aspect', type: 'number', label: 'Width', low: 0.01, high: 100_000, step: 0.01, unit: 'number' };

/**
 * A number typed into a field: shown as the option is until a key is pressed in it, sent on Enter or as the field is left, and
 * given back on Escape; what is no number is given back too.
 */
function NumberBox({ control, value, label, onValue, test }: {
  control: NumberControl; value: number; label: string; onValue: (value: number) => void; test: string;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const typed = useRef<string | null>(null);
  const write = (text: string | null) => { typed.current = text; setDraft(text); };
  const commit = () => {
    const text = typed.current;
    write(null);
    if (text === null) return;
    const next = typedValue(control, text);
    if (next !== null && next !== value) onValue(next);
  };
  useEffect(() => {
    if (draft === null) return;
    const next = typedValue(control, draft);
    if (next === null || next === value) return;
    const timer = setTimeout(() => { if (typed.current === draft) onValue(next); }, 180);
    return () => clearTimeout(timer);
  }, [draft, value, control, onValue]);
  return <input className="field mono tool-option-box" type="text" inputMode="decimal" autoComplete="off" spellCheck={false} aria-label={label}
    value={draft ?? String(shownOf(control, value))} onChange={event => write(event.target.value)} onBlur={commit}
    onKeyDown={(event) => {
      if (event.nativeEvent.isComposing || event.keyCode === 229) return;
      if (event.key === 'Enter' && !event.nativeEvent.isComposing) { event.preventDefault(); event.currentTarget.blur(); }
      else if (event.key === 'Escape' && typed.current !== null) { event.preventDefault(); event.stopPropagation(); write(null); }
    }} data-test={test} />;
}

/** A number on a slider, with its field beside it: a size on a slider that grows as it goes, a share as a percentage. */
function SliderField({ control, value, label, onValue }: { control: NumberControl; value: number; label: string; onValue: (value: number) => void }) {
  const shown = shownOf(control, value);
  return <span className="tool-option tool-option-slider" data-test={`tool-option-${control.name}`}>
    <span className="tool-option-name">{label}</span>
    <input type="range" className="tool-slider" min={0} max={SLIDER_PLACES} step={1} value={placeOf(control, value)} aria-label={label}
      onKeyDown={event => {
        const by = ({ ArrowLeft: -1, ArrowDown: -1, ArrowUp: 1, ArrowRight: 1, PageUp: 10, PageDown: -10 } as Record<string, number>)[event.key];
        if (by === undefined) return;
        event.preventDefault();
        event.stopPropagation();
        const next = fitted(control, value + control.step * by);
        if (next !== value) onValue(next);
      }}
      aria-valuetext={control.unit === 'percent' ? `${shown}%` : String(shown)}
      onChange={(event) => {
        const next = valueAt(control, Number(event.target.value));
        if (next !== value) onValue(next);
      }} data-test={`tool-option-${control.name}-slider`} />
    <NumberBox control={control} value={value} label={label} onValue={onValue} test={`tool-option-${control.name}-box`} />
    {control.unit === 'percent' && <span className="tool-option-unit" aria-hidden="true">%</span>}
  </span>;
}

/** A colour, chosen with the system's picker: `none` is what the option is where it takes no colour (transparent). */
function ColourField({ name, value, label, none, onValue }: {
  name: string; value: ToolColour | null; label: string; none?: string; onValue: (value: ToolColour | null) => void;
}) {
  // The colour that a transparent end had, which it gets back.
  const last = useRef<ToolColour>(value ?? WHITE);
  if (value !== null) last.current = value;
  return <span className="tool-option tool-colour" data-test={`tool-option-${name}`}>
    <span className="tool-option-name">{label}</span>
    <input type="color" className="tool-swatch" value={hexOf(value ?? last.current)} aria-label={label} data-none={value === null || undefined}
      onChange={(event) => {
        const next = colourOf(event.target.value);
        if (next !== null) onValue(next);
      }} data-test={`tool-option-${name}-swatch`} />
    {none !== undefined && <button type="button" className="tool-toggle" aria-pressed={value === null}
      onClick={() => onValue(value === null ? [...last.current] : null)} data-test={`tool-option-${name}-none`}>{none}</button>}
  </span>;
}

/** The fixed ratio of the marquee: off, or a width and a height that it holds a drag to. */
function RatioField({ value, label, onValue }: { value: [number, number] | null; label: string; onValue: (value: [number, number] | null) => void }) {
  const labels = useWords().label.studio.photoTools;
  return <span className="tool-option tool-ratio" data-test="tool-option-aspect">
    <button type="button" className="tool-toggle" aria-pressed={value !== null} onClick={() => onValue(value === null ? [...FIRST_RATIO] : null)}
      data-test="tool-option-aspect-toggle">{label}</button>
    {value !== null && <>
      <NumberBox control={RATIO_SIDE} value={value[0]} label={labels.Width} onValue={width => onValue([width, value[1]])} test="tool-option-aspect-width" />
      <span className="tool-option-unit" aria-hidden="true">:</span>
      <NumberBox control={RATIO_SIDE} value={value[1]} label={labels.Height} onValue={height => onValue([value[0], height])} test="tool-option-aspect-height" />
    </>}
  </span>;
}

/** The control of one option, as its kind of control shows it. */
function OptionField({ control, value, onValue }: { control: OptionControl; value: unknown; onValue: (value: unknown) => void }) {
  const labels = useWords().label.studio.photoTools;
  const label = labels[control.label];
  const named = (word: PhotoToolsLabel) => labels[word];
  switch (control.type) {
    case 'slider':
      return <SliderField control={control} value={typeof value === 'number' ? value : control.low} label={label} onValue={onValue} />;
    case 'number':
      return <span className="tool-option" data-test={`tool-option-${control.name}`}>
        <span className="tool-option-name">{label}</span>
        <NumberBox control={control} value={typeof value === 'number' ? fitted(control, value) : control.low} label={label} onValue={onValue}
          test={`tool-option-${control.name}-box`} />
      </span>;
    case 'toggle':
      return <button type="button" className="tool-toggle" aria-pressed={value === true} onClick={() => onValue(value !== true)}
        data-test={`tool-option-${control.name}`}>{label}</button>;
    case 'choice':
      return <label className="tool-option" data-test={`tool-option-${control.name}`}>
        <span className="tool-option-name">{label}</span>
        <select className="field tool-option-choice" value={typeof value === 'string' ? value : control.choices[0]?.value} aria-label={label}
          onChange={(event) => { onValue(event.target.value); event.currentTarget.blur(); }} data-test={`tool-option-${control.name}-choice`}>
          {control.choices.map(each => <option key={each.value} value={each.value}>{named(each.label)}</option>)}
        </select>
      </label>;
    case 'colour':
      return <ColourField name={control.name} value={isColour(value) ? value : null} label={label}
        none={control.none === undefined ? undefined : named(control.none)} onValue={onValue} />;
    case 'brushes':
      return <span className="tool-brushes" role="radiogroup" aria-label={label} data-test={`tool-option-${control.name}`}>
        {control.choices.map((each) => {
          const Icon = BRUSH_ICONS[each.value];
          return <button key={each.value} type="button" role="radio" className="icon-btn tool-brush" aria-checked={value === each.value}
            aria-label={named(each.label)} title={named(each.label)} onClick={() => onValue(each.value)} data-test={`liquify-brush-${each.value}`}>
            <Icon size={14} aria-hidden="true" />
          </button>;
        })}
      </span>;
    case 'ratio':
      return <RatioField value={ratioOf(value)} label={label} onValue={onValue} />;
    default:
      return null;
  }
}

/** What the brush, the eraser, the fill and the gradient paint into: the pixels of the layer chosen, or its mask (`target`). */
function TargetSwitch({ target, onTarget }: { target: ToolTarget; onTarget: (target: ToolTarget) => void }) {
  const labels = useWords().label.studio.photoTools;
  return <span className="tool-segment" role="radiogroup" aria-label={labels['Paint into']} data-test="tool-target">
    {(['pixels', 'mask'] as const).map(each => <button key={each} type="button" role="radio" aria-checked={target === each}
      onClick={() => onTarget(each)} data-test={`tool-target-${each}`}>{each === 'pixels' ? labels.Pixels : labels.Mask}</button>)}
  </span>;
}

/**
 * What a tool is asked beside its strokes: free transform applies or cancels what its handles did (as Enter and Esc do), and the
 * healing brush and the clone stamp forget the source that Alt and a click set.
 */
function ToolActions({ tool, onAction }: { tool: ToolKind; onAction: (action: ToolAction) => void }) {
  const words = useWords();
  const labels = words.label.studio.photoTools;
  if (tool === 'transform') {
    return <span className="tool-actions">
      <button type="button" className="btn btn-quiet" onClick={() => onAction('cancel')} data-test="tool-action-cancel">
        <X size={12} aria-hidden="true" />{words.label.cancel}
      </button>
      <button type="button" className="btn btn-main" onClick={() => onAction('commit')} data-test="tool-action-commit">
        <Check size={12} aria-hidden="true" />{words.label.apply}
      </button>
    </span>;
  }
  if (tool === 'blemish') {
    return <button type="button" className="btn btn-quiet" onClick={() => onAction('reset')} data-test="tool-action-reset">
      {labels['Clear ignored spots']}
    </button>;
  }
  if (tool === 'heal' || tool === 'clone') {
    return <button type="button" className="btn btn-quiet" onClick={() => onAction('clear_source')} data-test="tool-action-clear_source">
      {labels['Clear source']}
    </button>;
  }
  return null;
}

/**
 * The options bar of the tool chosen, above the viewer while a photo is edited (spec of 2026-11-27 §17.1, §17.4): its name; for the
 * brush, the eraser, the fill and the gradient a Pixels / Mask switch, the target that the tool is bound with; a control for each
 * of its options (`OPTION_CONTROLS`: sliders and fields of sizes and shares, switches, choices, colours with the system's picker,
 * the brushes of the liquify tool, the fixed ratio of the marquee), each change sent to the tool bound (`photo.tool.set`); what
 * the tool is asked beside its strokes; and for the selection tools the AI selections, Content-Aware Fill and Remove (AI).
 */
export function ToolOptions({ tool, options, onOptions, onAction, control, jobs }: ToolOptionsProps) {
  const words = useWords();
  const labels = words.label.studio.photoTools;
  return <div className="photo-tool-options tool-options" role="group" aria-label={labels['Tool options']} data-tool={tool ?? undefined}
    data-test="photo-tool-options">
    {tool !== null && options !== null && <>
      <span className="tool-options-name" data-test="tool-options-name">{labels[TOOL_NAMES[tool]]}</span>
      {takesTarget(tool) && <TargetSwitch target={control.chosen?.target ?? 'pixels'} onTarget={control.setTarget} />}
      {control.chosen?.target === 'mask' && tool === 'brush' && <span className="tool-segment">
      <button type="button" onClick={() => onOptions({ colour: [1, 1, 1] })}>{words.label.studio.maskReveal}</button>
      <button type="button" onClick={() => onOptions({ colour: [0, 0, 0] })}>{words.label.studio.maskHide}</button>
    </span>}
    {controlsOf(tool).filter(each => !(tool === 'brush' && control.chosen?.target === 'mask' && each.name === 'colour')).map(each => <OptionField key={each.name} control={each} value={optionOf(options, each.name)}
        onValue={value => onOptions(optionPatch(each.name, value))} />)}
      {(tool === 'clone' || tool === 'heal') && !control.state?.source && <span className="caption" role="status">
        {words.hint.studio.photoJobs['Hold {key} and click the photo to set a sample source first.'].replace('{key}', shortcutOf('Alt'))}
      </span>}
      <ToolActions tool={tool} onAction={onAction} />
      {isSelectionTool(tool) && <AiSelectActions control={control} jobs={jobs} mode={modeOf(options)} />}
    </>}
  </div>;
}

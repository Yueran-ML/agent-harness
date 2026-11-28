import { Plus, Trash2 } from 'lucide-react';
import type { PointerEvent } from 'react';
import { numbered } from '../../../../messages/magicMask';
import { MOST_OBJECTS, clickFrames, type Mask } from './mask';
import { within, type Run } from './runs';
import type { MaskLabels } from './Toolbar';

/** A click of the list: of which object, its place among the object's clicks. */
export interface ListedClick { object: string; index: number }

/** Where a source frame lies along a lane of frames from `first` to `last`, as a share of its width. */
export const laneShare = (frame: number, first: number, last: number): number => (frame - first) / Math.max(1, last - first + 1);

/**
 * The lane of a row of the list (p. 3207): the clip's source frames from `range[0]` to `range[1]`, the runs tracked drawn over it, a
 * mark at each reference frame (blue for a click that adds, red for one that takes away), and the playhead. A press on it moves the
 * playhead to the frame there.
 */
function Lane({ runs, range, frame, marks, label, onSeek }: {
  runs: readonly Run[];
  range: readonly [number, number];
  frame: number | null;
  marks: readonly { frame: number; add: boolean }[];
  label: string;
  onSeek: (frame: number) => void;
}) {
  const [first, last] = range;
  const press = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    const box = event.currentTarget.getBoundingClientRect();
    const share = box.width > 0 ? (event.clientX - box.left) / box.width : 0;
    onSeek(Math.min(last, Math.max(first, first + Math.floor(share * (last - first + 1)))));
  };
  return <div className="magic-mask-lane" role="img" aria-label={label} onPointerDown={press} data-test="magic-mask-lane">
    {within(runs, first, last).map(([from, to]) => <span key={`${from}-${to}`} className="magic-mask-run" data-test="magic-mask-run"
      data-from={from} data-to={to}
      style={{ left: `${laneShare(from, first, last) * 100}%`, width: `${((to - from + 1) / Math.max(1, last - first + 1)) * 100}%` }} />)}
    {marks.filter(mark => mark.frame >= first && mark.frame <= last).map(mark => <span key={`${mark.frame}-${mark.add}`} className="magic-mask-mark"
      data-add={mark.add || undefined} data-frame={mark.frame} data-test="magic-mask-mark" style={{ left: `${laneShare(mark.frame, first, last) * 100}%` }} />)}
    {frame !== null && frame >= first && frame <= last && <span className="magic-mask-playhead" data-test="magic-mask-playhead"
      style={{ left: `${laneShare(frame, first, last) * 100}%` }} />}
  </div>;
}

/**
 * The objects of the mask and its click list (p. 3207): a button for each object (the one chosen takes the clicks), Add Object (the
 * next click makes a new one) and Delete Object; the Overall Track, which shows the frames tracked; and a row for each click, its object
 * and its frame, which chooses it, with its own lane, the mark of its reference frame on it, and Delete Click.
 */
export function ClickList({ labels, mask, chosen, adding, selected, runs, range, frame, disabled, onChoose, onAdd, onDelete, onSelect, onDeleteClick, onSeek }: {
  labels: MaskLabels;
  mask: Mask | null;
  /** The object that takes the clicks; none while the next click makes a new one. */
  chosen: string | null;
  /** Whether the next click makes a new object. */
  adding: boolean;
  selected: ListedClick | null;
  runs: readonly Run[];
  /** The source frames that the clip shows, first and last. */
  range: readonly [number, number];
  /** The source frame at the playhead. */
  frame: number | null;
  disabled: boolean;
  onChoose: (object: string) => void;
  onAdd: () => void;
  onDelete: (object: string) => void;
  onSelect: (click: ListedClick) => void;
  onDeleteClick: (click: ListedClick) => void;
  onSeek: (sourceFrame: number) => void;
}) {
  const objects = mask?.objects ?? [];
  const references = clickFrames(mask).map(each => ({ frame: each, add: objects.some(object => object.clicks.some(click => click.frame === each && click.add)) }));
  return <section className="magic-mask-list" aria-label={labels['Click List']} data-test="magic-mask-clicks">
    <div className="magic-mask-objects" role="toolbar" aria-label={labels.Objects}>
      {objects.map((object, at) => <button key={object.id} type="button" className="color-tool" aria-pressed={!adding && chosen === object.id}
        disabled={disabled} onClick={() => onChoose(object.id)} data-test={`magic-mask-object-${object.id}`}>{numbered(labels['Object {n}'], at + 1)}</button>)}
      {adding && objects.length > 0 && <span className="color-tool magic-mask-new" aria-current="true" data-test="magic-mask-object-new">{labels['New Object']}</span>}
      <button type="button" className="icon-btn" aria-label={labels['Add Object']} title={labels['Add Object']}
        disabled={disabled || objects.length >= MOST_OBJECTS} onClick={onAdd} data-test="magic-mask-add-object"><Plus size={12} /></button>
      <button type="button" className="icon-btn" aria-label={labels['Delete Object']} title={labels['Delete Object']}
        disabled={disabled || adding || chosen === null} onClick={() => { if (chosen !== null) onDelete(chosen); }} data-test="magic-mask-delete-object">
        <Trash2 size={12} /></button>
    </div>
    <div className="magic-mask-rows" role="list">
      <div className="magic-mask-row" role="listitem" data-test="magic-mask-overall">
        <span className="magic-mask-name">{labels['Overall Track']}</span>
        <Lane runs={runs} range={range} frame={frame} marks={references} label={labels['Overall Track']} onSeek={onSeek} />
      </div>
      {objects.map((object, at) => object.clicks.map((click, index) => {
        const isSelected = selected !== null && selected.object === object.id && selected.index === index;
        const name = `${numbered(labels['Object {n}'], at + 1)} · ${numbered(labels['Click {n}'], index + 1)}`;
        return <div key={`${object.id}-${index}`} className="magic-mask-row" role="listitem" aria-selected={isSelected}
          data-object={object.id} data-add={click.add || undefined} data-test="magic-mask-click">
          <button type="button" className="magic-mask-name" aria-pressed={isSelected} disabled={disabled}
            title={click.add ? labels['Adds to the mask'] : labels['Subtracts from the mask']} onClick={() => onSelect({ object: object.id, index })}>
            <span className="magic-mask-dot" data-add={click.add || undefined} aria-hidden="true" />
            {name}
            <span className="caption">{numbered(labels['Frame {n}'], click.frame)}</span>
          </button>
          <Lane runs={runs} range={range} frame={frame} marks={[{ frame: click.frame, add: click.add }]} label={name} onSeek={onSeek} />
          <button type="button" className="icon-btn" aria-label={`${labels['Delete Click']}: ${name}`} title={labels['Delete Click']} disabled={disabled}
            onClick={() => onDeleteClick({ object: object.id, index })} data-test="magic-mask-delete-click"><Trash2 size={11} /></button>
        </div>;
      }))}
    </div>
  </section>;
}

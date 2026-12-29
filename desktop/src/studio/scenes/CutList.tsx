import { useEffect } from 'react';
import { GridSpace, stripPieces } from '../strip';
import { useWindowed } from '../useWindowed';
import { itemsIn } from '../windowing';
import type { Clock } from '../timecode';
import { frameTimecode } from './model';
import { counted, type SceneWords } from './words';

/**
 * The Cut List of the Scene Detect window (Reference Manual 20, p. 462): one row for each cut of the list, with its number, its
 * frame and its timecode; the cut at the playhead is chosen, and a click on another puts the playhead there. N and the Down Arrow go
 * to the next, P and the Up Arrow to the one before, as the window takes those keys. The chosen row is kept in view.
 */
export function CutList({ cuts, frame, clock, words, onSeek }: {
  cuts: readonly number[];
  frame: number;
  clock: Clock;
  words: SceneWords;
  onSeek: (frame: number) => void;
}) {
  const { labels } = words;
  const windowed = useWindowed<HTMLOListElement>('y');
  const list = windowed.ref;
  const current = cuts.indexOf(frame);
  const chosen = current < 0 ? null : frame;
  const pieces = stripPieces(cuts.length, itemsIn(windowed, 24, cuts.length), current < 0 ? [] : [current], 24, 0);
  useEffect(() => {
    if (chosen === null) return;
    const row = list.current?.querySelector<HTMLElement>(`[data-frame="${chosen}"]`);
    if (row !== null && row !== undefined && typeof row.scrollIntoView === 'function') row.scrollIntoView({ block: 'nearest' });
  }, [chosen]);
  return <section className="scene-cut-list" aria-label={labels['Cut List']} data-test="scene-cut-list">
    <div className="scene-cut-list-head">
      <span className="scene-cut-list-title">{labels['Cut List']}</span>
      <span className="caption" data-test="scene-cut-count">{counted(labels['{n} cuts'], cuts.length)}</span>
    </div>
    <div className="scene-cut-row scene-cut-columns caption" aria-hidden="true">
      <span>{labels.Number}</span><span>{labels.Frame}</span><span>{labels.Timecode}</span>
    </div>
    <ol ref={list} onScroll={windowed.onScroll} className="scene-cuts" role="listbox" aria-label={labels['Cut List']}
      aria-activedescendant={chosen === null ? undefined : `scene-cut-${chosen}`} tabIndex={0} data-test="scene-cuts">
      {pieces.map(piece => {
          if (piece.kind === 'space') return <GridSpace key={piece.key} height={piece.width} />;
          const at = piece.at;
          const cut = cuts[at];
          return <li key={cut} id={`scene-cut-${cut}`} className="scene-cut-row" role="option" aria-selected={cut === chosen}
        data-frame={cut} onClick={() => onSeek(cut)} data-test="scene-cut">
        <span>{at + 1}</span>
        <span className="scene-cut-frame">{cut}</span>
        <span className="scene-cut-timecode">{frameTimecode(cut, clock)}</span>
      </li>;
        })}
    </ol>
  </section>;
}

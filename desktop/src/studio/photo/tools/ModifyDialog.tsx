import { useId, useState } from 'react';
import { useWords } from '../../../app/locale';
import { Sheet } from '../../../app/Sheet';
import type { PhotoToolsLabel } from '../../../messages/photoTools';
import './tools.css';

/** How Select ▸ Modify changes the selection (spec of 2026-11-27 §8.1 `modify`, §8.2). */
export type ModifyKind = 'expand' | 'contract' | 'feather' | 'smooth';
export const MODIFY_KINDS: readonly ModifyKind[] = ['expand', 'contract', 'feather', 'smooth'];

/** The pixels that each takes, as Photoshop bounds them, and what its dialog starts from. */
export const MODIFY_PIXELS: Readonly<Record<ModifyKind, { low: number; high: number; step: number; first: number }>> = {
  expand: { low: 1, high: 500, step: 1, first: 1 },
  contract: { low: 1, high: 500, step: 1, first: 1 },
  feather: { low: 0.1, high: 1000, step: 0.1, first: 2 },
  smooth: { low: 1, high: 500, step: 1, first: 2 },
};

/** The words of each: its item of the menu, the title of its dialog, and the name of its field. */
export const MODIFY_WORDS: Readonly<Record<ModifyKind, { item: PhotoToolsLabel; title: PhotoToolsLabel; field: PhotoToolsLabel }>> = {
  expand: { item: 'Expand', title: 'Expand Selection', field: 'Expand by' },
  contract: { item: 'Contract', title: 'Contract Selection', field: 'Contract by' },
  feather: { item: 'Feather', title: 'Feather Selection', field: 'Feather radius' },
  smooth: { item: 'Smooth', title: 'Smooth Selection', field: 'Sample radius' },
};

/** The pixels typed into the dialog of `by`, held to its step; null where they are no number or lie beyond its bounds. */
export function modifyPixels(by: ModifyKind, text: string): number | null {
  const bounds = MODIFY_PIXELS[by];
  const number = Number(text.normalize('NFKC').trim().replace('−', '-').replace(/[,。、]/g, '.'));
  if (text.trim() === '' || !Number.isFinite(number)) return null;
  const held = Math.round(number / bounds.step) * bounds.step;
  const pixels = Number(held.toFixed(bounds.step < 1 ? 1 : 0));
  return pixels < bounds.low || pixels > bounds.high ? null : pixels;
}

/**
 * The dialog of Select ▸ Modify ▸ Expand, Contract, Feather or Smooth (spec of 2026-11-27 §17.4): the pixels to grow, shrink,
 * soften or smooth the selection by, as Photoshop asks them; Apply sends them (`photo.select {kind: "modify"}`, one step), Cancel
 * and Escape change nothing.
 */
export function ModifyDialog({ by, onModify, onClose }: { by: ModifyKind; onModify: (pixels: number) => void; onClose: () => void }) {
  const words = useWords();
  const labels = words.label.studio.photoTools;
  const id = useId();
  const [text, setText] = useState(String(MODIFY_PIXELS[by].first));
  const pixels = modifyPixels(by, text);
  const apply = () => { if (pixels !== null) onModify(pixels); };
  return <Sheet title={labels[MODIFY_WORDS[by].title]} onClose={onClose} foot={<>
    <button type="button" className="btn" onClick={onClose} data-test="modify-cancel">{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={pixels === null} onClick={apply} data-test="modify-apply">{words.label.apply}</button>
  </>}>
    <form className="tool-modify" data-modify={by} data-test="modify-dialog" onSubmit={(event) => { event.preventDefault(); apply(); }}>
      <label htmlFor={id} className="tool-option-name">{labels[MODIFY_WORDS[by].field]}</label>
      <input id={id} className="field mono tool-modify-pixels" type="text" inputMode="decimal" autoComplete="off" spellCheck={false} value={text}
        aria-invalid={pixels === null || undefined} onChange={event => setText(event.target.value)} data-first data-test="modify-pixels" />
      <span className="tool-option-unit">{labels.pixels}</span>
    </form>
  </Sheet>;
}

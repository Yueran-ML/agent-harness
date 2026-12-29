import { useMemo } from 'react';
import type { Media, Op } from '../engine';
import { TextField } from '../inspector/fields';
import { usePoolText } from './poolWords';
import { SLATE_FIELDS, SLATE_WORDS, slateOps, slatesOf } from './slateFields';

/**
 * The camera, angle, scene, shot and take of the selected media, to be written: a field shows what
 * all of them have, or that they differ, and what is typed in it is set on every one of them in
 * one step. A field that is emptied takes its value away.
 */
export function SlatePanel({ media, onApply }: { media: readonly Media[]; onApply: (ops: Op[]) => Promise<boolean> }) {
  const text = usePoolText();
  const said = useMemo(() => slatesOf(media), [media]);
  return <section className="pool-audio pool-slate" aria-label={text('Shot & Scene')} data-test="pool-slate">
    <h3 className="overline">{text('Shot & Scene')}</h3>
    {SLATE_FIELDS.map(field => <TextField key={field} label={text(SLATE_WORDS[field])} name={`slate-${field}`} allowEmpty
      value={said[field]} onCommit={typed => void onApply(slateOps(media, field, typed))} />)}
  </section>;
}

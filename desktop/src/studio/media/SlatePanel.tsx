import type { Media, Op } from '../engine';
import { common } from '../inspector/common';
import { TextField } from '../inspector/fields';
import { usePoolText } from './poolWords';
import { SLATE_FIELDS, SLATE_WORDS, slateOf, slateOps } from './slateFields';

/**
 * The camera, angle, scene, shot and take of the media chosen, to be written: a field shows what
 * all of them have, or that they differ, and what is typed in it is set on every one of them in
 * one step. A field that is emptied takes its value away.
 */
export function SlatePanel({ media, onApply }: { media: readonly Media[]; onApply: (ops: Op[]) => Promise<boolean> }) {
  const text = usePoolText();
  return <section className="pool-audio pool-slate" aria-label={text('Shot & Scene')} data-test="pool-slate">
    <h3 className="overline">{text('Shot & Scene')}</h3>
    {SLATE_FIELDS.map(field => <TextField key={field} label={text(SLATE_WORDS[field])} name={`slate-${field}`} allowEmpty
      value={common(media, each => slateOf(each, field))} onCommit={typed => void onApply(slateOps(media, field, typed))} />)}
  </section>;
}

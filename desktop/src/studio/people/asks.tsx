/**
 * The question that Clear Classification asks before it removes the classes of the selected media (Reference Manual 20, p. 415:
 * "click on Remove in the warning dialog box that appears"). The action of the AI Tools menu is a plain function of the AI context
 * (`ai/actions/people.ts`), so it asks through this one place, and the question is drawn by the first host that is mounted: the
 * Collections of the media pool mount one, and the pool is where the menu is. Remove applies the change with the AI context as it
 * is then, so that a revision told meanwhile is the one it is sent at. Where no host is mounted, nothing is asked and nothing done.
 */
import { useEffect, useState, useSyncExternalStore } from 'react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import { useAiContext, type AiContext } from '../ai/context';

/** What Clear Classification asks: how many media it is of, and what Remove does, with the AI context as it is when it is clicked. */
export interface ClearAsked { count: number; remove(now: AiContext): void }

let asked: ClearAsked | null = null;
const listeners = new Set<() => void>();
/** The hosts mounted, the first of them the one that draws the question. */
const hosts: symbol[] = [];

function tell(): void {
  for (const listener of [...listeners]) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

const current = (): ClearAsked | null => asked;

/** Ask the question of Clear Classification: false where no host is mounted to ask it, and nothing is then done. */
export function askToClear(ask: ClearAsked): boolean {
  if (hosts.length === 0) return false;
  asked = ask;
  tell();
  return true;
}

/** Put the question away, answered or not. */
function settle(): void {
  if (asked === null) return;
  asked = null;
  tell();
}

/**
 * The question of Clear Classification, drawn by the first host mounted: how many media lose their category and subcategories,
 * that Undo brings them back (this one can be undone, where DaVinci Resolve's cannot), Cancel, which it begins at, and Remove.
 */
export function ClearClassificationAsk() {
  const ctx = useAiContext();
  const words = useWords();
  const labels = words.label.studio.people;
  const hints = words.hint.studio.people;
  const [own] = useState(() => Symbol('Clear Classification'));
  useEffect(() => {
    hosts.push(own);
    // A question asked while another host went away is drawn by this one now.
    tell();
    return () => {
      const at = hosts.indexOf(own);
      if (at >= 0) hosts.splice(at, 1);
      if (hosts.length === 0) asked = null;
    };
  }, [own]);
  const shown = useSyncExternalStore(subscribe, current, current);
  if (shown === null || hosts[0] !== own) return null;
  const remove = () => {
    settle();
    if (ctx !== null) shown.remove(ctx);
  };
  const said = hints['The audio category and subcategories of {n} media items will be removed. Undo brings them back.'].replace('{n}', String(shown.count)).replace('of 1 media items', 'of 1 media item');
  return <Sheet title={labels['Clear Classification']} onClose={settle} foot={<>
    <button type="button" className="btn" onClick={settle} data-first data-test="clear-classification-cancel">{labels.Cancel}</button>
    <button type="button" className="btn btn-main" onClick={remove} data-test="clear-classification-remove">{labels.Remove}</button>
  </>}>
    <p className="people-ask" data-test="clear-classification-words">{said}</p>
  </Sheet>;
}

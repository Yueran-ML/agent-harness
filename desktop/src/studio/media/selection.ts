export interface Selection { ids: string[]; focus: string | null; anchor: string | null }
export const EMPTY_SELECTION: Selection = { ids: [], focus: null, anchor: null };

/**
 * Extend from the last plain/toggle click; keep the list's order for multi-item operations. It goes
 * through the order a few times, however much is chosen. The media pool keeps what is chosen in it
 * as a set (`chosen.ts`); this is for the lists of the Photo page.
 */
export function choose(selection: Selection, order: readonly string[], id: string, toggle: boolean, extend: boolean): Selection {
  const to = order.indexOf(id);
  if (to < 0) return selection;
  const from = extend && selection.anchor !== null ? order.indexOf(selection.anchor) : -1;
  let ids: Set<string>;
  if (from >= 0) {
    ids = new Set(toggle ? selection.ids : []);
    for (let at = Math.min(from, to); at <= Math.max(from, to); at += 1) ids.add(order[at]);
  } else if (toggle) {
    ids = new Set(selection.ids);
    if (!ids.delete(id)) ids.add(id);
  } else ids = new Set([id]);
  return { ids: order.filter(each => ids.has(each)), focus: id, anchor: extend ? selection.anchor ?? id : id };
}

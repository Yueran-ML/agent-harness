/**
 * What is chosen in the media pool, kept so that a bin of twenty thousand media costs no more than
 * one of twenty: the selected media are a set (asking whether one is chosen is one look), and the
 * order that the pool shows them in carries where each stands (a range of Shift is taken by places,
 * without looking for either of its ends). Nothing here goes through the media once for each one
 * chosen.
 *
 * The media are named by their ids, not by their places: the places change with every sort, filter
 * and edit of the project, and what is chosen stays chosen through them. A range is worked out
 * anew, by the places of the order as it is when Shift is used. Media that a filter hides stay
 * chosen and come back with it; what is done to the chosen media is done to those shown (`chosenOf`).
 */

/** The order that a list shows its items in, with the place of each. */
export interface Order {
  readonly ids: readonly string[];
  readonly at: ReadonlyMap<string, number>;
}

export function orderOf(ids: readonly string[]): Order {
  const at = new Map<string, number>();
  for (let place = 0; place < ids.length; place += 1) at.set(ids[place], place);
  return { ids, at };
}

export interface Chosen {
  readonly ids: ReadonlySet<string>;
  /** The one that has the keyboard, and whose facts are told. */
  readonly focus: string | null;
  /** Where a range of Shift begins: the last one chosen without Shift. */
  readonly anchor: string | null;
}

export const NONE_CHOSEN: Chosen = { ids: new Set<string>(), focus: null, anchor: null };

/** One alone. */
export const only = (id: string): Chosen => ({ ids: new Set([id]), focus: id, anchor: id });

/**
 * What is chosen after `id` is clicked, or reached by a key: alone; with Ctrl (`toggle`) added to
 * what is chosen, or taken from it; with Shift (`extend`) everything from the anchor to it, in the
 * place of what was chosen, or with Ctrl as well added to it. Shift with no anchor in the order
 * (none yet, or one that a filter hides) is a click without it. An id that the order has not
 * changes nothing.
 */
export function pick(chosen: Chosen, order: Order, id: string, toggle: boolean, extend: boolean): Chosen {
  const to = order.at.get(id);
  if (to === undefined) return chosen;
  const from = extend && chosen.anchor !== null ? order.at.get(chosen.anchor) : undefined;
  if (from !== undefined) {
    const ids = new Set(toggle ? chosen.ids : []);
    const low = Math.min(from, to);
    const high = Math.max(from, to);
    for (let place = low; place <= high; place += 1) ids.add(order.ids[place]);
    return { ids, focus: id, anchor: chosen.anchor };
  }
  if (!toggle) return only(id);
  const ids = new Set(chosen.ids);
  if (!ids.delete(id)) ids.add(id);
  return { ids, focus: id, anchor: id };
}

/** Everything that the order shows, the keyboard staying on `focus` where the order has it. */
export function pickAll(order: Order, focus: string | null): Chosen {
  const first = order.ids[0] ?? null;
  return { ids: new Set(order.ids), focus: focus !== null && order.at.has(focus) ? focus : first, anchor: first };
}

/** Those of `items` that are chosen, in the order of `items`. */
export function chosenOf<T extends { id: string }>(items: readonly T[], chosen: Chosen): T[] {
  if (chosen.ids.size === 0) return [];
  return items.filter(each => chosen.ids.has(each.id));
}

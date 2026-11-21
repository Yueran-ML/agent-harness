/**
 * What is chosen in the media pool (`src/studio/media/chosen.ts`): every way of clicking, what a
 * filter and a sort leave of it, and that a large order costs it no more than a small one. And the
 * lists of the Photo page, which choose as they did (`selection.ts`).
 */
import { describe, expect, it } from 'vitest';
import { chosenOf, NONE_CHOSEN, only, orderOf, pick, pickAll, type Chosen, type Order } from '../src/studio/media/chosen';
import { choose, EMPTY_SELECTION } from '../src/studio/media/selection';

const order = orderOf(['a', 'b', 'c', 'd', 'e', 'f']);
const ids = (chosen: Chosen) => [...chosen.ids].sort();
/** Clicks, one after another: each an id, and whether Ctrl and Shift are held. */
const clicks = (within: Order, ...made: [id: string, ctrl?: boolean, shift?: boolean][]) =>
  made.reduce((chosen, [id, ctrl = false, shift = false]) => pick(chosen, within, id, ctrl, shift), NONE_CHOSEN);

describe('an order', () => {
  it('knows the place of each of its ids', () => {
    expect(order.ids).toEqual(['a', 'b', 'c', 'd', 'e', 'f']);
    expect([order.at.get('a'), order.at.get('d'), order.at.get('f'), order.at.get('z')]).toEqual([0, 3, 5, undefined]);
  });
});

describe('a click in the media pool', () => {
  it('chooses the one clicked alone, and begins a range at it', () => {
    const chosen = clicks(order, ['b'], ['d']);
    expect(ids(chosen)).toEqual(['d']);
    expect([chosen.focus, chosen.anchor]).toEqual(['d', 'd']);
  });

  it('with Ctrl adds the one clicked to what is chosen, and takes it away where it was chosen', () => {
    const added = clicks(order, ['b'], ['d', true], ['f', true]);
    expect(ids(added)).toEqual(['b', 'd', 'f']);
    expect([added.focus, added.anchor]).toEqual(['f', 'f']);
    const taken = pick(added, order, 'd', true, false);
    expect(ids(taken)).toEqual(['b', 'f']);
    // The one taken away has the keyboard, and the next range begins at it.
    expect([taken.focus, taken.anchor]).toEqual(['d', 'd']);
  });

  it('with Shift chooses everything from the anchor to the one clicked, in the place of what was chosen, in either direction', () => {
    const down = clicks(order, ['b'], ['e', false, true]);
    expect(ids(down)).toEqual(['b', 'c', 'd', 'e']);
    expect([down.focus, down.anchor]).toEqual(['e', 'b']);
    const up = clicks(order, ['e'], ['b', false, true]);
    expect(ids(up)).toEqual(['b', 'c', 'd', 'e']);
    expect([up.focus, up.anchor]).toEqual(['b', 'e']);
  });

  it('with Shift again takes the range anew from the same anchor, so that a range grows and shrinks', () => {
    const chosen = clicks(order, ['c'], ['f', false, true], ['d', false, true], ['a', false, true]);
    expect(ids(chosen)).toEqual(['a', 'b', 'c']);
    expect(chosen.anchor).toBe('c');
  });

  it('with Ctrl and Shift adds the range to what is chosen', () => {
    const chosen = clicks(order, ['a'], ['c', true], ['e', true, true]);
    expect(ids(chosen)).toEqual(['a', 'c', 'd', 'e']);
    expect([chosen.focus, chosen.anchor]).toEqual(['e', 'c']);
  });

  it('with Shift and nothing chosen yet is a click without it', () => {
    const chosen = pick(NONE_CHOSEN, order, 'c', false, true);
    expect(ids(chosen)).toEqual(['c']);
    expect([chosen.focus, chosen.anchor]).toEqual(['c', 'c']);
  });

  it('on an id that the order has not changes nothing', () => {
    const before = only('b');
    expect(pick(before, order, 'z', false, false)).toBe(before);
    expect(pick(before, order, 'z', true, true)).toBe(before);
  });

  it('never changes what was chosen before it', () => {
    const before = clicks(order, ['a'], ['b', true]);
    pick(before, order, 'c', true, false);
    pick(before, order, 'e', true, true);
    expect(ids(before)).toEqual(['a', 'b']);
  });
});

describe('choosing everything', () => {
  it('chooses all that the order shows, the keyboard staying where it was', () => {
    const chosen = pickAll(order, 'd');
    expect(ids(chosen)).toEqual(['a', 'b', 'c', 'd', 'e', 'f']);
    expect([chosen.focus, chosen.anchor]).toEqual(['d', 'a']);
  });

  it('gives the keyboard to the first where the one that had it is not shown, and chooses nothing of an empty order', () => {
    expect(pickAll(order, 'z').focus).toBe('a');
    expect(pickAll(order, null).focus).toBe('a');
    const none = pickAll(orderOf([]), 'a');
    expect([none.ids.size, none.focus, none.anchor]).toEqual([0, null, null]);
  });
});

describe('what is chosen, through a filter', () => {
  const items = ['a', 'b', 'c', 'd', 'e', 'f'].map(id => ({ id }));
  const filtered = orderOf(['a', 'c', 'e']);

  it('stays chosen where the filter hides it, and is acted on only where it is shown', () => {
    const chosen = clicks(order, ['a'], ['b', true], ['c', true]);
    expect(chosenOf(items.filter(each => filtered.at.has(each.id)), chosen)).toEqual([{ id: 'a' }, { id: 'c' }]);
    // The filter is lifted: everything that was chosen is chosen still.
    expect(chosenOf(items, chosen)).toEqual([{ id: 'a' }, { id: 'b' }, { id: 'c' }]);
  });

  it('keeps what is hidden when one more is added with Ctrl, and lets it go at a click without it', () => {
    const chosen = clicks(order, ['b'], ['d', true]);
    expect(ids(pick(chosen, filtered, 'e', true, false))).toEqual(['b', 'd', 'e']);
    expect(ids(pick(chosen, filtered, 'e', false, false))).toEqual(['e']);
  });

  it('takes a range of Shift over what the filter shows, and not over what it hides', () => {
    const chosen = clicks(filtered, ['a'], ['e', false, true]);
    expect(ids(chosen)).toEqual(['a', 'c', 'e']);
  });

  it('begins anew at a Shift-click where the filter hides the anchor', () => {
    const chosen = pick(only('b'), filtered, 'e', false, true);
    expect(ids(chosen)).toEqual(['e']);
    expect(chosen.anchor).toBe('e');
  });
});

describe('what is chosen, through a sort', () => {
  const turned = orderOf(['f', 'e', 'd', 'c', 'b', 'a']);
  const mixed = orderOf(['c', 'a', 'f', 'b', 'e', 'd']);

  it('is the same media in another order', () => {
    const chosen = clicks(order, ['b'], ['d', false, true]);
    const items = turned.ids.map(id => ({ id }));
    expect(chosenOf(items, chosen)).toEqual([{ id: 'd' }, { id: 'c' }, { id: 'b' }]);
  });

  it('takes the next range of Shift by the places of the new order, from the same anchor', () => {
    const chosen = pick(only('a'), mixed, 'b', false, true);
    // From a to b as they are sorted now: a, f, b.
    expect(ids(chosen)).toEqual(['a', 'b', 'f']);
    expect(chosen.anchor).toBe('a');
  });
});

describe('what is chosen among twenty thousand', () => {
  const many = Array.from({ length: 20_000 }, (_, at) => `m${at + 1}`);
  /** An order that counts how often the place of an id is asked for. */
  function counted(): { order: Order; asked: () => number } {
    let asked = 0;
    const real = orderOf(many);
    const at = new Map(real.at);
    const get = at.get.bind(at);
    at.get = (id: string) => { asked += 1; return get(id); };
    return { order: { ids: real.ids, at }, asked: () => asked };
  }

  it('takes a range from the first to the last by asking for two places, whatever lies between', () => {
    const { order: large, asked } = counted();
    const chosen = pick(only('m1'), large, 'm20000', false, true);
    expect(chosen.ids.size).toBe(20_000);
    expect(asked()).toBe(2);
  });

  it('adds one to everything chosen, or takes one away, by asking for one place', () => {
    const { order: large, asked } = counted();
    const all = pickAll(large, 'm7');
    expect(all.ids.size).toBe(20_000);
    const less = pick(all, large, 'm9000', true, false);
    expect(less.ids.size).toBe(19_999);
    expect(less.ids.has('m9000')).toBe(false);
    expect(asked()).toBe(1);
  });

  it('gives those chosen in the order shown', () => {
    const large = orderOf(many);
    const chosen = clicks(large, ['m15000'], ['m3', true], ['m19999', true]);
    expect(chosenOf(many.map(id => ({ id })), chosen).map(each => each.id)).toEqual(['m3', 'm15000', 'm19999']);
    expect(chosenOf(many.map(id => ({ id })), NONE_CHOSEN)).toEqual([]);
  });
});

describe('the lists of the Photo page', () => {
  const photos = ['a', 'b', 'c', 'd', 'e'];

  it('choose one, add and take away with Ctrl, and take a range with Shift, in the order of the list', () => {
    const one = choose(EMPTY_SELECTION, photos, 'd', false, false);
    expect(one).toEqual({ ids: ['d'], focus: 'd', anchor: 'd' });
    const two = choose(one, photos, 'b', true, false);
    expect(two).toEqual({ ids: ['b', 'd'], focus: 'b', anchor: 'b' });
    expect(choose(two, photos, 'd', true, false)).toEqual({ ids: ['b'], focus: 'd', anchor: 'd' });
    expect(choose(two, photos, 'e', false, true)).toEqual({ ids: ['b', 'c', 'd', 'e'], focus: 'e', anchor: 'b' });
    expect(choose(two, photos, 'a', true, true)).toEqual({ ids: ['a', 'b', 'd'], focus: 'a', anchor: 'b' });
  });

  it('leave what is chosen as it is at an id that the list has not, and drop what the list shows no more', () => {
    const before = { ids: ['a', 'z'], focus: 'a', anchor: 'a' };
    expect(choose(before, photos, 'q', false, false)).toBe(before);
    expect(choose(before, photos, 'c', true, false).ids).toEqual(['a', 'c']);
  });
});

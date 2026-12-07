/**
 * The turn of a wheel as a control that moves by steps takes it (`src/studio/wheel.ts`): elsewhere than on macOS each event is one
 * step, as Windows tells a notch of a mouse by one event; on macOS the small events of a trackpad, of a Magic Mouse or of a wheel
 * are added up for each control, and a step is taken for each detent of them.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { stepFactor, WHEEL_UNITS, wheelSteps, wheelTurn, type WheelRest } from '../src/studio/wheel';

afterEach(() => { vi.unstubAllGlobals(); });

const on = (platform: string) => vi.stubGlobal('window', { columbina: { platform } });
/** The steps of each turn in order, over one control, whose rest is given back too. */
const turns = (deltas: readonly number[], deltaMode = 0, rest: WheelRest = { current: 0 }) => ({ steps: deltas.map(delta => wheelSteps(delta, deltaMode, rest)), rest });
const sum = (values: readonly number[]) => values.reduce((total, value) => total + value, 0);

describe('the steps of a wheel on macOS', () => {
  it('takes a step for each detent of 40 pixels that the small events of a swipe add up to', () => {
    on('darwin');
    const ten = turns(Array.from({ length: 10 }, () => -4));
    expect(ten.steps).toEqual([0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    expect(ten.rest.current).toBe(0);
    // Thirty events of 4 pixels are three detents: three steps, one at each tenth event.
    const thirty = turns(Array.from({ length: 30 }, () => -4));
    expect(sum(thirty.steps)).toBe(3);
    expect(thirty.steps.flatMap((steps, at) => (steps === 0 ? [] : [at]))).toEqual([9, 19, 29]);
    // Down is below zero, as the delta of a turn up is.
    expect(sum(turns(Array.from({ length: 30 }, () => 4)).steps)).toBe(-3);
  });

  it('takes a detent of a wheel, 40 pixels, for one step, and a long event for several', () => {
    on('darwin');
    expect(turns([-40, -40, -40]).steps).toEqual([1, 1, 1]);
    const long = turns([-100]);
    expect(long.steps).toEqual([2]);
    expect(long.rest.current).toBe(60);
    expect(turns([-400]).steps).toEqual([10]);
  });

  it('takes a line as a third of a detent and a page as one, as the viewer does', () => {
    on('darwin');
    expect(WHEEL_UNITS).toEqual([3, 40, 120]);
    expect(turns([3], 1).steps).toEqual([-1]);
    expect(turns([1, 1, 1], 1).steps).toEqual([0, 0, -1]);
    expect(turns([-1], 2).steps).toEqual([1]);
    // A mode that the page does not know of is taken in pixels.
    expect(turns([-40], 7).steps).toEqual([1]);
  });

  it('drops what is left of a detent where the wheel turns back, and keeps it while it turns on', () => {
    on('darwin');
    const rest = { current: 0 };
    expect(turns([-20], 0, rest).steps).toEqual([0]);
    expect(rest.current).toBe(60);
    // Back the other way: the 60 units up are dropped, and 36 pixels down are not a detent yet.
    expect(turns([4, 32], 0, rest).steps).toEqual([0, 0]);
    expect(rest.current).toBe(-108);
    expect(turns([4], 0, rest).steps).toEqual([-1]);
    expect(rest.current).toBe(0);
    // A turn of nothing leaves the rest as it is.
    rest.current = 30;
    expect(turns([0, -0], 0, rest).steps).toEqual([0, 0]);
    expect(rest.current).toBe(30);
  });
});

describe.each(['win32', 'linux'])('the steps of a wheel on %s', platform => {
  it('takes every event for one step, however far it turns, and keeps no rest', () => {
    on(platform);
    const rest = { current: 0 };
    expect(turns([-4, -100, -400, 4, 100, 400], 0, rest).steps).toEqual([1, 1, 1, -1, -1, -1]);
    expect(turns([3, -3], 1, rest).steps).toEqual([-1, 1]);
    expect(turns([-1], 2, rest).steps).toEqual([1]);
    expect(rest.current).toBe(0);
    // A turn of nothing is a step down, as each control took a delta that is not below zero before.
    expect(turns([0], 0, rest).steps).toEqual([-1]);
  });
});

describe('the turn of a wheel with Shift held', () => {
  it('is told sideways on macOS, and taken for the turn of the wheel there', () => {
    on('darwin');
    expect(wheelTurn({ deltaX: 40, deltaY: 0, shiftKey: true })).toBe(40);
    expect(wheelTurn({ deltaX: -40, deltaY: 0, shiftKey: true })).toBe(-40);
    // Without Shift a sideways swipe is no turn of the wheel, and with a turn down it is that turn.
    expect(wheelTurn({ deltaX: 40, deltaY: 0, shiftKey: false })).toBe(0);
    expect(wheelTurn({ deltaX: 40, deltaY: -8, shiftKey: true })).toBe(-8);
  });

  it.each(['win32', 'linux'])('is the turn up and down alone on %s', platform => {
    on(platform);
    expect(wheelTurn({ deltaX: 40, deltaY: 0, shiftKey: true })).toBe(0);
    expect(wheelTurn({ deltaX: 40, deltaY: 100, shiftKey: true })).toBe(100);
  });
});

describe('the factor of a number of steps', () => {
  it('is the factor up or down for one step, as it was before, and its power for several', () => {
    expect(stepFactor(1, 1.1, 1 / 1.1)).toBe(1.1);
    expect(stepFactor(-1, 1.1, 1 / 1.1)).toBe(1 / 1.1);
    expect(stepFactor(-1, 1.25, 0.8)).toBe(0.8);
    expect(stepFactor(3, 2, 0.5)).toBe(8);
    expect(stepFactor(-2, 2, 0.5)).toBe(0.25);
    expect(stepFactor(0, 2, 0.5)).toBe(1);
  });
});

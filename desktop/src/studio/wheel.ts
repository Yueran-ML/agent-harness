/**
 * The turn of a wheel, as a control that moves by steps takes it: a fader, a knob, the zoom of a node editor, the height of the
 * waveforms. Windows tells a notch of the wheel of a mouse by one event of about 100 pixels, and each event is a step there. On
 * macOS a trackpad or a Magic Mouse tells a swipe by tens of events of a few pixels each, and goes on telling them as the swipe
 * glides to a stop; a wheel tells a notch by one event of 40 pixels. Each event taken for a step there would move a control tens of
 * steps at a swipe. So on macOS what the events tell is added up for each control, and a step is taken for each notch of it, as
 * the viewer counts its wheel (`useViewerPointer`).
 */
import { onMac } from '../app/system';

/**
 * Units of 120 a detent for each unit of `WheelEvent.deltaY`, by its `deltaMode`: on macOS a
 * detent of a wheel is 40 pixels, and a line of the system is a third of a detent.
 */
export const WHEEL_UNITS = [3, 40, 120];

/** The units of a detent. */
const DETENT = 120;

/** What a turn of the wheel over a control has told that is not a whole step yet, kept for the control (`useRef(0)`). */
export interface WheelRest { current: number }

/** What an event of the wheel tells of its turn, as the page and React hand it over. */
export interface WheelTurn { deltaX: number; deltaY: number; shiftKey: boolean }

/**
 * How far the wheel turned, up and down, in the units of its `deltaMode`. On macOS Shift turns a wheel sideways: the turn is
 * told across (`deltaX`), and is taken here for the turn of the wheel with Shift held, as Windows tells it. Elsewhere it is the
 * turn up and down alone.
 */
export function wheelTurn(event: WheelTurn): number {
  return onMac() && event.deltaY === 0 && event.shiftKey ? event.deltaX : event.deltaY;
}

/**
 * The steps that a turn of the wheel of `delta`, in the units of `deltaMode`, makes over a control: a step up (a delta below zero)
 * counts one, and a step down minus one. Elsewhere than on macOS every event is one step, up where its delta is below zero and
 * down otherwise, however far it turns. On macOS the turns are added up in `rest`, and a step is taken for each detent of them,
 * several at once for a long one; what is left of a detent waits for the next turn, and is dropped where the wheel turns back.
 */
export function wheelSteps(delta: number, deltaMode: number, rest: WheelRest): number {
  if (!onMac()) return delta < 0 ? 1 : -1;
  const units = -delta * (WHEEL_UNITS[deltaMode] ?? WHEEL_UNITS[0]);
  if (!units) return 0;
  if (Math.sign(units) !== Math.sign(rest.current)) rest.current = 0;
  rest.current += units;
  // No step is zero, not minus zero, for a turn down that is no detent yet.
  const steps = Math.trunc(rest.current / DETENT) || 0;
  rest.current -= steps * DETENT;
  return steps;
}

/** What an event of the wheel tells of a pinch, as the page and React hand it over. */
export interface Pinch { ctrlKey: boolean; deltaMode: number; deltaY: number }

/**
 * What a pinch of a trackpad on macOS zooms a view by, or null for an event that is no pinch. Chromium tells a pinch there as
 * events of the wheel in pixels with Control held, each of a delta of about -100 times the natural log of what the fingers have
 * zoomed by since the last one: a spread is told as a turn up, and zooms in. Such events are not added up into detents, as the
 * turns of a wheel are, for a pinch zooms as far as the fingers spread, and a pinch that doubles the view would take it a step
 * of a tenth. Elsewhere than on macOS Ctrl with the wheel is the wheel, and nothing is a pinch.
 */
export function pinchZoom(event: Pinch): number | null {
  return onMac() && event.ctrlKey && event.deltaMode === 0 ? Math.exp(-event.deltaY / 100) : null;
}

/** What a value is multiplied by for `steps`: by `up` for each step up, by `down` for each step down, and by one for none. */
export function stepFactor(steps: number, up: number, down: number): number {
  return (steps > 0 ? up : down) ** Math.abs(steps);
}

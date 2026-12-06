/**
 * A click with Control on macOS (`src/studio/clicks.ts`): there it is the right click, whatever other keys are held with it, and
 * elsewhere it is a click.
 */
import { afterEach, expect, it, vi } from 'vitest';
import { contextClick } from '../src/studio/clicks';

afterEach(() => { vi.unstubAllGlobals(); });

/** A press of the pointer as the page is told of it: `button` 0 is the left one and 2 the right one. */
const press = (button: number, keys: { ctrlKey?: boolean; metaKey?: boolean; altKey?: boolean; shiftKey?: boolean } = {}) =>
  ({ button, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...keys });

it('takes a press of the left button with Control on macOS for the right click, with ⌘, ⌥ or Shift held besides or without them', () => {
  vi.stubGlobal('window', { columbina: { platform: 'darwin' } });
  expect(contextClick(press(0, { ctrlKey: true }))).toBe(true);
  expect(contextClick(press(0, { ctrlKey: true, metaKey: true }))).toBe(true);
  expect(contextClick(press(0, { ctrlKey: true, altKey: true }))).toBe(true);
  expect(contextClick(press(0, { ctrlKey: true, shiftKey: true }))).toBe(true);
  expect(contextClick(press(0, { ctrlKey: true, metaKey: true, altKey: true, shiftKey: true }))).toBe(true);
});

it('takes the right button, a click with ⌘ and a click without Control on macOS for what they are', () => {
  vi.stubGlobal('window', { columbina: { platform: 'darwin' } });
  // The right button with Control or without it is the right click already, as the page is told of it.
  expect(contextClick(press(2))).toBe(false);
  expect(contextClick(press(2, { ctrlKey: true }))).toBe(false);
  // ⌘ is held in the place of Ctrl with a click, which stays a click.
  expect(contextClick(press(0, { metaKey: true }))).toBe(false);
  expect(contextClick(press(0))).toBe(false);
  expect(contextClick(press(0, { altKey: true, shiftKey: true }))).toBe(false);
  // The middle button with Control is no right click either.
  expect(contextClick(press(1, { ctrlKey: true }))).toBe(false);
});

it('takes a press of the left button with Control in the floating window of the video scopes on macOS for the right click, as its own bridge names the system', () => {
  vi.stubGlobal('window', { columbinaScopes: { platform: 'darwin' } });
  expect(contextClick(press(0, { ctrlKey: true }))).toBe(true);
  expect(contextClick(press(0, { metaKey: true }))).toBe(false);
});

it('takes no click for the right click on Windows and on Linux, where Ctrl with a click is a click', () => {
  for (const platform of ['win32', 'linux']) {
    vi.stubGlobal('window', { columbina: { platform } });
    for (const keys of [{ ctrlKey: true }, { ctrlKey: true, metaKey: true }, { ctrlKey: true, altKey: true }, { ctrlKey: true, shiftKey: true }, { metaKey: true }, {}]) {
      for (const button of [0, 1, 2]) expect(contextClick(press(button, keys)), `${platform} ${button} ${JSON.stringify(keys)}`).toBe(false);
    }
  }
});

it('takes no click for the right click where the page has no bridge, or where there is no page', () => {
  expect(typeof window).toBe('undefined');
  expect(contextClick(press(0, { ctrlKey: true }))).toBe(false);
  vi.stubGlobal('window', {});
  expect(contextClick(press(0, { ctrlKey: true }))).toBe(false);
  vi.stubGlobal('window', { columbina: {} });
  expect(contextClick(press(0, { ctrlKey: true }))).toBe(false);
});

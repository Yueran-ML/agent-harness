/**
 * The keys of the timeline held with Option on a Mac (`src/studio/timeline/editKeys.ts`). There Option types another sign for a
 * letter (⌥X types ≈, ⌥⌘L ¬, and ⌥E is a dead key), so that a letter held with it is known by where it lies; elsewhere a key
 * is known by what it types, as a Dvorak keyboard types it.
 */
import { afterEach, expect, it, vi } from 'vitest';
import type { Key } from '../src/app/keys';
import { editKey } from '../src/studio/timeline/editKeys';

afterEach(() => { vi.unstubAllGlobals(); });

const key = (value: string, fields: Partial<Key> = {}): Key => ({ key: value, ctrl: false, meta: false, shift: false, alt: false, composing: false, repeat: false, ...fields });

it('links the clips chosen by ⌥⌘L and clears the In and Out points by ⌥X on a Mac, as Option types ¬ and ≈ with those letters', () => {
  vi.stubGlobal('window', { columbina: { platform: 'darwin' } });
  expect(editKey(key('¬', { code: 'KeyL', meta: true, alt: true }))).toEqual({ kind: 'link' });
  expect(editKey(key('≈', { code: 'KeyX', alt: true }))).toEqual({ kind: 'mark', edge: 'clear' });
  // Control with Option links as well, as Ctrl+Alt+L does elsewhere.
  expect(editKey(key('¬', { code: 'KeyL', ctrl: true, alt: true }))).toEqual({ kind: 'link' });
  // A key that types no sign of its own, as one that the page is told of without where it lies, is known by what it types.
  expect(editKey(key('l', { meta: true, alt: true }))).toEqual({ kind: 'link' });
  expect(editKey(key('x', { alt: true }))).toEqual({ kind: 'mark', edge: 'clear' });
});

it('takes no other letter held with Option on a Mac for one of these keys, whatever it types', () => {
  vi.stubGlobal('window', { columbina: { platform: 'darwin' } });
  // ⌥E is a dead key, ⌥⌘E types ´, and ⇧⌥⌘L types Ò, which with Shift is no link.
  expect(editKey(key('Dead', { code: 'KeyE', alt: true }))).toBeNull();
  expect(editKey(key('´', { code: 'KeyE', meta: true, alt: true }))).toBeNull();
  expect(editKey(key('Ò', { code: 'KeyL', meta: true, alt: true, shift: true }))).toBeNull();
  // Where a US keyboard has L, a Dvorak keyboard has N: the key is known by where it lies, as it is in the node editor.
  expect(editKey(key('¬', { code: 'KeyN', meta: true, alt: true }))).toBeNull();
  // The keys that are known by where they lie already stay so: ⌥⇧1 locks V1, and ⌥⌘ with plus changes the gain.
  expect(editKey(key('⁄', { code: 'Digit1', alt: true, shift: true }))).toEqual({ kind: 'lock', tracks: 'video', number: 1 });
  expect(editKey(key('≠', { code: 'Equal', meta: true, alt: true }))).toEqual({ kind: 'gain', delta: 1 });
  // A letter without Option is the letter typed, as before.
  expect(editKey(key('l', { code: 'KeyP', meta: true, shift: true }))).toEqual({ kind: 'linked' });
});

it('knows a letter held with Alt by what it types on Windows and on Linux, wherever it lies', () => {
  for (const platform of ['win32', 'linux']) {
    vi.stubGlobal('window', { columbina: { platform } });
    // On a Dvorak keyboard the key where a US keyboard has L types N, and the one where it has X types Q.
    expect(editKey(key('n', { code: 'KeyL', ctrl: true, alt: true })), platform).toBeNull();
    expect(editKey(key('q', { code: 'KeyX', alt: true })), platform).toBeNull();
    expect(editKey(key('l', { code: 'KeyP', ctrl: true, alt: true })), platform).toEqual({ kind: 'link' });
    expect(editKey(key('x', { code: 'KeyB', alt: true })), platform).toEqual({ kind: 'mark', edge: 'clear' });
    // The signs of the Option layer of a Mac are no letters there.
    expect(editKey(key('¬', { code: 'KeyL', ctrl: true, alt: true })), platform).toBeNull();
    expect(editKey(key('≈', { code: 'KeyX', alt: true })), platform).toBeNull();
  }
});

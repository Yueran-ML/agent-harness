// @vitest-environment jsdom
/** What the pages of Columbina kept in the storage of the window, read under the keys of Clavilux. */
import { readFileSync } from 'node:fs';
import { afterEach, describe, expect, it } from 'vitest';
import { carryOldStorage, newKeyOf, storageCarriedKey } from '../src/app/oldNames';

afterEach(() => localStorage.clear());

describe('the storage of Columbina', () => {
  it('is copied to the keys of Clavilux once, where they hold nothing', () => {
    localStorage.setItem('columbina-theme-v3', 'moonwhite');
    localStorage.setItem('columbina-opening', 'never');
    localStorage.setItem('columbina.studio.memories:F:\\work', '{"a":1}');
    localStorage.setItem('columbina-language', 'ja');
    localStorage.setItem('clavilux-language', 'zh-CN');
    localStorage.setItem('fairlight.glide_ms', '300');
    expect(carryOldStorage(localStorage).sort()).toEqual(['clavilux-opening', 'clavilux-theme-v3', 'clavilux.studio.memories:F:\\work']);
    expect(localStorage.getItem('clavilux-theme-v3')).toBe('moonwhite');
    expect(localStorage.getItem('clavilux.studio.memories:F:\\work')).toBe('{"a":1}');
    // What Clavilux holds already stays, and so do the keys of Columbina and the others.
    expect(localStorage.getItem('clavilux-language')).toBe('zh-CN');
    expect(localStorage.getItem('columbina-opening')).toBe('never');
    expect(localStorage.getItem('fairlight.glide_ms')).toBe('300');
    expect(localStorage.getItem(storageCarriedKey)).toBe('1');
    // A key that the user cleared since, as the language of the system, is not brought back at the next start.
    localStorage.removeItem('clavilux-opening');
    expect(carryOldStorage(localStorage)).toEqual([]);
    expect(localStorage.getItem('clavilux-opening')).toBeNull();
  });

  it('names a key of Clavilux for every key that Columbina named after itself, and for no other', () => {
    expect(newKeyOf('columbina-music-muted')).toBe('clavilux-music-muted');
    expect(newKeyOf('columbina.photo.export')).toBe('clavilux.photo.export');
    expect(newKeyOf('columbina')).toBeNull();
    expect(newKeyOf('columbinas-x')).toBeNull();
    expect(newKeyOf('my-columbina-x')).toBeNull();
    expect(newKeyOf('clavilux-size')).toBeNull();
  });

  it('is copied in the main window and in that of the scopes before anything there reads the storage', () => {
    for (const file of ['../src/main.tsx', '../src/scopes/main.tsx']) {
      const source = readFileSync(new URL(file, import.meta.url), 'utf8');
      const carried = source.indexOf('carryOldStorage(localStorage)');
      expect(carried, file).toBeGreaterThan(0);
      expect(source.indexOf('initialSize()'), file).toBeGreaterThan(carried);
    }
  });
});

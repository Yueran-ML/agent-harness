// @vitest-environment jsdom
/**
 * The theme of the window as the page wears it: one of the two, a theme of the user's own as its
 * file says, and the first frame, which is drawn before the shell has said anything.
 */
import { act, cleanup, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/app/App';
import { openingStorageKey } from '../src/app/opening';
import type { ThemeEntry } from '../src/bridge';
import { createMockThemes } from '../src/mock';
import { applyTheme, initialLook, themeLookStorageKey, themeStorageKey, themeTokens } from '../src/themes';
import { gitHubWith, likeABrowser, workspaceWith } from './mounted';

const held = vi.hoisted(() => ({ workspace: null as unknown, github: null as unknown }));
vi.mock('../src/useWorkspace', () => ({ useWorkspace: () => held.workspace }));
vi.mock('../src/useUpdates', () => ({ useUpdates: () => ({ about: null, found: null, asking: false, checkNow: () => {} }) }));
vi.mock('../src/useGitHub', async original => ({ ...await original<object>(), useGitHub: () => held.github }));
vi.mock('../src/useAssistant', async () => {
  const { noAssistant } = await import('./assistantAside');
  return { useAssistant: () => noAssistant };
});
vi.mock('../src/BackgroundMusic', () => ({
  useBackgroundMusic: () => ({ hasTrack: false, muted: false, setMuted: () => {} }),
  MusicTitlebar: () => null,
  MusicSettings: () => null,
}));
vi.mock('../src/StartupVideo', () => ({ StartupVideo: () => null }));

const root = () => document.documentElement;
/** Let whatever the page does next come about: what it asked of the shell, and what it read. */
const settle = () => act(() => new Promise<void>(resolve => { setTimeout(resolve, 0); }));
/** The colours that are written on the root of the page, by their names. */
const written = () => Object.fromEntries(themeTokens.map(token => [token, root().style.getPropertyValue(`--${token}`)]).filter(([, value]) => value));

beforeEach(() => {
  likeABrowser();
  held.workspace = workspaceWith();
  held.github = gitHubWith();
  localStorage.clear();
  localStorage.setItem(openingStorageKey, 'seen');
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  localStorage.clear();
  delete root().dataset.theme;
  root().removeAttribute('style');
});

const sakura: Extract<ThemeEntry, { usable: true }> = { id: 'sakura', usable: true, name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f', 'ink-0': '#fbf5f6' }, problems: [] };

/** A shell that keeps these themes of the user's own, and can be told that their folder changed. */
function shellWith(themes: ThemeEntry[]) {
  let listed = themes;
  const heard = new Set<() => void>();
  const shelf = {
    list: vi.fn(async () => ({ folder: 'C:\\Users\\me\\AppData\\Roaming\\Columbina\\themes', themes: listed })),
    save: vi.fn(), remove: vi.fn(), importFile: vi.fn(), exportFile: vi.fn(), openFolder: vi.fn(),
    previewBar: vi.fn(async () => {}),
    onChanged: vi.fn((listener: () => void) => { heard.add(listener); return () => { heard.delete(listener); }; }),
  };
  const setTheme = vi.fn(async (_theme: string) => {});
  vi.stubGlobal('columbina', { setTheme, themes: shelf });
  return {
    shelf, setTheme,
    change: async (next: ThemeEntry[]) => {
      listed = next;
      await act(async () => { for (const listener of heard) listener(); });
      await settle();
    },
  };
}
const drawn = async () => {
  const page = render(<App />);
  await settle();
  return page;
};

describe('the theme of the window', () => {
  it('is one of the two as the stylesheet has it, with nothing written on the page', async () => {
    const { setTheme } = shellWith([sakura]);
    localStorage.setItem(themeStorageKey, 'moonwhite');
    await drawn();
    expect(root().dataset.theme).toBe('moonwhite');
    expect(root().getAttribute('style')).toBeNull();
    expect(written()).toEqual({});
    expect(setTheme.mock.calls).toEqual([['moonwhite']]);
    expect(localStorage.getItem(themeLookStorageKey)).toBeNull();
  });

  it('is a theme of the user\'s own as its file says, over its base, and the shell is told of it', async () => {
    const { setTheme } = shellWith([sakura]);
    localStorage.setItem(themeStorageKey, 'custom:sakura');
    await drawn();
    expect(root().dataset.theme).toBe('moonwhite');
    expect(Object.keys(written())).toHaveLength(themeTokens.length);
    expect(written()).toMatchObject({ accent: '#d0567f', 'ink-0': '#fbf5f6', 'accent-wash': '#d0567f14', 'moon-0': '#1b1c24' });
    expect(setTheme).toHaveBeenLastCalledWith('custom:sakura');
    // What it looks like is kept, for the first frame of the next start.
    expect(JSON.parse(localStorage.getItem(themeLookStorageKey)!)).toEqual({ choice: 'custom:sakura', base: 'moonwhite', colors: sakura.colors });
    expect(initialLook()).toEqual({ base: 'moonwhite', colors: sakura.colors });
  });

  it('follows its file as it changes, and gives way to its base once the file is gone', async () => {
    const { setTheme, change } = shellWith([sakura]);
    localStorage.setItem(themeStorageKey, 'custom:sakura');
    await drawn();
    await change([{ ...sakura, colors: { accent: '#2266aa' } }]);
    expect(written().accent).toBe('#2266aa');
    expect(written()['ink-0']).toBe('#f5f4f0');
    expect(setTheme).toHaveBeenLastCalledWith('custom:sakura');
    // A file that cannot be used any more is as one that is gone.
    await change([{ id: 'sakura', usable: false, why: 'json' }]);
    expect(root().dataset.theme).toBe('moonwhite');
    expect(root().getAttribute('style')).toBe('');
    expect(setTheme).toHaveBeenLastCalledWith('moonwhite');
    expect(localStorage.getItem(themeStorageKey)).toBe('moonwhite');
    expect(localStorage.getItem(themeLookStorageKey)).toBeNull();
  });

  it('is what was kept of a theme of the user\'s own until the shell has listed the themes', async () => {
    const { shelf, setTheme } = shellWith([sakura]);
    let release: (listed: { folder: string; themes: ThemeEntry[] }) => void = () => {};
    shelf.list.mockImplementationOnce(() => new Promise(resolve => { release = resolve; }));
    localStorage.setItem(themeStorageKey, 'custom:sakura');
    localStorage.setItem(themeLookStorageKey, JSON.stringify({ choice: 'custom:sakura', base: 'moonwhite', colors: { accent: '#123456' } }));
    // The first frame, as the entry of the page draws it before anything else.
    applyTheme(initialLook());
    expect([root().dataset.theme, written().accent]).toEqual(['moonwhite', '#123456']);
    await drawn();
    expect(written().accent).toBe('#123456');
    // Told to the shell once it has listed the theme.
    expect(setTheme).not.toHaveBeenCalled();
    await act(async () => release({ folder: '', themes: [sakura] }));
    await settle();
    expect(written().accent).toBe('#d0567f');
    expect(setTheme.mock.calls).toEqual([['custom:sakura']]);
  });

  it('is the base of a theme of the user\'s own that the shell does not list', async () => {
    const { setTheme } = shellWith([]);
    localStorage.setItem(themeStorageKey, 'custom:gone');
    localStorage.setItem(themeLookStorageKey, JSON.stringify({ choice: 'custom:gone', base: 'moonwhite', colors: { accent: '#123456' } }));
    await drawn();
    expect(root().dataset.theme).toBe('moonwhite');
    expect(written()).toEqual({});
    // The shell, which opened in its base already, is told of no theme that it cannot read.
    expect(setTheme.mock.calls).toEqual([['moonwhite']]);
    expect(localStorage.getItem(themeStorageKey)).toBe('moonwhite');
  });
});

describe('the themes of the user\'s own in a browser, without the shell', () => {
  it('are kept in memory while the page lives, and checked as the shell checks them', async () => {
    const shelf = createMockThemes();
    const heard = vi.fn();
    const stop = shelf.onChanged(heard);
    expect(await shelf.list()).toEqual({ folder: '', themes: [] });
    const kept = await shelf.save({ id: null, name: ' Sakura ', base: 'moonwhite', colors: { accent: '#D0567F', glow: '#fff' } as never });
    expect(kept).toEqual({ id: 'sakura', usable: true, name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f' }, problems: [] });
    expect((await shelf.save({ id: null, name: 'Sakura', base: 'moonveil', colors: {} })).id).toBe('sakura-2');
    expect((await shelf.save({ id: null, name: '樱花', base: 'moonveil', colors: {} })).id).toBe('theme');
    expect((await shelf.list()).themes.map(entry => entry.id)).toEqual(['sakura', 'sakura-2', 'theme']);
    await expect(shelf.save({ id: null, name: '', base: 'moonveil', colors: {} })).rejects.toThrow();
    await expect(shelf.save({ id: '../x', name: 'x', base: 'moonveil', colors: {} })).rejects.toThrow();
    await shelf.remove('sakura-2');
    expect((await shelf.list()).themes.map(entry => entry.id)).toEqual(['sakura', 'theme']);
    await act(async () => {});
    expect(heard).toHaveBeenCalled();
    stop();
    // Nothing of a file: none can be imported or exported in a browser.
    expect(await shelf.importFile({ language: 'en' })).toBeNull();
    expect(await shelf.exportFile({ id: 'sakura', language: 'en' })).toBe(false);
  });
});

// @vitest-environment jsdom
/** The themes in the settings, and the editor in which a theme of the user's own is made. */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { useCallback, useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/app/App';
import { Words } from '../src/app/locale';
import { openingStorageKey } from '../src/app/opening';
import { ThemeSettings } from '../src/app/ThemeEditor';
import { useThemeLibrary } from '../src/app/themeLibrary';
import type { ThemeEntry, ThemesBridge } from '../src/bridge';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import { baseColors, themeStorageKey, themeTokens, type ThemeChoice, type ThemeLook } from '../src/themes';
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

const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => {
  const [found, ...more] = marked(name);
  if (!found || more.length > 0) throw new Error(`There is not exactly one "${name}" on the page.`);
  return found;
};
const field = (name: string) => one(name) as HTMLInputElement;
const type = (name: string, value: string) => fireEvent.change(field(name), { target: { value } });
/** Let whatever the page does next come about: what it asked of the shell, and what it read again. */
const settle = () => act(() => new Promise<void>(resolve => { setTimeout(resolve, 0); }));
const press = async (name: string) => {
  await act(async () => { fireEvent.click(one(name)); });
  await settle();
};

const sakura: Extract<ThemeEntry, { usable: true }> = {
  id: 'sakura', usable: true, name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f', 'ink-0': '#fbf5f6' }, problems: [],
};
// Grey text on grey: it stands out too little.
const dim: Extract<ThemeEntry, { usable: true }> = {
  id: 'dim', usable: true, name: 'Dim', base: 'moonveil', colors: { 'moon-0': '#555555' },
  problems: [{ key: 'glow', why: 'unknown' }, { key: 'warn', why: 'value' }],
};
const broken: ThemeEntry = { id: 'broken', usable: false, why: 'version' };
// A dark accent on paper: every text stands out enough.
const calm: Extract<ThemeEntry, { usable: true }> = {
  id: 'calm', usable: true, name: 'Calm', base: 'moonwhite', colors: { accent: '#2a3594' }, problems: [],
};

/** A shell that keeps themes of the user's own as the test says, and keeps what it is given. */
function shelfWith(first: ThemeEntry[]) {
  let listed = [...first];
  const heard = new Set<() => void>();
  const shelf = {
    list: vi.fn(async () => ({ folder: 'C:\\themes', themes: listed })),
    save: vi.fn(async (theme: Parameters<ThemesBridge['save']>[0]) => {
      const entry = { id: theme.id ?? `${theme.name.toLowerCase().replace(/[^a-z0-9]+/g, '-')}`, usable: true as const, name: theme.name, base: theme.base, colors: theme.colors, problems: [] };
      listed = [...listed.filter(each => each.id !== entry.id), entry];
      return entry;
    }),
    remove: vi.fn(async (id: string) => { listed = listed.filter(each => each.id !== id); }),
    importFile: vi.fn(async (_asked: { language: string }): Promise<Awaited<ReturnType<ThemesBridge['importFile']>>> => null),
    exportFile: vi.fn(async (_asked: { id: string; language: string }) => true),
    openFolder: vi.fn(async () => {}),
    previewBar: vi.fn(async (_bar: { color: string; symbolColor: string }) => {}),
    onChanged: vi.fn((listener: () => void) => { heard.add(listener); return () => { heard.delete(listener); }; }),
  };
  return { shelf, now: () => listed };
}

/** The settings of the theme, as the settings hold them, with what they show on the window written down. */
function Themes({ previews, first = 'moonveil' }: { previews: (ThemeLook | null)[]; first?: ThemeChoice }) {
  const library = useThemeLibrary();
  const [theme, setTheme] = useState<ThemeChoice>(first);
  const preview = useCallback((look: ThemeLook | null) => { previews.push(look); }, [previews]);
  return <>
    <output data-test="chosen">{theme}</output>
    <ThemeSettings theme={theme} onTheme={setTheme} library={library} onPreview={preview} language="ja" />
  </>;
}
const drawn = async (shelf: unknown, first?: ThemeChoice, words = en) => {
  vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), themes: shelf });
  const previews: (ThemeLook | null)[] = [];
  const page = render(<Words.Provider value={words}><Themes previews={previews} first={first} /></Words.Provider>);
  await settle();
  return { previews, page };
};

describe('the themes in the settings', () => {
  it('are the two of the application and those of the user\'s own, each with a swatch of its own', async () => {
    const { shelf } = shelfWith([sakura, dim, broken, calm]);
    await drawn(shelf);
    const buttons = [...one('theme-moonveil').parentElement!.querySelectorAll('button')];
    expect(buttons.map(button => button.textContent)).toEqual(['Moonveil', 'Moonwhite', 'broken', 'Calm', 'Dim', 'Sakura']);
    expect(buttons.map(button => button.getAttribute('aria-pressed'))).toEqual(['true', 'false', null, 'false', 'false', 'false']);
    // The swatch of a theme of the user's own is its side panel and its accent, in hex.
    const swatch = one('theme-custom-calm').querySelector<HTMLElement>('.swatch')!;
    expect(swatch.style.background).toContain('linear-gradient(135deg');
    expect(swatch.getAttribute('aria-hidden')).toBe('true');
    // One that cannot be used cannot be chosen, and says why.
    const unusable = one('theme-custom-broken') as HTMLButtonElement;
    expect(unusable.disabled).toBe(true);
    expect(unusable.title).toBe(en.hint.themeEditor.faults.version);
    expect(document.getElementById(unusable.getAttribute('aria-describedby')!)?.textContent).toBe(en.hint.themeEditor.faults.version);
    // One whose text stands out too little is marked, and is used all the same.
    expect(one('theme-custom-dim').querySelector('[role="img"]')?.getAttribute('aria-label')).toBe(en.label.themeEditor.contrastMark);
    expect(one('theme-custom-calm').querySelector('[role="img"]')).toBeNull();
    // The pink accent on paper of the example theme is too pale for the words written on it, or in it.
    expect(one('theme-custom-sakura').querySelector('[role="img"]')).not.toBeNull();
    // What was left out of a file is said beneath it.
    expect(one('theme-row-dim').textContent).toContain(en.hint.themeEditor.unknownKeys('glow'));
    expect(one('theme-row-dim').textContent).toContain(en.hint.themeEditor.badValues('warn'));
    await press('theme-custom-dim');
    expect(one('chosen').textContent).toBe('custom:dim');
    expect(one('theme-custom-dim').getAttribute('aria-pressed')).toBe('true');
  });

  it('make a new theme from the one in use, shown on the whole window as it is made, and keep and choose it', async () => {
    const { shelf } = shelfWith([sakura]);
    const { previews } = await drawn(shelf, 'custom:sakura');
    await press('theme-new');
    expect(marked('theme-list')).toEqual([]);
    expect(field('theme-name').value).toBe('Sakura copy');
    expect(previews.at(-1)).toEqual({ base: 'moonwhite', colors: sakura.colors });
    // A colour that goes with another is worked out until it is named.
    expect(one('theme-auto-accent-wash').textContent).toBe('Auto');
    expect(field('theme-hex-accent-wash').value).toBe('#d0567f14');
    expect(one('theme-reset-accent').textContent).toBe('Back to the base');
    act(() => { type('theme-hex-accent', '#2266AA'); });
    expect(previews.at(-1)).toEqual({ base: 'moonwhite', colors: { ...sakura.colors, accent: '#2266aa' } });
    expect(field('theme-hex-accent-wash').value).toBe('#2266aa14');
    // Named, it is what is named, until it is worked out again.
    act(() => { type('theme-hex-accent-wash', '#ff000033'); });
    expect(one('theme-reset-accent-wash').textContent).toBe('Back to auto');
    await press('theme-reset-accent-wash');
    expect(field('theme-hex-accent-wash').value).toBe('#2266aa14');
    // The picker keeps how much a colour lets through.
    act(() => { fireEvent.change(field('theme-pick-focus'), { target: { value: '#00ff00' } }); });
    expect(previews.at(-1)?.colors.focus).toBe('#00ff008c');
    await press('theme-base-moonveil');
    expect(previews.at(-1)?.base).toBe('moonveil');
    await press('theme-save');
    expect(shelf.save).toHaveBeenCalledExactlyOnceWith({
      id: null, name: 'Sakura copy', base: 'moonveil', colors: { ...sakura.colors, accent: '#2266aa', focus: '#00ff008c' },
    });
    // Kept, it is chosen, and the window wears it as it is chosen.
    expect(one('chosen').textContent).toBe('custom:sakura-copy');
    expect(previews.at(-1)).toBeNull();
    expect(marked('theme-editor')).toEqual([]);
    expect(one('theme-custom-sakura-copy').getAttribute('aria-pressed')).toBe('true');
  });

  it('take a colour in hex alone, and say how a colour is written', async () => {
    const { shelf } = shelfWith([]);
    const { previews } = await drawn(shelf);
    await press('theme-new');
    const before = previews.length;
    for (const value of ['red', 'rgb(1 2 3)', '#12', 'url(x)', '#fff;}']) {
      act(() => { type('theme-hex-ok', value); });
      expect(field('theme-hex-ok').getAttribute('aria-invalid')).toBe('true');
      expect(document.getElementById(field('theme-hex-ok').getAttribute('aria-describedby')!)?.textContent).toBe(en.hint.themeEditor.hexOnly);
    }
    expect(previews.length).toBe(before);
    // Left, the field shows the colour again.
    act(() => { fireEvent.blur(field('theme-hex-ok')); });
    expect(field('theme-hex-ok').value).toBe(baseColors.moonveil.ok);
    expect(field('theme-hex-ok').getAttribute('aria-invalid')).toBe('false');
    act(() => { type('theme-hex-ok', '#0a0'); });
    expect(previews.at(-1)?.colors.ok).toBe('#00aa00');
  });

  it('say what text stands out too little, and keep the theme all the same', async () => {
    const { shelf } = shelfWith([]);
    await drawn(shelf);
    await press('theme-new');
    expect(one('theme-contrast').textContent).toContain(en.hint.themeEditor.contrastFine);
    act(() => { type('theme-hex-moon-1', '#3a3a3a'); });
    const said = [...one('theme-contrast').querySelectorAll('li')].map(item => item.textContent);
    expect(said).toHaveLength(5);
    expect(said[0]).toMatch(/^Secondary text on Window: 1\.\d to 1, where 4\.5 to 1 is needed\.$/);
    expect(one('theme-contrast').textContent).toContain(en.hint.themeEditor.contrastNote);
    expect((one('theme-save') as HTMLButtonElement).disabled).toBe(false);
  });

  it('keep no theme without a name of 1 to 60 characters', async () => {
    const { shelf } = shelfWith([]);
    await drawn(shelf);
    await press('theme-new');
    expect(field('theme-name').value).toBe('Moonveil copy');
    for (const name of ['', '   ', 'n'.repeat(61)]) {
      act(() => { type('theme-name', name); });
      expect((one('theme-save') as HTMLButtonElement).disabled).toBe(true);
      expect(field('theme-name').getAttribute('aria-invalid')).toBe('true');
    }
    act(() => { type('theme-name', '  Night  '); });
    await press('theme-save');
    expect(shelf.save.mock.calls[0][0].name).toBe('Night');
  });

  it('give up a theme that is being made, and show the window as it was', async () => {
    const { shelf } = shelfWith([sakura]);
    const { previews, page } = await drawn(shelf);
    await press('theme-edit-sakura');
    expect(field('theme-name').value).toBe('Sakura');
    act(() => { type('theme-hex-accent', '#123456'); });
    await press('theme-cancel');
    expect(previews.at(-1)).toBeNull();
    expect(shelf.save).not.toHaveBeenCalled();
    expect(one('chosen').textContent).toBe('moonveil');
    // And with the settings, while one is being made.
    await press('theme-duplicate-sakura');
    expect(field('theme-name').value).toBe('Sakura copy');
    page.unmount();
    expect(previews.at(-1)).toBeNull();
  });

  it('keep an edited theme in its own file, and a duplicate in a new one', async () => {
    const { shelf } = shelfWith([sakura]);
    await drawn(shelf);
    await press('theme-edit-sakura');
    act(() => { type('theme-name', 'Sakura night'); });
    await press('theme-save');
    expect(shelf.save).toHaveBeenLastCalledWith({ id: 'sakura', name: 'Sakura night', base: 'moonwhite', colors: sakura.colors });
    expect(one('chosen').textContent).toBe('custom:sakura');
    await press('theme-duplicate-sakura');
    await press('theme-save');
    expect(shelf.save).toHaveBeenLastCalledWith({ id: null, name: 'Sakura night copy', base: 'moonwhite', colors: sakura.colors });
  });

  it('move a theme to the trash once that is confirmed, and not before', async () => {
    const { shelf } = shelfWith([sakura, broken]);
    await drawn(shelf);
    await press('theme-delete-sakura');
    expect(one('theme-delete-sakura').getAttribute('aria-expanded')).toBe('true');
    expect(one('theme-delete-ask').textContent).toContain(en.hint.themeEditor.removeAsk('Sakura'));
    await press('theme-delete-no');
    expect(marked('theme-delete-ask')).toEqual([]);
    expect(shelf.remove).not.toHaveBeenCalled();
    // One that cannot be used can be deleted too.
    await press('theme-delete-broken');
    expect(one('theme-delete-ask').textContent).toContain(en.hint.themeEditor.removeAsk('broken'));
    await press('theme-delete-yes');
    expect(shelf.remove).toHaveBeenCalledExactlyOnceWith('broken');
    expect(marked('theme-row-broken')).toEqual([]);
    expect(marked('theme-row-sakura')).toHaveLength(1);
  });

  it('name the trash as the system does: the 废纸篓 of a Mac and the 回收站 of Windows in Chinese, the ゴミ箱 and the ごみ箱 in Japanese, and as Windows does on Linux', async () => {
    for (const [words, platform, ask, yes] of [
      [zhCN, 'darwin', zhCN.hint.themeEditor.removeAskMac('Sakura'), '移到废纸篓'],
      [zhCN, 'win32', zhCN.hint.themeEditor.removeAsk('Sakura'), '移到回收站'],
      [ja, 'darwin', '「Sakura」をゴミ箱に移動します。あとでゴミ箱から元に戻せます。', 'ゴミ箱に移動'],
      [ja, 'win32', '「Sakura」をごみ箱に移動します。あとでごみ箱から元に戻せます。', 'ごみ箱に移動'],
      // Linux, for which no package is made, says it as Windows does.
      [ja, 'linux', '「Sakura」をごみ箱に移動します。あとでごみ箱から元に戻せます。', 'ごみ箱に移動'],
    ] as const) {
      const { shelf } = shelfWith([sakura]);
      vi.stubGlobal('clavilux', { platform, setTheme: vi.fn(async () => {}), themes: shelf });
      render(<Words.Provider value={words}><Themes previews={[]} /></Words.Provider>);
      await settle();
      await press('theme-delete-sakura');
      expect(one('theme-delete-ask').textContent, platform).toContain(ask);
      expect(one('theme-delete-yes').textContent, platform).toBe(yes);
      cleanup();
    }
    expect(zhCN.hint.themeEditor.removeAskMac('Sakura')).toBe('“Sakura”会被移到废纸篓，之后可以从那里恢复。');
    expect(en.label.themeEditor.moveToTrashMac).toBe('Move to Trash');
    expect(en.label.themeEditor.moveToTrash).toBe('Move to Recycle Bin');
  });

  it('import a file that the user chooses, and say what came of it', async () => {
    const { shelf } = shelfWith([]);
    await drawn(shelf);
    await press('theme-import');
    expect(shelf.importFile).toHaveBeenLastCalledWith({ language: 'ja' });
    expect(marked('theme-told')).toEqual([]);
    shelf.importFile.mockResolvedValueOnce({ imported: false, why: 'base' });
    await press('theme-import');
    expect(one('theme-told').textContent).toBe(en.hint.themeEditor.notATheme + en.hint.themeEditor.faults.base);
    shelf.importFile.mockResolvedValueOnce({ imported: true, id: 'sakura', name: 'Sakura', problems: [{ key: 'glow', why: 'unknown' }] });
    await press('theme-import');
    expect(one('theme-told').textContent).toBe(en.hint.themeEditor.imported('Sakura') + en.hint.themeEditor.unknownKeys('glow'));
    expect(shelf.list).toHaveBeenCalledTimes(2);
    shelf.importFile.mockRejectedValueOnce(new Error('The dialog could not be opened.'));
    await press('theme-import');
    expect(one('theme-failed').textContent).toBe('That did not go through. The dialog could not be opened.');
  });

  it('export a theme and open the folder of the themes through the shell', async () => {
    const { shelf } = shelfWith([sakura]);
    await drawn(shelf);
    await press('theme-export-sakura');
    expect(shelf.exportFile).toHaveBeenCalledExactlyOnceWith({ id: 'sakura', language: 'ja' });
    await press('theme-folder');
    expect(shelf.openFolder).toHaveBeenCalledOnce();
  });

  it('offer no file to import or export, and no folder, without the shell', async () => {
    const page = render(<Themes previews={[]} />);
    await settle();
    expect(marked('theme-new')).toHaveLength(1);
    expect(marked('theme-import')).toEqual([]);
    expect(marked('theme-folder')).toEqual([]);
    page.unmount();
  });

  it('can be used with the keyboard alone, and every control is named', async () => {
    const { shelf } = shelfWith([sakura]);
    await drawn(shelf, 'moonveil', zhCN);
    await press('theme-new');
    const editor = one('theme-editor');
    expect(editor.getAttribute('role')).toBe('group');
    expect(document.getElementById(editor.getAttribute('aria-labelledby')!)?.textContent).toBe(zhCN.label.themeEditor.title);
    // Every field and picker has a name of its own, in the language of the page.
    const controls = [...editor.querySelectorAll('input')];
    expect(controls).toHaveLength(1 + 2 * themeTokens.length);
    const names = controls.map(control => control.getAttribute('aria-label') ?? document.querySelector(`label[for="${control.id}"]`)?.textContent);
    expect(names.every(name => typeof name === 'string' && name.length > 0)).toBe(true);
    expect(new Set(names).size).toBe(names.length);
    expect(names).toContain(`${zhCN.label.themeEditor.tokens.accent} · ${zhCN.label.themeEditor.hex}`);
    // Everything that can be done is a button or a field, reached with Tab.
    expect([...editor.querySelectorAll('button')].every(button => button.getAttribute('type') === 'button')).toBe(true);
    expect([...editor.querySelectorAll('[tabindex="-1"]')]).toEqual([]);
  });
});

describe('the words of the themes', () => {
  it('are there in every language for every colour of a theme', () => {
    for (const words of [en, zhCN, ja]) {
      expect(Object.keys(words.label.themeEditor.tokens).sort()).toEqual([...themeTokens].sort());
      expect(new Set(Object.values(words.label.themeEditor.tokens)).size).toBe(themeTokens.length);
      expect(Object.keys(words.hint.themeEditor.faults).sort()).toEqual(['base', 'colors', 'filename', 'json', 'name', 'size', 'unreadable', 'version']);
    }
  });
});

describe('a theme that is being made, on the whole window', () => {
  it('is shown on the window and its bar, and the window is as it was when it is given up', async () => {
    const { shelf } = shelfWith([]);
    const setTheme = vi.fn(async (_theme: string) => {});
    vi.stubGlobal('clavilux', { setTheme, themes: shelf });
    render(<App />);
    await settle();
    expect(setTheme.mock.calls).toEqual([['moonveil']]);
    // The settings, at their part for how the window looks.
    await act(async () => { fireEvent.keyDown(document.body, { key: ',', ctrlKey: true }); });
    await settle();
    await press('theme-new');
    act(() => { type('theme-hex-ink-0', '#101820'); });
    expect(root().dataset.theme).toBe('moonveil');
    expect(written()['ink-0']).toBe('#101820');
    await settle();
    expect(shelf.previewBar).toHaveBeenLastCalledWith({ color: '#101820', symbolColor: baseColors.moonveil['moon-0'] });
    // Nothing of it is kept while it is made.
    expect(localStorage.getItem(themeStorageKey)).toBe('moonveil');
    expect(setTheme.mock.calls).toEqual([['moonveil']]);
    await press('theme-cancel');
    expect(written()).toEqual({});
    expect(setTheme.mock.calls).toEqual([['moonveil'], ['moonveil']]);
  });

  it('is chosen once it is kept, and the shell is told of it', async () => {
    const { shelf } = shelfWith([]);
    const setTheme = vi.fn(async (_theme: string) => {});
    vi.stubGlobal('clavilux', { setTheme, themes: shelf });
    render(<App />);
    await settle();
    await act(async () => { fireEvent.keyDown(document.body, { key: ',', ctrlKey: true }); });
    await settle();
    await press('theme-new');
    act(() => { type('theme-name', 'Night sea'); });
    act(() => { type('theme-hex-accent', '#3399cc'); });
    await press('theme-save');
    expect(setTheme).toHaveBeenLastCalledWith('custom:night-sea');
    expect(localStorage.getItem(themeStorageKey)).toBe('custom:night-sea');
    expect(written().accent).toBe('#3399cc');
    expect(one('theme-custom-night-sea').getAttribute('aria-pressed')).toBe('true');
  });
});

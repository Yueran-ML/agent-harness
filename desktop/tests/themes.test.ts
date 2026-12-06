import { readFileSync } from 'node:fs';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { languages, localeOf, shownLanguage, storedLanguage, storeLanguage, wordsFor } from '../src/app/locale';
import { languageFor } from '../src/i18n';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import { initialSize, sizes, sizeStorageKey, storeSize } from '../src/size';
import {
  applyTheme, baseColors, colorsOf, contrastIn, contrastProblems, contrastRules, customOf, derivedTokens, initialLook, initialTheme,
  isThemeChoice, lookOf, normalHex, resolveTheme, sayContrast, storeTheme, themeLookStorageKey, themes, themeStorageKey, themeTokens,
  type ContrastRule, type Palette, type ThemeToken,
} from '../src/themes';
import { blockOf, colourOf, contrast, over, rgbOf, selectorOf, themeColour, tokens, washOf } from './stylesheet';

const read = (file: string) => readFileSync(new URL(`../${file}`, import.meta.url), 'utf8');

/** A place to keep things, as a window has one. */
function storage(kept: Record<string, string> = {}) {
  return {
    getItem: (key: string) => (Object.hasOwn(kept, key) ? kept[key] : null),
    setItem: (key: string, value: string) => { kept[key] = value; },
    removeItem: (key: string) => { delete kept[key]; },
    kept,
  };
}
const broken = {
  getItem: () => { throw new Error('no storage'); },
  setItem: () => { throw new Error('no storage'); },
  removeItem: () => { throw new Error('no storage'); },
};

afterEach(() => vi.unstubAllGlobals());

describe('the themes', () => {
  it('have their colours in the stylesheet, each under its own name', () => {
    for (const theme of themes) {
      const block = blockOf(tokens, selectorOf(theme));
      // Every theme says for itself what its surfaces and its text look like.
      for (const name of ['ink-0', 'ink-1', 'ink-2', 'ink-3', 'ink-4', 'moon-0', 'moon-1', 'moon-2', 'moon-3', 'accent']) {
        expect(colourOf(block, name)).toMatch(/^#[0-9a-f]{6}$/);
      }
    }
    // No theme in the stylesheet that cannot be chosen.
    const named = [...tokens.matchAll(/data-theme='([a-z]+)'/g)].map(found => found[1]);
    expect([...new Set(named)].sort()).toEqual(themes.slice(1).sort());
  });

  it('have a name in every language', () => {
    for (const words of [en, zhCN, ja]) {
      expect(Object.keys(words.label.themeNames).sort()).toEqual([...themes].sort());
    }
  });

  it('begin with the dark one, which is what the page is drawn in before anything is read', () => {
    vi.stubGlobal('localStorage', storage());
    expect(initialTheme()).toBe('moonveil');
    expect(themes[0]).toBe('moonveil');
    const page = read('index.html');
    expect(page).toContain('data-theme="moonveil"');
    expect(page).toContain(`<meta name="theme-color" content="${themeColour('moonveil', 'ink-0')}" />`);
  });

  it('are the one that was chosen last', () => {
    const kept = storage();
    vi.stubGlobal('localStorage', kept);
    storeTheme('moonwhite');
    expect(kept.kept).toEqual({ [themeStorageKey]: 'moonwhite' });
    expect(initialTheme()).toBe('moonwhite');
    storeTheme('moonveil');
    expect(initialTheme()).toBe('moonveil');
  });

  it('are the dark one where what was kept names no theme of today', () => {
    for (const kept of ['frostlight', 'silvermoon', '', 'MOONWHITE', 'constructor']) {
      vi.stubGlobal('localStorage', storage({ [themeStorageKey]: kept }));
      expect(initialTheme()).toBe('moonveil');
    }
  });

  it('do without a place to keep the choice', () => {
    vi.stubGlobal('localStorage', broken);
    expect(initialTheme()).toBe('moonveil');
    expect(() => storeTheme('moonwhite')).not.toThrow();
  });
});

/** A colour of a theme as the stylesheet writes it, in hex or as red, green and blue with how much of it there is. */
function sheetColour(theme: string, name: ThemeToken): { rgb: [number, number, number]; alpha: number } {
  const block = blockOf(tokens, selectorOf(theme));
  const hex = new RegExp(`^\\s*--${name}:\\s*(#[0-9a-f]{6});`, 'm').exec(block);
  return hex ? { rgb: rgbOf(hex[1]), alpha: 1 } : washOf(theme, name);
}

/** How well the text of a rule stands out in a theme, measured on the stylesheet itself. */
function measured(theme: string, rule: ContrastRule): number {
  const page = sheetColour(theme, 'ink-0').rgb;
  const under = rule.over ? over(sheetColour(theme, rule.over), page) : page;
  const surface = over(sheetColour(theme, rule.on), under);
  return contrast(over(sheetColour(theme, rule.text), surface), surface);
}

describe('the colours of a theme', () => {
  it('are those that both themes of the stylesheet give, beside the shadow and the light from above', () => {
    // The block of the light theme names only what differs between the two.
    const named = [...blockOf(tokens, selectorOf('moonwhite')).matchAll(/^\s*--([a-z0-9-]+):/gm)].map(found => found[1]);
    expect(named.filter(name => name !== 'shadow' && name !== 'glow').sort()).toEqual([...themeTokens].sort());
    const root = blockOf(tokens, ':root');
    for (const token of themeTokens) expect(root, token).toMatch(new RegExp(`^\\s*--${token}:`, 'm'));
  });

  it.each(themes)('are kept by the page as the stylesheet has them in the theme %s', (theme) => {
    for (const token of themeTokens) {
      const sheet = sheetColour(theme, token);
      const kept = baseColors[theme][token];
      expect(kept, token).toMatch(sheet.alpha === 1 ? /^#[0-9a-f]{6}$/ : /^#[0-9a-f]{8}$/);
      expect(rgbOf(kept), token).toEqual(sheet.rgb);
      // Eight digits say how much there is in steps of 1/255.
      const alpha = kept.length === 9 ? Number.parseInt(kept.slice(7), 16) / 255 : 1;
      expect(Math.abs(alpha - sheet.alpha), token).toBeLessThanOrEqual(0.5 / 255);
    }
  });

  it('are taken in hex alone, and written in six or eight small digits', () => {
    expect(normalHex('#ABC')).toBe('#aabbcc');
    expect(normalHex('#D0567F')).toBe('#d0567f');
    expect(normalHex('#d0567f80')).toBe('#d0567f80');
    for (const value of ['red', 'rgb(1 2 3)', '#12', '#1234', '#1234567', 'url(x)', '#fff;}', ' #ffffff', '#ffffff ', '#gggggg', 12, null, undefined, {}, ['#fff']]) {
      expect(normalHex(value), String(value)).toBeNull();
    }
    // Under the names of a theme only, and nothing that every object has.
    const given = JSON.parse('{"accent": "#ABC", "glow": "#ffffff", "ink-0": "red", "__proto__": "#000000", "constructor": "#000000", "ok": "#1d7a57"}');
    expect(colorsOf(given)).toEqual({ accent: '#aabbcc', ok: '#1d7a57' });
    expect(colorsOf(null)).toEqual({});
    expect(colorsOf(['#ffffff'])).toEqual({});
  });
});

describe('a theme of the user\'s own', () => {
  const same = (palette: Palette, base: 'moonveil' | 'moonwhite', but: ThemeToken[]) =>
    themeTokens.filter(token => !but.includes(token) && palette[token] !== baseColors[base][token]);

  it.each(themes)('is its base to the digit where it changes nothing, on %s', (base) => {
    expect(resolveTheme(base, {})).toEqual(baseColors[base]);
    // A colour written as the base has it changes nothing either, not even what goes with it.
    expect(resolveTheme(base, { accent: baseColors[base].accent, 'moon-0': baseColors[base]['moon-0'].toUpperCase() })).toEqual(baseColors[base]);
  });

  it('takes the colours that it names, and keeps the base\'s for the rest that go with nothing it changed', () => {
    const palette = resolveTheme('moonwhite', { 'ink-2': '#FAFAFA', 'moon-3': '#999', warn: '#7a4f00cc' });
    expect([palette['ink-2'], palette['moon-3'], palette.warn]).toEqual(['#fafafa', '#999999', '#7a4f00cc']);
    // The wash of a warning goes with the warning. The button goes with neither surface nor text changed here.
    expect(palette['warn-wash']).toBe('#7a4f0017');
    expect(same(palette, 'moonwhite', ['ink-2', 'moon-3', 'warn', 'warn-wash'])).toEqual([]);
  });

  it('works out the colours that go with the accent', () => {
    const dark = resolveTheme('moonveil', { accent: '#d0567f' });
    // As much of it as the base lets through of its own.
    expect(dark['accent-wash']).toBe('#d0567f1f');
    expect(dark.focus).toBe('#d0567f99');
    // A third of the way to the text, and a little more.
    expect(dark['accent-strong']).toBe('#da8aa2');
    expect(same(dark, 'moonveil', ['accent', 'accent-wash', 'focus', 'accent-strong', 'accent-ink'])).toEqual([]);
    const light = resolveTheme('moonwhite', { accent: '#d0567f' });
    expect([light['accent-wash'], light.focus]).toEqual(['#d0567f14', '#d0567f8c']);
  });

  it('writes on the accent in whichever of the page and its text stands out more there', () => {
    // A light accent on the night takes the dark of the page, a dark one the paper of the text.
    expect(resolveTheme('moonveil', { accent: '#ffe08a' })['accent-ink']).toBe(baseColors.moonveil['ink-0']);
    expect(resolveTheme('moonveil', { accent: '#2b1a6e' })['accent-ink']).toBe(baseColors.moonveil['moon-0']);
    expect(resolveTheme('moonwhite', { accent: '#1a3d8f' })['accent-ink']).toBe(baseColors.moonwhite['ink-0']);
    expect(resolveTheme('moonwhite', { accent: '#c8e6ff' })['accent-ink']).toBe(baseColors.moonwhite['moon-0']);
    // What lets something through is written on as if it did not.
    expect(resolveTheme('moonveil', { accent: '#ffe08a', 'ink-0': '#10101080' })['accent-ink']).toBe('#101010');
    // Where it is named, it is what is named.
    expect(resolveTheme('moonveil', { accent: '#ffe08a', 'accent-ink': '#123456' })['accent-ink']).toBe('#123456');
  });

  it('works out the washes of how something went from their colours', () => {
    const dark = resolveTheme('moonveil', { ok: '#00ff00', warn: '#ffff00', bad: '#ff0000' });
    expect([dark['ok-wash'], dark['warn-wash'], dark['bad-wash']]).toEqual(['#00ff001a', '#ffff001a', '#ff00001a']);
    const light = resolveTheme('moonwhite', { ok: '#00ff00', warn: '#ffff00', bad: '#ff0000' });
    expect([light['ok-wash'], light['warn-wash'], light['bad-wash']]).toEqual(['#00ff0017', '#ffff0017', '#ff000014']);
  });

  it('works out the lines, the main button and the scrim from the text and the page', () => {
    const dark = resolveTheme('moonveil', { 'moon-0': '#f0e8d0' });
    expect([dark.line, dark['line-strong']]).toEqual(['#f0e8d014', '#f0e8d029']);
    expect(dark.button).toBe('#f0e8d0');
    // Lighter under the pointer on the night: most of the way to white.
    expect(dark['button-hover']).toBe('#f9f6ec');
    // The scrim is the darker of the two, darker still, and lets through as much as the base's.
    expect(dark.scrim).toBe('#09090aa8');
    expect(dark['accent-strong']).toBe('#bec1ef');
    expect(dark['button-ink']).toBe(baseColors.moonveil['button-ink']);
    const light = resolveTheme('moonwhite', { 'ink-0': '#fff8f0', 'moon-0': '#202020' });
    expect([light.line, light['line-strong']]).toEqual(['#2020201a', '#20202033']);
    expect([light.button, light['button-ink']]).toEqual(['#202020', '#fff8f0']);
    // Black under the pointer on paper.
    expect(light['button-hover']).toBe('#000000');
    expect(light.scrim).toBe('#0d0d0d52');
    // A button that is named is what goes under the pointer, and not the text.
    expect(resolveTheme('moonveil', { button: '#a3acff' })['button-hover']).toBe('#dadeff');
    expect(resolveTheme('moonveil', { button: '#a3acff', 'moon-0': '#ffffff' }).button).toBe('#a3acff');
  });

  it('works out every colour that goes with another, and no other', () => {
    expect([...derivedTokens].sort()).toEqual([
      'accent-ink', 'accent-strong', 'accent-wash', 'bad-wash', 'button', 'button-hover', 'button-ink', 'focus', 'line', 'line-strong',
      'ok-wash', 'scrim', 'warn-wash',
    ]);
    // Every colour that is not worked out stays what the base has, whatever else changes.
    const all = Object.fromEntries(themeTokens.filter(token => !derivedTokens.includes(token)).map(token => [token, '#808080']));
    for (const base of themes) {
      const palette = resolveTheme(base, all);
      for (const token of themeTokens.filter(token => !derivedTokens.includes(token))) expect(palette[token], token).toBe('#808080');
      for (const token of derivedTokens) expect(palette[token], token).toMatch(/^#[0-9a-f]{6}([0-9a-f]{2})?$/);
    }
  });

  it('is named by a choice of its file, whose name holds small letters, digits and hyphens alone', () => {
    expect(customOf('custom:sakura-2')).toBe('sakura-2');
    expect(isThemeChoice('custom:sakura-2')).toBe(true);
    for (const choice of ['custom:', 'custom:Sakura', 'custom:../x', 'custom:a/b', `custom:${'a'.repeat(65)}`, 'custom:a b', 'moonveil', 'sakura']) {
      expect(customOf(choice), choice).toBeNull();
    }
    expect(isThemeChoice('moonwhite')).toBe(true);
    for (const choice of ['custom:../x', 'constructor', '', null, 7]) expect(isThemeChoice(choice)).toBe(false);
  });

  it('is worn as told only where the base is one of the two', () => {
    expect(lookOf({ base: 'moonwhite', colors: { accent: '#ABC', glow: '#fff', ok: 'red' } })).toEqual({ base: 'moonwhite', colors: { accent: '#aabbcc' } });
    expect(lookOf({ base: 'moonveil' })).toEqual({ base: 'moonveil', colors: {} });
    for (const value of [null, 'moonwhite', { base: 'sakura', colors: {} }, { base: 'constructor' }, [], { colors: {} }]) expect(lookOf(value)).toBeNull();
  });
});

describe('how well text stands out', () => {
  it('is measured by a table that holds the text, the explaining words, the accent, the buttons and how things went', () => {
    const pairs = contrastRules.map(rule => `${rule.text} on ${rule.on}${rule.over ? ` over ${rule.over}` : ''} ${rule.least}`);
    for (const surface of ['ink-0', 'ink-1', 'ink-2', 'ink-3', 'ink-4']) {
      expect(pairs).toContain(`moon-0 on ${surface} 7`);
      expect(pairs).toContain(`moon-1 on ${surface} 4.5`);
    }
    expect(pairs).toEqual(expect.arrayContaining([
      'moon-2 on ink-2 4.5', 'accent on ink-0 4.5', 'accent-ink on accent 4.5', 'button-ink on button 7', 'button-ink on button-hover 7',
      'ok on ok-wash over ink-2 4.5', 'warn on warn-wash over ink-2 4.5', 'bad on bad-wash over ink-2 4.5', 'warn on warn-wash over ink-0 4.5',
    ]));
    // What is read, and what explains, as the stylesheet says.
    expect(tokens.replace(/\s*\n\s*\*\s*/g, ' ')).toContain('7 to 1 or more for what is read, 4.5 to 1 or more for what explains');
    expect(new Set(contrastRules.map(rule => rule.least))).toEqual(new Set([7, 4.5]));
  });

  it.each(themes)('is enough for every rule of the table in the theme %s, as the stylesheet has it and as the page keeps it', (theme) => {
    for (const rule of contrastRules) {
      const said = `${rule.text} on ${rule.on}${rule.over ? ` over ${rule.over}` : ''}`;
      expect(measured(theme, rule), said).toBeGreaterThanOrEqual(rule.least);
      expect(Math.abs(contrastIn(baseColors[theme], rule) - measured(theme, rule)), said).toBeLessThan(0.05);
    }
    expect(contrastProblems(baseColors[theme])).toEqual([]);
  });

  it('is told of where a theme of the user\'s own falls short, and each pair with what it has', () => {
    // Grey text on a grey page, and a pale warning.
    const palette = resolveTheme('moonwhite', { 'moon-1': '#9a9a9a', warn: '#e0c080' });
    const found = contrastProblems(palette);
    expect(found.map(({ rule }) => `${rule.text} on ${rule.on}${rule.over ? ` over ${rule.over}` : ''}`)).toEqual([
      'moon-1 on ink-0', 'moon-1 on ink-1', 'moon-1 on ink-2', 'moon-1 on ink-3', 'moon-1 on ink-4',
      'warn on warn-wash over ink-0', 'warn on warn-wash over ink-2',
    ]);
    for (const { rule, contrast: had } of found) expect(had).toBeLessThan(rule.least);
    expect(sayContrast(found[0].contrast)).toBe('2.5');
    // Just below what is needed never reads as enough.
    expect(sayContrast(4.4999)).toBe('4.4');
    expect(sayContrast(7)).toBe('7');
  });
});

describe('putting a theme on', () => {
  /** The root of a page, as far as a theme touches it. */
  const rootOf = () => {
    const properties = new Map<string, string>();
    return {
      dataset: {} as Record<string, string>,
      style: {
        setProperty: (name: string, value: string) => { properties.set(name, value); },
        removeProperty: (name: string) => { properties.delete(name); return ''; },
      },
      properties,
    };
  };

  it('is the stylesheet alone for each of the two, with nothing written on the root', () => {
    const root = rootOf();
    for (const theme of themes) {
      applyTheme({ base: theme, colors: {} }, root as unknown as HTMLElement);
      expect(root.dataset.theme).toBe(theme);
      expect(root.properties.size).toBe(0);
    }
  });

  it('writes every colour of a theme of the user\'s own on the root over its base, and takes them away with it', () => {
    const root = rootOf();
    applyTheme({ base: 'moonwhite', colors: { accent: '#d0567f', glow: 'url(x)' } as never }, root as unknown as HTMLElement);
    expect(root.dataset.theme).toBe('moonwhite');
    expect([...root.properties.keys()].sort()).toEqual(themeTokens.map(token => `--${token}`).sort());
    expect(root.properties.get('--accent')).toBe('#d0567f');
    expect(root.properties.get('--ink-0')).toBe(baseColors.moonwhite['ink-0']);
    for (const value of root.properties.values()) expect(value).toMatch(/^#[0-9a-f]{6}([0-9a-f]{2})?$/);
    applyTheme({ base: 'moonveil', colors: {} }, root as unknown as HTMLElement);
    expect(root.dataset.theme).toBe('moonveil');
    expect(root.properties.size).toBe(0);
  });

  it('is a theme of the user\'s own as it was last chosen, before the shell has said anything', () => {
    const kept = storage();
    vi.stubGlobal('localStorage', kept);
    storeTheme('custom:sakura', { base: 'moonwhite', colors: { accent: '#d0567f', glow: '#fff' } as never });
    expect(initialTheme()).toBe('custom:sakura');
    expect(JSON.parse(kept.kept[themeLookStorageKey])).toEqual({ choice: 'custom:sakura', base: 'moonwhite', colors: { accent: '#d0567f' } });
    expect(initialLook()).toEqual({ base: 'moonwhite', colors: { accent: '#d0567f' } });
    // What was kept of another theme is not this one's.
    expect(initialLook('custom:other')).toEqual({ base: 'moonveil', colors: {} });
    // One of the two keeps nothing beside its name.
    storeTheme('moonwhite');
    expect(kept.kept).toEqual({ [themeStorageKey]: 'moonwhite' });
    expect(initialLook()).toEqual({ base: 'moonwhite', colors: {} });
  });

  it('is the dark one where what was kept of a theme of the user\'s own cannot be read', () => {
    for (const look of ['{"choice": "custom:sakura", "base": "sakura"}', '{"choice": "custom:sakura"', 'null', '7']) {
      vi.stubGlobal('localStorage', storage({ [themeStorageKey]: 'custom:sakura', [themeLookStorageKey]: look }));
      expect(initialLook()).toEqual({ base: 'moonveil', colors: {} });
    }
    vi.stubGlobal('localStorage', broken);
    expect(initialLook('custom:sakura')).toEqual({ base: 'moonveil', colors: {} });
    expect(() => storeTheme('custom:sakura', { base: 'moonwhite', colors: {} })).not.toThrow();
  });
});

describe('the size of type', () => {
  const sheets = ['src/ui/tokens.css', 'src/ui/base.css', 'src/ui/shell.css', 'src/ui/conversation.css', 'src/ui/composer.css', 'src/key/key.css'];
  const scaleOf = (block: string) => Number(/^\s*--type:\s*([\d.]+);/m.exec(block)?.[1]);

  it('is the standard one until another is chosen', () => {
    vi.stubGlobal('localStorage', storage());
    expect(initialSize()).toBe('standard');
    expect(sizes).toEqual(['small', 'standard', 'large']);
  });

  it('is the one that was chosen last', () => {
    const kept = storage();
    vi.stubGlobal('localStorage', kept);
    storeSize('large');
    expect(kept.kept).toEqual({ [sizeStorageKey]: 'large' });
    expect(initialSize()).toBe('large');
    storeSize('small');
    expect(initialSize()).toBe('small');
    storeSize('standard');
    expect(initialSize()).toBe('standard');
  });

  it('is the standard one where what was kept names no size', () => {
    for (const kept of ['huge', '', 'LARGE', 'constructor', '1.14']) {
      vi.stubGlobal('localStorage', storage({ [sizeStorageKey]: kept }));
      expect(initialSize()).toBe('standard');
    }
  });

  it('does without a place to keep the choice', () => {
    vi.stubGlobal('localStorage', broken);
    expect(initialSize()).toBe('standard');
    expect(() => storeSize('large')).not.toThrow();
  });

  it('has a name in every language', () => {
    for (const words of [en, zhCN, ja]) {
      expect(Object.keys(words.label.typeSizes).sort()).toEqual([...sizes].sort());
      expect(new Set(Object.values(words.label.typeSizes)).size).toBe(sizes.length);
    }
  });

  it('is smaller and larger than the standard one by a step that can be seen and does not break a line of buttons', () => {
    expect(scaleOf(blockOf(tokens, ':root'))).toBe(1);
    const small = scaleOf(blockOf(tokens, ":root[data-size='small']"));
    const large = scaleOf(blockOf(tokens, ":root[data-size='large']"));
    expect(small).toBeGreaterThanOrEqual(0.88);
    expect(small).toBeLessThanOrEqual(0.95);
    expect(large).toBeGreaterThanOrEqual(1.1);
    expect(large).toBeLessThanOrEqual(1.2);
    // No size in the stylesheet that cannot be chosen, and none that can be chosen without its rule.
    const named = [...tokens.matchAll(/data-size='([a-z]+)'/g)].map(found => found[1]);
    expect(named.sort()).toEqual(sizes.filter(size => size !== 'standard').sort());
  });

  it('is followed by every size that a stylesheet writes', () => {
    // A size that is written in pixels alone would stay as it is when the user chooses another.
    for (const sheet of sheets) {
      const written = [...read(sheet).matchAll(/font-size:\s*([^;]+);/g)].map(found => found[1]);
      for (const size of written) {
        expect(size, sheet).toMatch(/^(var\(--text-[a-z]+\)|calc\([\d.]+px \* var\(--type\)\)|[\d.]+em)$/);
      }
    }
    for (const name of ['caption', 'ui', 'read', 'title', 'display']) {
      expect(blockOf(tokens, ':root')).toMatch(new RegExp(`^\\s*--text-${name}: calc\\([\\d.]+px \\* var\\(--type\\)\\);$`, 'm'));
    }
  });

  it('is kept under a name that nothing else is kept under', () => {
    // Every choice that the window keeps has a name of its own. Two under one name would undo each other.
    const sources = ['src/app/App.tsx', 'src/app/locale.ts', 'src/app/opening.ts', 'src/BackgroundMusic.tsx', 'src/size.ts', 'src/themes.ts'];
    const names = sources.flatMap(file => [...read(file).matchAll(/[kK]ey = '(columbina-[^']+)';/g)].map(found => found[1]));
    // One of them keeps whether the conversation beside the studio is put away, and one what the
    // theme of the user's own that was chosen looks like.
    expect(names).toHaveLength(8);
    expect(names).toContain(themeLookStorageKey);
    expect(names).toContain('columbina-studio-conversation');
    expect(new Set(names).size).toBe(names.length);
    expect(names).toContain(sizeStorageKey);
    expect(names).toContain(themeStorageKey);
  });

  it('is on both pages before anything is drawn on them', () => {
    for (const page of ['src/main.tsx', 'src/key/main.tsx']) {
      expect(read(page), page).toContain('document.documentElement.dataset.size = initialSize();');
    }
    // And so is the theme of the main window, as it looked when it was chosen last, in the windows that it opens too.
    for (const page of ['src/main.tsx', 'src/key/main.tsx', 'src/feishu/main.tsx', 'src/wecom/main.tsx', 'src/qq/main.tsx']) {
      const main = read(page);
      expect(main, page).toContain('applyTheme(initialLook());');
      expect(main.indexOf('applyTheme(initialLook());'), page).toBeLessThan(main.indexOf('ReactDOM.createRoot'));
    }
  });
});

describe('a sheet', () => {
  const base = read('src/ui/base.css');
  const rulesOf = (selector: string) => blockOf(base, selector).split('\n').slice(2).map(rule => rule.trim());

  it('gives its head and its foot the room that they take, and what lies between them the rest', () => {
    // Were the three taller together than the sheet, whatever is scrolled into view in it would
    // push its head out at the top: the settings do that when they open at one of their parts.
    expect(rulesOf('dialog.sheet[open]')).toEqual(expect.arrayContaining(['display: flex;', 'flex-direction: column;']));
    expect(rulesOf('.sheet-head')).toContain('flex: none;');
    expect(rulesOf('.sheet-foot')).toContain('flex: none;');
    expect(rulesOf('.sheet-body')).toEqual(expect.arrayContaining(['flex: 1;', 'min-height: 0;', 'overflow: auto;']));
    // The sheet is as tall as the window lets it be. Nothing in it has a height of its own to add to that.
    expect(rulesOf('dialog.sheet')).toContain('max-height: calc(100vh - 96px);');
    expect(rulesOf('.sheet-body').filter(rule => rule.includes('height') && rule !== 'min-height: 0;')).toEqual([]);
  });

  it('is laid out only while it is open', () => {
    // A dialog that is closed is not shown. A rule of the page that lays it out would show it.
    expect(rulesOf('dialog.sheet').filter(rule => rule.startsWith('display'))).toEqual([]);
  });
});

describe('the faces of the type', () => {
  /** The faces that a block of the stylesheet names for a kind of type, in their order. */
  const facesOf = (selector: string, name: string): string[] => {
    const found = new RegExp(`--${name}:([^;]+);`).exec(blockOf(tokens, selector));
    if (!found) throw new Error(`${selector} names no faces for ${name}.`);
    return found[1].split(',').map(face => face.trim().replace(/^"|"$/g, ''));
  };
  const kinds = ['font-ui', 'font-display', 'font-mono'];

  it('are named for every language that has words and is not written in Latin letters', () => {
    const written = languages.map(language => languageFor(language.id).split('-')[0]).filter(language => language !== 'en');
    expect(written.sort()).toEqual(['ja', 'zh']);
    for (const language of written) {
      // The display face of the page as it comes is a serif that no computer has for these languages.
      expect(facesOf(`:root:lang(${language})`, 'font-display')).not.toEqual(facesOf(':root', 'font-display'));
    }
  });

  it('are Japanese ones where the page is in Japanese', () => {
    // A face for Chinese has kana and kanji too. Named before a Japanese one, it would draw them.
    const chinese = /\bSC\b|\bTC\b|YaHei|PingFang|Songti|STSong|SimSun|JhengHei/;
    for (const kind of kinds) {
      const faces = facesOf(':root:lang(ja)', kind);
      expect(faces.filter(face => chinese.test(face)), kind).toEqual([]);
      // Latin letters are drawn as in every other language. The display face is a sans here,
      // and its Latin letters are those of the words of the interface.
      expect(faces[0], kind).toBe(facesOf(':root', kind === 'font-display' ? 'font-ui' : kind)[0]);
      // And the last is a kind of face, for a computer that has none of those named.
      expect(faces.at(-1), kind).toMatch(/^(sans-serif|monospace)$/);
    }
    // What the page as it comes names for Chinese is why the block is needed.
    expect(facesOf(':root', 'font-ui').filter(face => chinese.test(face))).not.toEqual([]);
    // The face that every Windows has for Japanese draws the words of the interface.
    for (const kind of ['font-ui', 'font-display']) {
      const faces = facesOf(':root:lang(ja)', kind);
      expect(faces, kind).toContain('Yu Gothic UI');
      expect(faces.indexOf('Yu Gothic UI'), kind).toBeLessThan(faces.indexOf('Meiryo UI'));
    }
  });
});

describe('the lines of a paragraph', () => {
  const base = read('src/ui/base.css');
  const rulesIn = (stylesheet: string, selector: string) =>
    blockOf(stylesheet, selector).split('\n').slice(2).map(rule => rule.trim());
  const rulesOf = (selector: string) => rulesIn(base, selector);

  it('break between phrases where the page is in Japanese, and do not end with a character or two', () => {
    // Japanese may break between any two characters: in the middle of a word, and before the last one of a sentence.
    expect(rulesOf(':root:lang(ja)')).toEqual(['word-break: auto-phrase;', 'text-wrap: pretty;']);
  });

  it('stay where they are in a field that is typed into', () => {
    expect(rulesOf(':root:lang(ja) :is(input, textarea)')).toEqual(['text-wrap: wrap;']);
    // The rule for a field comes after the one for the page, and so goes before it.
    expect(base.indexOf(':root:lang(ja) :is(input, textarea) {')).toBeGreaterThan(base.indexOf(':root:lang(ja) {'));
  });

  it('are of about the same length in what the window for the key says', () => {
    // Lines that were filled to their end one after the other cut the name of a model at its
    // hyphen, in English as in Japanese: "with the model deepseek-" and then "flash."
    expect(rulesIn(read('src/key/key.css'), '.key-said p')).toEqual(['text-wrap: balance;']);
  });
});

describe('the status line under full access', () => {
  const shell = read('src/ui/shell.css');
  const line = read('src/app/StatusLine.tsx');
  const rules = blockOf(shell, ".status[data-tone='warn']").split('\n').slice(2).map(rule => rule.trim());

  it('is in the colour of a warning as a whole', () => {
    expect(rules).toContain('background: var(--warn-wash);');
    expect(rules).toContain('color: var(--warn);');
    // The line has the tone, and not one part of it. Full access is what gives it, outside a chat.
    expect(line).toContain("const full = !chat && status?.sandbox?.mode === 'danger-full-access';");
    expect(line).toContain(`<footer className="status" data-tone={full ? 'warn' : undefined} data-test="status">`);
    expect(line.match(/data-tone=\{full/g)).toHaveLength(1);
  });

  it('keeps its height, so that nothing moves when it comes and goes', () => {
    // A border would add to the line. The edge is drawn inside it.
    expect(rules.filter(rule => /^(border|padding|margin|min-height|height)/.test(rule))).toEqual([]);
    expect(rules.some(rule => rule.startsWith('box-shadow: inset 0 1px 0 '))).toBe(true);
    // As a band of colour it has an edge, which must not lie against the field above it.
    expect(blockOf(shell, '.status')).toContain('  margin-top: var(--s2);');
  });

  it.each(themes)('can be read in the theme %s', (theme) => {
    // The words of a warning on the wash of a warning, over the page: a rule of the table that every theme is measured by.
    const rule = contrastRules.find(each => each.text === 'warn' && each.on === 'warn-wash' && each.over === 'ink-0');
    expect(rule).toEqual({ text: 'warn', on: 'warn-wash', over: 'ink-0', least: 4.5 });
    expect(measured(theme, rule!)).toBeGreaterThanOrEqual(4.5);
  });

  it('measures contrast as the guidelines do', () => {
    expect(contrast([0, 0, 0], [255, 255, 255])).toBeCloseTo(21, 5);
    expect(contrast([255, 255, 255], [0, 0, 0])).toBeCloseTo(21, 5);
    expect(contrast([119, 119, 119], [255, 255, 255])).toBeCloseTo(4.48, 2);
    expect(contrast([10, 20, 30], [10, 20, 30])).toBe(1);
    expect(rgbOf('#e3c07e')).toEqual([227, 192, 126]);
    // Half of white over black is the grey between them.
    expect(over({ rgb: [255, 255, 255], alpha: 0.5 }, [0, 0, 0])).toEqual([127.5, 127.5, 127.5]);
    expect(washOf(themes[0], 'warn-wash')).toEqual({ rgb: [227, 192, 126], alpha: 0.1 });
  });
});

/** The rules that a stylesheet gives at each width that it asks a container about, by that width, in the order it says them. */
function narrowerThan(stylesheet: string, container = ''): Map<number, string> {
  const widths = new Map<number, string>();
  const named = container ? `${container} ` : '';
  const asked = new RegExp(`^@container ${named}\\(max-width: (\\d+)px\\) \\{\\n([\\s\\S]*?)\\n\\}$`, 'gm');
  for (const [, width, rules] of stylesheet.matchAll(asked)) {
    widths.set(Number(width), `${widths.get(Number(width)) ?? ''}${rules}\n`);
  }
  return widths;
}

describe('the panel beside the conversation', () => {
  it('is styled where it stands in the shell, and not wherever an inspector of the studio has its name', () => {
    const shell = read('src/ui/shell.css');
    // A bare name would make the inspectors of the studio panels that lie over the page.
    expect(shell).not.toMatch(/^\s*\.inspector \{/m);
    expect(blockOf(shell, '.shell > .inspector')).toContain('  border-left: 1px solid var(--line);');
    const narrow = /\n@media \(max-width: 1120px\) \{\n[\s\S]*?\n\}\n/.exec(shell)?.[0] ?? '';
    expect(narrow).toContain('\n  .shell > .inspector {\n    position: absolute;');
    // The panel of the shell is a child of the shell, where the rules reach it.
    expect(read('src/studio/Studio.css')).toContain('\n.shell[data-studio] > .inspector {\n');
  });
});

describe('a form of work in the settings', () => {
  it('gives a name over a field of the whole width the room of its words, and not that of a name beside a field', () => {
    const shell = read('src/ui/shell.css');
    expect(blockOf(shell, '.setting-name')).toContain('  width: 132px;');
    expect(blockOf(shell, '.work-form > .setting-name')).toContain('  width: auto;');
  });
});

describe('the status line where it is narrow', () => {
  const shell = read('src/ui/shell.css');

  it('says each part on one line, and cuts the sentence of what the task may do short instead', () => {
    // A part that was let shrink was pressed into a column of single letters: "Context 0%" one to a line.
    expect(blockOf(shell, '.status > *')).toContain('  flex: none;\n  white-space: nowrap;');
    const may = blockOf(shell, '.status > .status-may');
    expect(may).toContain('  flex: 0 1 auto;');
    expect(may).toContain('  min-width: 0;');
    expect(blockOf(shell, '.status-may span')).toContain('  text-overflow: ellipsis;');
  });

  it('lets the parts that are not needed give way: the replay, then the tokens, then how far the task has come', () => {
    const widths = narrowerThan(shell);
    expect(widths.get(820)).toContain('.status-money {');
    // Said as narrowly as `.status-stats > span`, which shows it, or it is never hidden.
    expect(widths.get(820)).toContain('.status-stats > .status-stats-spent {');
    expect(widths.get(640)).toContain('.status-stats {');
    expect(widths.get(560)).toContain('.status-replay {');
  });
});

describe('the transport of the studio where it is narrow', () => {
  const studio = read('src/studio/Studio.css');

  it('is one row, with the timecode of the playhead whole on it', () => {
    expect(blockOf(studio, '.transport-row')).toContain('  flex-wrap: nowrap;');
    expect(blockOf(studio, '.transport-ends')).toContain('  flex-wrap: nowrap;');
    const timecode = blockOf(studio, '.timecode');
    expect(timecode).toContain('  flex: none;\n  white-space: nowrap;');
    expect(timecode).toContain('  font-variant-numeric: tabular-nums;');
    expect(blockOf(studio, '.transport-buttons')).toContain('  flex: none;');
  });

  it('gives way at its end, the least needed first, and never the timecode or the buttons', () => {
    const widths = narrowerThan(studio, 'transport');
    expect([...widths.keys()]).toEqual([540, 460, 380, 300]);
    expect(widths.get(540)).toContain('.timecode-last {\n    display: none;');
    expect(widths.get(460)).toContain('.transport-proxies-words {\n    display: none;');
    expect(widths.get(460)).toContain('.transport-proxies-sign {\n    display: block;');
    expect(widths.get(380)).toContain('.source-badge {\n    display: none;');
    expect(widths.get(300)).toContain('.transport-ends {\n    display: none;');
    for (const rules of widths.values()) expect(rules).not.toMatch(/\.(timecode|transport-buttons|transport-row) \{[^}]*display: none/);
  });

  it('keeps the monitor wide, with the pool above it, where the studio is narrow', () => {
    expect(narrowerThan(studio, 'studio').get(560)).toContain('.studio-body {\n    flex-direction: column;');
  });
});

describe('the language', () => {
  it('is that of the system until one is chosen', () => {
    vi.stubGlobal('localStorage', storage());
    expect(storedLanguage()).toBe('system');
    vi.stubGlobal('navigator', { language: 'zh-CN' });
    expect(localeOf('system')).toBe('zh-CN');
    expect(wordsFor('system')).toBe(zhCN);
    vi.stubGlobal('navigator', { language: 'de-DE' });
    expect(wordsFor('system')).toBe(en);
  });

  it('is the one that was chosen, whatever the system has', () => {
    const kept = storage();
    vi.stubGlobal('localStorage', kept);
    vi.stubGlobal('navigator', { language: 'zh-CN' });
    storeLanguage('en');
    expect(storedLanguage()).toBe('en');
    expect(wordsFor(storedLanguage())).toBe(en);
    storeLanguage('zh');
    expect(storedLanguage()).toBe('zh');
    expect(localeOf('zh')).toBe('zh');
    expect(wordsFor('zh')).toBe(zhCN);
    storeLanguage('ja');
    expect(storedLanguage()).toBe('ja');
    expect(wordsFor(storedLanguage())).toBe(ja);
  });

  it('can be every language that the settings offer, and each has words of its own', () => {
    const kept = storage();
    vi.stubGlobal('localStorage', kept);
    vi.stubGlobal('navigator', { language: 'de-DE' });
    const offered = languages.map(language => language.id);
    expect(offered).toEqual(['zh', 'en', 'ja']);
    const shown = offered.map((id) => {
      storeLanguage(id);
      expect(storedLanguage()).toBe(id);
      return wordsFor(id);
    });
    expect(new Set(shown).size).toBe(offered.length);
    // Each is named in itself, so that it is found by who reads no other.
    expect(languages.map(language => language.name)).toEqual(['中文', 'English', '日本語']);
  });

  it('is named to the page as the language of the words that are shown', () => {
    // A page that says it is German and shows English words is read out wrongly.
    vi.stubGlobal('localStorage', storage());
    const shown = [
      ['zh-CN', 'zh-CN'], ['zh-TW', 'zh-CN'], ['zh', 'zh-CN'], ['en-GB', 'en'], ['de-DE', 'en'], ['ja-JP', 'ja'], ['ja', 'ja'],
      ['ko-KR', 'en'],
    ];
    for (const [system, language] of shown) {
      vi.stubGlobal('navigator', { language: system });
      expect(shownLanguage('system')).toBe(language);
      expect(languageFor(system)).toBe(language);
    }
    vi.stubGlobal('navigator', { language: 'de-DE' });
    expect(shownLanguage('zh')).toBe('zh-CN');
    expect(shownLanguage('en')).toBe('en');
    expect(shownLanguage('ja')).toBe('ja');
  });

  it('goes by the system again once the choice is given up', () => {
    const kept = storage();
    vi.stubGlobal('localStorage', kept);
    storeLanguage('en');
    storeLanguage('system');
    expect(kept.kept).toEqual({});
    expect(storedLanguage()).toBe('system');
  });

  it('goes by the system where what was kept names no language that there is', () => {
    // What is kept is the short name of a language, and not the name that the settings show it by.
    for (const kept of ['ko', 'ja-JP', 'system', '', 'EN', 'toString', 'English', '日本語']) {
      vi.stubGlobal('localStorage', storage({ 'columbina-language': kept }));
      expect(storedLanguage()).toBe('system');
    }
  });

  it('does without a place to keep the choice', () => {
    vi.stubGlobal('localStorage', broken);
    expect(storedLanguage()).toBe('system');
    expect(() => storeLanguage('en')).not.toThrow();
    expect(() => storeLanguage('system')).not.toThrow();
  });
});

describe('the stylesheets of the Fairlight page', () => {
  const defined = new Set([...tokens.matchAll(/^\s*(--[a-z0-9-]+):/gm)].map(([, name]) => name));
  // The widths of the panels beside the timeline, which the page sets on itself as they are dragged.
  const own = new Set(['--fairlight-left', '--fairlight-right']);

  it('take their colours from the theme, by names that it gives', () => {
    for (const file of ['src/studio/fairlight/fairlight.css', 'src/studio/fairlight/groups.css']) {
      const used = [...read(file).matchAll(/var\((--[a-z0-9-]+)/g)].map(([, name]) => name);
      expect(used.length).toBeGreaterThan(0);
      expect(used.filter(name => !defined.has(name) && !own.has(name)), file).toEqual([]);
    }
    const sheet = read('src/studio/fairlight/fairlight.css');
    expect(sheet).not.toMatch(/--surface-raised|--border\b|#69b8b5|#304b4e|#40454e/);
    expect(read('src/studio/fairlight/groups.css')).not.toContain('--surface-2');
    // The page is the body of the studio too, whose stylesheet is loaded after this one and gives it the colour of its lines:
    // the background of the page names both classes.
    expect(sheet).toContain('.studio-body.fairlight-page { background: var(--surface); }');
    expect(sheet).not.toMatch(/^\.fairlight-page \{[^}]*background:/m);
  });

  it('lay the page out by how wide the studio is, not the window', () => {
    const sheet = read('src/studio/fairlight/fairlight.css');
    expect(sheet).not.toMatch(/@media \(max-width/);
    expect(sheet).not.toMatch(/\d+vw\b/);
    expect(sheet).toMatch(/@container studio \(max-width: 1100px\) \{ \.fairlight-left \{ max-width: 35cqi; \} \.fairlight-inspector \{ max-width: 28cqi; \}/);
  });
});

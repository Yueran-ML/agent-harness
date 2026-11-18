/**
 * The themes of the application. The colours of the two that come with it are in `ui/tokens.css`.
 *
 * A theme of the user's own is a file that names one of the two as its base and the colours that
 * it changes. The shell reads and checks the file; a page works out the whole palette from it
 * (`resolveTheme`), measures its text (`contrastProblems`) and puts it on (`applyTheme`). Nothing
 * of a theme reaches a page as CSS but a colour in hex under a name that a theme has.
 */
export const themes = ['moonveil', 'moonwhite'] as const;
export type ThemeId = typeof themes[number];
/** A theme as it is chosen: one of the two, or one of the user's own, as `custom:` and the name of its file. */
export type ThemeChoice = ThemeId | `custom:${string}`;

// A new key for every set of themes, so that a name that is gone is not looked up.
export const themeStorageKey = 'columbina-theme-v3';
// The colours of the theme of the user's own that was chosen last, so that the page is drawn in
// it before the shell has said what the file holds.
export const themeLookStorageKey = 'columbina-theme-look';

/** The colours that a theme has, by the names of their variables without `--`. Both themes of the stylesheet give all of them. */
export const themeTokens = [
  'ink-0', 'ink-1', 'ink-2', 'ink-3', 'ink-4',
  'moon-0', 'moon-1', 'moon-2', 'moon-3', 'line', 'line-strong',
  'accent', 'accent-strong', 'accent-ink', 'accent-wash', 'focus',
  'ok', 'ok-wash', 'warn', 'warn-wash', 'bad', 'bad-wash',
  'button', 'button-ink', 'button-hover',
  'scrim',
] as const;
export type ThemeToken = typeof themeTokens[number];
/** The colours that a theme of the user's own names, each in hex. */
export type ThemeColors = Partial<Record<ThemeToken, string>>;
/** Every colour of a theme, in hex. */
export type Palette = Record<ThemeToken, string>;
/** What a window wears: the theme whose stylesheet it takes, and the colours that are put over it. */
export interface ThemeLook {
  base: ThemeId;
  colors: ThemeColors;
}

/** The colours of the two themes, as `ui/tokens.css` has them, in hex. One that lets through what is under it has eight digits. */
export const baseColors: Readonly<Record<ThemeId, Readonly<Palette>>> = {
  moonveil: {
    'ink-0': '#17161a', 'ink-1': '#1d1c21', 'ink-2': '#232228', 'ink-3': '#2c2b31', 'ink-4': '#38363d',
    'moon-0': '#eceae4', 'moon-1': '#c0bdb4', 'moon-2': '#9a978f', 'moon-3': '#625f5a',
    line: '#fffaf014', 'line-strong': '#fffaf029',
    accent: '#a3acff', 'accent-strong': '#c3c9ff', 'accent-ink': '#16172a', 'accent-wash': '#a3acff1f', focus: '#a3acff99',
    ok: '#7fc8a6', 'ok-wash': '#7fc8a61a', warn: '#e3c07e', 'warn-wash': '#e3c07e1a', bad: '#ec9aa2', 'bad-wash': '#ec9aa21a',
    button: '#eceae4', 'button-ink': '#17161a', 'button-hover': '#faf8f3',
    scrim: '#080706a8',
  },
  moonwhite: {
    'ink-0': '#f5f4f0', 'ink-1': '#eeece6', 'ink-2': '#ffffff', 'ink-3': '#e7e4dc', 'ink-4': '#dbd7cd',
    'moon-0': '#1b1c24', 'moon-1': '#4c4e5b', 'moon-2': '#686a78', 'moon-3': '#a3a4ad',
    line: '#1b1c241a', 'line-strong': '#1b1c2433',
    accent: '#3a46b5', 'accent-strong': '#2a3594', 'accent-ink': '#ffffff', 'accent-wash': '#3a46b514', focus: '#3a46b58c',
    ok: '#1d7a57', 'ok-wash': '#1d7a5717', warn: '#8a5a00', 'warn-wash': '#8a5a0017', bad: '#b5344a', 'bad-wash': '#b5344a14',
    button: '#1b1c24', 'button-ink': '#f5f4f0', 'button-hover': '#000000',
    scrim: '#28283452',
  },
};

/** Whether a value names one of the two themes, and not a name that every object has. */
export function isThemeId(value: unknown): value is ThemeId {
  return themes.some(theme => theme === value);
}

/** The name of the file of a theme of the user's own: small letters, digits and hyphens. */
const THEME_FILE = /^[a-z0-9-]{1,64}$/;

/** The name of the file of the theme of the user's own that a choice names, or null for one of the two. */
export function customOf(choice: string): string | null {
  if (!choice.startsWith('custom:')) return null;
  const id = choice.slice('custom:'.length);
  return THEME_FILE.test(id) ? id : null;
}

/** Whether a value is a choice of a theme that there can be. */
export function isThemeChoice(value: unknown): value is ThemeChoice {
  return isThemeId(value) || (typeof value === 'string' && customOf(value) !== null);
}

// --- Colours in hex.

const HEX = /^#(?:[0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i;

/** A colour as `#rgb`, `#rrggbb` or `#rrggbbaa`, written as six or eight small digits; null for anything else. */
export function normalHex(value: unknown): string | null {
  if (typeof value !== 'string' || !HEX.test(value)) return null;
  const digits = value.slice(1).toLowerCase();
  return digits.length === 3 ? `#${[...digits].map(digit => digit + digit).join('')}` : `#${digits}`;
}

type Rgb = [number, number, number];

/** The red, green and blue of a colour in hex, and how much of it there is, between 0 and 1. */
function partsOf(hex: string): { rgb: Rgb; alpha: number } {
  const digits = hex.slice(1);
  const rgb = [0, 2, 4].map(at => Number.parseInt(digits.slice(at, at + 2), 16)) as Rgb;
  return { rgb, alpha: digits.length === 8 ? Number.parseInt(digits.slice(6, 8), 16) / 255 : 1 };
}

const two = (part: number) => Math.round(Math.min(255, Math.max(0, part))).toString(16).padStart(2, '0');

/** A colour in hex, with eight digits where it lets something through. */
function hexOf(rgb: Rgb, alpha = 1): string {
  const solid = `#${rgb.map(two).join('')}`;
  return alpha >= 1 ? solid : `${solid}${two(alpha * 255)}`;
}

/** The colour that lies a share of the way from one colour to another. Neither lets anything through. */
function mix(from: string, to: string, share: number): string {
  const [one, other] = [partsOf(from).rgb, partsOf(to).rgb];
  return hexOf(one.map((part, index) => part + (other[index] - part) * share) as Rgb);
}

/** A colour that lets through as much as another does. */
function withAlphaOf(colour: string, like: string): string {
  return hexOf(partsOf(colour).rgb, partsOf(like).alpha);
}

/** A colour as it looks over one that lets nothing through. */
function over(colour: string, under: Rgb): Rgb {
  const { rgb, alpha } = partsOf(colour);
  return under.map((part, index) => part * (1 - alpha) + rgb[index] * alpha) as Rgb;
}

// How light a colour is to the eye, between 0 and 1, as the guidelines for contrast define it.
function luminance(colour: Rgb): number {
  const [red, green, blue] = colour.map((part) => {
    const share = part / 255;
    return share <= 0.03928 ? share / 12.92 : ((share + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

/** The contrast of two colours that let nothing through, from 1 for none to 21 for black on white. */
export function contrastOf(one: Rgb, other: Rgb): number {
  const [dark, light] = [luminance(one), luminance(other)].sort((a, b) => a - b);
  return (light + 0.05) / (dark + 0.05);
}

// --- A theme of the user's own, worked out.

/**
 * The colours that go with another and are worked out from it where a theme changes that one and
 * says nothing of them, each with the colours that it goes with. Every other colour is the base's.
 */
export const derivedTokens: readonly ThemeToken[] = [
  'accent-wash', 'focus', 'accent-strong', 'accent-ink', 'ok-wash', 'warn-wash', 'bad-wash',
  'line', 'line-strong', 'button', 'button-ink', 'button-hover', 'scrim',
];

/** The colours that a value names under the names of a theme, in hex. Anything else in it is left out. */
export function colorsOf(value: unknown): ThemeColors {
  const colors: ThemeColors = {};
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return colors;
  for (const token of themeTokens) {
    if (!Object.hasOwn(value, token)) continue;
    const hex = normalHex((value as Record<string, unknown>)[token]);
    if (hex !== null) colors[token] = hex;
  }
  return colors;
}

/**
 * Every colour of a theme of the user's own: those that it names, and the base's for the rest. A
 * colour that goes with one that it changed, and that it says nothing of, is worked out again;
 * otherwise it stays the base's, so that a theme that changes nothing is its base to the digit.
 */
export function resolveTheme(base: ThemeId, given: ThemeColors): Palette {
  const own = baseColors[base];
  const written = colorsOf(given);
  const palette: Palette = { ...own, ...written };
  // What differs from the base: a colour that is written as the base has it changes nothing.
  const changed = new Set(themeTokens.filter(token => palette[token] !== own[token]));
  const derive = (token: ThemeToken, from: readonly ThemeToken[], make: () => string) => {
    if (Object.hasOwn(written, token) || !from.some(source => changed.has(source))) return;
    palette[token] = make();
    if (palette[token] === own[token]) changed.delete(token);
    else changed.add(token);
  };
  const dark = base === 'moonveil';
  derive('accent-wash', ['accent'], () => withAlphaOf(palette.accent, own['accent-wash']));
  derive('focus', ['accent'], () => withAlphaOf(palette.accent, own.focus));
  derive('accent-strong', ['accent', 'moon-0'], () => mix(palette.accent, palette['moon-0'], 0.35));
  derive('accent-ink', ['accent', 'ink-0', 'moon-0'], () => {
    // Of the page and its text, the one that stands out more on the accent.
    const accent = partsOf(palette.accent).rgb;
    const [page, text] = [palette['ink-0'], palette['moon-0']].map(colour => hexOf(partsOf(colour).rgb));
    return contrastOf(partsOf(page).rgb, accent) > contrastOf(partsOf(text).rgb, accent) ? page : text;
  });
  derive('ok-wash', ['ok'], () => withAlphaOf(palette.ok, own['ok-wash']));
  derive('warn-wash', ['warn'], () => withAlphaOf(palette.warn, own['warn-wash']));
  derive('bad-wash', ['bad'], () => withAlphaOf(palette.bad, own['bad-wash']));
  derive('line', ['moon-0'], () => withAlphaOf(palette['moon-0'], own.line));
  derive('line-strong', ['moon-0'], () => withAlphaOf(palette['moon-0'], own['line-strong']));
  derive('button', ['moon-0'], () => palette['moon-0']);
  derive('button-ink', ['ink-0'], () => palette['ink-0']);
  // The main button grows lighter under the pointer on the night, and black on paper.
  derive('button-hover', ['button'], () => (dark ? mix(palette.button, '#ffffff', 0.6) : mix(palette.button, '#000000', 1)));
  derive('scrim', ['ink-0', 'moon-0'], () => {
    const [page, text] = [palette['ink-0'], palette['moon-0']];
    const darker = luminance(partsOf(page).rgb) <= luminance(partsOf(text).rgb) ? page : text;
    return withAlphaOf(mix(darker, '#000000', 0.6), own.scrim);
  });
  return palette;
}

// --- How well text stands out.

/**
 * A kind of text on a surface, and how much it must stand out there: 7 to 1 for what is read and
 * 4.5 to 1 for what explains, as `ui/tokens.css` says. A surface that lets something through lies
 * over another, and every surface over the page.
 */
export interface ContrastRule {
  text: ThemeToken;
  on: ThemeToken;
  over?: ThemeToken;
  least: number;
}

const surfaces: readonly ThemeToken[] = ['ink-0', 'ink-1', 'ink-2', 'ink-3', 'ink-4'];
// The surfaces on which the quiet text and the accent are written: the page, the side and a sheet.
const nearSurfaces: readonly ThemeToken[] = ['ink-0', 'ink-1', 'ink-2'];

/** What both themes of the application hold to, and a theme of the user's own is measured by. */
export const contrastRules: readonly ContrastRule[] = [
  ...surfaces.map(on => ({ text: 'moon-0' as const, on, least: 7 })),
  ...surfaces.map(on => ({ text: 'moon-1' as const, on, least: 4.5 })),
  ...nearSurfaces.map(on => ({ text: 'moon-2' as const, on, least: 4.5 })),
  ...nearSurfaces.map(on => ({ text: 'accent' as const, on, least: 4.5 })),
  { text: 'accent-ink', on: 'accent', least: 4.5 },
  { text: 'button-ink', on: 'button', least: 7 },
  { text: 'button-ink', on: 'button-hover', least: 7 },
  // A row that is chosen, in a sheet.
  { text: 'moon-0', on: 'accent-wash', over: 'ink-2', least: 7 },
  // What is said of how something went, in a sheet; and the status line under full access, on the page.
  { text: 'ok', on: 'ok-wash', over: 'ink-2', least: 4.5 },
  { text: 'warn', on: 'warn-wash', over: 'ink-0', least: 4.5 },
  { text: 'warn', on: 'warn-wash', over: 'ink-2', least: 4.5 },
  { text: 'bad', on: 'bad-wash', over: 'ink-2', least: 4.5 },
];

/** The contrast of the text of a rule on its surface, in a palette. The page lets nothing through. */
export function contrastIn(palette: Palette, rule: ContrastRule): number {
  const page = partsOf(palette['ink-0']).rgb;
  const under = rule.over ? over(palette[rule.over], page) : page;
  const surface = over(palette[rule.on], under);
  return contrastOf(over(palette[rule.text], surface), surface);
}

/** A rule that a palette does not hold to, and the contrast that it has instead. */
export interface ContrastProblem {
  rule: ContrastRule;
  contrast: number;
}

/** The rules that a palette does not hold to. A theme of the user's own is told of them, and is used all the same. */
export function contrastProblems(palette: Palette): ContrastProblem[] {
  return contrastRules
    .map(rule => ({ rule, contrast: contrastIn(palette, rule) }))
    .filter(({ rule, contrast }) => contrast < rule.least);
}

/** A contrast as it is said: cut to a tenth, so that one just below what is needed never reads as enough. */
export function sayContrast(contrast: number): string {
  return (Math.floor(contrast * 10) / 10).toString();
}

// --- What a window wears.

/** What a window is told to wear, as far as it can be worn. Null where it names no theme. */
export function lookOf(value: unknown): ThemeLook | null {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return null;
  const { base, colors } = value as { base?: unknown; colors?: unknown };
  return isThemeId(base) ? { base, colors: colorsOf(colors) } : null;
}

/**
 * Put a theme on a page. One of the two is its stylesheet alone; a theme of the user's own is its
 * base with every colour of it written on the root, which is taken away again with it.
 */
export function applyTheme(look: ThemeLook, root: HTMLElement = document.documentElement): void {
  root.dataset.theme = look.base;
  const colors = colorsOf(look.colors);
  if (Object.keys(colors).length === 0) {
    for (const token of themeTokens) root.style.removeProperty(`--${token}`);
    return;
  }
  const palette = resolveTheme(look.base, colors);
  for (const token of themeTokens) root.style.setProperty(`--${token}`, palette[token]);
}

// --- What is kept from one start to the next.

/** The theme that was chosen last, or the dark one. */
export function initialTheme(): ThemeChoice {
  try {
    const saved = localStorage.getItem(themeStorageKey);
    if (isThemeChoice(saved)) return saved;
  } catch {
    // Without storage the choice holds for this window.
  }
  return 'moonveil';
}

/**
 * What the page wears before the shell has said anything: one of the two, or the theme of the
 * user's own that was chosen last as it was then. Where that was not kept, the dark one.
 */
export function initialLook(choice: ThemeChoice = initialTheme()): ThemeLook {
  if (isThemeId(choice)) return { base: choice, colors: {} };
  try {
    const kept = JSON.parse(localStorage.getItem(themeLookStorageKey) ?? 'null') as { choice?: unknown } | null;
    const look = lookOf(kept);
    if (look && kept?.choice === choice) return look;
  } catch {
    // Nothing that can be read was kept.
  }
  return { base: 'moonveil', colors: {} };
}

/** Keep the choice, and for a theme of the user's own what it looks like. */
export function storeTheme(choice: ThemeChoice, look?: ThemeLook): void {
  try {
    localStorage.setItem(themeStorageKey, choice);
    if (customOf(choice) !== null && look) {
      localStorage.setItem(themeLookStorageKey, JSON.stringify({ choice, base: look.base, colors: colorsOf(look.colors) }));
    } else {
      localStorage.removeItem(themeLookStorageKey);
    }
  } catch {
    // See above.
  }
}

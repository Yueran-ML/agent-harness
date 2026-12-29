// The colour themes of the user's own: a file of JSON each, in a folder of their own.
//
// A theme names one of the two themes of the application as its base, and the colours that it
// changes, each in hex under a name that the themes have. Everything is checked here, before it
// reaches a window or a file: a colour that is not in hex, or a name that a theme does not have,
// is left out and said to be; a file that cannot be a theme is listed with what is wrong with it
// and is not used. Nothing of a file reaches a page but its name, its base and its colours in hex.
const { lstatSync, mkdirSync, readFileSync, readdirSync, renameSync, watch, writeFileSync } = require('node:fs');
const path = require('node:path');

/** The version of the file of a theme that this application reads and writes. */
const VERSION = 1;
const BASES = ['moonveil', 'moonwhite'];
/** The colours that a theme has, as `src/themes.ts` names them, and nothing else. */
const TOKENS = [
  'ink-0', 'ink-1', 'ink-2', 'ink-3', 'ink-4',
  'moon-0', 'moon-1', 'moon-2', 'moon-3', 'line', 'line-strong',
  'accent', 'accent-strong', 'accent-ink', 'accent-wash', 'focus',
  'ok', 'ok-wash', 'warn', 'warn-wash', 'bad', 'bad-wash',
  'button', 'button-ink', 'button-hover',
  'scrim',
];
// Looked up as its own names only: a name that every object has is none of them.
const ALLOWED = Object.freeze(Object.fromEntries(TOKENS.map((token) => [token, true])));
const HEX = /^#(?:[0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i;
/** The name of a theme's file without `.json`, which is how the theme is known. */
const ID = /^[a-z0-9-]{1,64}$/;
const FILE = /^([a-z0-9-]{1,64})\.json$/;
/** How large a file may be, how many are listed, how long a name may be, and what is said of what is left out. */
const FILE_MOST = 64 * 1024;
const THEMES_MOST = 200;
const NAME_MOST = 60;
const PROBLEMS_MOST = 50;
const KEY_SHOWN_MOST = 64;

/** A colour in hex, as six or eight small digits; null for anything else. */
function hexOf(value) {
  if (typeof value !== 'string' || !HEX.test(value)) return null;
  const digits = value.slice(1).toLowerCase();
  return digits.length === 3 ? `#${[...digits].map((digit) => digit + digit).join('')}` : `#${digits}`;
}
/** The name of a theme without the blanks at its ends, of 1 to 60 characters; null for anything else. */
function nameOf(value) {
  if (typeof value !== 'string') return null;
  const name = value.trim();
  const length = Array.from(name).length;
  return length >= 1 && length <= NAME_MOST ? name : null;
}
const isPlainObject = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);
/** A name from a file, as it is said back: short. */
const shownKey = (key) => (Array.from(key).length > KEY_SHOWN_MOST ? `${Array.from(key).slice(0, KEY_SHOWN_MOST).join('')}…` : key);

/**
 * What the text of a file is as a theme: its name, its base, the colours that can be used and
 * what was left out of them; or why it is no theme at all.
 */
function themeOf(text) {
  let document;
  try {
    document = JSON.parse(String(text).replace(/^﻿/, ''));
  } catch {
    return { usable: false, why: 'json' };
  }
  if (!isPlainObject(document)) return { usable: false, why: 'json' };
  // A theme that Columbina wrote says its version by the old name, and is read as one of Clavilux; it is written with the new.
  const versionKey = ['clavilux-theme', 'columbina-theme'].find((key) => Object.hasOwn(document, key));
  if (versionKey === undefined || document[versionKey] !== VERSION) return { usable: false, why: 'version' };
  const base = Object.hasOwn(document, 'base') ? document.base : undefined;
  if (!BASES.includes(base)) return { usable: false, why: 'base' };
  const name = nameOf(Object.hasOwn(document, 'name') ? document.name : undefined);
  if (name === null) return { usable: false, why: 'name' };
  const given = Object.hasOwn(document, 'colors') ? document.colors : {};
  if (!isPlainObject(given)) return { usable: false, why: 'colors' };
  const colors = {};
  const problems = [];
  for (const key of Object.keys(given)) {
    if (!Object.hasOwn(ALLOWED, key)) {
      problems.push({ key: shownKey(key), why: 'unknown' });
      continue;
    }
    const hex = hexOf(given[key]);
    if (hex === null) problems.push({ key, why: 'value' });
    else colors[key] = hex;
  }
  return { usable: true, name, base, colors: ordered(colors), problems: problems.slice(0, PROBLEMS_MOST) };
}
/** The colours of a theme in the order in which a theme has them. */
function ordered(colors) {
  return Object.fromEntries(TOKENS.filter((token) => Object.hasOwn(colors, token)).map((token) => [token, colors[token]]));
}

/**
 * A theme that the page hands over to be kept, as it is kept; refused whole where anything of it
 * is wrong, as the page makes none such.
 */
function checkedTheme(given) {
  if (!isPlainObject(given)) throw new Error('The theme is not one that can be kept.');
  const name = nameOf(given.name);
  if (name === null) throw new Error('A theme has a name of 1 to 60 characters.');
  if (!BASES.includes(given.base)) throw new Error('A theme is based on moonveil or moonwhite.');
  const colors = {};
  if (!isPlainObject(given.colors)) throw new Error('The colours of a theme are named one by one.');
  for (const key of Object.keys(given.colors)) {
    const hex = Object.hasOwn(ALLOWED, key) ? hexOf(given.colors[key]) : null;
    if (hex === null) throw new Error('A theme has its colours in hex under the names that a theme has.');
    colors[key] = hex;
  }
  return { name, base: given.base, colors: ordered(colors) };
}

/** The text of a theme as it is written to a file: always the same for the same theme. */
function textOf(theme) {
  return `${JSON.stringify({ 'clavilux-theme': VERSION, name: theme.name, base: theme.base, colors: ordered(theme.colors) }, null, 2)}\n`;
}

/** The path of the file of a theme, by its name, which can lead nowhere else. */
function fileOf(folder, id) {
  if (typeof id !== 'string' || !ID.test(id)) throw new Error('A theme is named by its file.');
  return path.join(folder, `${id}.json`);
}

/** Read a file as a theme, where it is a file and not too large; undefined where it is not there. */
function readThemeAt(file) {
  let details;
  try {
    details = lstatSync(file);
  } catch (error) {
    if (error?.code === 'ENOENT') return undefined;
    return { usable: false, why: 'unreadable' };
  }
  if (!details.isFile()) return { usable: false, why: 'unreadable' };
  if (details.size > FILE_MOST) return { usable: false, why: 'size' };
  let text;
  try {
    text = readFileSync(file, 'utf8');
  } catch {
    return { usable: false, why: 'unreadable' };
  }
  return themeOf(text);
}

/** The theme of a file of the folder, by its name; null where there is none. */
function readTheme(folder, id) {
  const found = readThemeAt(fileOf(folder, id));
  return found === undefined ? null : { id, ...found };
}

/** The base that a file of the folder names, even where it is no theme that can be used; null where it names none. */
function baseOf(folder, id) {
  try {
    const document = JSON.parse(readFileSync(fileOf(folder, id), 'utf8').replace(/^﻿/, ''));
    return isPlainObject(document) && BASES.includes(document.base) ? document.base : null;
  } catch {
    return null;
  }
}

/** The names of the files of the folder, as the system has them. None where there is no folder. */
function filesIn(folder) {
  try {
    return readdirSync(folder);
  } catch {
    return [];
  }
}

/** The themes of the folder, by the names of their files, each as it is read: at most 200. Any other file is left alone. */
function listThemes(folder) {
  const files = filesIn(folder);
  const invalid = files.filter(file => /\.json$/i.test(file) && !FILE.test(file)).sort();
  const ids = files.map((file) => FILE.exec(file)?.[1]).filter((id) => id !== undefined).sort();
  const usable = ids.slice(0, THEMES_MOST).map((id) => readTheme(folder, id)).filter((found) => found !== null);
  return usable.concat(invalid.slice(0, THEMES_MOST).map(id => ({ id, usable: false, why: 'filename' })));
}

/**
 * A name for the file of a new theme, from its name: its letters and digits of ASCII in small
 * letters and a hyphen for the rest, or `theme`; with -2, -3 and so on after it where the folder
 * has a file of that name, in whichever case it is written.
 */
function newId(folder, name) {
  const taken = new Set(filesIn(folder).map((file) => file.toLowerCase()));
  const made = String(name).toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 64).replace(/-+$/, '');
  const stem = made || 'theme';
  if (!taken.has(`${stem}.json`)) return stem;
  for (let number = 2; ; number += 1) {
    const end = `-${number}`;
    const id = `${stem.slice(0, 64 - end.length).replace(/-+$/, '')}${end}`;
    if (!taken.has(`${id}.json`)) return id;
  }
}

/** Write a theme to a file. It is written beside its place and moved there, so that nothing ever finds half of it. */
function writeThemeAt(file, theme) {
  const temporary = `${file}.tmp`;
  writeFileSync(temporary, textOf(theme), 'utf8');
  renameSync(temporary, file);
}

/** Keep a theme in the folder under a name, made where it is not there. */
function writeTheme(folder, id, theme) {
  const file = fileOf(folder, id);
  makeFolder(folder);
  writeThemeAt(file, theme);
  return file;
}

function makeFolder(folder) {
  mkdirSync(folder, { recursive: true });
}

/**
 * Be told once whatever changes in the folder has settled, for as long as it can be watched.
 * The answer stops it.
 */
function watchThemes(folder, changed, settleMs) {
  let timer = null;
  let watcher = null;
  const stop = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
    try { watcher?.close(); } catch { /* It has stopped. */ }
    watcher = null;
  };
  try {
    watcher = watch(folder, () => {
      if (timer !== null) clearTimeout(timer);
      timer = setTimeout(() => { timer = null; changed(); }, settleMs);
    });
    watcher.on?.('error', stop);
  } catch {
    watcher = null;
  }
  return { stop, watching: () => watcher !== null };
}

module.exports = {
  VERSION, BASES, TOKENS, FILE_MOST, THEMES_MOST, NAME_MOST,
  hexOf, themeOf, checkedTheme, textOf, fileOf, readThemeAt, readTheme, baseOf, listThemes, newId, writeThemeAt, writeTheme, makeFolder, watchThemes,
};

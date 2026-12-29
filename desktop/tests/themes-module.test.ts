/** The themes of the user's own, as the shell reads, checks and writes their files. */
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import themes from '../electron/themes.cjs';
import { themeTokens } from '../src/themes';

const folders: string[] = [];
afterEach(() => { for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true }); });
const scratch = () => {
  const folder = mkdtempSync(path.join(tmpdir(), 'clavilux-themes-'));
  folders.push(folder);
  return folder;
};
/** A text read as a theme, with whatever it holds. */
const themeOf = (text: string): any => themes.themeOf(text);
/** The text of a file of a theme, with whatever is given over what makes it one. */
const fileText = (given: Record<string, unknown> = {}) => JSON.stringify({
  'clavilux-theme': 1, name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f' }, ...given,
});

describe('a file of a theme', () => {
  it('names the colours that the page has, and no other', () => {
    expect(themes.TOKENS).toEqual([...themeTokens]);
  });

  it('is read as its name, its base and its colours, each in six or eight small digits', () => {
    const text = JSON.stringify({
      'clavilux-theme': 1, name: '  樱花 night  ', base: 'moonveil',
      colors: { 'ink-0': '#ABC', accent: '#D0567F', 'accent-wash': '#d0567f33' },
      more: 'what a later version may say',
    });
    expect(themeOf(text)).toEqual({
      usable: true, name: '樱花 night', base: 'moonveil',
      colors: { 'ink-0': '#aabbcc', accent: '#d0567f', 'accent-wash': '#d0567f33' }, problems: [],
    });
    // The mark of the order of bytes that some editors write first is no part of it.
    expect(themeOf(`﻿${fileText()}`).usable).toBe(true);
    // A theme that changes nothing is one.
    expect(themeOf(fileText({ colors: undefined }))).toMatchObject({ usable: true, colors: {} });
  });

  it('leaves out a colour that is not in hex, and says which it was', () => {
    const values = ['red', 'rgb(1 2 3)', '#12', '#1234567', 'url(x)', '#fff;}', '#ffff', ' #ffffff', 12, null, true, ['#ffffff'], { hex: '#ffffff' }];
    for (const value of values) {
      const read = themeOf(fileText({ colors: { accent: value, ok: '#00AA00' } }));
      expect(read, JSON.stringify(value)).toEqual({
        usable: true, name: 'Sakura', base: 'moonwhite', colors: { ok: '#00aa00' }, problems: [{ key: 'accent', why: 'value' }],
      });
    }
  });

  it('leaves out a name that a theme does not have, and one that every object has, and says which it was', () => {
    const text = '{"clavilux-theme": 1, "name": "x", "base": "moonveil", "colors": {"__proto__": "#000000", "constructor": "#000000", "glow": "#ffffff", "--accent": "#ffffff", "Accent": "#ffffff", "accent": "#123456"}}';
    const read = themeOf(text);
    expect(read.colors).toEqual({ accent: '#123456' });
    expect(Object.getPrototypeOf(read.colors)).toBe(Object.prototype);
    expect(read.problems).toEqual(['__proto__', 'constructor', 'glow', '--accent', 'Accent'].map(key => ({ key, why: 'unknown' })));
    // A name that is long is said short.
    const long = themeOf(fileText({ colors: { ['x'.repeat(500)]: '#ffffff' } }));
    expect(long.problems[0].key).toBe(`${'x'.repeat(64)}…`);
    // And no more than so many are said.
    const many = themeOf(fileText({ colors: Object.fromEntries(Array.from({ length: 80 }, (_, at) => [`x${at}`, '#fff'])) }));
    expect(many.problems).toHaveLength(50);
  });

  it.each([
    ['is no JSON', '{"clavilux-theme": 1, "name": "x"', 'json'],
    ['is JSON of no object', '["moonwhite"]', 'json'],
    ['is null', 'null', 'json'],
    ['has no version', JSON.stringify({ name: 'x', base: 'moonveil' }), 'version'],
    ['is of another version', fileText({ 'clavilux-theme': 2 }), 'version'],
    ['has its version as text', fileText({ 'clavilux-theme': '1' }), 'version'],
    ['has no base', fileText({ base: undefined }), 'base'],
    ['has a base that is no theme', fileText({ base: 'frostlight' }), 'base'],
    ['has a base that every object has', fileText({ base: 'constructor' }), 'base'],
    ['has no name', fileText({ name: undefined }), 'name'],
    ['has a name of blanks', fileText({ name: '   ' }), 'name'],
    ['has a name that is too long', fileText({ name: 'n'.repeat(61) }), 'name'],
    ['has a name that is no text', fileText({ name: 7 }), 'name'],
    ['has its colours as a list', fileText({ colors: ['#ffffff'] }), 'colors'],
    ['has its colours as text', fileText({ colors: '#ffffff' }), 'colors'],
  ])('cannot be used where it %s', (_what, text, why) => {
    expect(themeOf(text)).toEqual({ usable: false, why });
  });

  it('is read where Columbina wrote it, its version under the old name, and is written again with the new', () => {
    const old = JSON.stringify({ 'columbina-theme': 1, name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f' } });
    const read = themeOf(old);
    expect(read).toEqual({ usable: true, name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f' }, problems: [] });
    expect(themeOf(JSON.stringify({ 'columbina-theme': 2, name: 'Sakura', base: 'moonwhite' }))).toEqual({ usable: false, why: 'version' });
    // Under both names the new one counts.
    expect(themeOf(fileText({ 'columbina-theme': 1, 'clavilux-theme': 2 }))).toEqual({ usable: false, why: 'version' });
    expect(JSON.parse(themes.textOf(read))).toHaveProperty('clavilux-theme', 1);
    expect(themes.textOf(read)).not.toContain('columbina');
  });

  it('may have a name of 60 characters, counted as they are seen', () => {
    expect(themeOf(fileText({ name: '月'.repeat(60) })).usable).toBe(true);
    expect(themeOf(fileText({ name: '🌙'.repeat(60) })).usable).toBe(true);
    expect(themeOf(fileText({ name: '月'.repeat(61) }))).toEqual({ usable: false, why: 'name' });
  });

  it('is written the same way for the same theme, with nothing but what makes it one', () => {
    const written = themes.textOf({ name: 'Sakura', base: 'moonwhite', colors: { ok: '#00aa00', 'ink-0': '#fbf5f6' } });
    expect(written).toBe(`${JSON.stringify({ 'clavilux-theme': 1, name: 'Sakura', base: 'moonwhite', colors: { 'ink-0': '#fbf5f6', ok: '#00aa00' } }, null, 2)}\n`);
    expect(themeOf(written)).toEqual({ usable: true, name: 'Sakura', base: 'moonwhite', colors: { 'ink-0': '#fbf5f6', ok: '#00aa00' }, problems: [] });
  });
});

describe('a theme that the page hands over to be kept', () => {
  it('is kept as it is written, in six or eight small digits', () => {
    expect(themes.checkedTheme({ id: 'x', name: ' Sakura ', base: 'moonveil', colors: { accent: '#ABC' }, more: 1 }))
      .toEqual({ name: 'Sakura', base: 'moonveil', colors: { accent: '#aabbcc' } });
  });

  it('is refused whole where anything of it is wrong', () => {
    const good = { name: 'Sakura', base: 'moonveil', colors: { accent: '#d0567f' } };
    const wrong = [
      null, 'Sakura', [], { ...good, name: '' }, { ...good, name: 'n'.repeat(61) }, { ...good, base: 'frostlight' },
      { ...good, colors: null }, { ...good, colors: ['#ffffff'] }, { ...good, colors: { accent: 'red' } },
      { ...good, colors: { glow: '#ffffff' } }, { ...good, colors: { accent: '#fff;} body{' } },
      { ...good, colors: JSON.parse('{"__proto__": "#ffffff"}') }, { ...good, colors: { constructor: '#ffffff' } },
    ];
    for (const given of wrong) expect(() => themes.checkedTheme(given), JSON.stringify(given)).toThrow();
  });
});

describe('the folder of the themes', () => {
  it('lists every theme by the name of its file, as it is read, and leaves every other file alone', () => {
    const folder = scratch();
    writeFileSync(path.join(folder, 'sakura.json'), fileText());
    writeFileSync(path.join(folder, 'broken.json'), '{');
    writeFileSync(path.join(folder, 'old-2.json'), fileText({ 'clavilux-theme': 0 }));
    writeFileSync(path.join(folder, 'large.json'), fileText({ padding: 'x'.repeat(70 * 1024) }));
    // Names that a theme cannot have, and files of another kind.
    for (const file of ['Sakura2.json', 'with space.json', 'notes.txt', 'a.json.tmp', '.json', `${'a'.repeat(65)}.json`]) {
      writeFileSync(path.join(folder, file), fileText());
    }
    mkdirSync(path.join(folder, 'folder.json'));
    expect(themes.listThemes(folder)).toEqual([
      { id: 'broken', usable: false, why: 'json' },
      { id: 'folder', usable: false, why: 'unreadable' },
      { id: 'large', usable: false, why: 'size' },
      { id: 'old-2', usable: false, why: 'version' },
      { id: 'sakura', usable: true, name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f' }, problems: [] },
      ...['.json', 'Sakura2.json', `${'a'.repeat(65)}.json`, 'with space.json'].map(id => ({ id, usable: false, why: 'filename' })),
    ]);
    // A folder that is not there has no themes.
    expect(themes.listThemes(path.join(folder, 'nowhere'))).toEqual([]);
  });

  it('lists no more than 200 themes', () => {
    const folder = scratch();
    for (let at = 0; at < 205; at += 1) writeFileSync(path.join(folder, `t${String(at).padStart(3, '0')}.json`), fileText());
    const listed = themes.listThemes(folder);
    expect(listed).toHaveLength(200);
    expect(listed.at(-1)?.id).toBe('t199');
  });

  it('reads no link that stands in it for another file', () => {
    const folder = scratch();
    const elsewhere = path.join(scratch(), 'elsewhere.json');
    writeFileSync(elsewhere, fileText());
    try {
      symlinkSync(elsewhere, path.join(folder, 'linked.json'));
    } catch {
      return; // A system that makes no links for this user has none to read.
    }
    expect(themes.listThemes(folder)).toEqual([{ id: 'linked', usable: false, why: 'unreadable' }]);
  });

  it('names a file by the name of a theme, and never one that is there, in whatever case it is written', () => {
    const folder = scratch();
    expect(themes.newId(folder, 'Sakura Night!')).toBe('sakura-night');
    expect(themes.newId(folder, '  --Moon__Veil 2--  ')).toBe('moon-veil-2');
    expect(themes.newId(folder, '樱花')).toBe('theme');
    expect(themes.newId(folder, '桜 Sakura')).toBe('sakura');
    expect(themes.newId(folder, 'Café')).toBe('caf');
    expect(themes.newId(folder, 'a'.repeat(80))).toBe('a'.repeat(64));
    writeFileSync(path.join(folder, 'sakura.json'), '');
    writeFileSync(path.join(folder, 'Theme.json'), '');
    expect(themes.newId(folder, 'Sakura')).toBe('sakura-2');
    expect(themes.newId(folder, '樱花')).toBe('theme-2');
    writeFileSync(path.join(folder, 'sakura-2.json'), '');
    expect(themes.newId(folder, 'sakura')).toBe('sakura-3');
    writeFileSync(path.join(folder, `${'a'.repeat(64)}.json`), '');
    expect(themes.newId(folder, 'a'.repeat(80))).toBe(`${'a'.repeat(62)}-2`);
  });

  it('keeps a theme beside its place first, and leaves nothing beside it', () => {
    const folder = path.join(scratch(), 'themes');
    const file = themes.writeTheme(folder, 'sakura', { name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f' } });
    expect(file).toBe(path.join(folder, 'sakura.json'));
    expect(readFileSync(file, 'utf8')).toBe(themes.textOf({ name: 'Sakura', base: 'moonwhite', colors: { accent: '#d0567f' } }));
    expect(existsSync(`${file}.tmp`)).toBe(false);
    expect(themes.readTheme(folder, 'sakura')).toMatchObject({ id: 'sakura', usable: true, name: 'Sakura' });
    expect(themes.readTheme(folder, 'gone')).toBeNull();
  });

  it('reaches no file outside it', () => {
    const folder = scratch();
    for (const id of ['../sakura', '..', 'a/b', 'a\\b', 'Sakura', '', 'a'.repeat(65), 'a.json', 7, null, undefined, 'constructor/..']) {
      expect(() => themes.fileOf(folder, id), String(id)).toThrow('A theme is named by its file.');
    }
    expect(themes.fileOf(folder, 'sakura-2')).toBe(path.join(folder, 'sakura-2.json'));
  });

  it('says the base that a file names where it cannot be used otherwise', () => {
    const folder = scratch();
    writeFileSync(path.join(folder, 'old.json'), fileText({ 'clavilux-theme': 0 }));
    writeFileSync(path.join(folder, 'broken.json'), '{');
    expect(themes.baseOf(folder, 'old')).toBe('moonwhite');
    expect(themes.baseOf(folder, 'broken')).toBeNull();
    expect(themes.baseOf(folder, 'gone')).toBeNull();
  });
});

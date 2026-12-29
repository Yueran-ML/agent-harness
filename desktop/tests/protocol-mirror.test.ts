/**
 * That the TS mirror (`src/studio/engine.ts`) has what `engine/PROTOCOL.md` lists (plan of phase
 * 3, T17): every method is one that the page calls (`PageMethods`), or is called by the main
 * process of Electron, or is named below with why the desktop does not call it; every
 * notification has its params (`EngineNotifications`); and every operation that the engine may
 * tell in `done` is an `Op` that `applyOp` applies.
 */
import { readFileSync, readdirSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8');
const protocol = read('../../engine/PROTOCOL.md');
const mirror = read('../src/studio/engine.ts');
const electron = readdirSync(new URL('../electron/', import.meta.url))
  .filter(name => name.endsWith('.cjs') || name.endsWith('.mjs'))
  .map(name => read(`../electron/${name}`))
  .join('\n');

/** The cells of a row of a table of Markdown, a `\|` kept in its cell. */
function cells(line: string): string[] | null {
  const row = line.trim();
  if (!row.startsWith('|') || !row.endsWith('|')) return null;
  return row.slice(1, -1).split(/(?<!\\)\|/).map(cell => cell.trim());
}

/** The names in the first column of the tables whose header is `header`. */
function named(text: string, header: string[]): Set<string> {
  const names = new Set<string>();
  const lines = text.split('\n');
  for (let at = 0; at < lines.length; at++) {
    const head = cells(lines[at]);
    if (!head || head.length !== header.length || head.some((cell, i) => cell !== header[i])) continue;
    for (at += 2; at < lines.length && cells(lines[at]); at++) {
      for (const match of cells(lines[at])![0].matchAll(/`([^`]+)`/g)) names.add(match[1]);
    }
  }
  return names;
}

/** The keys of an interface of the mirror, written `'a.b': …` on lines of their own. */
function keysOf(name: string): Set<string> {
  const start = mirror.indexOf(`export interface ${name} {`);
  expect(start, name).toBeGreaterThan(-1);
  const body = mirror.slice(start, mirror.indexOf('\n}', start));
  return new Set([...body.matchAll(/^ {2}'([^']+)':/gm)].map(match => match[1]));
}

const methods = [...named(protocol, ['method', 'params', 'result'])].filter(name => !name.endsWith('.*'));
const notifications = named(protocol, ['method', 'params']);

/** Methods that the main process of Electron calls, never the page. */
const OF_THE_MAIN_PROCESS = [
  'hello', 'engine.yield', 'view.attach', 'media.import', 'media.import.cancel', 'still.import', 'still.export', 'grade.export_lut', 'render.start', 'render.files',
  // The export of photos, with a folder chosen in the dialog of the system, and the import and the export of a file of presets of
  // the Photo page, with a file chosen there: the page never names a folder or a file.
  'photo.export', 'photo_presets.import', 'photo_presets.export',
  // The Deliver page (plan of phase 5, T11): a job of the render queue is added or changed with the folder chosen in the dialog of
  // the system, and a file of render presets is read or written where that dialog says: the page never names a folder or a file.
  'render.queue.add', 'render.queue.change', 'render.presets.import', 'render.presets.export',
  // What a job would write, worked out beforehand: its settings name a path, which the main process puts together.
  'render.queue.name',
  // The exchange of a timeline with other editors: written where Save As says, and read from a file chosen in the dialog of the
  // system, which the page knows only by a word of the shell's.
  'timeline.export', 'timeline.import',
  // An AI model imported from a file chosen in the dialog of the system: the page never names the file.
  'ai.import',
  // What the screen of the window says of its extended dynamic range on macOS, which the main process reads with AppKit: the
  // engine runs none, and the page never sees the screen.
  'view.screen',
  // The sound that a voiceover made is read by the main process before it places it (electron/voice.cjs): the page never
  // sees the file.
  'media.inspect',
];

/** Methods that the desktop does not call, and why. */
const NOT_CALLED: Record<string, string> = {
  // A project in short and by pages, for a client that does not keep it whole: the page keeps the project (`project.get`).
  'project.summary': 'the overview of a large project that the agent (Python) tells',
  'timeline.clips': 'the pages of clips that the agent (Python) tells of a large project',
  'media.list': 'the pages of media that the agent (Python) tells of a large project',
  // Until the dialogs that exchange a timeline with other editors are built (plan of phase 5, T20): these name files too.
  'transport.frame_digest': 'a hook of the tests of the engine (`--test-hooks`)',
  'view.detach': 'the view goes with its window',
  // What the agent sees of photos: the page shows them itself, on the timeline monitor and in its filmstrip.
  'photo.look': "the agent's look at a photo",
  'photos.list': "the agent's list of photos",
};

describe('the TS mirror of the protocol', () => {
  it('reads the tables of PROTOCOL.md', () => {
    expect(methods).toContain('automation.punch');
    expect(methods).toContain('transport.scrub_audio');
    expect(methods).toEqual(expect.arrayContaining(['transport.loop', 'transport.play_range']));
    expect(methods).not.toContain('transport.*');
    // The preview of HDR Vivid, which the panel of the Deliver page calls.
    expect(methods).toContain('render.hdr.preview');
    expect(keysOf('PageMethods').has('render.hdr.preview')).toBe(true);
    // The switch of the sidecars of camera raw, which the settings call and the shell lets through.
    expect(methods).toContain('raw.configure');
    expect(keysOf('PageMethods').has('raw.configure')).toBe(true);
    expect(electron).toContain(`'raw.configure'`);
    // The bands of the render cache and a render of it asked for, which the timeline calls and the shell lets through.
    for (const method of ['cache.bands', 'cache.render', 'cache.cancel', 'background.pause', 'cache.status']) {
      expect(methods, method).toContain(method);
      expect(keysOf('PageMethods').has(method), method).toBe(true);
      expect(electron, method).toContain(`'${method}'`);
    }
    // What the file of a photo says of its lens, which the Lens section of the Photo tab calls and the shell lets through.
    expect(methods).toContain('photo.lens');
    expect(keysOf('PageMethods').has('photo.lens')).toBe(true);
    expect(electron).toContain(`'photo.lens'`);
    expect(notifications).toContain('cache.changed');
    expect(notifications).toContain('cache.progress');
    expect(notifications).toContain('automation.written');
    expect(cells('| `trim` | `edge:in\\|out` |')).toEqual(['`trim`', '`edge:in\\|out`']);
  });

  it('has the tools, selections, jobs, analyses and AI models of photos, which the Photo page calls and the shell lets through', () => {
    for (const method of [
      'photo.tool', 'photo.tool.set', 'photo.tool.action', 'photo.select', 'photo.selection.copy', 'photo.empty', 'photo.job',
      'photo.job.cancel', 'photo.analysis', 'photo.layer_thumbnails', 'ai.models', 'ai.configure', 'ai.remove', 'ai.verify',
    ]) {
      expect(methods, method).toContain(method);
      expect(keysOf('PageMethods').has(method), method).toBe(true);
      expect(electron, method).toContain(`'${method}'`);
    }
    for (const notification of ['photo.tool.state', 'photo.job.progress', 'photo.job.finished', 'ai.changed']) {
      expect(notifications, notification).toContain(notification);
      expect(keysOf('EngineNotifications').has(notification), notification).toBe(true);
    }
  });

  it('has the jobs, the cache, the transcripts, the subtitles, the scene cuts, the people, the beats and the sound of video AI, which the page calls and the shell lets through', () => {
    // Every method of the video AI round is the page's (spec of 2026-11-28 §19: each is asked by the page, by the agent as well but
    // for `people.face`): none is the agent's alone, so `NOT_CALLED` names none of them.
    for (const method of [
      'video.job', 'video.job.cancel', 'video.jobs', 'video.cache', 'video.cache.clear', 'video.series', 'media.transcript', 'transcript.edit',
      'transcript.export', 'transcript.import', 'timeline.transcript', 'timeline.text_edit', 'subtitles.import', 'subtitles.export',
      'scene.probabilities', 'scene.add_to_pool', 'people.list', 'people.face', 'people.assign', 'people.reset', 'smart_bins.members',
      'media.beats', 'video.nr_analyze', 'face.detect', 'sound.dialogue_profile', 'sound.match_dialogue',
    ]) {
      expect(methods, method).toContain(method);
      expect(keysOf('PageMethods').has(method), method).toBe(true);
      expect(electron, method).toContain(`'${method}'`);
      expect(method in NOT_CALLED, method).toBe(false);
    }
    for (const notification of ['video.job.progress', 'video.job.finished']) {
      expect(notifications, notification).toContain(notification);
      expect(keysOf('EngineNotifications').has(notification), notification).toBe(true);
    }
  });

  it('has every method that the protocol lists, or says why the page does not call it', () => {
    const page = keysOf('PageMethods');
    const left = methods.filter(method => !page.has(method) && !OF_THE_MAIN_PROCESS.includes(method) && !(method in NOT_CALLED));
    expect(left).toEqual([]);
    for (const method of OF_THE_MAIN_PROCESS) {
      expect(methods, method).toContain(method);
      expect(electron, method).toContain(`'${method}'`);
      expect(page.has(method), method).toBe(false);
    }
    for (const method of Object.keys(NOT_CALLED)) {
      expect(methods, method).toContain(method);
      expect(page.has(method) || electron.includes(`'${method}'`), method).toBe(false);
    }
  });

  it('calls no method that the protocol does not list', () => {
    expect([...keysOf('PageMethods')].filter(method => !methods.includes(method))).toEqual([]);
    const whitelist = read('../electron/main.cjs').match(/^const PAGE_METHODS = new Set\(\[([\s\S]*?)^\]\);/m)?.[1] ?? '';
    const allowed = [...whitelist.replace(/^\s*\/\/.*$/gm, '').matchAll(/'([^']+)'/g)].map(match => match[1]);
    expect([...new Set(allowed)].sort()).toEqual([...keysOf('PageMethods')].sort());
  });

  it('has the params of every notification, and of none that is not one', () => {
    expect([...keysOf('EngineNotifications')].sort()).toEqual([...notifications].sort());
  });

  it('applies every operation of the protocol', () => {
    const ops = new Set([
      ...named(protocol, ['op', 'fields']),
      ...named(protocol, ['op', 'fields', 'inverse']),
    ]);
    expect(ops).toContain('set_media_streams');
    const union = new Set([...mirror.matchAll(/\{ op: '([a-z_]+)'/g)].map(match => match[1]));
    const applied = new Set([...mirror.matchAll(/case '([a-z_]+)':/g)].map(match => match[1]));
    expect([...ops].filter(op => !union.has(op))).toEqual([]);
    expect([...ops].filter(op => !applied.has(op))).toEqual([]);
    expect([...union].filter(op => !ops.has(op))).toEqual([]);
  });
});

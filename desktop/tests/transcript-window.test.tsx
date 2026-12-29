// @vitest-environment jsdom
/**
 * The Transcription window (spec of 2026-11-28 §17.6; Reference Manual 20, pp. 848–862): what it shows of a media's transcript and
 * of a timeline's words, the In and Out that words chosen set, the changes it sends (`transcript.edit`, `timeline.text_edit`,
 * `transcript.import`, `transcript.export`), Search and Replace across the clips of its Clips panel, the clips of a timeline whose
 * transcription is pending, and the pure rules it is worked out by (rows, Search as the engine's Replace finds, frames and marks,
 * the subclip kept of the shots made). The engine is a fake that answers each method as the spec says it does. None of these has
 * been run yet.
 *
 * Bounds guessed: none (every number that a test expects is one that it gave, or worked out from it as the spec says).
 */
import { readFileSync } from 'node:fs';
import { act, cleanup, configure, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AiContext } from '../src/studio/ai/context';
import type { Clip, ClipTrack, EngineEvent, Media, Project } from '../src/studio/engine';
import { floatingCovers } from '../src/studio/floating';
import { subclipCuts, subclipOf, subclipOps } from '../src/studio/transcript/edits';
import { transcriptMarks } from '../src/studio/transcript/marks';
import {
  found, frameCount, frameOfWord, mediaMarks, mediaRows, mediaSpan, mediaWords, paragraphOf, PARAGRAPH_PAUSE_US, runsOf, textEditWords,
  timelineRows, timelineWords, type Shown,
} from '../src/studio/transcript/model';
import { TranscriptWindow } from '../src/studio/transcript/TranscriptWindow';
import { transcribingOf } from '../src/studio/transcript/useTranscript';
import type { TimelineWord } from '../src/studio/videoAiEngine';
import type { Transcript, Word } from '../src/studio/videoAiModel';
import { composing } from './composing';
import { likeABrowser } from './mounted';
import { clip, media as interview, timeline } from './timeline-fixture';

// The studio marks what its tests find with `data-test`, as the other tests read it.
configure({ testIdAttribute: 'data-test' });

beforeEach(() => { likeABrowser(); localStorage.clear(); transcriptMarks.set(null); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); });
const settle = () => act(async () => { for (let turn = 0; turn < 24; turn++) await Promise.resolve(); });

// --- Two transcribed media, one that is not, and a timeline of them. The media are at 25 frames a second: a frame is 40 000 µs.

const word = (text: string, start: number, end: number, more: Partial<Word> = {}): Word => ({ start_us: start, end_us: end, text, ...more });
const IDENTITY = { talk: 'a'.repeat(64), other: 'b'.repeat(64), fresh: 'c'.repeat(64) };
const DIGEST = { talk: '1'.repeat(64), other: '2'.repeat(64) };
const ENGINE = 'qwen3_asr_06b/1+qwen3_aligner_06b/1';

/** "Hello world. (...) Again here.": two sentences, the first of Ann and the second of a speaker not named, a silence between. */
const talkWords: Transcript = {
  version: 1, kind: 'transcript', media: IDENTITY.talk, language: 'en', engine: ENGINE,
  words: [
    word('Hello', 0, 400_000, { speaker: 'sp-ann' }),
    word('world.', 400_000, 800_000, { speaker: 'sp-ann' }),
    word('', 800_000, 1_600_000, { silence: true }),
    word('Again', 1_600_000, 2_000_000, { speaker: 'sp-two' }),
    word('here.', 2_000_000, 2_400_000, { speaker: 'sp-two' }),
  ],
  sentences: [[0, 3], [3, 5]],
};
/** "Hello there.", one sentence. */
const otherWords: Transcript = {
  version: 1, kind: 'transcript', media: IDENTITY.other, language: 'en', engine: ENGINE,
  words: [word('Hello', 0, 300_000), word('there.', 300_000, 700_000)],
  sentences: [[0, 2]],
};
const reference = (digest: string, of: string) => ({ digest, language: 'en', engine: ENGINE, of });
const talk: Media = { ...interview, id: 'm1', identity: { ...interview.identity, digest: IDENTITY.talk }, ai: { transcript: reference(DIGEST.talk, IDENTITY.talk) } };
const other: Media = {
  ...interview, id: 'm2', name: 'Other.mov', identity: { ...interview.identity, digest: IDENTITY.other }, ai: { transcript: reference(DIGEST.other, IDENTITY.other) },
};
const fresh: Media = { ...interview, id: 'm3', name: 'Fresh', identity: { ...interview.identity, digest: IDENTITY.fresh } };

const of = (id: string, media: string, start: number): Clip => clip(id, start, 100, { source: { kind: 'media', media, in: { ticks: 0, scale: 25 } } });
const sound = (clips: Clip[]): ClipTrack => ({ id: 'a1', kind: 'audio', name: 'A1', enabled: true, locked: false, clips, transitions: [] });
const main = { ...timeline(), tracks: [sound([of('c1', 'm1', 0), of('c2', 'm3', 100)])] };
const project: Project = {
  schema: 6, next_id: 10, bins: [], groups: [], media: [talk, other, fresh], timelines: [main],
  ai: { speakers: [{ id: 'sp-ann', name: 'Ann' }, { id: 'sp-two' }] },
};

/** What `timeline.transcript` answers of the timeline: the words of clip c1 (media m1) in frames, and clip c2 pending. */
const timelineAnswer: { revision: number; words: TimelineWord[]; pending: string[] } = {
  revision: 7,
  words: [
    { clip: 'c1', track: 'a1', media: 'm1', word: 0, from: 0, to: 10, text: 'Hello', speaker: 'sp-ann' },
    { clip: 'c1', track: 'a1', media: 'm1', word: 1, from: 10, to: 20, text: 'world.', speaker: 'sp-ann' },
    { clip: 'c1', track: 'a1', media: 'm1', word: 2, from: 20, to: 40, text: '', silence: true },
    { clip: 'c1', track: 'a1', media: 'm1', word: 3, from: 40, to: 50, text: 'Again', speaker: 'sp-two' },
    { clip: 'c1', track: 'a1', media: 'm1', word: 4, from: 50, to: 60, text: 'here.', speaker: 'sp-two' },
  ],
  pending: ['c2'],
};

const SRT = '1\n00:00:00,000 --> 00:00:00,800\nHello world.\n';
const listing = {
  runtime: { available: true, device: 'cpu', wanted: 'cpu', loaded: null, cpu: null, gpu: { installed: false, version: null }, memory: { models: 0 } },
  runtimes: [],
  models: ['silero_vad', 'qwen3_asr_06b', 'qwen3_aligner_06b'].map(id => ({
    id, version: '1', title: id, purpose: [], licence: 'MIT', source: '', memory: 0, files: [], state: 'installed', loaded: false,
  })),
};

/** The window over a fake engine, of `subject`, with what each part of it was asked. */
function windowOf(subject: { media: string[] } | { timeline: string }) {
  const listeners: ((event: EngineEvent) => void)[] = [];
  const refusals = new Set<string>();
  const call = vi.fn(async (method: string, params?: Record<string, unknown>, _context?: unknown) => {
    const asked = params ?? {};
    if (refusals.has(method)) return { ok: false, error: { code: -32001, message: 'Stale', data: { reason: 'stale_revision' } } };
    if (method === 'media.transcript') {
      const id = String(asked.media);
      if (id === 'm1') return { ok: true, result: { media: id, transcript: talkWords, digest: DIGEST.talk } };
      if (id === 'm2') return { ok: true, result: { media: id, transcript: otherWords, digest: DIGEST.other } };
      return { ok: true, result: { media: id, transcript: null } };
    }
    if (method === 'timeline.transcript') return { ok: true, result: timelineAnswer };
    if (method === 'transcript.edit' || method === 'transcript.import') return { ok: true, result: { revision: 8, digest: '3'.repeat(64) } };
    if (method === 'timeline.text_edit') return { ok: true, result: { revision: 8, removed: 10 } };
    if (method === 'transcript.export') return { ok: true, result: { text: SRT } };
    if (method === 'transaction.apply') return { ok: true, result: { revision: 8, done: [], next_id: 10, names: {}, clamped: [] } };
    if (method === 'scene.add_to_pool') return { ok: true, result: { revision: 8, added: ['m8'] } };
    if (method === 'transport.state' || method === 'transport.load') {
      return { ok: true, result: { monitor: asked.monitor, media: null, timeline: null, frame: null, playing: false, speed: 0 } };
    }
    if (method === 'ai.models') return { ok: true, result: listing };
    if (method === 'media.thumbnail') return { ok: true, result: { width: 160, height: 90, png: '' } };
    return { ok: true, result: {} };
  });
  const chooseTextFile = vi.fn(async (_asked: { language: string; kind: string }) => ({ ok: true, result: { name: 'talk.srt', text: SRT } }));
  const saveTextFile = vi.fn(async (_asked: { language: string; kind: string; name: string; text: string }) => ({ ok: true, result: { path: 'C:/out/Interview.srt' } }));
  const bridge = {
    call,
    onEvent: (listener: (event: EngineEvent) => void) => {
      listeners.push(listener);
      return () => { listeners.splice(listeners.indexOf(listener), 1); };
    },
    chooseTextFile,
    saveTextFile,
  };
  const jobs = { jobs: [], ask: vi.fn(async () => 'vj1'), cancel: vi.fn(), dismiss: vi.fn(), of: () => [], onFinished: () => () => {} };
  const openWindow = vi.fn();
  const openSettings = vi.fn();
  const ctx = { bridge, session: 1, revision: 5, project, onProblem: vi.fn(), openWindow, openSettings, jobs } as unknown as AiContext;
  const onClose = vi.fn();
  render(<TranscriptWindow ctx={ctx} onClose={onClose} subject={subject} />);
  /** The params of every call of `method`, in their order. */
  const sent = (method: string) => call.mock.calls.filter(([name]) => name === method).map(([, params]) => params);
  return { call, sent, refusals, chooseTextFile, saveTextFile, jobs, openWindow, openSettings, onClose };
}

const words = () => screen.getAllByTestId('transcript-word');
/** The word of the window at place `at`, as the window numbers the words that it lists. */
const wordAtPlace = (at: number) => {
  const found = words().find(each => each.dataset.at === String(at));
  if (found === undefined) throw new Error(`no word ${at}`);
  return found;
};
const doubleClick = (at: number) => fireEvent.mouseDown(wordAtPlace(at), { button: 0, detail: 2 });

describe('the Transcription window of media', () => {
  it('lists the sentences by speaker with their timecodes and names, and the silence as (...)', async () => {
    windowOf({ media: ['m1'] });
    await settle();
    const rows = screen.getAllByTestId('transcript-row');
    expect(rows).toHaveLength(2);
    expect(rows[0].textContent).toContain('Ann');
    expect(rows[0].textContent).toContain('Hello world. (...)');
    expect(rows[0].textContent).toContain('00:00:00:00');
    // A speaker of no name is shown as "Speaker" and its place among the speakers of the project.
    expect(rows[1].textContent).toContain('Speaker 2');
    expect(rows[1].textContent).toContain('00:00:01:15');
  });

  it('sets the In before the first word chosen and the Out after the last, on whole frames of the media', async () => {
    const { sent } = windowOf({ media: ['m1'] });
    await settle();
    // A double click chooses "world.", 0.4 s to 0.8 s: frames 10 to 20 at 25 frames a second.
    doubleClick(1);
    await settle();
    expect(sent('transaction.apply').at(-1)).toEqual(expect.objectContaining({
      ops: [{ op: 'set_media', id: 'm1', mark_in: { ticks: 10, scale: 25 }, mark_out: { ticks: 20, scale: 25 } }],
    }));
    // A drag from "Hello" to "Again" chooses the range, its Out after the end of "Again" (2.0 s, frame 50).
    fireEvent.mouseDown(wordAtPlace(0), { button: 0, detail: 1 });
    fireEvent.mouseOver(wordAtPlace(3), { buttons: 1 });
    fireEvent.mouseUp(window);
    await settle();
    expect(sent('transaction.apply').at(-1)).toEqual(expect.objectContaining({
      ops: [{ op: 'set_media', id: 'm1', mark_in: { ticks: 0, scale: 25 }, mark_out: { ticks: 50, scale: 25 } }],
    }));
  });

  it('sends the source monitor to the last frame of a word clicked, and X chooses its sentence', async () => {
    const { sent } = windowOf({ media: ['m1'] });
    await settle();
    // "Again" lasts from 1.6 s to 2.0 s: its last frame is frame 49.
    fireEvent.mouseDown(wordAtPlace(3), { button: 0, detail: 1 });
    fireEvent.mouseUp(window);
    await settle();
    expect(sent('transport.load')).toContainEqual({ monitor: 'source', media: 'm1' });
    expect(sent('transport.seek')).toContainEqual({ monitor: 'source', frame: 49 });
    fireEvent.keyDown(screen.getByTestId('transcript-text'), { key: 'x' });
    await settle();
    expect(sent('transaction.apply').at(-1)).toEqual(expect.objectContaining({
      ops: [{ op: 'set_media', id: 'm1', mark_in: { ticks: 40, scale: 25 }, mark_out: { ticks: 60, scale: 25 } }],
    }));
  });

  it('strikes the words chosen out by transcript.edit when Delete is chosen in the right-click menu', async () => {
    const { sent } = windowOf({ media: ['m1'] });
    await settle();
    doubleClick(1);
    fireEvent.contextMenu(wordAtPlace(1), { clientX: 20, clientY: 20 });
    fireEvent.click(screen.getByTestId('menu-delete'));
    await settle();
    expect(sent('transcript.edit')).toEqual([expect.objectContaining({ media: 'm1', changes: [{ kind: 'delete', from: 1, to: 2 }] })]);
  });

  it('gives words chosen a speaker of the project by Assign To', async () => {
    const { sent } = windowOf({ media: ['m1'] });
    await settle();
    doubleClick(3);
    fireEvent.contextMenu(wordAtPlace(3), { clientX: 20, clientY: 20 });
    fireEvent.click(screen.getByTestId('menu-assign'));
    fireEvent.click(await screen.findByTestId('menu-speaker-sp-ann'));
    await settle();
    expect(sent('transcript.edit')).toEqual([
      expect.objectContaining({ media: 'm1', changes: [{ kind: 'speaker', from: 3, to: 4, speaker: 'sp-ann' }] }),
    ]);
  });

  it('strikes every silence out of the transcript by Remove Silent Portions', async () => {
    const { sent } = windowOf({ media: ['m1'] });
    await settle();
    fireEvent.click(screen.getByTestId('transcript-remove-silences'));
    await settle();
    expect(sent('transcript.edit')).toEqual([expect.objectContaining({ media: 'm1', changes: [{ kind: 'delete', from: 2, to: 3 }] })]);
  });

  it('imports a file of subtitles chosen in the dialog of the system as the transcript of the clip shown', async () => {
    const { sent, chooseTextFile } = windowOf({ media: ['m1'] });
    await settle();
    fireEvent.click(screen.getByTestId('transcript-options'));
    fireEvent.click(screen.getByTestId('menu-import-subtitles'));
    await settle();
    expect(chooseTextFile).toHaveBeenCalledWith(expect.objectContaining({ kind: 'subtitles' }));
    expect(sent('transcript.import')).toEqual([expect.objectContaining({ media: 'm1', text: SRT, name: 'talk.srt' })]);
  });

  it('exports the transcript as SRT by the settings of the dialog and saves the text through the shell', async () => {
    const { sent, saveTextFile } = windowOf({ media: ['m1'] });
    await settle();
    fireEvent.click(screen.getByTestId('transcript-options'));
    fireEvent.click(screen.getByTestId('menu-export-subtitles'));
    fireEvent.change(screen.getByTestId('transcript-max-line'), { target: { value: '42' } });
    fireEvent.blur(screen.getByTestId('transcript-max-line'));
    fireEvent.change(screen.getByTestId('transcript-lines'), { target: { value: '2' } });
    fireEvent.click(screen.getByTestId('transcript-export-run'));
    await settle();
    expect(sent('transcript.export')).toEqual([{ media: 'm1', format: 'srt', max_line: 42, lines: 2, gap_frames: 0 }]);
    expect(saveTextFile).toHaveBeenCalledWith(expect.objectContaining({ kind: 'subtitles', name: 'Interview.srt', text: SRT }));
  });

  it('exports the text of the transcript with speakers and timecodes as a .txt file', async () => {
    const { sent, saveTextFile } = windowOf({ media: ['m1'] });
    await settle();
    fireEvent.click(screen.getByTestId('transcript-export-text'));
    await settle();
    expect(sent('transcript.export')).toEqual([{ media: 'm1', format: 'text', speakers: true, speaker_label: 'Speaker', timecodes: true }]);
    expect(saveTextFile).toHaveBeenCalledWith(expect.objectContaining({ kind: 'transcript', name: 'Interview.txt' }));
  });

  it('says that a clip has no transcript yet and asks its transcription', async () => {
    const { jobs } = windowOf({ media: ['m3'] });
    await settle();
    expect(screen.getByTestId('transcript-not-transcribed').textContent).toContain('This clip has no transcript yet.');
    fireEvent.click(screen.getByTestId('transcript-transcribe'));
    expect(jobs.ask).toHaveBeenCalledWith({ kind: 'transcribe', media: 'm3', again: false });
  });

  it('makes a subclip of the words chosen by the shots of the media, keeping the shot of the words under the name given', async () => {
    const { sent } = windowOf({ media: ['m1'] });
    await settle();
    doubleClick(1);
    fireEvent.click(screen.getByTestId('transcript-subclip'));
    fireEvent.change(screen.getByTestId('transcript-subclip-name'), { target: { value: 'World' } });
    fireEvent.click(screen.getByTestId('transcript-subclip-create'));
    await settle();
    // The engine keeps just the selected shot in one edit. No temporary siblings are removed afterwards.
    expect(sent('scene.add_to_pool')).toEqual([{ media: 'm1', cuts: [10, 20], revision: 8, subclip: { from: 10, name: 'World' } }]);
    expect(sent('transaction.apply')).toEqual([expect.objectContaining({
      ops: [{ op: 'set_media', id: 'm1', mark_in: { ticks: 10, scale: 25 }, mark_out: { ticks: 20, scale: 25 } }],
    })]);
  });
});

describe('Search and Replace', () => {
  it('finds words across every clip of the Clips panel, and Replace changes them in each media found in', async () => {
    const { sent } = windowOf({ media: ['m1', 'm2'] });
    await settle();
    expect(screen.getAllByTestId('transcript-clip')).toHaveLength(2);
    fireEvent.click(screen.getByTestId('transcript-search-open'));
    fireEvent.change(screen.getByTestId('transcript-find'), { target: { value: 'Hello' } });
    expect(screen.getByTestId('transcript-matches').textContent).toBe('1/2');
    expect(screen.getAllByTestId('transcript-clip-count').map(each => each.textContent)).toEqual(['1', '1']);
    // The next match is in the other clip, which the window then shows.
    fireEvent.click(screen.getByTestId('transcript-next'));
    expect(screen.getByTestId('transcript-subject').textContent).toBe('Other.mov');
    fireEvent.change(screen.getByTestId('transcript-replacement'), { target: { value: 'Hi' } });
    const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true);
    fireEvent.click(screen.getByTestId('transcript-replace'));
    await settle();
    expect(sent('transcript.edit')).toEqual([]);
    expect(confirm).toHaveBeenCalledWith(expect.stringContaining('Other.mov'));
    fireEvent.click(screen.getByTestId('transcript-replace'));
    await settle();
    const change = { kind: 'replace', find: 'Hello', with: 'Hi', whole: false };
    expect(sent('transcript.edit')).toEqual([
      expect.objectContaining({ media: 'm1', changes: [change] }), expect.objectContaining({ media: 'm2', changes: [change] }),
    ]);
  });
});

describe('the window in the studio', () => {
  it('floats over the left of the page above its tabs, taking no room of the page', () => {
    const css = readFileSync('src/studio/transcript/transcript.css', 'utf8');
    const rule = /^\.transcript \{([^}]*)\}/m.exec(css)?.[1] ?? '';
    expect(rule).toContain('position: absolute;');
    expect(rule).toMatch(/left: var\(--s2\);/);
    expect(rule).toMatch(/bottom: 44px;/);
    expect(rule).not.toMatch(/height: 100%/);
  });

  it('closes by Escape, unless the search or a menu of it takes the key first', async () => {
    const { onClose } = windowOf({ media: ['m1'] });
    await settle();
    fireEvent.click(screen.getByTestId('transcript-search-open'));
    fireEvent.keyDown(screen.getByTestId('transcript-find'), { key: 'Escape' });
    expect(screen.queryByTestId('transcript-search')).toBeNull();
    expect(onClose).not.toHaveBeenCalled();
    // A menu open: Escape on it closes the menu only.
    fireEvent.click(screen.getByTestId('transcript-options'));
    expect(screen.getByRole('menu')).toBeTruthy();
    fireEvent.keyDown(screen.getAllByRole('menuitem')[0], { key: 'Escape' });
    expect(screen.queryByRole('menu')).toBeNull();
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.keyDown(screen.getByTestId('transcript-window'), { key: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('keeps the search and itself open while an input method takes Escape in the field of the replacement', async () => {
    const { onClose } = windowOf({ media: ['m1'] });
    await settle();
    fireEvent.click(screen.getByTestId('transcript-search-open'));
    const replacement = () => screen.queryByTestId('transcript-replacement') as HTMLInputElement | null;
    fireEvent.change(replacement()!, { target: { value: 'こんにちは' } });
    fireEvent.keyDown(replacement()!, composing('Escape'));
    expect(replacement()?.value).toBe('こんにちは');
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.keyDown(replacement()!, { key: 'Escape' });
    expect(screen.queryByTestId('transcript-search')).toBeNull();
    expect(onClose).not.toHaveBeenCalled();
  });

  it('says where it lies, so that the view the engine draws of a viewer under it is hidden, and lies nowhere once it is gone', async () => {
    const box = { left: 8, top: 8, right: 448, bottom: 600 };
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      const at = this.dataset.test === 'transcript-window' ? box : { left: 0, top: 0, right: 0, bottom: 0 };
      return { ...at, x: at.left, y: at.top, width: at.right - at.left, height: at.bottom - at.top, toJSON() {} } as DOMRect;
    });
    windowOf({ media: ['m1'] });
    await settle();
    expect(floatingCovers({ left: 400, top: 40, right: 900, bottom: 400 })).toBe(true);
    expect(floatingCovers({ left: 460, top: 40, right: 900, bottom: 400 })).toBe(false);
    cleanup();
    expect(floatingCovers({ left: 400, top: 40, right: 900, bottom: 400 })).toBe(false);
  });
});

describe('the Transcription window of a timeline', () => {
  it('shows a clip that is not transcribed as Transcription Pending, after the words before it', async () => {
    windowOf({ timeline: 't1' });
    await settle();
    const pending = screen.getByTestId('transcript-pending');
    expect(pending.textContent).toContain('Transcription Pending');
    expect(pending.textContent).toContain('Fresh');
    expect(pending.dataset.clip).toBe('c2');
  });

  it('sets the marks of the timeline to the words chosen', async () => {
    windowOf({ timeline: 't1' });
    await settle();
    doubleClick(3);
    expect(transcriptMarks.get()).toEqual({ timeline: 't1', in: 40, out: 50 });
  });

  it('cuts the words chosen out of the timeline by timeline.text_edit, at the revision they were read at', async () => {
    const { sent } = windowOf({ timeline: 't1' });
    await settle();
    doubleClick(1);
    fireEvent.click(screen.getByTestId('transcript-cut'));
    await settle();
    expect(sent('timeline.text_edit')).toEqual([{ timeline: 't1', words: [{ clip: 'c1', first: 1, last: 1 }], action: 'delete', revision: 7 }]);
  });

  it('cuts every silence out of the timeline by Remove Silent Portions', async () => {
    const { sent } = windowOf({ timeline: 't1' });
    await settle();
    fireEvent.click(screen.getByTestId('transcript-remove-silences'));
    await settle();
    expect(sent('timeline.text_edit')).toEqual([{ timeline: 't1', words: [{ clip: 'c1', first: 2, last: 2 }], action: 'delete', revision: 7 }]);
  });

  it('transcribes the media of the clips that are pending', async () => {
    const { jobs } = windowOf({ timeline: 't1' });
    await settle();
    fireEvent.click(screen.getByTestId('transcript-options'));
    fireEvent.click(screen.getByTestId('menu-transcribe-missing'));
    expect(jobs.ask).toHaveBeenCalledWith({ kind: 'transcribe', media: 'm3' });
  });
});

// --- The rules that the window is worked out by.

const shown = (texts: readonly string[], more: Partial<Shown> = {}): Shown[] => texts.map((text, at) => ({
  text, joined: false, silence: text === '', deleted: false, speaker: null, media: 'm1', word: at, clip: null, from: at * 10, to: at * 10 + 10, ...more,
}));

describe('the rules of the window', () => {
  it('break a sentence into rows where its speaker changes, a silence going with the words before it', () => {
    const listed = mediaWords('m1', talkWords);
    expect(mediaRows(listed, talkWords.sentences).map(row => [row.first, row.end, row.speaker])).toEqual([[0, 3, 'sp-ann'], [3, 5, 'sp-two']]);
    const mixed = mediaWords('m1', { words: [word('One', 0, 1, { speaker: 'a' }), word('two', 1, 2, { speaker: 'b' })] });
    expect(mediaRows(mixed, [[0, 2]]).map(row => [row.first, row.end, row.speaker])).toEqual([[0, 1, 'a'], [1, 2, 'b']]);
  });

  it('put a clip that is pending before the first row that begins at or after it', () => {
    const listed = timelineWords(timelineAnswer.words);
    // The rows begin at frames 0 ("Hello world.") and 20 (the silence, "Again here.").
    expect(timelineRows(listed, [{ clip: 'c2', at: 15 }]).map(row => row.kind)).toEqual(['words', 'pending', 'words']);
    expect(timelineRows(listed, [{ clip: 'c2', at: 100 }]).map(row => row.kind)).toEqual(['words', 'words', 'pending']);
  });

  it('find what the engine replaces: never across a deleted word or a silence, as a full word beside punctuation, whatever the case', () => {
    const listed = shown(['big', 'red', 'fox.']);
    expect(found(listed, 'red fox', 'contains')).toEqual([{ first: 1, last: 2 }]);
    expect(found(listed, 'fox', 'word')).toEqual([{ first: 2, last: 2 }]);
    expect(found(listed, 'fo', 'word')).toEqual([]);
    expect(found(listed, 'RED', 'contains')).toEqual([{ first: 1, last: 1 }]);
    expect(found(listed, '  red ', 'contains')).toEqual([{ first: 1, last: 1 }]);
    const struck = listed.map((each, at) => (at === 1 ? { ...each, deleted: true } : each));
    expect(found(struck, 'big red', 'contains')).toEqual([]);
    // Two finds in one word are one match.
    expect(found(shown(['banana']), 'a', 'contains')).toEqual([{ first: 0, last: 0 }]);
  });

  it('find words of a timeline within one clip only', () => {
    const listed = [...shown(['ask'], { clip: 'c1' }), ...shown(['me'], { clip: 'c2', media: 'm2' })];
    expect(found(listed, 'ask me', 'contains')).toEqual([]);
  });

  it('send the playhead to the last frame that begins within a word, or to the frame of a word shorter than a frame', () => {
    const rate = { num: 25, den: 1 };
    expect(frameOfWord({ from: 1_600_000, to: 2_000_000 }, rate)).toBe(49);
    expect(frameOfWord({ from: 1_605_000, to: 1_610_000 }, rate)).toBe(40);
    expect(frameOfWord({ from: 40, to: 50 }, null)).toBe(49);
  });

  it('mark media from the frame its first word begins in to the frame after its last ends in, no later than its end', () => {
    const listed = mediaWords('m1', talkWords);
    const rate = { num: 25, den: 1 };
    expect(mediaMarks(talk, mediaSpan(listed, { first: 1, last: 1 }, rate), rate)).toEqual({ mark_in: { ticks: 10, scale: 25 }, mark_out: { ticks: 20, scale: 25 } });
    const short: Media = { ...talk, facts: { ...talk.facts, duration: { ticks: 15, scale: 25 } } };
    expect(mediaMarks(short, { from: 10, to: 20 }, rate).mark_out).toEqual({ ticks: 15, scale: 25 });
  });

  it('take a paragraph as the rows of one speaker with no long silence between', () => {
    const listed = mediaWords('m1', talkWords);
    const rows = mediaRows(listed, talkWords.sentences);
    expect(paragraphOf(rows, listed, 0, PARAGRAPH_PAUSE_US)).toEqual({ first: 0, last: 2 });
  });

  it('send changes as runs of the words of each media, and cuts as runs of each clip', () => {
    const listed = shown(['a', 'b', 'c', 'd']);
    expect(runsOf(listed, [0, 1, 3])).toEqual(new Map([['m1', [[0, 2], [3, 4]]]]));
    const played = timelineWords(timelineAnswer.words);
    expect(textEditWords(played, [0, 1, 3])).toEqual([{ clip: 'c1', first: 0, last: 1 }, { clip: 'c1', first: 3, last: 3 }]);
  });

  it('cut a subclip only within its media, as the engine refuses a cut at the first frame or at the end', () => {
    expect(subclipCuts({ from: 10, to: 20 }, 100)).toEqual([10, 20]);
    expect(subclipCuts({ from: 0, to: 20 }, 100)).toEqual([20]);
    expect(subclipCuts({ from: 10, to: 100 }, 100)).toEqual([10]);
    expect(subclipCuts({ from: 0, to: 100 }, 100)).toEqual([]);
  });

  it('count the frames of media as the engine does: those that begin before its end', () => {
    const rate = { num: 25, den: 1 };
    expect(frameCount(talk, rate)).toBe(100_000);
    expect(frameCount({ ...talk, facts: { ...talk.facts, duration: { ticks: 41, scale: 1000 } } }, rate)).toBe(2);
    expect(frameCount({ ...talk, facts: { ...talk.facts, duration: { ticks: 40, scale: 1000 } } }, rate)).toBe(1);
  });

  it('keep of the shots made the one that begins at the subclip, and name it', () => {
    expect(subclipOf(['m7', 'm8', 'm9'], true)).toEqual({ kept: 'm8', others: ['m7', 'm9'] });
    expect(subclipOf(['m7', 'm8'], false)).toEqual({ kept: 'm7', others: ['m8'] });
    expect(subclipOf(['m7', 'm8'], true)).toEqual({ kept: 'm8', others: ['m7'] });
    expect(subclipOf(['m7'], true)).toEqual({ kept: 'm7', others: [] });
    expect(subclipOf([], true)).toEqual({ kept: null, others: [] });
    expect(subclipOps('m8', ['m7'], ' World ')).toEqual([{ op: 'remove_media', id: 'm7' }, { op: 'set_media', id: 'm8', name: 'World' }]);
  });

  it('tell the media whose transcription waits or runs, with how far it has come', () => {
    const jobs = [
      { kind: 'transcribe', subject: { media: 'm1' }, share: 0.25, outcome: null },
      { kind: 'transcribe', subject: { media: 'm2' }, share: 1, outcome: 'done' },
      { kind: 'beats', subject: { media: 'm3' }, share: 0.5, outcome: null },
    ];
    expect(transcribingOf(jobs)).toEqual(new Map([['m1', 0.25]]));
  });
});

describe('edits from the transcription dialogs', () => {
  const click = (id: string) => fireEvent.click(screen.getByTestId(id));
  const cancel = () => fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
  const open = async (speaker: boolean) => {
    fireEvent.contextMenu(wordAtPlace(1), { clientX: 20, clientY: 20 });
    click(speaker ? 'menu-assign' : 'menu-edit');
    if (speaker) fireEvent.click(await screen.findByTestId('menu-new-speaker'));
    fireEvent.change(screen.getByTestId(speaker ? 'transcript-speaker-name' : 'transcript-edit-word'),
      { target: { value: speaker ? 'June' : 'Earth.' } });
  };

  it.each([false, true])('cancels, refuses and applies edits (new speaker = %s)', async speaker => {
    const { sent, refusals } = windowOf({ media: ['m1'] });
    const action = speaker ? 'transcript-speaker-add' : 'transcript-edit-apply';
    const method = speaker ? 'transaction.apply' : 'transcript.edit';
    await settle();
    doubleClick(1);
    await settle();
    const marked = speaker ? 1 : 0;
    await open(speaker);
    cancel();
    await settle();
    expect(sent(method)).toHaveLength(marked + 0);
    refusals.add(method);
    await open(speaker);
    click(action);
    await settle();
    expect(screen.getByTestId('transcript-problem').textContent).toContain('The project changed');
    expect(sent(method)).toHaveLength(marked + 1);
    refusals.clear();
    await open(speaker);
    click(action);
    await settle();
    expect(sent(method)).toHaveLength(marked + 2);
    if (speaker) {
      expect(sent(method).at(-1)).toMatchObject({ ops: [{ op: 'set_project_ai', speakers: expect.arrayContaining([expect.objectContaining({ name: 'June' })]) }] });
      expect(sent('transcript.edit')).toEqual([expect.objectContaining({ revision: 8, media: 'm1',
        changes: [{ kind: 'speaker', from: 1, to: 2, speaker: expect.any(String) }] })]);
    } else {
      expect(sent(method).at(-1)).toMatchObject({ media: 'm1', changes: [{ kind: 'text', word: 1, text: 'Earth.' }] });
    }
  });

  it('requires explicit confirmation for speaker reset and shows a refused job', async () => {
    const { jobs } = windowOf({ media: ['m1'] });
    await settle();
    const show = () => { click('transcript-options'); click('menu-reset-speakers'); };
    show();
    cancel();
    expect(jobs.ask).not.toHaveBeenCalled();
    show();
    jobs.ask.mockRejectedValueOnce(new Error('The project changed'));
    click('transcript-reset-run');
    await settle();
    expect(screen.getByTestId('transcript-problem').textContent).toContain('The project changed');
    show();
    click('transcript-reset-run');
    await settle();
    expect(jobs.ask).toHaveBeenCalledTimes(2);
    expect(jobs.ask).toHaveBeenLastCalledWith({ kind: 'speakers', reset: true });
    expect(screen.queryByTestId('transcript-reset-said')).toBeNull();
  });
});

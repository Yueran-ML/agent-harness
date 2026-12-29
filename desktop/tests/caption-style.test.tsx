// @vitest-environment jsdom
/**
 * The Caption Style of a subtitle track (spec of the video AI round, §3.8, §4.1, §16.3, §17.6): what the section works out without
 * the page (the style as the engine writes it and its one operation, the new style and the presets, the pixels of the timeline and
 * the shares that the engine keeps, the pieces of the preview and how each word is drawn at a moment), the section as the inspector of
 * a subtitle mounts it, its words in three languages, and its preview played. None of these has been run yet.
 *
 * No bound below is a guess: every number that a test expects is worked out from what it gave (letters 54 pixels high on a picture
 * 1080 high are a share of 0.05; a tenth of a second into a word said for 0.4 s is a quarter of it; 0xa6 of 0xff is 65 %).
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import { en, type Messages } from '../src/messages/en';
import {
  subtitlesHintsEn, subtitlesHintsJa, subtitlesHintsZh, subtitlesLabelsEn, subtitlesLabelsJa, subtitlesLabelsZh,
} from '../src/messages/subtitles';
import { zhCN } from '../src/messages/zh-CN';
import type { AiBridge } from '../src/studio/ai/context';
import type { Cue, Op, SubtitleTrack, Timeline } from '../src/studio/engine';
import {
  ANIMATIONS, ANIMATION_NAMES, CAPTION_BOUNDS, CAPTION_PRESETS, CaptionStyleSection, NEW_BOX, NEW_CAPTION_STYLE, NEW_OUTLINE, PRESET_LOOKS,
  captionStyleOp, momentAt, opacityOf, pixelsOf, popScale, presetOf, previewCue, previewText, sameStyle, shareOf, stillMoment, usesHighlight,
  withOpacity, withPreset, wordLooks, wordsOfRun, writtenStyle, type Moment,
} from '../src/studio/inspector/ai/CaptionStyleSection';
import { FieldsLocked } from '../src/studio/inspector/fields';
import type { CaptionAnimation, CaptionStyle, CueWord } from '../src/studio/videoAiModel';
import { likeABrowser } from './mounted';
import { timeline } from './timeline-fixture';

beforeEach(() => { likeABrowser(); localStorage.clear(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const settle = () => act(async () => { for (let turn = 0; turn < 20; turn++) await Promise.resolve(); });

/** The one element of a `data-test`, or a failure where there is none or more. */
const one = (name: string): HTMLElement => {
  const found = [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
const none = (name: string) => document.querySelector(`[data-test="${name}"]`) === null;
/** The row of a field of the inspector's kind, by its `data-field`. */
const row = (name: string): HTMLElement => {
  const found = document.querySelector<HTMLElement>(`[data-field="${name}"]`);
  if (found === null) throw new Error(`There is no field "${name}".`);
  return found;
};
const slider = (name: string) => row(name).querySelector<HTMLInputElement>('input[type="range"]')!;
const box = (name: string) => row(name).querySelector<HTMLInputElement>('input.inspector-number')!;
const select = (name: string) => row(name).querySelector<HTMLSelectElement>('select')!;
const button = (name: string) => one(name) as HTMLButtonElement;
/** The words that the preview draws, in their order. */
const previewWords = () => [...document.querySelectorAll<HTMLElement>('[data-test="caption-preview"] [data-word]')];

// --- A track of subtitles on the timeline of the fixture (1920 × 1080), and a style of it.

/** A style that a track was given by hand: a font of its own, white letters a twentieth of the picture high outlined in black, Karaoke. */
const STYLED: CaptionStyle = {
  font: 'Arial', size: 0.05, color: '#ffffffff', highlight: '#ffd400ff', outline: { color: '#000000ff', width: 0.07 },
  x: 0.5, y: 0.92, align: 'center', animation: 'karaoke',
};
/** The words of "Hello big world" as Create Subtitles from Audio gives them, each said for 10 frames. */
const HELLO: CueWord[] = [{ from: 0, to: 5, at: 0, length: 10 }, { from: 6, to: 9, at: 10, length: 10 }, { from: 10, to: 15, at: 20, length: 10 }];
const cue = (id: string, start: number, text: string, words?: CueWord[]): Cue => ({ id, start, length: 50, text, ...(words === undefined ? {} : { words }) });
const subtitles = (fields: Partial<SubtitleTrack> = {}): SubtitleTrack => ({
  id: 's1', kind: 'subtitle', name: 'ST1', enabled: true, locked: false, language: 'en', cues: [], ...fields,
});
const shownIn = (track: SubtitleTrack): Timeline => ({ ...timeline(), tracks: [track] });
/** The operation that gives the track of the tests a style, or none. */
const styled = (style: CaptionStyle | null): Op => captionStyleOp('t1', 's1', style);

/** What the engine answers a transaction that changes nothing: the end of a gesture that sends its last value again. */
const changesNothing = { ok: false as const, error: { code: -32001, message: 'the transaction has no operations', data: { reason: 'empty' } } };
/** What the engine answers a transaction of a locked track. */
const lockedRefusal = { ok: false as const, error: { code: -32001, message: 'the track is locked', data: { reason: 'locked' } } };

/**
 * The section as the inspector of a subtitle mounts it, on a bridge of the test's that takes every transaction at revision 8; but where
 * `endsEmpty`, the end of a gesture is refused as one that changes nothing, and where `refused`, every transaction as one of a locked
 * track. `locked` is what the inspector holds of the fields; `words` the catalogue of the page.
 */
function mount(track: SubtitleTrack, { endsEmpty = false, refused = false, locked = false, words }: {
  endsEmpty?: boolean; refused?: boolean; locked?: boolean; words?: Messages;
} = {}) {
  const call = vi.fn(async (method: string, params?: Record<string, unknown>, _context?: unknown) => {
    const ending = (params?.gesture as { end?: boolean } | undefined)?.end === true;
    if (method === 'transaction.apply' && refused) return lockedRefusal;
    if (method === 'transaction.apply' && endsEmpty && ending) return changesNothing;
    if (method === 'transaction.apply') return { ok: true as const, result: { revision: 8, done: [], next_id: 10 } };
    return { ok: true as const, result: {} };
  });
  const bridge = { call, onEvent: () => () => {} } as unknown as AiBridge;
  const onApply = vi.fn(async (_ops: Op[]) => true);
  const onProblem = vi.fn();
  const section = <FieldsLocked.Provider value={locked}>
    <CaptionStyleSection bridge={bridge} session={1} revision={7} timeline={shownIn(track)} track={track} onApply={onApply} onProblem={onProblem} />
  </FieldsLocked.Provider>;
  render(words === undefined ? section : <Words.Provider value={words}>{section}</Words.Provider>);
  return { call, onApply, onProblem };
}
/** The params of each transaction sent through the bridge, as a gesture sends them. */
const sent = (call: { mock: { calls: unknown[][] } }) => call.mock.calls.filter(([method]) => method === 'transaction.apply').map(([, params]) => params);

describe('the style of captions worked out without the page', () => {
  it('writes a style as the engine does, its font only where one is named, and gives a track its style or none by one set_track_ai', () => {
    const plain = writtenStyle({ ...STYLED, font: '' });
    expect('font' in plain).toBe(false);
    expect(plain).toEqual({ size: 0.05, color: '#ffffffff', highlight: '#ffd400ff', outline: { color: '#000000ff', width: 0.07 }, x: 0.5, y: 0.92, align: 'center', animation: 'karaoke' });
    expect(Object.keys(writtenStyle({ ...STYLED, background: { ...NEW_BOX } }))).toEqual([
      'font', 'size', 'color', 'highlight', 'outline', 'background', 'x', 'y', 'align', 'animation',
    ]);
    expect('outline' in writtenStyle({ ...STYLED, outline: undefined })).toBe(false);
    expect(captionStyleOp('t1', 's1', { ...STYLED, font: '' })).toEqual({ op: 'set_track_ai', timeline: 't1', track: 's1', caption_style: plain });
    expect(captionStyleOp('t1', 's1', null)).toEqual({ op: 'set_track_ai', timeline: 't1', track: 's1', caption_style: null });
    // Two styles are the same where the engine writes them alike, whatever was left out of either.
    expect(sameStyle(STYLED, { ...STYLED, background: undefined })).toBe(true);
    expect(sameStyle(STYLED, { ...STYLED, size: 0.051 })).toBe(false);
    expect([sameStyle(null, null), sameStyle(STYLED, null), sameStyle({ ...STYLED, font: '' }, { ...STYLED, font: undefined })]).toEqual([true, false, true]);
  });

  it('makes a new style as the engine draws plain subtitles, and every preset within the bounds that the engine checks', () => {
    expect(NEW_CAPTION_STYLE).toEqual({
      size: 0.05, color: '#ffffffff', highlight: '#ffd400ff', outline: { color: '#000000ff', width: 0.07 }, x: 0.5, y: 0.92, align: 'center', animation: 'none',
    });
    expect([NEW_OUTLINE, NEW_BOX]).toEqual([{ color: '#000000ff', width: 0.07 }, { color: '#000000a6', padding: 0.3, radius: 0.2 }]);
    const within = (value: number, [low, high]: readonly [number, number]) => value >= low && value <= high;
    for (const style of [NEW_CAPTION_STYLE, ...CAPTION_PRESETS.map(preset => withPreset(null, preset))]) {
      expect(within(style.size, CAPTION_BOUNDS.size), style.animation).toBe(true);
      expect(style.outline === undefined || within(style.outline.width, CAPTION_BOUNDS.outline), style.animation).toBe(true);
      expect(style.background === undefined || (within(style.background.padding, CAPTION_BOUNDS.padding)
        && within(style.background.radius, CAPTION_BOUNDS.radius)), style.animation).toBe(true);
      expect([style.x, style.y].every(share => within(share, CAPTION_BOUNDS.place)), style.animation).toBe(true);
    }
    expect(ANIMATIONS).toEqual(['none', 'word_highlight', 'pop', 'karaoke', 'word_by_word']);
  });

  it('gives a style the look and the animation of a preset, keeping its font and where its lines are, and finds the preset it has', () => {
    const placed: CaptionStyle = { ...STYLED, font: 'Georgia', x: 0.3, y: 0.1, align: 'left', animation: 'none' };
    expect(withPreset(placed, 'word_by_word')).toStrictEqual({
      font: 'Georgia', size: 0.055, color: '#ffffffff', highlight: '#ffd400ff', background: { color: '#000000a6', padding: 0.3, radius: 0.25 },
      x: 0.3, y: 0.1, align: 'left', animation: 'word_by_word',
    });
    expect(withPreset(null, 'karaoke')).toStrictEqual({
      size: 0.055, color: '#ffffffff', highlight: '#30b0ffff', outline: { color: '#000000ff', width: 0.08 }, x: 0.5, y: 0.92, align: 'center', animation: 'karaoke',
    });
    expect(withPreset(null, 'word_highlight').highlight).toBe('#ff3b30ff');
    for (const preset of CAPTION_PRESETS) {
      expect(PRESET_LOOKS[preset].animation).toBe(preset);
      expect(presetOf(withPreset(placed, preset))).toBe(preset);
    }
    expect(presetOf({ ...withPreset(null, 'pop'), size: 0.07 })).toBeNull();
    expect([presetOf(null), presetOf(NEW_CAPTION_STYLE)]).toEqual([null, null]);
  });

  it('shows sizes and places in pixels of the timeline, keeps them as shares within their bounds, and the opacity of a box in percent', () => {
    expect([pixelsOf(0.05, 1080), pixelsOf(0.92, 1080), pixelsOf(0.07 * 0.05, 1080), pixelsOf(0.5, 1920)]).toEqual([54, 993.6, 3.78, 960]);
    expect([54, 81, 1, 400].map(pixels => shareOf(pixels, 1080, CAPTION_BOUNDS.size))).toEqual([0.05, 0.075, 0.01, 0.3]);
    expect([shareOf(5, 0, CAPTION_BOUNDS.outline), shareOf(2.7, 54, CAPTION_BOUNDS.outline), shareOf(480, 1920, CAPTION_BOUNDS.place)]).toEqual([0, 0.05, 0.25]);
    expect([opacityOf('#000000a6'), opacityOf('#00000000'), opacityOf('#ffffffff'), opacityOf('#123456')]).toEqual([65, 0, 100, 100]);
    expect([withOpacity('#000000a6', 65), withOpacity('#ff000000', 100), withOpacity('#ff0000ff', 0), withOpacity('#00000000', 50), withOpacity('#ff0000ff', 150)])
      .toEqual(['#000000a6', '#ff0000ff', '#ff000000', '#00000080', '#ff0000ff']);
    expect(ANIMATIONS.map(usesHighlight)).toEqual([false, true, false, true, false]);
  });

  it('lays the preview out in the words of its subtitle, else at its spaces, and Chinese and Japanese character by character', () => {
    const pieces = (text: string, words?: CueWord[], most?: number) => previewText(text, words, most).pieces.map(piece => [piece.text, piece.word, piece.isWord]);
    expect(pieces('Hello big world', HELLO)).toEqual([['Hello', 0, true], [' ', 0, false], ['big', 1, true], [' ', 1, false], ['world', 2, true]]);
    expect(previewText('Hello big world', HELLO).count).toBe(3);
    // What stands before the first word goes with it, a word that runs past the text is cut to it, and what stands after the last goes
    // with the last where no word was left out.
    expect(pieces('- Hi', [{ from: 2, to: 9, at: 0, length: 5 }])).toEqual([['- ', 0, false], ['Hi', 0, true]]);
    const two: CueWord[] = [{ from: 0, to: 2, at: 0, length: 5 }, { from: 3, to: 8, at: 5, length: 5 }];
    expect(pieces('Hi there.', two)).toEqual([['Hi', 0, true], [' ', 0, false], ['there', 1, true], ['.', 1, false]]);
    expect(pieces('Hi there.', two, 1)).toEqual([['Hi', 0, true]]);
    expect(pieces(' one two ')).toEqual([[' ', 0, false], ['one', 0, true], [' ', 0, false], ['two', 1, true], [' ', 1, false]]);
    expect(pieces('Hello')).toEqual([['Hello', 0, true]]);
    expect(pieces('你好，world')).toEqual([['你', 0, true], ['好', 1, true], ['，world', 2, true]]);
    expect([wordsOfRun('話した'), wordsOfRun('word')]).toEqual([['話', 'し', 'た'], ['word']]);
    expect(pieces('a b c d', undefined, 2)).toEqual([['a', 0, true], [' ', 0, false], ['b', 1, true], [' ', 1, false]]);
    expect(previewText('').count).toBe(0);
    // The subtitle shown is the first by its start that has the timing of its words, else the first.
    const timed = subtitles({ cues: [cue('q2', 100, 'Later', HELLO), cue('q1', 0, 'First'), cue('q3', 50, 'Timed', HELLO)] });
    expect(previewCue(timed)?.id).toBe('q3');
    expect(previewCue(subtitles({ cues: [cue('q2', 100, 'Later'), cue('q1', 0, 'First')] }))?.id).toBe('q1');
    expect(previewCue(subtitles())).toBeNull();
  });

  it('draws each word as its animation does at a moment: the word being said, those said and those to come', () => {
    const at = stillMoment(3, 'karaoke');
    expect([at, stillMoment(1, 'none'), stillMoment(0, 'word_by_word'), stillMoment(3, 'pop')]).toEqual([
      { word: 1, since: 0.2 }, { word: 0, since: 0.2 }, { word: 0, since: 0.2 }, { word: 1, since: 0.05 },
    ]);
    const looks = (animation: CaptionAnimation, moment: Moment = at) => wordLooks(animation, 3, moment);
    const fills = (animation: CaptionAnimation, moment?: Moment) => looks(animation, moment).map(look => Number(look.fill.toFixed(3)));
    expect(looks('none')).toEqual(Array(3).fill({ shown: true, fill: 0, scale: 1 }));
    expect(fills('word_highlight')).toEqual([0, 1, 0]);
    expect(fills('karaoke')).toEqual([1, 0.5, 0]);
    // Pop draws the words said and being said, each grown from half its size over 0.15 s, fast and then slowly: a third of the way
    // (0.05 s) is 1 − (2/3)³ of the growth.
    expect([0, -1, 0.075, 0.15, 2].map(since => Number(popScale(since).toFixed(4)))).toEqual([0.5, 0.5, 0.9375, 1, 1]);
    expect(looks('pop', stillMoment(3, 'pop')).map(look => [look.shown, Number(look.scale.toFixed(3))])).toEqual([[true, 1], [true, 0.852], [false, 0.5]]);
    expect(looks('word_by_word').map(look => [look.shown, look.fill, look.scale])).toEqual([[true, 0, 1], [true, 0, 1], [false, 0, 1]]);
    // Once every word is said, Karaoke has filled them all and Word Highlight colours none.
    const after = momentAt(1.3, 3);
    expect(after.word).toBe(3);
    expect([fills('karaoke', after), fills('word_highlight', after)]).toEqual([[1, 1, 1], [0, 0, 0]]);
    expect(looks('pop', after).every(look => look.shown && look.scale === 1)).toBe(true);
    // A preview that plays says a word every 0.4 s.
    expect(momentAt(0, 3)).toEqual({ word: 0, since: 0 });
    expect(momentAt(0.9, 3).word).toBe(2);
    expect(momentAt(0.9, 3).since).toBeCloseTo(0.1, 9);
  });

  it('has its words in Chinese and Japanese for every label and sentence of English, the sentences ended as each writes them', () => {
    expect(Object.keys(subtitlesLabelsZh)).toEqual(Object.keys(subtitlesLabelsEn));
    expect(Object.keys(subtitlesLabelsJa)).toEqual(Object.keys(subtitlesLabelsEn));
    expect(Object.keys(subtitlesHintsZh)).toEqual(Object.keys(subtitlesHintsEn));
    expect(Object.keys(subtitlesHintsJa)).toEqual(Object.keys(subtitlesHintsEn));
    for (const [key, english] of Object.entries(subtitlesLabelsEn)) {
      expect(english).toBe(key);
      expect(english.endsWith('.'), key).toBe(false);
      expect(subtitlesLabelsZh[key as keyof typeof subtitlesLabelsZh], key).not.toBe(english);
      expect(subtitlesLabelsJa[key as keyof typeof subtitlesLabelsJa], key).not.toBe(english);
    }
    for (const sentence of Object.keys(subtitlesHintsEn) as (keyof typeof subtitlesHintsEn)[]) {
      expect(sentence.endsWith('.'), sentence).toBe(true);
      expect(subtitlesHintsZh[sentence].endsWith('。'), sentence).toBe(true);
      expect(subtitlesHintsJa[sentence].endsWith('。'), sentence).toBe(true);
    }
    // Each preset is named as its animation, in every language.
    expect(ANIMATIONS.map(animation => ANIMATION_NAMES[animation])).toEqual(['None', 'Word Highlight', 'Pop', 'Karaoke', 'Word by Word']);
    expect(CAPTION_PRESETS.map(preset => subtitlesLabelsZh[ANIMATION_NAMES[preset]])).toEqual(['逐词高亮', '弹出', '卡拉 OK', '逐词显示']);
    expect(CAPTION_PRESETS.map(preset => subtitlesLabelsJa[ANIMATION_NAMES[preset]])).toEqual(['単語ハイライト', 'ポップ', 'カラオケ', '単語ごとに表示']);
  });
});

describe('the Caption Style of a subtitle track', () => {
  it('keeps the place that the inspector gives it, and gives a track without a style the new style or a preset as one step', () => {
    const { onApply } = mount(subtitles());
    const section = one('caption-style-section');
    expect([section.dataset.track, section.dataset.styled, section.getAttribute('aria-label')]).toEqual(['s1', undefined, 'Caption Style']);
    expect(one('caption-style-plain').textContent).toBe('Without a style, the subtitles of this track are drawn as they always are.');
    expect([none('caption-preview'), none('caption-style-clear')]).toEqual([true, true]);
    expect(CAPTION_PRESETS.map(preset => one(`caption-preset-${preset}`).textContent)).toEqual(['Word Highlight', 'Pop', 'Karaoke', 'Word by Word']);
    expect(CAPTION_PRESETS.map(preset => one(`caption-preset-${preset}`).getAttribute('aria-pressed'))).toEqual(['false', 'false', 'false', 'false']);
    fireEvent.click(one('caption-style-add'));
    expect(onApply).toHaveBeenLastCalledWith([styled(NEW_CAPTION_STYLE)]);
    // What was sent is shown at once, before the copy takes it in: the preview and the fields of the new style.
    expect([one('caption-style-section').dataset.styled, none('caption-style-add'), none('caption-preview'), box('caption-size').value])
      .toEqual(['true', true, false, '54.0']);
    cleanup();
    const again = mount(subtitles());
    fireEvent.click(one('caption-preset-karaoke'));
    expect(again.onApply).toHaveBeenLastCalledWith([styled(withPreset(null, 'karaoke'))]);
    expect(one('caption-preset-karaoke').getAttribute('aria-pressed')).toBe('true');
  });

  it('sets each field of a style as one step, each made on top of the one before until the copy takes it in, and Clear Style takes it away', () => {
    const { onApply } = mount(subtitles({ caption_style: STYLED }));
    let style: CaptionStyle = { ...STYLED, font: 'Georgia' };
    const font = row('caption-font').querySelector('input')!;
    fireEvent.change(font, { target: { value: 'Georgia' } });
    fireEvent.keyDown(font, { key: 'Enter' });
    expect(onApply).toHaveBeenLastCalledWith([styled(style)]);
    style = { ...style, color: '#ff0000ff' };
    fireEvent.change(row('caption-color').querySelector('input[type="color"]')!, { target: { value: '#ff0000' } });
    expect(onApply).toHaveBeenLastCalledWith([styled(style)]);
    style = { ...style, highlight: '#00ff00ff' };
    fireEvent.change(row('caption-highlight').querySelector('input[type="color"]')!, { target: { value: '#00ff00' } });
    expect(onApply).toHaveBeenLastCalledWith([styled(style)]);
    style = { ...style, animation: 'pop' };
    fireEvent.change(select('caption-animation'), { target: { value: 'pop' } });
    expect(onApply).toHaveBeenLastCalledWith([styled(style)]);
    style = { ...style, align: 'left' };
    fireEvent.click(screen.getByRole('button', { name: 'Align left' }));
    expect(onApply).toHaveBeenLastCalledWith([styled(style)]);
    style = { ...style, outline: undefined };
    fireEvent.click(one('caption-outline'));
    expect(onApply).toHaveBeenLastCalledWith([styled(style)]);
    style = { ...style, background: { ...NEW_BOX } };
    fireEvent.click(one('caption-box'));
    expect(onApply).toHaveBeenLastCalledWith([styled(style)]);
    fireEvent.click(one('caption-style-clear'));
    expect(onApply).toHaveBeenLastCalledWith([styled(null)]);
    expect(onApply).toHaveBeenCalledTimes(8);
    expect(one('caption-style-plain').textContent).toBe('Without a style, the subtitles of this track are drawn as they always are.');
  });

  it('shows the size, the place and the outline in pixels of the timeline, and sends a value typed as one step', () => {
    const { onApply } = mount(subtitles({ caption_style: STYLED }));
    expect(['caption-size', 'caption-x', 'caption-y', 'caption-outline-width'].map(name => box(name).value)).toEqual(['54.0', '960.0', '993.6', '3.8']);
    fireEvent.change(box('caption-size'), { target: { value: '108' } });
    fireEvent.keyDown(box('caption-size'), { key: 'Enter' });
    expect(onApply).toHaveBeenLastCalledWith([styled({ ...STYLED, size: 0.1 })]);
    fireEvent.change(box('caption-x'), { target: { value: '480' } });
    fireEvent.keyDown(box('caption-x'), { key: 'Enter' });
    expect(onApply).toHaveBeenLastCalledWith([styled({ ...STYLED, size: 0.1, x: 0.25 })]);
    // The outline is a share of the size of the letters, which are now 108 pixels high.
    fireEvent.change(box('caption-outline-width'), { target: { value: '5.4' } });
    fireEvent.keyDown(box('caption-outline-width'), { key: 'Enter' });
    expect(onApply).toHaveBeenLastCalledWith([styled({ ...STYLED, size: 0.1, x: 0.25, outline: { color: '#000000ff', width: 0.05 } })]);
    // A value as it is already sends nothing.
    fireEvent.change(box('caption-y'), { target: { value: '993.6' } });
    fireEvent.keyDown(box('caption-y'), { key: 'Enter' });
    expect(onApply).toHaveBeenCalledTimes(3);
  });

  it('shows the box in pixels and percent, and takes a new opacity, padding and radius each as one step', () => {
    const boxed: CaptionStyle = { ...STYLED, background: { color: '#000000a6', padding: 0.3, radius: 0.2 } };
    const { onApply } = mount(subtitles({ caption_style: boxed }));
    expect(['caption-box-opacity', 'caption-box-padding', 'caption-box-radius'].map(name => box(name).value)).toEqual(['65', '16.2', '10.8']);
    fireEvent.change(box('caption-box-opacity'), { target: { value: '50' } });
    fireEvent.keyDown(box('caption-box-opacity'), { key: 'Enter' });
    expect(onApply).toHaveBeenLastCalledWith([styled({ ...boxed, background: { color: '#00000080', padding: 0.3, radius: 0.2 } })]);
    fireEvent.change(box('caption-box-padding'), { target: { value: '27' } });
    fireEvent.keyDown(box('caption-box-padding'), { key: 'Enter' });
    expect(onApply).toHaveBeenLastCalledWith([styled({ ...boxed, background: { color: '#00000080', padding: 0.5, radius: 0.2 } })]);
    fireEvent.change(box('caption-box-radius'), { target: { value: '0' } });
    fireEvent.keyDown(box('caption-box-radius'), { key: 'Enter' });
    expect(onApply).toHaveBeenLastCalledWith([styled({ ...boxed, background: { color: '#00000080', padding: 0.5, radius: 0 } })]);
  });

  it('sends a slider dragged as the transactions of one wire gesture, and says nothing where its end, its last value again, changes nothing', async () => {
    const { call, onApply, onProblem } = mount(subtitles({ caption_style: STYLED }), { endsEmpty: true });
    fireEvent.pointerDown(slider('caption-size'));
    fireEvent.input(slider('caption-size'), { target: { value: '81' } });
    await settle();
    fireEvent.change(slider('caption-size'), { target: { value: '81' } });
    await settle();
    const larger = styled({ ...STYLED, size: 0.075 });
    const [first, last] = sent(call) as { revision: number; ops: Op[]; gesture: { id: string; end?: boolean } }[];
    expect(sent(call)).toHaveLength(2);
    expect([first.revision, first.ops, first.gesture.end]).toEqual([7, [larger], undefined]);
    expect([last.revision, last.ops, last.gesture]).toEqual([7, [larger], { id: first.gesture.id, end: true }]);
    expect([onApply.mock.calls.length, onProblem.mock.calls.length]).toEqual([0, 0]);
  });

  it('says why the engine refused a transaction of a gesture', async () => {
    const { call, onProblem } = mount(subtitles({ caption_style: STYLED }), { refused: true });
    fireEvent.pointerDown(slider('caption-y'));
    fireEvent.input(slider('caption-y'), { target: { value: '540' } });
    await settle();
    expect(sent(call)).toEqual([expect.objectContaining({ ops: [styled({ ...STYLED, y: 0.5 })] })]);
    expect(onProblem).toHaveBeenCalledWith(en.hint.studio.edit.locked);
  });

  it('shows the highlight only where the animation draws it, how many subtitles have the timing of their words, and that only those are animated', () => {
    const cues = [cue('q1', 0, 'Hello big world', HELLO), cue('q2', 100, 'Typed by hand')];
    mount(subtitles({ caption_style: { ...STYLED, animation: 'none' }, cues }));
    expect([document.querySelector('[data-field="caption-highlight"]'), none('caption-words-note')]).toEqual([null, true]);
    expect([...select('caption-animation').options].map(option => option.textContent)).toEqual(['None', 'Word Highlight', 'Pop', 'Karaoke', 'Word by Word']);
    expect(one('caption-timed').textContent).toBe('1 / 2');
    expect(one('caption-burn-note').textContent)
      .toBe('To export the style shown in the viewer, select one track and turn on Burn into video. SRT files contain text only.');
    cleanup();
    mount(subtitles({ caption_style: STYLED, cues }));
    expect(row('caption-highlight').querySelector('input[type="color"]')).not.toBeNull();
    expect(one('caption-words-note').textContent).toBe('Words are animated as they are said only in subtitles made by Create Subtitles from Audio. '
      + 'A subtitle whose text or timing is changed by hand is drawn whole.');
  });

  it('keeps every control off on a locked track, and on a track that the inspector holds locked, and sends nothing', () => {
    const { onApply } = mount(subtitles({ locked: true, caption_style: STYLED }));
    expect([box('caption-size').disabled, button('caption-style-clear').disabled, button('caption-preset-pop').disabled,
      (one('caption-outline') as HTMLInputElement).disabled, select('caption-animation').disabled]).toEqual([true, true, true, true, true]);
    fireEvent.click(one('caption-style-clear'));
    fireEvent.click(one('caption-preset-pop'));
    expect(onApply).not.toHaveBeenCalled();
    cleanup();
    const held = mount(subtitles(), { locked: true });
    expect([button('caption-style-add').disabled, button('caption-preset-karaoke').disabled]).toEqual([true, true]);
    fireEvent.click(one('caption-style-add'));
    expect(held.onApply).not.toHaveBeenCalled();
  });

  it('draws its preview at a moment of the second word, and plays it word by word before coming back to that moment', () => {
    vi.useFakeTimers();
    mount(subtitles({ caption_style: STYLED, cues: [cue('q1', 0, 'Hello big world', HELLO)] }));
    const words = () => previewWords().map(word => [word.textContent, word.dataset.fill]);
    expect(words()).toEqual([['Hello', '1.00'], ['big', '0.50'], ['world', '0.00']]);
    expect(one('caption-preview-block').style.textAlign).toBe('center');
    expect([one('caption-preview').dataset.playing, button('caption-preview-play').getAttribute('aria-label')]).toEqual([undefined, 'Play']);
    fireEvent.click(one('caption-preview-play'));
    expect([one('caption-preview').dataset.playing, button('caption-preview-play').getAttribute('aria-label')]).toEqual(['true', 'Stop']);
    act(() => { vi.advanceTimersByTime(900); });
    expect(words()).toEqual([['Hello', '1.00'], ['big', '1.00'], ['world', '0.25']]);
    // Three words of 0.4 s and the last frame held for 0.6 s: by 1.9 s it has stopped, at the moment it shows still.
    act(() => { vi.advanceTimersByTime(1000); });
    expect([one('caption-preview').dataset.playing, words()[1][1]]).toEqual([undefined, '0.50']);
  });

  it('shows the sample sentence on a track without subtitles, and hides the words to come where they are shown as they come', () => {
    mount(subtitles({ caption_style: { ...STYLED, animation: 'word_by_word' } }));
    const shown = previewWords().map(word => [word.textContent, word.dataset.shown]);
    expect(shown.map(([text]) => text).join(' ')).toBe('Every word lights up as it is said');
    expect(shown.map(([, on]) => on)).toEqual(['true', 'true', 'false', 'false', 'false', 'false', 'false', 'false']);
  });

  it('is said in Chinese where the page is', () => {
    mount(subtitles(), { words: zhCN });
    expect(one('caption-style-section').getAttribute('aria-label')).toBe('字幕样式');
    expect(CAPTION_PRESETS.map(preset => one(`caption-preset-${preset}`).textContent)).toEqual(['逐词高亮', '弹出', '卡拉 OK', '逐词显示']);
    expect(one('caption-style-plain').textContent).toBe('未添加样式时，该轨道按默认字幕外观显示。');
  });
});

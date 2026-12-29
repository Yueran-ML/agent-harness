/**
 * The Style of the captions of a track of subtitles (spec of the video AI round, §3.8, §16.3, §17.6; Reference Manual 20,
 * pp. 1092–1096), in the part of its track that the inspector of a subtitle shows (`CuePanel.tsx`): the font, the size and the colour
 * of the letters, the colour of the word being said, the outline about the letters and the box behind the lines, where the block of
 * lines stands and how its lines are aligned, and the Animation of its words. Word Highlight colours the word being said, Karaoke fills
 * the words as they are said, Pop grows each word in as it is said, and Word by Word shows the words as they come. The presets of the
 * same names give a style the look and the animation of each, keeping its font and where its lines are; and a preview draws a subtitle
 * of the track in the style, still at a moment or played word by word.
 *
 * The engine draws a styled track in the viewer and burns it into an export by the same code; a track without a style draws its
 * subtitles as it always did. Every change is one `set_track_ai {caption_style}` of the style whole, one step to undo; a slider dragged
 * is sent as the transactions of one wire gesture, which Escape takes back; Clear Style takes the style away. A change made before the
 * copy has taken in the one before is made on top of it, so that two changes in a row never undo each other. The size and the place of
 * the lines, the width of the outline and the padding and corners of the box are shown in pixels of the timeline, as the Title tab
 * shows those of a title, and kept as the engine keeps them: in shares of the picture, and of the size of the letters.
 *
 * What is worked out here without the page (the style as the engine writes it, its operation, the presets, the pixels and shares, and
 * what the preview draws of each word) is exported for the tests.
 */
import { AlignCenter, AlignLeft, AlignRight, Eraser, Play, Plus, Square } from 'lucide-react';
import { useContext, useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { useWords } from '../../../app/locale';
import type { SubtitlesLabel } from '../../../messages/subtitles';
import type { AiBridge } from '../../ai/context';
import { EngineError, type Cue, type Op, type SubtitleTrack, type Timeline } from '../../engine';
import { useAudioGesture } from '../../timeline/useAudioGesture';
import type { CaptionAnimation, CaptionBox, CaptionOutline, CaptionStyle, CueWord } from '../../videoAiModel';
import { ChoiceField, ColorField, FieldsLocked, NumberField, SegmentField, useHeld, type NumberFieldProps } from '../fields';
import { refusalOf } from '../refusal';
import { FontField } from '../TitleFont';

/** What the inspector of a subtitle gives the style of the captions of its track. */
export interface CaptionStyleSectionProps {
  bridge: AiBridge;
  session: number;
  revision: number;
  /** The timeline as the copy has it, and the subtitle track of the subtitle chosen. */
  timeline: Timeline;
  track: SubtitleTrack;
  /** Send operations as one transaction: whether the engine took it. */
  onApply(ops: Op[]): Promise<boolean>;
  onProblem(problem: string): void;
}

// --- The style, as the engine keeps it (`model/src/captions.rs`).

/**
 * The bounds of the numbers of a style, as the engine checks them (`CaptionStyle::check`): the height of the letters as a share of the
 * picture's, the width of the outline and the padding and the radius of the box as shares of the size of the letters, and the centre of
 * the block of lines in shares of the picture.
 */
export const CAPTION_BOUNDS = {
  size: [0.01, 0.3], outline: [0, 0.5], padding: [0, 2], radius: [0, 2], place: [0, 1],
} as const satisfies Record<string, readonly [number, number]>;

/** The most characters of the family of a font that the engine takes (`captions::LONGEST_FONT`). */
export const LONGEST_FONT = 256;

/** The outline that a new style has, and that its switch gives: black, a fourteenth of the size of the letters, as plain subtitles have. */
export const NEW_OUTLINE: Readonly<CaptionOutline> = { color: '#000000ff', width: 0.07 };
/** The box that its switch gives: black at 65 %, reaching 0.3 of the size of the letters past the lines, its corners rounded by 0.2 of it. */
export const NEW_BOX: Readonly<CaptionBox> = { color: '#000000a6', padding: 0.3, radius: 0.2 };

/**
 * The style that a track is given by Add Style: the subtitles as the engine draws them plain (compose's `subtitle_size`,
 * `subtitle_origin` and `Spec::subtitles`), white letters a twentieth of the picture high outlined in black, in the middle across, a
 * line of them ending a twentieth of the height above the bottom; the word being said in yellow, and no animation.
 */
export const NEW_CAPTION_STYLE: Readonly<CaptionStyle> = {
  size: 0.05, color: '#ffffffff', highlight: '#ffd400ff', outline: NEW_OUTLINE, x: 0.5, y: 0.92, align: 'center', animation: 'none',
};

/** The animations of the words, in the order of their menu. */
export const ANIMATIONS: readonly CaptionAnimation[] = ['none', 'word_highlight', 'pop', 'karaoke', 'word_by_word'];
/** The name of each animation, by its English in `messages/subtitles.ts`; a preset is named as its animation. */
export const ANIMATION_NAMES = {
  none: 'None', word_highlight: 'Word Highlight', pop: 'Pop', karaoke: 'Karaoke', word_by_word: 'Word by Word',
} as const satisfies Record<CaptionAnimation, SubtitlesLabel>;

/** Whether an animation draws the word being said in the colour of the highlight: Word Highlight and Karaoke do. */
export function usesHighlight(animation: CaptionAnimation): boolean {
  return animation === 'word_highlight' || animation === 'karaoke';
}

/**
 * A style as the engine writes it: its fields in the engine's order, the font only where one is named, and the outline and the box only
 * where it has them. What is sent and compared is written so, so that the copy holds what the engine writes.
 */
export function writtenStyle(style: CaptionStyle): CaptionStyle {
  const font = style.font ?? '';
  const { outline, background } = style;
  return {
    ...(font === '' ? {} : { font }),
    size: style.size,
    color: style.color,
    highlight: style.highlight,
    ...(outline == null ? {} : { outline: { color: outline.color, width: outline.width } }),
    ...(background == null ? {} : { background: { color: background.color, padding: background.padding, radius: background.radius } }),
    x: style.x,
    y: style.y,
    align: style.align,
    animation: style.animation,
  };
}

/** Whether two styles, or none, are the same as the engine writes them. */
export function sameStyle(a: CaptionStyle | null, b: CaptionStyle | null): boolean {
  return JSON.stringify(a === null ? null : writtenStyle(a)) === JSON.stringify(b === null ? null : writtenStyle(b));
}

/** The style of a track of subtitles as the copy holds it, or none. */
export function styleOf(track: SubtitleTrack): CaptionStyle | null {
  return track.caption_style ?? null;
}

/** The one operation that gives a track of subtitles `style` as its style, or takes its style away (`null`): `set_track_ai`. */
export function captionStyleOp(timeline: string, track: string, style: CaptionStyle | null): Op {
  return { op: 'set_track_ai', timeline, track, caption_style: style === null ? null : writtenStyle(style) };
}

// --- The presets (spec §17.6).

/** The presets of a style, in the order of their buttons: each named as the animation that it gives. */
export const CAPTION_PRESETS = ['word_highlight', 'pop', 'karaoke', 'word_by_word'] as const;
/** A preset of a style. */
export type CaptionPreset = typeof CAPTION_PRESETS[number];
/** What a preset sets of a style: the look of the letters and the animation of the words, but not the font nor where the lines are. */
export type CaptionLook = Pick<CaptionStyle, 'size' | 'color' | 'highlight' | 'outline' | 'background' | 'animation'>;

/**
 * The look of each preset: Word Highlight white letters outlined in black, the word being said in red, as DaVinci Resolve's template
 * of that name highlights it (p. 1096); Pop larger letters with a heavier outline, each word scaled in; Karaoke the words filled in blue
 * as they are said; Word by Word the words shown as they come, on a box of black at 65 % and no outline.
 */
export const PRESET_LOOKS: { readonly [P in CaptionPreset]: Readonly<CaptionLook> } = {
  word_highlight: { size: 0.055, color: '#ffffffff', highlight: '#ff3b30ff', outline: { color: '#000000ff', width: 0.08 }, animation: 'word_highlight' },
  pop: { size: 0.065, color: '#ffffffff', highlight: '#ffd400ff', outline: { color: '#000000ff', width: 0.12 }, animation: 'pop' },
  karaoke: { size: 0.055, color: '#ffffffff', highlight: '#30b0ffff', outline: { color: '#000000ff', width: 0.08 }, animation: 'karaoke' },
  word_by_word: { size: 0.055, color: '#ffffffff', highlight: '#ffd400ff', background: { color: '#000000a6', padding: 0.3, radius: 0.25 }, animation: 'word_by_word' },
};

/** A style with the look and the animation of a preset, the font, the place and the alignment of its lines kept: a new style's where there is none. */
export function withPreset(style: CaptionStyle | null, preset: CaptionPreset): CaptionStyle {
  const kept = style ?? NEW_CAPTION_STYLE;
  return writtenStyle({ font: kept.font, ...PRESET_LOOKS[preset], x: kept.x, y: kept.y, align: kept.align });
}

/** The preset whose look and animation a style has: the one that would change nothing of it. None where it has none, or no style is set. */
export function presetOf(style: CaptionStyle | null): CaptionPreset | null {
  if (style === null) return null;
  return CAPTION_PRESETS.find(preset => sameStyle(withPreset(style, preset), style)) ?? null;
}

// --- Pixels of the timeline and the shares that the engine keeps.

/** A share of `whole` pixels as pixels, to a hundredth. */
export function pixelsOf(share: number, whole: number): number {
  return Number((share * whole).toFixed(2));
}

/** `pixels` as a share of `whole` pixels, to six decimals and within `bounds`: the lower bound where there is no whole to share. */
export function shareOf(pixels: number, whole: number, bounds: readonly [number, number]): number {
  const share = whole > 0 ? Number((pixels / whole).toFixed(6)) : bounds[0];
  return Math.min(bounds[1], Math.max(bounds[0], share));
}

/** How opaque a colour of `#rrggbbaa` is, in whole percent: opaque where it has no alpha to read. */
export function opacityOf(color: string): number {
  const alpha = Number.parseInt(color.slice(7, 9), 16);
  return Number.isFinite(alpha) ? Math.round((alpha / 255) * 100) : 100;
}

/** A colour of `#rrggbbaa` made `percent` opaque, its red, green and blue kept. */
export function withOpacity(color: string, percent: number): string {
  const alpha = Math.round((Math.min(100, Math.max(0, percent)) / 100) * 255);
  return `${color.slice(0, 7)}${alpha.toString(16).padStart(2, '0')}`;
}

// --- The preview (spec §16.3: what the engine draws of each word at a frame).

/** The most words that the preview shows of a subtitle. */
export const PREVIEW_WORDS = 12;
/** The seconds that the preview says each word for while it plays. */
export const WORD_SECONDS = 0.4;
/** The seconds over which Pop grows a word to its size (spec §16.3), as the engine draws it (compose's `captions::POP_SECONDS`). */
export const POP_SECONDS = 0.15;
/** The share of its size that Pop grows a word from, on the frame that it begins on (compose's `captions::POP_FROM`). */
export const POP_FROM = 0.5;
/** How far into its word the preview stands still under Pop: a word that has just begun to grow. */
const POP_STILL_SECONDS = 0.05;
/** The seconds that the preview holds its last frame for before it stops. */
export const HOLD_SECONDS = 0.6;
/** How often the preview draws itself again while it plays, in milliseconds. */
const TICK_MS = 50;
/** The smallest letters that the preview draws, in pixels of the page, so that the look of small letters can still be seen. */
const SMALLEST_LETTERS_PX = 11;
/** The height of a line, for letters of 1 em, as the engine lays text out (compose's `line_height`). */
const LINE_HEIGHT = 1.25;

/** A piece of the text of the preview: a word, by its index among the words shown, or what stands between words, which goes with the word before it. */
export interface PreviewPiece { text: string; word: number; isWord: boolean }
/** The text of the preview in pieces, and how many words it has. */
export interface PreviewText { pieces: PreviewPiece[]; count: number }

/** The subtitle whose text the preview shows: the first of the track, by its start, that has the timing of its words, else its first; none of a track without any. */
export function previewCue(track: SubtitleTrack): Cue | null {
  const sorted = [...track.cues].sort((a, b) => a.start - b.start);
  return sorted.find(cue => (cue.words?.length ?? 0) > 0) ?? sorted[0] ?? null;
}

/** A character of a script that is written without spaces between its words: Chinese, Japanese and Bopomofo. */
const UNSPACED = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Bopomofo}]/u;

/** The words of a run of text without spaces: each character of a script written without spaces a word, and the runs of the others whole. */
export function wordsOfRun(run: string): string[] {
  if (!UNSPACED.test(run)) return [run];
  const found: string[] = [];
  let other = '';
  for (const character of run) {
    if (!UNSPACED.test(character)) {
      other += character;
      continue;
    }
    if (other !== '') found.push(other);
    other = '';
    found.push(character);
  }
  if (other !== '') found.push(other);
  return found;
}

/**
 * The text of the preview in pieces, at most `most` words: the words of a subtitle made from the sound are its own (runs of its
 * characters, counted as the engine counts them, a line feed as one); else a text is taken apart at its spaces, and a run of Chinese or
 * Japanese character by character, as they are written without spaces.
 */
export function previewText(text: string, words: readonly CueWord[] = [], most = PREVIEW_WORDS): PreviewText {
  const pieces: PreviewPiece[] = [];
  if (words.length > 0) {
    const characters = [...text];
    const shown = words.slice(0, most);
    let free = 0;
    shown.forEach((word, index) => {
      const from = Math.max(free, Math.min(word.from, characters.length));
      const to = Math.max(from, Math.min(word.to, characters.length));
      if (from > free) pieces.push({ text: characters.slice(free, from).join(''), word: Math.max(0, index - 1), isWord: false });
      if (to > from) pieces.push({ text: characters.slice(from, to).join(''), word: index, isWord: true });
      free = to;
    });
    // What stands after the last word (a full stop, say) goes with it, where no word was left out.
    const whole = shown.length === words.length && free < characters.length;
    if (whole) pieces.push({ text: characters.slice(free).join(''), word: Math.max(0, shown.length - 1), isWord: false });
    return { pieces, count: shown.length };
  }
  let count = 0;
  for (const token of text.match(/\s+|\S+/gu) ?? []) {
    if (/^\s+$/u.test(token)) {
      pieces.push({ text: token, word: Math.max(0, count - 1), isWord: false });
      continue;
    }
    for (const word of wordsOfRun(token)) {
      if (count >= most) return { pieces, count };
      pieces.push({ text: word, word: count, isWord: true });
      count += 1;
    }
  }
  return { pieces, count };
}

/** A moment of the preview: the word being said (as many as there are words, once all are said), and the seconds since it began. */
export interface Moment { word: number; since: number }

/**
 * The moment that the preview shows while it does not play: within its second word (its first, where it has one), as far as shows the
 * animation best: the word half said, or, under Pop, just begun to grow.
 */
export function stillMoment(count: number, animation: CaptionAnimation): Moment {
  return { word: Math.min(1, Math.max(0, count - 1)), since: animation === 'pop' ? POP_STILL_SECONDS : WORD_SECONDS / 2 };
}

/** How large Pop draws a word `since` seconds after it began to be said, as a share of its size: half at once, growing fast and then slowly to its size. */
export function popScale(since: number): number {
  const along = Math.min(1, Math.max(0, since / POP_SECONDS));
  return POP_FROM + (1 - POP_FROM) * (1 - (1 - along) ** 3);
}

/** The moment `elapsed` seconds after the preview began to play, each word said for `WORD_SECONDS`. */
export function momentAt(elapsed: number, count: number): Moment {
  const word = Math.min(count, Math.floor(elapsed / WORD_SECONDS));
  return { word, since: elapsed - word * WORD_SECONDS };
}

/** How a word is drawn at a moment: whether it is shown, how much of it is in the colour of the highlight (0 to 1, from its left), and its scale. */
export interface WordLook { shown: boolean; fill: number; scale: number }
/** A word drawn as it is. */
const PLAIN_LOOK: WordLook = { shown: true, fill: 0, scale: 1 };

/**
 * How each of `count` words is drawn at a moment, as the engine draws them (spec §16.3, compose's `captions::look`): Word Highlight
 * colours the word being said; Karaoke fills the words said and, from its left, as much of the word being said as is said; Pop draws no
 * word before it is said, and grows each from half its size to its size over `POP_SECONDS` (`popScale`); Word by Word draws no word
 * before it is said; with no animation every word is drawn as it is. A word that is not drawn keeps its place in the lines.
 */
export function wordLooks(animation: CaptionAnimation, count: number, at: Moment): WordLook[] {
  return Array.from({ length: count }, (_, index): WordLook => {
    const begun = index <= at.word;
    const saying = index === at.word;
    switch (animation) {
      case 'word_highlight': return { shown: true, fill: saying ? 1 : 0, scale: 1 };
      case 'karaoke': return { shown: true, fill: index < at.word ? 1 : saying ? Math.min(1, at.since / WORD_SECONDS) : 0, scale: 1 };
      case 'pop': return { shown: begun, fill: 0, scale: begun ? popScale((at.word - index) * WORD_SECONDS + at.since) : POP_FROM };
      case 'word_by_word': return { shown: begun, fill: 0, scale: 1 };
      default: return PLAIN_LOOK;
    }
  });
}

/** The frame of the preview: the timeline's picture, small, on the furthest surface of the theme. */
function frameStyle(timeline: Timeline): CSSProperties {
  return {
    position: 'relative', width: '100%', aspectRatio: `${Math.max(1, timeline.width)} / ${Math.max(1, timeline.height)}`, containerType: 'size',
    overflow: 'hidden', background: 'var(--ink-0)', border: '1px solid var(--line)', borderRadius: 'var(--r1)',
  };
}

/** The block of lines of the preview, as the style lays it: its centre at the style's place, its letters a share of the frame's height. */
function blockStyle(style: CaptionStyle): CSSProperties {
  const { outline, background } = style;
  return {
    position: 'absolute', left: `${style.x * 100}%`, top: `${style.y * 100}%`, transform: 'translate(-50%, -50%)', width: 'max-content',
    maxWidth: '96%', textAlign: style.align, whiteSpace: 'pre-wrap', lineHeight: LINE_HEIGHT,
    fontFamily: style.font ? `${JSON.stringify(style.font)}, var(--font-ui)` : 'var(--font-ui)',
    fontSize: `max(${SMALLEST_LETTERS_PX}px, ${Number((style.size * 100).toFixed(3))}cqh)`,
    color: style.color,
    // The engine's outline lies about the letters, as a stroke of twice its width drawn under them does.
    ...(outline == null ? {} : { WebkitTextStroke: `${Number((2 * outline.width).toFixed(4))}em ${outline.color}`, paintOrder: 'stroke fill' }),
    ...(background == null ? {} : { background: background.color, padding: `${background.padding}em`, borderRadius: `${background.radius}em` }),
  };
}

/** A piece of the preview as its word is drawn at the moment: hidden, in the colour of the highlight, filled from its left, or scaled. */
function pieceStyle(style: CaptionStyle, piece: PreviewPiece, look: WordLook): CSSProperties {
  const hidden: CSSProperties = look.shown ? {} : { visibility: 'hidden' };
  if (!piece.isWord) return hidden;
  const scaled: CSSProperties = look.scale === 1 ? {} : { display: 'inline-block', transform: `scale(${Number(look.scale.toFixed(3))})` };
  if (look.fill <= 0) return { ...hidden, ...scaled };
  if (look.fill >= 1) return { ...hidden, ...scaled, color: style.highlight };
  // Filled in part: the letters are painted by a gradient that ends at the share said, without the outline, which would cover it.
  const at = `${Math.round(look.fill * 100)}%`;
  return {
    ...hidden, ...scaled, color: 'transparent', WebkitTextStroke: '0', backgroundClip: 'text', WebkitBackgroundClip: 'text',
    backgroundImage: `linear-gradient(90deg, ${style.highlight} ${at}, ${style.color} ${at})`,
  };
}

/** The bar beneath the frame of the preview: its name and the button that plays it. */
const PREVIEW_BAR: CSSProperties = { display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 'var(--s1)' };
const PREVIEW: CSSProperties = { display: 'flex', flexDirection: 'column', gap: 'var(--s1)', margin: 'var(--s1) 0 0' };
/** The buttons of the presets, as many on a line as there is room for. */
const PRESETS_ROW: CSSProperties = { display: 'flex', flexWrap: 'wrap', gap: 2 };

/**
 * A preview of the style: a subtitle of the track (the sample sentence of a track without one) drawn over a frame of the timeline's
 * shape, its words as the animation draws them at a moment of their second word (`stillMoment`); Play says the words one after another
 * and comes back to that moment once all are said.
 */
function CaptionPreview({ style, track, timeline }: { style: CaptionStyle; track: SubtitleTrack; timeline: Timeline }) {
  const labels = useWords().label.studio.subtitles;
  const cue = previewCue(track);
  const text = previewText(cue?.text ?? labels['Every word lights up as it is said'], cue?.words);
  const [playing, setPlaying] = useState(false);
  const [ticks, setTicks] = useState(0);
  useEffect(() => {
    if (!playing) return undefined;
    const timer = setInterval(() => setTicks(count => count + 1), TICK_MS);
    return () => clearInterval(timer);
  }, [playing]);
  const elapsed = (ticks * TICK_MS) / 1000;
  const over = playing && elapsed >= text.count * WORD_SECONDS + HOLD_SECONDS;
  useEffect(() => {
    if (!over) return;
    setPlaying(false);
    setTicks(0);
  }, [over]);
  const moment = playing ? momentAt(elapsed, text.count) : stillMoment(text.count, style.animation);
  const looks = wordLooks(style.animation, text.count, moment);
  const name = playing ? labels.Stop : labels.Play;
  return <figure style={PREVIEW} aria-label={labels.Preview} data-test="caption-preview" data-playing={playing || undefined}>
    <div style={frameStyle(timeline)} aria-hidden="true">
      <div style={blockStyle(style)} data-test="caption-preview-block">
        {text.pieces.map((piece, at) => {
          const look = looks[piece.word] ?? PLAIN_LOOK;
          return <span key={at} style={pieceStyle(style, piece, look)} data-word={piece.isWord ? piece.word : undefined}
            data-shown={piece.isWord ? String(look.shown) : undefined} data-fill={piece.isWord ? look.fill.toFixed(2) : undefined}
            data-scale={piece.isWord ? look.scale.toFixed(2) : undefined}>{piece.text}</span>;
        })}
      </div>
    </div>
    <figcaption style={PREVIEW_BAR}>
      <span className="caption">{labels.Preview}</span>
      <button type="button" className="icon-btn" aria-label={name} title={name} aria-pressed={playing} disabled={text.count === 0}
        data-test="caption-preview-play" onClick={() => { setTicks(0); setPlaying(on => !on); }}>
        {playing ? <Square size={13} aria-hidden="true" /> : <Play size={13} aria-hidden="true" />}
      </button>
    </figcaption>
  </figure>;
}

// --- The section.

/** The gesture of a slider of the inspector's fields. */
type SliderGesture = NonNullable<NumberFieldProps['gesture']>;

/** Whether the engine refused a transaction as one that changes nothing: the end of a gesture that sends its last value again does. */
function changedNothing(error: unknown): boolean {
  if (!(error instanceof EngineError) || typeof error.data !== 'object' || error.data === null) return false;
  return (error.data as { reason?: unknown }).reason === 'empty';
}

/** A part of a style that it may have or not (its outline, its box): its heading with the switch that gives it or takes it away, and its fields where it has it. */
function StylePart({ part, label, on, onSwitch, children }: {
  part: 'outline' | 'box'; label: string; on: boolean; onSwitch(on: boolean): void; children: ReactNode;
}) {
  const locked = useContext(FieldsLocked);
  return <div className="inspector-title-part" data-section={`caption-${part}`}>
    <div className="inspector-section-row inspector-flag">
      <h3 className="inspector-section">{label}</h3>
      <input type="checkbox" role="switch" aria-label={label} title={label} checked={on} disabled={locked} data-test={`caption-${part}`}
        onChange={event => onSwitch(event.target.checked)} />
    </div>
    {on && children}
  </div>;
}

/**
 * The Style of the captions of a subtitle track, beneath the subtitle chosen in the inspector: Add Style or a preset where the track has
 * none; else the presets, the preview, the fields of the style and Clear Style. Nothing can be changed on a locked track.
 */
export function CaptionStyleSection({ bridge, session, revision, timeline, track, onApply, onProblem }: CaptionStyleSectionProps) {
  const words = useWords();
  const labels = words.label.studio.subtitles;
  const hints = words.hint.studio.subtitles;
  const fields = words.label.studio.inspector;
  const locked = useContext(FieldsLocked) || track.locked;
  const stored = styleOf(track);
  // What was sent last is shown, and the next change made on top of it, until the copy has taken it in (or a while has passed).
  const [held, hold] = useHeld<string | null>(stored === null ? null : JSON.stringify(writtenStyle(stored)));
  const style = held === null ? stored : held.value === null ? null : JSON.parse(held.value) as CaptionStyle;
  const gesture = useAudioGesture({
    bridge, session, revision, identity: `${timeline.id}/${track.id}/caption_style`, locked,
    // The end of a drag sends its last value again, which the engine finds changes nothing: the gesture is over all the same.
    onFailure: (error) => { if (!changedNothing(error)) onProblem(refusalOf(error, words.hint.studio).text); },
  });
  const now = useRef({ timeline, track, style, locked });
  now.current = { timeline, track, style, locked };
  const begun = useRef<CaptionStyle | null>(null);

  /** Give the track `next` as its style, or take its style away, as one step: nothing where it is so already, or while a slider is dragged. */
  const send = (next: CaptionStyle | null) => {
    const at = now.current;
    if (at.locked || gesture.active() || sameStyle(at.style, next)) return;
    hold(next === null ? null : JSON.stringify(writtenStyle(next)));
    void onApply([captionStyleOp(at.timeline.id, at.track.id, next)]);
  };
  /** The gesture of a slider whose value `to` gives the style `make(from, to)`, from the style at the press; a cancel puts that back. */
  const slide = (make: (from: CaptionStyle, to: number) => CaptionStyle): SliderGesture => ({
    start: () => {
      const at = now.current;
      if (at.locked || at.style === null || !gesture.start([captionStyleOp(at.timeline.id, at.track.id, at.style)])) return false;
      begun.current = at.style;
      return true;
    },
    preview: (to) => {
      const from = begun.current;
      if (from === null || !gesture.active()) return;
      gesture.preview([captionStyleOp(now.current.timeline.id, now.current.track.id, make(from, to))]);
    },
    end: () => { begun.current = null; gesture.end(); },
    cancel: () => { begun.current = null; gesture.cancel(); },
    active: gesture.active,
  });

  const chosen = presetOf(style);
  const presets = <div className="inspector-row inspector-row-wide" data-field="caption-presets">
    <span className="inspector-label">{labels.Presets}</span>
    <span className="inspector-segments" role="group" aria-label={labels.Presets} style={PRESETS_ROW} data-test="caption-presets"
      title={hints['A preset sets the look and the animation, and keeps the font and where the lines are.']}>
      {CAPTION_PRESETS.map(preset => <button key={preset} type="button" className="btn btn-quiet" aria-pressed={chosen === preset} disabled={locked}
        data-test={`caption-preset-${preset}`} onClick={() => send(withPreset(now.current.style, preset))}>{labels[ANIMATION_NAMES[preset]]}</button>)}
    </span>
  </div>;

  let body: ReactNode;
  if (style === null) {
    body = <>
      <p className="caption inspector-note" data-test="caption-style-plain">{hints['Without a style, the subtitles of this track are drawn as they always are.']}</p>
      {presets}
      <div className="inspector-actions">
        <button type="button" className="btn btn-quiet" disabled={locked} data-test="caption-style-add" onClick={() => send({ ...NEW_CAPTION_STYLE })}>
          <Plus size={14} aria-hidden="true" />{labels['Add Style']}
        </button>
      </div>
    </>;
  } else {
    const { width: across, height: down } = timeline;
    const letters = style.size * down;
    const [smallest, largest] = CAPTION_BOUNDS.size;
    const { outline, background: box } = style;
    const timed = track.cues.filter(cue => (cue.words?.length ?? 0) > 0).length;
    body = <>
      {presets}
      <CaptionPreview style={style} track={track} timeline={timeline} />
      <FontField name="caption-font" label={fields.font} value={style.font ?? ''} placeholder={fields.defaultFont}
        onCommit={font => send({ ...style, font: [...font].slice(0, LONGEST_FONT).join('') })} />
      <NumberField name="caption-size" label={fields.size} value={pixelsOf(style.size, down)} fallback={pixelsOf(NEW_CAPTION_STYLE.size, down)} unit="px"
        min={pixelsOf(smallest, down)} max={pixelsOf(largest, down)} digits={1} scrub={0.25}
        slider={{ min: Math.ceil(smallest * down), max: Math.floor(largest * down), step: 1 }}
        gesture={slide((from, to) => ({ ...from, size: shareOf(to, down, CAPTION_BOUNDS.size) }))}
        onCommit={to => send({ ...style, size: shareOf(to, down, CAPTION_BOUNDS.size) })} />
      <ColorField name="caption-color" label={fields.color} value={style.color} onCommit={color => send({ ...style, color })} />
      <ChoiceField<CaptionAnimation> name="caption-animation" label={labels.Animation} value={style.animation}
        options={ANIMATIONS.map(each => ({ value: each, label: labels[ANIMATION_NAMES[each]] }))} onCommit={animation => send({ ...style, animation })} />
      {usesHighlight(style.animation) && <ColorField name="caption-highlight" label={labels['Highlight Color']} value={style.highlight}
        onCommit={highlight => send({ ...style, highlight })} />}
      <StylePart part="outline" label={labels.Outline} on={outline != null}
        onSwitch={on => send({ ...style, outline: on ? outline ?? { ...NEW_OUTLINE } : undefined })}>
        {outline != null && <>
          <ColorField name="caption-outline-color" label={labels['Outline Color']} value={outline.color}
            onCommit={color => send({ ...style, outline: { ...outline, color } })} />
          <NumberField name="caption-outline-width" label={labels['Outline Width']} value={pixelsOf(outline.width * style.size, down)}
            fallback={pixelsOf(NEW_OUTLINE.width * style.size, down)} unit="px" min={0} max={pixelsOf(CAPTION_BOUNDS.outline[1] * style.size, down)}
            digits={1} scrub={0.05} slider={{ min: 0, max: pixelsOf(CAPTION_BOUNDS.outline[1] * style.size, down), step: 0.1 }}
            gesture={slide((from, to) => (from.outline == null ? from
              : { ...from, outline: { ...from.outline, width: shareOf(to, from.size * down, CAPTION_BOUNDS.outline) } }))}
            onCommit={to => send({ ...style, outline: { ...outline, width: shareOf(to, letters, CAPTION_BOUNDS.outline) } })} />
        </>}
      </StylePart>
      <StylePart part="box" label={labels.Box} on={box != null} onSwitch={on => send({ ...style, background: on ? box ?? { ...NEW_BOX } : undefined })}>
        {box != null && <>
          <ColorField name="caption-box-color" label={labels['Box Color']} value={box.color} onCommit={color => send({ ...style, background: { ...box, color } })} />
          <NumberField name="caption-box-opacity" label={labels['Box Opacity']} value={opacityOf(box.color)} fallback={opacityOf(NEW_BOX.color)} unit="%"
            min={0} max={100} digits={0} scrub={0.5} slider={{ min: 0, max: 100, step: 1 }}
            gesture={slide((from, to) => (from.background == null ? from
              : { ...from, background: { ...from.background, color: withOpacity(from.background.color, to) } }))}
            onCommit={to => send({ ...style, background: { ...box, color: withOpacity(box.color, to) } })} />
          <NumberField name="caption-box-padding" label={labels.Padding} value={pixelsOf(box.padding * style.size, down)}
            fallback={pixelsOf(NEW_BOX.padding * style.size, down)} unit="px" min={0} max={pixelsOf(CAPTION_BOUNDS.padding[1] * style.size, down)}
            digits={1} scrub={0.1} slider={{ min: 0, max: pixelsOf(CAPTION_BOUNDS.padding[1] * style.size, down), step: 0.5 }}
            gesture={slide((from, to) => (from.background == null ? from
              : { ...from, background: { ...from.background, padding: shareOf(to, from.size * down, CAPTION_BOUNDS.padding) } }))}
            onCommit={to => send({ ...style, background: { ...box, padding: shareOf(to, letters, CAPTION_BOUNDS.padding) } })} />
          <NumberField name="caption-box-radius" label={labels['Corner Radius']} value={pixelsOf(box.radius * style.size, down)}
            fallback={pixelsOf(NEW_BOX.radius * style.size, down)} unit="px" min={0} max={pixelsOf(CAPTION_BOUNDS.radius[1] * style.size, down)}
            digits={1} scrub={0.1} slider={{ min: 0, max: pixelsOf(CAPTION_BOUNDS.radius[1] * style.size, down), step: 0.5 }}
            gesture={slide((from, to) => (from.background == null ? from
              : { ...from, background: { ...from.background, radius: shareOf(to, from.size * down, CAPTION_BOUNDS.radius) } }))}
            onCommit={to => send({ ...style, background: { ...box, radius: shareOf(to, letters, CAPTION_BOUNDS.radius) } })} />
        </>}
      </StylePart>
      <NumberField name="caption-x" label={fields.positionX} value={pixelsOf(style.x, across)} fallback={pixelsOf(NEW_CAPTION_STYLE.x, across)} unit="px"
        min={0} max={across} digits={1} scrub={1} slider={{ min: 0, max: across, step: 1 }}
        gesture={slide((from, to) => ({ ...from, x: shareOf(to, across, CAPTION_BOUNDS.place) }))}
        onCommit={to => send({ ...style, x: shareOf(to, across, CAPTION_BOUNDS.place) })} />
      <NumberField name="caption-y" label={fields.positionY} value={pixelsOf(style.y, down)} fallback={pixelsOf(NEW_CAPTION_STYLE.y, down)} unit="px"
        min={0} max={down} digits={1} scrub={1} slider={{ min: 0, max: down, step: 1 }}
        gesture={slide((from, to) => ({ ...from, y: shareOf(to, down, CAPTION_BOUNDS.place) }))}
        onCommit={to => send({ ...style, y: shareOf(to, down, CAPTION_BOUNDS.place) })} />
      <SegmentField name="caption-align" label={fields.align} value={style.align} onCommit={align => send({ ...style, align })} options={[
        { value: 'left', label: fields.alignLeft, icon: <AlignLeft size={14} /> },
        { value: 'center', label: fields.alignCenter, icon: <AlignCenter size={14} /> },
        { value: 'right', label: fields.alignRight, icon: <AlignRight size={14} /> },
      ]} />
      <div className="inspector-row" data-field="caption-timed">
        <span className="inspector-label">{labels['Subtitles with Timed Words']}</span>
        <span className="inspector-value mono" data-test="caption-timed">{`${timed} / ${track.cues.length}`}</span>
      </div>
      {style.animation !== 'none' && <p className="caption inspector-note" data-test="caption-words-note">
        {hints['Words are animated as they are said only in subtitles made by Create Subtitles from Audio. A subtitle whose text or timing is changed by hand is drawn whole.']}
      </p>}
      <p className="caption inspector-note" data-test="caption-burn-note">
        {hints['To export the style shown in the viewer, select one track and turn on Burn into video. SRT files contain text only.']}
      </p>
      <div className="inspector-actions">
        <button type="button" className="btn btn-quiet" disabled={locked} data-test="caption-style-clear" onClick={() => send(null)}>
          <Eraser size={14} aria-hidden="true" />{labels['Clear Style']}
        </button>
      </div>
    </>;
  }
  return <FieldsLocked.Provider value={locked}>
    <section className="inspector-ai inspector-caption-style" aria-label={labels['Caption Style']} data-track={track.id}
      data-styled={style !== null || undefined} data-test="caption-style-section">
      <h3 className="inspector-section">{labels['Caption Style']}</h3>
      {body}
    </section>
  </FieldsLocked.Provider>;
}

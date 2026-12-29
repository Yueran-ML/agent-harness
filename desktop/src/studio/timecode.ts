/**
 * Frames, rates and times as the studio writes them: timecode of `HH:MM:SS:FF`, rates as an
 * editor writes them (25, 29.97, 23.976), and the facts of media in a line.
 *
 * Timecode is counted as the engine counts it (`engine/crates/model/src/timecode.rs`): a second
 * of it has the rate rounded to a whole number of frames, and drop-frame timecode, which only
 * 29.97 frames a second and its whole multiples have, passes over two numbers (four at 59.94) at
 * the start of every minute but each tenth and is written with a `;` before its frames.
 *
 * A timeline starts at a timecode of its own (`start_timecode`), and everything that says where a
 * frame of it lies says so from there: frame `k` is the timecode `k` frames after the start. What
 * writes the frames of a timeline is given its `Clock` (`clockOf`), the rate with that start, in
 * the place of its rate; media, and anything given a rate alone, counts from `00:00:00:00`
 * without drop-frame, as it always did.
 */
import type { Clip, Media, Rate, Time, Timecode, Timeline } from './engine';

/** The rate that a source of sound alone is played at where the project has no timeline (see engine/PROTOCOL.md). */
export const SOUND_RATE: Rate = { num: 25, den: 1 };

/** The whole number of frames that a second of timecode counts: 30 for 29.97, 24 for 23.976. */
export function nominalFps(rate: Rate): number {
  if (!(rate.num > 0) || !(rate.den > 0)) return 25;
  return Math.max(1, Math.round(rate.num / rate.den));
}

const two = (value: number) => String(value).padStart(2, '0');

/**
 * The rate of a timeline with the timecode of its first frame: what the frames of a timeline are
 * written by. It is a rate, and is given wherever one is taken; `timecode` reads the start from
 * it. It is for writing timecode only: an operation is given the rate of the project, never this.
 */
export interface Clock extends Rate { start?: Timecode }

/** The clock of a timeline: its rate, and the timecode that it starts at where it says one. */
export function clockOf(timeline: Pick<Timeline, 'rate' | 'start_timecode'>): Clock {
  const start = timeline.start_timecode;
  return start === undefined ? timeline.rate : { num: timeline.rate.num, den: timeline.rate.den, start: { frame: start.frame, drop_frame: start.drop_frame ?? false } };
}

/** How many numbers drop-frame timecode passes over at the start of a minute at a rate: 2 for each 30 frames of a second of timecode. */
const dropped = (rate: Rate) => 2 * Math.floor(nominalFps(rate) / 30);

/** How many frames 24 hours of timecode have at a rate, dropping frames or not (`Timecode::frames_a_day`). */
export function framesADay(rate: Rate, dropFrame: boolean): number {
  const whole = nominalFps(rate) * 86400;
  return dropFrame ? whole - dropped(rate) * (1440 - 144) : whole;
}

/**
 * A timecode as it is written at a rate (`Timecode::text`): `HH:MM:SS:FF`, with a `;` before the
 * frames where it drops frames and the rate does, and three digits of frames above 100 frames a
 * second. A number out of the day is written as the one within it.
 */
export function timecodeText(code: Timecode, rate: Rate): string {
  const fps = nominalFps(rate);
  const drop = (code.drop_frame ?? false) && dropsFrames(rate);
  const day = framesADay(rate, drop);
  let number = ((Math.floor(code.frame) % day) + day) % day;
  if (drop) {
    // The numbers passed over before this frame are put back, so that it is counted as timecode that drops none is.
    const by = dropped(rate);
    const aMinute = fps * 60 - by;
    const tenMinutes = fps * 600 - by * 9;
    const whole = Math.floor(number / tenMinutes);
    const rest = number % tenMinutes;
    number += by * 9 * whole;
    if (rest >= by) number += by * Math.floor((rest - by) / aMinute);
  }
  const frames = number % fps;
  const seconds = Math.floor(number / fps);
  return `${two(Math.floor(seconds / 3600))}:${two(Math.floor(seconds / 60) % 60)}:${two(seconds % 60)}${drop ? ';' : ':'}${String(frames).padStart(fps > 100 ? 3 : 2, '0')}`;
}

/**
 * The timecode that a text writes at a rate (`Timecode::parse`): `HH:MM:SS:FF`, or `HH:MM:SS;FF`
 * for one that drops frames. Null where it is not one: other characters, an hour from 24 on, a
 * minute or a second from 60 on, or more frames than a second has. One written with a `;` at a
 * rate that drops no frames is read as not dropping any.
 */
export function parseTimecode(text: string, rate: Rate): Required<Timecode> | null {
  const written = /^(\d{2}):(\d{2}):(\d{2})([:;])(\d{2,3})$/.exec(text.normalize('NFKC').trim());
  if (!written) return null;
  const [hours, minutes, seconds, frames] = [written[1], written[2], written[3], written[5]].map(Number);
  const fps = nominalFps(rate);
  if (hours >= 24 || minutes >= 60 || seconds >= 60 || frames >= fps) return null;
  const drop = written[4] === ';' && dropsFrames(rate);
  return { frame: labelled(hours, minutes, seconds, frames, rate, drop), drop_frame: drop };
}

/** The number of the frame that is labelled so, of timecode that drops frames or does not. */
function labelled(hours: number, minutes: number, seconds: number, frames: number, rate: Rate, drop: boolean): number {
  const all = hours * 60 + minutes;
  const count = (all * 60 + seconds) * nominalFps(rate) + frames;
  return drop ? count - dropped(rate) * (all - Math.floor(all / 10)) : count;
}

/**
 * `01:00:00:00` at a rate, without drop-frame: where a new timeline starts, as one of DaVinci Resolve does (the
 * engine's `Timecode::hour`). A client that makes a timeline gives it this; the engine gives a timeline nothing that
 * it is not told, and one written without `start_timecode` starts at `00:00:00:00`.
 */
export function hourTimecode(rate: Rate): Required<Timecode> {
  return { frame: nominalFps(rate) * 3600, drop_frame: false };
}

/** The timecode of the first frame of a timeline: what it says, or `00:00:00:00` without drop-frame where it says none. */
export function startTimecode(timeline: Pick<Timeline, 'start_timecode'>): Required<Timecode> {
  return { frame: timeline.start_timecode?.frame ?? 0, drop_frame: timeline.start_timecode?.drop_frame ?? false };
}

/** Whether timecode may drop frames at a rate: 29.97 frames a second and its whole multiples (59.94, 119.88) only. */
export function dropsFrames(rate: Rate): boolean {
  return rate.num > 0 && rate.den > 0 && (rate.num * 1001) % (rate.den * 30000) === 0;
}

/** The name that a clip is shown by: its own, or that of its media, or none where it has neither (a title, a colour). */
export function clipName(clip: Pick<Clip, 'name' | 'source'>, media: readonly Media[]): string | null {
  if (clip.name != null) return clip.name;
  const source = clip.source;
  return source.kind === 'media' ? media.find(each => each.id === source.media)?.name ?? null : null;
}

/**
 * The timecode of a frame, `HH:MM:SS:FF`. Given a rate alone it is counted from frame 0 without
 * dropping frames, 30 or 60 frames to a second of timecode at 29.97 and 59.94, as media is
 * counted. Given the clock of a timeline, it is the timecode that many frames after the start
 * of the timeline, written dropping frames where the timeline does.
 */
export function timecode(frame: number, rate: Clock): string {
  const whole = Math.max(0, Math.floor(frame));
  if (rate.start !== undefined) return timecodeText({ frame: rate.start.frame + whole, drop_frame: rate.start.drop_frame }, rate);
  const fps = nominalFps(rate);
  const frames = whole % fps;
  const seconds = Math.floor(whole / fps);
  return `${two(Math.floor(seconds / 3600))}:${two(Math.floor(seconds / 60) % 60)}:${two(seconds % 60)}:${two(frames)}`;
}

/**
 * How long so many frames last, as timecode: counted from nothing, whatever the timeline starts
 * at, and written with a `;` where the timeline drops frames.
 */
export function durationCode(frames: number, rate: Clock): string {
  if (rate.start?.drop_frame !== true) return timecode(frames, { num: rate.num, den: rate.den });
  return timecodeText({ frame: Math.max(0, Math.floor(frames)), drop_frame: true }, rate);
}

/**
 * How many frames a duration typed as timecode lasts: digits fill it from its frames up, as a
 * timecode typed into Go To Timecode (`enteredFrame`), counted from nothing whatever the timeline
 * starts at, and as drop-frame timecode where the timeline drops frames. Null where the text is
 * not one, and for one with a sign.
 */
export function enteredDuration(text: string, rate: Clock): number | null {
  if (/^\s*[+-]/.test(text)) return null;
  const drops = rate.start?.drop_frame === true && dropsFrames(rate);
  return enteredFrame(text, 0, drops ? { num: rate.num, den: rate.den, start: { frame: 0, drop_frame: true } } : { num: rate.num, den: rate.den });
}

/**
 * The timecode at the rate `to` that is written as `code` is at the rate `from`: what a timeline
 * starts at when its rate is changed, so that one that started at `01:00:00:00` still does. It
 * drops frames only where it did and the new rate does; frames that a second of the new rate
 * does not have are its last.
 */
export function timecodeAtRate(code: Timecode, from: Rate, to: Rate): Required<Timecode> {
  const written = /^(\d+):(\d+):(\d+)[:;](\d+)$/.exec(timecodeText(code, from));
  const [hours, minutes, seconds, frames] = written ? written.slice(1).map(Number) : [0, 0, 0, 0];
  const drop = (code.drop_frame ?? false) && dropsFrames(from) && dropsFrames(to);
  return { frame: Math.max(0, labelled(hours, minutes, seconds, Math.min(frames, nominalFps(to) - 1), to, drop)), drop_frame: drop };
}

/**
 * The timecode that a text typed for the start of a timeline says at a rate, dropping frames or
 * not as `dropFrame` asks and the rate allows: `HH:MM:SS:FF` with `:` or `;` before the frames,
 * whichever is typed. Null where it is not a timecode of the day.
 */
export function enteredStart(text: string, rate: Rate, dropFrame: boolean): Required<Timecode> | null {
  const read = parseTimecode(text.normalize('NFKC').trim().replace(';', ':'), rate);
  if (read === null) return null;
  const drop = dropFrame && dropsFrames(rate);
  if (!drop) return read;
  const written = /^(\d{2}):(\d{2}):(\d{2}):(\d{2,3})$/.exec(text.normalize('NFKC').trim().replace(';', ':'))!;
  const [hours, minutes, seconds, frames] = written.slice(1).map(Number);
  return { frame: Math.max(0, labelled(hours, minutes, seconds, frames, rate, true)), drop_frame: true };
}

/** A rate as an editor writes it: 25, 29.97, 59.94, 23.976. */
export function rateText(rate: Rate): string {
  if (!(rate.den > 0)) return '0';
  return String(Number((rate.num / rate.den).toFixed(3)));
}

/**
 * The frame that an Out point marks, which is the last frame of the range and is in it, as in
 * DaVinci Resolve, where the Out point is the last frame of a clip (Reference Manual 20, pp. 760,
 * 824): a mark Out is kept as where the range ends, the frame after it (half open, as the engine
 * takes every range), and is shown as the frame before that.
 */
export function outFrame(end: number): number {
  return Math.max(0, Math.floor(end) - 1);
}

/** How many frames a time lasts at a rate, rounded as the engine counts the frames of media. */
export function framesOf(time: Time, rate: Rate): number {
  if (!(time.scale > 0) || !(rate.den > 0)) return 0;
  return Math.max(0, Math.round((time.ticks / time.scale) * (rate.num / rate.den)));
}

/** The rate that the frames of media are numbered at: that of its picture, or for sound alone that of the first timeline. */
export function rateOf(media: Media | null | undefined, timelines: readonly { rate: Rate }[] = []): Rate {
  return media?.facts.video?.rate ?? timelines[0]?.rate ?? SOUND_RATE;
}

/** The name of the file of media, from its path as the system writes it. */
export function fileName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts.at(-1) ?? path;
}

/**
 * The frame that a timecode typed into Go To Timecode asks for (Reference Manual 20, pp. 3746–3747):
 * digits fill the timecode from its frames up (`1000` is 00:00:10:00), a `.` stands for two zeros,
 * and a leading `+` or `-` moves from `frame` by that much. Colons may be typed or left out. Null
 * where the text is not one.
 *
 * Given the clock of a timeline, a timecode that is typed whole is read against the start of the
 * timeline, and as drop-frame timecode where the timeline drops frames: `01:00:10:00` on a
 * timeline that starts at one hour is ten seconds in, and one before the start is the first
 * frame. A move by `+` or `-` counts so many hours, minutes, seconds and frames, as it did.
 */
export function enteredFrame(text: string, frame: number, rate: Clock): number | null {
  const entry = /^([+-]?)([0-9.:;]+)$/.exec(text.normalize('NFKC').replace('−', '-').replace(/\s+/g, ''));
  if (!entry) return null;
  const fps = nominalFps(rate);
  const width = fps > 100 ? 3 : 2;
  const raw = entry[2];
  const digits = raw.replace(/[:;]/g, '').replace(/\./g, (_, at: number) => at === raw.length - 1 ? '0'.repeat(width) : '00');
  if (!digits || digits.length > 6 + width) return null;
  const frameDigits = Math.min(width, raw.match(/[:;](\d+)$/)?.[1].length ?? width);
  const [hours, minutes, seconds] = digits.slice(0, -frameDigits).padStart(6, '0').match(/../g)!.map(Number);
  const frames = Number(digits.slice(-frameDigits));
  const count = ((hours * 60 + minutes) * 60 + seconds) * fps + frames;
  if (entry[1] === '+') return Math.max(0, frame + count);
  if (entry[1] === '-') return Math.max(0, frame - count);
  // A timecode typed whole is read against the start of the timeline, and as drop-frame timecode where the timeline drops frames.
  if (rate.start === undefined) return count;
  return Math.max(0, labelled(hours, minutes, seconds, frames, rate, rate.start.drop_frame === true && dropsFrames(rate)) - rate.start.frame);
}

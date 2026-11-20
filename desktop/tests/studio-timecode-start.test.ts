/**
 * Timecode as the pages write it (`src/studio/timecode.ts`), held to the values that the engine's
 * own tests hold `Timecode` to (`engine/crates/model/src/timecode.rs`): drop-frame timecode, the
 * day, what is read back, and the frames of a timeline counted from the timecode that it starts at.
 */
import { describe, expect, it } from 'vitest';
import type { Rate, Timecode, Timeline } from '../src/studio/engine';
import {
  clockOf, dropsFrames, durationCode, enteredDuration, enteredFrame, enteredStart, framesADay, hourTimecode, nominalFps, parseTimecode,
  timecode, timecodeAtRate, timecodeText,
} from '../src/studio/timecode';

const rate = (num: number, den: number): Rate => ({ num, den });
const PAL = rate(25, 1);
const NTSC = rate(30000, 1001);
const NTSC_60 = rate(60000, 1001);
const drop = (frame: number): Required<Timecode> => ({ frame, drop_frame: true });
const plain = (frame: number): Required<Timecode> => ({ frame, drop_frame: false });
const starting = (at: Rate, start?: Timecode): Pick<Timeline, 'rate' | 'start_timecode'> => ({ rate: at, ...(start ? { start_timecode: start } : {}) });

describe('timecode as the engine counts it', () => {
  it('has the rate rounded to a whole number of frames in a second', () => {
    expect([PAL, NTSC, rate(24000, 1001), NTSC_60, rate(120000, 1001), rate(1, 3)].map(nominalFps)).toEqual([25, 30, 24, 60, 120, 1]);
  });

  it('drops frames only at 29.97 and its whole multiples', () => {
    for (const dropping of [NTSC, NTSC_60, rate(120000, 1001), rate(60000, 2002)]) expect(dropsFrames(dropping), JSON.stringify(dropping)).toBe(true);
    for (const whole of [rate(24000, 1001), PAL, rate(30, 1), rate(60, 1), rate(48000, 1001), rate(15000, 1001)]) expect(dropsFrames(whole), JSON.stringify(whole)).toBe(false);
  });

  // The table of the engine's tests: a number, the rate, and what it is written as.
  const written: [Required<Timecode>, Rate, string][] = [
    [plain(0), PAL, '00:00:00:00'],
    [plain(25 * 3661 + 7), PAL, '01:01:01:07'],
    [plain(30), NTSC, '00:00:01:00'],
    [plain(1800), NTSC, '00:01:00:00'],
    [plain(120 * 61 + 119), rate(120, 1), '00:01:01:119'],
    [plain(86400), rate(24, 1), '01:00:00:00'],
    [plain(108000), NTSC, '01:00:00:00'],
    // SMPTE ST 12-1: 00:00:59;29 is followed by 00:01:00;02.
    [drop(1799), NTSC, '00:00:59;29'],
    [drop(1800), NTSC, '00:01:00;02'],
    // The tenth minute keeps its first numbers.
    [drop(17981), NTSC, '00:09:59;29'],
    [drop(17982), NTSC, '00:10:00;00'],
    [drop(17982 + 1800), NTSC, '00:11:00;02'],
    // An hour of it is an hour of the clock.
    [drop(107892), NTSC, '01:00:00;00'],
    // At 59.94 it passes over four.
    [drop(3599), NTSC_60, '00:00:59;59'],
    [drop(3600), NTSC_60, '00:01:00;04'],
    [drop(215784), NTSC_60, '01:00:00;00'],
    [drop(2589407), NTSC, '23:59:59;29'],
    // A number out of the day is written as the one within it.
    [plain(2160000 + 26), PAL, '00:00:01:01'],
    // One that says it drops frames at a rate that drops none does not.
    [drop(90000), PAL, '01:00:00:00'],
  ];
  it.each(written)('writes %j at %j as %s', (code, at, text) => {
    expect(timecodeText(code, at)).toBe(text);
  });

  it('reads a timecode as libav writes it', () => {
    expect(parseTimecode('01:00:00:00', PAL)).toEqual(plain(90000));
    expect(parseTimecode('01:00:00;00', NTSC)).toEqual(drop(107892));
    expect(parseTimecode('00:59:59;28', NTSC)).toEqual(drop(107890));
    expect(parseTimecode('10:20:30:12', PAL)).toEqual(plain(930762));
    // A `;` at a rate that drops no frames says nothing.
    expect(parseTimecode('01:00:00;00', PAL)).toEqual(plain(90000));
    // A number that is passed over is the one that it would be counted to.
    expect(parseTimecode('00:01:00;00', NTSC)).toEqual(drop(1798));
    expect(parseTimecode(' 00:00:01:00 ', PAL)).toEqual(plain(25));
    for (const wrong of ['', '01:00:00', '1:00:00:00', '01:00:00:0', '24:00:00:00', '00:60:00:00', '00:00:60:00', '00:00:00:25', '-0:00:00:00',
      '00:00:00:00:00', 'aa:00:00:00', '00;00;00;00']) expect(parseTimecode(wrong, PAL), wrong).toBeNull();
  });

  it('reads back the number that writes a timecode, about every minute and through the day', () => {
    const cases: [Rate, boolean][] = [[PAL, false], [rate(24000, 1001), false], [NTSC, false], [NTSC, true], [NTSC_60, true], [rate(120000, 1001), true]];
    for (const [at, dropping] of cases) {
      const day = framesADay(at, dropping);
      const frames = new Set<number>([day - 1]);
      // Every frame about the minutes of the first hour and a half, and a stride through the day.
      for (let minute = 0; minute <= 90; minute++) {
        const about = minute * nominalFps(at) * 60;
        for (let frame = Math.max(0, about - 130); frame < Math.min(day, about + 130); frame++) frames.add(frame);
      }
      for (let frame = 0; frame < day; frame += 7919) frames.add(frame);
      for (const frame of frames) {
        const text = timecodeText({ frame, drop_frame: dropping }, at);
        const read = parseTimecode(text, at);
        if (read?.frame !== frame || read.drop_frame !== dropping) throw new Error(`${text} at ${at.num}/${at.den} is read as ${JSON.stringify(read)}, not as ${frame}`);
      }
    }
  });

  it('never writes a number that drop-frame timecode passes over', () => {
    for (let frame = 0; frame < 40000; frame++) {
      const [, minutes, seconds, frames] = timecodeText(drop(frame), NTSC).split(/[:;]/).map(Number);
      if (seconds === 0 && frames < 2 && minutes % 10 !== 0) throw new Error(`frame ${frame} is written ${timecodeText(drop(frame), NTSC)}`);
    }
  });

  it('ends a day where it began', () => {
    expect(framesADay(PAL, false)).toBe(2160000);
    expect(framesADay(NTSC, false)).toBe(2592000);
    expect(framesADay(NTSC, true)).toBe(2589408);
    expect(timecodeText(drop(2589408), NTSC)).toBe('00:00:00;00');
    expect(timecodeText(plain(-1), PAL)).toBe('23:59:59:24');
  });
});

describe('the frames of a timeline, counted from the timecode that it starts at', () => {
  it('counts from 00:00:00:00 without drop-frame where it is given a rate alone, as it always did', () => {
    expect(timecode(0, PAL)).toBe('00:00:00:00');
    expect(timecode(90007, PAL)).toBe('01:00:00:07');
    expect(timecode(1800, NTSC)).toBe('00:01:00:00');
    expect(timecode(-3, PAL)).toBe('00:00:00:00');
    expect(timecode(12.9, PAL)).toBe('00:00:00:12');
  });

  it('gives the rate itself as the clock of a timeline that says no start', () => {
    const timeline = starting(PAL);
    expect(clockOf(timeline)).toBe(timeline.rate);
    expect(clockOf(starting(PAL, hourTimecode(PAL)))).toEqual({ num: 25, den: 1, start: { frame: 90000, drop_frame: false } });
    // The engine may leave `drop_frame` out: it is then not.
    expect(clockOf(starting(PAL, { frame: 50 }))).toEqual({ num: 25, den: 1, start: { frame: 50, drop_frame: false } });
  });

  it('writes frame k as the timecode k frames after the start', () => {
    const hour = clockOf(starting(PAL, hourTimecode(PAL)));
    expect(timecode(0, hour)).toBe('01:00:00:00');
    expect(timecode(125, hour)).toBe('01:00:05:00');
    expect(timecode(90000, hour)).toBe('02:00:00:00');
    const film = clockOf(starting(rate(24000, 1001), hourTimecode(rate(24000, 1001))));
    expect(timecode(24, film)).toBe('01:00:01:00');
  });

  it('writes a `;` and passes over the numbers where the timeline drops frames', () => {
    const dropping = clockOf(starting(NTSC, drop(107892)));
    expect(timecode(0, dropping)).toBe('01:00:00;00');
    expect(timecode(1799, dropping)).toBe('01:00:59;29');
    expect(timecode(1800, dropping)).toBe('01:01:00;02');
    expect(timecode(17982, dropping)).toBe('01:10:00;00');
    // The same frames of a timeline of 29.97 that drops none.
    const whole = clockOf(starting(NTSC, hourTimecode(NTSC)));
    expect(timecode(1800, whole)).toBe('01:01:00:00');
  });

  it('goes on into the next day', () => {
    const late = clockOf(starting(PAL, plain(2159999)));
    expect(timecode(0, late)).toBe('23:59:59:24');
    expect(timecode(1, late)).toBe('00:00:00:00');
  });

  it('reads a timecode typed whole against the start, and a move from where the playhead is', () => {
    const hour = clockOf(starting(PAL, hourTimecode(PAL)));
    expect(enteredFrame('01:00:10:00', 0, hour)).toBe(250);
    expect(enteredFrame('01001000', 0, hour)).toBe(250);
    // One before the start is the first frame.
    expect(enteredFrame('00:59:00:00', 40, hour)).toBe(0);
    expect(enteredFrame('+100', 50, hour)).toBe(75);
    expect(enteredFrame('-100', 50, hour)).toBe(25);
    expect(enteredFrame('nothing', 0, hour)).toBeNull();
    // Given a rate alone, it counts from 00:00:00:00, as it did.
    expect(enteredFrame('01:00:10:00', 0, PAL)).toBe(90250);
    // Every timecode that the timeline writes is read back as its frame.
    for (const frame of [0, 1, 24, 25, 1499, 1500, 89999, 90000]) expect(enteredFrame(timecode(frame, hour), 7, hour)).toBe(frame);
  });

  it('reads a timecode typed on a timeline that drops frames as drop-frame timecode', () => {
    const dropping = clockOf(starting(NTSC, drop(107892)));
    expect(enteredFrame('01:01:00;02', 0, dropping)).toBe(1800);
    expect(enteredFrame('01:01:00:02', 0, dropping)).toBe(1800);
    for (const frame of [0, 1, 1799, 1800, 1801, 17981, 17982, 107891, 107892]) expect(enteredFrame(timecode(frame, dropping), 3, dropping)).toBe(frame);
  });

  it('writes how long something lasts from nothing, whatever the timeline starts at', () => {
    const hour = clockOf(starting(PAL, hourTimecode(PAL)));
    expect(durationCode(125, hour)).toBe('00:00:05:00');
    expect(durationCode(125, PAL)).toBe('00:00:05:00');
    const dropping = clockOf(starting(NTSC, drop(107892)));
    expect(durationCode(1800, dropping)).toBe('00:01:00;02');
    expect(enteredDuration('500', hour)).toBe(125);
    expect(enteredDuration('00:00:05:00', hour)).toBe(125);
    expect(enteredDuration('00:01:00;02', dropping)).toBe(1800);
    expect(enteredDuration('+5', hour)).toBeNull();
    expect(enteredDuration('five', hour)).toBeNull();
  });
});

describe('the timecode that a timeline starts at, as it is set', () => {
  it('is read from what is typed, dropping frames only where it is asked to and the rate can', () => {
    expect(enteredStart('01:00:00:00', PAL, false)).toEqual(plain(90000));
    expect(enteredStart('01:00:00:00', NTSC, true)).toEqual(drop(107892));
    expect(enteredStart('01:00:00;00', NTSC, false)).toEqual(plain(108000));
    expect(enteredStart('01:00:00;00', PAL, true)).toEqual(plain(90000));
    expect(enteredStart('00:00:00:00', PAL, false)).toEqual(plain(0));
    for (const wrong of ['', 'one hour', '24:00:00:00', '01:00:00:25', '1:0:0:0']) expect(enteredStart(wrong, PAL, false), wrong).toBeNull();
  });

  it('is written the same at another rate', () => {
    expect(timecodeAtRate(hourTimecode(PAL), PAL, rate(24, 1))).toEqual(plain(86400));
    expect(timecodeAtRate(drop(107892), NTSC, PAL)).toEqual(plain(90000));
    expect(timecodeAtRate(drop(107892), NTSC, NTSC_60)).toEqual(drop(215784));
    expect(timecodeAtRate(plain(108000), NTSC, NTSC_60)).toEqual(plain(216000));
    // Frames that a second of the new rate does not have are its last.
    expect(timecodeAtRate(plain(29), rate(30, 1), PAL)).toEqual(plain(24));
    expect(timecodeText(timecodeAtRate(plain(90000 + 12), PAL, rate(50, 1)), rate(50, 1))).toBe('01:00:00:12');
  });
});

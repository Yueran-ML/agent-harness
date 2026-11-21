/**
 * Many media for a bin, made of a seed: the same count and seed give the same media, whatever
 * machine makes them. For the replay in a browser (`?pool=5000`, see `mock.ts`) and for the tests
 * of the pool of a large project; no file of them is anywhere.
 *
 * They are as a shoot leaves them: clips named by camera, reel and clip, with their reels and
 * timecodes; interviews named in Chinese and in Japanese; sound alone; and stills. About seven in
 * ten have a picture that moves, most of those with sound.
 *
 * The engine has a generator of whole large projects of its own (task P1 of phase 6, branch
 * `s6-bench`), which this one does not read. The two are to be one: once that generator can write
 * a project as JSON, the replay and these tests should read a project that it wrote (a fixture
 * under `desktop/tests/fixtures`, made by its seed) in the place of `largeBin`, so that the page
 * and the engine are measured on the same media; `largeBin` then stays only where a test wants a
 * count of its own.
 */
import type { Media, Rate } from '../engine';

/** A generator of numbers from 0 up to and not with 1, the same for the same seed (mulberry32). */
function numbers(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = state;
    mixed = Math.imul(mixed ^ (mixed >>> 15), mixed | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

const RATES: readonly Rate[] = [{ num: 24000, den: 1001 }, { num: 24, den: 1 }, { num: 25, den: 1 }, { num: 30000, den: 1001 }, { num: 50, den: 1 }, { num: 60000, den: 1001 }];
const SIZES: readonly (readonly [width: number, height: number])[] = [[3840, 2160], [1920, 1080], [4096, 2160], [1280, 720]];
const PICTURES: readonly (readonly [codec: string, bits: number, extension: string])[] = [['prores', 10, 'mov'], ['h264', 8, 'mp4'], ['hevc', 10, 'mp4'], ['dnxhd', 10, 'mxf']];
const STILLS: readonly (readonly [codec: string, bits: number, extension: string])[] = [['mjpeg', 8, 'jpg'], ['png', 16, 'png'], ['tiff', 16, 'tif']];
const SOUNDS: readonly (readonly [codec: string, extension: string])[] = [['pcm_s24le', 'wav'], ['aac', 'm4a'], ['mp3', 'mp3']];
/** What the clips that are not named by their camera are named: an interview, in Chinese and in Japanese. */
const SPOKEN: readonly string[] = ['采访', 'インタビュー'];

const padded = (number: number, digits: number): string => String(number).padStart(digits, '0');

/**
 * `count` media in `bin` (the master bin where null), with the ids `m<first>` on. The same `count`,
 * `seed`, `bin` and `first` give the same media.
 */
export function largeBin({ count, seed = 1, bin = null, first = 1 }: { count: number; seed?: number; bin?: string | null; first?: number }): Media[] {
  const next = numbers(seed);
  const pick = <T>(of: readonly T[]): T => of[Math.floor(next() * of.length)];
  const media: Media[] = [];
  for (let at = 0; at < count; at += 1) {
    const id = `m${first + at}`;
    const identity = { size: 1_000_000 + Math.floor(next() * 4_000_000_000), modified_us: 1_790_000_000_000_000 + at * 1_000_000, digest: padded(at, 8).repeat(8) };
    const kind = next();
    if (kind < 0.7) {
      // A picture that moves: a clip of a camera, or one in twenty an interview.
      const [codec, bits, extension] = pick(PICTURES);
      const [width, height] = pick(SIZES);
      const rate = pick(RATES);
      const frames = 24 + Math.floor(next() * 7200);
      const reel = `${'ABCD'[Math.floor(next() * 4)]}${padded(1 + Math.floor(next() * 40), 3)}`;
      const spoken = next() < 0.05 ? pick(SPOKEN) : null;
      const name = spoken === null ? `${reel}_C${padded(at + 1, 5)}.${extension}` : `${spoken}_${padded(at + 1, 5)}.${extension}`;
      const sound = next() < 0.8;
      media.push({
        id, name, bin, mark_in: null, mark_out: null, path: `D:\\shoot\\${reel}\\${name}`, identity,
        facts: {
          duration: { ticks: frames * rate.den, scale: rate.num },
          video: { width, height, rate, codec, bits, rotation: next() < 0.03 ? 90 : 0 },
          audio: sound ? { rate: 48000, channels: next() < 0.8 ? 2 : 6, codec: 'pcm_s24le' } : null,
          timecode: { frame: Math.floor(next() * 2_000_000) },
          reel,
        },
      });
    } else if (kind < 0.85) {
      const [codec, extension] = pick(SOUNDS);
      const name = `SND_${padded(at + 1, 5)}.${extension}`;
      media.push({
        id, name, bin, mark_in: null, mark_out: null, path: `D:\\shoot\\sound\\${name}`, identity,
        facts: { duration: { ticks: 48000 * (1 + Math.floor(next() * 600)), scale: 48000 }, video: null, audio: { rate: 48000, channels: next() < 0.5 ? 1 : 2, codec } },
      });
    } else {
      const [codec, bits, extension] = pick(STILLS);
      const name = `IMG_${padded(at + 1, 5)}.${extension}`;
      const upright = next() < 0.3;
      media.push({
        id, name, bin, mark_in: null, mark_out: null, path: `D:\\shoot\\stills\\${name}`, identity,
        facts: {
          duration: { ticks: 1, scale: 25 },
          video: { still: true, width: upright ? 4000 : 6000, height: upright ? 6000 : 4000, rate: { num: 25, den: 1 }, codec, bits, rotation: 0 },
          audio: null,
        },
      });
    }
  }
  return media;
}

/**
 * That the table of the Deliver page (`src/studio/deliver/formats.ts`) says what `engine/PROTOCOL.md` says of which file holds
 * which codec of picture and of sound, of the profiles, the encoders and the rates, and what the shell lets through
 * (`electron/main.cjs`): the page offers only what the table has, so the table may not drift from either.
 */
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import type { RenderCodec } from '../src/studio/engine';
import {
  ALPHA_PROFILES, carriesVivid, defaultSoundOf, ENCODERS, encodersOf, FILM_FILES, filmsOf, isFilm, PICTURE_CODECS, PICTURE_FILES, pictureCodecsOf, PROFILE_NAMES, PROFILES,
  RATE_CONTROL, SOUND_BITRATES, SOUND_CODECS, SOUND_FILES, SOUND_HELD, SOUND_RATES, soundCodecsOf, soundFilesOf, subtitleFormatsOf, takesBitrate, twoChannelsAtMost,
  type DeliverFile, type SoundCodec,
} from '../src/studio/deliver/formats';

const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8');
const protocol = read('../../engine/PROTOCOL.md');
/** The protocol as one line of single blanks, for the sentences that go over several lines. */
const flat = protocol.replace(/\s+/g, ' ');
const shell = read('../electron/main.cjs');

/** The cells of a row of a table of Markdown. */
function cells(line: string): string[] | null {
  const row = line.trim();
  if (!row.startsWith('|') || !row.endsWith('|')) return null;
  return row.slice(1, -1).split(/(?<!\\)\|/).map(cell => cell.trim());
}
/** The rows of the table whose header begins with these cells, the header first. */
function table(header: string[]): string[][] {
  const lines = protocol.split('\n');
  const at = lines.findIndex((line) => { const head = cells(line); return head !== null && header.every((cell, i) => head[i] === cell); });
  expect(at, header.join(' | ')).toBeGreaterThan(-1);
  const rows = [cells(lines[at])!];
  for (let next = at + 2; next < lines.length && cells(lines[next]); next++) rows.push(cells(lines[next])!);
  return rows;
}
const sorted = <T,>(values: Iterable<T>) => [...values].sort();
const numbers = (text: string) => [...text.matchAll(/\d+/g)].map(found => Number(found[0]));

describe('the files and the codecs of the Deliver page', () => {
  it('holds each codec of sound in the files that the table of the protocol says, with the same defaults', () => {
    const rows = table(['`codec`', 'written by', '`.mp4`']);
    const files = rows[0].slice(2).map(cell => cell.replace(/[`.]/g, ''));
    expect(sorted(files)).toEqual(sorted([...FILM_FILES, ...SOUND_FILES]));
    const said: Record<string, Record<string, string>> = {};
    for (const row of rows.slice(1)) {
      const codec = row[0].replace(/`/g, '');
      said[codec] = Object.fromEntries(row.slice(2).map((cell, i) => [files[i], cell]).filter(([, cell]) => cell !== ''));
    }
    expect(sorted(Object.keys(said))).toEqual(sorted(SOUND_CODECS));
    expect(said).toEqual(SOUND_HELD);
  });

  it('holds each codec of picture in the films that the protocol names', () => {
    const named = /extension must be `\.mp4` \(([^)]*)\), `\.mov` \(([^)]*)\) or `\.mxf` \(([^)]*)\)/.exec(flat);
    expect(named).not.toBeNull();
    const codecOf: Record<string, RenderCodec> = { 'H.264': 'h264', HEVC: 'hevc', AV1: 'av1', ProRes: 'prores', DNxHR: 'dnxhr' };
    const held = Object.fromEntries((['mp4', 'mov', 'mxf'] as const).map((file, i) => [file, named![i + 1].split(',').map(name => codecOf[name.trim()])]));
    for (const file of FILM_FILES) expect(sorted(pictureCodecsOf(file)), file).toEqual(sorted(held[file]));
    expect(sorted(Object.keys(PICTURE_FILES))).toEqual(sorted(PICTURE_CODECS));
    // The codecs are those that `render.start` takes.
    const codecs = /`codec` is ((?:`[a-z0-9]+`(?:, | or )?)+);/.exec(flat);
    expect(sorted([...codecs![1].matchAll(/`([a-z0-9]+)`/g)].map(found => found[1]))).toEqual(sorted(PICTURE_CODECS));
  });

  it('offers what the shell lets through, for every picture with every sound, and for the sound alone', () => {
    const piece = (from: string, to: string) => { const at = shell.indexOf(from); expect(at, from).toBeGreaterThan(-1); return shell.slice(at, shell.indexOf(to, at) + to.length); };
    const extensionsOf = new Function(`${piece('const RENDER_SOUND_FILMS = ', ';')}\n${piece('const RENDER_SOUND_ALONE = ', ';')}\n${piece('function renderExtensionsOf(options) {', '\n}')}\nreturn renderExtensionsOf;`)() as
      (options: { codec?: string; video?: null; audio?: { codec?: string } }) => string[];
    for (const codec of PICTURE_CODECS) {
      expect(extensionsOf({ codec }), codec).toEqual([...filmsOf(codec)]);
      for (const sound of SOUND_CODECS) {
        expect(extensionsOf({ codec, audio: { codec: sound } }), `${codec} with ${sound}`).toEqual(filmsOf(codec).filter(file => SOUND_HELD[sound][file] !== undefined));
      }
    }
    expect(extensionsOf({ video: null })).toEqual([...SOUND_FILES]);
    for (const sound of SOUND_CODECS) expect(extensionsOf({ video: null, audio: { codec: sound } }), sound).toEqual(soundFilesOf(sound));
    // The codecs, the profiles and the encoders that the shell knows are those of the table.
    const list = (name: string) => [...piece(`const ${name} = [`, '];').matchAll(/'([^']+)'/g)].map(found => found[1]);
    expect(sorted(list('RENDER_CODECS'))).toEqual(sorted(PICTURE_CODECS));
    // `main` is a profile of H.264 and of HEVC: the shell lists it once.
    expect(sorted(list('RENDER_PROFILES'))).toEqual(sorted([...new Set(Object.values(PROFILES).flat())]));
    expect(sorted(list('RENDER_ENCODERS'))).toEqual(sorted(Object.values(ENCODERS).flat()));
    expect(sorted(list('RENDER_AUDIO_CODECS'))).toEqual(sorted(SOUND_CODECS));
    expect(list('RENDER_AUDIO_BITRATES')).toEqual([]);
    expect(numbers(piece('const RENDER_AUDIO_BITRATES = [', '];'))).toEqual([...SOUND_BITRATES]);
  });

  it('names the profiles and the encoders that the protocol names', () => {
    for (const profile of Object.values(PROFILES).flat()) expect(protocol, profile).toContain(`\`${profile}\``);
    expect(Object.keys(PROFILE_NAMES).sort()).toEqual([...new Set(Object.values(PROFILES).flat())].sort());
    expect(/of `prores` it is one of the six profiles/i.test(flat)).toBe(true);
    expect(PROFILES.prores).toHaveLength(6);
    expect(PROFILES.av1).toEqual([]);
    // Alpha is of 4444 and 4444 XQ alone.
    expect(flat).toContain('is of `4444` and `4444xq` alone');
    expect([...ALPHA_PROFILES]).toEqual(['4444', '4444xq']);
    const row = table(['field', 'what it asks', 'left out']).find(cells => cells[0] === '`encoder`')!;
    const named = [...row[1].matchAll(/`([a-z0-9_]+)`/g)].map(found => found[1]);
    expect(sorted(named)).toEqual(sorted(Object.values(ENCODERS).flat()));
    // Each encoder is of the codec that its name says, and those of another system are not offered here.
    for (const codec of PICTURE_CODECS) {
      for (const name of ENCODERS[codec]) expect(name.startsWith(codec === 'dnxhr' ? 'dnxhd' : codec === 'av1' ? 'av1' : codec) || name === 'libsvtav1', name).toBe(true);
    }
    expect(encodersOf('h264', 'win32')).toEqual(['h264_nvenc', 'h264_qsv', 'h264_amf', 'h264_mf']);
    expect(encodersOf('av1', 'win32')).toEqual(['av1_nvenc', 'av1_qsv', 'av1_amf', 'libsvtav1']);
    // A Mac has no card of NVIDIA, Intel or AMD that the engine encodes with: VideoToolbox, and SVT-AV1 for AV1.
    expect(encodersOf('h264', 'darwin')).toEqual(['h264_videotoolbox']);
    expect(encodersOf('hevc', 'darwin')).toEqual(['hevc_videotoolbox']);
    expect(encodersOf('av1', 'darwin')).toEqual(['libsvtav1']);
    expect(encodersOf('prores', 'darwin')).toEqual(['prores_ks']);
    expect(encodersOf('hevc', 'linux')).toEqual(['hevc_nvenc', 'hevc_qsv', 'hevc_amf']);
    expect(encodersOf('prores', 'win32')).toEqual(['prores_ks']);
  });

  it('takes a rate of bits, key frames and B-frames where the protocol says the codec does', () => {
    const rows = table(['field', 'what it asks', 'left out']);
    const of = (field: string) => rows.find(cells => cells[0] === `\`${field}\``)![1];
    expect(of('bitrate')).toContain('of `h264` and `hevc`');
    expect(of('keyframe_interval')).toContain('of `h264` and `hevc`');
    expect(of('b_frames')).toContain('of `h264` and `hevc`');
    // AV1 takes them too; ProRes and DNxHR are written at the rate of their profile, every frame a key frame.
    expect(flat).toMatch(/It takes `size`, `bitrate` \([^)]*\), `keyframe_interval`, `encoder`, `start_timecode`, and `b_frames` of NVENC and Quick Sync/);
    expect(flat).toContain('ProRes is written at the rate of its profile, every frame a key frame: `bitrate`, `keyframe_interval` and `b_frames` are refused for it');
    expect(flat).toMatch(/`bitrate`, `keyframe_interval` and `b_frames` are refused for it, as `alpha` is/);
    for (const codec of ['h264', 'hevc', 'av1'] as const) expect(RATE_CONTROL[codec], codec).toEqual({ bitrate: true, keyframes: true, bFrames: true });
    for (const codec of ['prores', 'dnxhr'] as const) expect(RATE_CONTROL[codec], codec).toEqual({ bitrate: false, keyframes: false, bFrames: false });
  });

  it('takes the rates of the sound that the protocol says', () => {
    expect(numbers(/of AAC, MP3 and Opus, ([^;]*?); PCM/.exec(flat)![1])).toEqual([...SOUND_BITRATES]);
    expect(SOUND_CODECS.filter(takesBitrate)).toEqual(['aac', 'mp3', 'opus']);
    expect(numbers(/table of MPEG-4 audio: ([^.]*)\./.exec(flat)![1])).toEqual(SOUND_RATES.aac);
    const two = /MP3 at ([^)]*?) samples a second and Opus at ([^(]*?) \(/.exec(flat)!;
    expect(numbers(two[1])).toEqual(SOUND_RATES.mp3);
    expect(numbers(two[2])).toEqual(SOUND_RATES.opus);
    expect([SOUND_RATES.pcm_s24le, SOUND_RATES.pcm_f32le, SOUND_RATES.flac]).toEqual([null, null, null]);
    expect(flat).toContain('MP3 and Opus are written with one or two channels');
    expect(SOUND_CODECS.filter(twoChannelsAtMost)).toEqual(['mp3', 'opus']);
  });

  it('gives each file the codec of sound that it has by itself first, and each codec its files', () => {
    const defaults: Record<DeliverFile, SoundCodec> = { mp4: 'aac', mov: 'aac', mxf: 'pcm_s24le', wav: 'pcm_s24le', m4a: 'aac', flac: 'flac', mp3: 'mp3', opus: 'opus' };
    for (const file of [...FILM_FILES, ...SOUND_FILES]) {
      expect(defaultSoundOf(file), file).toBe(defaults[file]);
      expect(soundCodecsOf(file)[0], file).toBe(defaults[file]);
      expect(sorted(soundCodecsOf(file)), file).toEqual(sorted(SOUND_CODECS.filter(codec => SOUND_HELD[codec][file] !== undefined)));
      expect(isFilm(file), file).toBe((FILM_FILES as readonly string[]).includes(file));
    }
    expect(soundCodecsOf('mxf')).toEqual(['pcm_s24le']);
    expect(soundFilesOf('pcm_f32le')).toEqual(['wav']);
    expect(filmsOf('prores')).toEqual(['mov']);
  });

  it('writes subtitles into a film only where the file holds a track of them, and HDR Vivid into HEVC of 10 bits in MP4 or QuickTime', () => {
    expect(flat).toContain('`embedded` for a file that holds no track of subtitles (an `.mxf`, or the sound alone)');
    expect(subtitleFormatsOf('mp4')).toEqual(['srt', 'vtt', 'embedded', 'burned']);
    expect(subtitleFormatsOf('mov')).toEqual(['srt', 'vtt', 'embedded', 'burned']);
    expect(subtitleFormatsOf('mxf')).toEqual(['srt', 'vtt', 'burned']);
    for (const file of SOUND_FILES) expect(subtitleFormatsOf(file), file).toEqual(['srt', 'vtt']);
    expect(flat).toContain('written as `hevc` in 10 bits into `.mp4` or `.mov`');
    for (const codec of PICTURE_CODECS) {
      for (const file of FILM_FILES) expect(carriesVivid(codec, file), `${codec} in ${file}`).toBe(codec === 'hevc' && file !== 'mxf');
    }
    // Of the profiles of HEVC, `main` is of 8 bits: a film of it carries none. Left out, the bits of the output say it, which is of 10 where it is of PQ.
    expect(flat).toContain('of `hevc` `main` for a picture of 8 bits or `main10` for one of 10');
    expect(PROFILES.hevc).toEqual(['main', 'main10']);
    expect([carriesVivid('hevc', 'mp4', null), carriesVivid('hevc', 'mov', 'main10'), carriesVivid('hevc', 'mp4', 'main')]).toEqual([true, true, false]);
  });
});

/**
 * What an export may hold, as the engine takes it (PROTOCOL.md, "Rendering a timeline", "The picture of an export", "The sound of
 * an export", "The HDR of an export"): which file holds which codec of picture and of sound, and what each codec takes beside its
 * quality. The Deliver page offers only what these tables say, so that it asks nothing that the engine would refuse for its
 * container or its codec; what depends on the project or on the machine (whether an encoder opens, whether a bus is there) the
 * engine still decides when the job starts.
 *
 * One table, read by the page and by its tests: `tests/deliver-formats.test.ts` holds it to the tables and the sentences of
 * PROTOCOL.md and to what the shell lets through (`electron/main.cjs`), so that it cannot drift from either.
 */
import type { RenderAudio, RenderCodec, RenderProfile, RenderSubtitleFormat } from '../engine';

/** The files that hold a film, and those that hold the sound alone, by their extensions. */
export type FilmFile = 'mp4' | 'mov' | 'mxf';
export type SoundFile = 'wav' | 'm4a' | 'flac' | 'mp3' | 'opus';
export type DeliverFile = FilmFile | SoundFile;
export const FILM_FILES: readonly FilmFile[] = ['mp4', 'mov', 'mxf'];
export const SOUND_FILES: readonly SoundFile[] = ['wav', 'm4a', 'flac', 'mp3', 'opus'];

/** The codecs of the picture, in the order that the page lists them. */
export const PICTURE_CODECS: readonly RenderCodec[] = ['h264', 'hevc', 'av1', 'prores', 'dnxhr'];
/** The codecs of the sound. */
export type SoundCodec = NonNullable<RenderAudio['codec']>;
export const SOUND_CODECS: readonly SoundCodec[] = ['aac', 'pcm_s24le', 'pcm_f32le', 'flac', 'mp3', 'opus'];

/**
 * The films that hold each codec of picture: `.mp4` holds H.264, HEVC and AV1, `.mov` H.264, HEVC, ProRes and DNxHR, `.mxf`
 * DNxHR alone. The first is the one that the page chooses where the codec is chosen first.
 */
export const PICTURE_FILES: Readonly<Record<RenderCodec, readonly FilmFile[]>> = {
  h264: ['mp4', 'mov'], hevc: ['mp4', 'mov'], av1: ['mp4'], prores: ['mov'], dnxhr: ['mov', 'mxf'],
};

/**
 * The files that hold each codec of sound, as the table of PROTOCOL.md has it ("The sound of an export"): `default` where the
 * codec is the one of the file where none is asked for, `yes` where the file holds it.
 */
export const SOUND_HELD: Readonly<Record<SoundCodec, Partial<Record<DeliverFile, 'default' | 'yes'>>>> = {
  aac: { mp4: 'default', mov: 'default', m4a: 'default' },
  pcm_s24le: { mov: 'yes', mxf: 'default', wav: 'default' },
  pcm_f32le: { mov: 'yes', wav: 'yes' },
  flac: { mp4: 'yes', flac: 'default' },
  mp3: { mp4: 'yes', mov: 'yes', mp3: 'default' },
  opus: { mp4: 'yes', opus: 'default' },
};

/** The profiles of each codec of picture, in their order; none of AV1, which has the one. */
export const PROFILES: Readonly<Record<RenderCodec, readonly RenderProfile[]>> = {
  h264: ['baseline', 'main', 'high'],
  hevc: ['main', 'main10'],
  av1: [],
  prores: ['proxy', 'lt', '422', 'hq', '4444', '4444xq'],
  dnxhr: ['dnxhr_lb', 'dnxhr_sq', 'dnxhr_hq', 'dnxhr_hqx', 'dnxhr_444'],
};
/** The profiles of ProRes whose film may have alpha. */
export const ALPHA_PROFILES: readonly RenderProfile[] = ['4444', '4444xq'];

/** The encoders that may be named for each codec, as libavcodec names them; the engine's own choice where none is. */
export const ENCODERS: Readonly<Record<RenderCodec, readonly string[]>> = {
  h264: ['h264_nvenc', 'h264_qsv', 'h264_amf', 'h264_mf', 'h264_videotoolbox'],
  hevc: ['hevc_nvenc', 'hevc_qsv', 'hevc_amf', 'hevc_mf', 'hevc_videotoolbox'],
  av1: ['av1_nvenc', 'av1_qsv', 'av1_amf', 'libsvtav1'],
  prores: ['prores_ks'],
  dnxhr: ['dnxhd'],
};
/** The encoders of the systems that are not this one: the page offers those of its own. */
const OF_WINDOWS = ['h264_mf', 'hevc_mf'];
const OF_MACOS = ['h264_videotoolbox', 'hevc_videotoolbox'];
/** The encoders of the graphics cards of NVIDIA, Intel and AMD, which the engine never tries on a Mac. */
const OF_CARDS = /_(nvenc|qsv|amf)$/;
/**
 * The encoders of a codec that the page offers on a system (`win32`, `darwin`, `linux`, as Node names it), as the engine tries
 * them there: on macOS VideoToolbox for H.264 and HEVC, and SVT-AV1 for AV1.
 */
export function encodersOf(codec: RenderCodec, platform: string): string[] {
  return ENCODERS[codec].filter(name => (platform === 'win32' || !OF_WINDOWS.includes(name))
    && (platform === 'darwin' ? !OF_CARDS.test(name) : !OF_MACOS.includes(name)));
}

/**
 * What a codec of picture takes beside its quality: a rate of bits in the place of a constant quality (`bitrate`; a most beside
 * the mean where `max`), the frames between key frames, and B-frames. ProRes and DNxHR are written at the rate of their profile,
 * every frame a key frame, and take none of it.
 */
export const RATE_CONTROL: Readonly<Record<RenderCodec, { bitrate: boolean; keyframes: boolean; bFrames: boolean }>> = {
  h264: { bitrate: true, keyframes: true, bFrames: true },
  hevc: { bitrate: true, keyframes: true, bFrames: true },
  av1: { bitrate: true, keyframes: true, bFrames: true },
  prores: { bitrate: false, keyframes: false, bFrames: false },
  dnxhr: { bitrate: false, keyframes: false, bFrames: false },
};

/** The codecs of sound that take a rate of bits, and the rates that they take. */
export const SOUND_BITRATES = [128000, 192000, 256000, 320000] as const;
export const takesBitrate = (codec: SoundCodec) => codec === 'aac' || codec === 'mp3' || codec === 'opus';
/** The samples a second that each codec of sound takes; null where it takes any from 7350 to 192000. */
export const SOUND_RATES: Readonly<Record<SoundCodec, readonly number[] | null>> = {
  aac: [7350, 8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000, 64000, 88200, 96000],
  pcm_s24le: null, pcm_f32le: null, flac: null,
  mp3: [32000, 44100, 48000],
  opus: [8000, 12000, 16000, 24000, 48000],
};
/** The rates that the page lists for a codec that takes any. */
export const COMMON_RATES: readonly number[] = [44100, 48000, 88200, 96000, 192000];
/** The one rate that an `.mxf` holds. */
export const MXF_RATE = 48000;
/** The codecs of sound that are written with one or two channels alone, unless each channel is a track of its own. */
export const twoChannelsAtMost = (codec: SoundCodec) => codec === 'mp3' || codec === 'opus';

/** The films that hold a picture of `codec`. */
export function filmsOf(codec: RenderCodec): readonly FilmFile[] {
  return PICTURE_FILES[codec];
}
/** The codecs of picture that a film holds. */
export function pictureCodecsOf(file: FilmFile): RenderCodec[] {
  return PICTURE_CODECS.filter(codec => PICTURE_FILES[codec].includes(file));
}
/** The codecs of sound that a file holds, the one that it has by itself first. */
export function soundCodecsOf(file: DeliverFile): SoundCodec[] {
  const held = SOUND_CODECS.filter(codec => SOUND_HELD[codec][file] !== undefined);
  return [...held.filter(codec => SOUND_HELD[codec][file] === 'default'), ...held.filter(codec => SOUND_HELD[codec][file] !== 'default')];
}
/** The codec of sound that a file has where none is asked for. */
export function defaultSoundOf(file: DeliverFile): SoundCodec {
  return soundCodecsOf(file)[0];
}
/** The files that hold the sound alone in `codec`. */
export function soundFilesOf(codec: SoundCodec): SoundFile[] {
  return SOUND_FILES.filter(file => SOUND_HELD[codec][file] !== undefined);
}
/** Whether a file holds a film (a picture, with or without sound), not the sound alone. */
export const isFilm = (file: DeliverFile): file is FilmFile => (FILM_FILES as readonly string[]).includes(file);

/**
 * The ways that subtitles may be written for a file: beside it as SRT or WebVTT always; as tracks of the video itself in `.mp4`
 * and `.mov`; burned into its picture where it has one.
 */
export function subtitleFormatsOf(file: DeliverFile): RenderSubtitleFormat[] {
  if (!isFilm(file)) return ['srt', 'vtt'];
  return file === 'mxf' ? ['srt', 'vtt', 'burned'] : ['srt', 'vtt', 'embedded', 'burned'];
}

/**
 * Whether a film may carry the metadata of HDR Vivid: HEVC of 10 bits (any profile of it but `main`, which is of 8), in `.mp4` or
 * `.mov`. Whether the output of the project is of PQ is the project's to say.
 */
export function carriesVivid(codec: RenderCodec, file: DeliverFile, profile: RenderProfile | null = null): boolean {
  return codec === 'hevc' && profile !== 'main' && (file === 'mp4' || file === 'mov');
}
/** The codecs whose stream carries the light of the content, so that a pass that measures it first is of use; the others say it in the file alone. */
export const lightInStream = (codec: RenderCodec) => codec === 'hevc' || codec === 'av1';

/** The names that every editor knows the codecs and the files by; ProRes is named with its encoder in the words of the language. */
export const CODEC_NAMES: Readonly<Record<RenderCodec, string>> = { h264: 'H.264', hevc: 'HEVC (H.265)', av1: 'AV1', prores: 'ProRes', dnxhr: 'DNxHR' };
export const FILE_NAMES: Readonly<Record<DeliverFile, string>> = {
  mp4: 'MP4', mov: 'QuickTime', mxf: 'MXF OP1a', wav: 'WAV', m4a: 'M4A', flac: 'FLAC', mp3: 'MP3', opus: 'Opus',
};
export const SOUND_NAMES: Readonly<Record<SoundCodec, string>> = {
  aac: 'AAC', pcm_s24le: 'PCM 24', pcm_f32le: 'PCM 32 float', flac: 'FLAC', mp3: 'MP3', opus: 'Opus',
};
export const PROFILE_NAMES: Readonly<Record<RenderProfile, string>> = {
  baseline: 'Baseline', main: 'Main', high: 'High', main10: 'Main 10',
  proxy: '422 Proxy', lt: '422 LT', '422': '422', hq: '422 HQ', '4444': '4444', '4444xq': '4444 XQ',
  dnxhr_lb: 'DNxHR LB', dnxhr_sq: 'DNxHR SQ', dnxhr_hq: 'DNxHR HQ', dnxhr_hqx: 'DNxHR HQX', dnxhr_444: 'DNxHR 444',
};

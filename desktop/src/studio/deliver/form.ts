/**
 * The Render Settings of the Deliver page as the page holds them, and what they ask of the engine (plan of phase 5, T11;
 * DaVinci Resolve's Render Settings, Reference Manual 20, pp. 4028–4060): a form of every setting, the export that it makes
 * (`optionsOf`, what the shell hands to `render.queue.add` once it has looked through it), the form that an export or a preset
 * fills (`formOf`), and the settings that a preset keeps of it (`presetSettingsOf`).
 *
 * The form may hold what its file or its codec does not take (a rate of bits beside ProRes, subtitles embedded beside an
 * `.mxf`): it is kept, so that going to another codec and back loses nothing, and `optionsOf` asks only for what the tables of
 * `formats.ts` say the file and the codec take.
 */
import type {
  RenderAnchor, RenderAudio, RenderBurnIn, RenderCodec, RenderHdr, RenderOptions, RenderProfile, RenderQuality, RenderRateConversion, RenderScaling,
  RenderSubtitleFormat, RenderVividSet, Timeline, WatermarkChosen,
} from '../engine';
import type { RenderPresetSettings } from '../render/queue';
import {
  ALPHA_PROFILES, carriesVivid, defaultSoundOf, ENCODERS, filmsOf, isFilm, MXF_RATE, PROFILES, RATE_CONTROL, SOUND_HELD, SOUND_RATES, soundFilesOf,
  subtitleFormatsOf, takesBitrate, twoChannelsAtMost, type DeliverFile, type SoundCodec,
} from './formats';

/** The variables that the name of the file of a job may hold, which the engine fills when the job starts (PROTOCOL.md, "The render queue"). */
export const NAME_VARIABLES = ['timeline', 'project', 'preset', 'codec', 'resolution', 'width', 'height', 'fps', 'date', 'time', 'counter'] as const;
/** The variables that the names of the films of Individual Clips may hold (PROTOCOL.md, "Each clip as a file of its own"). */
export const CLIP_NAME_VARIABLES = ['stem', 'index', 'clip', 'reel', 'track'] as const;
/** The name of a file as it is at first: after its timeline. */
export const FIRST_FILE = '{timeline}';
/** The names of the films of Individual Clips as they are at first, as the engine names them where none is given. */
export const FIRST_CLIP_NAME = '{stem}_{index}';

/** The watermark of the form: none, a picture that was chosen in the dialog, or a line of text. */
export interface WatermarkForm {
  kind: 'none' | 'image' | 'text';
  /** The picture, as the shell named it; null where none is chosen yet, or the one of a job that was loaded, which the page cannot name. */
  image: WatermarkChosen | null;
  text: string;
  anchor: RenderAnchor;
  /** A share of the picture: the width of an image, the height of the letters of a text. */
  size: number;
  opacity: number;
}
/** The line of data of the form: its parts, and where it is put. */
export interface DataForm { timecode: boolean; sourceTimecode: boolean; clipName: boolean; frame: boolean; text: string; background: boolean; anchor: RenderAnchor }

export interface DeliverForm {
  /** The name of the file without its folder and its extension; it may hold variables. */
  file: string;
  extension: DeliverFile;
  /** Whether the job may replace a file that is there. */
  replace: boolean;
  /** One film, or each clip as a file of its own. */
  mode: 'single' | 'clips';
  /** Of Individual Clips: the tracks of picture whose clips are rendered (none: the lowest), the handles and the names of the films. */
  clipTracks: string[];
  handles: number;
  clipName: string;
  /** Whether the picture is exported; without it, the sound alone. */
  video: boolean;
  codec: RenderCodec;
  quality: RenderQuality;
  /** Null: the one that the engine takes for the quality. */
  profile: RenderProfile | null;
  alpha: boolean;
  /** Null: the first that opens. */
  encoder: string | null;
  /** Null: the size of the timeline. */
  size: { width: number; height: number; scaling: RenderScaling } | null;
  /** Null: the rate of the timeline. */
  rate: { num: number; den: number; conversion: RenderRateConversion } | null;
  /** Null: a constant quality. Bits a second; `max` null is one and a half times the mean. */
  bitrate: { average: number; max: number | null } | null;
  /** Null: the engine's own. */
  keyframes: number | null;
  bFrames: number | null;
  /** Null: the codec of the file. */
  soundCodec: SoundCodec | null;
  soundBitrate: 128000 | 192000 | 256000 | 320000;
  /** Null: the rate of the timeline. */
  soundRate: number | null;
  /** None: the bus monitored. One: that bus. More: a track of sound for each, of a film. */
  buses: string[];
  splitChannels: boolean;
  normalize: { standard: string; target: number | null; mode: 'normalize' | 'optimize' } | null;
  /** The subtitle tracks that go out, and how they are written. */
  subtitleTracks: string[];
  subtitleFormats: RenderSubtitleFormat[];
  watermark: WatermarkForm;
  data: DataForm;
  /** The light of the content: as it is measured while the film is written, given in nits, or measured in a pass of its own first. */
  light: 'written' | 'given' | 'measure';
  maxCll: number;
  maxFall: number;
  vivid: { enabled: boolean; statistics: 'frame' | 'scene'; curve: 'display' | 'base' | 'given'; targets: number[]; sets: RenderVividSet[]; saturation: number[] };
  /** The timecode of the first frame of the file as it is typed; empty: that of the timeline. */
  startTimecode: string;
}

/** The form as it is before anything is chosen: an MP4 of H.264 at the size and the rate of its timeline, named after it. */
export function firstForm(): DeliverForm {
  return {
    file: FIRST_FILE, extension: 'mp4', replace: false, mode: 'single', clipTracks: [], handles: 0, clipName: FIRST_CLIP_NAME,
    video: true, codec: 'h264', quality: 'high', profile: null, alpha: false, encoder: null, size: null, rate: null, bitrate: null, keyframes: null, bFrames: null,
    soundCodec: null, soundBitrate: 192000, soundRate: null, buses: [], splitChannels: false, normalize: null,
    subtitleTracks: [], subtitleFormats: ['srt'],
    watermark: { kind: 'none', image: null, text: '', anchor: 'bottom_right', size: 0.15, opacity: 1 },
    data: { timecode: false, sourceTimecode: false, clipName: false, frame: false, text: '', background: true, anchor: 'bottom' },
    light: 'written', maxCll: 1000, maxFall: 400,
    vivid: { enabled: false, statistics: 'frame', curve: 'display', targets: [1000], sets: [], saturation: [] },
    startTimecode: '',
  };
}

/** The form with another codec of picture: in a file that holds it, the one it is in where that does. */
export function withCodec(form: DeliverForm, codec: RenderCodec): DeliverForm {
  const films = filmsOf(codec);
  const extension = isFilm(form.extension) && films.includes(form.extension) ? form.extension : films[0];
  return { ...form, codec, extension, profile: form.profile !== null && PROFILES[codec].includes(form.profile) ? form.profile : null,
    encoder: form.encoder !== null && ENCODERS[codec].includes(form.encoder) ? form.encoder : null };
}
/** The form in another file: with a codec of picture that the file holds, the one it has where the file holds that. */
export function withFile(form: DeliverForm, extension: DeliverFile): DeliverForm {
  if (!isFilm(extension)) return { ...form, extension, video: false };
  const held = filmsOf(form.codec).includes(extension);
  const codec = held ? form.codec : (['h264', 'hevc', 'av1', 'prores', 'dnxhr'] as const).find(each => filmsOf(each).includes(extension))!;
  return { ...withCodec({ ...form, video: true, extension }, codec), extension };
}
/** The form with its picture on or off: the sound alone goes into the file of its codec, and a film into one that holds its picture. */
export function withVideo(form: DeliverForm, video: boolean): DeliverForm {
  if (video) return { ...form, video: true, extension: isFilm(form.extension) ? form.extension : filmsOf(form.codec)[0] };
  if (!isFilm(form.extension)) return { ...form, video: false };
  const codec = soundOf(form) ?? defaultSoundOf(form.extension);
  return { ...form, video: false, extension: soundFilesOf(codec)[0] ?? 'wav' };
}

/** The codec of sound that the form asks for, where its file holds it; null where the file's own is taken. */
function soundOf(form: DeliverForm): SoundCodec | null {
  return form.soundCodec !== null && SOUND_HELD[form.soundCodec][form.extension] !== undefined ? form.soundCodec : null;
}
/** The codec of sound that the file of the form is written with. */
export function soundCodecOf(form: DeliverForm): SoundCodec {
  return soundOf(form) ?? defaultSoundOf(form.extension);
}

/** The `audio` of the export of a form, or nothing where it asks nothing of the sound. */
function audioOf(form: DeliverForm): RenderAudio | undefined {
  const film = form.video && isFilm(form.extension);
  const asked = soundOf(form);
  const codec = asked ?? defaultSoundOf(form.extension);
  const audio: RenderAudio = {};
  if (asked !== null) audio.codec = asked;
  if (takesBitrate(codec) && form.soundBitrate !== 192000) audio.bitrate = form.soundBitrate;
  const rates = SOUND_RATES[codec];
  if (form.soundRate !== null && form.extension !== 'mxf' && (rates === null || rates.includes(form.soundRate))) audio.rate = form.soundRate;
  // Several buses, and a track for each channel, are of a film; the sound alone is one track.
  const buses = film ? form.buses : form.buses.slice(0, 1);
  if (buses.length === 1) audio.bus = buses[0];
  else if (buses.length > 1) audio.buses = [...buses];
  if (film && form.splitChannels) audio.split_channels = true;
  // Audio Normalization is of one bus.
  if (form.normalize !== null && buses.length <= 1) {
    const { standard, target, mode } = form.normalize;
    audio.normalize = target === null ? { standard, mode } : { standard, target, mode };
  }
  return Object.keys(audio).length > 0 ? audio : undefined;
}

/** What is burned into the picture of the export of a form, or nothing. */
function burnInOf(form: DeliverForm): RenderBurnIn | undefined {
  const burn: RenderBurnIn = {};
  const mark = form.watermark;
  const placed = { anchor: mark.anchor, size: mark.size, ...(mark.opacity < 1 ? { opacity: mark.opacity } : {}) };
  if (mark.kind === 'image' && mark.image !== null) burn.watermark = { image: mark.image.image, ...placed };
  else if (mark.kind === 'text' && mark.text.trim() !== '') burn.watermark = { text: mark.text.trim(), ...placed };
  const data = form.data;
  const text = data.text.trim();
  if (data.timecode || data.sourceTimecode || data.clipName || data.frame || text !== '') {
    burn.data = {
      ...(data.timecode ? { timecode: true } : {}), ...(data.sourceTimecode ? { source_timecode: true } : {}), ...(data.clipName ? { clip_name: true } : {}),
      ...(data.frame ? { frame: true } : {}), ...(text === '' ? {} : { text }), ...(data.background ? {} : { background: false }), anchor: data.anchor,
    };
  }
  return burn.watermark === undefined && burn.data === undefined ? undefined : burn;
}

/** The `hdr` of the export of a form, of a film whose output is of PQ; nothing where it asks nothing. */
function hdrOf(form: DeliverForm): RenderHdr | undefined {
  const hdr: RenderHdr = {};
  if (form.light === 'measure') hdr.light = 'measure';
  else if (form.light === 'given') hdr.light = { max_cll: form.maxCll, max_fall: Math.min(form.maxFall, form.maxCll) };
  const vivid = form.vivid;
  if (vivid.enabled && carriesVivid(form.codec, form.extension)) {
    hdr.vivid = {
      enabled: true,
      ...(vivid.statistics === 'scene' ? { statistics: 'scene' as const } : {}),
      ...(vivid.curve === 'display' ? {} : { curve: vivid.curve }),
      ...(vivid.curve === 'base' ? { targets: [...vivid.targets] } : {}),
      ...(vivid.curve === 'given' ? { sets: vivid.sets } : {}),
      ...(vivid.saturation.length > 0 ? { saturation: [...vivid.saturation] } : {}),
    };
  }
  return hdr.light === undefined && hdr.vivid === undefined ? undefined : hdr;
}

/** The subtitle tracks of a timeline that the form sends out, in the order of the timeline, and how: none where no way is left for its file. */
function subtitlesOf(form: DeliverForm, timeline: Timeline): { tracks: string[]; formats: RenderSubtitleFormat[] } {
  if (form.mode === 'clips' && form.video) return { tracks: [], formats: [] };
  const ways = subtitleFormatsOf(form.extension);
  const formats = form.subtitleFormats.filter(format => ways.includes(format) && (form.video || format === 'srt' || format === 'vtt'));
  const tracks = formats.length === 0 ? [] : timeline.tracks.filter(track => track.kind === 'subtitle' && form.subtitleTracks.includes(track.id)).map(track => track.id);
  return { tracks, formats: tracks.length === 0 ? [] : formats };
}

/**
 * The export that a form asks for of a timeline: what `render` of the bridge takes, and so what a job of the queue may ask.
 * `range` is the part of the timeline that is rendered, half open; null for the whole. `pq` is whether the output of the project
 * is of PQ: only then is anything asked of its HDR.
 */
export function optionsOf(form: DeliverForm, timeline: Timeline, range: { from: number; to: number } | null, pq: boolean): RenderOptions {
  const audio = audioOf(form);
  const subtitles = subtitlesOf(form, timeline);
  const formats = subtitles.formats.length === 1 && subtitles.formats[0] === 'srt' ? [] : subtitles.formats;
  const common = {
    timeline: timeline.id, subtitle_tracks: subtitles.tracks,
    ...(range === null ? {} : { range }), ...(audio === undefined ? {} : { audio }), ...(formats.length === 0 ? {} : { subtitle_formats: formats }),
  };
  if (!form.video || !isFilm(form.extension)) return { ...common, video: null };
  const control = RATE_CONTROL[form.codec];
  const alpha = form.alpha && form.profile !== null && ALPHA_PROFILES.includes(form.profile) && form.codec === 'prores';
  // A film with alpha takes nothing that is burned in.
  const burn = alpha ? undefined : burnInOf(form);
  const hdr = pq ? hdrOf(form) : undefined;
  const start = form.startTimecode.trim();
  return {
    ...common, codec: form.codec, quality: form.quality,
    ...(form.profile !== null && PROFILES[form.codec].includes(form.profile) ? { profile: form.profile } : {}),
    ...(alpha ? { alpha: true } : {}),
    ...(form.size === null ? {} : { size: { ...form.size } }),
    ...(control.bitrate && form.bitrate !== null ? { bitrate: form.bitrate.max === null ? { average: form.bitrate.average } : { average: form.bitrate.average, max: Math.max(form.bitrate.max, form.bitrate.average) } } : {}),
    ...(control.keyframes && form.keyframes !== null ? { keyframe_interval: form.keyframes } : {}),
    ...(control.bFrames && form.bFrames !== null ? { b_frames: form.bFrames } : {}),
    ...(form.encoder !== null && ENCODERS[form.codec].includes(form.encoder) ? { encoder: form.encoder } : {}),
    ...(start === '' ? {} : { start_timecode: start }),
    ...(form.rate === null ? {} : { rate: { num: form.rate.num, den: form.rate.den }, ...(form.rate.conversion === 'nearest' ? {} : { rate_conversion: form.rate.conversion }) }),
    ...(burn === undefined ? {} : { burn_in: burn }),
    ...(form.mode === 'clips' ? { mode: 'clips' as const, clips: {
      ...(form.clipTracks.length > 0 ? { tracks: [...form.clipTracks] } : {}), ...(form.handles > 0 ? { handles: form.handles } : {}),
      ...(form.clipName.trim() === '' || form.clipName.trim() === FIRST_CLIP_NAME ? {} : { name: form.clipName.trim() }),
    } } : {}),
    ...(hdr === undefined ? {} : { hdr }),
  };
}

/** The settings that a preset keeps of a form: those that are of no one export, and of no one timeline (PROTOCOL.md, "Render presets"). */
export function presetSettingsOf(form: DeliverForm): RenderPresetSettings {
  const { bus: _bus, buses: _buses, ...sound } = audioOf(form) ?? {};
  const audio = Object.keys(sound).length > 0 ? { audio: sound } : {};
  if (!form.video || !isFilm(form.extension)) return { video: null, ...audio };
  const control = RATE_CONTROL[form.codec];
  return {
    codec: form.codec, quality: form.quality,
    ...(form.profile !== null && PROFILES[form.codec].includes(form.profile) ? { profile: form.profile } : {}),
    ...(form.alpha && form.profile !== null && ALPHA_PROFILES.includes(form.profile) ? { alpha: true } : {}),
    ...(form.size === null ? {} : { size: { ...form.size } }),
    ...(control.bitrate && form.bitrate !== null ? { bitrate: form.bitrate.max === null ? { average: form.bitrate.average } : { average: form.bitrate.average, max: Math.max(form.bitrate.max, form.bitrate.average) } } : {}),
    ...(control.keyframes && form.keyframes !== null ? { keyframe_interval: form.keyframes } : {}),
    ...(control.bFrames && form.bFrames !== null ? { b_frames: form.bFrames } : {}),
    ...(form.encoder !== null && ENCODERS[form.codec].includes(form.encoder) ? { encoder: form.encoder } : {}),
    ...audio,
  };
}

/** The name of a file of a path as the engine wrote it, without its folder; and its folder. Either kind of stroke parts folders. */
export function leafOf(path: string): string {
  return path.slice(Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\')) + 1);
}
export function folderOf(path: string): string {
  const at = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'));
  return at < 0 ? '' : path.slice(0, at);
}

/** The settings that fill a form: those of an export, each where it is there, with the file of a job of the queue and whether it replaces one. */
export type FormSettings = Partial<RenderOptions> & { path?: string; replace?: boolean };
const EXTENSIONS: readonly DeliverFile[] = ['mp4', 'mov', 'mxf', 'wav', 'm4a', 'flac', 'mp3', 'opus'];
const ANCHORS: readonly RenderAnchor[] = ['top_left', 'top', 'top_right', 'left', 'center', 'right', 'bottom_left', 'bottom', 'bottom_right'];

/**
 * The form that settings fill: those of a preset applied to a timeline (`whole` false), which change the picture and the sound
 * and leave what is of the one export as the form has it; or those of a job of the queue (`whole`), which the form is then all
 * of, with the name of its file. What the settings leave out is as it is at first. `extension` is that of the file where the
 * settings name none (a preset's).
 */
export function formOf(settings: FormSettings, extension: string, base: DeliverForm, whole: boolean): DeliverForm {
  const first = firstForm();
  const leaf = typeof settings.path === 'string' ? leafOf(settings.path) : '';
  const dot = leaf.lastIndexOf('.');
  const ending = (dot > 0 ? leaf.slice(dot + 1) : extension).toLowerCase();
  const file = (EXTENSIONS as readonly string[]).includes(ending) ? ending as DeliverFile : base.extension;
  const video = settings.video !== null;
  const codec = settings.codec ?? base.codec;
  const sound = settings.audio ?? {};
  const picture: DeliverForm = {
    ...base,
    extension: video ? (isFilm(file) && filmsOf(codec).includes(file) ? file : filmsOf(codec)[0]) : (isFilm(file) ? 'wav' : file),
    video, codec, quality: settings.quality ?? first.quality,
    profile: settings.profile ?? null, alpha: settings.alpha === true, encoder: settings.encoder ?? null,
    size: settings.size ? { width: settings.size.width, height: settings.size.height, scaling: settings.size.scaling ?? 'fit' } : null,
    rate: settings.rate ? { num: settings.rate.num, den: settings.rate.den, conversion: settings.rate_conversion ?? 'nearest' } : null,
    bitrate: settings.bitrate ? { average: settings.bitrate.average, max: settings.bitrate.max ?? null } : null,
    keyframes: settings.keyframe_interval ?? null, bFrames: settings.b_frames ?? null,
    soundCodec: sound.codec ?? null, soundBitrate: sound.bitrate ?? 192000, soundRate: sound.rate ?? null,
    splitChannels: sound.split_channels === true,
    normalize: sound.normalize ? { standard: sound.normalize.standard, target: sound.normalize.target ?? null, mode: sound.normalize.mode } : null,
  };
  if (!whole) return picture;
  const burn = settings.burn_in ?? {};
  const mark = burn.watermark;
  const data = burn.data;
  const hdr = settings.hdr ?? {};
  const vivid = hdr.vivid;
  const anchor = (value: RenderAnchor | undefined, otherwise: RenderAnchor) => (value !== undefined && ANCHORS.includes(value) ? value : otherwise);
  return {
    ...picture,
    file: dot > 0 ? leaf.slice(0, dot) : leaf !== '' ? leaf : base.file,
    replace: settings.replace === true,
    mode: settings.mode === 'clips' ? 'clips' : 'single',
    clipTracks: settings.clips?.tracks ?? [], handles: settings.clips?.handles ?? 0, clipName: settings.clips?.name ?? FIRST_CLIP_NAME,
    buses: sound.buses ?? (sound.bus === undefined ? [] : [sound.bus]),
    subtitleTracks: settings.subtitle_tracks ?? [], subtitleFormats: settings.subtitle_formats ?? ['srt'],
    // The picture of a watermark of a job is a file of the shell's, which the page cannot name: it is chosen again.
    watermark: mark === undefined ? first.watermark : {
      kind: typeof mark.text === 'string' ? 'text' : 'image', image: null, text: mark.text ?? '',
      anchor: anchor(mark.anchor, 'bottom_right'), size: mark.size ?? (typeof mark.text === 'string' ? 0.04 : 0.15), opacity: mark.opacity ?? 1,
    },
    data: data === undefined ? first.data : {
      timecode: data.timecode === true, sourceTimecode: data.source_timecode === true, clipName: data.clip_name === true, frame: data.frame === true,
      text: data.text ?? '', background: data.background !== false, anchor: anchor(data.anchor, 'bottom'),
    },
    light: hdr.light === 'measure' ? 'measure' : hdr.light === undefined ? 'written' : 'given',
    maxCll: typeof hdr.light === 'object' ? hdr.light.max_cll : first.maxCll,
    maxFall: typeof hdr.light === 'object' ? hdr.light.max_fall : first.maxFall,
    vivid: vivid === undefined ? first.vivid : {
      enabled: vivid.enabled, statistics: vivid.statistics ?? 'frame', curve: vivid.curve ?? 'display',
      targets: vivid.targets ?? first.vivid.targets, sets: vivid.sets ?? [], saturation: vivid.saturation ?? [],
    },
    startTimecode: settings.start_timecode ?? '',
  };
}

/** What stands in the way of adding a form to the queue, each by a name that the page has words for; none where nothing does. */
export type FormProblem = 'file' | 'braces' | 'variable' | 'watermark' | 'timecode' | 'channels' | 'light' | 'targets' | 'no_subtitle_way';

/** The variables that a name holds, in lower case, and whether its braces are those of variables. */
export function variablesOf(name: string): { variables: string[]; braces: boolean } {
  const variables = [...name.matchAll(/\{([^{}]*)\}/g)].map(found => found[1].trim().toLowerCase());
  return { variables, braces: !/[{}]/.test(name.replace(/\{[^{}]*\}/g, '')) };
}
/** The names that DaVinci Resolve has for the variables, which the engine reads too. */
const RESOLVE_NAMES = ['timeline name', 'project name', 'render codec', 'render resolution', 'frame rate', 'current date', 'current time'];

/**
 * What of a form cannot be asked for, as far as the page can tell without the engine: a name of a file that is none, braces that
 * are not of a variable and variables that the queue does not fill, the picture of a watermark that is not chosen, a start
 * timecode that is not one, a codec of sound of two channels at the most beside several buses, and a light that is not given.
 * Everything else the engine says when the job is added, or when it starts.
 */
export function problemsOf(form: DeliverForm, startTimecodeOk: boolean): FormProblem[] {
  const problems: FormProblem[] = [];
  const file = form.file.trim();
  if (file === '' || file.length > 200 || /[/\\]/.test(file) || /^\.+$/.test(file)) problems.push('file');
  const named = variablesOf(form.file);
  if (!named.braces) problems.push('braces');
  else if (named.variables.some(each => !(NAME_VARIABLES as readonly string[]).includes(each) && !RESOLVE_NAMES.includes(each))) problems.push('variable');
  if (form.video && form.watermark.kind === 'image' && form.watermark.image === null) problems.push('watermark');
  if (form.video && form.startTimecode.trim() !== '' && !startTimecodeOk) problems.push('timecode');
  const codec = soundCodecOf(form);
  if (twoChannelsAtMost(codec) && form.video && form.buses.length > 1 && !form.splitChannels) problems.push('channels');
  if (form.light === 'given' && !(Number.isInteger(form.maxCll) && form.maxCll >= 1 && form.maxCll <= 10000 && Number.isInteger(form.maxFall) && form.maxFall >= 1 && form.maxFall <= form.maxCll)) problems.push('light');
  if (form.vivid.enabled && form.vivid.curve === 'base'
    && !(form.vivid.targets.length >= 1 && form.vivid.targets.length <= 2 && new Set(form.vivid.targets).size === form.vivid.targets.length
      && form.vivid.targets.every(nits => Number.isFinite(nits) && nits > 100 && nits <= 10000))) problems.push('targets');
  if (form.subtitleTracks.length > 0 && form.subtitleFormats.filter(format => subtitleFormatsOf(form.extension).includes(format)).length === 0) problems.push('no_subtitle_way');
  return problems;
}

/** The rate of the sound that an `.mxf` holds, where the form is of one. */
export const fixedSoundRate = (form: DeliverForm): number | null => (form.extension === 'mxf' ? MXF_RATE : null);

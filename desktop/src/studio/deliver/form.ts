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
  RenderSubtitleFormat, RenderVivid, RenderWatermark, Timeline, WatermarkChosen,
} from '../engine';
import type { RenderPresetSettings } from '../render/queue';
import {
  ALPHA_PROFILES, carriesVivid, defaultSoundOf, ENCODERS, filmsOf, isFilm, MXF_RATE, PROFILES, RATE_CONTROL, SOUND_HELD, SOUND_RATES, soundFilesOf,
  subtitleFormatsOf, takesBitrate, twoChannelsAtMost, type DeliverFile, type SoundCodec,
} from './formats';

/** The variables that the name of the file of a job of one film may hold, which the engine fills when the job starts (PROTOCOL.md, "The name of the file"). */
export const NAME_VARIABLES = ['timeline', 'project', 'preset', 'codec', 'resolution', 'width', 'height', 'fps', 'date', 'time', 'counter'] as const;
/** The variables that the names of the videos of Individual Clips may hold (PROTOCOL.md, "Each clip as a file of its own"). */
export const CLIP_NAME_VARIABLES = ['stem', 'index', 'clip', 'reel', 'track'] as const;
/** Those of them that the export fills for each film, which the name of the file of a job of clips may hold in the place of `clipName`. */
export const EACH_CLIP_VARIABLES = ['clip', 'reel', 'index', 'track'] as const;
/** The variables of the queue that a job of clips takes: all but the counter, since its films are numbered by `{index}`. */
const QUEUE_VARIABLES_OF_CLIPS: readonly string[] = NAME_VARIABLES.filter(each => each !== 'counter');
/** Whether a form renders each clip as a file of its own: Individual Clips, of a film. */
export const rendersClips = (form: Pick<DeliverForm, 'mode' | 'video'>): boolean => form.mode === 'clips' && form.video;
/**
 * The variables that the name of the file of a form may hold, as the menu beside it offers them: those of the queue; of a job of
 * clips, without the counter and with those of each clip (PROTOCOL.md, "The names of the clips").
 */
export function fileVariablesOf(form: Pick<DeliverForm, 'mode' | 'video'>): readonly string[] {
  return rendersClips(form) ? [...QUEUE_VARIABLES_OF_CLIPS, ...EACH_CLIP_VARIABLES] : NAME_VARIABLES;
}
/** The variables that the names of the videos of a job of clips may hold: those of each clip, and those of the queue beside them. */
export const CLIP_PATTERN_VARIABLES: readonly string[] = [...CLIP_NAME_VARIABLES, ...QUEUE_VARIABLES_OF_CLIPS];
/** The name of a file as it is at first: after its timeline. */
export const FIRST_FILE = '{timeline}';
/** The names of the videos of Individual Clips as they are at first, as the engine names them where none is given. */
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
export interface DataForm { timecode: boolean; sourceTimecode: boolean; clipName: boolean; frame: boolean; text: string; background: boolean; anchor: RenderAnchor; size?: number }

export interface DeliverForm {
  /** The name of the file without its folder and its extension; it may hold variables. */
  file: string;
  extension: DeliverFile;
  /** Whether the job may replace a file that is there. */
  replace: boolean;
  /** One film, or each clip as a file of its own. */
  mode: 'single' | 'clips';
  /** Of Individual Clips: the tracks of picture whose clips are rendered (none: the lowest), the handles and the names of the videos. */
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
  /** None: the bus monitored. One: that bus. More: a audio track for each, of a film. */
  buses: string[];
  splitChannels: boolean;
  normalize: { standard: string; target: number | null; mode: 'normalize' | 'optimize' } | null;
  /** The subtitle tracks that go out, and how they are written. */
  subtitleTracks: string[];
  subtitleFormats: RenderSubtitleFormat[];
  watermark: WatermarkForm;
  data: DataForm;
  /** The light of the content: as it is measured while the video is written, given in nits, or measured in a pass of its own first. */
  light: 'written' | 'given' | 'measure';
  maxCll: number;
  maxFall: number;
  /**
   * HDR Vivid, as its panel gives it (`vivid/VividPanel.tsx`): the `hdr.vivid` of the export itself, which the form keeps whole
   * and hands on as it is; undefined until the panel says anything.
   */
  vivid: RenderVivid | undefined;
  /** The timecode of the first frame of the file as it is typed; empty: that of the timeline. */
  startTimecode: string;
  /** Use render cached images: whether the export may read the lossless frames of the render cache. Off unless it is turned on. */
  useRenderCache: boolean;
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
    vivid: undefined,
    startTimecode: '',
    useRenderCache: false,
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
export function monoOpus(form: DeliverForm, timeline?: Timeline | null): boolean {
  return soundCodecOf(form) === 'opus' && ((form.video && form.splitChannels) ||
    !!timeline?.buses?.some(bus => bus.format === 'mono' && (form.buses.length > 0
      ? form.buses.includes(bus.id) : bus.id === timeline.audio?.monitor)));
}

function audioOf(form: DeliverForm, timeline?: Timeline): RenderAudio | undefined {
  const film = form.video && isFilm(form.extension);
  const asked = soundOf(form);
  const codec = asked ?? defaultSoundOf(form.extension);
  const audio: RenderAudio = {};
  if (asked !== null) audio.codec = asked;
  if (takesBitrate(codec) && form.soundBitrate !== 192000) audio.bitrate = monoOpus(form, timeline) && form.soundBitrate > 256000 ? 256000 : form.soundBitrate;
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

/** Where the watermark of a form is put, how large and how opaque. */
function placeOf(mark: WatermarkForm) {
  return { anchor: mark.anchor, size: mark.size, ...(mark.opacity < 1 ? { opacity: mark.opacity } : {}) };
}
/** The watermark of a form where it is a line of text: the one kind that a preset keeps. */
function textMarkOf(form: DeliverForm): Extract<RenderWatermark, { text: string }> | undefined {
  const mark = form.watermark;
  return mark.kind === 'text' && mark.text.trim() !== '' ? { text: mark.text.trim(), ...placeOf(mark) } : undefined;
}
/** What is burned into the picture of the export of a form, or nothing. */
function burnInOf(form: DeliverForm): RenderBurnIn | undefined {
  const burn: RenderBurnIn = {};
  const mark = form.watermark;
  const text = textMarkOf(form);
  if (mark.kind === 'image' && mark.image !== null) burn.watermark = { image: mark.image.image, ...placeOf(mark) };
  else if (text !== undefined) burn.watermark = text;
  const data = form.data;
  const line = data.text.trim();
  if (data.timecode || data.sourceTimecode || data.clipName || data.frame || line !== '') {
    burn.data = {
      ...(data.size === undefined ? {} : { size: data.size }),
      ...(data.timecode ? { timecode: true } : {}), ...(data.sourceTimecode ? { source_timecode: true } : {}), ...(data.clipName ? { clip_name: true } : {}),
      ...(data.frame ? { frame: true } : {}), ...(line === '' ? {} : { text: line }), ...(data.background ? {} : { background: false }), anchor: data.anchor,
    };
  }
  return burn.watermark === undefined && burn.data === undefined ? undefined : burn;
}

/** Whether the video of a form may carry HDR Vivid: HEVC of 10 bits in `.mp4` or `.mov`. The output of the project being of PQ is the page's to know. */
export function formCarriesVivid(form: Pick<DeliverForm, 'video' | 'codec' | 'extension' | 'profile'>): boolean {
  return form.video && carriesVivid(form.codec, form.extension, form.profile);
}

/**
 * The `hdr` of the export of a form, of a film whose output is of PQ; nothing where it asks nothing. HDR Vivid is what its panel
 * gave, as it gave it, where it is on and the video may carry it: nothing of it is made or left out here.
 */
function hdrOf(form: DeliverForm): RenderHdr | undefined {
  const hdr: RenderHdr = {};
  if (form.light === 'measure') hdr.light = 'measure';
  else if (form.light === 'given') hdr.light = { max_cll: form.maxCll, max_fall: Math.min(form.maxFall, form.maxCll) };
  if (form.vivid?.enabled === true && formCarriesVivid(form)) hdr.vivid = form.vivid;
  return hdr.light === undefined && hdr.vivid === undefined ? undefined : hdr;
}

/** The subtitle tracks of a timeline that the form sends out, in the order of the timeline, and how: none where no way is left for its file. */
function subtitlesOf(form: DeliverForm, timeline: Timeline): { tracks: string[]; formats: RenderSubtitleFormat[] } {
  if (rendersClips(form)) return { tracks: [], formats: [] };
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
  const audio = audioOf(form, timeline);
  const subtitles = subtitlesOf(form, timeline);
  const formats = subtitles.formats.length === 1 && subtitles.formats[0] === 'srt' ? [] : subtitles.formats;
  const common = {
    timeline: timeline.id, subtitle_tracks: subtitles.tracks,
    ...(range === null ? {} : { range }), ...(audio === undefined ? {} : { audio }), ...(formats.length === 0 ? {} : { subtitle_formats: formats }),
  };
  if (!form.video || !isFilm(form.extension)) return { ...common, video: null };
  const control = RATE_CONTROL[form.codec];
  const alpha = form.alpha && form.profile !== null && ALPHA_PROFILES.includes(form.profile) && form.codec === 'prores';
  // A video with alpha takes nothing that is burned in.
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
    ...(form.useRenderCache ? { use_render_cache: true } : {}),
    ...(form.rate === null ? {} : { rate: { num: form.rate.num, den: form.rate.den }, ...(form.rate.conversion === 'nearest' ? {} : { rate_conversion: form.rate.conversion }) }),
    ...(burn === undefined ? {} : { burn_in: burn }),
    ...(form.mode === 'clips' ? { mode: 'clips' as const, clips: {
      ...(form.clipTracks.length > 0 ? { tracks: [...form.clipTracks] } : {}), ...(form.handles > 0 ? { handles: form.handles } : {}),
      ...(form.clipName.trim() === '' || form.clipName.trim() === FIRST_CLIP_NAME ? {} : { name: form.clipName.trim() }),
    } } : {}),
    ...(hdr === undefined ? {} : { hdr }),
  };
}

/**
 * The settings that a preset keeps of a form: those that are of no one export, of no one timeline and of no one computer
 * (PROTOCOL.md, "Render presets"). Beside the picture and the sound: another frame rate, how subtitles are written, what is
 * burned in (the line of data, and a watermark of text: the picture of a watermark is a file of this computer, which the page
 * names only as the shell named it, and no preset keeps), HDR whatever the output of this project is, and each clip as a file
 * of its own with its handles and the names of its films, without its tracks.
 */
export function presetSettingsOf(form: DeliverForm): RenderPresetSettings {
  const { bus: _bus, buses: _buses, ...sound } = audioOf(form) ?? {};
  const audio = Object.keys(sound).length > 0 ? { audio: sound } : {};
  const film = form.video && isFilm(form.extension);
  const ways = form.subtitleFormats.filter(way => subtitleFormatsOf(form.extension).includes(way) && (film || way === 'srt' || way === 'vtt'));
  const subtitles = ways.length === 0 || (ways.length === 1 && ways[0] === 'srt') ? {} : { subtitle_formats: ways };
  if (!film) return { video: null, ...audio, ...subtitles };
  const control = RATE_CONTROL[form.codec];
  const alpha = form.alpha && form.profile !== null && ALPHA_PROFILES.includes(form.profile) && form.codec === 'prores';
  const mark = textMarkOf(form);
  const data = burnInOf(form)?.data;
  const burn = alpha || (mark === undefined && data === undefined) ? {} : { burn_in: { ...(mark === undefined ? {} : { watermark: mark }), ...(data === undefined ? {} : { data }) } };
  const hdr = hdrOf(form);
  const pattern = form.clipName.trim();
  const clips = { ...(form.handles > 0 ? { handles: form.handles } : {}), ...(pattern === '' || pattern === FIRST_CLIP_NAME ? {} : { name: pattern }) };
  return {
    codec: form.codec, quality: form.quality,
    ...(form.profile !== null && PROFILES[form.codec].includes(form.profile) ? { profile: form.profile } : {}),
    ...(alpha ? { alpha: true } : {}),
    ...(form.size === null ? {} : { size: { ...form.size } }),
    ...(control.bitrate && form.bitrate !== null ? { bitrate: form.bitrate.max === null ? { average: form.bitrate.average } : { average: form.bitrate.average, max: Math.max(form.bitrate.max, form.bitrate.average) } } : {}),
    ...(control.keyframes && form.keyframes !== null ? { keyframe_interval: form.keyframes } : {}),
    ...(control.bFrames && form.bFrames !== null ? { b_frames: form.bFrames } : {}),
    ...(form.encoder !== null && ENCODERS[form.codec].includes(form.encoder) ? { encoder: form.encoder } : {}),
    ...(form.rate === null ? {} : { rate: { num: form.rate.num, den: form.rate.den }, ...(form.rate.conversion === 'nearest' ? {} : { rate_conversion: form.rate.conversion }) }),
    ...audio, ...subtitles, ...burn,
    ...(hdr === undefined ? {} : { hdr }),
    ...(form.mode === 'clips' ? { mode: 'clips' as const, ...(Object.keys(clips).length > 0 ? { clips } : {}) } : {}),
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
 * The form that settings fill: those of a preset applied to a timeline (`whole` false), which say everything that a preset keeps
 * (the picture, the sound, how subtitles are written, what is burned in, HDR, and each clip as a file of its own) and leave what
 * is of the one export as the form has it (the name of its file, its tracks and its buses, its start timecode); or those of a
 * job of the queue (`whole`), which the form is then all of, with the name of its file. What the settings leave out is as it is
 * at first. `extension` is that of the file where the settings name none (a preset's).
 *
 * The picture of a watermark is a file of one computer, which the page names only as the shell named it for one export: a job
 * that has one has it chosen again, and a preset, which holds none, leaves the one that the form has where it says nothing of
 * a watermark.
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
  const burn = settings.burn_in ?? {};
  const mark = burn.watermark;
  const data = burn.data;
  const hdr = settings.hdr ?? {};
  const anchor = (value: RenderAnchor | undefined, otherwise: RenderAnchor) => (value !== undefined && ANCHORS.includes(value) ? value : otherwise);
  const kept: DeliverForm = {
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
    mode: video && settings.mode === 'clips' ? 'clips' : 'single',
    handles: settings.clips?.handles ?? 0, clipName: settings.clips?.name ?? FIRST_CLIP_NAME,
    subtitleFormats: settings.subtitle_formats ?? ['srt'],
    watermark: mark === undefined ? (!whole && base.watermark.kind === 'image' ? base.watermark : first.watermark) : {
      kind: typeof mark.text === 'string' ? 'text' : 'image', image: null, text: mark.text ?? '',
      anchor: anchor(mark.anchor, 'bottom_right'), size: mark.size ?? (typeof mark.text === 'string' ? 0.04 : 0.15), opacity: mark.opacity ?? 1,
    },
    data: data === undefined ? first.data : {
      timecode: data.timecode === true, sourceTimecode: data.source_timecode === true, clipName: data.clip_name === true, frame: data.frame === true,
      text: data.text ?? '', background: data.background !== false, anchor: anchor(data.anchor, 'bottom'), ...(data.size === undefined ? {} : { size: data.size }),
    },
    light: hdr.light === 'measure' ? 'measure' : hdr.light === undefined ? 'written' : 'given',
    maxCll: typeof hdr.light === 'object' ? hdr.light.max_cll : first.maxCll,
    maxFall: typeof hdr.light === 'object' ? hdr.light.max_fall : first.maxFall,
    // HDR Vivid as the settings say it, whole: the panel shows it, and gives it back as it is.
    vivid: hdr.vivid,
  };
  if (!whole) return kept;
  return {
    ...kept,
    useRenderCache: settings.use_render_cache === true,
    file: dot > 0 ? leaf.slice(0, dot) : leaf !== '' ? leaf : base.file,
    replace: settings.replace === true,
    clipTracks: settings.clips?.tracks ?? [],
    buses: sound.buses ?? (sound.bus === undefined ? [] : [sound.bus]),
    subtitleTracks: settings.subtitle_tracks ?? [],
    startTimecode: settings.start_timecode ?? '',
  };
}

/** What stands in the way of adding a form to the queue, each by a name that the page has words for; none where nothing does. */
export type FormProblem = 'file' | 'braces' | 'variable' | 'clip_variables' | 'watermark' | 'timecode' | 'channels' | 'light' | 'targets' | 'no_subtitle_way';

/** The variables that a name holds, in lower case, and whether its braces are those of variables. */
export function variablesOf(name: string): { variables: string[]; braces: boolean } {
  const variables = [...name.matchAll(/\{([^{}]*)\}/g)].map(found => found[1].trim().toLowerCase());
  return { variables, braces: !/[{}]/.test(name.replace(/\{[^{}]*\}/g, '')) };
}
/** The names that DaVinci Resolve has for the variables, which the engine reads too; the last two are of each clip. */
const RESOLVE_NAMES = ['timeline name', 'project name', 'render codec', 'render resolution', 'frame rate', 'current date', 'current time'];
const RESOLVE_CLIP_NAMES = ['clip name', 'reel name'];
const OF_EACH_CLIP: readonly string[] = [...EACH_CLIP_VARIABLES, ...RESOLVE_CLIP_NAMES];

/**
 * What of a form cannot be asked for, as far as the page can tell without the engine: a name of a file that is none, braces that
 * are not of a variable and variables that the queue does not fill for a job of its kind (those of each clip in a job of one
 * film, the counter in a job of clips), the variables of each clip written both in the name of the file and in the names of the
 * films, the picture of a watermark that is not chosen, a start timecode that is not one, a codec of sound of two channels at the
 * most beside several buses, and a light that is not given. Everything else the engine says as the name is worked out
 * (`render.queue.name`), when the job is added, or when it starts.
 */
export function problemsOf(form: DeliverForm, startTimecodeOk: boolean): FormProblem[] {
  const problems: FormProblem[] = [];
  const file = form.file.trim();
  if (file === '' || file.length > 200 || /[/\\]/.test(file) || /^\.+$/.test(file)) problems.push('file');
  const clips = rendersClips(form);
  const named = variablesOf(form.file);
  const pattern = form.clipName.trim();
  // The names of the videos, where the form gives any: the pattern as it is at first is the engine's own, and is not asked for.
  const films = clips && pattern !== '' && pattern !== FIRST_CLIP_NAME ? variablesOf(pattern) : null;
  const taken = [...fileVariablesOf(form), ...RESOLVE_NAMES, ...(clips ? RESOLVE_CLIP_NAMES : [])];
  if (!named.braces || films?.braces === false) problems.push('braces');
  else if (named.variables.some(each => !taken.includes(each))
    || films?.variables.some(each => !CLIP_PATTERN_VARIABLES.includes(each) && !RESOLVE_NAMES.includes(each) && !RESOLVE_CLIP_NAMES.includes(each))) problems.push('variable');
  else if (films !== null && named.variables.some(each => OF_EACH_CLIP.includes(each)) && films.variables.some(each => OF_EACH_CLIP.includes(each))) problems.push('clip_variables');
  if (form.video && form.watermark.kind === 'image' && form.watermark.image === null) problems.push('watermark');
  if (form.video && form.startTimecode.trim() !== '' && !startTimecodeOk) problems.push('timecode');
  const codec = soundCodecOf(form);
  if (twoChannelsAtMost(codec) && form.video && form.buses.length > 1 && !form.splitChannels) problems.push('channels');
  if (form.light === 'given' && !(Number.isInteger(form.maxCll) && form.maxCll >= 1 && form.maxCll <= 10000 && Number.isInteger(form.maxFall) && form.maxFall >= 1 && form.maxFall <= form.maxCll)) problems.push('light');
  // What else is wrong with HDR Vivid, the engine says at its fields in the panel (`render.hdr.preview`).
  const targets = form.vivid?.targets ?? [];
  if (form.vivid?.enabled === true && form.vivid.curve === 'base' && formCarriesVivid(form)
    && !(targets.length >= 1 && targets.length <= 2 && new Set(targets).size === targets.length && targets.every(nits => Number.isFinite(nits) && nits > 100 && nits <= 10000))) problems.push('targets');
  if (form.subtitleTracks.length > 0 && form.subtitleFormats.filter(format => subtitleFormatsOf(form.extension).includes(format)).length === 0) problems.push('no_subtitle_way');
  return problems;
}

/** The rate of the sound that an `.mxf` holds, where the form is of one. */
export const fixedSoundRate = (form: DeliverForm): number | null => (form.extension === 'mxf' ? MXF_RATE : null);

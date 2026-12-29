/**
 * The engine of the studio as the page sees it: the project as `project.get` gives it, the
 * operations that change it, what the engine tells, and the page's own copy of the project,
 * kept as the engine tells of every change. See engine/PROTOCOL.md.
 *
 * The page reaches the engine only through the shell (`window.clavilux.engine`): it names no
 * path to it, and holds no handle of the window.
 */
import type { EngineBridge, EngineCallContext } from '../bridge';
import {
  keptClipAi, keptMediaAi, keptProjectAi,
  type AutoBins, type BeatsRef, type CaptionStyle, type ClipAi, type CueWord, type FrameInterpolation, type FusionAiInput, type FusionAiNode,
  type MagicMask, type MediaAi, type Motion, type MotionEffects, type NodeEffect, type OutputSuperScale, type Person, type ProjectAi, type Rule,
  type Scaled, type SmartBin, type SmoothCut, type SoundAi, type SoundClass, type Speaker, type SubtitleSettings, type SuperScale,
  type TrackCategory, type TranscriptRef,
} from './videoAiModel';

/** A rate of frames, as a fraction: 24000/1001 is 23.976 frames a second. */
export interface Rate {
  num: number;
  den: number;
}

/** A place in a source: a count of ticks, each `1/scale` of a second. */
export interface Time {
  ticks: number;
  scale: number;
}

/**
 * The number of a frame from `00:00:00:00`, at the rate of the timeline or of the media that it is
 * of, and whether it is written dropping frames (`01:00:00;00`), which only 29.97 frames a second
 * and its whole multiples do (engine/crates/model/src/timecode.rs). The engine writes both; a
 * client may leave `drop_frame` out, as not.
 */
export interface Timecode {
  frame: number;
  drop_frame?: boolean;
}

/** What tells a file from another one at the same path. */
export interface Identity {
  size: number;
  modified_us: number;
  digest: string;
}

/** The picture of a file. */
export interface VideoFacts {
  /** A decoded still holds its frame for the entire clip. */
  still?: boolean;
  width: number;
  height: number;
  rate: Rate;
  codec: string;
  bits: number;
  /** How far the picture is turned clockwise to be shown upright, in degrees. */
  rotation: number;
  /** A still mirrored left to right before it is turned (EXIF orientation 2, 4, 5 or 7). */
  mirror?: boolean;
}

/**
 * The sound of a file. `layout` and `streams` are left out where they were not read: the engine
 * reads them of media of an older project, and sets them by `set_media_streams` (PROTOCOL.md,
 * "Streams read later").
 */
export interface AudioFacts {
  rate: number;
  channels: number;
  codec: string;
  /** The layout of its channels, as libav names it (`5.1(side)`). */
  layout?: string;
  /** Each stream of sound of the file, numbered as libav numbers all its streams. */
  streams?: AudioStream[];
}

/** A stream of sound of a file. */
export interface AudioStream { index: number; channels: number; layout: string | null }

/**
 * What a file holds. A file without a picture has no `video`, one without sound no `audio`.
 * `timecode`, `reel` and `time_reference` are written only where the file says them, and only once
 * it was read for them: media probed before they were read gains them by `media.refresh`
 * (`set_media_timecode`).
 */
export interface Facts {
  duration: Time;
  video?: VideoFacts | null;
  audio?: AudioFacts | null;
  /** The timecode of its first frame, at the rate of its picture. */
  timecode?: Timecode;
  /** The name of its reel, or of its tape. */
  reel?: string;
  /**
   * Of sound alone: how long after midnight its first sample was taken, a count of samples at the
   * rate of its sound, as the time reference of a Broadcast Wave file says.
   */
  time_reference?: Time;
}

/** A copy of the picture of media whose every frame is a key frame, made by the engine. */
export interface Proxy {
  path: string;
  width: number;
  height: number;
  codec: string;
  digest_of_source: string;
}

/** A file that the project is cut from. `proxy` is left out where it has none. */
/**
 * The fields of media that a person writes (PROTOCOL.md, "Media's `slate`"): each a text of 1 to
 * 255 characters, and left out where it is not set.
 */
export interface Slate {
  camera?: string;
  angle?: string;
  scene?: string;
  shot?: string;
  take?: string;
}

export interface Media {
  id: string;
  name: string;
  bin: string | null;
  /** The start of the first frame marked. */
  mark_in: Time | null;
  /**
   * Where the range marked ends: the start of the frame after the Out frame, which is in it, as
   * DaVinci Resolve's Out point is the last frame (Reference Manual 20, pp. 760, 824). Pressing O
   * at frame n keeps the start of n + 1; the Out is shown as frame n (see `outFrame`).
   */
  mark_out: Time | null;
  path: string;
  identity: Identity;
  facts: Facts;
  proxy?: Proxy;
  /**
   * Its input colour space and data levels set by hand. The engine always writes it; media that a
   * client builds may leave it out, and is read as none set (`keptOverride`).
   */
  color_override?: ColorOverride;
  /** Source audio tracks copied into new timeline instances; absent uses the original layout. */
  audio_config?: MediaAudioTrack[];
  /** What a person wrote of it: its camera, angle, scene, shot and take. Absent where none is set. */
  slate?: Slate;
  /** What it sets of the developing of its camera raw, for every clip of it (PROTOCOL.md, "Camera raw"). The engine writes it only where something is set. */
  raw?: CameraRaw;
  /** The id of the plugin that read it when it was taken in (PROTOCOL.md, "Camera raw"). Absent for media that the engine reads itself. */
  read_by?: string;
  /**
   * What it holds of the AI features (PROTOCOL.md, "Video AI"): its transcript, the people seen in it, the class of its sound, its
   * beats, its Super Scale and the file that Super Scale made of it. The engine writes it only where it holds something.
   */
  ai?: MediaAi;
}

export type TrackKind = 'video' | 'audio' | 'subtitle';
export type Monitor = 'source' | 'timeline';
export interface Bin { id: string; name: string; parent: string | null }
export interface Speed { num: number; den: number }
/** A speed point of a clip: the speed from frame `frame` of the clip on, to the next point or the end. Below 0 backward, 0/1 a freeze. */
export interface SpeedPoint { frame: number; speed: Speed }
/** The speed points of a clip whose speed changes on the way (`set_retime`). */
export interface Retime { points: SpeedPoint[] }
/**
 * What a clip shows at a frame whose place in its source lies between two pictures of its media, its
 * Retime Process: the one picture that the place is in (`nearest`), that picture mixed with the one
 * after it by how far between them the place lies (`frame_blend`), or the same two each moved along the
 * motion between them before they are mixed so (`optical_flow`). Frame Blend and Optical Flow show two
 * pictures at the same frames, and one where Nearest shows one.
 */
export type RetimeProcess = 'nearest' | 'frame_blend' | 'optical_flow';
/** The Retime Processes, in the order of DaVinci's menu. */
export const RETIME_PROCESSES: readonly RetimeProcess[] = ['nearest', 'frame_blend', 'optical_flow'];
/**
 * The Method of the stabilizer of a clip (Stabilization of the Inspector, Reference Manual 20, pp. 633–634 and 1064–1065):
 * how much of the motion of the picture is taken to be the camera's, all of a homography (`perspective`), a shift with a turn
 * and a zoom (`similarity`), or a shift alone (`translation`).
 */
export type StabilizeMethod = 'perspective' | 'similarity' | 'translation';
/** The Methods of the stabilizer, in the order of DaVinci's menu. */
export const STABILIZE_METHODS: readonly StabilizeMethod[] = ['perspective', 'similarity', 'translation'];
/**
 * The motion of the whole picture at a frame of the source since the first frame measured, about the middle of the frame:
 * the eight numbers of a tracked motion, its shifts in pixels of the frames measured and its turn in radians.
 */
export type StabilizeMotion = [pan: number, tilt: number, zoom: number, rotate: number, aspect: number, shear: number, yaw: number, pitch: number];
/**
 * What the engine measured of a clip for its stabilizer (`track.stabilize`): the Method that the motion was measured for, the
 * `[width, height]` of the frames measured, and the motion at each frame of the source, by the frame as a JSON key.
 */
export interface StabilizeAnalysis { method: StabilizeMethod; size: [number, number]; path: Record<string, StabilizeMotion> }
/**
 * The stabilizer of a clip of a video track (schema 5, PROTOCOL.md "The stabilizer"): its Method and its controls, fixed
 * numbers that take no keys, and what was measured, left out before the clip is measured. Camera Lock leaves Smooth and the
 * Cropping Ratio no say; the Cropping Ratio and Smooth go from 0 to 1, the Strength from -1 to 1.
 */
export interface Stabilize {
  method: StabilizeMethod; camera_lock: boolean; zoom: boolean; cropping_ratio: number; smooth: number; strength: number;
  analysis?: StabilizeAnalysis;
}
/** The stabilizer as a clip is given it at first, and as the Inspector shows a clip that has none: measured for nothing yet. */
export const DEFAULT_STABILIZE: Readonly<Stabilize> = { method: 'perspective', camera_lock: false, zoom: true, cropping_ratio: 0.5, smooth: 0.25, strength: 1 };
/** A control of a stabilizer: any of its fields but what was measured. */
export type StabilizeControl = Exclude<keyof Stabilize, 'analysis'>;
/** The controls of a stabilizer, in the order of the Inspector. */
export const STABILIZE_CONTROLS: readonly StabilizeControl[] = ['method', 'camera_lock', 'zoom', 'cropping_ratio', 'smooth', 'strength'];
/** Some of the controls of a stabilizer, as `set_stabilize_settings` sets them: a control left out is kept. */
export type StabilizeSettings = Partial<Pick<Stabilize, StabilizeControl>>;
/**
 * Whether a stabilizer is to be measured again to stabilize as its Method says: it has an analysis that was measured for
 * another Method, which is kept and still drawn meanwhile. One that was never measured says nothing of it.
 */
export function analysedForAnother(stabilize: Stabilize | undefined): boolean {
  if (stabilize === undefined || stabilize.analysis === undefined) return false;
  return stabilize.analysis.method !== stabilize.method;
}
/**
 * Where the picture of a clip is put. Each setting is a number or keys, at the frames that the keys
 * of the clip's grade count (`keyClockOf`); the engine writes a setting with no keys as a number.
 */
export interface Transform { x: Param; y: Param; scale: Param; rotation: Param; opacity: Param }
/**
 * How much of the picture of a clip is cut away at each side (schema 5): the sides as shares of its
 * width and height, from 0 to 1, and the softness as the share of its height over which each cut
 * edge fades. Each is a number or keys, as the settings of a transform are.
 */
export interface Crop { left: Param; right: Param; top: Param; bottom: Param; softness: Param }
/** The picture whole: the crop of a clip that says nothing of it. */
export const NO_CROP: Crop = { left: 0, right: 0, top: 0, bottom: 0, softness: 0 };
/**
 * How the text of a title is drawn. Its size, in pixels of the timeline from 1 to 4096, and the place of
 * its anchor, as shares of the picture, are each a number or keys, as the settings of a transform are:
 * the keys of a title count its own frames from its first, 0. The font, the colour and the side of the
 * anchor are one value on every frame.
 */
export interface TitleStyle {
  font: string; size: Param; color: string; x: Param; y: Param; align: 'left' | 'center' | 'right';
  /** An outline around the glyphs. Left out, none. */
  stroke?: TitleStroke;
  /** A shadow cast by the text, outline and all. Left out, none. */
  shadow?: TitleShadow;
  /** A box behind the whole text. Left out, none. */
  background?: TitleBackground;
  /** Runs of the text drawn otherwise than the style says, in order and apart. Left out, none. */
  spans?: TitleSpan[];
}
/** The outline of a title: `#rrggbbaa`, and its width in pixels of the timeline from 0 to 256, a number or keys (`title.stroke.width`). */
export interface TitleStroke { color: string; width: Param }
/**
 * The shadow of a title: `#rrggbbaa`, how far it falls right and down in pixels of the timeline from -1024 to 1024, and its
 * blur, a Gaussian of that sigma in pixels from 0 to 256; each a number or keys (`title.shadow.x`, `.y`, `.blur`).
 */
export interface TitleShadow { color: string; x: Param; y: Param; blur: Param }
/**
 * The box behind a title: `#rrggbbaa`, how far it reaches past the text in pixels of the timeline from 0 to 1024, and the
 * radius of its corners from 0 to 512; each a number or keys (`title.background.padding`, `.radius`).
 */
export interface TitleBackground { color: string; padding: Param; radius: Param }
/**
 * A run of the text of a title, from the character `from` to the one before `to`, counted in Unicode scalar values
 * (`from < to ≤` the length of the text), drawn in its own colour, at its own share of the size of the title (0.1 to 10), bold,
 * italic or in its own family, where it says so; what it leaves out is as the style says. Up to 256, in order, none over
 * another; none takes keys. The engine refuses a text that ends before one of them.
 */
export interface TitleSpan { from: number; to: number; color?: string; scale?: number; bold?: boolean; italic?: boolean; font?: string }
/** The parts of the style of a title that it may have or not, each with settings that take keys. */
export type TitlePart = 'stroke' | 'shadow' | 'background';
/** Each part of the style of a title as the Inspector gives it, where it is turned on: black, the shadow at half and the box at 60%. */
export const DEFAULT_TITLE_PARTS: Readonly<{ stroke: TitleStroke; shadow: TitleShadow; background: TitleBackground }> = {
  stroke: { color: '#000000ff', width: 4 },
  shadow: { color: '#00000080', x: 4, y: 4, blur: 4 },
  background: { color: '#00000099', padding: 16, radius: 8 },
};
export type ClipSource =
  | { kind: 'media'; media: string; in: Time }
  | { kind: 'title'; text: string; style: TitleStyle }
  | { kind: 'color'; color: string }
  /** A track of another timeline of the project, from a place in that timeline (PROTOCOL.md, a stored `source`). */
  | { kind: 'nested'; timeline: string; track: string; in: Time };
export interface Clip {
  id: string;
  start: number;
  length: number;
  source: ClipSource;
  enabled: boolean;
  speed: Speed;
  reverse: boolean;
  /** Its speed points, where its speed changes on the way (schema 5): then `speed` is 1/1 and `reverse` false. A clip of one speed has none. */
  retime?: Retime;
  /** Its Retime Process (schema 5). The engine writes it only where it is not `nearest`; left out, nearest. */
  retime_process?: RetimeProcess;
  link: string | null;
  transform: Transform;
  /** How much of its picture is cut away (schema 5). The engine always writes it; left out, none. */
  crop?: Crop;
  /** How its picture is laid over the tracks below it (schema 5). Left out, normal. */
  composite?: Composite;
  /** Decibels from -96 to 24: one number, or keyframes at times of the source (schema 4). */
  gain_db: AudioParam;
  /** From -1 (left) to 1 (right): one number, or keyframes. */
  pan: AudioParam;
  fade_in: number;
  fade_out: number;
  /** Its grade, which colours its picture before it is put on the tracks below it. A clip of sound keeps one too. */
  grade: Grade;
  /** The group that it is graded in, or null. */
  group: string | null;
  // The sound of schema 4 (engine/crates/model/src/audio.rs). The engine always writes these; a
  // clip that a client builds may leave them out, and is read with the defaults.
  /** How its sound fades in, where not over `fade_in` frames on a straight line. */
  audio_fade_in?: AudioFade | null;
  /** How its sound fades out, where not over `fade_out` frames on a straight line. */
  audio_fade_out?: AudioFade | null;
  /** Its equalizer of 4 bands, off for a new clip. */
  eq?: Equalizer;
  /** Its effects, in order. */
  effects?: Insert[];
  /** Whether a change of speed keeps its pitch: not, for a new clip. */
  pitch_correction?: boolean;
  pitch?: ClipPitch;
  /** What each channel of its track plays, or null for its channels mixed as libav mixes them. */
  channels?: ChannelMap[] | null;
  /**
   * Its composition, the graph of nodes that makes its picture (PROTOCOL.md, "Compositions"). Only a clip of a
   * video track has one, and the engine writes it only on a clip that has: left out, the clip shows its source.
   */
  fusion?: Composition;
  /**
   * Its stabilizer (schema 5, PROTOCOL.md "The stabilizer"), which moves each picture of its source before its composition, its
   * grade, its transform and its crop. Only a clip of a video track has one, and the engine writes it only on a clip that
   * has: left out, the clip shows its source as it is. Edits that copy the clip keep it, as the engine does.
   */
  stabilize?: Stabilize;
  /**
   * A name of its own, of 1 to 100 characters (Reference Manual 20, p. 879). The engine writes it only on a clip that
   * has one: left out, the clip is shown and exported by the name of its media, or of what it is (`clipName`).
   */
  name?: string;
  /**
   * Its markers, in the order of their places: of a clip of media, ticks of its media in the scale of its duration, from
   * its start, as its `source.in`; of a title or a colour, its own frames from its first. They stay on their moments of
   * the source however the clip is moved, trimmed or cut, and one that the clip does not show is kept, and not shown.
   * The engine writes them only where there is one.
   */
  markers?: Marker[];
  /** What it sets of the developing of the camera raw that it shows, over what its media and the project set (PROTOCOL.md, "Camera raw"). The engine writes it only where something is set. */
  raw?: CameraRaw;
  /** Its marks for the render cache, Render Cache Fusion Output and Color Output (PROTOCOL.md, "Render cache"). They decide no pixel. The engine writes them only where one is set. */
  cache?: ClipCache;
  /** What it sets of the AI features (PROTOCOL.md, "Video AI"): its motion estimation and its sound by models. The engine writes it only where it sets something. */
  ai?: ClipAi;
}
/** How a clip asks for the cache of its picture before its grade (Render Cache Fusion Output): as the mode of the project has it, always, or never. */
export type CacheMark = 'auto' | 'on' | 'off';
/** The marks of a clip for the render cache; each is written only where it is not its default (`auto`, `false`). */
export interface ClipCache { fusion_output?: CacheMark; color_output?: boolean }
/** What the render cache of a project keeps (Playback > Render Cache). */
export type CacheMode = 'off' | 'smart' | 'user';
/** How the entries of the render cache are written: as drawn, to the bit, or in 10 bits for the player only. */
export type CacheFormat = 'lossless' | 'lossy';
/** The settings of the render cache of a project; each is written only where it is not its default (`smart`, `lossless`, `false`, `false`, `true`). */
export interface CacheSettings {
  mode?: CacheMode; format?: CacheFormat; user_transitions?: boolean; user_composites?: boolean; user_fusion_effects?: boolean;
}
/** How one clip gives way to another: the first three and `smooth_cut` (Smooth Cut, PROTOCOL.md "Speed Warp and Smooth Cut") on tracks of picture, `crossfade` on tracks of sound. */
export type TransitionKind = 'dissolve' | 'dip_black' | 'dip_white' | 'crossfade' | 'smooth_cut';
export type Alignment = 'start' | 'center' | 'end';
/** The level of a side of a crossfade: 0 dB a straight line (new), +3 dB equal power, -3 dB `t^1.5`. */
export type CrossfadeLevel = -3 | 0 | 3;
export interface Transition {
  id: string; kind: TransitionKind; left: string; right: string; length: number; align: Alignment;
  /** How the clip that starts at the cut rises, on a crossfade. Left out, 0. */
  fade_in_level_db?: CrossfadeLevel;
  /** How the clip that ends at the cut falls, on a crossfade. Left out, 0. */
  fade_out_level_db?: CrossfadeLevel;
  /** The settings of a Smooth Cut, on one of that kind only. Left out, `DEFAULT_SMOOTH_CUT`. */
  smooth?: SmoothCut;
}
/**
 * A subtitle. `words` are the words of a subtitle made from a transcript, which a styled track shows as they are said (PROTOCOL.md,
 * "Animated subtitles"): written only where there are some, and taken away by a change of its start, its length or its text that gives none.
 */
export interface Cue { id: string; start: number; length: number; text: string; words?: CueWord[] }
/** The colours of a marker, those of DaVinci Resolve's markers, in the order of its menu. */
export const MARKER_COLORS = [
  'blue', 'cyan', 'green', 'yellow', 'red', 'pink', 'purple', 'fuchsia', 'rose', 'lavender', 'sky', 'mint', 'lemon', 'sand', 'cocoa', 'cream',
] as const;
export type MarkerColor = (typeof MARKER_COLORS)[number];
/** The most markers of a timeline, or of a clip; the most characters of the name of one, and of its note. */
export const MOST_MARKERS = 4096;
export const LONGEST_MARKER_NAME = 100;
export const LONGEST_MARKER_NOTE = 1000;
/**
 * A marker of a timeline or of a clip (PROTOCOL.md, "Markers"): at a frame of its timeline, or at a place of the source
 * of its clip; lasting `length` in the same unit, 0 for a point. Its id names it among the markers of its timeline or
 * of its clip only, and no two of them are at one place.
 */
export interface Marker { id: string; at: number; length: number; color: MarkerColor; name: string; note: string }
/** A marker as a client gives it: what is left out is 0, blue and empty; an empty id is given one by the engine. */
export type NewMarker = Pick<Marker, 'id' | 'at'> & Partial<Marker>;
interface TrackBase { id: string; name: string; enabled: boolean; locked: boolean; color?: string | null }
/**
 * What a audio track has of its own (schema 4): written by the engine for tracks of sound only,
 * and each may be left out by a client, as the default.
 */
export interface TrackSound {
  format?: TrackFormat;
  /** As many as its format has, or from 1 to 24 for an adaptive track (which may not leave it out). */
  channels?: number;
  order?: 'smpte' | 'film';
  /** Not heard nor rendered, but read and metered (unlike `enabled: false`, Disable Track). */
  mute?: boolean;
  solo?: boolean;
  solo_safe?: boolean;
  /** Its delay made up with the others' (ADC): on for a new track. */
  adc?: boolean;
  /** The Automation Arm (T16b): armed (`true`), not (`false`), Safe (never recorded nor pasted over) or Off (its lanes not played). */
  automation_arm?: AutomationArm;
  /** At unity, out to bus B1 where the timeline has it and to none where not, where it is left out. */
  strip?: Strip;
  lanes?: Lanes;
}
export interface ClipTrack extends TrackBase, TrackSound {
  kind: 'video' | 'audio'; clips: Clip[]; transitions: Transition[];
  /** Of a audio track: its Track Category, set by hand, which the AI Audio Assistant reads first. Written only where it is set. */
  category?: TrackCategory;
}
export interface SubtitleTrack extends TrackBase {
  kind: 'subtitle'; language: string; cues: Cue[];
  /** How its subtitles are drawn and burned in (PROTOCOL.md, "Animated subtitles"). Written only where it has one: without, they are drawn as ever. */
  caption_style?: CaptionStyle;
}
export type Track = ClipTrack | SubtitleTrack;
export interface Timeline {
  id: string;
  name: string;
  rate: Rate;
  width: number;
  height: number;
  sample_rate: number;
  tracks: Track[];
  /** Its grade, which colours the picture once its tracks are put together. */
  grade: Grade;
  // The sound of schema 4; each may be left out by a client, as a new timeline has it.
  /** Its buses: one, B1 "Bus 1", stereo, for a new timeline. */
  buses?: Bus[];
  vcas?: Vca[];
  track_groups?: TrackGroup[];
  audio?: TimelineAudio;
  /**
   * The timecode of its first frame, frame 0. The engine writes it only where it is not `00:00:00:00` without drop-frame:
   * left out, that, as a timeline made before it could start elsewhere (`startTimecode`). A new timeline is given one
   * hour (`hourTimecode`).
   */
  start_timecode?: Timecode;
  /** Its markers, each at a frame of the timeline, in the order of their frames. Written only where there is one. */
  markers?: Marker[];
  /** What makes it a multicam clip, shown among the media of its bin and not among the timelines. Written only on one. */
  multicam?: Multicam;
}

/** An angle of a multicam clip: its name, and the track of its picture, of its sound, or both. */
export interface MulticamAngle { name: string; video?: string; audio?: string }
/** How the angles of a multicam clip were laid against each other when it was made. */
export type MulticamSync = 'timecode' | 'in' | 'out' | 'sound';
/** How the angles of a new multicam clip are named. */
export type AngleNames = 'sequential' | 'angle' | 'camera' | 'name';
/** What makes a timeline a multicam clip: its angles in order, how they were synced, and the bin it is kept in. */
export interface Multicam { angles: MulticamAngle[]; sync: MulticamSync; bin: string | null }
export interface SyncDrift { ppm: number; seconds: number; frames: number; warns: boolean; over: number; rms: number }
/** What `multicam.create` answers: the transaction, the new multicam clip, and the media that could not be laid, with why. */
export interface MulticamCreated extends Applied {
  residual_frames?: number;
  isolated?: string[];
  timeline: string | null;
  unsynced: { media: string; reason: string }[];
  /** Where each media laid starts from the earliest (in flicks), and how surely it was joined. */
  alignments?: { drift?: SyncDrift; relative_to?: string; media: string; offset: { ticks: number; scale: number }; confidence: number }[];
}
/** What a sync by sound answers at once: the job that reads the files, told by `sync.analysis` (PROTOCOL.md, "Sync by sound as a job"). */
export interface SyncStarted { job: string }
/** What `timeline.auto_align` answers: the transaction, the clip the others were aligned to, those moved and those not. */
export interface ClipsAligned extends Applied {
  reference: string;
  aligned: { drift?: SyncDrift; clip: string; delta: number; confidence: number }[];
  unsynced: { clip: string; reason: string }[];
}
/** What `media.auto_sync_audio` answers: the transaction, a synced clip of each picture, and the media not synced. */
export interface AudioSynced extends Applied {
  synced: { drift?: SyncDrift; media: string; audio: string; segments?: { drift?: SyncDrift; audio: string; offset: Time; confidence: number }[]; timeline: string; offset: { ticks: number; scale: number }; confidence: number }[];
  unsynced: { media: string; reason: string }[];
}
/** How a sync by sound goes and ends, to every connection. */
export type SyncAnalysis =
  | { job: string; state: 'running'; read: number; files: number; matched: number; pairs: number; done: number; total: number }
  | ({ job: string; state: 'done'; method: 'multicam.create' } & MulticamCreated)
  | ({ job: string; state: 'done'; method: 'timeline.auto_align' } & ClipsAligned)
  | ({ job: string; state: 'done'; method: 'media.auto_sync_audio' } & AudioSynced)
  | { job: string; state: 'failed'; method?: string; message: string; reason?: string; refused?: EngineFailure; unsynced?: { media?: string; clip?: string; reason: string }[] }
  | { job: string; state: 'cancelled' };
/**
 * A project. `color` is always written by the engine; a project that a client builds may leave it
 * out, and it is read as not colour managed (`keptColor`). `photos` and `albums` (schema 6) are
 * written only where there are some, and are none where they are left out.
 */
export interface Project {
  schema: 6; next_id: number; bins: Bin[]; media: Media[]; timelines: Timeline[]; groups: Group[]; color?: ColorSettings;
  photos?: Photo[]; albums?: PhotoAlbum[];
  /** What the project sets of the developing of camera raw, by the id of the source that reads the files (PROTOCOL.md, "Camera raw"). The engine writes it only where something is set. */
  raw?: Record<string, CameraRaw>;
  /** The settings of its render cache (PROTOCOL.md, "Render cache"). The engine writes them only where they are not the defaults. */
  cache?: CacheSettings;
  /**
   * What it holds of the AI features (PROTOCOL.md, "Video AI"): its speakers, people and smart bins, and the settings of Subtitles and
   * Transcription, of Frame Interpolation and of Output Scaling. The engine writes it only where something is set.
   */
  ai?: ProjectAi;
}
/** Settings of the developing of camera raw: values by the ids that the source of the file gives its settings (PROTOCOL.md, "Camera raw"). */
export type CameraRaw = Record<string, number | boolean | string>;

// Photos (schema 6, PROTOCOL.md "Photos"; engine/crates/model/src/photo.rs), as the Photo page of
// DaVinci Resolve 21 keeps them: stills of the media pool with looks of their own, kept in albums.

/** Whether a photo is picked or rejected. */
export type PhotoFlag = 'none' | 'pick' | 'reject';
export const PHOTO_FLAGS: readonly PhotoFlag[] = ['none', 'pick', 'reject'];
/** The colour labels of a photo: the sixteen clip colours of Resolve, Orange to Chocolate, in the order of its menu. */
export const PHOTO_LABELS = [
  'orange', 'apricot', 'yellow', 'lime', 'olive', 'green', 'teal', 'navy',
  'blue', 'purple', 'violet', 'pink', 'tan', 'beige', 'brown', 'chocolate',
] as const;
export type PhotoLabel = (typeof PHOTO_LABELS)[number];
/** The most stars of a photo. */
export const MOST_STARS = 5;
/** The name of the first version of a photo, as Resolve names a first version. */
export const FIRST_VERSION = 'Version 1';
/** A rectangle of a picture, in its pixels from its top left. */
export interface PhotoRect { x: number; y: number; width: number; height: number }
/**
 * How a photo is framed in its own pixels, in this order: upright (its media's rotation), turned clockwise by `turns`
 * quarter turns (0–3), flipped as it is then seen, straightened clockwise by `angle` degrees (−45…45) about its middle on a
 * canvas of the turned picture's size, and cropped to `crop` of that canvas (`null`: all of it). The photo is of the size of
 * its crop, each side rounded to a whole pixel.
 */
export interface PhotoFrame { crop: PhotoRect | null; angle: number; turns: number; flip_horizontal: boolean; flip_vertical: boolean }
/**
 * A version of a photo: its name, its grade (no keys, no tracked window) and its frame; and, where it has them (the engine
 * writes them only then), the still that it starts from in place of the photo's own (`media`: Apple's render of an edit, the
 * JPEG of a pair of RAW and JPEG), whose picture its frame is of, and the video that it plays as the live part in place of
 * the photo's (`live_video`); the last preset of the Photo page applied to it (`preset`), whose amount can be moved again; and its
 * lens corrections (`lens`). `raw` is how the camera raw that it starts from is developed, as the Raw tab sets it (PROTOCOL.md,
 * "Camera raw"). Its `layers` (PROTOCOL.md, "Layers of photos"), from the bottom (just above its picture) to the top, exactly one
 * of them the grade layer, where its `grade` is done; what is selected of its picture (`selection`); its effects and detail
 * (`effects`, "Effects of photos"); and whether its picture holds pixels that a generative model made (`generated`): each written
 * only where it is there.
 */
export interface PhotoLook {
  name: string; media?: string; grade: Grade; frame: PhotoFrame; live_video?: string; preset?: AppliedPreset; raw?: CameraRaw;
  lens?: PhotoLens; layers?: PhotoLayer[]; selection?: PhotoSelection; effects?: PhotoEffects; generated?: boolean;
}
/**
 * Which profile corrects the lens of a photo: the one that its file leads to (`auto`: of the Lensfun database that is installed,
 * by the camera and the lens that the file names, else what a DNG holds), none, or a lens of the database named by its maker and model.
 */
export type PhotoLensProfile = { kind: 'auto' } | { kind: 'none' } | { kind: 'named'; maker: string; model: string };
/** Which mode of Upright set the values of a Transform last: told, not used. */
export type PhotoUpright = 'auto' | 'level' | 'vertical' | 'full';
/**
 * A Transform of the perspective, after the lens is corrected: `vertical`, `horizontal` and `aspect` −1…1, `rotate` −10…10 degrees,
 * `scale` 0.5…1.5; and the mode of Upright that set them last, written only where one did.
 */
export interface PhotoTransform { vertical: number; horizontal: number; rotate: number; scale: number; aspect: number; upright?: PhotoUpright }
/**
 * The lens corrections of a version of a photo (Lightroom's Lens Corrections and Transform), written only where it has some: the
 * amounts of the profile's distortion, lateral chromatic aberration and vignetting (0…2, 1 as measured), a distortion and a
 * vignetting of one's own (−1…1), and a Transform; and Constrain Crop (`constrain`: the corrected picture made as large as it must
 * be that no edge of nothing shows), written only where it is set. Every field but `constrain` and `transform.upright` is there
 * where `lens` is.
 */
export interface PhotoLens {
  profile: PhotoLensProfile; distortion: number; tca: number; vignetting: number; manual_distortion: number; manual_vignetting: number;
  transform: PhotoTransform; constrain?: boolean;
}
/** The bounds of a lens's settings, as the engine checks them (`model/src/lens.rs`). */
export const MOST_LENS_AMOUNT = 2;
export const MOST_LENS_MANUAL = 1;
export const MOST_LENS_ROTATE = 10;
export const LENS_SCALE: readonly [number, number] = [0.5, 1.5];
/** The lens settings that a first change starts from: the profile found, all of it, and nothing of one's own. */
export function newPhotoLens(): PhotoLens {
  return {
    profile: { kind: 'auto' }, distortion: 1, tca: 1, vignetting: 1, manual_distortion: 0, manual_vignetting: 0,
    transform: { vertical: 0, horizontal: 0, rotate: 0, scale: 1, aspect: 0 },
  };
}
/** What the file of a photo may not say, of what finds its lens profile. */
export type PhotoLensFact = 'camera' | 'lens' | 'focal_length' | 'aperture' | 'distance';
/** A lens of the profile database that can be chosen, and which corrections its profile holds. */
export interface PhotoLensChoice { maker: string; model: string; distortion: boolean; tca: boolean; vignetting: boolean }
/**
 * What `photo.lens` tells of a photo: whether a Lensfun database is installed, what its file says (camera, lens, focal length in mm,
 * f-number, distance in metres) and does not (`missing`), the profile that `auto` uses (`found`), the corrections that a DNG holds
 * (`embedded`, used by `auto` where none is found), and the profiles to choose from (best matches first; at most 500).
 */
export interface PhotoLensInfo {
  selected_available?: boolean | null;
  photo: string; database: boolean; camera: { maker: string; model: string } | null; lens: string | null;
  focal_length: number | null; aperture: number | null; distance: number | null; missing: PhotoLensFact[];
  found: { maker: string; model: string } | null; embedded: { distortion: boolean; tca: boolean; vignetting: boolean } | null;
  profiles: PhotoLensChoice[];
}

// The layers of a version of a photo (PROTOCOL.md, "Layers of photos"; engine/crates/model/src/layers.rs), its selection, its
// effects and detail ("Effects of photos"; photo_effects.rs) and its beauty ("Beauty of photos"; beauty.rs). A bitmap of a stack
// (the pixels of a pixel layer, a mask, a selection, the field of a liquify layer) is a set of tiles of the project's pixel store,
// named by its hash, 64 lowercase hexadecimal digits ("The pixel store of a project"), of the picture's size in its pixels.

/** The id of the grade layer of every stack of layers. */
export const GRADE_LAYER = 'grade';
/** The most layers of a version, the grade layer not counted. */
export const MOST_LAYERS = 100;
/** How many pixels of the picture a cell of the field of a liquify layer, of its freeze mask and of the masks of an analysis is, each way. */
export const FIELD_CELL = 4;
/** An affine map `[a, b, c, d, e, f]` of the pixels of a pixel layer to those of the picture: x' = a·x + c·y + e, y' = b·x + d·y + f. */
export type Affine = [number, number, number, number, number, number];
/** The map that moves nothing: a pixel layer placed by it is written without its `transform`. */
export const IDENTITY_AFFINE: readonly [number, number, number, number, number, number] = [1, 0, 0, 1, 0, 0];
/** Whether an affine map moves nothing, as the engine tells it: each of its six numbers that of the identity. */
export function isIdentityAffine(affine: readonly number[]): boolean {
  return affine.length === IDENTITY_AFFINE.length && affine.every((value, at) => value === IDENTITY_AFFINE[at]);
}
/**
 * The mask of a layer: a set of `r8` of the picture's size, in picture pixels (not moved with a pixel layer's transform), 255
 * showing the layer. One that is not `enabled` draws the layer as if it had none; `enabled` is written only where it is false.
 */
export interface LayerMask { pixels: string; enabled?: boolean }
/** What is selected of the picture of a version: a set of `r8` of the picture's size, 255 selected. */
export interface PhotoSelection { mask: string }
/** Skin smoothing by frequency separation: `strength` and `texture` (1 keeps all the fine texture) 0…1, `radius` 0.5…500 picture pixels. */
export interface Smooth { strength: number; texture: number; radius: number }

/** Sharpening, as Lightroom's Detail panel has it: Amount 0…1.5 (its 0…150), Radius 0.5…3 output pixels, Detail and Masking 0…1. */
export interface PhotoSharpen { amount: number; radius: number; detail: number; masking: number }
/** Noise reduction of the luminance and of the colour: each 0…1 (Lightroom's 0…100). */
export interface PhotoNoise {
  luminance: number; luminance_detail: number; luminance_contrast: number; color: number; color_detail: number; color_smoothness: number;
}
/** How a vignette after the crop is laid on: keeping the highlights, keeping the colours, or painted over. */
export type VignetteStyle = 'highlight_priority' | 'color_priority' | 'paint_overlay';
/** A vignette after the crop: `amount` −1…1 (darker below 0), `midpoint`, `feather` and `highlights` 0…1, `roundness` −1…1. */
export interface PhotoVignette { style: VignetteStyle; amount: number; midpoint: number; roundness: number; feather: number; highlights: number }
/** Grain: `amount`, `size` and `roughness` 0…1. */
export interface PhotoGrain { amount: number; size: number; roughness: number }
/** The effects and detail of a version (Lightroom's Detail and Effects panels): each group written only where it is set; of no group, none. */
export interface PhotoEffects { sharpen?: PhotoSharpen; noise?: PhotoNoise; vignette?: PhotoVignette; grain?: PhotoGrain }

/** A style of one-click beauty. */
export type Style = 'natural' | 'refined';
/** An item of a beauty layer set by hand, which a change of the style or of the strength keeps. */
export type BeautyItem = 'smoothing' | 'texture' | 'brighten' | 'eyes' | 'teeth' | 'blemishes';
/** An item of a reshape layer set by hand. */
export type ReshapeItem = 'eyes' | 'face' | 'chin' | 'body' | 'legs';
/** Which blemishes a beauty layer heals: none, the red ones (Natural), or the red and the dark ones (Refined). */
export type Blemishes = 'off' | 'red' | 'red_and_dark';
/** A spot healed by a beauty layer, in picture pixels: its centre and its radius. */
export interface Spot { x: number; y: number; radius: number }
/** What one face has of its own on a beauty layer, by its id in the analysis: off, or values of its own. */
export interface FaceBeauty { face: string; off?: boolean; smoothing?: number; brighten?: number; eyes?: number; teeth?: number }
/**
 * The beauty items of a beauty layer (PROTOCOL.md, "Beauty of photos"): the analysis that it is of (the engine fills it in; a
 * `set_layer` of a content without one keeps the layer's own), a style and its strength (1 where it is not written), smoothing
 * (0…0.85), texture (0.8…1), brighten (0…0.6), eyes and teeth (0…0.8), the blemishes and the moles that it heals, the items set by
 * hand, the faces of their own, and the spots that it heals and those taken away by hand. What is not written is none, false or
 * empty.
 */
export interface Beauty {
  analysis?: string; style?: Style; strength?: number;
  smoothing: number; texture: number; brighten: number; eyes: number; teeth: number; blemishes: Blemishes; moles?: boolean;
  edited?: BeautyItem[]; faces?: FaceBeauty[]; spots?: Spot[]; rejected?: Spot[];
}
/** What one face has of its own on a reshape layer: off, or its own eyes, face slimming and chin. */
export interface FaceShape { face: string; off?: boolean; eyes?: number; face_slim?: number; chin?: number }
/**
 * The automatic reshaping of a reshape layer: the analysis that it is of, a style and its strength, the eyes, the face, the body
 * and the legs (0…1) and the chin (−1…1); the protection of the background of the body, 1 or 2 (2 where it is not written); whether
 * every face is reshaped, not only the subjects; the person whose body and legs are reshaped (the largest where none is written) and
 * the band of rows of the upright picture that the legs are stretched over, `[y0, y1]` (written with `legs` or `person`, never by
 * the engine on its own); the items set by hand and the faces of their own.
 */
export interface Reshape {
  analysis?: string; style?: Style; strength?: number;
  eyes: number; face: number; chin: number; body: number; legs: number;
  protect?: 1 | 2; all_faces?: boolean; person?: string; band?: [number, number];
  edited?: ReshapeItem[]; faces?: FaceShape[];
}
/** What copied settings carry of a beauty layer: its settings, without its analysis, its faces and its spots. */
export interface BeautyCopy {
  style?: Style; strength?: number; smoothing: number; texture: number; brighten: number; eyes: number; teeth: number;
  blemishes: Blemishes; moles?: boolean; edited?: BeautyItem[];
}
/** What copied settings carry of a reshape layer: its settings, without its analysis, its band, its person and its faces. */
export interface ReshapeCopy {
  style?: Style; strength?: number; eyes: number; face: number; chin: number; body: number; legs: number;
  protect?: 1 | 2; all_faces?: boolean; edited?: ReshapeItem[];
}

/**
 * What a layer is, by its `kind`: the grade layer, where the version's own grade is done (one in every stack); pixels painted or
 * pasted, a set of `rgba16f` tiles of any size placed on the picture by `transform` (the identity where it is not written), `retouch`
 * the layer that the retouching tools paint into and `generated` one that a generative model painted into; an adjustment, a grade
 * done to what is below it, edited as the grade of `{level: 'layer'}`; skin smoothing; liquify, a field of `rg16f` cells that warps
 * what is below it, and the mask of what its tools may not move; the beauty items; and the automatic reshaping.
 */
export type PhotoLayerContent =
  | { kind: 'grade' }
  | { kind: 'pixel'; pixels: string; transform?: Affine; retouch?: boolean; generated?: boolean }
  | { kind: 'adjust'; grade: Grade }
  | ({ kind: 'smooth' } & Smooth)
  | { kind: 'liquify'; field: string; freeze?: string }
  | ({ kind: 'beauty' } & Beauty)
  | ({ kind: 'reshape' } & Reshape);
export type PhotoLayerKind = PhotoLayerContent['kind'];
/**
 * A layer of the stack of a version of a photo: its id (`y` and a number where the engine made it, `grade` for the grade layer),
 * the name that it is shown by, what it is, how opaque it is (1), how it is laid over what is below it (`normal`), whether it is
 * drawn (true) and locked (false), and its mask (none), each written only where it is not as said here.
 */
export interface PhotoLayer {
  id: string; name?: string; content: PhotoLayerContent; opacity?: number; blend?: Composite; visible?: boolean; locked?: boolean;
  mask?: LayerMask;
}
/** The grade layer as the engine makes it in a stack that had none: shown, and of nothing else. */
export function gradeLayer(): PhotoLayer {
  return { id: GRADE_LAYER, content: { kind: 'grade' } };
}

/** When a photo was taken, set by hand: seconds of UTC since 1970, and minutes east of UTC of the clock of the place, if known. */
export interface PhotoTime { utc: number; offset?: number }
/** Where a photo was taken, set by hand: degrees north and east, and metres above the sea, if known. */
export interface PhotoLocation { latitude: number; longitude: number; altitude?: number }
/** The bounds of a time set by hand: the first second of the year 1 and the last of the year 9999, in seconds of UTC. */
export const EARLIEST_PHOTO_TIME = -62_135_596_800;
export const LATEST_PHOTO_TIME = 253_402_300_799;
/** The most minutes that the clock of a place is off UTC, either way. */
export const MOST_PHOTO_OFFSET = 18 * 60;
/** The most metres that a place is above or below the sea. */
export const MOST_PHOTO_ALTITUDE = 1_000_000;
/** The most degrees that a photo is straightened, either way. */
export const MOST_PHOTO_ANGLE = 45;
/** The bounds of what is written of a photo (PROTOCOL.md "Photos"). */
export const MOST_KEYWORDS = 1000;
export const LONGEST_KEYWORD = 255;
export const LONGEST_TITLE = 1000;
export const LONGEST_CAPTION = 10_000;
/**
 * A photo: a still of the media pool, shown and graded by the current one of its versions (`version`, a place in `versions`).
 * What the engine writes only where it is there: the video of a live photo (`live_video`), its keywords, title and caption,
 * and when and where it was taken where they are set by hand over what its file says.
 */
export interface Photo {
  id: string; media: string; live_video?: string; versions: PhotoLook[]; version: number;
  /** Stars, 0 (unrated) to 5. */
  rating: number;
  flag: PhotoFlag;
  label: PhotoLabel | null;
  keywords?: string[];
  title?: string;
  caption?: string;
  time?: PhotoTime;
  place?: PhotoLocation;
}
/**
 * An album: photos of the project in the order that a filmstrip shows them, each once, inside the album `parent` (at the top
 * level where it has none: the engine then writes no `parent`). Albums are inside one another as the folders of Apple Photos
 * hold albums, at most `MOST_ALBUM_DEPTH` levels down, and are listed in the order of their tree (`orderAlbums`). Not an album
 * of the Gallery.
 */
export interface PhotoAlbum { id: string; name: string; parent?: string | null; photos: string[] }
/** The most levels of albums inside one another; one at the top is at level 1. */
export const MOST_ALBUM_DEPTH = 16;
/** An album that `add_photos` puts a photo into, and where (`at`: its end where none). */
export interface AlbumPlace { album: string; at?: number | null }
/** A photo that `add_photos` adds, at `index` of the photos of the project (the end where none), and the albums it goes into. */
export interface PhotoPlace { photo: Photo; index?: number | null; albums?: AlbumPlace[] }
/** What `set_photos` changes of a photo: each setting given; `label: null` takes the label away. */
export interface PhotoChange {
  id: string; rating?: number; flag?: PhotoFlag; label?: PhotoLabel | null;
  /** The whole list, `[]` for none. */
  keywords?: string[];
  /** `''` for none. */
  title?: string;
  caption?: string;
  /** `null`: what its file says. */
  time?: PhotoTime | null;
  place?: PhotoLocation | null;
  /** `null`: none. */
  live_video?: string | null;
}

/** The frame of a new photo: the whole picture, upright, not flipped or straightened. */
export function wholeFrame(): PhotoFrame {
  return { crop: null, angle: 0, turns: 0, flip_horizontal: false, flip_vertical: false };
}

/** A look that changes nothing: a grade with no node, and the whole picture. */
export function newLook(name: string): PhotoLook {
  return { name, grade: emptyGrade(), frame: wholeFrame() };
}

/** A photo of `media` as a client adds it: no id (the engine gives it one), one version, unrated, not flagged, no label. */
export function newPhoto(media: string): Photo {
  return { id: '', media, versions: [newLook(FIRST_VERSION)], version: 0, rating: 0, flag: 'none', label: null };
}

/**
 * The settings of the node of the Photo tab of a photo (a node of kind `photo`, PROTOCOL.md "The Photo tab"): Lightroom's
 * Basic sliders, which Resolve 21 puts on the first node of a photo. Each is 0 at first and changes nothing there; each is a
 * number, never keys (a photo has no frames). The engine writes them all.
 */
export interface PhotoBasic {
  temperature: number; tint: number; exposure: number; contrast: number; highlights: number; shadows: number;
  whites: number; blacks: number; texture: number; clarity: number; dehaze: number; vibrance: number; saturation: number;
}
export type PhotoBasicSetting = keyof PhotoBasic;
/** The sliders of the Photo tab in the order of the Basic panel, with their bounds: `exposure` in stops, the rest ±100. */
export const PHOTO_BASIC: readonly { name: PhotoBasicSetting; low: number; high: number; default: number }[] = [
  { name: 'temperature', low: -100, high: 100, default: 0 },
  { name: 'tint', low: -100, high: 100, default: 0 },
  { name: 'exposure', low: -5, high: 5, default: 0 },
  { name: 'contrast', low: -100, high: 100, default: 0 },
  { name: 'highlights', low: -100, high: 100, default: 0 },
  { name: 'shadows', low: -100, high: 100, default: 0 },
  { name: 'whites', low: -100, high: 100, default: 0 },
  { name: 'blacks', low: -100, high: 100, default: 0 },
  { name: 'texture', low: -100, high: 100, default: 0 },
  { name: 'clarity', low: -100, high: 100, default: 0 },
  { name: 'dehaze', low: -100, high: 100, default: 0 },
  { name: 'vibrance', low: -100, high: 100, default: 0 },
  { name: 'saturation', low: -100, high: 100, default: 0 },
];

/** The settings of a new node of the Photo tab: every slider at 0, which changes nothing. */
export function newPhotoBasic(): PhotoBasic {
  return {
    temperature: 0, tint: 0, exposure: 0, contrast: 0, highlights: 0, shadows: 0,
    whites: 0, blacks: 0, texture: 0, clarity: 0, dehaze: 0, vibrance: 0, saturation: 0,
  };
}

/** The node of the Photo tab of a grade, where it has one: its first node, where that is of kind `photo` (`Grade::photo_node`). */
export function photoBasicNode(grade: Grade): Extract<GradeNode, { kind: 'photo' }> | null {
  const first = grade.nodes[0];
  return first !== undefined && first.kind === 'photo' ? first : null;
}

/** The sliders of the Photo tab of a grade as they are: those of its node of the Photo tab, or all at 0 where it has none. */
export function photoBasicOf(grade: Grade): PhotoBasic {
  return photoBasicNode(grade)?.params ?? newPhotoBasic();
}

/**
 * The edit that the Photo tab sends (PROTOCOL.md "The Photo tab"): the sliders given of the node of the Photo tab of the
 * current version of `photo`, the others kept; the engine adds the node, first, where the grade has none. With `layer`, those of
 * the grade of that adjustment layer of the current version. A drag sends it again and again with a `gesture`. It is worked out
 * into an `add_node` or a `set_node`, which is what `done` carries.
 */
export interface SetPhotoBasic { edit: 'set_photo_basic'; photo: string; settings: Partial<PhotoBasic>; layer?: string }

/** `set_photo_basic` of the sliders `settings` of `photo`: of the grade of its current version, or of its adjustment layer `layer`. */
export function setPhotoBasic(photo: string, settings: Partial<PhotoBasic>, layer?: string): SetPhotoBasic {
  return { edit: 'set_photo_basic', photo, settings: { ...settings }, ...(layer === undefined ? {} : { layer }) };
}

/**
 * What a preset of the Photo page sets (PROTOCOL.md, "Presets of the Photo page"): sliders of the Photo tab, each to its value,
 * and nodes that go after the grade's own, a grade from the source to the output; either or both, each written only where it is
 * there.
 */
export interface PresetLook { basic?: Partial<PhotoBasic>; grade?: Grade }
/** The amount of a preset as it is: all of it. */
export const FULL_AMOUNT = 100;
/**
 * The last preset applied to a version of a photo (its `preset`), kept so that its amount can be moved again: its id and name,
 * its look as it was put in (its nodes with the ids they have in the grade), the amount (0 to 100), and the sliders that it sets
 * as they were before (`base`, written only where there are some).
 */
export interface AppliedPreset { preset: string; name: string; amount: number; look: PresetLook; base?: Partial<PhotoBasic> }
/** A preset as the edit `apply_photo_preset` is given it. */
export interface GivenPreset { id: string; name?: string; look: PresetLook }
/** The edit that applies a preset to photos (each its current version), at an amount: one step to undo. */
export interface ApplyPhotoPreset { edit: 'apply_photo_preset'; photos: string[]; preset: GivenPreset; amount?: number }
/** The edit that moves the amount of the last preset applied to photos; a drag sends it again and again in a gesture. */
export interface SetPhotoPresetAmount { edit: 'set_photo_preset_amount'; photos: string[]; amount: number }

/** `set_photo_preset_amount` of `photos` to `amount`. */
export function setPhotoPresetAmount(photos: readonly string[], amount: number): SetPhotoPresetAmount {
  return { edit: 'set_photo_preset_amount', photos: [...photos], amount };
}

// Settings of a photo pasted onto others (PROTOCOL.md, "Copying the settings of photos"; engine/crates/model/src/photo_settings.rs):
// Copy, Paste and Sync Settings of the Photo page, and Reset Settings.

/** The size of a canvas, in pixels. */
export interface CanvasSize { width: number; height: number }
/** The frame of a photo as it is copied: its frame, and the size of the canvas that its crop is of, given where it has a crop. */
export interface CopiedFrame extends PhotoFrame { canvas?: CanvasSize }
/**
 * The settings that `paste_photo_settings` pastes onto photos, each part that is given pasted whole: the frame (its crop put on a
 * picture of another size where it lay, of its own shape), sliders of the Photo tab, the nodes after the node of the Photo tab (a
 * grade from the source to the output with no node of the Photo tab), the last preset applied (`null`: taken away), how its camera
 * raw is developed, its lens corrections, its effects, its beauty and its reshaping, and the rating, flag, label, keywords, title and
 * caption.
 */
export interface PastedSettings {
  frame?: CopiedFrame;
  basic?: Partial<PhotoBasic>;
  grade?: Grade;
  preset?: AppliedPreset | null;
  /** How its camera raw is developed, whole (`set_photo_raw`); `null` for as its file says. */
  raw?: CameraRaw | null;
  /** Its lens corrections, whole (`set_photo_lens`); `null` for none. */
  lens?: PhotoLens | null;
  /** Its effects and detail, whole (`set_photo_effects`); `null` for none. */
  effects?: PhotoEffects | null;
  /**
   * The settings of a beauty layer: the photo's own beauty layer takes them (its analysis and faces kept, its spots dropped), or a
   * new one is added; `null` takes the photo's beauty layer away.
   */
  beauty?: BeautyCopy | null;
  /** The settings of a reshape layer, likewise (the photo's own keeps its analysis, band, person and faces); `null` takes it away. */
  reshape?: ReshapeCopy | null;
  rating?: number;
  flag?: PhotoFlag;
  label?: PhotoLabel | null;
  keywords?: string[];
  title?: string;
  caption?: string;
}
/** The edit that pastes settings onto the current version of each photo: one step to undo, however many photos. */
export interface PastePhotoSettings { edit: 'paste_photo_settings'; photos: string[]; settings: PastedSettings }

/** `paste_photo_settings` of `settings` onto `photos`. */
export function pastePhotoSettings(photos: readonly string[], settings: PastedSettings): PastePhotoSettings {
  return { edit: 'paste_photo_settings', photos: [...photos], settings };
}

/**
 * A grade without its node of the Photo tab (`Grade::without_photo_node`): what came into that node linked into what it went
 * into. What is copied of a photo's grade as the nodes after its node of the Photo tab.
 */
export function withoutPhotoNode(grade: Grade): Grade {
  const tab = photoBasicNode(grade);
  if (tab === null) return grade;
  const into = grade.links.find(link => link.to === tab.id && link.kind === 'rgb' && link.input === 0)?.from;
  const links = grade.links.filter(link => link.from !== tab.id && link.to !== tab.id);
  if (into !== undefined) {
    for (const out of grade.links) if (out.from === tab.id && out.kind === 'rgb') links.push({ ...out, from: into });
  }
  return { nodes: grade.nodes.filter(node => node !== tab), links: sortLinks(links) };
}

/**
 * `base` moved `amount` (0 to 100) of the way to `value`, within `low` and `high`, as the engine moves a slider that a preset sets
 * (`photo_preset::mix`, the same doubles in the same order): `base` itself at 0 and `value` itself at 100.
 */
export function presetMix(base: number, value: number, amount: number, low: number, high: number): number {
  if (amount <= 0) return base;
  if (amount >= FULL_AMOUNT) return value;
  const a = amount / FULL_AMOUNT;
  return Math.min(high, Math.max(low, (1 - a) * base + a * value));
}

/** A node of a preset's look as it is put in at `amount`: a corrector with its Key Output Gain the preset's times the amount over 100. */
export function presetNodeAt(node: GradeNode, amount: number): GradeNode {
  if (node.kind !== 'corrector' || typeof node.params.key.output.gain !== 'number') return node;
  const gain = node.params.key.output.gain * (amount / FULL_AMOUNT);
  return { ...node, params: { ...node.params, key: { ...node.params.key, output: { ...node.params.key.output, gain } } } };
}

/** Whether two values written as JSON are the same: objects by their keys whatever their order, arrays by their items. */
function sameValue(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  if (Array.isArray(a)) return a.length === (b as unknown[]).length && a.every((item, at) => sameValue(item, (b as unknown[])[at]));
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length
    && keys.every(key => Object.hasOwn(b, key) && sameValue((a as Record<string, unknown>)[key], (b as Record<string, unknown>)[key]));
}

/**
 * Whether the preset `applied` is in `grade` as it left it, as the engine tells it (`photo_preset::is_live`): each slider that it
 * sets at its value for its amount (0 where the grade has no node of the Photo tab), and each of its nodes there with the settings
 * that it gave it; at 0, none of its nodes there. Only then can its amount be moved.
 */
export function presetIsLive(grade: Grade, applied: AppliedPreset): boolean {
  const basic = photoBasicOf(grade);
  for (const slider of PHOTO_BASIC) {
    const value = applied.look.basic?.[slider.name];
    if (value === undefined) continue;
    const base = applied.base?.[slider.name] ?? slider.default;
    // To the bit, as the engine compares them: 0 is not −0.
    if (!Object.is(basic[slider.name], presetMix(base, value, applied.amount, slider.low, slider.high))) return false;
  }
  const nodes = applied.look.grade?.nodes ?? [];
  if (applied.amount <= 0) return nodes.every(node => !grade.nodes.some(there => there.id === node.id));
  return nodes.every((node) => {
    const there = grade.nodes.find(each => each.id === node.id);
    const made = presetNodeAt(node, applied.amount);
    return there !== undefined && there.kind === made.kind && sameValue(there.params, made.params);
  });
}

/**
 * A preset that the engine lists (`photo_presets.list`): one of the studio's (`builtin`, in a `category`, named by the page in its
 * own language from its id; `name` is its name in English), or one of the user's (`category` `user`), with its look.
 */
export interface PhotoPreset {
  id: string; name: string; builtin: boolean;
  category: 'portrait' | 'landscape' | 'film' | 'japanese' | 'bw' | 'vintage' | 'user';
  look: PresetLook;
}
/** A thumbnail of a photo with a preset on it (`photo.preset_thumbnails`): a PNG, or why it could not be drawn. */
export type PresetThumbnail =
  | { preset: string; photo: string; version: number; width: number; height: number; png: string }
  | { preset: string; error: { code: number; message: string; data?: Record<string, unknown> } };
/** What a client keeps of a user's preset from the parts of a version: the sliders of the Photo tab and the grade after them. */
export interface PresetParts { sliders: boolean; grade: boolean }

/** The current look of a photo. */
export function currentLook(photo: Photo): PhotoLook {
  const look = photo.versions[photo.version];
  if (look === undefined) throw new CopyMismatch(`photo ${photo.id} has no version ${photo.version}`);
  return look;
}

/**
 * The size of the canvas that the crop of `frame` is a rectangle of, of a picture of `width` by `height` upright: after one or
 * three quarter turns its sides change places.
 */
export function frameCanvas(frame: PhotoFrame, width: number, height: number): { width: number; height: number } {
  return frame.turns % 2 === 1 ? { width: height, height: width } : { width, height };
}

/** The album that an album is inside, or null at the top level. */
export function albumParent(album: PhotoAlbum): string | null {
  return album.parent ?? null;
}

/**
 * Albums in the order of their tree, as the engine keeps them (`order_albums`): each album, then the albums inside it in this
 * order, then the next album beside it; those beside one another keep their order. One whose parent is not among them is at
 * the top level; those in a loop of parents come last, as they were.
 */
export function orderAlbums(albums: readonly PhotoAlbum[]): PhotoAlbum[] {
  const ids = new Set(albums.map(album => album.id));
  const inside = new Map<string, number[]>();
  const tops: number[] = [];
  albums.forEach((album, at) => {
    const parent = albumParent(album);
    if (parent !== null && ids.has(parent)) inside.set(parent, [...(inside.get(parent) ?? []), at]);
    else tops.push(at);
  });
  const seen = albums.map(() => false);
  const order: number[] = [];
  const stack = [...tops].reverse();
  for (let at = stack.pop(); at !== undefined; at = stack.pop()) {
    if (seen[at]) continue;
    seen[at] = true;
    order.push(at);
    stack.push(...[...(inside.get(albums[at].id) ?? [])].reverse());
  }
  albums.forEach((_, at) => { if (!seen[at]) order.push(at); });
  return order.map(at => albums[at]);
}

/** The end of the albums inside the album at `at` of `albums`, which are in the order of their tree: right after it. */
export function albumSubtreeEnd(albums: readonly PhotoAlbum[], at: number): number {
  const inside = new Set([albums[at].id]);
  let end = at + 1;
  for (; end < albums.length; end++) {
    const parent = albumParent(albums[end]);
    if (parent === null || !inside.has(parent)) break;
    inside.add(albums[end].id);
  }
  return end;
}

/** The place of the album at `at` among the albums beside it, those of its parent. */
export function albumSiblingIndex(albums: readonly PhotoAlbum[], at: number): number {
  const parent = albumParent(albums[at]);
  return albums.slice(0, at).filter(album => albumParent(album) === parent).length;
}

/** The name of a new version that copies the current one, as the engine names it: `Version N`, N past the count of versions and the names taken. */
export function newVersionName(photo: Photo): string {
  for (let number = photo.versions.length + 1; ; number++) {
    const name = `Version ${number}`;
    if (photo.versions.every(look => look.name !== name)) return name;
  }
}

// The sound of schema 4 (PROTOCOL.md, "Sound"; engine/crates/model/src/audio.rs and audio/), as
// DaVinci Resolve's Fairlight page has it (Reference Manual 20, Ch. 170-182).

export type KeyInterp = 'linear' | 'ease_in' | 'ease_out';
/** A keyframe of a setting of a clip, at a time from the start of its media. */
export interface AudioKey { at: Time; value: number; interp?: KeyInterp }
/** One value, or keyframes in the order of their times. */
export type AudioParam = number | { keys: AudioKey[] };
/** The one value of a setting, or null where it has keyframes. */
export function fixedOf(param: AudioParam): number | null {
  return typeof param === 'number' ? param : null;
}
/** A fade of sound over `length`, `curve` 0 a straight line, `skew` moving its middle (each -1 to 1). */
export interface AudioFade { length: Time; curve?: number; skew?: number }
export interface ChannelSource { stream: number; channel: number }
/** What a channel of a track plays: null for silence, one channel, or several whose mean it plays. */
export interface ChannelMap { source?: ChannelSource | ChannelSource[] | null; remix?: { channels: number; channel: number } | null; enabled?: boolean; mute?: boolean; level_db?: number }
export interface ClipPitch { semitones: number; cents: number }
export type TrackFormat = 'mono' | 'stereo' | '5.1' | 'adaptive';
export interface MediaAudioTrack {
  name: string;
  format: TrackFormat;
  order?: 'smpte' | 'film';
  channels: ChannelMap[];
}
export type BusFormat = 'mono' | 'stereo' | '3.0' | '4.0' | '5.0' | '5.1' | '7.0' | '7.1';
export type EqKind = 'low_shelf' | 'bell' | 'high_shelf' | 'high_pass' | 'low_pass' | 'notch';
export type EqRange = 'low' | 'medium_low' | 'medium_high' | 'high';
export interface EqBand { on: boolean; kind: EqKind; freq: number; gain_db: number; q: number; slope: 6 | 12 | 18 | 24; range: EqRange | null }
/** 4 bands on a clip, 6 on a strip; off for a new one. */
export interface Equalizer { on: boolean; bands: EqBand[]; gain_db: number }
export type SourceRef = { track: string } | { bus: string };
export interface Sidechain { on: boolean; listen: boolean; source: SourceRef | null }
export interface Dynamics {
  on: boolean;
  expander: { on: boolean; mode: 'expander' | 'gate'; threshold_db: number; range_db: number; ratio: number; attack_ms: number; hold_ms: number; release_ms: number };
  compressor: { on: boolean; threshold_db: number; ratio: number; knee_db: number; mix: number; attack_ms: number; hold_ms: number; release_ms: number; sidechain: Sidechain };
  limiter: { on: boolean; threshold_db: number; attack_ms: number; hold_ms: number; release_ms: number };
  makeup_db: number;
}
export interface Ducker { on: boolean; sources: SourceRef[]; amount_db: number; lookahead_ms: number; rise_ms: number; hold_ms: number; recovery_ms: number }
export type Effect =
  | { kind: 'gain'; gain_db: number }
  | { kind: 'limiter'; input_db: number; soft: boolean; ceiling_db: number; release_ms: number; sidechain: Sidechain }
  | { kind: 'soft_clipper'; threshold_db: number; shape: number; output_db: number }
  | { kind: 'stereo_width'; width: number; diffusion: number; sparkle: number }
  | { kind: 'de_esser'; frequency_hz: number; range: 'narrow' | 'wide' | 'all_high'; amount: number; reaction: 'slow' | 'medium' | 'fast'; listen: boolean }
  | { kind: 'de_hummer'; frequency_hz: number; amount: number; slope: number; listen: boolean }
  | { kind: 'noise_reduction'; mode: 'auto_speech' | 'manual' | 'voice'; threshold_db: number; attack_ms: number; sensitivity: number; ratio: number; frequency_smoothing: number; time_smoothing: boolean; dry_wet: number; level_db: number; listen: boolean; profile: number[] | null; band?: 'full' | 'rumble' | 'hiss' | 'rumble_and_hiss' }
  | { kind: 'pitch'; semitones: number; cents: number; dry_wet: number };
/** An effect in an insert or on a clip; `id` (fx1, ...) names it among the inserts of its strip, for its lanes. */
export interface Insert { id?: string; on: boolean; effect: Effect }
export interface Pan { on: boolean; x: number; y: number; rotate: number; spread: number; divergence: number; lfe_db: number; lfe_on: boolean; lfe_pre: boolean }
export interface Send { bus: string; on: boolean; pre: boolean; level_db: number; pan: Pan }
export interface Output { bus: string; on: boolean }
export type Stage = 'fx' | 'dynamics' | 'eq';
/** A strip of a track or a bus. Decibels of a fader, send or VCA: at most +10, -100 or below is -inf. */
export interface Strip {
  trim_db: number; invert: boolean; track_fx: Ducker | null; order: Stage[]; inserts: Insert[]; inserts_on: boolean;
  dynamics: Dynamics; eq: Equalizer; fader_db: number; pan: Pan; sends: Send[]; outputs: Output[]; vcas: string[];
  /** Of the strip of a track: its sound by models (Track FX), for each of its clips that sets none of its own. Written only where set (PROTOCOL.md, "Stems"). */
  sound_ai?: SoundAi;
}
export interface LanePoint { at: Time; value: number }
/** `scale`: what the lane goes straight on between points, set by the engine from its path (log for a frequency or a Q). */
export interface Lane { points: LanePoint[]; kind?: 'continuous' | 'switch'; scale?: 'linear' | 'log' }
/** Lanes of automation by the path of their setting (`fader_db`, `pan.x`, `send.B2.level_db`, `insert.fx1.gain_db`, ...). */
export type Lanes = Record<string, Lane>;
/** The Automation Arm of a track, bus or VCA (PROTOCOL.md, "Recording automation"; `'armed'`/`'unarmed'` are read too). */
export type AutomationArm = boolean | 'safe' | 'off';
/** A bus; `automation_arm` as a track's (armed, it is recorded under Touch Off, T16), left out while false. */
export interface Bus { id: string; name: string; color: string; format: BusFormat; strip?: Strip; mute?: boolean; solo?: boolean; solo_safe?: boolean; automation_arm?: AutomationArm; lanes?: Lanes }
/** A VCA; `automation_arm` as a bus's. */
export interface Vca { id: string; name: string; fader_db?: number; mute?: boolean; solo?: boolean; vcas?: string[]; automation_arm?: AutomationArm; lanes?: Lanes }
export type GroupControl = 'editing' | 'fader' | 'solo' | 'mute' | 'sends' | 'panning' | 'automation';
export interface TrackGroup { id: string; name: string; color?: string; members: string[]; all_tracks?: boolean; linked?: GroupControl[]; active?: boolean }
/** The chain of inserts that an operation on inserts works on: the strip of a audio track or a bus, or the effects of a clip. */
export type InsertsOf = { track: string } | { bus: string } | { clip: string };
/** What the lanes of an operation on automation belong to: a audio track, a bus or a VCA. */
export type LanesOf = { track: string } | { bus: string } | { vca: string };
/** A setting of a audio track, bus or VCA as the engine names it: its owner and its path. */
export type AutomationSetting = ({ track: string } | { bus: string } | { vca: string }) & { path: string };
export type LoudnessStandard =
  | 'bs1770_1' | 'bs1770_4' | 'atsc_a85' | 'ebu_r128' | 'op_59' | 'tr_b32' | 'agcom_219' | 'netflix' | 'youtube'
  | 'disney_2_0' | 'disney_5_1' | 'apple_podcasts' | 'spotify' | 'aes_streaming' | 'web_video';
export interface TimelineAudio {
  monitor: string | null;
  meter: 'ppm' | 'vu' | 'custom';
  custom_meter: { detector: 'sample' | 'vu' | 'rms'; scale: 'iec' | 'linear'; decay_s: number; peak: 'off' | 'short_hold_fall' | 'medium_hold_fall' | 'medium_hold' | 'long_hold' | 'infinite_hold' };
  prefader_metering: boolean;
  loudness: { standard: LoudnessStandard; target: number; scale: 'ebu9' | 'ebu18'; relative: boolean; lock_to_transport: boolean };
  exclusive_solo: boolean;
  follows_edit: boolean;
  groups_bypassed?: boolean;
  record: {
    mode: 'write' | 'trim'; touch: 'off' | 'latch' | 'snap' | 'snap_latch'; on_stop: 'event' | 'hold' | 'return';
    categories: Record<'fader' | 'mute' | 'pan' | 'eq' | 'comp' | 'gate' | 'lim' | 'sends' | 'plugins' | 'misc', boolean>;
    preview: boolean; active_range: { start: Time; end: Time; on: boolean } | null;
  };
}

/** The fields that schema 4 adds to a clip, a audio track and a timeline, as the engine writes them. */
export const SOUND_FIELDS = {
  clip: ['audio_fade_in', 'audio_fade_out', 'eq', 'effects', 'pitch_correction', 'pitch', 'channels'] satisfies (keyof Clip)[],
  track: ['format', 'channels', 'order', 'mute', 'solo', 'solo_safe', 'adc', 'automation_arm', 'strip', 'lanes'] satisfies (keyof TrackSound)[],
  timeline: ['buses', 'vcas', 'track_groups', 'audio'] satisfies (keyof Timeline)[],
  strip: ['trim_db', 'invert', 'track_fx', 'order', 'inserts', 'inserts_on', 'dynamics', 'eq', 'fader_db', 'pan', 'sends', 'outputs', 'vcas'] satisfies (keyof Strip)[],
  timelineAudio: ['monitor', 'meter', 'custom_meter', 'prefader_metering', 'loudness', 'exclusive_solo', 'follows_edit', 'groups_bypassed', 'record'] satisfies (keyof TimelineAudio)[],
};

// Colour management (PROTOCOL.md, "Colour management"; engine/crates/model/src/color_management.rs),
// as DaVinci Resolve's Project Settings > Color Management sets it (Reference Manual 20, pp. 149-153,
// 224-252). Spaces are named as the engine's catalogue names them.

/** The Color science menu (pp. 149, 224-226). */
export type ColorScience = 'yrgb' | 'yrgb_managed' | 'acescct' | 'acescc';
/** The Resolve color management preset (pp. 230-232). */
export type ColorPreset = 'sdr_rec709' | 'sdr_p3_broadcast' | 'sdr_p3_cinema' | 'sdr_rec2020' | 'davinci_wide_gamut' | 'hdr_p3_broadcast' | 'hdr_rec2020' | 'custom';
/** Timeline working luminance (p. 238); `custom` takes `custom_luminance`. */
export type WorkingLuminance = 'sdr_100' | 'hdr_500' | 'hdr_1000' | 'hdr_2000' | 'hdr_4000' | 'hdr_er_1000_2000' | 'custom';
/** A DRT of input or output (pp. 239-242). Only `none` is a plain transform; the others are the engine's own. */
export type ToneMapping = 'none' | 'simple' | 'luminance' | 'davinci' | 'saturation_preserving';
/** A gamut, as the model names it (Limit output gamut to, p. 239). */
export type ColorGamut = 'rec709' | 'rec601-pal' | 'rec601-ntsc' | 'rec2020' | 'dci-p3' | 'p3-d65';
/** Apply resize transformations in (p. 243). */
export type ResizeSpace = 'timeline' | 'log' | 'linear' | 'linear_mapped' | 'gamma' | 'gamma_mapped';
/** The 1D and 3D LUT of a stage (pp. 151-152), by names relative to the folders of LUTs; the 1D is done first. */
export interface LutPair { '1d': string | null; '3d': string | null }
/** Sat. Rolloff Start and Limit of a Saturation Preserving DRT, in nits (p. 240). */
export interface SatRolloff { start: number; limit: number }
/** The colour management of a project. Every field is always written by the engine. */
export interface ColorSettings {
  science: ColorScience;
  automatic: boolean;
  processing_mode: 'sdr' | 'hdr';
  preset: ColorPreset;
  /** A space of the catalogue, or `bypass`. */
  output: string;
  separate_gamma: boolean;
  /** A space of the catalogue, or `bypass`. */
  input: string;
  timeline: string;
  working_luminance: WorkingLuminance;
  custom_luminance: number;
  hdr_203_nits: boolean;
  limit_gamut: ColorGamut | null;
  input_drt: ToneMapping;
  input_sat_rolloff: SatRolloff;
  output_drt: ToneMapping;
  output_sat_rolloff: SatRolloff;
  inverse_drt: boolean;
  white_point_adaptation: boolean;
  color_space_aware_tools: boolean;
  resize_in: ResizeSpace;
  graphics_white: number;
  aces_version: '1.3' | '2.0';
  /** A space of the catalogue. */
  idt: string;
  /** An ODT of `aces_version`, by its name. */
  odt: string;
  gamut_compress: boolean;
  node_luts_in: 'timeline' | 'ap0_linear';
  lut_interpolation: 'trilinear' | 'tetrahedral';
  input_lut: LutPair;
  output_lut: LutPair;
  viewer_lut: LutPair;
  s_curve_contrast: boolean;
}
/** Data Levels of media (pp. 221-222). */
export type DataLevels = 'auto' | 'video' | 'full';
/**
 * The colour of media set by hand: a space of the catalogue, `bypass`, or null for the project's default; its data levels; the
 * LUTs of the source clip (pp. 3409-3410); and whether its Inverse DRT for SDR to HDR Conversion is on (p. 233).
 */
export interface ColorOverride { input: string | null; levels: DataLevels; lut: LutPair; inverse_drt: boolean }

/** The colour settings of a new project, as the engine writes them: not managed (DaVinci YRGB, p. 225). */
export function defaultColorSettings(): ColorSettings {
  const rec709 = 'Rec.709 Gamma 2.4';
  const noLuts = (): LutPair => ({ '1d': null, '3d': null });
  return {
    science: 'yrgb', automatic: false, processing_mode: 'sdr', preset: 'sdr_rec709', output: rec709,
    separate_gamma: false, input: rec709, timeline: rec709, working_luminance: 'sdr_100', custom_luminance: 100,
    hdr_203_nits: false, limit_gamut: null, input_drt: 'none', input_sat_rolloff: { start: 100, limit: 1000 },
    output_drt: 'none', output_sat_rolloff: { start: 100, limit: 1000 }, inverse_drt: false,
    white_point_adaptation: true, color_space_aware_tools: true, resize_in: 'linear', graphics_white: 100,
    aces_version: '2.0', idt: rec709, odt: 'Rec.709', gamut_compress: false, node_luts_in: 'timeline',
    lut_interpolation: 'trilinear', input_lut: noLuts(), output_lut: noLuts(), viewer_lut: noLuts(), s_curve_contrast: true,
  };
}

/** The colour settings of a project as the engine reads them: each one left out is its default. */
export function keptColor(project: Pick<Project, 'color'>): ColorSettings {
  return mergePatch(defaultColorSettings(), project.color ?? {}) as ColorSettings;
}

/** The colour of media as the engine reads it: what is left out is none set. */
export function keptOverride(media: Pick<Media, 'color_override'>): ColorOverride {
  return { input: null, levels: 'auto', lut: { '1d': null, '3d': null }, inverse_drt: true, ...media.color_override };
}

// Grades (PROTOCOL.md, "Grades"; engine/crates/model/src/grade.rs), as DaVinci Resolve's Color
// page builds them (Reference Manual 20, Chapters 143–147).

/** How the value of a parameter goes from a key to the next: on a line, held, or along a curve. */
export type Interp = 'linear' | 'hold' | { bezier: { out: [number, number]; in: [number, number] } };
/**
 * A keyframe. Of a clip's grade (and its group's, as they apply to it): a frame of the clip's media
 * at the media's own rate, the number of the picture shown (of a title, a colour or a still, a frame
 * of the clip from 0); of a timeline's grade, a frame of the timeline. See the "Frames of keys" of
 * engine/PROTOCOL.md.
 */
export interface Keyframe { frame: number; value: number; interp: Interp }
/** A setting of a node: one value, or keyframes in the order of their frames, one at least. */
export type Param = number | { keys: Keyframe[] };
export interface Wheel { y: Param; r: Param; g: Param; b: Param }
export interface Rgb { r: Param; g: Param; b: Param }
export interface Primaries {
  lift: Wheel; gamma: Wheel; gain: Wheel; offset: Rgb;
  contrast: Param; pivot: Param; saturation: Param; hue: Param; lum_mix: Param; temperature: Param; tint: Param;
  color_boost: Param; midtone_detail: Param; shadows: Param; highlights: Param;
}
export interface LogWheels { shadow: Rgb; midtone: Rgb; highlight: Rgb; low_range: Param; high_range: Param }
/** A curve point: `[in, out]`. */
/** A point of a curve as numbers, `[in, out]`: where it is at a frame, or where a control shows it. */
export type CurvePoint = [number, number];
/**
 * A point of a curve as the engine keeps it, `[in, out]`: each of the two is a setting, a number
 * or keyframes, so that a curve changes its shape through a clip (PROTOCOL.md, "Grades").
 */
export type CurveKnot = [Param, Param];
export interface Curve { points: CurveKnot[]; intensity: Param }
export interface Curves { ganged: boolean; y: Curve; r: Curve; g: Curve; b: Curve }
export interface HslCurves {
  hue_vs_hue: CurveKnot[]; hue_vs_sat: CurveKnot[]; hue_vs_lum: CurveKnot[];
  lum_vs_sat: CurveKnot[]; sat_vs_sat: CurveKnot[]; sat_vs_lum: CurveKnot[];
}
export interface SoftClip { low: Rgb; high: Rgb; low_soft: Rgb; high_soft: Rgb }
export interface KeyInput { invert: boolean; matte: boolean; gain: Param; offset: Param }
export interface KeyOutput { invert: boolean; gain: Param; offset: Param }
/**
 * The adjustment Shot Match puts last in a node, which no palette shows (p. 3048): each channel
 * `x` goes to `S(gain * x^gamma + offset)`, `S` an S-curve of `contrast` about `pivot`. Neutral:
 * gamma 1, gain 1, offset 0, contrast 1 (pivot 0.435). See PROTOCOL.md, "Grades".
 */
export interface ShotMatch { gamma: Rgb; gain: Rgb; offset: Rgb; contrast: Param; pivot: Param }
/** The blur of the key coming into a corrector (Key palette, p. 3362): radius 0…2000 (0), ratio 0…1 (0.5). */
export interface KeyBlur { radius: Param; ratio: Param }
/** The tab of the Blur palette (pp. 3454–3456). */
export type BlurMode = 'blur' | 'sharpen' | 'mist';
/**
 * The Blur palette of a corrector (pp. 3454–3456): one set of settings that its tabs show. Radius,
 * H/V Ratio (`ratio`) and Scaling are R, G and B (0.5, 0.5, 0.25 at first, 0…1), ganged by `linked`;
 * Coring Softness and Level 0…1 (0), Mix 0…100 (100). See PROTOCOL.md, "Grades".
 */
export interface BlurSettings {
  mode: BlurMode; radius: Rgb; ratio: Rgb; scaling: Rgb; coring_softness: Param; level: Param; mix: Param;
  linked: { radius: boolean; ratio: boolean; scaling: boolean };
}
/**
 * The Key palette of a corrector (pp. 3361–3362). `qualifier` (the Qualifier controls: invert, Matte
 * mode, gain, offset; at first `false`, `true`, 1, 0) and `input_blur` are always written by the
 * engine, and read as they are at first where they are left out, as they are here.
 */
export interface CorrectorKey { input: KeyInput; output: KeyOutput; qualifier?: KeyInput; input_blur?: KeyBlur }
/** The modes of the Qualifier palette that are kept (pp. 3160–3175); HSL by default. */
export type QualifierMode = 'hsl' | 'rgb' | 'lum';
/** Hue of an HSL qualifier, each 0…100: a turn of hue (red 0, green 33.3, blue 66.7), going round. */
export interface HueRange { on: boolean; center: Param; width: Param; soft: Param; symmetry: Param }
/** A range of saturation, luma, red, green or blue of a qualifier, each 0…100, black to white. */
export interface QualifierRange { on: boolean; low: Param; high: Param; low_soft: Param; high_soft: Param }
/** Matte Finesse's Morph Operation (p. 3181). */
export type Morph = 'shrink' | 'grow' | 'opening' | 'closing';
/** The Matte Finesse controls that are kept (pp. 3178–3181); each changes nothing at its default. */
export interface MatteFinesse {
  pre_filter: Param; clean_black: Param; black_clip: Param; clean_white: Param; white_clip: Param;
  blur_radius: Param; in_out_ratio: Param; morph: Morph; morph_radius: Param;
}
/**
 * The Qualifier palette of a corrector (pp. 3157–3182): its own key, of the picture that comes into it.
 * Given whole to a node that has none (`set_node {qualifier: {...}}`), patched in part, taken away
 * with `{qualifier: null}`. Defaults, ranges and the order of the key: PROTOCOL.md, "Grades".
 */
export interface Qualifier {
  mode: QualifierMode; invert: boolean;
  hue: HueRange; sat: QualifierRange; lum: QualifierRange; red: QualifierRange; green: QualifierRange; blue: QualifierRange;
  finesse: MatteFinesse;
}
/** Power Window points are centred on the window: x right, y down, one unit one image height. */
export interface WindowPoint { x: Param; y: Param }
/** The handles are offsets from the anchor, in the same local space. */
export interface WindowBezierPoint { position: WindowPoint; in: WindowPoint; out: WindowPoint }
/**
 * Transform controls (RM20 pp. 3185–3199): Size/Aspect/Pan/Tilt 50, Rotate 0.
 * Pan goes right, Tilt goes up, Rotate clockwise. Numeric mapping/ranges are project choices
 * documented in PROTOCOL.md; the model supplies the shared forward and inverse transform.
 */
export interface WindowTransform { size: Param; aspect: Param; pan: Param; tilt: Param; rotate: Param }
export type WindowShape =
  | { kind: 'linear'; points: [WindowPoint, WindowPoint, WindowPoint, WindowPoint]; softness: [Param, Param, Param, Param] }
  | { kind: 'circular'; softness: Param }
  | { kind: 'polygon'; points: WindowPoint[]; inside: Param; outside: Param }
  | { kind: 'curve'; points: WindowBezierPoint[]; closed: boolean; inside: Param; outside: Param }
  | { kind: 'gradient'; softness: Param };
/** A window id is local to its node. Presets copy the complete list into the project. */
export interface PowerWindow {
  id: string; label: string; enabled: boolean; invert: boolean; combine: 'add' | 'subtract';
  transform: WindowTransform; opacity: Param; shape: WindowShape;
  /** T24: its tracking, apart from its own transform; left out when there is none. */
  tracking?: WindowTracking;
}
/** One of the eight curves of the tracker graph (PROTOCOL.md, "Window tracking"). */
export type TrackComponent = 'pan' | 'tilt' | 'zoom' | 'rotate' | 'aspect' | 'shear' | 'yaw' | 'pitch';
export type TrackMotion = Record<TrackComponent, number>;
/** The five boxes of the Tracker palette (p. 3235). */
export interface TrackComponents { pan: boolean; tilt: boolean; zoom: boolean; rotate: boolean; perspective: boolean }
/** Frames are the grade's clock, written as JSON keys. */
export interface TrackData {
  anchor: [number, number]; frame_size: [number, number]; components: TrackComponents;
  curves: Partial<Record<TrackComponent, Record<string, number>>>;
  confidence: Record<string, number>;
  points: Record<string, [number, number]>[];
  keys: Record<string, TrackMotion>;
}
export interface WindowTracking { mode?: 'clip' | 'frame'; crosshairs?: [number, number][]; data: TrackData }
export type TrackDirection = 'forward' | 'reverse' | 'forward_and_back' | 'one_forward' | 'one_reverse';
export type TrackEdit =
  | { kind: 'clear' | 'interpolate'; from: number; to: number; components?: TrackComponent[] }
  | { kind: 'reset' } | { kind: 'mode'; mode: 'clip' | 'frame' }
  | { kind: 'add_key' | 'delete_key'; frame: number }
  | { kind: 'crosshairs'; points: [number, number][] }
  | { kind: 'paste'; from: string };
/** The answer of `track.start`; a track of the patterns of a Tracker adds the places of the patterns that it follows (`trackers`). */
export interface TrackStarted { job: string; first: number; last: number; frame_size: [number, number]; direction: TrackDirection; trackers?: number[] }
/**
 * `track.progress`, to the connection that started the track. A track of the patterns of a Tracker adds `following`, the places of
 * the patterns still followed, and its `lost` counts the patterns lost so far.
 */
export interface TrackProgress {
  external?: boolean;
  track_kind?: 'window' | 'planar' | 'fusion' | 'stabilize';
  clip?: string;
  node?: string;
  window?: string;
  grade?: unknown;
  job: string; frame: number; timeline_frame: number | null; done: number; total: number; lost: number; revision: number;
  following?: number[];
}
/** How one pattern of a Tracker was tracked: its place, at how many frames it was found, and the frames of the keys where it was lost. */
export interface TrackedPattern { tracker: number; frames: number; lost: number[] }
/**
 * `track.state`: how a track ended; that of the patterns of a Tracker says how each pattern was tracked (`trackers`). A track
 * of a window or of a Tracker tells the frames it wrote (`tracked`); a measure of `track.stabilize` tells instead the frames of
 * the source whose analysis it wrote (`analysed`, null where it wrote none) and the Method that it measured for.
 */
export interface TrackEnded {
  job: string; phase: 'done' | 'stopped' | 'failed'; reason: string | null; frames: number; lost: number; frame: number;
  revision: number; tracked?: [number, number] | null; message?: string; trackers?: TrackedPattern[];
  analysed?: [number, number] | null; method?: StabilizeMethod;
  /** Of a track of IntelliTrack: the model that ran; and, where it ended for no model installed, the models that it needs. */
  model?: string; result?: { model: string; or?: string[] };
}
/**
 * The answer of `track.stabilize`, at once: the job, the first and the last frame of the source that it measures (as the keys of
 * the clip count frames), the size of the frames that it reads, and the Method that it measures for.
 */
export interface StabilizeStarted { job: string; first: number; last: number; frame_size: [number, number]; method: StabilizeMethod }
export interface Corrector {
  primaries: Primaries; log: LogWheels; curves: Curves; hsl: HslCurves; lut: string | null; soft_clip: SoftClip;
  key: CorrectorKey;
  /** The engine always writes it; `null` for none. */
  shot_match: ShotMatch | null;
  /** The engine always writes it; older files leave it out, which is the palette as at first. */
  blur?: BlurSettings;
  /** The engine always writes it; `null` for none, as a node is until a colour is picked. */
  qualifier?: Qualifier | null;
  /** The engine writes the whole list; omitted by older files, which have no windows. */
  windows?: PowerWindow[];
  /** Motion Effects (UltraNR), honoured on the node that the grade's source goes into first. Written only where set (PROTOCOL.md, "Super Scale and UltraNR"). */
  motion?: MotionEffects;
  /** Magic Mask, whose matte multiplies the node's key. Written only where set (PROTOCOL.md, "Magic Mask"). */
  magic_mask?: MagicMask;
  /** The one effect of the node, done first in it. Written only where set (PROTOCOL.md, "Planes of grades"). */
  effect?: NodeEffect;
}

/** A qualifier as the engine makes one first: every pixel, Matte Finesse at its defaults. */
export function newQualifier(): Qualifier {
  const range = (): QualifierRange => ({ on: true, low: 0, high: 100, low_soft: 0, high_soft: 0 });
  return {
    mode: 'hsl', invert: false,
    hue: { on: true, center: 50, width: 100, soft: 0, symmetry: 50 },
    sat: range(), lum: range(), red: range(), green: range(), blue: range(),
    finesse: {
      pre_filter: 0, clean_black: 0, black_clip: 0, clean_white: 0, white_clip: 100,
      blur_radius: 0, in_out_ratio: 0, morph: 'shrink', morph_radius: 0,
    },
  };
}

/** What `viewer.highlight` asks for and answers (PROTOCOL.md, "Highlight"): Shift-H `highlight`, Alt-Shift-H `bw`. */
export type HighlightMode = 'off' | 'highlight' | 'bw';
export interface ViewerHighlight { monitor: 'timeline'; mode: HighlightMode; grade?: Target; node?: string }
export type Composite =
  | 'normal' | 'add' | 'color' | 'color_burn' | 'color_dodge' | 'darken' | 'darker_color' | 'difference' | 'divide'
  | 'exclusion' | 'hard_mix' | 'hardlight' | 'hue' | 'lighten' | 'lighter_color' | 'linear_burn' | 'linear_dodge'
  | 'linear_light' | 'luminosity' | 'multiply' | 'overlay' | 'pin_light' | 'saturation' | 'screen' | 'softlight'
  | 'subtract' | 'vivid_light';
export interface ParallelMixer { inputs: number }
export interface LayerMixer { inputs: number; composite: Composite }
export interface KeyMixer { inputs: KeyInput[]; output: KeyOutput }
/** Where a node lies in the node editor: the top left corner of its card, a pixel at zoom 1 (PROTOCOL.md, "A grade"). */
export interface NodePos { x: number; y: number }
/**
 * A node of a grade (named so as not to hide the DOM's `Node`). Its id is unique within its grade
 * only, and never `source` or `output`; its `params` are those of its kind. The engine always
 * writes `locked` (Lock Node, p. 3382) and `pos` (`null` where the editor lays it out), and reads
 * them as `false` and `null` where they are left out, as they are here.
 */
export type GradeNode = { id: string; label: string; enabled: boolean; locked?: boolean; pos?: NodePos | null } & (
  | { kind: 'corrector'; params: Corrector }
  | { kind: 'parallel_mixer'; params: ParallelMixer }
  | { kind: 'layer_mixer'; params: LayerMixer }
  | { kind: 'key_mixer'; params: KeyMixer }
  /** The node of the Photo tab of a photo: first in its grade, once, and in no grade but a photo's. */
  | { kind: 'photo'; params: PhotoBasic });
export type NodeKind = GradeNode['kind'];
/** What a link carries: the picture or a key. */
export type LinkKind = 'rgb' | 'key';
/** A link from the output of `kind` of `from` (a node or `source`) into input `input` of `to` (a node or `output`). */
export interface Link { from: string; to: string; kind: LinkKind; input: number }
/** Nodes in the order they were added (an editor's numbering), links in the engine's order (see `sortLinks`). */
export interface Grade { nodes: GradeNode[]; links: Link[] }
/**
 * One of the four grades a picture goes through, in this order: pre_clip, clip, post_clip, timeline; or the grade of the
 * current version of a photo (schema 6), which takes no keys; or the grade of an adjustment layer of the current version of a
 * photo (PROTOCOL.md, "Layers of photos"), which takes none either.
 */
export type Target =
  | { level: 'clip'; timeline: string; clip: string }
  | { level: 'pre_clip'; group: string }
  | { level: 'post_clip'; group: string }
  | { level: 'timeline'; timeline: string }
  | { level: 'photo'; photo: string }
  | { level: 'layer'; photo: string; layer: string };
/** A group of clips graded together; a clip names it in its `group`. */
export interface Group { id: string; name: string; pre: Grade; post: Grade }

/** The grade every new clip and timeline has, as the engine writes it: the source linked straight to the output. */
export function emptyGrade(): Grade {
  return { nodes: [], links: [{ from: 'source', to: 'output', kind: 'rgb', input: 0 }] };
}

/**
 * Rust compares the ids of links as strings, byte by byte in UTF-8, which is the order of code
 * points. JavaScript's `<` compares UTF-16 code units, which differs from it beyond U+FFFF, and ids
 * that a client gives are not held to ASCII; so code points are compared here.
 */
function compareIds(a: string, b: string): number {
  const shorter = Math.min(a.length, b.length);
  for (let at = 0; at < shorter;) {
    const x = a.codePointAt(at) as number;
    const y = b.codePointAt(at) as number;
    if (x !== y) return x < y ? -1 : 1;
    at += x > 0xffff ? 2 : 1;
  }
  return a.length - b.length;
}

const KIND_ORDER: Record<LinkKind, number> = { rgb: 0, key: 1 };

/** The links of a grade in the engine's one order: by `to`, then kind (rgb before key), then input. */
export function sortLinks(links: readonly Link[]): Link[] {
  return [...links].sort((a, b) => compareIds(a.to, b.to) || KIND_ORDER[a.kind] - KIND_ORDER[b.kind] || a.input - b.input);
}

// Compositions (PROTOCOL.md, "Compositions"; engine/crates/model/src/fusion.rs), as the Fusion page
// of DaVinci Resolve builds one for a clip (Reference Manual 20, pp. 1211–1274).

/**
 * What a centre follows of a Tracker (PROTOCOL.md, "Following a Tracker"): where one of its patterns
 * is at the frame, with its offset (`tracker`), or the Steady or the Unsteady Position of its motion.
 */
export type FusionFollowOutput = 'tracker' | 'steady_position' | 'unsteady_position';
/**
 * That a centre follows what a Tracker of the same composition publishes (Fusion's Connect To):
 * the id of the node, which of its places, and, of the place of a pattern, which pattern, by its
 * place in the list of the node from 0 (always written; read with the output `tracker` alone).
 */
export interface FusionFollow { node: string; output: FusionFollowOutput; tracker: number }
/**
 * A place in a picture as Fusion counts it: `x` the share of its width from its left edge and `y` the
 * share of its height from its lower edge, so that the middle is 0.5 and 0.5. The centre of a Merge,
 * a Transform and a mask may follow a Tracker (`follow`, written only where it does): its own `x`
 * and `y` are kept then, and not read.
 */
export interface FusionCenter { x: Param; y: Param; follow?: FusionFollow }
/** How a Merge combines its foreground and its background: Over alone. */
export type FusionOperator = 'over';
/**
 * The settings of a Merge node (pp. 2162–2170): its Apply Mode, one of the composite modes of the timeline,
 * its sliders, each from 0 to 1, and where its foreground lies over its background, how large and how far
 * turned (degrees, counter-clockwise).
 */
export interface FusionMerge {
  apply: Composite; operator: FusionOperator;
  subtractive_additive: Param; alpha_gain: Param; burn_in: Param; blend: Param;
  center: FusionCenter; size: Param; angle: Param;
}
/** The settings of a Transform node: its picture moved, made larger or smaller, turned (counter-clockwise) and flipped. */
export interface FusionTransform { center: FusionCenter; size: Param; angle: Param; flip_horizontal: boolean; flip_vertical: boolean }
/** The settings of a Background node: one colour, each channel from 0 to 1, not premultiplied by its alpha. */
export interface FusionBackground { color: { r: Param; g: Param; b: Param; a: Param } }
/** How the mask of a node is combined with the mask that comes into it (Paint Mode): read only where one comes in. */
export type FusionPaintMode = 'merge' | 'add' | 'subtract';
/** Which regions of a Polygon are inside it (Fill Method): `alternate` leaves a hole where its outline lies over itself. */
export type FusionFillMethod = 'alternate' | 'non_zero_winding';
/**
 * The controls that every mask node has (Reference Manual 20, Chapter 108): `level` from 0 to 1; `soft_edge`
 * (0…1) and `border_width` (−1…1) in widths of the picture; and three that take no keys.
 */
export interface FusionMaskCommon { level: Param; soft_edge: Param; border_width: Param; invert: boolean; solid: boolean; paint_mode: FusionPaintMode }
/** The settings of a Rectangle mask: its `width` in widths of the picture and its `height` in heights of it; `corner_radius` from 0 to 1. */
export interface FusionRectangle extends FusionMaskCommon { center: FusionCenter; width: Param; height: Param; corner_radius: Param; angle: Param }
/** The settings of an Ellipse mask: its `width` and its `height` both in widths of the picture, so that alike they are a circle. */
export interface FusionEllipse extends FusionMaskCommon { center: FusionCenter; width: Param; height: Param; angle: Param }
/** A point of a Polygon mask, from its centre: `x` to the right and `y` up, both in widths of the picture, each −16…16. */
export interface FusionPoint { x: Param; y: Param }
/**
 * The settings of a Polygon mask: its points, each from `center`, multiplied by `size` and turned by
 * `angle`. Each number of a point takes keys (`points.2.x`); the list is set whole. At most 128 points;
 * fewer than three are a mask of nothing.
 */
export interface FusionPolygon extends FusionMaskCommon { center: FusionCenter; size: Param; angle: Param; points: FusionPoint[]; fill: FusionFillMethod }
/** How a Blur takes the pixels about each one (Filter): a Gaussian, whose standard deviation its size is, or a box, whose radius it is. */
export type FusionBlurFilter = 'gaussian' | 'box';
/**
 * The settings of a Blur node (Reference Manual 20, Chapter 93): `size.x` and `size.y`, the Blur Size
 * across and down, each 0…500 in pixels of a picture 1080 high, as the filters of the Color page are
 * counted (a standard deviation of a `gaussian`, a radius of a `box`); with `lock_xy` both are `size.x`,
 * and `size.y` is kept and not read. `blend`, from 0 to 1, mixes the blurred picture with the picture
 * as it came in. `filter` and `lock_xy` take no keys.
 */
export interface FusionBlur { filter: FusionBlurFilter; lock_xy: boolean; size: { x: Param; y: Param }; blend: Param }
/**
 * The settings of a Mosaic node (the Mosaic Blur of Resolve FX, p. 3465): `frequency`, 1…16384, how many
 * cells lie across the width of the picture; `aspect`, 0.0625…16, how many times as wide as high a cell
 * is; `offset.x` and `offset.y`, −16384…16384, how many pixels of the picture the grid is moved, to the
 * right and down. With `whole_cells_only`, which takes no keys, a cell is shown only where the effect
 * mask of the node is 1 over all of it.
 */
export interface FusionMosaic { frequency: Param; aspect: Param; offset: { x: Param; y: Param }; whole_cells_only: boolean }
/** What fills the part of a pixel that the key of a Delta Keyer took away and its matte gave back (Replace Mode). */
export type FusionKeyerReplace = 'none' | 'source' | 'hard_color' | 'soft_color';
/** How the spill of the screen is taken from the picture of a Delta Keyer (Spill Method), from the weakest. */
export type FusionKeyerSpill = 'none' | 'rare' | 'medium' | 'well_done' | 'burnt';
/** What comes out of a Delta Keyer (View Mode): its pre-matte, its matte, what the matte did to the key, or the keyed picture. */
export type FusionKeyerView = 'pre_matte' | 'matte' | 'status' | 'final_result';
/** A colour of a Delta Keyer, not premultiplied: each channel 0…65504, and a number or keys. */
export interface FusionKeyerColor { r: Param; g: Param; b: Param }
/**
 * The settings of a Delta Keyer node (Reference Manual 20, pp. 2440–2448; PROTOCOL.md, "The Delta
 * Keyer"), every one written: `screen`, the colour of the screen, of which one channel is to be
 * above the other two; `gain`, 0…10, and `balance`, 0…1; `pre_blur`, `erode_dilate` (−100…100) and
 * `matte_blur`, lengths in pixels of a picture 1080 high; `low` and `high`, the thresholds, 0…1,
 * `low` at most `high`; `clean_foreground`, `clean_background` and `spill_suppression`, 0…1; and
 * `replace_color`. The sixteen numbers take keys; `replace`, `garbage_invert` (the garbage matte
 * read the other way round), `spill_method` and `view` take none.
 */
export interface FusionDeltaKeyer {
  screen: FusionKeyerColor; gain: Param; balance: Param; pre_blur: Param; low: Param; high: Param; erode_dilate: Param; matte_blur: Param;
  clean_foreground: Param; clean_background: Param; replace: FusionKeyerReplace; replace_color: FusionKeyerColor; garbage_invert: boolean;
  spill_method: FusionKeyerSpill; spill_suppression: Param; view: FusionKeyerView;
}
/** What a Tracker does with its pictures (Operation, p. 2778): nothing, or Match Move. */
export type FusionTrackerOperation = 'none' | 'match_move';
/** Which pictures a Tracker that match moves draws, and which way the motion goes (Merge, p. 2779). */
export type FusionTrackerMerge = 'bg_only' | 'fg_only' | 'fg_over_bg' | 'bg_over_fg';
/** The point that the turn and the size of a Tracker are about (Pivot Type, p. 2783). */
export type FusionTrackerPivot = 'tracker_average' | 'selected_tracker' | 'manual';
/** A place of a Tracker, which takes no keys: shares of the width and of the height of the picture, from its lower left corner, `y` up. */
export interface FusionTrackerPlace { x: number; y: number }
/**
 * One pattern of a Tracker (PROTOCOL.md, "The Tracker"), every field written: its name (at most 100
 * characters, or empty); whether it counts; where it was put (`pattern.x`, `pattern.y`, −15.5…16.5,
 * as a centre) and how large it is (`width` in widths and `height` in heights of the picture, 0…1);
 * how large the area is that it is searched for in (0…1 each); its offset, right and up (−16…16 each);
 * and its path, where its middle was found, by frame of the keys of the clip, written as an object
 * of the frames: `{"12": [0.5, 0.25]}`. None of its numbers takes keys.
 */
export interface FusionTrackerPattern {
  name: string; enabled: boolean;
  pattern: { x: number; y: number; width: number; height: number };
  search: { width: number; height: number };
  offset: FusionTrackerPlace;
  path: Record<string, [x: number, y: number]>;
}
/**
 * The settings of a Tracker node (Reference Manual 20, Chapter 82, pp. 1724–1759 and 2773–2784;
 * PROTOCOL.md, "The Tracker"), every field written and none taking keys: its Operation, its Merge,
 * the three boxes of the motion that is corrected, its Pivot Type with the pattern (0…15) and the
 * place that it reads, its Reference (a frame of the keys of the clip) and its patterns, at most 16,
 * which are set whole.
 */
export interface FusionTracker {
  operation: FusionTrackerOperation; merge: FusionTrackerMerge; position: boolean; rotation: boolean; scaling: boolean;
  pivot: FusionTrackerPivot; pivot_tracker: number; pivot_point: FusionTrackerPlace; reference: number; trackers: FusionTrackerPattern[];
}
/** What a Planar Tracker does with its pictures (Operation Mode, p. 2750): nothing, Steady, or Corner Pin. */
export type FusionPlanarOperation = 'none' | 'steady' | 'corner_pin';
/** Which parts of the motion of the plane a track of a Planar Tracker keeps (Motion Type, p. 2752). */
export type FusionPlanarMotion = 'translation' | 'translation_rotation' | 'translation_rotation_scale' | 'perspective';
/** Where the four corners of the foreground of a Planar Tracker go at its reference frame (Corner Pin, p. 2754): places, as a centre counts them. */
export interface FusionPlanarCorners { tl: FusionTrackerPlace; tr: FusionTrackerPlace; br: FusionTrackerPlace; bl: FusionTrackerPlace }
/**
 * A homography of the path of a Planar Tracker, row by row but for its last number, which is 1:
 * `[h11, h12, h13, h21, h22, h23, h31, h32]`. It acts on places as a centre counts them.
 */
export type FusionHomography = [number, number, number, number, number, number, number, number];
/**
 * The settings of a Planar Tracker node (Reference Manual 20, Chapter 83, pp. 1760–1766 and 2749–2758; PROTOCOL.md, "The Planar
 * Tracker"), every field written and none taking keys: its Operation Mode, its Motion Type, its Reference Frame (a frame of the
 * keys of the clip), its region (3 to 64 places, set whole), the corners of its Corner Pin (set whole) and its path, the
 * homography from the reference frame to each frame of the keys that was tracked, written as an object of the frames; a frame
 * set to `null` by `set_fusion_node` is taken away.
 */
export interface FusionPlanarTracker {
  operation: FusionPlanarOperation; motion: FusionPlanarMotion; reference: number; region: FusionTrackerPlace[]; corners: FusionPlanarCorners;
  path: Record<string, FusionHomography>;
}
/** A colour of a Text+, not premultiplied: each channel 0…1, and a number or keys. */
export interface FusionTextColor { r: Param; g: Param; b: Param; a: Param }
/** How the lines of a Text+ lie across (Horizontal Justification) and how the block of them lies about its centre (Vertical Justification). */
export type FusionTextJustify = 'left' | 'center' | 'right';
export type FusionTextVertical = 'top' | 'center' | 'bottom';
/** What the Transform of a Text+ moves each of (Select Transform). */
export type FusionTextSelect = 'characters' | 'words' | 'lines';
/** The order in which a Follower comes to the characters of a Text+, and how its Delay is counted. */
export type FusionFollowerOrder = 'left_to_right' | 'right_to_left' | 'inside_out' | 'outside_in';
export type FusionFollowerDelayType = 'each' | 'first_to_last';
/** The outline of the characters of a Text+: its colour and its thickness (0…0.5). */
export interface FusionTextOutline { color: FusionTextColor; thickness: Param }
/** The border of a Text+, a box behind its characters: its colour, how far it reaches beyond them (0…1) and how round its corners are (0…1). */
export interface FusionTextBorder { color: FusionTextColor; extend: Param; round: Param }
/**
 * The Follower of a Text+: the characters come one after the other, `delay` frames apart (0…10000, no keys), each from where
 * its `opacity`, `offset`, `angle` and `scale` put it.
 */
export interface FusionTextFollower {
  order: FusionFollowerOrder; delay: number; delay_type: FusionFollowerDelayType;
  opacity: Param; offset: { x: Param; y: Param }; angle: Param; scale: Param;
}
/**
 * The settings of a Text+ node (Fusion's Text+ generator): its text (at most 4096 characters, `\n` breaking a line) and its
 * font ('' for the engine's own), neither taking keys; its size (the height of an em in heights of the picture), centre,
 * justification, line spacing, tracking and angle; its Write On; the Transform of its characters, words or lines; and its
 * shading: the fill, and the outline and the border where it has them (`outline` and `border` are left out where it has
 * none). The Follower is left out where it has none. The engine merges a patch into it as into every node; a part set to
 * `null` is taken away.
 */
export interface FusionTextPlus {
  text: string; font: string; size: Param; center: FusionCenter; justify: FusionTextJustify; vertical: FusionTextVertical;
  line_spacing: Param; tracking: Param; angle: Param; write_on: { start: Param; end: Param };
  transform: { select: FusionTextSelect; offset: { x: Param; y: Param }; angle: Param; scale: Param };
  fill: { color: FusionTextColor };
  outline?: FusionTextOutline; border?: FusionTextBorder; follower?: FusionTextFollower;
}
/**
 * An input of a node of a composition, by its name: `input` of a `media_out`, a `transform`, a `blur`,
 * a `mosaic`, a `delta_keyer`, a `tracker` and a `planar_tracker`, the two pictures of a `merge`, the
 * `foreground` of a `tracker` (the picture that it makes follow its patterns) and of a `planar_tracker`
 * (the picture that its Corner Pin lays on the plane) too, and `mask`, the effect mask of a `merge`, a
 * `transform`, a `background`, a `blur`, a `mosaic`, a `delta_keyer`, a `tracker`, a `planar_tracker`
 * and a `text_plus` and the mask that comes into a mask node. A `mask` reads the alpha of the picture linked to it (a mask
 * node gives white premultiplied by its mask); not linked, it is no mask. `garbage_matte` and
 * `solid_matte` are the two mattes of a `delta_keyer`, read as a `mask` is: where the garbage matte is
 * 1 the matte of the keyer is made transparent, where the solid matte is 1 it is made solid, and the
 * garbage matte wins; not linked, each is no matte. The nodes that models make the planes of add `normals` (Relight's Use Normals
 * Input), `clean_plate` and `matte` (Object Removal's clean plate and the region it removes); a Magic Mask has the two mattes of a
 * Delta Keyer (PROTOCOL.md, "Fusion's AI nodes").
 */
export type FusionInput = 'input' | 'background' | 'foreground' | 'mask' | 'garbage_matte' | 'solid_matte' | FusionAiInput;
/**
 * A node of a composition. Its id is unique within its composition only, and has no dot in it; its
 * `params` are those of its kind, and an object with no fields for `media_in` and `media_out`. The
 * engine always writes `pass_through` (Fusion's Pass Through: the node hands on its first input) and
 * `pos` (`null` where the editor lays it out), and reads them as `false` and `null` where they are left out.
 */
export type FusionNode = { id: string; label: string; pass_through?: boolean; pos?: NodePos | null } & (
  | { kind: 'media_in'; params: Record<string, never> }
  | { kind: 'media_out'; params: Record<string, never> }
  | { kind: 'merge'; params: FusionMerge }
  | { kind: 'transform'; params: FusionTransform }
  | { kind: 'background'; params: FusionBackground }
  | { kind: 'rectangle'; params: FusionRectangle }
  | { kind: 'ellipse'; params: FusionEllipse }
  | { kind: 'polygon'; params: FusionPolygon }
  | { kind: 'blur'; params: FusionBlur }
  | { kind: 'mosaic'; params: FusionMosaic }
  | { kind: 'delta_keyer'; params: FusionDeltaKeyer }
  | { kind: 'tracker'; params: FusionTracker }
  | { kind: 'planar_tracker'; params: FusionPlanarTracker }
  | { kind: 'text_plus'; params: FusionTextPlus }
  /** Magic Mask, Depth Map, Relight and Object Removal, whose planes models make (PROTOCOL.md, "Fusion's AI nodes"). */
  | FusionAiNode);
export type FusionKind = FusionNode['kind'];
/** A link from the output of node `from` into the input `input` of node `to`. */
export interface FusionLink { from: string; to: string; input: FusionInput }
/** Nodes in the order they were added, links in the engine's order (see `sortFusionLinks`); exactly one `media_out`. */
export interface Composition { nodes: FusionNode[]; links: FusionLink[] }

/** The composition that a clip has when the Fusion page is first opened on it, as the engine writes it: a MediaIn linked to a MediaOut. */
export function firstComposition(): Composition {
  return {
    nodes: [
      { id: 'MediaIn1', kind: 'media_in', label: '', pass_through: false, pos: null, params: {} },
      { id: 'MediaOut1', kind: 'media_out', label: '', pass_through: false, pos: null, params: {} },
    ],
    links: [{ from: 'MediaIn1', to: 'MediaOut1', input: 'input' }],
  };
}

/**
 * The links of a composition in the engine's one order: by `to`, as Rust orders strings, then by the name of the input
 * (`background`, `foreground`, `garbage_matte`, `input`, `mask`, `solid_matte`).
 */
export function sortFusionLinks(links: readonly FusionLink[]): FusionLink[] {
  return [...links].sort((a, b) => compareIds(a.to, b.to) || compareIds(a.input, b.input));
}

type Settings<T, K extends keyof T> = { [P in K]?: T[P] | null };
/** Basic operations broadcast in `done`. Editing commands are expanded by the engine alone. */
export type Op =
  | { op: 'add_media'; media: Media; index?: number | null }
  | { op: 'remove_media'; id: string }
  | { op: 'relink_media'; id: string; media: Media }
  | { op: 'replace_media'; id: string; media: Media }
  | ({ op: 'set_media'; id: string; still?: boolean | null; width?: number | null; height?: number | null; rotation?: number | null; mirror?: boolean | null }
    & Settings<Media, 'name' | 'bin' | 'mark_in' | 'mark_out'>)
  | { op: 'set_proxy'; media: string; proxy: Proxy | null }
  /** The layout and the streams of the sound of media, null for not read; set by the engine of media of an older project. */
  | { op: 'set_media_streams'; id: string; layout?: string | null; streams?: AudioStream[] | null }
  | { op: 'add_bin'; bin: Bin; index?: number | null }
  | { op: 'remove_bin'; id: string }
  | ({ op: 'set_bin'; id: string } & Settings<Bin, 'name' | 'parent'>)
  | { op: 'add_timeline'; timeline: Timeline; index?: number | null }
  | { op: 'remove_timeline'; id: string }
  | ({ op: 'set_timeline'; id: string } & Settings<Timeline, 'name' | 'rate' | 'width' | 'height' | 'sample_rate' | 'start_timecode' | 'multicam'>)
  | { op: 'add_track'; timeline: string; track: Track; index?: number | null }
  | { op: 'remove_track'; timeline: string; id: string }
  | { op: 'move_track'; timeline: string; id: string; index: number }
  | ({ op: 'set_track'; timeline: string; id: string; color?: string | null; language?: string | null; mute?: boolean | null; solo?: boolean | null; solo_safe?: boolean | null } & Settings<Track, 'name' | 'enabled' | 'locked'>)
  | { op: 'insert_clip'; timeline: string; track: string; clip: Clip }
  | { op: 'remove_clip'; timeline: string; id: string }
  | { op: 'move_clip'; timeline: string; id: string; track: string; start: number }
  | { op: 'shift_clips'; timeline: string; track: string; clips: string[]; by: number }
  | { op: 'shift_cues'; timeline: string; track: string; cues: string[]; by: number }
  | { op: 'trim_clip'; timeline: string; id: string; source_in?: Time | null; start: number; length: number }
  | ({ op: 'set_clip'; timeline: string; id: string } & Settings<Clip, 'enabled' | 'speed' | 'reverse' | 'link' | 'transform' | 'crop' | 'composite' | 'retime_process' | 'gain_db' | 'pan' | 'fade_in' | 'fade_out' | 'audio_fade_in' | 'audio_fade_out' | 'eq' | 'effects' | 'pitch_correction' | 'pitch' | 'channels' | 'source' | 'name'>)
  /** A marker of the timeline, or of its clip `clip` where it is given. In `done`: whole, with the id that the engine gave. */
  | { op: 'add_marker'; timeline: string; clip?: string | null; marker: NewMarker }
  | { op: 'remove_marker'; timeline: string; clip?: string | null; id: string }
  | ({ op: 'set_marker'; timeline: string; clip?: string | null; id: string } & Settings<Marker, 'at' | 'length' | 'color' | 'name' | 'note'>)
  /** All the markers of the timeline or of the clip, whole; none takes them all away. In `done`: with their ids, in order. */
  | { op: 'set_markers'; timeline: string; clip?: string | null; markers: NewMarker[] }
  /** The timecode of the first frame of media, the name of its reel and the time reference of its sound, as its file says them: all, null or left out for none. */
  | { op: 'set_media_timecode'; id: string; timecode?: Timecode | null; reel?: string | null; time_reference?: Time | null }
  | { op: 'add_transition'; timeline: string; track: string; transition: Transition }
  | { op: 'remove_transition'; timeline: string; id: string }
  /** `smooth: null` takes the settings of a Smooth Cut away. */
  | ({ op: 'set_transition'; timeline: string; id: string } & Settings<Transition, 'kind' | 'length' | 'align' | 'fade_in_level_db' | 'fade_out_level_db' | 'smooth'>)
  | { op: 'add_cue'; timeline: string; track: string; cue: Cue }
  | { op: 'remove_cue'; timeline: string; id: string }
  /** A `start`, `length` or `text` given without `words` takes the words of the cue away; `words` given are its words whole. */
  | ({ op: 'set_cue'; timeline: string; id: string; words?: CueWord[] } & Settings<Cue, 'start' | 'length' | 'text'>)
  /** In `done`: the id the engine gave, the index, and the links naming that id. */
  | { op: 'add_node'; grade: Target; node: GradeNode; index?: number | null; links?: Link[] }
  /** In `done`: always with the `links` put in the node's place. */
  | { op: 'remove_node'; grade: Target; id: string; links?: Link[] | null }
  | { op: 'connect'; grade: Target; link: Link }
  | { op: 'disconnect'; grade: Target; to: string; kind: LinkKind; input: number }
  /** `params` is a patch: each object is merged into the object of that name, any other value (null too) takes its place. */
  | { op: 'set_node'; grade: Target; id: string; label?: string | null; enabled?: boolean | null; locked?: boolean | null; pos?: NodePos | null; params?: Record<string, unknown> | null }
  | { op: 'set_keys'; grade: Target; id: string; path: string; param: Param }
  | { op: 'splice_keys'; grade: Target; id: string; path: string; at: number; remove: number; keys: Keyframe[] }
  /** A setting of a clip that takes keys, by its path in the clip: `transform.x`. */
  | { op: 'set_clip_keys'; timeline: string; id: string; path: string; param: Param }
  | { op: 'splice_clip_keys'; timeline: string; id: string; path: string; at: number; remove: number; keys: Keyframe[] }
  | { op: 'set_retime'; timeline: string; id: string; retime: Retime | null; length?: number }
  | { op: 'set_grade'; grade: Target; value: Grade }
  // The composition of a clip (PROTOCOL.md, "Compositions"): the operations of a grade, on the clip `clip` of `timeline`.
  /** `value: null` takes the composition of the clip away. */
  | { op: 'set_fusion'; timeline: string; clip: string; value: Composition | null }
  /** In `done`: the id the engine gave, the index, and the links naming that id. */
  | { op: 'add_fusion_node'; timeline: string; clip: string; node: FusionNode; index?: number | null; links?: FusionLink[] }
  /** In `done`: always with the `links` put in the node's place, none where nothing was. */
  | { op: 'remove_fusion_node'; timeline: string; clip: string; id: string; links?: FusionLink[] | null }
  | { op: 'connect_fusion'; timeline: string; clip: string; link: FusionLink }
  | { op: 'disconnect_fusion'; timeline: string; clip: string; to: string; input: FusionInput }
  /** `params` is a patch, merged as `set_node` merges its own. */
  | { op: 'set_fusion_node'; timeline: string; clip: string; id: string; label?: string | null; pass_through?: boolean | null; pos?: NodePos | null; params?: Record<string, unknown> | null }
  /** A setting of a node that takes keys, by the id of the node, a dot, and its path in the node's `params`: `n4.center.x`. */
  | { op: 'set_fusion_keys'; timeline: string; clip: string; path: string; param: Param }
  | { op: 'splice_fusion_keys'; timeline: string; clip: string; path: string; at: number; remove: number; keys: Keyframe[] }
  /** The stabilizer of the clip `clip` of `timeline` set whole, its analysis with it; `value: null` (always written) takes it away. */
  | { op: 'set_stabilize'; timeline: string; clip: string; value: Stabilize | null }
  /**
   * The controls given of the stabilizer of the clip `clip` of `timeline`, the others and its analysis kept as they are (the
   * analysis also where the Method changes); a clip that has none is given the one a clip has at first (`DEFAULT_STABILIZE`)
   * with them, and no analysis. Its inverse sets back what the controls given were, or takes the stabilizer away where the
   * clip had none (`set_stabilize` of null).
   */
  | { op: 'set_stabilize_settings'; timeline: string; clip: string; settings: StabilizeSettings }
  | { op: 'add_group'; group: Group; index?: number | null }
  | { op: 'remove_group'; id: string }
  | { op: 'set_group'; id: string; name?: string | null }
  | { op: 'set_clip_group'; timeline: string; clip: string; group: string | null }
  | { op: 'set_clip_raw'; timeline: string; clip: string; raw: CameraRaw | null }
  | { op: 'set_media_raw'; id: string; raw: CameraRaw | null }
  | { op: 'set_raw_default'; source: string; raw: CameraRaw | null }
  /** The marks of a clip for the render cache, set whole; a mark left out is its default. */
  | { op: 'set_clip_cache'; timeline: string; clip: string; cache: ClipCache }
  /** The settings of the render cache of the project, set whole; a setting left out is its default. */
  | { op: 'set_cache_settings'; settings: CacheSettings }
  /** `settings` is a patch of `color`, merged as `set_node` merges `params`; `done` and the inverse carry the values as the engine writes them. */
  | { op: 'set_color_settings'; settings: Record<string, unknown> }
  /** `input` left out keeps it; null sets it back to the project's default. */
  | { op: 'set_media_color'; id: string; input?: string | null; levels?: DataLevels | null; lut?: LutPair; inverse_drt?: boolean }
  | { op: 'set_media_audio'; id: string; config: MediaAudioTrack[] | null }
  /** A field left out keeps it; null takes it away. */
  | { op: 'set_media_slate'; id: string; camera?: string | null; angle?: string | null; scene?: string | null; shot?: string | null; take?: string | null }
  // The sound of schema 4 (PROTOCOL.md, "Operations of sound"). A `patch` is merged as `set_node`
  // merges `params`; `done` and the inverse carry the values as the engine writes them.
  /** A patch of `format`, `channels`, `order`, `mute`, `solo`, `solo_safe`, `adc`, `automation_arm`, `strip` of a audio track. */
  | { op: 'set_track_audio'; timeline: string; track: string; patch: Record<string, unknown> }
  | { op: 'add_bus'; timeline: string; bus: Bus; index?: number | null }
  | { op: 'remove_bus'; timeline: string; id: string }
  | { op: 'set_bus'; timeline: string; id: string; patch: Record<string, unknown> }
  | { op: 'add_vca'; timeline: string; vca: Vca; index?: number | null }
  | { op: 'remove_vca'; timeline: string; id: string }
  | { op: 'set_vca'; timeline: string; id: string; patch: Record<string, unknown> }
  | { op: 'add_track_group'; timeline: string; group: TrackGroup; index?: number | null }
  | { op: 'remove_track_group'; timeline: string; id: string }
  | { op: 'set_track_group'; timeline: string; id: string; patch: Record<string, unknown> }
  | { op: 'add_insert'; timeline: string; of: InsertsOf; insert: Insert; index?: number | null }
  /** `insert: null` takes the one at `slot` away. */
  | { op: 'set_insert'; timeline: string; of: InsertsOf; slot: number; insert: Insert | null }
  | { op: 'move_insert'; timeline: string; of: InsertsOf; from: number; to: number }
  | { op: 'set_timeline_audio'; timeline: string; patch: Record<string, unknown> }
  /** `lane: null` takes the lane of `path` away. */
  | { op: 'set_lane'; timeline: string; of: LanesOf; path: string; lane: Lane | null }
  /** `points` in place of the `remove` points of the lane from its point `at` on, as `Array.prototype.splice`. */
  | { op: 'splice_lane'; timeline: string; of: LanesOf; path: string; at: number; remove: number; points: LanePoint[] }
  // Photos and albums (schema 6, PROTOCOL.md "Photos"). The grade of a photo is changed by the operations of grades,
  // with the target `{level: 'photo', photo}`.
  /** Photos added one after another, each at its `index` and into its albums at their `at`; its inverse takes them away, the last first. */
  | { op: 'add_photos'; photos: PhotoPlace[] }
  /** Photos taken away one after another, from the project and every album. */
  | { op: 'remove_photos'; photos: string[] }
  | { op: 'set_photos'; photos: PhotoChange[] }
  /** The frame of the current version of a photo, whole. */
  | { op: 'set_photo_frame'; photo: string; frame: PhotoFrame }
  /** The lens corrections of the current version of a photo, whole, or none (`null`, or left out). */
  | { op: 'set_photo_lens'; photo: string; lens?: PhotoLens | null }
  /** A version at `index` (the end where none): `look`, or a copy of the current one where it is left out or null. */
  | { op: 'add_version'; photo: string; look?: PhotoLook | null; index?: number | null }
  | { op: 'remove_version'; photo: string; index: number }
  /**
   * `media: null` starts it from the photo's own still again, `live_video: null` plays the photo's, and `preset: null` keeps no
   * preset applied; a preset is given whole.
   */
  | { op: 'set_version'; photo: string; index: number; name?: string | null; media?: string | null; live_video?: string | null; preset?: AppliedPreset | null }
  | { op: 'choose_version'; photo: string; index: number }
  /** How the current version of a photo develops its camera raw, whole; `null` or `{}` for as its file says. */
  | { op: 'set_photo_raw'; photo: string; raw: CameraRaw | null }
  // The layers, the selection and the effects of the current version of a photo (PROTOCOL.md, "Layers of photos").
  /**
   * A layer put at `index` of the layers as they are once it is in, or where its kind goes where none is given (`placeOfNewLayer`);
   * into a version of no layer with the grade layer, `[layer, grade]`, or `[grade, layer]` at `index` 1. In `done`: with its id and
   * its index.
   */
  | { op: 'add_layer'; photo: string; layer: PhotoLayer; index?: number | null }
  /** A layer that is not the grade layer taken away; where the grade layer is then left alone and shown, the version has no layers. */
  | { op: 'remove_layer'; photo: string; layer: string }
  /**
   * The settings given of a layer: `mask: null` takes its mask away, and `content` is whole, of its own kind; a beauty or reshape
   * content of no analysis keeps the layer's own (in `done` it is named).
   */
  | { op: 'set_layer'; photo: string; layer: string; name?: string; opacity?: number; blend?: Composite; visible?: boolean; locked?: boolean; mask?: LayerMask | null; content?: PhotoLayerContent }
  /** A layer moved to `index` of the layers as they are without it. */
  | { op: 'move_layer'; photo: string; layer: string; index: number }
  /** What is selected of the current version, whole, or nothing (`null`). */
  | { op: 'set_photo_selection'; photo: string; selection: PhotoSelection | null }
  /** The effects and detail of the current version, whole, or none (`null`, or effects of no group). */
  | { op: 'set_photo_effects'; photo: string; effects: PhotoEffects | null }
  /**
   * An album inside its `parent` (the top level where none), at `index` among the albums there (after them where none); with
   * `descendants`, the albums inside it in the order of their tree, as the inverse of `remove_album` puts them back.
   */
  | { op: 'add_album'; album: PhotoAlbum; index?: number | null; descendants?: PhotoAlbum[] }
  /** An album taken away with every album inside it; their photos stay. */
  | { op: 'remove_album'; id: string }
  | { op: 'set_album'; id: string; name?: string | null; photos?: string[] | null }
  /**
   * The album, with the albums inside it, moved into `parent` (null: the top level; left out: the one it is in), to `index`
   * among the albums there as they are without it.
   */
  | { op: 'move_album'; id: string; parent?: string | null; index: number }
  /** Done as the `set_album` of the photos the album then holds, as are `take_photos` and `move_photos`. */
  | { op: 'put_photos'; album: string; photos: string[]; at?: number | null }
  | { op: 'take_photos'; album: string; photos: string[] }
  /** The photos moved, in their order, to `at` of the album's list as it is without them. */
  | { op: 'move_photos'; album: string; photos: string[]; at: number }
  // The AI features of video (PROTOCOL.md, "Operations of video AI"): a field left out keeps what is there, `null` takes it away, and
  // a list is given whole.
  /** What media holds of them. `scaled` is the engine's own record of the file that Super Scale made, set as a proxy is. */
  | { op: 'set_media_ai'; id: string; transcript?: TranscriptRef | null; people?: string[]; sound?: SoundClass | null; beats?: BeatsRef | null; super_scale?: SuperScale | null; scaled?: Scaled | null }
  /** What a clip sets of them: its motion (a clip of picture) and its sound by models. */
  | { op: 'set_clip_ai'; timeline: string; clip: string; motion?: Motion | null; sound?: SoundAi | null }
  /** What the project holds of them; its smart bins are set by the three operations of smart bins. */
  | { op: 'set_project_ai'; speakers?: Speaker[]; voices?: string | null; people?: Person[]; faces?: string | null; subtitles?: SubtitleSettings;
    speaker_detection?: boolean; auto_bins?: AutoBins; frame_interpolation?: FrameInterpolation; output_super_scale?: OutputSuperScale | null }
  /** The name of a speaker; empty for its default name. */
  | { op: 'set_speaker'; id: string; name: string }
  /** The name and the role of a person that are given; empty for none. */
  | { op: 'set_person'; id: string; name?: string; role?: string }
  /** A smart bin at `index` of the project's smart bins, the end where none. In `done`: with the id that the engine gave. */
  | { op: 'add_smart_bin'; bin: SmartBin; index?: number | null }
  | { op: 'remove_smart_bin'; id: string }
  | { op: 'set_smart_bin'; id: string; name?: string; all?: boolean; rules?: Rule[] }
  /** The style of the captions of a track of subtitles, and the Track Category of a audio track. */
  | { op: 'set_track_ai'; timeline: string; track: string; caption_style?: CaptionStyle | null; category?: TrackCategory | null };

// Key by the notification subscription, shared by delegates that wrap call().
const engineChanges = new WeakMap<object, { session: number | null; from: number; to: number }>();
export function acceptsRevision(bridge: Pick<EngineBridge, 'call'>, session: number | undefined, expected: number, actual: number): boolean {
  if (actual === expected) return true;
  const events = (bridge as Partial<EngineBridge>).onEvent;
  const recent = events && engineChanges.get(events);
  return !!recent && recent.session === session && recent.to === actual && expected >= recent.from && expected < actual;
}

/** Who asked for a change, or made the step that it takes back or does again. */
export type ClientKind = 'desktop' | 'agent' | 'cli' | 'engine';

/** The notification `project.changed`. */
export interface ProjectChanged {
  revision: number;
  /**
   * The revision that `done` applies to, where it is not the one before `revision`: the changes of
   * a gesture told together (PROTOCOL.md, "Gestures").
   */
  base?: number;
  by: ClientKind;
  made_by: ClientKind;
  done: Op[];
  next_id: number;
}

/** The state of the transport: the result of `transport.load` and `transport.state`, and the notification `transport.state`. */
interface TransportBase {
  frame: number | null;
  playing: boolean;
  speed: number;
  exact: boolean;
  shown: number | null;
  last: number | null;
  sound: 'none' | 'on' | 'off' | 'unavailable';
  proxies: boolean;
}
export interface SourceTransportState extends TransportBase {
  decode_error?: [number, string];
  monitor: 'source';
  media: string | null;
  source: 'proxy' | 'original' | null;
}
export interface TimelineTransportState extends TransportBase {
  sound_reason?: 'lost' | 'buffering' | 'graph';
  flow_error?: string;
  sound_message?: string;
  unplayable_audio?: string[];
  audio_underruns?: number;
  audio_short_runs?: number;
  missing_media?: { clip: string; media: string; path: string; reason: string }[];
  monitor: 'timeline';
  timeline: string | null;
  source: 'proxy' | 'original' | 'mixed' | null;
  late: number;
  /** The Highlight mode shown (`viewer.highlight`), while one is on. */
  highlight?: { mode: 'highlight' | 'bw'; grade: Target; node: string };
  /** The LUTs that the grades of the timeline name and that cannot be read; left out where there are none (PROTOCOL.md, "Grades in the picture"). */
  missing_luts?: MissingLut[];
  /** Whether the picture is shown without its grades (`viewer.bypass`, Bypass Color), while it is. */
  bypass?: boolean;
  /** The LUT shown on a node in place of its own (`viewer.preview`, Live Preview), while one is. */
  preview?: LivePreview;
  /** False while the view leaves the Color Viewer LUT out (`viewer.lut`), off the Color page. */
  viewer_lut?: boolean;
  /** True while a change of the project's colour management is being made, the colour before it still shown. */
  color_pending?: boolean;
  /** Why the colour management that the project asks for could not be made, while it cannot. */
  color_error?: string;
  /** The frame of the timeline that each reference of the wipe or split screen shows for the frame shown, in their order; while one is on. */
  compared?: (number | null)[];
  /** True while automation is recorded as the timeline plays (`automation.record`). */
  recording?: boolean;
  /** Session preview playback; defaults true outside Fairlight. */
  automation_playback?: boolean;
  /** All Read is on while automation is recorded (`automation.all_read`, T16b); left out while it is not. */
  all_read?: boolean;
  /** Whether dragging the playhead plays its sound (`transport.scrub_audio`, Timeline › Audio Scrubbing, p. 731; phase 3 T18); true where an older engine leaves it out. */
  scrub_audio?: boolean;
  /** Whether playing goes round (`transport.loop`, Loop, Ctrl+/, p. 3744; phase 3 T20b); left out while it does not. */
  loop?: boolean;
  /** The frames that Play In to Out plays (`transport.play_range`, Alt+/, p. 3745), while it plays them. */
  range?: { from: number; to: number };
  /** The Fusion view (`viewer.fusion`), while it is on: the node of the composition of a clip that the monitor shows alone, and where its picture lies. */
  fusion?: FusionView;
  /** The Multicam Viewer (`multicam.viewer`), while it is on: what its grid in the view of the source monitor shows. */
  multicam?: MulticamGrid;
}
export type TransportState = SourceTransportState | TimelineTransportState;
/**
 * What the grid of the Multicam Viewer shows (PROTOCOL.md, "The Multicam Viewer"): `side` × `side` cells, the page `page` of `pages`;
 * the clip under the playhead cut from the multicam clip `timeline`, at its frame `frame` (null where there is none); the names of
 * all its angles; the angle of each cell of the page; the angles of the clip's picture and of its sound; the size of the picture of
 * the grid, of which `view.pointer` tells a point; how far it stepped down to keep up, and how many cells show an earlier frame.
 */
export interface MulticamGrid {
  side: number; page: number; pages: number; large: boolean;
  clip: string | null; timeline: string | null; frame: number | null;
  angles: string[]; cells: number[]; active: number | null; audio: number | null;
  width: number; height: number; level: number; late: number; failed?: number[];
}
/**
 * Where the picture of a composition lies in the frame that the timeline monitor draws, in the pixels
 * of that frame from its top left corner: those in which `view.pointer` tells the pointer and
 * `view.overlay` takes its points. They need not be whole numbers.
 */
export interface FusionPicture { x: number; y: number; width: number; height: number }
/**
 * The Fusion view of the timeline monitor (PROTOCOL.md, "The Fusion view"): the picture of one node
 * of the composition of a clip, alone, fitted whole into the frame of the timeline, over black.
 * `node` is left out where it is what comes out of the composition (the `MediaOut`). `shown` says
 * whether the picture is drawn at the frame shown (the playhead is on the clip, and so on); `canvas`
 * is the size of the frame drawn, which `view.overlay` takes as its `canvas`; `size` is that of the
 * composition and `picture` where it lies, both told while the clip is in the timeline.
 */
export interface FusionView {
  clip: string;
  node?: string;
  shown: boolean;
  canvas: [width: number, height: number];
  size?: { width: number; height: number };
  picture?: FusionPicture;
}
/** A LUT that a grade of the timeline names and the engine could not read (PROTOCOL.md, "Grades in the picture"). */
export interface MissingLut { name: string; message: string }
/** A LUT of the library shown on a node of a grade in place of its own, at a frame where Hover Scrub asks for one (PROTOCOL.md, "Live Preview and the Color Viewer LUT"). */
export interface LivePreview { grade: Target; node: string; lut: string; frame?: number }
/** A preview of a LUT (`luts.preview`): its picture, or why it cannot be read. */
export type LutPreview = { lut: string; width: number; height: number; png: string } | { lut: string; error: string };
/**
 * What `luts.preview` is asked (PROTOCOL.md, "Previews of LUTs"): the LUTs, on the test image; on a
 * frame of a timeline in place of the LUT of a node (`frame`); or on a photo in place of the LUT of
 * a node of the grade of its current version (`photo`), drawn as `photo.thumbnail` draws it.
 */
export interface LutPreviewParams {
  luts: string[];
  height?: number;
  frame?: { timeline: string; frame: number; clip?: string; grade: Target; node: string };
  photo?: { photo: string; node: string };
}

/**
 * What `viewer.photo` answers (PROTOCOL.md, "Drawing photos"): the photo that the timeline monitor
 * shows in place of its timeline, or none. It is asked with `{photo: id}` to show one,
 * `{photo: null}` to show the timeline again, and `{}` to say what it shows.
 */
export interface ViewerPhoto {
  monitor: 'timeline';
  photo: string | null;
  /** Of the photo shown: the place of its current version, and its size in its own pixels. */
  version?: number;
  width?: number;
  height?: number;
  /**
   * Pixels of the picture that the view shows (that `view.viewport`, `view.pointer` and
   * `view.overlay` count) to a pixel of the photo: 1, unless the photo is longer than 16384.
   */
  scale?: number;
  /** Whether the picture shown is a draft, drawn while a setting is dragged; the sharp one follows. */
  draft?: boolean;
  /** The LUTs that the photo's grade and the project's Lookup Tables name and that cannot be read. */
  missing_luts?: MissingLut[];
  /** Shown uncropped, for the crop tool: `width` and `height` are then those of the canvas that its crop is a rectangle of. */
  uncropped?: boolean;
  /** Shown compared with a look before it: the view then shows a picture of its own size. */
  compare?: PhotoCompare;
  /** Some pixels that the layers of the version shown name cannot be read (missing or of another kind): they are drawn empty. */
  missing_pixels?: true;
  error?: string;
}

/** What a photo is compared with: its own file as it is (no grade, no frame), or one of its versions by its place. */
export type PhotoBefore = 'original' | { version: number };
/** A comparison of the photo shown with a look before it: side by side, or split down the middle; the look before at the left. */
export interface PhotoCompare { before: PhotoBefore; layout: 'split' | 'side_by_side' }
/**
 * What `viewer.photo` is asked: a photo to show, `null` for the timeline again, or nothing to ask what is shown; with a photo,
 * uncropped (the crop tool) or compared, not both.
 */
export interface ViewerPhotoParams { photo?: string | null; monitor?: 'timeline'; uncropped?: boolean; compare?: PhotoCompare | null }

/**
 * What `photo.thumbnail` is asked: 1 to 64 photos, each drawn graded and framed `height` pixels
 * high (1 to 512, 90 by default), or within `width` × `height` where a width is given.
 */
export interface PhotoThumbnailParams { photos: string[]; height?: number; width?: number }
/** A thumbnail of a photo (`photo.thumbnail`), of its current version: a PNG of R'G'B'A of 8 bits, opaque; or why it cannot be drawn. */
export type PhotoThumbnail =
  | { photo: string; version: number; width: number; height: number; png: string }
  | { photo: string; error: { code: number; message: string; data?: Record<string, unknown> } };

/** The size that a photo is exported at (PROTOCOL.md, "Exporting photos"): its own, a side so long, within a width and a height, or a percentage of its own. */
export type PhotoExportSize =
  | { mode: 'original' }
  | { mode: 'long_edge' | 'short_edge'; pixels: number }
  | { mode: 'fit'; width: number; height: number }
  | { mode: 'percent'; percent: number };

/**
 * What `photo.export` is asked (PROTOCOL.md, "Exporting photos"): the photos written into `folder`
 * (an absolute directory that is there) as JPEG, PNG or TIFF, in a space whose profile they embed,
 * at a size, named by a pattern (`{name}`, `{photo}`, `{version}`, `{index}`, `{title}`, `{date}`)
 * and a suffix, never over a file that is there unless `overwrite`. The main process of Electron is
 * to call it with a folder chosen in its dialog; it answers `{ job }`, a job of the queue of exports.
 */
export interface PhotoExportParams {
  photos: string[];
  folder: string;
  format: 'jpeg' | 'png' | 'tiff';
  /** Of a JPEG only, 1 to 100 (90). */
  quality?: number;
  /** 8, or 16 of a PNG or a TIFF (8). */
  bits?: 8 | 16;
  space?: 'srgb' | 'display_p3' | 'adobe_rgb';
  size?: PhotoExportSize;
  /** Whether a size larger than the photo's own is written larger (false). */
  enlarge?: boolean;
  /** Whether every field of GPS is left out (false). */
  strip_gps?: boolean;
  name?: string;
  suffix?: string;
  overwrite?: boolean;
  /**
   * Whether the XMP of each file says how its version was made, as the IPTC's digital source type (false): edited with generative
   * AI where its picture or a pixel layer that it shows was made by a generative model, by hand where it shows another layer than
   * the grade layer, and nothing where it shows none.
   */
  retouched_flag?: boolean;
  revision?: number;
}

/**
 * What a photo of an export came to (`files` of the last `render.progress` of the job): its file, its size and what of its
 * metadata did not fit in a JPEG and was left out; or why it could not be written.
 */
export type PhotoExported =
  | { photo: string; path: string; width: number; height: number; left_out?: ('maker_note_dropped' | 'exif_dropped' | 'xmp_dropped')[] }
  | { photo: string; error: { code: number; message: string; data?: Record<string, unknown> } };

/** A folder that a corrector's `lut` is looked for in, in the order of `luts.list` (PROTOCOL.md, "The library of LUTs"). */
export interface LutRoot { place: 'project' | 'library'; path: string; exists: boolean }
/**
 * A LUT of the library, by the name that a node gives it (its path from its root, with `/`); `root`
 * is the index of its root, and `shadowed` says that a root before it has one of the same name, which is read instead.
 */
export interface LutFile {
  ignored?: { line: number; keyword: string }[];
  name: string; root: number; size: number; modified_us: number | null; shadowed: boolean;
  /** Its tables (null where it cannot be told; left out by an engine from before it said). */
  kind?: LutKind | null;
  /** Whether it parses as the engine grades with it: `error` cannot be used (`message` says why); `unchecked` was not parsed by the list. */
  status?: 'ok' | 'error' | 'unchecked';
  message?: string;
}
/** What tables a `.cube` has: a 1D table, a cube, or a 1D shaper before a cube (Resolve's). */
export type LutKind = '1d' | '3d' | 'shaper+3d';
/** The answer of `luts.list`. */
export interface LutLibrary { roots: LutRoot[]; luts: LutFile[]; truncated: boolean }
/** The value of a setting of the developing of camera raw: a number, on or off, or a choice by its value. */
export type PluginSettingValue = number | boolean | string;
/**
 * A setting of the developing of the clips of a plugin, as the plugin describes it (PROTOCOL.md, "The protocol of plugins"): the
 * engine knows no setting by its name, and a control is made of this. A `type` that is none of the four is of a later version.
 */
export interface PluginSetting {
  id: string; type: 'number' | 'integer' | 'toggle' | 'choice' | (string & {});
  label?: string; default?: PluginSettingValue; min?: number; max?: number; step?: number; unit?: string; group?: string;
  options?: { value: string; label?: string }[];
  /** The formats of the plugin, by their ids, that it is a setting of; all where left out. */
  formats?: string[];
  /** For each setting named, the values of it with which this one can be set; always where left out. */
  when?: Record<string, PluginSettingValue[]>;
}
/** The colours of developed frames, as a plugin says them: by the names of the engine's spaces, or of a space of OCIO. */
export interface PluginColor { gamut?: string; gamma?: string; ocio?: string }
/** What a plugin answered when the engine greeted it: what it is and what it can do. */
export interface PluginSaid {
  protocol: { major: number; minor: number };
  plugin: { id: string; name: string; version: string; vendor?: string; sdk?: string };
  formats: { id: string; name: string; extensions: string[]; codec?: string }[];
  requests: string[]; tiers: string[]; pixel_formats: string[];
  gpu: { decodes: boolean; active?: string; pipelines?: string[] };
  concurrency: { requests: number; processes: number };
  settings: PluginSetting[];
  targets: { id: string; color: PluginColor; pixel_format?: string; overrides?: string[] }[];
}
/** A plugin that reads camera raw, as `plugins.list` lists it (PROTOCOL.md, "Plugins"). `problem` says why it failed or cannot be used. */
export interface PluginListed {
  id: string; name: string; version: string; vendor?: string; directory: string;
  formats: { id: string; name: string; extensions: string[] }[];
  state: 'installed' | 'starting' | 'running' | 'failed' | 'unusable' | 'stopped';
  problem?: string; pids: number[];
  /** There once the plugin was started by this engine. */
  said?: PluginSaid;
}
/** The answer of `plugins.list`: the plugins that are installed, and the formats that the engine knows a plugin to read. */
export interface PluginsListed {
  folder: string | null; protocol: number; plugins: PluginListed[];
  known: { extension: string; format: string; plugin: string; name: string; installed: boolean }[];
  /** The sources of camera raw that the engine has itself (ProRes RAW), with why each cannot be read now; none of an older engine. */
  builtin?: { id: string; name: string; format: string; problem: string | null; settings: PluginSetting[] }[];
}
/** Why work done unasked may not be done now, as `app.presence` names it (PROTOCOL.md, "Render cache"). */
export type BackgroundWhy = 'not_told' | 'stale' | 'behind' | 'away' | 'busy' | 'paused';
/** Whether work done unasked (proxies, the render cache) may be done now, and why not. */
export interface BackgroundState { allowed: boolean; why: BackgroundWhy | null; paused: boolean }
/** What the folders of the caches of a project hold, in bytes. */
export interface CacheUsed { render: number; proxies: number; thumbnails: number; waveforms: number; other: number }
/** What `cache.status` answers: what the caches hold, the room of the project and what the volume keeps free. */
export interface CacheStatus {
  dir: string; used: CacheUsed; counted: number; project_bytes: number; free_bytes: number; volume_free: number | null; full: boolean;
  failed: string | null; background: BackgroundState;
  /** The settings of the cache of the project as it is written (`cache.status` alone tells them). */
  settings?: CacheSettings;
}
/** What `cache.clean` deletes. */
export type CacheClean = 'render' | 'render_unused' | 'proxies_unused' | 'analysis' | 'all';
/** Frames of a timeline from `from` to the one before `to`, all cached (blue) or all wanted and lacking (red). */
export interface CacheRun { from: number; to: number; cached: boolean }
/** The bands of the render cache of the timeline loaded, as `cache.changed` tells them: of the clips, and after every layer. */
export interface CacheBands { timeline: string; revision: number; clip: CacheRun[]; span: CacheRun[] }
/** A render of the cache asked for (`cache.render`), as `cache.progress` tells it. */
export interface CacheJob {
  failed?: number;
  job: string; state: 'running' | 'paused' | 'done' | 'cancelled' | 'failed'; done: number; total: number | null; message: string | null;
}
/** Media of camera raw as its plugin is now, as `raw.status` tells it (PROTOCOL.md, "Camera raw"). */
export interface RawMediaState {
  id: string; state: 'available' | 'needs_plugin' | 'plugin_failed' | 'unreadable';
  plugin: { id: string; name: string }; format?: string; reason?: string; message?: string;
  /** Present where its pictures can be read and its sound could not be: it plays silent (PROTOCOL.md, "Camera raw", Sound). */
  sound?: { state: 'silent'; reason: string; plugin: string | null; message: string };
}
/** The answer of `raw.status`: each media of the project that is camera raw. */
export interface RawStatus { media: RawMediaState[] }
/** Where a setting in force of camera raw was set. */
export type RawLevel = 'clip' | 'media' | 'project';
/** The answer of `raw.get`: what is set of the developing of a clip, and what its source says of the file; `said` is null where the plugin cannot be used. */
export interface RawGot {
  media: string; clip: string | null; raw: boolean; source: string | null; state: RawMediaState | null;
  settings: { clip: CameraRaw | null; media: CameraRaw | null; project: CameraRaw | null; in_force: CameraRaw; levels: Record<string, RawLevel> };
  said: {
    format: string; frames: number; sizes: { tier: 'full' | 'half' | 'quarter' | 'eighth'; width: number; height: number }[];
    specs: PluginSetting[]; camera: CameraRaw; sidecar: CameraRaw | null; metadata: Record<string, string>;
  } | null;
}
/**
 * What a view shows, as `view.display` tells it: whether Windows has HDR on for its monitor (on macOS, whether its display shows
 * extended dynamic range, its white of SDR taken as 100 nits), and whether it shows HDR.
 */
export interface ViewShows { hdr_on: boolean; hdr_shown: boolean; peak_nits: number | null; sdr_white_nits: number | null }
/** The answer of `view.display` (Display HDR On Viewers If Available, p. 244), for each monitor that has a view. */
export interface ViewDisplay { hdr: boolean; source: ViewShows | null; timeline: ViewShows | null }

/** Viewer-only geometry. Scale is device pixels per oriented picture pixel; center may lie outside 0..1. */
export type Viewport = { mode: 'fit' } | { mode: 'scale'; scale: number; center: { x: number; y: number } };
export type ViewViewport = { monitor: Monitor } & Viewport;
/** Omit mode to query the requested setting; native presentation may still be pending. */
export type ViewportParams = { monitor: Monitor } | ViewViewport | ViewNavigation | { monitor: Monitor; operation: 'prepare'; instance?: number };
export interface ViewGeometry { surface: [number, number]; picture: [number, number] }
export type ViewNavigation = { monitor: Monitor; instance: number } & (
  { operation: 'zoom'; factor: number; at?: { x: number; y: number } }
  | { operation: 'pan'; base: Viewport; geometry: ViewGeometry; offset: { x: number; y: number } }
  | { operation: 'scale'; scale: number } | { operation: 'fit' });
export type PreparedViewport = ViewViewport & { instance: number; geometry: ViewGeometry; buttons?: ViewPointer['buttons'] };

/** The notification `media.proxy`: how the proxy of media is being made. */
export interface ProxyEvent {
  media: string;
  state: 'queued' | 'running' | 'done' | 'failed' | 'not_needed';
  reason?: string;
  progress?: number;
  message?: string;
}

/** The notification `engine.error`. */
export interface EngineErrorNotice {
  message: string;
  kind: string;
  /** Of a sidecar of camera raw that could not be written (`kind` `sidecar`): its media, and the file that it lies beside. */
  media?: string;
  path?: string;
  /** For journal recovery: complete edits that could not be applied, with the retained original in path. */
  reason?: 'refused' | 'schema';
  /** Of a grade that the software adapter does not draw (`kind` `software_grade`): what draws it, its correctors, and the most that it draws. */
  drawn?: 'layer' | 'picture' | 'timeline';
  correctors?: number;
  most?: number;
}

/** The result of `project.get`. */
export interface ProjectGot {
  revision: number;
  next_id: number;
  project: Project;
}

/** The result of `transaction.apply`: the operations as they were done, and the ids that `$names` were given. */
export interface Applied {
  revision: number;
  done: Op[];
  next_id: number;
  names: Record<string, string>;
  /** Input edit indexes whose requested amount exceeded the available handles. */
  clamped: number[];
}

/** The result of `history.undo` and `history.redo`: `done` is null where there was nothing to take back or do again. */
export interface Stepped {
  revision: number;
  made_by?: ClientKind;
  done: Op[] | null;
  next_id?: number;
}

/** The result of `media.import`: the media added, in the order of the files. */
/**
 * What the EXIF of the file of a still says (`media.metadata`, PROTOCOL.md): each `null` where it does not say it, or where the
 * file holds no EXIF (`exif` false). Nothing of it is kept in the project; a photo's `time` and `place`, where they are set,
 * win over its `taken` and `gps`.
 */
export interface MediaMetadata {
  id: string;
  exif: boolean;
  /** The orientation that the EXIF says, 1 to 8 (how the media is shown is its facts' rotation and mirror). */
  orientation: number | null;
  /**
   * When it was taken: the camera's clock as RFC 3339 writes it without an offset, the minutes east of UTC that it was where the
   * EXIF says it, and then the second of UTC since 1970 that it was.
   */
  taken: { date: string; offset: number | null; utc: number | null } | null;
  make: string | null;
  model: string | null;
  lens: string | null;
  iso: number | null;
  /** Seconds, as a fraction: `[1, 250]` is 1/250 s. */
  exposure: [number, number] | null;
  /** The f-number. */
  aperture: number | null;
  /** Millimetres. */
  focal_length: number | null;
  /** Kept apart, as the EXIF keeps it: degrees north and east, and metres above the sea where it is said. */
  gps: { latitude: number; longitude: number; altitude: number | null } | null;
}

export interface Imported {
  warnings?: { path: string; warning: string }[];
  skipped?: string[];
  revision: number;
  added: string[];
  next_id: number;
  /** The sequences of CinemaDNG taken in with frames missing; left out where there are none. */
  gaps?: ImportGaps[];
}

/** A sequence of CinemaDNG taken in with frames missing: how many, and the first five runs of them, `[first, last]` by the numbers of the files. */
export interface ImportGaps {
  media: string;
  name: string;
  missing: number;
  ranges: [number, number][];
}

/** The codec of the picture of an export. */
export type RenderCodec = 'h264' | 'hevc' | 'prores' | 'av1' | 'dnxhr';
/** The quality of the picture of an export. */
export type RenderQuality = 'high' | 'medium' | 'small';

/**
 * Export options from the page. Only the native Save As dialog supplies the output path. Beside
 * its codec, quality and sound, an export may ask what `RenderPicture` holds of its picture, how
 * its subtitles are written, what is burned in, and each clip as a file of its own: the main
 * process checks each and hands it on, and an export that asks none of it is as it always was.
 */
export interface RenderOptions extends RenderPicture {
  timeline: string;
  /** Use render cached images (PROTOCOL.md, "Render cache"): the export may read the lossless frames of the render cache. Off unless given. */
  use_render_cache?: boolean;
  /** The picture's codec and quality: both for a film, neither for the sound alone. */
  codec?: RenderCodec;
  quality?: RenderQuality;
  /** `null`: the sound alone, into a `.wav` or an `.m4a`, without `codec` or `quality`. */
  video?: null;
  range?: { from: number; to: number };
  /**
   * The subtitle tracks of the timeline whose SRT is saved beside the video, shown or hidden, as the
   * checkboxes of DaVinci Resolve's Deliver page choose them (Reference Manual 20, p. 1102).
   */
  subtitle_tracks: string[];
  language?: string;
  /** The name of the timeline, which Save As suggests to name the file after. */
  name?: string;
  /** The extension that Save As offers first, of those that hold the export: that of a preset of Quick Export (`mov` of a master of H.264). */
  extension?: string;
  /** The sound of the export (phase 3, T6): its bus, rate, codec and Audio Normalization. */
  audio?: RenderAudio;
  /** How the subtitle tracks are written, each way once; as SRT beside the video where left out. */
  subtitle_formats?: RenderSubtitleFormat[];
  /** What is burned into the picture beside the subtitles: a watermark and a line of data. */
  burn_in?: RenderBurnIn;
  /**
   * `clips`: each clip of the range as a file of its own (Individual Clips), in the folder of the
   * file chosen in Save As, which names them and is not written itself; an export of subtitle
   * tracks, or of the sound alone, is not one. One film where left out.
   */
  mode?: 'single' | 'clips';
  /** Of `mode: 'clips'`: which clips, their handles and the names of their files. */
  clips?: RenderClips;
  /** Of a film whose output is of PQ: how the light of its content is come by, and the metadata of HDR Vivid. */
  hdr?: RenderHdr;
}

/** The `audio` of `render.start` (PROTOCOL.md, The sound of an export). */
export interface RenderAudio {
  /** A main output or the bus monitored; the bus monitored where left out. */
  bus?: string;
  /** In the place of `bus`: 1 to 16 buses, each a audio track of the video, named after its bus. Of a film only. */
  buses?: string[];
  /** Each channel of each bus as a track of its own, of one channel, named after its bus and its speaker. Of a film only. */
  split_channels?: boolean;
  /** Samples a second of the file; the timeline's where left out (48000 in `.mxf`). */
  rate?: number;
  /** The codec of the file where left out: `pcm_s24le` in `.wav` and `.mxf`, `flac`, `mp3` and `opus` each in its own file, `aac` else. */
  codec?: 'aac' | 'pcm_s24le' | 'pcm_f32le' | 'flac' | 'mp3' | 'opus';
  /** Bits a second of AAC, MP3 or Opus. */
  bitrate?: 128000 | 192000 | 256000 | 320000;
  /** Audio Normalization of this export to a standard of loudness (Deliver, p. 4055). */
  normalize?: { standard: string; target?: number; mode: 'normalize' | 'optimize' };
}

// Phase 5 (Deliver): what `render.start` takes of the picture beside its codec and quality
// (PROTOCOL.md, Rendering a timeline). The main process checks each and hands it on (`renderDeliverOf`
// of `electron/main.cjs`): a request without it is rendered as it always was.

/**
 * A profile of the picture: of ProRes, 422 Proxy, 422 LT, 422, 422 HQ, 4444 or 4444 XQ; of H.264,
 * Baseline, Main or High; of HEVC, Main (8 bits) or Main 10 (10 bits).
 */
export type RenderProfile = 'proxy' | 'lt' | '422' | 'hq' | '4444' | '4444xq' | 'baseline' | 'main' | 'high' | 'main10'
  | 'dnxhr_lb' | 'dnxhr_sq' | 'dnxhr_hq' | 'dnxhr_hqx' | 'dnxhr_444';

/**
 * How the picture of a timeline is made the size of the picture of a file: the whole of it as large
 * as fits, with bars; the picture filled, what lies beyond it cut away; or the whole stretched.
 */
export type RenderScaling = 'fit' | 'fill' | 'stretch';

/** What else the picture of an export is encoded by, each the engine's own where it is left out. */
export interface RenderPicture {
  /** The profile; left out, of ProRes that of the quality (422, 422 LT, 422 Proxy), of H.264 High, of HEVC Main or Main 10 as its bits say. */
  profile?: RenderProfile;
  /** Whether the video has alpha, nothing where the timeline has nothing: of the profiles `4444` and `4444xq` alone. */
  alpha?: boolean;
  /** The size of the picture of the file, each side even, from 2 to 16384, and how the timeline is scaled to it (fitted where left out); left out, the size of the timeline. */
  size?: { width: number; height: number; scaling?: RenderScaling };
  /** Bits a second of H.264 or HEVC: a mean, and a most (one and a half times the mean where left out); left out, a constant quality. */
  bitrate?: { average: number; max?: number };
  /** The most frames from a key frame to the next, of H.264 or HEVC; left out, about 2 s of them. */
  keyframe_interval?: number;
  /** The most B-frames between two frames that are not, of H.264 or HEVC. */
  b_frames?: number;
  /** The encoder, as libavcodec names it (`hevc_nvenc`), and no other; left out, the first that opens. */
  encoder?: string;
  /** The timecode of the first frame, `HH:MM:SS:FF` (`;FF` drops frames); left out, the file says none. */
  start_timecode?: string;
  /**
   * The frames a second of the video, `num` in `den` seconds, from 1 to 240; left out, the rate of the
   * timeline. The film lasts as long as the range does: it is no change of speed, and the sound is untouched.
   */
  rate?: { num: number; den: number };
  /** How a frame of a film of another rate is made, with `rate`; the nearest frame of the timeline where left out. */
  rate_conversion?: RenderRateConversion;
}

// Phase 5 (Deliver), T5: the `hdr` of `render.start` (PROTOCOL.md, The HDR of an export). The
// Deliver page asks for it, and the main process checks each field of it and hands it on
// (`renderHdrOf` of `electron/main.cjs`). A page that offers HDR Vivid names it
// "HDR Vivid 元数据（未经认证）" / "HDR Vivid metadata (uncertified)" and shows no logo.

/** The base curve of a set of HDR Vivid tone mapping parameters, by the codes of the syntax (T/UWA 005.1, 7.4.10 to 7.4.19). */
export interface RenderVividBase {
  /** 14 bits: `m_p` × 16383 / 10. */
  m_p: number;
  /** 6 bits: `m_m` × 10. */
  m_m: number;
  /** 10 bits: `m_a` × 1023. */
  m_a: number;
  /** 10 bits: `m_b` × 1023 / 0.25. */
  m_b: number;
  /** 6 bits: `m_n` × 10. */
  m_n: number;
  k1: 0 | 1;
  k2: 0 | 1;
  /** 1, or 2 for the maximum of the frame. */
  k3: 1 | 2;
  /** 3 bits: how a display of another luminance than the target adjusts the curve; 0 where left out. */
  delta_mode?: number;
  /** 7 bits: the factor of that adjustment × 127; 0 where left out. */
  delta?: number;
}

/** An interval of cubic spline of a set of HDR Vivid tone mapping parameters, by the codes of the syntax (7.4.22 to 7.4.27). */
export interface RenderVividSpline {
  mode: 0 | 1 | 2 | 3;
  /** 8 bits: of the modes 0 and 2, and of no other. */
  mb?: number;
  /** 12 bits: the threshold × 4095. */
  th: number;
  /** 10 bits each: the offsets above the threshold × 1023 / 0.25. */
  delta1: number;
  delta2: number;
  /** 8 bits: (the strength + 1) × 255 / 2. */
  strength: number;
}

/** A set of HDR Vivid tone mapping parameters, for one display. */
export interface RenderVividSet {
  /** 12 bits: the most luminance of the display in PQ × 4095; 2080 says SDR. */
  target: number;
  base?: RenderVividBase;
  /** None, one or two. */
  splines?: RenderVividSpline[];
}

/** The `hdr.vivid` of `render.start`: HDR Vivid metadata, of a film of PQ written as HEVC of 10 bits into `.mp4` or `.mov`. */
export interface RenderVivid {
  enabled: boolean;
  /** Whether a frame carries the statistics of its own picture (the default) or of its whole scene, measured in a pass before the video is written. */
  statistics?: 'frame' | 'scene';
  /** `display` (the default): no curve, a display makes its own. `base`: the base curve of each display of `targets`. `given`: the sets of `sets`. */
  curve?: 'display' | 'base' | 'given';
  /** Of `base`: the most nits of one or two displays, each more than 100 and no more than 10000. */
  targets?: number[];
  /** Of `given`: one or two sets of parameters. */
  sets?: RenderVividSet[];
  /** The gains of colour saturation, no more than seven, each the gain × 128 (8 bits). */
  saturation?: number[];
}

/** The `hdr` of `render.start`: of a film whose output is of PQ. */
export interface RenderHdr {
  /** The light of the content known before the first frame: measured in a pass of its own, or given in nits; left out, measured as the video is written and said by the file alone. */
  light?: 'measure' | { max_cll: number; max_fall: number };
  vivid?: RenderVivid;
}

/** A level of light as `render.hdr.preview` tells it: the code of 12 bits that the stream carries, the value of PQ from 0 to 1, and the nits. */
export interface HdrLevel { code: number; pq: number; nits: number }

/** The four statistics of HDR Vivid as `render.hdr.preview` tells them; the variance is a width of PQ, and has no nits. */
export interface HdrStatistics {
  minimum: HdrLevel;
  average: HdrLevel;
  variance: { code: number; pq: number };
  maximum: HdrLevel;
}

/** A point of a curve: the light that goes in and the light that comes out, each in PQ (0 to 1) and in nits. */
export interface HdrCurvePoint { in: number; out: number; in_nits: number; out_nits: number }

/** The parameters of a base curve as numbers (T/UWA 005.1, formula 16). */
export interface HdrCurveValues { m_p: number; m_m: number; m_a: number; m_b: number; m_n: number; k1: number; k2: number; k3: number }

/** What a display makes of the statistics itself (9.2.2), which is the set that the curve `base` writes for it; a display that no curve is made for has its nits and a `fault` alone. */
export interface HdrReference {
  /** The code of the display: its most luminance in PQ × 4095. */
  target?: number;
  target_nits: number | null;
  /** The light that the curve shows at the most of the display. */
  max_lum?: { pq: number; nits: number };
  /** The base curve as the codes of `hdr.vivid.sets`, for a set to be filled with. */
  base?: RenderVividBase;
  values?: HdrCurveValues;
  /** The curve from black to `max_lum`, evenly apart in PQ; `null` where it has no value at some light. */
  points?: HdrCurvePoint[] | null;
  fault?: string;
}

/** What is wrong with what a request says of HDR Vivid, as `render.start` would refuse it: the path of the field, why for a program, and the sentence. */
export interface HdrFault {
  field: string;
  reason: 'range' | 'reserved' | 'mb' | 'count' | 'curve' | 'syntax';
  message: string;
}

/** A set of `hdr.vivid.sets` as `render.hdr.preview` tells it: what is wrong with it, and of a set with nothing wrong the base curve that it says and that of its display. */
export interface HdrSetPreview {
  target: number;
  /** Whether it is a set for SDR (the target 2080), which is checked and not drawn. */
  sdr: boolean;
  target_nits?: number;
  values?: HdrCurveValues;
  /** The factor of adjustment of its base curve, negative of the modes 2 and 6. */
  delta?: number;
  points?: HdrCurvePoint[] | null;
  reference?: HdrReference;
  faults: HdrFault[];
}

/** What `render.hdr.preview` answers (PROTOCOL.md, The preview of HDR Vivid). */
export interface HdrPreview {
  timeline: string;
  frame: number;
  /** The size that the frame was drawn at. */
  width: number;
  height: number;
  mastering_nits: number;
  /** The greatest and the mean light of the frame, in nits. */
  light: { max: number; average: number };
  statistics: HdrStatistics;
  /** The scene of the frame: its number from 0, its first frame and the frame after its last; its statistics, and of how many of its frames they are, where they were asked for. */
  scene: { index: number; from: number; to: number; statistics?: HdrStatistics; drawn?: number };
  /** Of which statistics the curves are made. */
  basis: 'frame' | 'scene';
  /** The decades of nits of an axis of light, each with its place in PQ. */
  axis: { nits: number; pq: number }[];
  references: HdrReference[];
  sets: HdrSetPreview[];
  faults: HdrFault[];
  valid: boolean;
}

/** The light of the content of a film of PQ, as the end of its export tells it: measured of the frames written, what the file says, and whether the encoder was told it before the first frame. */
export interface RenderLight {
  max_cll: number;
  max_fall: number;
  written: { max_cll: number; max_fall: number };
  stream: boolean;
}

/** That HDR Vivid metadata was written, as the end of an export tells it: of how many frames, and that the file was read back. */
export interface RenderVividWritten {
  frames: number;
  statistics: 'frame' | 'scene';
  curve: 'display' | 'base' | 'given';
  verified: true;
}

/**
 * How a frame of a film of another rate than its timeline's is made, as the Retime Process of a clip:
 * the frame of the timeline nearest its time, the two about it mixed (Frame Blend), or moved along
 * the motion between them and mixed (Optical Flow).
 */
export type RenderRateConversion = 'nearest' | 'blend' | 'flow';

/**
 * How the subtitle tracks of an export (`subtitle_tracks`) are written, as `render.start` takes it
 * in `subtitle_formats`: as SRT beside the video (where it is left out), as WebVTT beside it, as
 * tracks of the video itself (`.mp4` and `.mov`), or burned into its picture.
 */
export type RenderSubtitleFormat = 'srt' | 'vtt' | 'embedded' | 'burned';

/** One of the nine places of a picture that what is burned in is put by: a corner, the middle of a side, or the middle. */
export type RenderAnchor = 'top_left' | 'top' | 'top_right' | 'left' | 'center' | 'right' | 'bottom_left' | 'bottom' | 'bottom_right';

/**
 * Where a thing that is burned in is put: that place of the thing at that place of the picture, a
 * margin in from the edges that it lies on, moved by `x` of the width to the right and `y` of the
 * height down (-1 to 1); its size as a share of the picture; and how opaque it is (above 0 to 1).
 */
export interface RenderPlace {
  anchor?: RenderAnchor;
  x?: number;
  y?: number;
  size?: number;
  opacity?: number;
}

/**
 * A watermark: a picture, named as `chooseWatermark` of the bridge named the file that the user
 * chose (its width `size` of the width of the picture, 0.01 to 1), or a line of text of 1 to 256
 * characters (its letters `size` of the height high, 0.01 to 0.5); one of the two. At the bottom
 * right where no anchor is given.
 */
export type RenderWatermark = RenderPlace & ({ image: string; text?: undefined } | { text: string; image?: undefined });

/**
 * A line of data, its parts in this order, one at the least: the record timecode (the start
 * timecode counted on by the frames of the video), the timecode of the source of the clip on top
 * (where its media says one), the name of that clip, the number of the frame, and a text. A box
 * of half-opaque black lies behind it unless `background` is false. In the middle at the bottom
 * where no anchor is given; its letters `size` of the height high (0.01 to 0.5).
 */
export interface RenderBurnData extends RenderPlace {
  timecode?: boolean;
  source_timecode?: boolean;
  clip_name?: boolean;
  frame?: boolean;
  text?: string;
  background?: boolean;
}

/** What is burned into the picture of an export beside its subtitles (PROTOCOL.md, What is burned into the picture). */
export interface RenderBurnIn {
  watermark?: RenderWatermark;
  data?: RenderBurnData;
}

/** Of an export of each clip as a file of its own (PROTOCOL.md, Each clip as a file of its own). */
export interface RenderClips {
  /** The tracks of picture whose clips are rendered, each once; the lowest where left out. */
  tracks?: string[];
  /** The frames that each film has before its clip and after it, where the source has them, 0 to 1000. */
  handles?: number;
  /**
   * The name of each file without its extension: `{stem}` is the name of the file chosen, `{index}`
   * the number of the clip, `{clip}` its name, `{reel}` the name of its reel and `{track}` its
   * track; `{stem}_{index}` where left out. It names no folder.
   */
  name?: string;
}

/** The picture of a watermark that the user chose in the dialog: the name to ask for it by in `burn_in.watermark.image`, and the name of its file. */
export interface WatermarkChosen {
  image: string;
  name: string;
}

/** What Audio Normalization of an export did, as `render.progress` tells it. */
export interface RenderNormalization {
  standard: string;
  mode: 'normalize' | 'optimize';
  target: number;
  true_peak_max: number | null;
  gain_db: number;
  ceiling_db: number | null;
  before: { integrated: number | null; true_peak: number | null };
  after: { integrated: number | null; true_peak: number | null };
  met: boolean;
}
export type RenderStarted = { job: string } | { cancelled: true };

/** What the engine tells of an export as it goes, at most every 250 ms, and once at its end (`render.progress`). */
export interface RenderProgress {
  missing_fonts?: string[];
  flow_error?: string;
  missing_luts?: MissingLut[];
  job: string;
  /** `photos` of an export of photos (`photo.export`); left out of an export of a timeline. */
  kind?: 'photos';
  state: 'running' | 'done' | 'failed' | 'cancelled';
  /** Frames done, and of how many; of an export of photos, the photos done (written or not). */
  frame: number;
  frames: number;
  fps: number;
  /** Where the video is written: another file than the one chosen where ProRes was written instead; of an export of photos, its folder. */
  path?: string;
  /** Of an export of photos: how many could not be written; while it runs, the photo being written and how much of it (0 to 1); at its end, what each photo came to. */
  failed?: number;
  photo?: string;
  part?: number;
  files?: PhotoExported[];
  /** The encoder of libavcodec, once one is open, such as `h264_nvenc` or `prores_ks`. */
  encoder?: string;
  /**
   * Whether the video was not written by an encoder of the graphics card as it was asked: Windows (Media Foundation) wrote it,
   * macOS wrote it on the processor (VideoToolbox, whose encoder keeps its name), or ProRes in its place.
   */
  fallback?: boolean;
  /** Why it failed, that it fell back to ProRes, or that the graphics device was made again. */
  message?: string;
  /** What Audio Normalization did, once it has measured. */
  normalization?: RenderNormalization;
  /**
   * Of an export of each clip as a file of its own: the number of the video that is being written
   * (from 1) of how many, its clip, and the frames written of all the videos, of how many. `frame`,
   * `frames` and `path` are then of that film.
   */
  clips?: { index: number; count: number; clip: string; frame: number; frames: number };
  /** Of such an export: the videos that are finished, which an export that is cancelled or fails keeps. */
  written?: string[];
  /** While the video is drawn once before it is written, to measure its light or the statistics of its scenes: how far that pass is; `frame` stays 0 meanwhile. */
  light_pass?: { frame: number; frames: number };
  measuring?: { frame: number; frames: number; pass: number; passes: number };
  /** At the end of a film of PQ: the light of its content. */
  light?: RenderLight;
  /** At the end of a film with HDR Vivid metadata: that it was written and read back. */
  vivid?: RenderVividWritten;
  /**
   * While the export waits before its first frame (PROTOCOL.md, "Rendering a timeline"): for the files of Super Scale that its range
   * needs (`super_scale`), then for the stems and envelopes of its sound (`stems`); left out once it writes frames, and of an export
   * that waits for neither.
   */
  stage?: 'super_scale' | 'stems' | 'finishing' | 'vivid_patch' | 'vivid_check';
  stage_done?: number;
  stage_total?: number;
}

/** A channel of a meter, as `audio.meters` gives it (PROTOCOL.md, "Meters, loudness and the analysis of sound"): dB (`null` for silence), and where on the scale, 0 to 1. */
export interface MeterChannel {
  bar: number | null;
  /** The peak indicator; `null` where it is Off, or silent. */
  peak: number | null;
  bar_position: number;
  peak_position: number | null;
}
/** Whose meters: a track or a bus. */
export type MeterOwner = { track: string } | { bus: string };
/** The meters of a track or a bus: before its fader (and its mute and solo), and after. */
export interface StripMeters { owner: MeterOwner; pre: MeterChannel[]; post: MeterChannel[] }
/** Where the integrated loudness stands against the standard: blue, yellow, red (p. 3984). */
export type LoudnessVerdict = 'low' | 'within' | 'high';
/**
 * What `audio.loudness` is asked to do: Start, Pause, Reset, or `reset_peak`, the true and sample
 * peaks cleared alone (a click on TP, p. 3983; phase 3 T20b).
 */
export type LoudnessAction = 'start' | 'pause' | 'reset' | 'reset_peak';
/**
 * The monitor of Fairlight's transport (`audio.monitor`, p. 3668; phase 3 T20b): what every output
 * plays at, never a render. `level` is in dB from −∞ (`null`) to 0; DIM takes 20 dB more off it.
 */
export interface MonitorOutput { mute: boolean; level: number | null; dim: boolean }
/** The loudness meter of the bus monitored (`audio.loudness`): LUFS, LU, dBTP, dBFS; `null` before there is one. */
export interface LoudnessReading {
  running: boolean;
  standard: string;
  target: number | null;
  momentary: number | null;
  short_term: number | null;
  momentary_max: number | null;
  short_term_max: number | null;
  /** As the standard measures it: BS.1770-1 ungated, the others gated. */
  integrated: number | null;
  range: number | null;
  true_peak: number | null;
  sample_peak: number | null;
  seconds: number;
  verdict: LoudnessVerdict | null;
}
/** What the meters of a timeline show now (`audio.meters`), read by the engine 30 times a second. */
export interface Meters {
  timeline: string;
  /** Whether a graph of it gave sound in the last 0.1 s. */
  playing: boolean;
  rate: number;
  scale: 'iec' | 'linear';
  strips: StripMeters[];
  /** The Control Room meter: the sum of the channels of the bus monitored (p. 3983). */
  control_room: MeterChannel | null;
  loudness: LoudnessReading;
  lost: number;
}
/** Clip after Volume; track/bus after fader; stereo sum of 1..255 tracks after strips and pan. */
export type AnalysisTarget = { clip: string } | { track: string } | { bus: string } | { sum: string[] };
/** A row of `audio.standards`, read from the engine's source table. */
export interface AudioStandard {
  id: string;
  name: string;
  target: number | null;
  tolerance: number | null;
  true_peak: number | null;
  measure: 'gated' | 'ungated';
  dialogue: boolean;
  resolve: boolean;
  official: boolean;
  verified: boolean;
  source: string;
}
/** `revision` binds the snapshot before a job is started; omitted for older clients. */
export interface AudioAnalyzeParams {
  timeline: string;
  targets: AnalysisTarget[];
  range?: { from: number; to: number };
  standard?: string;
  revision?: number;
  candidate?: import('./timeline/commands').Change[];
}

/** What `audio.analyze` found of a target. */
export interface AnalysisResult {
  target: AnalysisTarget;
  integrated: number | null;
  /** Ungated K-weighted cell mean; absent in older engines, null before one 10 ms cell. */
  k_weighted_mean?: number | null;
  /** A positive measured interval whose PCM peak is exactly zero; never inferred from gated nulls. */
  silence?: boolean;
  range: number | null;
  momentary_max: number | null;
  short_term_max: number | null;
  true_peak: number | null;
  sample_peak: number | null;
  seconds: number;
  verdict: LoudnessVerdict | null;
}
/** The gain that Normalize Audio Levels or Level Matcher found for a clip; `null` for one left as it is. */
export interface ClipGain { clip: string; gain_db: number | null; clamped: boolean; measured: number | null }
/** What `audio.analysis` tells of a job of `audio.analyze`, `audio.normalize` or `audio.level_match`. */
export interface FxReading { kind: 'dynamics' | 'ducker' | 'limiter' | 'de_esser' | 'noise_reduction' | 'stereo_width'; input_db?: number; output_db?: number; source_db?: number; reduction_db?: number; expander_db?: number; compressor_db?: number; limiter_db?: number; input_spectrum_db?: number[]; noise_spectrum_db?: number[]; scope?: number[] }
export interface FxMeters { timeline: string; playing: boolean; generation: number | null; sequence?: number; sample_rate: number | null; readings: { owner: SourceRef | {clip: string}; insert: string | null; slot: number | null; reading: FxReading }[] }
export interface LevelProfile { version: 1; level_db: number | null; basis: 'integrated' | 'mean' | null }
export interface CapturedLevel { source: { timeline: string; clip: string; revision: number }; profile: LevelProfile; seconds: number }
export type AudioAnalysis =
  | ({ job: string; state: 'done'; method: 'audio.level_profile' } & CapturedLevel)
  | { job: string; state: 'done'; method: 'audio.noise_learn'; target: SourceRef | {clip:string}; slot:number; profile: number[]; result: {applied: Applied | null; refused?: EngineFailure} }
  | { job: string; state: 'running'; done: number; total: number }
  | { job: string; state: 'done'; method: 'audio.analyze'; standard: string; level: number | null; results: AnalysisResult[]; candidate?: true }
  | {
    job: string; state: 'done'; method: 'audio.normalize'; level: string; target: number; mode: 'relative' | 'independent';
    measured: number | null; clips: ClipGain[]; applied: Applied | null; refused?: EngineFailure;
  }
  | {
    job: string; state: 'done'; method: 'audio.level_match'; reference?: { clip: string; measured: number | null }; profile?: LevelProfile;
    clips: ClipGain[]; applied: Applied | null; refused?: EngineFailure;
  }
  | { job: string; state: 'failed'; message: string }
  | { job: string; state: 'cancelled' };

/**
 * What became of one old project of the folder as the studio was opened: the timeline that it
 * became and what of it was left out, or why it could not be migrated (`error`).
 */
export interface MigrationReport {
  duck_pending?: boolean;
  duck_prompted?: boolean;
  existing?: boolean;
  /** The folder of the old project. */
  source: string;
  timeline?: string;
  dropped?: string[];
  warnings?: string[];
  error?: string;
}

/** How far an import of photos has come: albums made, photos added, videos added, or the photos put into their albums. */
export interface PhotoImportProgress {
  phase: 'scan' | 'albums' | 'photos' | 'videos' | 'order';
  done: number;
  total: number;
}

/** Why something was not imported, for the page to say in its language. */
export type PhotoOmission = 'icloud' | 'referenced' | 'missing' | 'unreadable' | 'not_still' | 'refused' | 'apple';

/**
 * What an import of photos did (`clavilux video import-photos`): the photos that it added, those
 * that the project had already, the videos added as media, the albums made, its steps to undo (a
 * batch each), and what it left out and noted, the first thousand of each with their counts.
 * `cancelled` where the page stopped it: what it did up to then stays, and a run again goes on.
 */
export type PhotoImported =
  | {
    photos: number;
    already: number;
    videos: number;
    albums: number;
    steps: number;
    left_out: { name: string; reason: string; kind: PhotoOmission }[];
    left_out_count: number;
    notes: string[];
    notes_count: number;
  }
  | { cancelled: true };

/** What `media.refresh` read again of each media item: what changed of each that changed, and why each that could not be read was not. */
export interface MediaRefreshed {
  revision: number;
  refreshed: { id: string; changed: { still?: boolean; width?: number; height?: number; rotation?: number; mirror?: boolean } }[];
  failed: { id: string; reason: string; message: string }[];
}

/** The methods of the engine that the page may call, and what each answers. */
export interface PageMethods {
  'audio.audition': { audition: number | null; playing: boolean; position: Time | null; error: string | null };
  'clips.copy': { revision: number; clipboard: import('./timeline/clipboard').ClipClipboard };
  'project.get': ProjectGot;
  'transaction.apply': Applied;
  'history.undo': Stepped;
  'history.redo': Stepped;
  'media.make_proxy': Record<string, never>;
  'media.refresh': MediaRefreshed;
  'timeline.duration': { frames: number };
  // What the Sync Bin of the Cut page shows (PROTOCOL.md, `timeline.sync_bin`): it names a timeline and a frame, and no file.
  'timeline.sync_bin': import('./cut/synced').SyncBin;
  'media.thumbnail': { width: number; height: number; png: string };
  'media.metadata': MediaMetadata;
  'media.waveform': { rate: number; channels: number; peaks: string; from?: number; to?: number } | { pending: true };
  'luts.list': LutLibrary;
  // The plugins that read camera raw, each as it can be used or why not (PROTOCOL.md, "Plugins"): it names no file of a project.
  'plugins.list': PluginsListed;
  // Camera raw (PROTOCOL.md, "Camera raw"): which media of the project is camera raw and whether its plugin is there, and what is
  // set of the developing of a clip with what its source lets be set.
  'raw.status': RawStatus;
  'raw.get': RawGot;
  // Whether the sidecars of camera raw are written beside their files as the settings of media change, and whether ProRes RAW is
  // read (PROTOCOL.md, "Camera raw"); an engine of before the switch of ProRes RAW answers no `prores_raw`.
  'raw.configure': { sidecars: boolean; prores_raw?: boolean };
  // Work done unasked and the room of the caches of the project (PROTOCOL.md, "Render cache"): the page tells the engine whether
  // the user is there, pauses that work, and shows and cleans what the caches hold.
  'app.presence': BackgroundState;
  'background.pause': BackgroundState;
  'cache.status': CacheStatus;
  'cache.budget': CacheStatus;
  'cache.clean': CacheStatus & { deleted: number; bytes: number };
  // The bands of the render cache under the ruler, and a render of the cache asked for (PROTOCOL.md, "Render cache"): clips by
  // their ids and frames of the timeline, and no file.
  'cache.bands': CacheBands | null;
  'cache.render': CacheJob;
  'cache.cancel': CacheJob;
  // A multicam clip made of media of the project, named by their ids (PROTOCOL.md, "Making a multicam clip"): it names no file.
  'multicam.create': MulticamCreated | SyncStarted;
  // The Multicam Viewer: the angles of the multicam clip under the playhead of the timeline monitor, drawn in the view of the source monitor.
  'multicam.viewer': { monitor: 'timeline'; multicam: MulticamGrid | null };
  // Auto Align Clips and Auto Sync Audio, by ids; by sound each is a job, which `sync.cancel` stops before anything is made.
  'timeline.auto_align': ClipsAligned | SyncStarted;
  'media.auto_sync_audio': AudioSynced | SyncStarted;
  'sync.cancel': Record<string, never>;
  'view.display': ViewDisplay;
  'view.viewport': ViewViewport & Partial<{ instance: number; geometry: ViewGeometry; buttons: ViewPointer['buttons'] }>;
  'render.cancel': Record<string, never>;
  // What an export of PQ would say of the light of one frame and of its HDR Vivid metadata, drawn off screen (PROTOCOL.md, "The preview
  // of HDR Vivid"): it names a timeline and a frame, and no file.
  'render.hdr.preview': HdrPreview;
  // The render queue of the project, and the render presets (PROTOCOL.md, "The render queue" and "Render presets"). Jobs are added
  // and changed, and files of presets read and written, by the main process, which names the files (see the mirror's test).
  'render.queue.list': import('./render/queue').RenderQueue;
  'render.queue.remove': { removed: string[] };
  'render.queue.reorder': Record<string, never>;
  'render.queue.clear': { removed: string[] };
  'render.queue.start': { started: string[]; serial: number };
  'render.queue.stop': { stopped: string | null };
  'render.queue.retry': { jobs: import('./render/queue').RenderJob[] };
  'render.presets.list': { presets: import('./render/queue').RenderPreset[]; unusable: import('./render/queue').UnusableRenderPreset[] };
  'render.presets.get': import('./render/queue').RenderPreset;
  'render.presets.save': import('./render/queue').RenderPreset;
  'render.presets.rename': import('./render/queue').RenderPreset;
  'render.presets.remove': { removed: string };
  'render.presets.apply': import('./render/queue').RenderPresetApplied;
  'transport.load': TransportState;
  'transport.play': Record<string, never>;
  'transport.pause': Record<string, never>;
  'transport.seek': Record<string, never>;
  'transport.step': Record<string, never>;
  'transport.state': TransportState;
  'transport.proxies': Record<string, never>;
  'transport.scrub_audio': Record<string, never>;
  'transport.loop': Record<string, never>;
  'transport.play_range': Record<string, never>;
  'view.place': Record<string, never>;
  'view.show': Record<string, never>;
  'scopes.statistics': ScopeStatistics;
  'scopes.subscribe': ScopeAnswer;
  'scopes.set': ScopeAnswer;
  'scopes.unsubscribe': Record<string, never>;
  'view.sample': ViewSample;
  'view.pointer': { monitor: Monitor; on: boolean; cursor: PointerCursor | null };
  /** On macOS: what the pointer did over the view, as the page saw it; whether the view takes the pointer, and how many were told. */
  'view.input': { monitor: Monitor; taken: boolean; told: number };
  'view.overlay': { monitor: 'timeline'; lines: number; dots: number; shade?: true };
  'window.bind': { binding: number; sequence: number };
  'window.input': WindowState;
  'window.unbind': { binding: number; phase: 'ended' };
  'track.start': TrackStarted;
  'track.stop': Record<string, never>;
  'track.edit': { revision: number };
  // The analysis of the stabilizer of a clip of the Edit and Cut pages (PROTOCOL.md, "The stabilizer").
  'track.stabilize': StabilizeStarted;
  // The meters, the loudness and the analyses of sound (PROTOCOL.md, "Meters, loudness and the analysis of sound").
  'audio.standards': { standards: AudioStandard[] };
  'audio.meters': Meters;
  'audio.fx_meters': FxMeters;
  'audio.soft_clip_curve': { revision: number; inputs: number[]; outputs: number[] };
  'audio.noise_learn': { job: string };
  'audio.eq_response': { revision: number; sample_rate: number; frequencies: number[]; gain_db: number[] };
  'audio.dynamics_curve': { revision: number; inputs_db: number[]; outputs_db: number[] };
  'audio.loudness': LoudnessReading;
  'audio.monitor': MonitorOutput;
  'audio.analyze': { job: string };
  'audio.normalize': { job: string };
  'audio.level_match': { job: string };
  'audio.level_profile': { job: string };
  'audio.cancel': Record<string, never>;
  // The Gallery and the comparisons of the viewer (PROTOCOL.md, "The Gallery", "Comparisons in the viewer").
  'viewer.wipe': Compared;
  'viewer.split': Compared;
  'still.grab': Still;
  'still.get': StillWhole;
  'still.apply': Applied;
  'still.label': { id: string; label: string };
  'still.delete': { deleted: string[] };
  'still.restore': { restored: Record<string, string> };
  'still.move': { moved: Record<string, string> };
  'still.copy': { copied: Record<string, string> };
  'gallery.list': { power_error?: string; albums: GalleryAlbum[]; memories?: GalleryAlbum | null };
  'gallery.thumbnail': { width: number; height: number; png: string };
  'gallery.album.create': { id: string; name: string; kind: AlbumKind };
  'gallery.album.rename': { id: string; name: string };
  'gallery.album.delete': { deleted: string[] };
  'grade.append_node': Applied;
  'viewer.highlight': ViewerHighlight;
  'viewer.bypass': { monitor: 'timeline'; on: boolean };
  'timeline.thumbnail': { provisional?: boolean; transfer?: 'pq' | 'hlg'; width: number; height: number; png: string; frame: number };
  // Window presets, this user's and shared by every project (PROTOCOL.md, "Window presets").
  'window_presets.list': { presets: WindowPreset[] };
  'window_presets.save': WindowPreset;
  'window_presets.update': WindowPreset;
  'window_presets.delete': { deleted: string };
  'window_presets.apply': Applied;
  'audio_presets.list': { presets: AudioPreset[] };
  'audio_presets.save': AudioPreset;
  'audio_presets.update': AudioPreset;
  'audio_presets.delete': { deleted: string };
  // The LUT browser's thumbnails and Live Preview, and the Color Viewer LUT on the Color page alone (PROTOCOL.md, "Previews of LUTs").
  'luts.preview': { previews: LutPreview[] };
  // Photos drawn: shown on the timeline monitor in place of its timeline, and their thumbnails (PROTOCOL.md, "Drawing photos").
  'viewer.photo': ViewerPhoto;
  'photo.thumbnail': { thumbnails: PhotoThumbnail[] };
  // What the file of a photo says of its lens and the profiles that correct it (PROTOCOL.md, "Lens corrections").
  'photo.lens': PhotoLensInfo;
  // Presets of the Photo page, this user's and the studio's, and thumbnails of a photo with them (PROTOCOL.md, "Presets of the Photo page").
  'photo_presets.list': { presets: PhotoPreset[]; problem?: string };
  'photo_presets.save': PhotoPreset;
  'photo_presets.duplicate': PhotoPreset;
  'photo_presets.rename': PhotoPreset;
  'photo_presets.delete': { deleted: string };
  'photo_presets.apply': Applied;
  'photo.preset_thumbnails': { thumbnails: PresetThumbnail[] };
  'viewer.preview': { monitor: 'timeline'; preview: LivePreview | null };
  'viewer.lut': { monitor: 'timeline'; on: boolean };
  // The Fusion view of the timeline monitor: the node of a composition that is viewed (PROTOCOL.md, "The Fusion view").
  'viewer.fusion': { monitor: 'timeline'; fusion: FusionView | null };
  // The recording of automation of the timeline monitor (PROTOCOL.md, "Recording automation").
  'automation.playback': { on: boolean };
  'automation.parameters': { revision: number; of: LanesOf; parameters: AutomationParameter[] };
  'automation.record': AutomationRecording;
  'automation.touch': Record<string, never>;
  'automation.punch': { lanes: number; settings: AutomationSetting[] };
  'automation.punch_out': { lanes: number };
  'automation.all_read': { read: boolean };
  'automation.join': { lanes: number; at: Time | null };
  'automation.fill': { lanes: number };
  'automation.copy': { lanes: { of: LanesOf; path: string; points?: LanePoint[]; value?: number }[] };
  // The tools of the Photo page, bound by this connection on the photo that the timeline monitor shows; the selections and empty
  // sets of a photo, its jobs, its analysis and the thumbnails of its layers (PROTOCOL.md, "Tools on photos", "Selections of
  // photos", "Jobs on photos", "Beauty of photos", "Layers of photos"): photos, layers, sets and jobs by their ids, and no file.
  'photo.tool': import('./photoEngine').PhotoToolBound;
  'photo.tool.set': Record<string, never>;
  'photo.tool.action': { phase: import('./photoEngine').ToolPhase };
  'photo.select.preview': { png: string; width: number; height: number };
  'photo.select': import('./photoEngine').PhotoSelected;
  'photo.selection.copy': import('./photoEngine').PhotoSelectionCopied;
  'photo.empty': import('./photoEngine').PhotoEmptySet;
  'photo.job': import('./photoEngine').PhotoJobAsked;
  'photo.job.cancel': Record<string, never>;
  'photo.analysis': import('./photoEngine').PhotoAnalysis;
  'photo.layer_thumbnails': import('./photoEngine').LayerThumbnails;
  // The runtime of inference and the AI models (PROTOCOL.md, "Inference"): what is installed and loaded, the device wanted, a model
  // removed, or checked once the main process has put a download in place. A model of a file chosen in the dialog of the system is
  // imported by the main process alone (`ai.import`).
  'ai.import.cancel': Record<string, unknown>;
  'ai.models': import('./photoEngine').AiModels;
  'ai.configure': import('./photoEngine').AiConfigured;
  'ai.remove': import('./photoEngine').AiModelStood;
  'ai.verify': import('./photoEngine').AiModelStood;
  // The AI features of video (PROTOCOL.md, "Video AI"): its jobs and the cache of AI, transcripts, subtitles, scene cuts, people,
  // smart bins, beats, the noise that UltraNR is set by, faces and the Dialogue Matcher. Media, timelines, clips, tracks and jobs by
  // their ids, and no file: the text of a file is read and written by the shell (`chooseTextFile`, `saveTextFile`).
  'video.job': import('./videoAiEngine').VideoJobAsked;
  'video.job.cancel': Record<string, never>;
  'video.jobs': import('./videoAiEngine').VideoJobsListed;
  'video.cache': import('./videoAiEngine').VideoCacheState;
  'video.cache.clear': import('./videoAiEngine').VideoCacheCleared;
  'video.series': import('./videoAiEngine').VideoSeries;
  'media.transcript': import('./videoAiEngine').MediaTranscript;
  'transcript.edit': import('./videoAiEngine').TranscriptWritten;
  'transcript.export': import('./videoAiEngine').TextWritten;
  'transcript.import': import('./videoAiEngine').TranscriptWritten;
  'timeline.transcript': import('./videoAiEngine').TimelineTranscript;
  'timeline.text_edit': import('./videoAiEngine').TimelineTextEdited;
  'subtitles.import': import('./videoAiEngine').SubtitlesImported;
  'subtitles.export': import('./videoAiEngine').TextWritten;
  'scene.probabilities': import('./videoAiEngine').SceneProbabilities;
  'scene.add_to_pool': import('./videoAiEngine').SceneAdded;
  'people.list': import('./videoAiEngine').PeopleListed;
  'people.face': import('./videoAiEngine').PeopleFace;
  'people.assign': import('./videoAiEngine').PeopleAssigned;
  'people.reset': { revision: number };
  'smart_bins.members': import('./videoAiEngine').SmartBinsMembers;
  'media.beats': import('./videoAiEngine').MediaBeats;
  'video.nr_analyze': import('./videoAiEngine').NrAnalyzed;
  'face.detect': import('./videoAiEngine').FacesDetected;
  'timeline.import.cancel': unknown;
  'still.import.cancel': { cancelled: boolean };
  'sound.measure.cancel': unknown;
  'render.hdr.preview.cancel': unknown;
  'sound.dialogue_profile': import('./videoAiEngine').DialogueProfiled;
  'sound.match_dialogue': import('./videoAiEngine').DialogueMatched;
}
export type PageMethod = keyof PageMethods;

/**
 * What the engine tells, by the method of each notification, and its params (PROTOCOL.md,
 * "Notifications"). Some are told only to the connection that asked for them.
 */
export interface EngineNotifications {
  'media.import.progress': { current: number; total: number; path: string };
  'view.status': { monitor: Monitor; instance: number; kind: 'failed' | 'stalled' | 'recovered'; message: string | null };
  'media.sidecarsKept': { revision: number; by: string; sidecars_kept: string[] };
  'timeline.import.progress': { done: number; total: number };
  'still.import.progress': { done: number; total: number };
  'project.changed': ProjectChanged;
  'engine.error': EngineErrorNotice;
  'engine.saved': Record<string, never>;
  'transport.state': TransportState;
  'engine.yielding': { to: 'desktop' };
  'media.proxy': ProxyEvent;
  /** Which frames of the timeline loaded are cached, and which the render cache wants: told whole when they change. */
  'cache.changed': CacheBands;
  /** How far a render of the cache asked for is. */
  'cache.progress': CacheJob;
  /** The waveform of media, or of one of its streams, is made (or the chunk of its bins `from`–`to`): ask for it again. */
  'media.waveform': { media: string; stream?: number; mix?: ChannelSource[]; remix?: number; from?: number; to?: number };
  'render.progress': RenderProgress;
  /** The render queue, each time its table or whether it runs changes: the one of the greatest serial is kept. */
  'render.queue.changed': import('./render/queue').RenderQueue;
  /** What the export of a job of the queue tells: never told as `render.progress` too. */
  'render.queue.progress': import('./render/queue').RenderQueueProgress;
  /** The render presets of this user were changed: list them again. */
  'render.presets.changed': Record<string, never>;
  'scopes.frame': ScopeFrame;
  'gallery.changed': Record<string, never>;
  'window_presets.changed': Record<string, never>;
  'audio_presets.changed': Record<string, never>;
  /** The presets of the Photo page of this user were changed: list them again. */
  'photo_presets.changed': Record<string, never>;
  'view.pointer': ViewPointer;
  /** On macOS, to the connection that the pointer is told to: the view takes it for it, with that cursor, or no longer does. */
  'view.pointer_taken': ViewPointerTaken;
  'window.state': WindowState;
  'window.unbound': WindowUnbound;
  'window.points': WindowPointsDropped;
  'track.progress': TrackProgress;
  'track.state': TrackEnded;
  'automation.written': AutomationWritten;
  'audio.analysis': AudioAnalysis;
  'sync.analysis': SyncAnalysis;
  /** The tool that this connection bound on a photo: its phase, why it was refused or let go, and the job that it started. */
  'photo.tool.state': import('./photoEngine').PhotoToolState;
  /** How far a job on a photo that this connection asked for has come, and how it ended. */
  'photo.job.progress': import('./photoEngine').PhotoJobProgress;
  'photo.job.finished': import('./photoEngine').PhotoJobFinished;
  /** What is installed of the runtime of inference and of the AI models changed: ask `ai.models` again. */
  'ai.import.progress': { model: string; done: number; total: number };
  'ai.changed': import('./photoEngine').AiChanged;
  /** How far a video job of the project has come, whoever asked it (told to every connection), and how it ended. */
  'video.job.progress': import('./videoAiEngine').VideoJobProgress;
  'video.job.finished': import('./videoAiEngine').VideoJobFinished;
}
export type EngineNotification = keyof EngineNotifications;

/**
 * Whether automation is recorded as the timeline plays (`automation.record`), its Glide Time in
 * ms (Snap's return and Return's), how many lanes Preview keeps to be punched in, and whether All
 * Read is on (T16b: touches heard, not written).
 */
export interface AutomationParameter { path: string; kind: 'continuous' | 'switch'; scale: 'linear' | 'log'; value: number; min: number; max: number; display_min?: number; display_max?: number }
export interface AutomationRecording { on: boolean; glide_ms: number; pending: number; read: boolean }
/**
 * The notification `automation.written`: a pass of the recording of automation, or a Punch In,
 * written (`revision`, null where nothing was), and the lanes that could not be (PROTOCOL.md,
 * "Recording automation").
 */
export interface AutomationWritten {
  timeline: string;
  punch: boolean;
  lanes: number;
  revision: number | null;
  failed: (({ track: string } | { bus: string } | { vca: string } | Record<string, never>) & { path?: string; reason: string })[];
}
/**
 * The params of `automation.touch`: a control of the mix touched (`touching: true`), moved, or let
 * go, in the units of its setting (a fader's dB; under Trim, the dB it moves its lane by).
 */
export type AutomationTouch = { timeline: string; path: string; value: number; touching: boolean } &
  ({ track: string } | { bus: string } | { vca: string });

/**
 * A window preset (RM20 pp. 3198–3199): the windows of a node as they were on the frame of the
 * playhead, every parameter fixed, kept in this user's library apart from every project.
 */
export interface WindowPreset { id: string; name: string; windows: PowerWindow[] }
export type AudioPresetPayload = { kind: 'eq'; settings: Equalizer } | { kind: 'clip_eq'; settings: Equalizer } | { kind: 'dynamics'; settings: Dynamics } | { kind: 'effect'; settings: Effect };
export interface AudioPreset { id: string; name: string; payload: AudioPresetPayload }

/**
 * An album of the project's gallery, or of the PowerGrades that every project shares (p. 3266), or
 * the project's one album of the memories A–H (pp. 3271–3272), which `gallery.list` gives apart.
 */
export type AlbumKind = 'stills' | 'powergrade' | 'memories';
/** Which grade of its clip a still holds: the Node Editor's mode when it was grabbed (p. 3306). */
export type StillLevel = 'clip' | 'pre_clip' | 'post_clip';
/** Apply Grades Using (pp. 3264, 3287): how the keys of a still's grade are put on a clip. */
export type KeyframesUsing = 'none' | 'source_timecode' | 'start_frame';

/**
 * A still of the Gallery as `gallery.list` gives it (PROTOCOL.md, "What a still holds"): its
 * number Track.Shot.Version (`name`), its label, and where it came from, without its grades.
 */
export interface Still {
  unreadable?: boolean;
  message?: string;
  id: string;
  album: string;
  name: string;
  label: string;
  /** When it was grabbed or imported, RFC 3339 in UTC. */
  created: string;
  image: { file: string; format: 'png' | 'exr'; width: number; height: number };
  level: StillLevel;
  /** Whether it holds a clip grade and a timeline grade. */
  grades: { clip: boolean; timeline: boolean };
  source: StillSource | null;
  /** Of an imported still, the path it was taken from. */
  imported?: string;
}
/**
 * Where a still came from (Still Properties, p. 3258); null of an imported picture. A still of a photo (`still.grab` with
 * `photo`) has no timeline, frame or clip, and names the photo, the place of its version and the version's name.
 */
export interface StillSource {
  timeline: { id: string; name: string; rate: Rate } | null;
  frame: number | null;
  record_timecode: string | null;
  photo?: { id: string; version: number; name: string } | null;
  clip?: { id: string } | null;
  media?: { id: string; name?: string } | null;
  group?: string | null;
  track?: number | null;
  shot?: number | null;
  source_frame?: number | null;
  source_timecode?: string | null;
}
/** A still as `still.get` gives it: with its grades, as they are and frozen, and the colour of the project then. */
export interface StillWhole extends Omit<Still, 'grades' | 'source'> {
  grades: { clip: Grade | null; timeline: Grade | null };
  frozen: { clip: Grade | null; timeline: Grade | null };
  source: (StillSource & { clip?: (Omit<Clip, 'grade'> & { name?: string }) | null; media?: Media | null }) | null;
}
/** An album, with its stills in the order of their ids (Sort Stills › Still ID, p. 3263). */
export interface GalleryAlbum { id: string; name: string; kind: AlbumKind; stills: Still[] }
/** What `still.import` answers: the stills added. The shell asks for the files in the dialog of the system. */
export interface StillsImported { added: Still[]; cancelled?: boolean }
/** What `still.export` answers: the files written for each still. The shell asks for the place in Save As. */
export interface StillsExported { written: { image: string; json: string }[] }
/** What `grade.export_lut` answers (Generate LUT): where the cube is, its name in the library where it lies there, and the nodes baked and left out. */
export interface LutExported { path: string; name: string | null; size: number; nodes: string[]; ignored: { node: string; why: string }[] }
/** What `photo_presets.import` kept of a file of presets chosen in the dialog: each a new preset of the user's. */
export interface PresetsImported { imported: PhotoPreset[] }
/** Where `photo_presets.export` wrote the presets named, and how many. */
export interface PresetsExported { path: string; presets: number }

/** The styles of a wipe that the engine draws (p. 3000); Alpha is not done. */
export type WipeStyle = 'horizontal' | 'vertical' | 'diagonal' | 'mix' | 'difference' | 'box' | 'venetian_blind' | 'checkerboard';
/**
 * What the viewer compares its frame with (PROTOCOL.md, "Comparisons in the viewer"): a still of
 * the Gallery by its id (the page names no file), the timeline at a frame or a clip, the clip
 * `steps` (1–7, 1 where left out) before or after the current one following the playhead, or (of a
 * split screen) the frame shown or a black cell.
 */
export type ViewerReference =
  | { kind: 'still'; still: string }
  | { kind: 'frame'; frame: number }
  | { kind: 'clip'; clip: string; frame?: number }
  | { kind: 'neighbour'; side: 'previous' | 'next'; steps?: number; current?: string }
  | { kind: 'current' }
  | { kind: 'black' };
/** A reference as the engine answers it: of the timeline, with the frame it shows now (`at`). */
export type ComparedReference = ViewerReference & { at?: number | null; path?: string };
/** The whole of a wipe: every setting is sent each time, what is left out taking its default. */
export interface WipeSettings {
  style: WipeStyle;
  position: number;
  angle: number;
  invert: boolean;
  softness?: number;
  border?: number;
  border_color?: [number, number, number];
  gain?: number;
}
/** What `viewer.wipe` and `viewer.split` answer: what the viewer compares now. */
export type Compared =
  | { mode: 'off' }
  | { mode: 'wipe'; wipe: WipeSettings & { on: boolean; reference: ComparedReference } }
  | { mode: 'split'; split: { on: boolean; items: ComparedReference[]; selected?: number; outline: boolean } };

/**
 * The graticule of a scope (PROTOCOL.md, "Scopes"): its lines and labels in pixels of its picture
 * from the top left corner, a label written from `at`, its left at the middle of its height.
 */
export interface ScopeGraticule {
  width: number; height: number;
  lines: { from: [number, number]; to: [number, number]; colour: [number, number, number] }[];
  labels: { at: [number, number]; text: string; colour: [number, number, number] }[];
}
/** What `scopes.subscribe` and `scopes.set` answer: the scope, the size of its pictures, its graticule and its settings whole. */
export interface ScopeAnswer {
  scope_id: string;
  size: { width: number; height: number };
  graticule: ScopeGraticule;
  settings: Record<string, unknown>;
}
/** A picture of a scope, `scopes.frame`: RGBA of 8 bits by rows from the top, as base64. */
export interface ScopeFrame {
  scope_id: string; view: Monitor; frame: number; width: number; height: number; rgba: string | null;
  graticule?: ScopeAnswer['graticule']; error?: string;
}

/**
 * The gesture that a transaction is part of (`transaction.apply` with `gesture`): a control
 * dragged, sent as it goes. The engine applies and draws each, keeps them all as one step to undo,
 * and takes a `revision` of any since the gesture began; `end` on the last ends it (PROTOCOL.md,
 * "Gestures").
 */
export interface TransactionGesture { id: string; end?: boolean }

/** Where at a node of a grade a picture is taken: what goes into it, what comes out, or its key (as Highlight BW shows it). */
export type NodePlace = 'input' | 'output' | 'key';

/**
 * What `view.sample` is asked: a point of the picture that a monitor shows (`monitor`), or of a
 * frame of a timeline drawn off screen (`timeline` and `frame`), in pixels of the frame from its
 * top left corner (as `view.pointer` tells them), the mean of a square of `size` pixels about it
 * (odd, 1 to 31); and, with `grade` and `node`, the colour that goes into the node there and
 * comes out of it.
 */
export interface ViewSampleParams {
  monitor?: Monitor;
  timeline?: string;
  frame?: number;
  x: number;
  y: number;
  size?: number;
  grade?: Target;
  node?: string;
  /** For a grade of a group: the clip whose picture is taken, rather than the one on top. */
  clip?: string;
  /**
   * A photo, sampled in its own pixels, drawn apart (PROTOCOL.md, "Drawing photos"); a photo is
   * sampled so too where `grade` is a photo's, or where the timeline monitor shows one.
   */
  photo?: string;
}

/** The answer to `view.sample`: R'G'B' of the frame as it is shown, and of the node's input and output. */
export interface ViewSample {
  monitor?: Monitor;
  timeline?: string;
  /** The photo sampled, in its pixels: `width` and `height` are then its size. */
  photo?: string;
  frame: number | null;
  x: number;
  y: number;
  size: number;
  width: number;
  height: number;
  region: { x: number; y: number; width: number; height: number };
  rgb: [number, number, number];
  /** `key`: the node's key there, 0…1, as Highlight BW shows it. */
  node?: { grade: Target; node: string; input: [number, number, number]; output: [number, number, number]; key: number };
}

/** The cursor that a view that takes the pointer shows: `none` hides the system's, where a tool of the engine draws its own ring. */
export type PointerCursor = 'arrow' | 'crosshair' | 'move' | 'resize_ew' | 'resize_ns' | 'none';
const POINTER_CURSORS: readonly PointerCursor[] = ['arrow', 'crosshair', 'move', 'resize_ew', 'resize_ns', 'none'];

/**
 * The notification `view.pointer_taken`, on macOS only: the view of the monitor takes the pointer
 * for this connection (`on`), showing `cursor`, or no longer does. While it does, the page tells
 * it what the pointer does over the viewer (`view.input`), as no event of the system reaches it.
 */
export interface ViewPointerTaken {
  monitor: Monitor;
  on: boolean;
  cursor: PointerCursor | null;
}

/** A button of the mouse, as the engine names it. */
export type PointerButton = 'left' | 'right' | 'middle';

/**
 * What the pointer did over the view, as the page tells it on macOS (`view.input`): `x` and `y`
 * are whole device pixels of the view from its top left corner; `delta` is in units of 120 a
 * detent; `clicks` is 2 for the press that makes a double click.
 */
export interface ViewInputEvent {
  kind: 'down' | 'move' | 'leave' | 'wheel' | 'up' | 'cancel';
  button?: PointerButton;
  buttons: PointerButton[];
  x: number;
  y: number;
  delta?: number;
  clicks?: number;
  shift: boolean;
  ctrl: boolean;
  alt: boolean;
  pen?: { pressure: number; tilt: [number, number]; eraser: boolean; barrel: boolean };
}

/**
 * The notification `view.pointer`: what the pointer did on a view that takes it (`view.pointer`
 * with `on`), for a tool of the page used on the picture. `x` and `y` are pixels of the frame
 * shown (of the timeline, for the timeline monitor), null where none is drawn; a drag that goes
 * beyond the picture goes on, `inside` false.
 */
export type ViewerTool = 'none' | 'qualifier' | 'window' | 'image_wipe';
/** A Linear corner or Polygon point dragged by a control: the left key frame of each coordinate. */
/** A point's left keys: its position, and for a Curve its Bezier handles (`in_*`, `out_*`). */
export interface WindowPointKeys {
  point: number; x?: number | null; y?: number | null;
  in_x?: number | null; in_y?: number | null; out_x?: number | null; out_y?: number | null;
}
/**
 * The left keys a captured control edits (PROTOCOL.md). `edge` names the Linear side whose Soft 1–4
 * is `softness`; `inserted` is a Polygon or Curve point added by this capture, whose keys are in `points`;
 * `inside`/`outside` are a Curve's softness dragged on screen.
 */
export interface WindowKeys {
  size?: number | null; aspect?: number | null; pan?: number | null; tilt?: number | null; rotate?: number | null; softness?: number | null;
  edge?: number; points?: WindowPointKeys[]; inserted?: number; inside?: number | null; outside?: number | null;
  clock: 'source' | 'clip' | 'timeline'; frame: number;
}
/** Why a whole-animation Polygon or Curve point insertion or deletion was refused; nothing changed. */
export type WindowTopology =
  | { why: 'maximum'; most: number } | { why: 'minimum'; least: number; shape?: 'polygon' | 'curve' } | { why: 'unsupported' }
  | { why: 'jump' | 'timing' | 'overshoot' | 'range' | 'encoding'; axis: 'x' | 'y'; points: number[];
    frames: [number, number] | null; clock: 'source' | 'clip' | 'timeline' };
/** The answer of `window.input` with `kind: "delete"` (a native middle-button tap). */
export interface WindowDeleted { binding: number; phase: 'deleted'; selected: string; point: number; revision: number }
export interface WindowState {
  binding: number; capture: number; sequence: number; phase: 'arming' | 'armed' | 'refused' | 'ended';
  reason: string | null; selected: string; event: number; revision: number; keys: WindowKeys;
  /** The selected Curve's Shift-selected anchors (0-based) as this state is sent; empty for other shapes. */
  selected_points: number[];
}
/** The answer of `window.input` with `kind: "delete_points"` (Backspace on a Curve's selected points). */
export interface WindowPointsDeleted { binding: number; phase: 'deleted'; selected: string; points: number[]; revision: number }
/** The answer of `window.input` with `kind: "clear_points"` (Esc): how many points it deselected. */
export interface WindowPointsCleared { binding: number; phase: 'cleared'; cleared: number }
export interface WindowUnbound { binding: number; sequence: number; revision: number; reason: 'project_changed' }
/** `window.points`: a project change (undo, redo, another client's edit) dropped the selected Curve's point selection. */
export interface WindowPointsDropped { binding: number; sequence: number; revision: number; selected_points: [] }
export interface WindowSelection {
  monitor: 'timeline'; revision: number; timeline: string; target: Target; clip?: string;
  node: string; selected: string | null; visible: boolean; outline: boolean; tool: ViewerTool;
}
export interface ViewPointer {
  /** Native event evidence retained by the server; clients never synthesize coordinates for Window. */
  event?: number;
  monitor: Monitor;
  /** Engine-local native attachment identity; old queued events keep their old instance. */
  instance?: number;
  /** Successful native presentation copied with the pointer coordinates. */
  presentation?: {
    serial: number;
    tag: number | null;
    map: { surface: [number, number]; picture: [number, number]; dest: [number, number, number, number] } | null;
  } | null;
  /** Present only when this instance/tag resolves to a retained timeline frame. */
  snapshot?: {
    revision: number;
    timeline: string;
    frame: number;
    canvas: [number, number];
    ready: boolean;
    editable: boolean;
    comparison: 'off' | 'wipe' | 'split';
    window?: { binding: number; selected: string | null } | null;
  } | null;
  kind: 'down' | 'move' | 'leave' | 'up' | 'cancel' | 'wheel';
  /** Raw signed wheel units (120 per detent), including high precision +/-30 input. */
  delta?: number;
  /** Native double-click is the second down; no renderer timer synthesizes it. */
  clicks?: number;
  middle_moved?: boolean;
  button: 'left' | 'right' | 'middle' | null;
  buttons: ('left' | 'right' | 'middle')[];
  x: number | null;
  y: number | null;
  inside: boolean;
  window: { x: number; y: number };
  shift: boolean;
  ctrl: boolean;
  alt: boolean;
  /**
   * A pen's (or a touch's, of pressure 1) where one points: its pressure 0..1, its tilt in degrees, whether its eraser end is used and
   * its barrel button held. None of a mouse; left out by an engine of before pens.
   */
  pen?: { pressure: number; tilt: [x: number, y: number]; eraser: boolean; barrel: boolean } | null;
}

/** What a dot of an overlay marks, which says how the view draws it: a place at one frame, a key, the key being dragged, the place at the playhead. */
export type OverlayDot = 'tick' | 'key' | 'active' | 'current';
/** A place on the picture of the timeline monitor, in its pixels from its top left corner, a pixel's centre at `.5`, as `view.pointer` tells the pointer. */
export type OverlayPoint = [x: number, y: number];
/**
 * What `view.overlay` has the view of the timeline monitor draw over its picture: lines, each through
 * its points in order, and dots of a kind, the last on top. The page says what is where and the engine
 * how it looks. It is drawn over a picture of `canvas` pixels and over no other.
 */
export interface ViewOverlay {
  canvas: [width: number, height: number];
  lines: OverlayPoint[][];
  dots: { kind: OverlayDot; at: OverlayPoint[] }[];
  /** A rectangle of the picture, left, top, width and height, outside which the picture is darkened (the crop box). */
  shade?: [x: number, y: number, width: number, height: number] | null;
}

/** Whether the view of a monitor takes the pointer, where an event of the engine tells it, with the session that it is of. */
export function viewPointerTakenOf(event: EngineEvent): (ViewPointerTaken & { session: number }) | null {
  if (event.kind !== 'notification' || event.method !== 'view.pointer_taken' || event.params === null || typeof event.params !== 'object') return null;
  const told = event.params as Partial<ViewPointerTaken>;
  if ((told.monitor !== 'source' && told.monitor !== 'timeline') || typeof told.on !== 'boolean') return null;
  // A cursor that the page does not know is shown as the arrow.
  const cursor = POINTER_CURSORS.find(known => known === told.cursor) ?? 'arrow';
  return { monitor: told.monitor, on: told.on, cursor: told.on ? cursor : null, session: event.session };
}

/** The pointer on a view, where an event of the engine tells it. */
export function viewPointerOf(event: EngineEvent): ViewPointer | null {
  return event.kind === 'notification' && event.method === 'view.pointer' && event.params !== null && typeof event.params === 'object'
    ? event.params as ViewPointer : null;
}

/** What `scopes.statistics` is asked, besides `bins`: the frame a monitor shows, or a frame of a timeline drawn off screen; and, with `grade` and `node`, the picture at the node. */
export interface ScopeStatisticsParams {
  view?: Monitor;
  timeline?: string;
  frame?: number;
  bins?: number;
  grade?: Target;
  node?: string;
  at?: NodePlace;
  clip?: string;
  /** A photo, measured whole, drawn apart; as it is where `grade` is a photo's or the timeline monitor shows one. */
  photo?: string;
}

/** A channel's figures in `scopes.statistics`: its least, greatest and mean signal (0 to 1, or beyond). */
export interface ChannelFigures { min: number; max: number; mean: number }
/** The figures of the frame that a monitor shows now (PROTOCOL.md, "Scopes"): the Primaries palette's Auto Color reads them. */
export interface ScopeStatistics {
  /** The monitor measured; left out for a frame of a timeline drawn off screen. */
  view?: Monitor; frame: number; width: number; height: number; samples: number;
  /** The timeline of the frame, where it was named or measured at a node. */
  timeline?: string;
  /** The photo measured, where one was. */
  photo?: string;
  /** The node at which the picture was taken. */
  node?: { grade: Target; node: string; at: NodePlace };
  red: ChannelFigures; green: ChannelFigures; blue: ChannelFigures; luma: ChannelFigures;
  chroma: { centroid: [number, number]; spread: [number, number]; radius: number; saturation: number; hue: number };
  /** The signal below which 1%, 50% and 99% of the pixels are. */
  percentiles: Record<'red' | 'green' | 'blue' | 'luma', { '1': number; '50': number; '99': number }>;
  histogram: { bins: number; red: number[]; green: number[]; blue: number[]; luma: number[] };
}

/** Where the viewer lies: device pixels of the screen, from the top left corner of the client area. */
export interface ViewRect {
  scale?: number;
  x: number;
  y: number;
  width: number;
  height: number;
}

/** What the shell answers when a project is opened in the studio. */
export interface EngineOpened {
  /** The number of this engine's session; every event of it carries it. */
  session: number;
  /** The directory of the project of the studio. */
  project: string;
  /** Whether this application started the engine, or reached one that had the project open. */
  owned: boolean;
  pid: number;
  revision: number;
}

/** What the shell tells the page of the engine, in the order it happened. */
export type EngineEvent =
  | ({ kind: 'opened' } & EngineOpened)
  | { kind: 'notification'; session: number; method: string; params: unknown }
  | { kind: 'exited'; session: number; expected: boolean; code: number | null; signal: string | null }
  | { kind: 'error'; session: number; message: string; code?: number | null; data?: unknown }
  | { kind: 'attached'; session: number; monitor: Monitor; adapter: string | null; backend: string | null }
  | { kind: 'unsupported'; session: number; monitor: Monitor; reason: 'unsupported' | 'headless'; message: string }
  /** A headless engine (an agent's) had the project, and was asked to yield it; `opened` follows. */
  | { kind: 'taking-over'; session: number; pid: number | null }
  /**
   * The old projects of the folder were looked at once the engine was open: those that became
   * timelines and those that could not, or why none could be looked at (`error`). Told only where
   * there was something to say.
   */
  | { kind: 'migrated'; session: number; migrations: MigrationReport[]; error: string | null }
  /** How far an import of photos into the project has come, as it is said (see `importAppleLibrary`). */
  | ({ kind: 'photo-import'; session: number } & PhotoImportProgress)
  /**
   * The pixels of the screen that the viewer covers changed (the page was zoomed): the page
   * measures the viewer again and says where it is. Told with no session where none is open.
   */
  | { kind: 'measure'; session: number | null }
  /** The floating window of the video scopes was closed by itself (its own button or keys): the page shows its scopes docked again. */
  | { kind: 'scopes-window'; open: boolean; session: number | null };

/** A failure as the engine gave it, or one of the shell's own (code null). */
export interface EngineFailure {
  code: number | null;
  message: string;
  data: unknown;
}

/** What the shell answers to a call of the engine: what the engine answered, or its error whole. */
export type EngineAnswer<T = unknown> = { ok: true; result: T } | { ok: false; error: EngineFailure };

/** An error of the engine, with its code and data: `-32001` for a refused transaction, and so on. */
export class EngineError extends Error {
  readonly code: number | null;
  readonly data: unknown;
  constructor(failure: EngineFailure) {
    super(failure.message);
    this.name = 'EngineError';
    this.code = failure.code;
    this.data = failure.data;
  }
}

/** Call a method of the engine, and get its result, or an `EngineError`. */
type HistoryListener = (method: 'history.undo' | 'history.redo', result: Stepped, session?: number) => void;
const historyListeners = new WeakMap<EngineBridge['call'], Set<HistoryListener>>();
export function onHistory(bridge: Pick<EngineBridge, 'call'>, listener: HistoryListener) {
  const listeners = historyListeners.get(bridge.call) ?? new Set<HistoryListener>();
  historyListeners.set(bridge.call, listeners);
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

// Writes from different panels sharing one desktop session must reach the engine in input order.
// Only advance revision across a confirmed, non-structural patch when following commands refer
// to stable IDs. A snapshot replacement, an outside edit or a change of timing remains stale.
type WriteResult = { from?: number; to?: number };
const writes = new WeakMap<object, { session: number | undefined; result: Promise<WriteResult> }>();
// Keep only object references needed by live timeline drags. Never retain a full operation
// here (it may carry the entire project graph), and fail closed if any revision is missing.
type DragTarget = { timeline: string; ids: readonly string[]; tracks: readonly string[] };
type DragChange = { from: number; to: number; agent: boolean; affected: DragTarget[] | null };
const recentDrags = new WeakMap<object, { session: number | null; changes: DragChange[] }>();
function dragTargets(ops: Op[]): DragTarget[] | null {
  const affected: DragTarget[] = [];
  for (const op of ops) {
    switch (op.op) {
      case 'set_proxy': case 'set_media_streams': case 'set_bin': case 'add_bin': case 'remove_bin':
      case 'set_media_ai': case 'add_media': case 'add_timeline': break;
      case 'set_media':
        if (['still', 'width', 'height', 'rotation', 'mirror'].some(field => field in op)) return null;
        break;
      case 'set_clip': case 'set_clip_keys':
        if (!preservesTiming(op)) return null;
        affected.push({ timeline: op.timeline, ids: [op.id], tracks: [] });
        break;
      case 'set_fusion_node': case 'set_clip_ai':
        affected.push({ timeline: op.timeline, ids: [op.clip], tracks: [] });
        break;
      case 'set_track':
        if ('locked' in op || 'enabled' in op) return null;
        affected.push({ timeline: op.timeline, ids: [], tracks: [op.id] });
        break;
      case 'set_track_audio': case 'set_track_ai':
        affected.push({ timeline: op.timeline, ids: [], tracks: [op.track] });
        break;
      default:
        // Another timeline may be the source of an existing nested clip. Its timing and
        // layout changes cannot safely be carried over a drag in that case.
        return null;
    }
  }
  return affected;
}

function preservesTiming(value: unknown): boolean {
  if (!value || typeof value !== 'object') return false;
  const patch = value as Record<string, unknown>;
  if (patch.op === 'set_clip') return !['speed', 'reverse', 'link', 'enabled', 'retime', 'source', 'start', 'length'].some(key => key in patch);
  return ['set_clip_keys', 'set_title', 'set_clip_ai', 'set_fusion_node', 'set_grade_node', 'set_media_ai'].includes(String(patch.op));
}

function canFollow(value: unknown): boolean {
  if (!value || typeof value !== 'object') return false;
  const item = value as Record<string, unknown>;
  if (item.edit) return ['blade', 'move', 'trim', 'roll', 'slide', 'slip', 'set_cue'].includes(String(item.edit));
  if (['add_grade_node', 'add_fusion_node', 'remove_grade_node', 'remove_fusion_node'].includes(String(item.op))) return true;
  return (item.op === 'set_media' || preservesTiming(item)) && Object.values(item).every(field => !field || typeof field !== 'object');
}

export function dragRevision(bridge: Pick<EngineBridge, 'call'>, session: number, expected: number, actual: number, target: DragTarget): 'ok' | 'agent' | 'stale' {
  if (expected === actual) return 'ok';
  const recent = recentDrags.get((bridge as Partial<EngineBridge>).onEvent ?? bridge.call);
  if (recent?.session !== session) return 'stale';
  let cursor = expected;
  for (const change of recent.changes) {
    if (change.to <= cursor) continue;
    if (change.from !== cursor) return 'stale';
    if (!change.affected || change.affected.some(each => each.timeline === target.timeline
      && (each.ids.some(id => target.ids.includes(id)) || each.tracks.some(track => target.tracks.includes(track))))) {
      return change.agent ? 'agent' : 'stale';
    }
    cursor = change.to;
    if (cursor === actual) return 'ok';
  }
  return 'stale';
}

export async function callEngine<M extends PageMethod>(
  bridge: Pick<EngineBridge, 'call'>, method: M, params?: Record<string, unknown>, context?: EngineCallContext,
): Promise<PageMethods[M]> {
  if (method !== 'transaction.apply' && method !== 'history.undo' && method !== 'history.redo') return requestEngine(bridge, method, params, context);
  const key = (bridge as Partial<EngineBridge>).onEvent ?? bridge.call;
  const session = context?.expectedSession;
  const before = writes.get(key);
  const previous = before && before.session === session ? before : null;
  const send = async () => {
    // Rejection of the previous edit also stops an undo already queued behind that edit.
    // A separate transaction still runs against its own original revision after a refusal.
    // A queued undo/redo must stop, or it would undo an earlier, unrelated change.
    const ready = previous ? await (method === 'transaction.apply' ? previous.result.catch(() => null) : previous.result) : null;
    let sent = params;
    if (ready?.to !== undefined && ready.from === params?.revision && !params?.gesture
      && Array.isArray(params?.ops) && params.ops.every(canFollow)) sent = { ...params, revision: ready.to };
    const answer = await requestEngine(bridge, method, sent, context);
    const applied = answer as Applied;
    const patch = method === 'transaction.apply' && !sent?.gesture && typeof sent?.revision === 'number'
      && typeof applied?.revision === 'number' && Array.isArray(applied.done) && applied.done.every(preservesTiming);
    return { answer, ready: patch ? { from: ready?.to === sent?.revision ? ready?.from : sent?.revision as number, to: applied.revision } : {} };
  };
  const work = send();
  const entry = { session, result: work.then(({ ready }) => ready) };
  writes.set(key, entry);
  // The original caller receives the error through work. result may have no followers.
  void entry.result.catch(() => {});
  try { return (await work).answer; }
  finally { if (writes.get(key) === entry) writes.delete(key); }
}

async function requestEngine<M extends PageMethod>(
  bridge: Pick<EngineBridge, 'call'>, method: M, params?: Record<string, unknown>,
  context?: EngineCallContext,
): Promise<PageMethods[M]> {
  const answer = await (context === undefined ? bridge.call(method, params) : bridge.call(method, params, context));
  if (!answer.ok) throw new EngineError(answer.error);
  if (method === 'history.undo' || method === 'history.redo') {
    historyListeners.get(bridge.call)?.forEach(listener => listener(method, answer.result as Stepped, context?.expectedSession));
  }
  return answer.result as PageMethods[M];
}

/**
 * The rectangle of an element in device pixels, as the engine takes it: its left and top rounded,
 * then its right and bottom, and the width and height between them, so that neighbours share
 * their edges. `box` is `getBoundingClientRect()`, and `ratio` is `devicePixelRatio`.
 */
export function deviceRect(box: { left: number; top: number; right: number; bottom: number }, ratio: number): ViewRect {
  const x = Math.max(0, Math.round(box.left * ratio));
  const y = Math.max(0, Math.round(box.top * ratio));
  const right = Math.max(x, Math.round(box.right * ratio));
  const bottom = Math.max(y, Math.round(box.bottom * ratio));
  return { x, y, width: right - x, height: bottom - y };
}

/** A copy that does not hold what the engine says it changed: it is fetched anew. */
export class CopyMismatch extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'CopyMismatch';
  }
}

/** A clip with what it sets of its camera raw: nothing kept where the settings are none, or of nothing, as the engine keeps none. */
function clipWithRaw(clip: Clip, raw: CameraRaw | null): Clip {
  const { raw: _before, ...rest } = clip;
  return raw === null || Object.keys(raw).length === 0 ? rest : { ...rest, raw: structuredClone(raw) };
}
/** Media with what it sets of its camera raw, kept as a clip's is. */
function mediaWithRaw(media: Media, raw: CameraRaw | null): Media {
  const { raw: _before, ...rest } = media;
  return raw === null || Object.keys(raw).length === 0 ? rest : { ...rest, raw: structuredClone(raw) };
}
/** A version of a photo with how it develops its camera raw, kept as a clip's is. */
function lookWithRaw(look: PhotoLook, raw: CameraRaw | null): PhotoLook {
  const { raw: _before, ...rest } = look;
  return raw === null || Object.keys(raw).length === 0 ? rest : { ...rest, raw: structuredClone(raw) };
}
function placeOf<T extends { id: string }>(list: readonly T[], id: string, what: string): number {
  const at = list.findIndex(thing => thing.id === id);
  if (at < 0) throw new CopyMismatch(`there is no ${what} ${id} in the copy`);
  return at;
}

function inserted<T>(list: readonly T[], thing: T, index: number | null | undefined): T[] {
  const at = index ?? list.length;
  if (!Number.isInteger(at) || at < 0 || at > list.length) throw new CopyMismatch(`index ${at} is past the end of a list of ${list.length}`);
  return [...list.slice(0, at), thing, ...list.slice(at)];
}

function without<T>(list: readonly T[], at: number): T[] {
  return [...list.slice(0, at), ...list.slice(at + 1)];
}

function replaced<T>(list: readonly T[], at: number, thing: T): T[] {
  return list.map((each, index) => (index === at ? thing : each));
}

/** Put a clip among the clips of a track, in the order of their start: before the first that starts no earlier. */
function put(clips: readonly Clip[], clip: Clip): Clip[] {
  const at = clips.findIndex(each => !(each.start < clip.start));
  return inserted(clips, clip, at < 0 ? clips.length : at);
}

/** The engine sorts clips/cues by start, transitions by their right clip's cut. */
function ordered(track: Track): Track {
  if (track.kind === 'subtitle') return { ...track, cues: [...track.cues].sort((a, b) => a.start - b.start) };
  const starts = new Map(track.clips.map(clip => [clip.id, clip.start]));
  return { ...track, clips: [...track.clips].sort((a, b) => a.start - b.start),
    transitions: [...track.transitions].sort((a, b) => (starts.get(a.right) ?? Infinity) - (starts.get(b.right) ?? Infinity)) };
}

function clipAt(timeline: Timeline, id: string): [number, number] {
  for (let index = 0; index < timeline.tracks.length; index += 1) {
    const track = timeline.tracks[index];
    if (track.kind === 'subtitle') continue;
    const at = track.clips.findIndex(clip => clip.id === id);
    if (at >= 0) return [index, at];
  }
  throw new CopyMismatch(`there is no clip ${id} in the copy`);
}

function inTimeline(project: Project, id: string, change: (timeline: Timeline) => Timeline): Project {
  const at = placeOf(project.timelines, id, 'timeline');
  return { ...project, timelines: replaced(project.timelines, at, change(project.timelines[at])) };
}

function inTrack(timeline: Timeline, at: number, change: (track: Track) => Track): Timeline {
  return { ...timeline, tracks: replaced(timeline.tracks, at, change(timeline.tracks[at])) };
}

function clipTrack(track: Track): ClipTrack {
  if (track.kind === 'subtitle') throw new CopyMismatch(`track ${track.id} holds subtitles, not clips`);
  return track;
}

function inClips(timeline: Timeline, at: number, change: (clips: Clip[]) => Clip[]): Timeline {
  return inTrack(timeline, at, track => ordered({ ...clipTrack(track), clips: change(clipTrack(track).clips) }));
}

/** Only double-option fields distinguish null (clear it) from an absent field (keep it). */
function patched<T>(item: T, op: object, keys: readonly string[], nullable: readonly string[] = []): T {
  const fields = op as Record<string, unknown>;
  const changed = Object.fromEntries(keys.filter(key => fields[key] !== undefined && (fields[key] !== null || nullable.includes(key))).map(key => [key, fields[key]]));
  return { ...item, ...changed };
}

function inCue(timeline: Timeline, id: string, change: (cues: Cue[], at: number) => Cue[]): Timeline {
  for (let i = 0; i < timeline.tracks.length; i += 1) {
    const track = timeline.tracks[i];
    if (track.kind !== 'subtitle') continue;
    const at = track.cues.findIndex(cue => cue.id === id);
    if (at >= 0) return inTrack(timeline, i, () => ordered({ ...track, cues: change(track.cues, at) }));
  }
  throw new CopyMismatch(`there is no subtitle ${id} in the copy`);
}

function inTransition(timeline: Timeline, id: string, change: (items: Transition[], at: number) => Transition[]): Timeline {
  for (let i = 0; i < timeline.tracks.length; i += 1) {
    const track = timeline.tracks[i];
    if (track.kind === 'subtitle') continue;
    const at = track.transitions.findIndex(item => item.id === id);
    if (at >= 0) return inTrack(timeline, i, () => ordered({ ...track, transitions: change(track.transitions, at) }));
  }
  throw new CopyMismatch(`there is no transition ${id} in the copy`);
}

/**
 * A grade as the engine keeps it: one left out (as a client of schema 2 builds a clip or a
 * timeline) is read as the empty grade, and links are put in their order.
 */
function kept(grade: Grade | undefined): Grade {
  return grade === undefined ? emptyGrade() : { ...grade, links: sortLinks(grade.links) };
}

/**
 * A clip as the engine keeps it, its grade and group read as `kept` reads them, the links of its composition in their order, and no
 * `ai` where it sets nothing of the AI features.
 */
function keptClip(clip: Clip): Clip {
  const read = clipAiKept(withMarkers({ ...clip, grade: kept(clip.grade), group: clip.group ?? null }, clip.markers ?? []));
  return clip.fusion === undefined ? read : { ...read, fusion: { ...clip.fusion, links: sortFusionLinks(clip.fusion.links) } };
}
/** A clip with what it sets of the AI features as the engine writes it: none where it sets nothing. */
function clipAiKept(clip: Clip): Clip {
  const { ai, ...rest } = clip;
  if (ai === undefined) return clip;
  const written = keptClipAi(ai);
  return written === undefined ? rest : { ...rest, ai: written };
}
/** Media as the engine keeps it: no `ai` where it holds nothing of the AI features. */
function keptMedia(media: Media): Media {
  const { ai, ...rest } = media;
  if (ai === undefined) return media;
  const written = keptMediaAi(ai);
  return written === undefined ? rest : { ...rest, ai: written };
}
/** A subtitle as the engine keeps it: its words only where it has some. */
function keptCue(cue: Cue): Cue {
  if (cue.words === undefined || cue.words.length > 0) return cue;
  const { words: _none, ...rest } = cue;
  return rest;
}
/** A marker as the engine keeps it: whole. */
function keptMarker(marker: NewMarker): Marker {
  return { length: 0, color: 'blue', name: '', note: '', ...marker };
}
/** A timeline or a clip with `markers`, in the order of their places; with none, it is written without them, as the engine writes it. */
function withMarkers<T extends { markers?: Marker[] }>(of: T, markers: readonly NewMarker[]): T {
  const { markers: _before, ...rest } = of;
  return (markers.length === 0 ? rest : { ...rest, markers: markers.map(keptMarker).sort((a, b) => a.at - b.at) }) as T;
}
/** A timecode as the engine writes it: with `drop_frame`. */
function keptTimecode(timecode: Timecode): Timecode {
  return { frame: timecode.frame, drop_frame: timecode.drop_frame ?? false };
}
/** A timeline with the timecode that it starts at as the engine writes it: left out where it is `00:00:00:00` without drop-frame. */
function withStart(timeline: Timeline): Timeline {
  const { start_timecode: start, ...rest } = timeline;
  return start == null || (start.frame === 0 && !start.drop_frame) ? rest : { ...rest, start_timecode: keptTimecode(start) };
}
/** The markers of a timeline, or of its clip `clip`, changed. */
function inMarkers(project: Project, timeline: string, clip: string | null | undefined, change: (markers: Marker[]) => NewMarker[]): Project {
  return inTimeline(project, timeline, each => (clip == null
    ? withMarkers(each, change(each.markers ?? []))
    : inClip(each, clip, of => withMarkers(of, change(of.markers ?? [])))));
}
function markerAt(markers: readonly Marker[], id: string): number {
  const at = markers.findIndex(marker => marker.id === id);
  if (at < 0) throw new CopyMismatch(`there is no marker ${id} in the copy`);
  return at;
}

function keptTrack(track: Track): Track {
  return ordered(track.kind === 'subtitle' ? { ...track, cues: track.cues.map(keptCue) } : { ...track, clips: track.clips.map(keptClip) });
}

function keptTimeline(timeline: Timeline): Timeline {
  return withStart(withMarkers({ ...timeline, grade: kept(timeline.grade), tracks: timeline.tracks.map(keptTrack) }, timeline.markers ?? []));
}

function inGroup(project: Project, id: string, change: (group: Group) => Group): Project {
  const at = placeOf(project.groups, id, 'group');
  return { ...project, groups: replaced(project.groups, at, change(project.groups[at])) };
}

function inClip(timeline: Timeline, id: string, change: (clip: Clip) => Clip): Timeline {
  const [track, at] = clipAt(timeline, id);
  return inTrack(timeline, track, each => {
    const clips = clipTrack(each).clips;
    return { ...clipTrack(each), clips: replaced(clips, at, change(clips[at])) };
  });
}

/** Change the grade that `target` names; its links are put in order after. */
function inGrade(project: Project, target: Target, change: (grade: Grade) => Grade): Project {
  const sorted = (grade: Grade): Grade => {
    const changed = change(grade);
    return { ...changed, links: sortLinks(changed.links) };
  };
  switch (target.level) {
    case 'clip': return inTimeline(project, target.timeline, timeline => inClip(timeline, target.clip, clip => ({ ...clip, grade: sorted(clip.grade) })));
    case 'timeline': return inTimeline(project, target.timeline, timeline => ({ ...timeline, grade: sorted(timeline.grade) }));
    case 'pre_clip': return inGroup(project, target.group, group => ({ ...group, pre: sorted(group.pre) }));
    case 'post_clip': return inGroup(project, target.group, group => ({ ...group, post: sorted(group.post) }));
    case 'photo': return inPhoto(project, target.photo, photo => ({
      ...photo, versions: replaced(photo.versions, photo.version, { ...currentLook(photo), grade: sorted(currentLook(photo).grade) }),
    }));
    // The grade of an adjustment layer of the current version: a layer of another kind has none.
    case 'layer': return inPhoto(project, target.photo, photo => inLayer(photo, target.layer, (layer) => {
      if (layer.content.kind !== 'adjust') throw new CopyMismatch(`layer ${layer.id} of photo ${photo.id} is no adjustment layer in the copy`);
      return { ...layer, content: { ...layer.content, grade: sorted(layer.content.grade) } };
    }));
    default: throw new CopyMismatch(`the grade of level ${(target as { level: unknown }).level} is not known to the copy`);
  }
}

/** A photo as the engine keeps it: the links of the grade of each of its looks, and of their adjustment layers, in their order. */
function keptPhoto(photo: Photo): Photo {
  return keptPhotoDetails({ ...photo, versions: photo.versions.map(keptLook) });
}

/** A version as the engine keeps it: the links of its grade and of the grades of its adjustment layers in their order, each layer as written. */
function keptLook(look: PhotoLook): PhotoLook {
  const graded: PhotoLook = { ...look, grade: kept(look.grade) };
  return keptLookMedia(look.layers == null ? graded : { ...graded, layers: look.layers.map(keptLayer) });
}

/** The current version of a photo changed. */
function inCurrentLook(photo: Photo, change: (look: PhotoLook) => PhotoLook): Photo {
  return { ...photo, versions: replaced(photo.versions, photo.version, change(currentLook(photo))) };
}

/** A version with `layers`, written only where it has some, as the engine writes it. */
function withLayers(look: PhotoLook, layers: readonly PhotoLayer[]): PhotoLook {
  const { layers: _before, ...rest } = look;
  return layers.length === 0 ? rest : { ...rest, layers: [...layers] };
}

/** Layer `id` of the current version of a photo changed. */
function inLayer(photo: Photo, id: string, change: (layer: PhotoLayer) => PhotoLayer): Photo {
  return inCurrentLook(photo, (look) => {
    const layers = !look.layers?.length && id === GRADE_LAYER ? [gradeLayer()] : look.layers ?? [];
    const at = placeOf(layers, id, 'layer');
    const next = replaced(layers, at, change(layers[at]));
    return withLayers(look, next.length === 1 && next[0].id === GRADE_LAYER && next[0].visible !== false ? [] : next);
  });
}

/** What a layer is, as the engine writes it: the links of an adjustment's grade in their order, and nothing that is as at first. */
function keptContent(content: PhotoLayerContent): PhotoLayerContent {
  if (content.kind === 'adjust') return { ...content, grade: kept(content.grade) };
  const written: Record<string, unknown> = { ...content };
  if (content.kind === 'pixel') {
    if (content.transform == null || isIdentityAffine(content.transform)) delete written.transform;
    if (content.retouch !== true) delete written.retouch;
    if (content.generated !== true) delete written.generated;
  }
  if (content.kind === 'liquify' && content.freeze == null) delete written.freeze;
  if (content.kind === 'beauty' || content.kind === 'reshape') keptBeautyOf(written);
  return written as unknown as PhotoLayerContent;
}

/** The settings of a beauty or a reshape layer as they are at first, which the engine does not write. */
const BEAUTY_FIRST: Readonly<Record<string, unknown>> = { strength: 1, protect: 2, moles: false, all_faces: false };

/** The settings of a beauty or a reshape layer as the engine writes them: none of those that are none, empty or as at first. */
function keptBeautyOf(written: Record<string, unknown>): void {
  for (const [key, value] of Object.entries(written)) {
    if (value == null || (Array.isArray(value) && value.length === 0) || BEAUTY_FIRST[key] === value) delete written[key];
  }
}

/** The settings of a layer as they are at first, which the engine does not write. */
const LAYER_FIRST: Readonly<Record<string, unknown>> = { name: '', opacity: 1, blend: 'normal', visible: true, locked: false };

/** A layer as the engine writes it: each of its settings only where it is not as at first, and its mask only where it has one. */
function keptLayer(layer: PhotoLayer): PhotoLayer {
  const written: Record<string, unknown> = { ...layer, content: keptContent(layer.content) };
  for (const [key, first] of Object.entries(LAYER_FIRST)) if (written[key] === undefined || written[key] === first) delete written[key];
  if (layer.mask == null) delete written.mask;
  else {
    const { enabled, ...mask } = layer.mask;
    written.mask = enabled === false ? { ...mask, enabled } : mask;
  }
  return written as unknown as PhotoLayer;
}

/**
 * Where a layer added without an `index` goes among the layers of a version that has some, as the engine puts it (PROTOCOL.md,
 * "Layers of photos"): a beauty layer at the bottom; a reshape layer right above the beauty layer, or at the bottom where there is
 * none; the pixel layer that the retouching tools paint into right below the lowest liquify or reshape layer below the grade layer,
 * or right below the grade layer where there is none; and any other right below the grade layer.
 */
export function placeOfNewLayer(layers: readonly PhotoLayer[], content: PhotoLayerContent): number {
  const grade = layers.findIndex(layer => layer.content.kind === 'grade');
  const below = grade < 0 ? layers.length : grade;
  let base = 0;
  for (let i = 0; i < below; i++) {
    const { content: c, visible, opacity, blend, mask } = layers[i];
    if (c.kind === 'pixel' && c.retouch !== true && visible !== false && !mask && (opacity ?? 1) >= 1
      && (blend ?? 'normal') === 'normal' && (!c.transform || c.transform.every((v, j) => v === [1, 0, 0, 1, 0, 0][j]))) base = i + 1;
  }
  if (content.kind === 'beauty') return base;
  if (content.kind === 'reshape') {
    const beauty = layers.findIndex(layer => layer.content.kind === 'beauty');
    return Math.max(base, beauty + 1);
  }
  if (content.kind === 'pixel' && content.retouch === true) {
    const warp = layers.slice(0, below).findIndex(layer => layer.content.kind === 'liquify' || layer.content.kind === 'reshape');
    return warp < 0 ? below : warp;
  }
  return below;
}

/** `layers` with `layer` put at `index`, or where its kind goes; a version of no layer takes the grade layer with it. */
function layersWith(layers: readonly PhotoLayer[], layer: PhotoLayer, index: number | null | undefined): PhotoLayer[] {
  if (layers.length > 0) return inserted(layers, layer, index ?? placeOfNewLayer(layers, layer.content));
  if (index == null || index === 0) return [layer, gradeLayer()];
  if (index === 1) return [gradeLayer(), layer];
  throw new CopyMismatch(`index ${index} is past the end of a stack of the grade layer alone`);
}

/**
 * `layers` without layer `id`, which is not the grade layer; none where the grade layer is then left alone and shown, so that the
 * version is written as it was before it had layers. A hidden grade layer left alone stays.
 */
function layersWithout(layers: readonly PhotoLayer[], id: string): PhotoLayer[] {
  if (id === GRADE_LAYER) throw new CopyMismatch('the grade layer is not taken away');
  const left = without(layers, placeOf(layers, id, 'layer'));
  return left.length === 1 && left[0].content.kind === 'grade' && left[0].visible !== false ? [] : left;
}

/** The content that `set_layer` puts in place of `before`: whole, of its kind; one of a beauty or reshape layer of no analysis keeps the layer's own. */
function contentSet(before: PhotoLayerContent, content: PhotoLayerContent): PhotoLayerContent {
  if (content.kind !== before.kind) throw new CopyMismatch(`a layer of kind ${before.kind} is not made of kind ${content.kind} in the copy`);
  if ((content.kind !== 'beauty' && content.kind !== 'reshape') || content.analysis != null) return keptContent(content);
  const own = before.kind === 'beauty' || before.kind === 'reshape' ? before.analysis : undefined;
  return keptContent(own === undefined ? content : { ...content, analysis: own });
}

/** A layer with what `set_layer` gives it: each setting given, `mask: null` taking its mask away, and its content in place whole. */
function layerSet(layer: PhotoLayer, op: Extract<Op, { op: 'set_layer' }>): PhotoLayer {
  const changed = patched(layer, op, ['name', 'opacity', 'blend', 'visible', 'locked']);
  if (op.mask !== undefined) changed.mask = op.mask ?? undefined;
  if (op.content !== undefined) changed.content = contentSet(layer.content, op.content);
  return keptLayer(changed);
}

/** A photo as the engine writes it: none of its live video, keywords, title, caption, time and place where they are none. */
function keptPhotoDetails(photo: Photo): Photo {
  const kept: Record<string, unknown> = { ...photo };
  for (const key of ['live_video', 'time', 'place'] as const) if (photo[key] == null) delete kept[key];
  for (const key of ['title', 'caption'] as const) if (!photo[key]) delete kept[key];
  if (photo.keywords !== undefined && photo.keywords.length === 0) delete kept.keywords;
  return kept as unknown as Photo;
}

/**
 * A version as the engine writes it: no `media`, `live_video`, `preset`, `lens`, `selection` or `effects` where it has none, no
 * `layers` where it has no layer, and no `generated` where its picture holds no pixels that a generative model made.
 */
function keptLookMedia(look: PhotoLook): PhotoLook {
  const kept: Record<string, unknown> = { ...look };
  for (const key of ['media', 'live_video', 'preset', 'lens', 'selection', 'effects'] as const) if (look[key] == null) delete kept[key];
  if (look.layers == null || look.layers.length === 0) delete kept.layers;
  if (look.generated !== true) delete kept.generated;
  return kept as unknown as PhotoLook;
}

/** `project` with `photos` and `albums`, each written only where it is not empty, as the engine writes them. */
function withPhotos(project: Project, photos: Photo[], albums: PhotoAlbum[]): Project {
  const { photos: _photos, albums: _albums, ...rest } = project;
  return { ...rest, ...(photos.length > 0 ? { photos } : {}), ...(albums.length > 0 ? { albums } : {}) };
}

function inPhoto(project: Project, id: string, change: (photo: Photo) => Photo): Project {
  const photos = project.photos ?? [];
  const at = placeOf(photos, id, 'photo');
  return withPhotos(project, replaced(photos, at, change(photos[at])), project.albums ?? []);
}

function inAlbum(project: Project, id: string, change: (album: PhotoAlbum) => PhotoAlbum): Project {
  const albums = project.albums ?? [];
  const at = placeOf(albums, id, 'album');
  return withPhotos(project, project.photos ?? [], replaced(albums, at, change(albums[at])));
}

/** An album as the engine writes it: no `parent` at the top level. */
function keptAlbum(album: PhotoAlbum): PhotoAlbum {
  if (album.parent != null) return album;
  const { parent: _parent, ...top } = album;
  return top;
}

/** The place in `albums` that an album is put at to be at `index` among those inside `parent`: that of the album there, or the end. */
function albumPlace(albums: readonly PhotoAlbum[], parent: string | null, index: number): number {
  let count = 0;
  for (let at = 0; at < albums.length; at++) {
    if (albumParent(albums[at]) !== parent) continue;
    if (count === index) return at;
    count++;
  }
  return albums.length;
}

/** `index` as a place among `beside` albums, which it is not past. */
function albumIndex(index: number, beside: number): number {
  if (!Number.isInteger(index) || index < 0 || index > beside) throw new CopyMismatch(`there is no place ${index} among ${beside} albums`);
  return index;
}

/** The version `index` of a photo, which it has. */
function versionOf(photo: Photo, index: number): number {
  if (!Number.isInteger(index) || index < 0 || index >= photo.versions.length) throw new CopyMismatch(`photo ${photo.id} has no version ${index} in the copy`);
  return index;
}

const sameInput = (a: Pick<Link, 'to' | 'kind' | 'input'>, b: Pick<Link, 'to' | 'kind' | 'input'>): boolean =>
  a.to === b.to && a.kind === b.kind && a.input === b.input;

/** Put links into a grade, each in place of the link its input had. */
function linked(links: readonly Link[], added: readonly Link[]): Link[] {
  let all = [...links];
  for (const link of added) all = [...all.filter(each => !sameInput(each, link)), link];
  return all;
}

function nodeAt(grade: Grade, id: string): number {
  const at = grade.nodes.findIndex(node => node.id === id);
  if (at < 0) throw new CopyMismatch(`there is no node ${id} in the grade of the copy`);
  return at;
}

/** How many inputs of `kind` the node or end `id` has (`Grade::inputs_of`). */
function inputsOf(grade: Grade, id: string, kind: LinkKind): number {
  if (id === 'output') return kind === 'rgb' ? 1 : 0;
  if (id === 'source') return 0;
  const node = grade.nodes.find(each => each.id === id);
  if (node === undefined) return 0;
  switch (node.kind) {
    case 'corrector': return 1;
    case 'parallel_mixer': case 'layer_mixer': return kind === 'rgb' ? node.params.inputs : 0;
    case 'key_mixer': return kind === 'key' ? node.params.inputs.length : 0;
    case 'photo': return kind === 'rgb' ? 1 : 0;
    default: return 0;
  }
}

/**
 * The links that take the place of a node taken away, as DaVinci links the nodes on either side
 * (`Grade::bridge`): what comes into its first linked input of each kind goes into every input its
 * output of that kind went into. The engine's `done` carries them; this is for a `remove_node`
 * without them.
 */
function bridge(grade: Grade, id: string): Link[] {
  const links: Link[] = [];
  for (const kind of ['rgb', 'key'] as const) {
    let before: Link | undefined;
    for (let input = 0; input < inputsOf(grade, id, kind) && before === undefined; input += 1) {
      before = grade.links.find(link => sameInput(link, { to: id, kind, input }));
    }
    if (before === undefined) continue;
    for (const after of grade.links) {
      if (after.from === id && after.kind === kind) links.push({ from: before.from, to: after.to, kind, input: after.input });
    }
  }
  return links;
}

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);

/**
 * Put `patch` into `base` as the engine does (`grade::merge`): where both are objects, each field of
 * the patch into the field of that name; otherwise the patch in place of the base, whole. A null
 * is a value like any other.
 */
export function mergePatch(base: unknown, patch: unknown): unknown {
  if (!isObject(base) || !isObject(patch)) return patch;
  const merged: Record<string, unknown> = { ...base };
  for (const [name, value] of Object.entries(patch)) merged[name] = Object.hasOwn(base, name) ? mergePatch(base[name], value) : value;
  return merged;
}

/**
 * The settings of a node of a composition as the engine writes them once a patch is merged in: a
 * centre that was let go of a tracker (`follow: null`) has no `follow`, and one that follows has
 * the pattern that it follows written, the first where the patch named none.
 */
function settledFollow(params: unknown): unknown {
  if (!isObject(params) || !isObject(params.center) || !Object.hasOwn(params.center, 'follow')) return params;
  const { follow, ...center } = params.center;
  if (follow == null) return { ...params, center };
  if (!isObject(follow) || Object.hasOwn(follow, 'tracker')) return params;
  return { ...params, center: { ...center, follow: { ...follow, tracker: 0 } } };
}

/** The parts of a Text+ that it has or has not: each is left out where it has none, and a patch takes one away by `null`. */
export const TEXT_PARTS = ['outline', 'border', 'follower'] as const;
export type TextPart = (typeof TEXT_PARTS)[number];

/**
 * The settings of a node of a composition of a kind as the engine reads them once a patch is merged in: of a Planar Tracker,
 * a frame of its path that the patch gave `null` is not there; of a Text+, a part that the patch gave `null` (its outline, its
 * border, its Follower) is not there. Every other node, and one with nothing so given, is as it is.
 */
function settledParts(kind: FusionKind, params: unknown): unknown {
  if (!isObject(params)) return params;
  if (kind === 'planar_tracker') {
    const path = params.path;
    if (!isObject(path) || !Object.values(path).some(sample => sample === null)) return params;
    return { ...params, path: Object.fromEntries(Object.entries(path).filter(([, sample]) => sample !== null)) };
  }
  if (kind === 'text_plus' && TEXT_PARTS.some(part => params[part] === null)) {
    const kept: Record<string, unknown> = { ...params };
    for (const part of TEXT_PARTS) if (kept[part] === null) delete kept[part];
    return kept;
  }
  return params;
}

/** A list of things with ids, the one `id` merged with `patch` (a bus, a VCA, a group of tracks). */
function patchedIn<T extends { id: string }>(list: readonly T[], id: string, what: string, patch: Record<string, unknown>): T[] {
  const at = placeOf(list, id, what);
  return replaced(list, at, mergePatch(list[at], patch) as T);
}

/** Change the lanes of `of` of a timeline: a audio track's, a bus's or a VCA's. */
function inLanes(timeline: Timeline, of: LanesOf, change: (lanes: Lanes) => Lanes): Timeline {
  if ('track' in of) {
    return inTrack(timeline, placeOf(timeline.tracks, of.track, 'track'), track => {
      if (track.kind !== 'audio') throw new CopyMismatch(`track ${track.id} holds no sound`);
      return { ...track, lanes: change(track.lanes ?? {}) };
    });
  }
  if ('bus' in of) {
    const buses = timeline.buses ?? [];
    const at = placeOf(buses, of.bus, 'bus');
    return { ...timeline, buses: replaced(buses, at, { ...buses[at], lanes: change(buses[at].lanes ?? {}) }) };
  }
  const vcas = timeline.vcas ?? [];
  const at = placeOf(vcas, of.vca, 'VCA');
  return { ...timeline, vcas: replaced(vcas, at, { ...vcas[at], lanes: change(vcas[at].lanes ?? {}) }) };
}

/** Change the chain of inserts `of` of a timeline: a strip's inserts, or a clip's effects. */
function inInserts(timeline: Timeline, of: InsertsOf, change: (inserts: Insert[]) => Insert[]): Timeline {
  const stripOf = <T extends { strip?: Strip }>(owner: T, what: string): T => {
    if (owner.strip === undefined) throw new CopyMismatch(`${what} has no strip in the copy`);
    return { ...owner, strip: { ...owner.strip, inserts: change(owner.strip.inserts) } };
  };
  if ('track' in of) {
    return inTrack(timeline, placeOf(timeline.tracks, of.track, 'track'), track => {
      if (track.kind !== 'audio') throw new CopyMismatch(`track ${track.id} holds no sound`);
      return stripOf(track, `track ${track.id}`);
    });
  }
  if ('bus' in of) {
    const buses = timeline.buses ?? [];
    const at = placeOf(buses, of.bus, 'bus');
    return { ...timeline, buses: replaced(buses, at, stripOf(buses[at], `bus ${of.bus}`)) };
  }
  return inClip(timeline, of.clip, clip => ({ ...clip, effects: change(clip.effects ?? []) }));
}

function setNode(node: GradeNode, op: Extract<Op, { op: 'set_node' }>): GradeNode {
  // `pos: null` puts a node back where the editor lays it out; left out, it stays.
  const changed = patched(node, op, ['label', 'enabled', 'locked', 'pos'], ['pos']);
  return op.params == null ? changed : { ...changed, params: settledCorrector(node.kind, mergePatch(changed.params, op.params)) } as GradeNode;
}

/** The settings of a corrector that the AI features of video add, each written only where it is set (PROTOCOL.md, "Schema 6"). */
const CORRECTOR_AI = ['motion', 'magic_mask', 'effect'] as const;

/** The settings of a node as the engine writes them once a patch is merged in: of a corrector, one of `CORRECTOR_AI` taken away (`null`) is none. */
function settledCorrector(kind: NodeKind, params: unknown): unknown {
  if (kind !== 'corrector' || !isObject(params) || !CORRECTOR_AI.some(field => params[field] === null)) return params;
  const kept: Record<string, unknown> = { ...params };
  for (const field of CORRECTOR_AI) if (kept[field] === null) delete kept[field];
  return kept;
}

/**
 * A node with the setting at a path of its `params` changed (`set_keys`, `splice_keys`): a path of
 * dotted names, each a field of an object or a place in a list, to a number or to keys. Every
 * object on the way is copied, and nothing beside it.
 */
function withSetting(node: GradeNode, path: string, change: (before: Param) => Param): GradeNode {
  return { ...node, params: settingPut(node.params, path, change, `node ${node.id}`) } as GradeNode;
}

/** What holds settings, with the one at `path` changed: see `withSetting`. `of` names the holder where the path leads nowhere. */
function settingPut(holder: unknown, path: string, change: (before: Param) => Param, of: string): unknown {
  const parts = path.split('.');
  const missing = () => new CopyMismatch(`there is no setting ${path} of ${of} in the copy`);
  const put = (value: unknown, depth: number): unknown => {
    if (depth === parts.length) {
      const keyed = typeof value === 'object' && value !== null && Array.isArray((value as { keys?: unknown }).keys);
      if (typeof value !== 'number' && !keyed) throw missing();
      return change(value as Param);
    }
    const part = parts[depth];
    if (Array.isArray(value)) {
      const at = Number(part);
      if (!/^\d+$/.test(part) || at >= value.length) throw missing();
      return value.map((item: unknown, place) => (place === at ? put(item, depth + 1) : item));
    }
    if (typeof value !== 'object' || value === null || !(part in value)) throw missing();
    return { ...value, [part]: put((value as Record<string, unknown>)[part], depth + 1) };
  };
  return put(holder, 0);
}

/** The keys of a setting with `keys` in place of `remove` of them from `at`, as `splice_keys` puts them. */
function splicedKeys(before: Param, op: { path: string; at: number; remove: number; keys: Keyframe[] }): Param {
  // A setting that is a number has no keys, and becomes the keys that are put.
  const keys = typeof before === 'number' ? [] : before.keys;
  if (!Number.isInteger(op.at) || !Number.isInteger(op.remove) || op.at < 0 || op.remove < 0 || op.at + op.remove > keys.length) {
    throw new CopyMismatch(`there are no keys ${op.at}–${op.at + op.remove} of ${op.path} in the copy`);
  }
  return { keys: [...keys.slice(0, op.at), ...op.keys, ...keys.slice(op.at + op.remove)] };
}

/** The settings of a clip that take keys: the paths of the engine's catalog (`catalog.json`, `clip`). */
export const CLIP_KEYED = [
  'transform.x', 'transform.y', 'transform.scale', 'transform.rotation', 'transform.opacity',
  'crop.left', 'crop.right', 'crop.top', 'crop.bottom', 'crop.softness',
  'title.size', 'title.x', 'title.y',
  'title.stroke.width', 'title.shadow.x', 'title.shadow.y', 'title.shadow.blur', 'title.background.padding', 'title.background.radius',
] as const;
export type ClipKeyed = (typeof CLIP_KEYED)[number];
/**
 * The settings of the style of a title that take keys, named after `title.` as a path names them: no clip but a title has them,
 * and those of a part of the style (`stroke.width`) only a title that has that part.
 */
export const TITLE_KEYED = [
  'size', 'x', 'y', 'stroke.width', 'shadow.x', 'shadow.y', 'shadow.blur', 'background.padding', 'background.radius',
] as const;
export type TitleKeyed = (typeof TITLE_KEYED)[number];
/** The setting of the style of a title that a path of `CLIP_KEYED` names, or null for a path of the transform or of the crop. */
export function titleSetting(path: string): TitleKeyed | null {
  const name = path.startsWith('title.') ? path.slice('title.'.length) : '';
  return (TITLE_KEYED as readonly string[]).includes(name) ? (name as TitleKeyed) : null;
}
/** The part of the style of a title that holds a setting of it, or null for one of the style itself: the size and the anchor. */
export function titlePartOf(name: TitleKeyed): TitlePart | null {
  const dot = name.indexOf('.');
  return dot < 0 ? null : (name.slice(0, dot) as TitlePart);
}
/** A setting of the style of a title, or undefined where the style has not got the part that holds it. */
export function titleParam(style: TitleStyle, name: TitleKeyed): Param | undefined {
  const part = titlePartOf(name);
  if (part === null) return style[name as 'size' | 'x' | 'y'];
  const holder = style[part] as unknown as Record<string, Param> | undefined;
  return holder === undefined ? undefined : holder[name.slice(part.length + 1)];
}
/** The style of a title with a setting of it given, the rest as it is: null where the style has not got the part that holds it. */
export function withTitleParam(style: TitleStyle, name: TitleKeyed, param: Param): TitleStyle | null {
  const part = titlePartOf(name);
  if (part === null) return { ...style, [name]: param } as TitleStyle;
  const holder = style[part];
  if (holder === undefined) return null;
  return { ...style, [part]: { ...holder, [name.slice(part.length + 1)]: param } } as TitleStyle;
}

/** A clip as the engine keeps its Retime Process: written only where it mixes two pictures, so that a clip set to `nearest` has none. */
function processKept(clip: Clip): Clip {
  if (clip.retime_process !== 'nearest') return clip;
  const { retime_process: _nearest, ...rest } = clip;
  return rest;
}
/** A clip whose name of its own was taken away (`name: null`) is written without one, as the engine writes it. */
function nameKept(clip: Clip): Clip {
  if (clip.name != null) return clip;
  const { name: _none, ...rest } = clip;
  return rest;
}

/**
 * A clip made to play as `retime` says, as the engine keeps it (`set_retime`): one speed point at frame 0 that
 * plays is the `speed` and `reverse` of the clip, with no speed points; any other is its speed points, beside a
 * speed of 1/1, forward; none is the speed of the source, forward. The engine's checks are not copied.
 */
function retimed(clip: Clip, retime: Retime | null, length: number | undefined): Clip {
  const { retime: _before, ...rest } = clip;
  const lasting = length === undefined ? rest : { ...rest, length };
  const only = retime?.points.length === 1 && retime.points[0].frame === 0 && retime.points[0].speed.num !== 0 ? retime.points[0].speed : null;
  if (retime === null) return { ...lasting, speed: { num: 1, den: 1 }, reverse: false };
  if (only) return { ...lasting, speed: { num: Math.abs(only.num), den: only.den }, reverse: only.num < 0 };
  return { ...lasting, speed: { num: 1, den: 1 }, reverse: false, retime };
}
/** A clip with the setting at one of the paths of `CLIP_KEYED` changed (`set_clip_keys`, `splice_clip_keys`). */
function withClipSetting(clip: Clip, path: string, change: (before: Param) => Param): Clip {
  const missing = () => new CopyMismatch(`there is no setting ${path} of clip ${clip.id} in the copy`);
  if (!(CLIP_KEYED as readonly string[]).includes(path)) throw missing();
  const styled = titleSetting(path);
  if (styled) {
    // The style of a title is in its source: a clip of media or a colour has no such setting, as the engine refuses it, and
    // a title without the part of its style that holds a setting (`title.stroke.width` of one with no outline) has not got it.
    const source = clip.source;
    if (source.kind !== 'title') throw missing();
    const before = titleParam(source.style, styled);
    if (before === undefined) throw missing();
    const style = withTitleParam(source.style, styled, change(before));
    if (style === null) throw missing();
    return { ...clip, source: { ...source, style } };
  }
  // A clip that a client built may say nothing of its crop: it has none.
  return settingPut({ ...clip, crop: clip.crop ?? NO_CROP }, path, change, `clip ${clip.id}`) as Clip;
}

/**
 * Change the composition of clip `at.clip` of timeline `at.timeline`; its links are put in order after.
 * A clip that has none is not one whose composition the engine changed.
 */
function inFusion(project: Project, at: { timeline: string; clip: string }, change: (composition: Composition) => Composition): Project {
  return inTimeline(project, at.timeline, timeline => inClip(timeline, at.clip, clip => {
    if (clip.fusion === undefined) throw new CopyMismatch(`clip ${clip.id} has no composition in the copy`);
    const changed = change(clip.fusion);
    return { ...clip, fusion: { ...changed, links: sortFusionLinks(changed.links) } };
  }));
}

/** Put links into a composition, each in place of the link its input had. */
function fusionLinked(links: readonly FusionLink[], added: readonly FusionLink[]): FusionLink[] {
  let all = [...links];
  for (const link of added) all = [...all.filter(each => each.to !== link.to || each.input !== link.input), link];
  return all;
}

function fusionNodeAt(composition: Composition, id: string): number {
  const at = composition.nodes.findIndex(node => node.id === id);
  if (at < 0) throw new CopyMismatch(`there is no node ${id} in the composition of the copy`);
  return at;
}

/**
 * A composition with the setting at `path` changed (`set_fusion_keys`, `splice_fusion_keys`): the id of a
 * node, a dot, and the path of a number or of keys in the node's `params`.
 */
function withFusionSetting(composition: Composition, path: string, change: (before: Param) => Param): Composition {
  const dot = path.indexOf('.');
  if (dot < 0) throw new CopyMismatch(`there is no setting ${path} of the composition in the copy`);
  const at = fusionNodeAt(composition, path.slice(0, dot));
  const node = composition.nodes[at];
  const params = settingPut(node.params, path.slice(dot + 1), change, `node ${node.id}`);
  return { ...composition, nodes: replaced(composition.nodes, at, { ...node, params } as FusionNode) };
}

/** The marks of a clip for the render cache as the engine writes them: the defaults left out, and none where it marks nothing. */
export function writtenClipCache(cache: ClipCache): ClipCache | undefined {
  const written: ClipCache = {};
  if (cache.fusion_output !== undefined && cache.fusion_output !== 'auto') written.fusion_output = cache.fusion_output;
  if (cache.color_output === true) written.color_output = true;
  return Object.keys(written).length === 0 ? undefined : written;
}

/** The settings of the render cache as the engine writes them: the defaults left out, and none where all are the defaults. */
export function writtenCacheSettings(settings: CacheSettings): CacheSettings | undefined {
  const written: CacheSettings = {};
  if (settings.mode !== undefined && settings.mode !== 'smart') written.mode = settings.mode;
  if (settings.format !== undefined && settings.format !== 'lossless') written.format = settings.format;
  if (settings.user_transitions === true) written.user_transitions = true;
  if (settings.user_composites === true) written.user_composites = true;
  if (settings.user_fusion_effects === false) written.user_fusion_effects = false;
  return Object.keys(written).length === 0 ? undefined : written;
}

/** The effects of a version as the engine keeps them: each group only where it is set, and none where no group is. */
export function writtenEffects(effects: PhotoEffects): PhotoEffects | undefined {
  const written: PhotoEffects = {};
  if (effects.sharpen != null) written.sharpen = effects.sharpen;
  if (effects.noise != null) written.noise = effects.noise;
  if (effects.vignette != null) written.vignette = effects.vignette;
  if (effects.grain != null) written.grain = effects.grain;
  return Object.keys(written).length === 0 ? undefined : written;
}

/** A transition with what `set_transition` gives it: `smooth: null` takes the settings of a Smooth Cut away. */
function transitionSet(transition: Transition, op: Extract<Op, { op: 'set_transition' }>): Transition {
  const changed = patched(transition, op, ['kind', 'length', 'align', 'fade_in_level_db', 'fade_out_level_db']);
  if (op.smooth === undefined) return changed;
  const { smooth: _before, ...rest } = changed;
  return op.smooth === null ? rest : { ...rest, smooth: op.smooth };
}

/** A subtitle with what `set_cue` gives it: a start, a length or a text given without words takes its words away, as the engine does. */
function cueSet(cue: Cue, op: Extract<Op, { op: 'set_cue' }>): Cue {
  const { words: before, ...changed } = patched(cue, op, ['start', 'length', 'text']);
  const moved = op.start != null || op.length != null || op.text != null;
  const words = op.words ?? (moved ? undefined : before);
  return words === undefined || words.length === 0 ? changed : { ...changed, words };
}

/** The fields that `set_media_ai`, `set_clip_ai` and `set_project_ai` set, each in place of what is there. */
const MEDIA_AI_FIELDS = ['transcript', 'people', 'sound', 'beats', 'super_scale', 'scaled'] as const;
const CLIP_AI_FIELDS = ['motion', 'sound'] as const;
const PROJECT_AI_FIELDS = [
  'speakers', 'voices', 'people', 'faces', 'subtitles', 'speaker_detection', 'auto_bins', 'frame_interpolation', 'output_super_scale',
] as const;

/** What a thing holds of the AI features with each of `fields` that an operation gives in place of the one there: `null` takes it away. */
function aiWith<T>(ai: object | undefined, op: object, fields: readonly string[]): T {
  const written: Record<string, unknown> = { ...ai };
  const given = op as Record<string, unknown>;
  for (const field of fields) {
    if (given[field] === undefined) continue;
    if (given[field] === null) delete written[field];
    else written[field] = given[field];
  }
  return written as unknown as T;
}

/** Media with what `set_media_ai` gives it, as the engine writes it: no `ai` where it then holds nothing. `scaled` is set as a proxy is. */
function mediaWithAi(media: Media, op: Extract<Op, { op: 'set_media_ai' }>): Media {
  const { ai: before, ...rest } = media;
  const ai = keptMediaAi(aiWith<MediaAi>(before, op, MEDIA_AI_FIELDS));
  return ai === undefined ? rest : { ...rest, ai };
}

/** A clip with what `set_clip_ai` gives it, as the engine writes it: no `ai` where it then sets nothing. */
function clipWithAi(clip: Clip, op: Extract<Op, { op: 'set_clip_ai' }>): Clip {
  const { ai: before, ...rest } = clip;
  const ai = keptClipAi(aiWith<ClipAi>(before, op, CLIP_AI_FIELDS));
  return ai === undefined ? rest : { ...rest, ai };
}

/** The project with what it holds of the AI features changed, as the engine writes it: no `ai` where it then holds nothing. */
function withProjectAi(project: Project, change: (ai: ProjectAi) => ProjectAi): Project {
  const { ai: before, ...rest } = project;
  const ai = keptProjectAi(change(before ?? {}));
  return ai === undefined ? rest : { ...rest, ai };
}

/** A speaker as the engine writes it: no name where it has its default one. */
function keptSpeaker(speaker: Speaker): Speaker {
  if (speaker.name !== '') return speaker;
  const { name: _default, ...rest } = speaker;
  return rest;
}

/** A person as the engine writes it: no name and no role where they are empty. */
function keptPerson(person: Person): Person {
  const written: Person = { ...person };
  if (written.name === '') delete written.name;
  if (written.role === '') delete written.role;
  return written;
}

/** A smart bin as the engine writes it: `all` only where it is false, as one that is left out takes every rule. */
function keptSmartBin(bin: SmartBin): SmartBin {
  if (bin.all !== true) return bin;
  const { all: _every, ...rest } = bin;
  return rest;
}

/** A audio track as the engine writes it once a patch of its strip is merged in: a sound by models taken away (`null`) is none. */
function keptSoundAi(track: ClipTrack): ClipTrack {
  const strip = track.strip as (Omit<Strip, 'sound_ai'> & { sound_ai?: SoundAi | null }) | undefined;
  if (strip === undefined || strip.sound_ai !== null) return track;
  const { sound_ai: _none, ...rest } = strip;
  return { ...track, strip: rest };
}

/** A track with what `set_track_ai` gives it: the style of the captions of a track of subtitles, the category of a audio track. */
function trackWithAi(track: Track, op: Extract<Op, { op: 'set_track_ai' }>): Track {
  if (track.kind === 'subtitle') {
    if (op.caption_style === undefined) return track;
    const { caption_style: _before, ...rest } = track;
    return op.caption_style === null ? rest : { ...rest, caption_style: op.caption_style };
  }
  if (op.category === undefined) return track;
  const { category: _before, ...rest } = track;
  return op.category === null ? rest : { ...rest, category: op.category };
}

/** Mirror only accepted basic operations, preserving all objects outside the changed branch. */
export function applyOp(project: Project, op: Op): Project {
  switch (op.op) {
    case 'add_media': return { ...project, media: inserted(project.media, keptMedia(op.media), op.index) };
    case 'remove_media': return { ...project, media: without(project.media, placeOf(project.media, op.id, 'media')) };
    case 'replace_media': return { ...project, media: replaced(project.media, placeOf(project.media, op.id, 'media'), keptMedia(op.media)) };
    case 'relink_media': {
      const at = placeOf(project.media, op.id, 'media');
      const media = { ...project.media[at], path: op.media.path, identity: op.media.identity };
      return { ...project, media: replaced(project.media, at, media) };
    }
    case 'set_media': {
      const at = placeOf(project.media, op.id, 'media');
      let media = patched(project.media[at], op, ['name', 'bin', 'mark_in', 'mark_out'], ['bin', 'mark_in', 'mark_out']);
      if (op.still != null) {
        if (!media.facts.video) throw new CopyMismatch(`media ${op.id} has no picture`);
        const { still: _old, ...picture } = media.facts.video;
        media = { ...media, facts: { ...media.facts, video: op.still ? { ...picture, still: true } : picture } };
      }
      // The picture as its file is read again (media.refresh); a mirror that is not is left out, as the engine writes it.
      if (op.width != null || op.height != null || op.rotation != null || op.mirror != null) {
        if (!media.facts.video) throw new CopyMismatch(`media ${op.id} has no picture`);
        const { mirror: _mirror, ...picture } = media.facts.video;
        const mirror = op.mirror ?? media.facts.video.mirror ?? false;
        const read = {
          ...picture,
          ...(op.width == null ? {} : { width: op.width }),
          ...(op.height == null ? {} : { height: op.height }),
          ...(op.rotation == null ? {} : { rotation: op.rotation }),
          ...(mirror ? { mirror: true } : {}),
        };
        media = { ...media, facts: { ...media.facts, video: read } };
      }
      return { ...project, media: replaced(project.media, at, media) };
    }
    case 'set_proxy': {
      const at = placeOf(project.media, op.media, 'media');
      const { proxy: _before, ...media } = project.media[at];
      return { ...project, media: replaced(project.media, at, op.proxy == null ? media : { ...media, proxy: op.proxy }) };
    }
    case 'set_media_streams': {
      const at = placeOf(project.media, op.id, 'media');
      const media = project.media[at];
      if (!media.facts.audio) throw new CopyMismatch(`media ${op.id} has no sound`);
      const { layout: _layout, streams: _streams, ...audio } = media.facts.audio;
      const read: AudioFacts = {
        ...audio,
        ...(op.layout == null ? {} : { layout: op.layout }),
        ...(op.streams == null ? {} : { streams: op.streams }),
      };
      return { ...project, media: replaced(project.media, at, { ...media, facts: { ...media.facts, audio: read } }) };
    }
    case 'set_media_timecode': {
      // All are set, whole: one that is null or left out is taken away, and written no more.
      const at = placeOf(project.media, op.id, 'media');
      const media = project.media[at];
      const { timecode: _timecode, reel: _reel, time_reference: _reference, ...facts } = media.facts;
      const read: Facts = {
        ...facts,
        ...(op.timecode == null ? {} : { timecode: keptTimecode(op.timecode) }),
        ...(op.reel == null ? {} : { reel: op.reel }),
        ...(op.time_reference == null ? {} : { time_reference: op.time_reference }),
      };
      return { ...project, media: replaced(project.media, at, { ...media, facts: read }) };
    }
    case 'add_marker': return inMarkers(project, op.timeline, op.clip, markers => {
      if (markers.some(marker => marker.id === op.marker.id)) throw new CopyMismatch(`the copy has a marker ${op.marker.id} already`);
      return [...markers, op.marker];
    });
    case 'remove_marker': return inMarkers(project, op.timeline, op.clip, markers => without(markers, markerAt(markers, op.id)));
    case 'set_marker': return inMarkers(project, op.timeline, op.clip, markers => {
      const at = markerAt(markers, op.id);
      return replaced(markers, at, patched(markers[at], op, ['at', 'length', 'color', 'name', 'note']));
    });
    case 'set_markers': return inMarkers(project, op.timeline, op.clip, () => op.markers);
    case 'add_bin': return { ...project, bins: inserted(project.bins, op.bin, op.index) };
    case 'remove_bin': return { ...project, bins: without(project.bins, placeOf(project.bins, op.id, 'bin')) };
    case 'set_bin': {
      const at = placeOf(project.bins, op.id, 'bin');
      return { ...project, bins: replaced(project.bins, at, patched(project.bins[at], op, ['name', 'parent'], ['parent'])) };
    }
    case 'add_timeline': return { ...project, timelines: inserted(project.timelines, keptTimeline(op.timeline), op.index) };
    case 'remove_timeline': return { ...project, timelines: without(project.timelines, placeOf(project.timelines, op.id, 'timeline')) };
    case 'set_timeline':
      // Retiming a nested source also changes marks and source offsets in its parents.
      if (op.rate && project.timelines.some(t => t.tracks.some(track => track.kind !== 'subtitle' &&
        track.clips.some(clip => clip.source.kind === 'nested' && clip.source.timeline === op.id)))) {
        throw new CopyMismatch('Reload nested source offsets after timeline rate changes');
      }
      return inTimeline(project, op.id, timeline => withStart(patched(timeline, op, ['name', 'rate', 'width', 'height', 'sample_rate', 'start_timecode', 'multicam'])));
    case 'add_track': return inTimeline(project, op.timeline, timeline => ({ ...timeline, tracks: inserted(timeline.tracks, keptTrack(op.track), op.index) }));
    case 'remove_track': return inTimeline(project, op.timeline, timeline => ({ ...timeline, tracks: without(timeline.tracks, placeOf(timeline.tracks, op.id, 'track')) }));
    case 'move_track': return inTimeline(project, op.timeline, timeline => {
      const tracks = [...timeline.tracks]; const at = placeOf(tracks, op.id, 'track');
      if (!Number.isInteger(op.index) || op.index < 0 || op.index >= tracks.length) throw new Error('Track index out of range.');
      tracks.splice(op.index, 0, tracks.splice(at, 1)[0]); return { ...timeline, tracks };
    });
    case 'set_track': return inTimeline(project, op.timeline, timeline => inTrack(timeline, placeOf(timeline.tracks, op.id, 'track'), track => {
      const next = patched(track, op, ['name', 'enabled', 'locked', ...(track.kind === 'subtitle' ? ['language'] : []), ...(track.kind === 'audio' ? ['mute', 'solo', 'solo_safe'] : [])]);
      if ('color' in op) {
        if (op.color == null) delete next.color;
        else next.color = op.color;
      }
      return next;
    }));
    case 'insert_clip': return inTimeline(project, op.timeline, timeline => inClips(timeline, placeOf(timeline.tracks, op.track, 'track'), clips => put(clips, keptClip(op.clip))));
    case 'remove_clip': return inTimeline(project, op.timeline, timeline => {
      const [track, at] = clipAt(timeline, op.id);
      return inClips(timeline, track, clips => without(clips, at));
    });
    case 'move_clip': return inTimeline(project, op.timeline, timeline => {
      const [from, at] = clipAt(timeline, op.id);
      const to = placeOf(timeline.tracks, op.track, 'track');
      const moved = { ...clipTrack(timeline.tracks[from]).clips[at], start: op.start };
      const taken = inClips(timeline, from, clips => without(clips, at));
      return inClips(taken, to, clips => put(clips, moved));
    });
    case 'shift_clips': return inTimeline(project, op.timeline, timeline => {
      const at = placeOf(timeline.tracks, op.track, 'track');
      const ids = new Set(op.clips);
      return inClips(timeline, at, clips => {
        for (const id of ids) placeOf(clips, id, 'clip');
        return clips.map(clip => ids.has(clip.id) ? { ...clip, start: clip.start + op.by } : clip);
      });
    });
    case 'trim_clip': return inTimeline(project, op.timeline, timeline => {
      const [track, at] = clipAt(timeline, op.id);
      return inClips(timeline, track, clips => {
        const clip = clips[at];
        // Whatever it is cut from, media or a track of another timeline, it begins at a place in it (ops.rs `trim_clip`).
        const source = (clip.source.kind === 'media' || clip.source.kind === 'nested') && op.source_in != null ? { ...clip.source, in: op.source_in } : clip.source;
        return put(without(clips, at), { ...clip, source, start: op.start, length: op.length });
      });
    });
    case 'set_clip': return inTimeline(project, op.timeline, timeline => {
      const [track, at] = clipAt(timeline, op.id);
      return inClips(timeline, track, clips => replaced(clips, at, nameKept(processKept(patched(clips[at], op,
        ['enabled', 'speed', 'reverse', 'link', 'transform', 'crop', 'composite', 'retime_process', 'gain_db', 'pan', 'fade_in', 'fade_out', 'audio_fade_in', 'audio_fade_out', 'eq', 'effects', 'pitch_correction', 'pitch', 'channels', 'source', 'name'],
        ['link', 'audio_fade_in', 'audio_fade_out', 'channels', 'name'])))));
    });
    case 'add_transition': return inTimeline(project, op.timeline, timeline => inTrack(timeline, placeOf(timeline.tracks, op.track, 'track'), track => {
      const to = clipTrack(track);
      return ordered({ ...to, transitions: [...to.transitions, op.transition] });
    }));
    case 'remove_transition': return inTimeline(project, op.timeline, timeline => inTransition(timeline, op.id, (items, at) => without(items, at)));
    case 'set_transition': return inTimeline(project, op.timeline, timeline => inTransition(timeline, op.id, (items, at) => replaced(items, at, transitionSet(items[at], op))));
    case 'add_cue': return inTimeline(project, op.timeline, timeline => inTrack(timeline, placeOf(timeline.tracks, op.track, 'track'), track => {
      if (track.kind !== 'subtitle') throw new CopyMismatch(`track ${track.id} holds no subtitles`);
      return ordered({ ...track, cues: [...track.cues, keptCue(op.cue)] });
    }));
    case 'shift_cues': return inTimeline(project, op.timeline, timeline => inTrack(timeline, placeOf(timeline.tracks, op.track, 'track'), track => {
      if (track.kind !== 'subtitle') throw new CopyMismatch(`track ${track.id} holds no subtitles`);
      const ids = new Set(op.cues);
      for (const id of ids) placeOf(track.cues, id, 'cue');
      return ordered({ ...track, cues: track.cues.map(cue => ids.has(cue.id) ? { ...cue, start: cue.start + op.by } : cue) });
    }));
    case 'remove_cue': return inTimeline(project, op.timeline, timeline => inCue(timeline, op.id, (items, at) => without(items, at)));
    case 'set_cue': return inTimeline(project, op.timeline, timeline => inCue(timeline, op.id, (items, at) => replaced(items, at, cueSet(items[at], op))));
    case 'add_node': return inGrade(project, op.grade, grade => ({
      nodes: inserted(grade.nodes, op.node, op.index),
      links: linked(grade.links, op.links ?? []),
    }));
    case 'remove_node': return inGrade(project, op.grade, grade => {
      const at = nodeAt(grade, op.id);
      const links = op.links ?? bridge(grade, op.id);
      return { nodes: without(grade.nodes, at), links: [...grade.links.filter(link => link.from !== op.id && link.to !== op.id), ...links] };
    });
    case 'connect': return inGrade(project, op.grade, grade => ({ ...grade, links: linked(grade.links, [op.link]) }));
    case 'disconnect': return inGrade(project, op.grade, grade => {
      const at = grade.links.findIndex(link => sameInput(link, op));
      if (at < 0) throw new CopyMismatch(`there is no link into input ${op.input} of ${op.kind} of ${op.to} in the copy`);
      return { ...grade, links: without(grade.links, at) };
    });
    case 'set_node': return inGrade(project, op.grade, grade => {
      const at = nodeAt(grade, op.id);
      return { ...grade, nodes: replaced(grade.nodes, at, setNode(grade.nodes[at], op)) };
    });
    case 'set_keys': return inGrade(project, op.grade, grade => {
      const at = nodeAt(grade, op.id);
      return { ...grade, nodes: replaced(grade.nodes, at, withSetting(grade.nodes[at], op.path, () => op.param)) };
    });
    case 'splice_keys': return inGrade(project, op.grade, grade => {
      const at = nodeAt(grade, op.id);
      const spliced = withSetting(grade.nodes[at], op.path, before => splicedKeys(before, op));
      return { ...grade, nodes: replaced(grade.nodes, at, spliced) };
    });
    case 'set_clip_keys': return inTimeline(project, op.timeline, timeline => {
      const [track, at] = clipAt(timeline, op.id);
      return inClips(timeline, track, clips => replaced(clips, at, withClipSetting(clips[at], op.path, () => op.param)));
    });
    case 'splice_clip_keys': return inTimeline(project, op.timeline, timeline => {
      const [track, at] = clipAt(timeline, op.id);
      return inClips(timeline, track, clips => replaced(clips, at, withClipSetting(clips[at], op.path, before => splicedKeys(before, op))));
    });
    case 'set_retime': return inTimeline(project, op.timeline, timeline => {
      const [track, at] = clipAt(timeline, op.id);
      return inClips(timeline, track, clips => replaced(clips, at, retimed(clips[at], op.retime, op.length)));
    });
    case 'set_grade': return inGrade(project, op.grade, () => op.value);
    case 'set_fusion': return inTimeline(project, op.timeline, timeline => inClip(timeline, op.clip, clip => {
      // A clip that has no composition is written without the field, as the engine writes it.
      const { fusion: _before, ...rest } = clip;
      return op.value === null ? rest : { ...rest, fusion: { ...op.value, links: sortFusionLinks(op.value.links) } };
    }));
    case 'add_fusion_node': return inFusion(project, op, composition => ({
      nodes: inserted(composition.nodes, op.node, op.index),
      links: fusionLinked(composition.links, op.links ?? []),
    }));
    case 'remove_fusion_node': return inFusion(project, op, composition => {
      const at = fusionNodeAt(composition, op.id);
      // Nothing is linked in the place of a node of a composition, but the links that the operation gives.
      const others = composition.links.filter(link => link.from !== op.id && link.to !== op.id);
      return { nodes: without(composition.nodes, at), links: [...others, ...(op.links ?? [])] };
    });
    case 'connect_fusion': return inFusion(project, op, composition => ({ ...composition, links: fusionLinked(composition.links, [op.link]) }));
    case 'disconnect_fusion': return inFusion(project, op, composition => {
      const at = composition.links.findIndex(link => link.to === op.to && link.input === op.input);
      if (at < 0) throw new CopyMismatch(`there is no link into the input ${op.input} of ${op.to} in the copy`);
      return { ...composition, links: without(composition.links, at) };
    });
    case 'set_fusion_node': return inFusion(project, op, composition => {
      const at = fusionNodeAt(composition, op.id);
      // `pos: null` puts a node back where the editor lays it out; left out, it stays.
      const changed = patched(composition.nodes[at], op, ['label', 'pass_through', 'pos'], ['pos']);
      const node = op.params == null ? changed
        : { ...changed, params: settledParts(changed.kind, settledFollow(mergePatch(changed.params, op.params))) } as FusionNode;
      return { ...composition, nodes: replaced(composition.nodes, at, node) };
    });
    case 'set_fusion_keys': return inFusion(project, op, composition => withFusionSetting(composition, op.path, () => op.param));
    case 'splice_fusion_keys': return inFusion(project, op, composition => withFusionSetting(composition, op.path, before => splicedKeys(before, op)));
    case 'set_stabilize': return inTimeline(project, op.timeline, timeline => inClip(timeline, op.clip, clip => {
      // Set whole, as the engine sets it; a clip that has none is written without the field.
      const { stabilize: _before, ...rest } = clip;
      return op.value === null ? rest : { ...rest, stabilize: op.value };
    }));
    case 'set_stabilize_settings': return inTimeline(project, op.timeline, timeline => inClip(timeline, op.clip, clip => {
      // The controls given merged into the stabilizer that the clip has, or the one it is given at first; the analysis is kept
      // as it is, the same object, as the engine keeps it.
      const stabilize: Stabilize = patched<Stabilize>(clip.stabilize ?? DEFAULT_STABILIZE, op.settings, STABILIZE_CONTROLS);
      return { ...clip, stabilize };
    }));
    case 'add_group': return { ...project, groups: inserted(project.groups, { ...op.group, pre: kept(op.group.pre), post: kept(op.group.post) }, op.index) };
    case 'remove_group': return { ...project, groups: without(project.groups, placeOf(project.groups, op.id, 'group')) };
    case 'set_group': return inGroup(project, op.id, group => patched(group, op, ['name']));
    case 'set_clip_group': return inTimeline(project, op.timeline, timeline => inClip(timeline, op.clip, clip => ({ ...clip, group: op.group ?? null })));
    case 'set_clip_raw': return inTimeline(project, op.timeline, timeline => inClip(timeline, op.clip, clip => clipWithRaw(clip, op.raw)));
    case 'set_media_raw': {
      const at = placeOf(project.media, op.id, 'media');
      return { ...project, media: replaced(project.media, at, mediaWithRaw(project.media[at], op.raw)) };
    }
    case 'set_raw_default': {
      // The default of a source is set whole, and one of nothing is none; a project that sets none keeps no `raw`.
      const next = { ...project };
      const raw = { ...(project.raw ?? {}) };
      if (op.raw === null || Object.keys(op.raw).length === 0) delete raw[op.source];
      else raw[op.source] = structuredClone(op.raw);
      if (Object.keys(raw).length === 0) delete next.raw;
      else next.raw = raw;
      return next;
    }
    case 'set_clip_cache': return inTimeline(project, op.timeline, timeline => inClip(timeline, op.clip, clip => {
      // Set whole, as the engine sets it; a clip that marks nothing is written without the field.
      const { cache: _before, ...rest } = clip;
      const cache = writtenClipCache(op.cache);
      return cache === undefined ? rest : { ...rest, cache };
    }));
    case 'set_cache_settings': {
      const { cache: _before, ...rest } = project;
      const cache = writtenCacheSettings(op.settings);
      return cache === undefined ? rest : { ...rest, cache };
    }
    case 'set_color_settings': return { ...project, color: mergePatch(keptColor(project), op.settings) as ColorSettings };
    case 'set_media_audio': {
      const at = placeOf(project.media, op.id, 'media');
      const media = { ...project.media[at] };
      if (op.config === null) delete media.audio_config;
      else media.audio_config = structuredClone(op.config);
      return { ...project, media: replaced(project.media, at, media) };
    }
    case 'set_media_slate': {
      const at = placeOf(project.media, op.id, 'media');
      const { slate: old, ...media } = project.media[at];
      const slate: Slate = { ...old };
      for (const field of ['camera', 'angle', 'scene', 'shot', 'take'] as const) {
        const value = op[field];
        if (value === null) delete slate[field];
        else if (value !== undefined) slate[field] = value;
      }
      // Media with no field set has no slate at all, as the engine writes it.
      return { ...project, media: replaced(project.media, at, Object.keys(slate).length === 0 ? media : { ...media, slate }) };
    }
    case 'set_media_color': {
      const at = placeOf(project.media, op.id, 'media');
      const media = project.media[at];
      // A pair of LUTs is set whole, a LUT left out as none, as the engine reads it.
      const set = op.lut ? { ...op, lut: { '1d': op.lut['1d'] ?? null, '3d': op.lut['3d'] ?? null } } : op;
      const override = patched(keptOverride(media), set, ['input', 'levels', 'lut', 'inverse_drt'], ['input']);
      return { ...project, media: replaced(project.media, at, { ...media, color_override: override }) };
    }
    case 'set_track_audio': return inTimeline(project, op.timeline, timeline => inTrack(timeline, placeOf(timeline.tracks, op.track, 'track'), track => {
      if (track.kind !== 'audio') throw new CopyMismatch(`track ${track.id} holds no sound`);
      return keptSoundAi(mergePatch(track, op.patch) as ClipTrack);
    }));
    case 'add_bus': return inTimeline(project, op.timeline, timeline => ({ ...timeline, buses: inserted(timeline.buses ?? [], op.bus, op.index) }));
    case 'remove_bus': return inTimeline(project, op.timeline, timeline => ({ ...timeline, buses: without(timeline.buses ?? [], placeOf(timeline.buses ?? [], op.id, 'bus')) }));
    case 'set_bus': return inTimeline(project, op.timeline, timeline => ({ ...timeline, buses: patchedIn(timeline.buses ?? [], op.id, 'bus', op.patch) }));
    case 'add_vca': return inTimeline(project, op.timeline, timeline => ({ ...timeline, vcas: inserted(timeline.vcas ?? [], op.vca, op.index) }));
    case 'remove_vca': return inTimeline(project, op.timeline, timeline => ({ ...timeline, vcas: without(timeline.vcas ?? [], placeOf(timeline.vcas ?? [], op.id, 'VCA')) }));
    case 'set_vca': return inTimeline(project, op.timeline, timeline => ({ ...timeline, vcas: patchedIn(timeline.vcas ?? [], op.id, 'VCA', op.patch) }));
    case 'add_track_group': return inTimeline(project, op.timeline, timeline => ({ ...timeline, track_groups: inserted(timeline.track_groups ?? [], op.group, op.index) }));
    case 'remove_track_group': return inTimeline(project, op.timeline, timeline => ({ ...timeline, track_groups: without(timeline.track_groups ?? [], placeOf(timeline.track_groups ?? [], op.id, 'group of tracks')) }));
    case 'set_track_group': return inTimeline(project, op.timeline, timeline => ({ ...timeline, track_groups: patchedIn(timeline.track_groups ?? [], op.id, 'group of tracks', op.patch) }));
    case 'add_insert': return inTimeline(project, op.timeline, timeline => inInserts(timeline, op.of, inserts => inserted(inserts, op.insert, op.index)));
    case 'set_insert': return inTimeline(project, op.timeline, timeline => inInserts(timeline, op.of, inserts => {
      if (!Number.isInteger(op.slot) || op.slot < 0 || op.slot >= inserts.length) throw new CopyMismatch(`there is no insert ${op.slot} in the copy`);
      return op.insert === null ? without(inserts, op.slot) : replaced(inserts, op.slot, op.insert);
    }));
    case 'move_insert': return inTimeline(project, op.timeline, timeline => inInserts(timeline, op.of, inserts => {
      if (![op.from, op.to].every(at => Number.isInteger(at) && at >= 0 && at < inserts.length)) throw new CopyMismatch(`there is no insert ${op.from} or ${op.to} in the copy`);
      return inserted(without(inserts, op.from), inserts[op.from], op.to);
    }));
    case 'set_timeline_audio': return inTimeline(project, op.timeline, timeline => {
      if (timeline.audio === undefined) throw new CopyMismatch(`timeline ${timeline.id} has no settings of sound in the copy`);
      return { ...timeline, audio: mergePatch(timeline.audio, op.patch) as TimelineAudio };
    });
    case 'set_lane': return inTimeline(project, op.timeline, timeline => inLanes(timeline, op.of, lanes => {
      if (op.lane !== null) return { ...lanes, [op.path]: op.lane };
      if (!(op.path in lanes)) throw new CopyMismatch(`there is no lane ${op.path} in the copy`);
      const { [op.path]: _gone, ...rest } = lanes;
      return rest;
    }));
    case 'splice_lane': return inTimeline(project, op.timeline, timeline => inLanes(timeline, op.of, lanes => {
      const lane = lanes[op.path];
      if (lane === undefined) throw new CopyMismatch(`there is no lane ${op.path} in the copy`);
      if (!Number.isInteger(op.at) || !Number.isInteger(op.remove) || op.at < 0 || op.remove < 0 || op.at + op.remove > lane.points.length) {
        throw new CopyMismatch(`there are no points ${op.at}–${op.at + op.remove} of lane ${op.path} in the copy`);
      }
      const points = [...lane.points.slice(0, op.at), ...op.points, ...lane.points.slice(op.at + op.remove)];
      return { ...lanes, [op.path]: { ...lane, points } };
    }));
    case 'add_photos': {
      let photos = [...(project.photos ?? [])];
      let albums = [...(project.albums ?? [])];
      for (const placed of op.photos) {
        const photo = keptPhoto(placed.photo);
        photos = inserted(photos, photo, placed.index);
        for (const place of placed.albums ?? []) {
          const at = placeOf(albums, place.album, 'album');
          albums = replaced(albums, at, { ...albums[at], photos: inserted(albums[at].photos, photo.id, place.at) });
        }
      }
      return withPhotos(project, photos, albums);
    }
    case 'remove_photos': {
      const photos = project.photos ?? [];
      for (const id of op.photos) placeOf(photos, id, 'photo');
      const gone = new Set(op.photos);
      return withPhotos(project, photos.filter(photo => !gone.has(photo.id)),
        (project.albums ?? []).map(album => ({ ...album, photos: album.photos.filter(id => !gone.has(id)) })));
    }
    case 'set_photos': {
      const updates = new Map<string, PhotoChange[]>();
      for (const item of op.photos) {
        const changes = updates.get(item.id);
        if (changes) changes.push(item);
        else updates.set(item.id, [item]);
      }
      const photos = (project.photos ?? []).map(photo => {
        const changes = updates.get(photo.id);
        if (!changes) return photo;
        updates.delete(photo.id);
        return changes.reduce<Photo>((before, change) => keptPhotoDetails(patched(before, change,
          ['rating', 'flag', 'label', 'keywords', 'title', 'caption', 'time', 'place', 'live_video'],
          ['label', 'time', 'place', 'live_video'])), photo);
      });
      if (updates.size) throw new CopyMismatch('Unknown photo ' + updates.keys().next().value);
      return withPhotos(project, photos, project.albums ?? []);
    }
    case 'set_photo_frame': return inPhoto(project, op.photo, photo => ({
      ...photo, versions: replaced(photo.versions, photo.version, { ...currentLook(photo), frame: op.frame }),
    }));
    case 'set_photo_lens': return inPhoto(project, op.photo, photo => ({
      ...photo, versions: replaced(photo.versions, photo.version, keptLookMedia({ ...currentLook(photo), lens: op.lens ?? undefined })),
    }));
    case 'add_version': return inPhoto(project, op.photo, photo => {
      const look = op.look == null ? { ...currentLook(photo), name: newVersionName(photo) } : keptLook(op.look);
      const index = op.index ?? photo.versions.length;
      return { ...photo, versions: inserted(photo.versions, look, index), version: index <= photo.version ? photo.version + 1 : photo.version };
    });
    case 'remove_version': return inPhoto(project, op.photo, photo => {
      const index = versionOf(photo, op.index);
      if (index === photo.version) throw new CopyMismatch(`version ${index} of photo ${photo.id} is its current one`);
      return { ...photo, versions: without(photo.versions, index), version: index < photo.version ? photo.version - 1 : photo.version };
    });
    case 'set_version': return inPhoto(project, op.photo, photo => {
      const index = versionOf(photo, op.index);
      const look = keptLookMedia(patched(photo.versions[index], op, ['name', 'media', 'live_video', 'preset'], ['media', 'live_video', 'preset']));
      return { ...photo, versions: replaced(photo.versions, index, look) };
    });
    case 'choose_version': return inPhoto(project, op.photo, photo => ({ ...photo, version: versionOf(photo, op.index) }));
    case 'set_photo_raw': return inPhoto(project, op.photo, photo => ({
      ...photo, versions: replaced(photo.versions, photo.version, lookWithRaw(currentLook(photo), op.raw)),
    }));
    // The layers, the selection and the effects of the current version, as the engine keeps them (PROTOCOL.md, "Layers of photos").
    case 'add_layer': return inPhoto(project, op.photo, photo => inCurrentLook(photo, (look) => {
      const layers = look.layers ?? [];
      const layer = keptLayer(op.layer);
      if (layer.content.kind === 'grade') throw new CopyMismatch(`the grade layer of photo ${photo.id} is not added`);
      if (layer.id !== '' && layers.some(each => each.id === layer.id)) throw new CopyMismatch(`the copy has a layer ${layer.id} already`);
      return withLayers(look, layersWith(layers, layer, op.index));
    }));
    case 'remove_layer': return inPhoto(project, op.photo, photo => inCurrentLook(photo, look => withLayers(look, layersWithout(look.layers ?? [], op.layer))));
    case 'set_layer': return inPhoto(project, op.photo, photo => inLayer(photo, op.layer, layer => layerSet(layer, op)));
    case 'move_layer': return inPhoto(project, op.photo, photo => inCurrentLook(photo, (look) => {
      const layers = look.layers ?? [];
      const at = placeOf(layers, op.layer, 'layer');
      return withLayers(look, inserted(without(layers, at), layers[at], op.index));
    }));
    case 'set_photo_selection': return inPhoto(project, op.photo, photo => inCurrentLook(photo, look => keptLookMedia({ ...look, selection: op.selection ?? undefined })));
    case 'set_photo_effects': return inPhoto(project, op.photo, photo => inCurrentLook(photo, look => keptLookMedia({
      ...look, effects: op.effects == null ? undefined : writtenEffects(op.effects),
    })));
    case 'add_album': {
      const albums = project.albums ?? [];
      const album = keptAlbum(op.album);
      const parent = albumParent(album);
      if (parent !== null) placeOf(albums, parent, 'album');
      const beside = albums.filter(each => albumParent(each) === parent).length;
      const at = albumPlace(albums, parent, albumIndex(op.index ?? beside, beside));
      const tree = [album, ...(op.descendants ?? []).map(keptAlbum)];
      return withPhotos(project, project.photos ?? [], orderAlbums([...albums.slice(0, at), ...tree, ...albums.slice(at)]));
    }
    case 'remove_album': {
      const albums = project.albums ?? [];
      const at = placeOf(albums, op.id, 'album');
      return withPhotos(project, project.photos ?? [], [...albums.slice(0, at), ...albums.slice(albumSubtreeEnd(albums, at))]);
    }
    case 'set_album': return inAlbum(project, op.id, album => patched(album, op, ['name', 'photos']));
    case 'move_album': {
      const albums = project.albums ?? [];
      const at = placeOf(albums, op.id, 'album');
      const end = albumSubtreeEnd(albums, at);
      const parent = op.parent === undefined ? albumParent(albums[at]) : op.parent;
      const tree = albums.slice(at, end);
      const rest = [...albums.slice(0, at), ...albums.slice(end)];
      if (parent !== null) placeOf(rest, parent, 'album outside the one moved');
      const beside = rest.filter(each => albumParent(each) === parent).length;
      const place = albumPlace(rest, parent, albumIndex(op.index, beside));
      const moved = [keptAlbum({ ...tree[0], parent }), ...tree.slice(1)];
      return withPhotos(project, project.photos ?? [], orderAlbums([...rest.slice(0, place), ...moved, ...rest.slice(place)]));
    }
    case 'put_photos': return inAlbum(project, op.album, album => {
      const at = op.at ?? album.photos.length;
      if (!Number.isInteger(at) || at < 0 || at > album.photos.length) throw new CopyMismatch(`index ${at} is past the end of album ${album.id}`);
      return { ...album, photos: [...album.photos.slice(0, at), ...op.photos, ...album.photos.slice(at)] };
    });
    case 'take_photos': return inAlbum(project, op.album, album => {
      const taken = new Set(op.photos);
      return { ...album, photos: album.photos.filter(id => !taken.has(id)) };
    });
    case 'move_photos': return inAlbum(project, op.album, album => {
      const moving = new Set(op.photos);
      const rest = album.photos.filter(id => !moving.has(id));
      if (!Number.isInteger(op.at) || op.at < 0 || op.at > rest.length) throw new CopyMismatch(`index ${op.at} is past the end of album ${album.id}`);
      return { ...album, photos: [...rest.slice(0, op.at), ...op.photos, ...rest.slice(op.at)] };
    });
    // The AI features of video (PROTOCOL.md, "Operations of video AI"), written as the engine writes them.
    case 'set_media_ai': {
      const at = placeOf(project.media, op.id, 'media');
      return { ...project, media: replaced(project.media, at, mediaWithAi(project.media[at], op)) };
    }
    case 'set_clip_ai': return inTimeline(project, op.timeline, timeline => inClip(timeline, op.clip, clip => clipWithAi(clip, op)));
    case 'set_project_ai': return withProjectAi(project, ai => aiWith<ProjectAi>(ai, op, PROJECT_AI_FIELDS));
    case 'set_speaker': return withProjectAi(project, (ai) => {
      const speakers = ai.speakers ?? [];
      const at = placeOf(speakers, op.id, 'speaker');
      return { ...ai, speakers: replaced(speakers, at, keptSpeaker({ ...speakers[at], name: op.name })) };
    });
    case 'set_person': return withProjectAi(project, (ai) => {
      const people = ai.people ?? [];
      const at = placeOf(people, op.id, 'person');
      return { ...ai, people: replaced(people, at, keptPerson(patched(people[at], op, ['name', 'role']))) };
    });
    case 'add_smart_bin': return withProjectAi(project, ai => ({ ...ai, smart_bins: inserted(ai.smart_bins ?? [], keptSmartBin(op.bin), op.index) }));
    case 'remove_smart_bin': return withProjectAi(project, (ai) => {
      const bins = ai.smart_bins ?? [];
      return { ...ai, smart_bins: without(bins, placeOf(bins, op.id, 'smart bin')) };
    });
    case 'set_smart_bin': return withProjectAi(project, (ai) => {
      const bins = ai.smart_bins ?? [];
      const at = placeOf(bins, op.id, 'smart bin');
      return { ...ai, smart_bins: replaced(bins, at, keptSmartBin(patched(bins[at], op, ['name', 'all', 'rules']))) };
    });
    case 'set_track_ai': return inTimeline(project, op.timeline, timeline => inTrack(timeline, placeOf(timeline.tracks, op.track, 'track'), track => trackWithAi(track, op)));
    default: throw new CopyMismatch(`the operation ${(op as { op: unknown }).op} is not known to the copy`);
  }
}

/** Apply a change that the engine told of: its `next_id` first, then each of its operations in order. */
export function applyChange(project: Project, change: Pick<ProjectChanged, 'done' | 'next_id'>): Project {
  let changed: Project = { ...project, next_id: change.next_id };
  for (const op of change.done) changed = applyOp(changed, op);
  return changed;
}

/** Whether the copy is kept by an engine that answers. */
export type CopyStatus = 'connected' | 'disconnected';

/** How the view of the engine stands in the window. */
export type ViewState =
  | { state: 'none' }
  | { state: 'attached'; adapter: string | null; backend: string | null }
  | { state: 'unsupported'; reason: 'unsupported' | 'headless' };

/** What the page knows of the engine at one moment. A new object whenever anything in it changed. */
export interface StudioSnapshot {
  status: CopyStatus;
  /** The session of the engine that the copy was fetched from, or null before any was opened. */
  session: number | null;
  /** The revision of the copy, or null before it was fetched. */
  revision: number | null;
  /**
   * The project copy, cleared when the engine exits and null before it is fetched,
   * and from the moment another engine is opened until its project is.
   */
  project: Project | null;
  /** What the transport told last, or null before it told anything. */
  transports: { source: SourceTransportState | null; timeline: TimelineTransportState | null };
  /** How the proxy of each media item is being made, as the engine told last, by the media. */
  proxies: Readonly<Record<string, ProxyEvent>>;
  views: Record<Monitor, ViewState>;
  /** What went wrong last: an error of the engine, or a fetch that failed. Null where nothing did. */
  error: string | null;
  /** Whether the headless engine of an agent is being asked to yield the project, until it is opened. */
  takingOver: boolean;
  /** Recovery warnings survive the initial project fetch, and belong only to this engine session. */
  recoveredJournals?: EngineErrorNotice[];
  saveFailure?: string | null;
  /** What the engine told of the last grade that it does not draw without a graphics card: `error` is its message while it is the last error. */
  softwareGrade?: EngineErrorNotice;
}

const NOTHING: StudioSnapshot = {
  status: 'disconnected', session: null, revision: null, project: null, transports: { source: null, timeline: null }, proxies: {}, views: { source: { state: 'none' }, timeline: { state: 'none' } },
  error: null, takingOver: false,
};

/** How long the copy waits before it fetches the project again after a fetch failed: twice as long each time, up to 5 s. */
const RETRY_FIRST_MS = 250;
const RETRY_MOST_MS = 5_000;

/**
 * The page's copy of the project, kept as the engine tells it.
 *
 * It fetches the project with `project.get` whenever an engine is opened (also again, as after the
 * page was loaded again), and then applies each `project.changed` whose revision is one above its
 * own, or whose `base` is its own (the changes of a gesture, told together). One at or below its own is passed over; one that skips a revision, or that the copy cannot
 * apply, makes it fetch the project again. What is told while it fetches is applied after the
 * fetch, from the revision that the fetch answered. A fetch that fails is tried again, a little
 * later each time, while the engine is open. It also keeps what the transport, the proxies and the
 * view told last.
 *
 * It is a store for `useSyncExternalStore(copy.subscribe, copy.getSnapshot)`.
 */
export class ProjectCopy {
  private snapshot: StudioSnapshot = NOTHING;
  private readonly listeners = new Set<() => void>();
  private fetching: Promise<void> | null = null;
  private fetchAgain = false;
  private readFailure: string | null = null;
  /** What was told while the project was being fetched. */
  private held: ProjectChanged[] = [];
  /** Recovery can be reported by hello before the shell announces its new session. */
  private pendingJournals = new Map<number, EngineErrorNotice[]>();
  /** Counted up whenever an engine is opened or ends, so that a fetch of an earlier one is let go. */
  private epoch = 0;
  /** Whether an engine is open, as the shell told: one was opened, and has not ended. */
  private open = false;
  /** How often a fetch failed in a row, and the fetch that is waited for after it. */
  private failures = 0;
  private retry: ReturnType<typeof setTimeout> | null = null;
  private readonly unsubscribe: () => void;

  constructor(private readonly bridge: Pick<EngineBridge, 'call' | 'onEvent'>) {
    this.unsubscribe = bridge.onEvent(event => this.heard(event));
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };

  readonly getSnapshot = (): StudioSnapshot => this.snapshot;

  /** Stop listening to the engine. The snapshot stays as it is. */
  dispose(): void {
    this.unsubscribe();
    this.listeners.clear();
    this.open = false;
    this.cancelRetry();
  }

  /** Fetch the project anew. A fetch asked for while one is under way is made after it. */
  refetch(): Promise<void> {
    if (this.fetching) {
      this.fetchAgain = true;
      return this.fetching;
    }
    this.cancelRetry();
    this.held = [];
    const epoch = this.epoch;
    this.fetching = (async () => {
      try {
        const got = await callEngine(this.bridge, 'project.get');
        if (epoch !== this.epoch) return;
        let revision = got.revision;
        let project: Project = { ...got.project, next_id: got.next_id };
        for (const change of this.held) {
          if (change.revision <= revision) continue;
          if ((change.base ?? change.revision - 1) !== revision) {
            this.fetchAgain = true;
            break;
          }
          try {
            project = applyChange(project, change);
          } catch {
            this.fetchAgain = true;
            break;
          }
          revision = change.revision;
        }
        this.failures = 0;
        engineChanges.delete(this.bridge.onEvent);
        recentDrags.delete(this.bridge.onEvent);
        this.set({ status: 'connected', revision, project, ...(this.snapshot.error === this.readFailure ? { error: null } : {}) });
        this.readFailure = null;
      } catch (error) {
        if (epoch !== this.epoch) return;
        this.readFailure = error instanceof Error ? error.message : String(error);
        this.set({ status: 'disconnected', error: this.readFailure });
        // The engine is open, and answers again in a moment: a project that is long to read, or a
        // connection that is made again.
        if (this.open && !this.fetchAgain) {
          const wait = Math.min(RETRY_MOST_MS, RETRY_FIRST_MS * 2 ** this.failures);
          this.failures += 1;
          this.retry = setTimeout(() => {
            this.retry = null;
            if (epoch === this.epoch) void this.refetch();
          }, wait);
        }
      } finally {
        this.fetching = null;
        this.held = [];
        if (this.fetchAgain) {
          this.fetchAgain = false;
          void this.refetch();
        }
      }
    })();
    return this.fetching;
  }

  private cancelRetry(): void {
    if (this.retry !== null) clearTimeout(this.retry);
    this.retry = null;
  }

  private set(changed: Partial<StudioSnapshot>): void {
    this.snapshot = { ...this.snapshot, ...changed };
    for (const listener of [...this.listeners]) listener();
  }

  private heard(event: EngineEvent): void {
    // What an engine that was open before the one that is told of last is passed over. A session
    // that comes after it is heard: one that is being opened, or could not be.
    const { session } = this.snapshot;
    if (typeof event.session === 'number' && session !== null && event.session < session) return;
    if (event.kind === 'notification' && event.method === 'engine.error'
      && event.params !== null && typeof event.params === 'object'
      && (event.params as EngineErrorNotice).kind === 'journal'
      && typeof event.session === 'number' && event.session !== session) {
      this.pendingJournals.set(event.session, [...(this.pendingJournals.get(event.session) ?? []), event.params as EngineErrorNotice]);
      return;
    }
    if (event.kind !== 'opened' && event.kind !== 'taking-over' && event.kind !== 'error'
      && typeof event.session === 'number' && session !== null && event.session !== session) return;
    switch (event.kind) {
      case 'opened':
        this.epoch += 1;
        this.open = true;
        this.failures = 0;
        if (event.session !== session) {
          // Another engine, maybe of another project: nothing of the one before is shown of it.
          this.set({
            session: event.session, status: 'disconnected', revision: null, project: null, transports: { source: null, timeline: null }, proxies: {},
            views: { source: { state: 'none' }, timeline: { state: 'none' } }, error: null, takingOver: false,
            saveFailure: null,
            recoveredJournals: this.pendingJournals.get(event.session) ?? [],
          });
          for (const old of this.pendingJournals.keys()) if (old <= event.session) this.pendingJournals.delete(old);
        } else if (this.snapshot.takingOver) this.set({ takingOver: false });
        void this.refetch();
        return;
      case 'exited':
        this.epoch += 1;
        this.open = false;
        this.fetchAgain = false;
        this.cancelRetry();
        this.set({ ...NOTHING, session, saveFailure: this.snapshot.saveFailure, recoveredJournals: [] });
        return;
      case 'taking-over':
        this.set({ takingOver: true });
        return;
      case 'error':
        // An engine that could not be opened is taken over no more.
        this.set({ error: event.message, takingOver: false });
        return;
      case 'attached':
        this.set({ views: { ...this.snapshot.views, [event.monitor]: { state: 'attached', adapter: event.adapter, backend: event.backend } } });
        return;
      case 'unsupported':
        this.set({ views: { ...this.snapshot.views, [event.monitor]: { state: 'unsupported', reason: event.reason } } });
        return;
      case 'notification':
        this.told(event.method, event.params);
        return;
      default:
    }
  }

  private told(method: string, params: unknown): void {
    if (params === null || typeof params !== 'object') return;
    if (method === 'project.changed') this.changed(params as ProjectChanged);
    else if (method === 'transport.state') {
      const state = params as TransportState;
      if (state.monitor === 'source' || state.monitor === 'timeline') {
        this.set({ transports: { ...this.snapshot.transports, [state.monitor]: state } });
      }
    }
    else if (method === 'media.proxy') {
      const told = params as ProxyEvent;
      this.set({ proxies: { ...this.snapshot.proxies, [told.media]: told } });
    } else if (method === 'engine.saved') {
      this.set({ saveFailure: null });
    } else if (method === 'engine.error') {
      const notice = params as EngineErrorNotice;
      if (notice.kind === 'journal') this.set({ recoveredJournals: [...(this.snapshot.recoveredJournals ?? []), notice] });
      else if (notice.kind === 'save') this.set({ saveFailure: notice.message });
      else if (notice.kind === 'software_grade') this.set({ error: notice.message, softwareGrade: notice });
      else this.set({ error: notice.message });
    }
  }

  private changed(change: ProjectChanged): void {
    if (this.fetching) {
      this.held.push(change);
      return;
    }
    const { status, revision, project } = this.snapshot;
    // Before the copy was fetched, or once its engine ended, a fetch to come takes it in.
    if (status !== 'connected' || revision === null || project === null) return;
    if (change.revision <= revision) return;
    // A change applies to the revision before it, or to its `base` (a gesture's, told together).
    if ((change.base ?? change.revision - 1) !== revision) {
      void this.refetch();
      return;
    }
    let at = 0;
    try {
      let next: Project = { ...project, next_id: change.next_id };
      for (const op of change.done) { next = applyOp(next, op); at++; }
      // Background work (e.g. a proxy) does not advance History.recorded.
      const events = this.bridge.onEvent;
      const old = recentDrags.get(events);
      const changes = old?.session === this.snapshot.session ? old.changes.slice(-63) : [];
      changes.push({ from: revision, to: change.revision, agent: change.by === 'agent', affected: dragTargets(change.done) });
      recentDrags.set(events, { session: this.snapshot.session, changes });
      const previous = engineChanges.get(events);
      if (change.by === 'engine') {
        const session = this.snapshot.session;
        const from = previous && previous.session === session && previous.to === revision ? previous.from : revision;
        engineChanges.set(events, { session, from, to: change.revision });
      } else engineChanges.delete(events);
      this.set({ revision: change.revision, project: next });
    } catch (error) {
      // The copy and the engine disagree (or the page does not know an operation): it is fetched
      // again whole. This should not happen, so it is said, with the operation that failed.
      console.warn(`The copy of the project could not apply ${change.done[at]?.op ?? 'a change'} (operation ${at + 1} of revision ${change.revision}); it is fetched again.`, error);
      void this.refetch();
    }
  }
}

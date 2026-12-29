/**
 * The model of the AI features of video as the page sees it (PROTOCOL.md, "Video AI"; engine/crates/model/src/ai.rs,
 * transcript.rs, people.rs, smart_bin.rs, sound_class.rs, beats.rs, super_scale.rs, motion.rs, captions.rs, grade/ai.rs,
 * audio/sound_ai.rs and fusion/ai.rs): what media, a clip, a track, a cue, a transition, a corrector, a strip and the project hold of
 * them, and the analyses that the pixel store keeps of video, which the page only reads.
 *
 * Every field that is optional here is written by the engine only where it is set, so that a project that uses none of this is
 * written as before; `keptMediaAi`, `keptClipAi` and `keptProjectAi` give what the engine writes of an `ai` object, and none where it
 * holds nothing. Times in media are microseconds from its origin (`_us`); points and boxes on a picture are shares of its upright
 * picture, x right and y down. A digest is 64 lowercase hexadecimal digits.
 */
import type { Rate } from './engine';

// Transcripts and speakers (`transcript.rs`).

/** The transcript of media as the project names it: the analysis that holds its words is in the pixel store. */
export interface TranscriptRef {
  /** The digest of the transcript's JSON in the pixel store. */
  digest: string;
  /** Its language as a short BCP 47 tag (`zh`, `en`, `yue`), found or asked; empty where it is not known. */
  language: string;
  /** What made it, with the versions of its models: `qwen3_asr_06b/1+qwen3_aligner_06b/1`, `whisper…`, or `srt` of a file taken in. */
  engine: string;
  /** The digest of the identity of the media that it was made of: of another file, the transcript is shown as stale. */
  of: string;
  /** Whether its words were given speakers. Left out, not. */
  speakers?: boolean;
}

/** A speaker of the project (Speaker Detection): shown as "Speaker 1", "Speaker 2", by its place, until it is named. */
export interface Speaker {
  /** 1 to 64 characters, chosen by whoever adds it (`sp-` and 8 hexadecimal digits where a job made it). */
  id: string;
  /** 0 to 100 characters; left out for the default name. */
  name?: string;
}

/**
 * A change of a transcript as `transcript.edit` takes it: the text of one word, words struck out or back (silences too), words
 * given a speaker of the project or none, and a text found and put in place of each time it is said.
 */
export type TranscriptChange =
  | { kind: 'text'; word: number; text: string }
  | { kind: 'delete'; from: number; to: number }
  | { kind: 'undelete'; from: number; to: number }
  | { kind: 'speaker'; from: number; to: number; speaker: string | null }
  | { kind: 'replace'; find: string; with: string; whole?: boolean };

// People (`people.rs`).

/** A person of the project (People Management): a cluster of faces, named or not. */
export interface Person {
  /** 1 to 64 characters, `pe-` and 8 hexadecimal digits where a job or the page made it. */
  id: string;
  /** 0 to 100 characters; left out where the person is not named, who writes no keyword on media. */
  name?: string;
  /** 0 to 100 characters: the role that People Management shows. Left out where there is none. */
  role?: string;
}

// Smart bins (`smart_bin.rs`).

/** What a rule of a smart bin tests of media. `kind` is `video`, `audio` or `still`; `rate` in frames a second, `duration` in seconds. */
export type RuleField =
  | 'name' | 'camera' | 'angle' | 'scene' | 'shot' | 'take' | 'people' | 'sound_category' | 'sound_label' | 'transcript'
  | 'codec' | 'rate' | 'duration' | 'width' | 'height' | 'kind';
/** How a rule tests its field against its value: text without case, numbers parsed from the value. */
export type RuleTest = 'is' | 'is_not' | 'contains' | 'excludes' | 'starts_with' | 'above' | 'below';
/** A rule of a smart bin; `value` is 0 to 200 characters. */
export interface Rule { field: RuleField; test: RuleTest; value: string }
/** A smart bin of the media pool: the media that its rules take. */
export interface SmartBin {
  /** `f` and a number where the engine made it. */
  id: string;
  /** 1 to 100 characters. */
  name: string;
  /** Whether every rule must hold (Match All), else any (Match Any). Written only where it is false: left out, every rule. */
  all?: boolean;
  /** 1 to 32 rules. */
  rules: Rule[];
}
/** Which collections are made by themselves (Automatic Smart Bins): of people, and of sound categories. Each written only where true. */
export interface AutoBins { people?: boolean; sound?: boolean }

// Sound classes and beats (`sound_class.rs`, `beats.rs`).

/** The category of the sound of media (Audio Classification). */
export type SoundCategory = 'dialogue' | 'effect' | 'music' | 'silence' | 'uncategorized';
/** The class of the sound of media. */
export interface SoundClass {
  category: SoundCategory;
  /** Up to 5 AudioSet display names (`Siren`, `Dog`), highest first. Left out where there are none. */
  labels?: string[];
  /** `yamnet/1`, `level/1` where it was told by the level alone, or `manual` where it was set by hand. */
  model: string;
}
/** The beats of media as the project names them: the analysis holds the times. */
export interface BeatsRef {
  /** The digest of a `Beats` analysis. */
  digest: string;
  /** 20 to 300. */
  bpm: number;
  /** 3 or 4; 0 where it was not told. */
  meter: number;
  /** `beat_this/1` or `dsp/1`. */
  model: string;
}

// Super Scale (`super_scale.rs`).

/** Super Scale of media (Clip Attributes). */
export interface SuperScale {
  /** 2, 3 or 4. */
  factor: number;
  /** 2x-3x-4x Enhanced: Sharpness and Noise Reduction are continuous. Written only where true. */
  enhanced?: boolean;
  /** 0 to 1; without Enhanced one of 0 (Low), 0.5 (Medium) and 1 (High). */
  sharpness: number;
  /** 0 to 1, as `sharpness`. */
  noise: number;
}
/** The file that Super Scale made of media, which the engine records as it records a proxy. */
export interface Scaled {
  /** Absolute, a file of `<project>/generated/` named `<media id>-ss<factor>-<12 hex>.mov`. */
  path: string;
  width: number;
  height: number;
  /** `prores`. */
  codec: string;
  /** The digest of the identity of the media that it was made of. */
  digest_of_source: string;
  /** 32 lowercase hexadecimal digits: the digest of what made it. */
  settings: string;
}
/** The Super Scale of Output Scaling: 2, 3 or 4 times, or Auto, the least factor at which the media is as large as its timeline. */
export type OutputScale = 'x2' | 'x3' | 'x4' | 'auto';
/** Output Scaling's Super Scale of the project: of every media whose own is none. */
export interface OutputSuperScale { mode: OutputScale; enhanced?: boolean; sharpness: number; noise: number }

// Motion (`motion.rs`).

/** Motion Estimation: Standard and Enhanced draw by optical flow as Optical Flow always did; Speed Warp draws by a model. */
export type MotionEstimation =
  | 'standard_faster' | 'standard_better' | 'enhanced_faster' | 'enhanced_better' | 'speed_warp_faster' | 'speed_warp_better';
/** Motion Range: small, medium or large motion between pictures. */
export type MotionRange = 'small' | 'medium' | 'large';
/** Master Settings > Frame Interpolation: the motion of clips that set none. Each written only where it is not the default. */
export interface FrameInterpolation { motion?: MotionEstimation; range?: MotionRange }
/** What a clip sets of its motion (Inspector > Retime and Scaling); what it leaves out follows the project. */
export interface Motion { estimation?: MotionEstimation; range?: MotionRange }
/** How a Smooth Cut makes its in-betweens: Faster from the last and the first picture of the cut, Better from what the dissolve shows. */
export type SmoothMode = 'faster' | 'better';
/** The settings of a Smooth Cut transition. The engine writes both; a Smooth Cut without them reads `DEFAULT_SMOOTH_CUT`. */
export interface SmoothCut {
  mode: SmoothMode;
  /** The in-betweens made by Speed Warp; off, by optical flow, live. */
  speed_warp: boolean;
}

// Captions and the settings of subtitles (`captions.rs`).

/** Project Settings > Subtitles and Transcription. The engine writes the numbers always, and `language` only where it is set. */
export interface SubtitleSettings {
  /** Max Characters Per Line: 1 to 200. */
  max_line: number;
  /** Minimum Caption Duration in milliseconds: 0 to 60000. */
  min_duration_ms: number;
  /** Maximum Characters Per Second: 1 to 100. */
  max_per_second: number;
  /** Lines: 1 or 2. */
  lines: number;
  /** Gap Between Subtitles in frames: 0 to 100. */
  gap_frames: number;
  /** Transcription Language: a short BCP 47 tag; left out for Auto. */
  language?: string;
}
/** A word of a subtitle made from a transcript: the characters `from` to `to` of its text, said at `at` for `length` frames after its first. */
export interface CueWord { from: number; to: number; at: number; length: number }
/** How a styled track of subtitles shows the word that is said. */
export type CaptionAnimation = 'none' | 'word_highlight' | 'pop' | 'karaoke' | 'word_by_word';
/** An outline about the letters of a caption: its width a share of the size, 0 to 0.5. */
export interface CaptionOutline { color: string; width: number }
/** A box behind a caption: its padding and the radius of its corners shares of the size, 0 to 2. */
export interface CaptionBox { color: string; padding: number; radius: number }
/** The style of a track of subtitles (AI Animated Subtitles), drawn in the preview and burned in; a track without one is drawn as before. */
export interface CaptionStyle {
  /** The family of the font; left out for the engine's own. */
  font?: string;
  /** The height of the letters as a share of the height of the picture: 0.01 to 0.3. */
  size: number;
  /** `#rrggbbaa`, as every colour. */
  color: string;
  /** The colour of the word that is said (Word Highlight, Karaoke). */
  highlight: string;
  outline?: CaptionOutline;
  background?: CaptionBox;
  /** The centre of the block of lines, in shares of the picture. */
  x: number;
  y: number;
  align: 'left' | 'center' | 'right';
  animation: CaptionAnimation;
}

// Sound by models (`audio/sound_ai.rs`).

/** Voice Isolation: Amount 0 to 100, and Strong, which takes the voice apart by a second model first. */
export interface VoiceIsolation { on: boolean; amount: number; strong: boolean }
/** The presets of the Dialogue Leveler. */
export type LevelerPreset = 'allow_wider_dynamics' | 'more_lift' | 'lift_soft' | 'optimize_moderate';
/** The Dialogue Leveler: its preset, its switches and its Output Gain, 0 to 6 dB. */
export interface DialogueLeveler {
  on: boolean; preset: LevelerPreset; reduce_loud: boolean; lift_soft: boolean; background_reduction: boolean; output_gain_db: number;
}
/** The Dialogue Separator: the level of the voice, of the background and of the ambience, each -60 (off) to 12 dB. */
export interface DialogueSeparator { on: boolean; voice_db: number; background_db: number; ambience_db: number }
/** The level of a stem of the Music Remixer: -60 to 12 dB, or muted. */
export interface StemLevel { gain_db: number; mute: boolean }
/** The Music Remixer: the level of each of its four stems. */
export interface MusicRemixer { on: boolean; vocals: StemLevel; drums: StemLevel; bass: StemLevel; other: StemLevel }
/** The sound by models of a clip, or of a track (its Track FX): each item of a clip's own over the track's. Each written only where set. */
export interface SoundAi {
  voice_isolation?: VoiceIsolation;
  dialogue_leveler?: DialogueLeveler;
  dialogue_separator?: DialogueSeparator;
  music_remixer?: MusicRemixer;
}
/** The Track Category of an audio track, which the AI Audio Assistant reads before the classes of its clips. */
export type TrackCategory = 'dialogue' | 'music' | 'effects' | 'other';

// The nodes of grades (`grade/ai.rs`).

/** The mode of Spatial NR: UltraNR alone. */
export type SpatialMode = 'ultra';
/** NR Radius: kept and shown; it does not change UltraNR. */
export type NrRadius = 'small' | 'medium' | 'large';
/** Spatial NR of Motion Effects: Luma and Chroma Threshold and NR Blend 0 to 100, and the patch that Analyze sampled. */
export interface SpatialNr {
  mode: SpatialMode;
  radius: NrRadius;
  luma: number;
  chroma: number;
  /** Whether Luma and Chroma move together. */
  linked: boolean;
  /** How much of the picture as it came is mixed back. */
  blend: number;
  /** The patch that Analyze sampled: x, y, width and height in shares of the upright picture. */
  patch?: [number, number, number, number];
}
/** Motion Effects of a corrector: UltraNR, honoured only on the node that the grade's source goes into first. */
export interface MotionEffects { spatial?: SpatialNr }
/** A click of Magic Mask on a source frame of the clip: blue adds, red takes away. */
export interface MaskClick { frame: number; x: number; y: number; add: boolean }
/** A stroke of paint of Magic Mask, which fixes the matte of one frame: its size a share of the height of the picture. */
export interface MaskStroke { frame: number; add: boolean; size: number; points: [number, number][] }
/** An object of Magic Mask: 1 to 32 characters of id (`o1`), 1 to 64 clicks, and its strokes, left out where there are none. */
export interface MaskObject { id: string; clicks: MaskClick[]; strokes?: MaskStroke[] }
/** Faster or Better. */
export type MaskQuality = 'faster' | 'better';
/** What Matte Finesse does to the shape of a matte. */
export type FinesseShape = 'none' | 'shrink' | 'grow' | 'opening' | 'closing';
/** Matte Finesse of Magic Mask; left out where every setting is as at first (`white_clip` 100, the others 0, `none`). */
export interface MaskFinesse {
  shape: FinesseShape; radius: number; smoothing: number; blur: number; clean_black: number; clean_white: number; iterations: number;
  denoise: number; in_out_ratio: number; black_clip: number; white_clip: number; post_filter: number; consistency: number;
}
/** The parts of a person that Magic Mask's Person mode keeps. */
export type PersonPart = 'face' | 'hair' | 'torso' | 'clothing_top' | 'clothing_bottom' | 'arms' | 'shoes' | 'legs' | 'hat';
/** Magic Mask of a corrector: the union of its objects multiplies the node's key. */
export interface MagicMask {
  /** 1 to 8 objects. */
  objects: MaskObject[];
  quality: MaskQuality;
  /** Smart Refine, -1 (contract) to 1 (expand); Better only. Written only where it is not 0. */
  refine?: number;
  invert?: boolean;
  finesse?: MaskFinesse;
  /** Person mode: the parts kept of the people that the objects are; left out, whole objects. */
  parts?: PersonPart[];
  /** Raised by Regenerate and by Clear All. Written only where it is not 0. */
  generation?: number;
}
/** Faster or Better, of an effect of a node. */
export type Quality = 'faster' | 'better';
/** What of the picture a Depth Map leaves out at its edges (Blanking Regions). */
export type Blanking = 'entire' | 'automatic' | 'automatic_crop' | 'manual';
/** Isolate Specific Depth: a band about `target` of `tolerance`, softened by `softness`, each 0 to 1. */
export interface DepthIsolate { target: number; tolerance: number; softness: number }
/** The Depth Map effect: its levels (`far` and `near` 0 to 1, `gamma` 0.1 to 10), its Map Finesse and its blanking. */
export interface DepthMap {
  quality: Quality; preview: boolean; invert: boolean; far: number; near: number; gamma: number; isolate?: DepthIsolate | null;
  post_filter: number; contract: number; blur: number; blanking: Blanking;
  /** Manual cropping: left, right, top and bottom, shares 0 to 0.5. */
  crop: [number, number, number, number];
}
/** Where Relight takes its surface map from: the model of surfaces, or the depth always. */
export type SurfaceSource = 'internal' | 'depth';
/** The kind of light of Relight. */
export type LightKind = 'directional' | 'point' | 'spot';
/** The Relight effect: its surface map, its light and the light's reach and shape. */
export interface Relight {
  color_lighting?: boolean;
  quality: Quality; surface: SurfaceSource; output_surface_map: boolean; light: LightKind; preview: boolean;
  diffuse_brightness: number; diffuse_softness: number; falloff: number; brightness: number; reach: number; contrast: number;
  glossiness: number; specularity: number; shadow_softness: number; beam_angle: number; edge_softness: number;
  azimuth: number; elevation: number;
  /** Of a point or a spot light: x and y in shares, z in shares of the width. */
  position: [number, number, number];
  /** Where a spot light points, in shares. */
  target: [number, number];
  /** Source and Spot Follows FX Tracker: moved by the tracking of the node's first window. */
  follows_tracker: boolean;
}
/** What Object Removal takes the scene to be. */
export type SceneMode = 'background' | 'boundary' | 'object';
/** How Object Removal blends what it fills. */
export type RemovalBlend = 'linear' | 'adaptive';
/** What fills what no frame shows: grey, a plate built from the clip, or a frame of the clip (`plate_frame`). */
export type CleanPlate = 'gray' | 'internal' | 'external';
/** The Object Removal effect. */
export interface ObjectRemoval {
  assume_no_motion: boolean; scene: SceneMode;
  /** Pixels at 1080 lines that the hole is grown by: 0 to 64. */
  grow: number;
  /** Search Range, frames each way: 1 to 120. */
  search: number;
  blend: RemovalBlend; clean_plate: CleanPlate;
  /** Of an external clean plate: a source frame. */
  plate_frame?: number | null;
  show_mask: boolean;
  /** Raised by Scene Analysis. */
  generation: number;
}
/** The face that Face Refinement works on: a source frame and a point on it, in shares. */
export interface FacePick { frame: number; point: [number, number] }
/** A landmark (0 to 477) of a face moved by hand at a source frame, to a point in shares. */
export interface FaceKey { frame: number; landmark: number; at: [number, number] }
/** Where the skin of a face is taken from. */
export type SkinSource = 'internal' | 'input_alpha' | 'none';
/** Skin Isolation of Face Refinement: ranges are low and high. */
export interface SkinIsolation {
  source: SkinSource; shadow: [number, number]; tint: [number, number]; temperature: [number, number];
  limit_to_face: boolean; region_size: number; region_softness: number; flat_only: boolean; exclude_mouth: boolean;
  denoise: number; refine: number; show_mask: boolean;
}
/** The Face Refinement effect: each group of numbers in the order of its palette, 0 to 1 unless said, and 0 does nothing. */
export interface FaceRefinement {
  face?: FacePick | null;
  /** Interpolate (Keyframed): the corrections by hand are keys. */
  interpolate: boolean;
  /** Landmarks moved by hand, at most 4096. */
  corrections: FaceKey[];
  /** Effect Strength. */
  strength: number;
  skin: SkinIsolation;
  /** Skin Texture: amount, scale, smoothing, detail size, detail. */
  texture: [number, number, number, number, number];
  /** Color Grading: lift, gamma, gain, saturation, each -1 to 1. */
  color: [number, number, number, number];
  /** Side lighting: amount, angle (-1 to 1), softness. */
  side_lighting: [number, number, number];
  eye_shadow: [number, number]; eyes: [number, number, number, number]; lips: [number, number, number]; teeth: [number, number];
  blush: [number, number]; forehead: [number, number]; cheeks: [number, number]; chin: [number, number];
  show_overlay: boolean;
  /** Raised by tracking anew. */
  generation: number;
}
/** The one effect of a node, done first in the node: its settings, named by its `kind`. */
export type NodeEffect =
  | ({ kind: 'depth_map' } & DepthMap)
  | ({ kind: 'relight' } & Relight)
  | ({ kind: 'object_removal' } & ObjectRemoval)
  | ({ kind: 'face_refinement' } & FaceRefinement);

// The nodes of compositions (`fusion/ai.rs`).

/** The filter of the matte of Fusion's Magic Mask. */
export type MatteFilter = 'box' | 'linear' | 'gaussian' | 'mitchell' | 'lanczos';
/** The settings of Fusion's Magic Mask node: the mask of its strokes, kept as clicks, and the Matte page. */
export interface FusionMagicMask {
  mask: MagicMask;
  /** Post-Multiply Image. */
  post_multiply: boolean;
  /** Reference Time, a source frame; none: the first click's. */
  reference?: number | null;
  filter: MatteFilter;
  /** 0 to 100. */
  matte_blur: number;
  /** -100 to 100. */
  erode: number;
  /** 0.1 to 10. */
  gamma: number;
  /** Low and high, 0 to 1. */
  threshold: [number, number];
  restore_fringe: boolean;
  invert_matte: boolean;
}
/** The kinds of node of a composition that models make the planes of. */
export type FusionAiKind = 'magic_mask' | 'depth_map' | 'relight' | 'object_removal';
/** The kinds of node that models make the planes of, with their settings: those of the grade's effects. */
export type FusionAiNode =
  | { kind: 'magic_mask'; params: FusionMagicMask }
  | { kind: 'depth_map'; params: DepthMap }
  | { kind: 'relight'; params: Relight }
  | { kind: 'object_removal'; params: ObjectRemoval };
/** The inputs that the AI nodes add: Relight's normals, and Object Removal's clean plate and its matte, the region to remove. */
export type FusionAiInput = 'normals' | 'clean_plate' | 'matte';

// The containers (`ai.rs`).

/** What media holds of the AI features. Written only where it holds something. */
export interface MediaAi {
  transcript?: TranscriptRef;
  /** The named people of the project seen in it, in the order of the project's list, each once. */
  people?: string[];
  sound?: SoundClass;
  beats?: BeatsRef;
  super_scale?: SuperScale;
  /** The file that Super Scale made of it, which the engine records itself. */
  scaled?: Scaled;
}
/** What a clip sets of the AI features: its motion and its sound by models. Written only where it sets something. */
export interface ClipAi { motion?: Motion; sound?: SoundAi }
/** What the project holds of the AI features. Written only where it holds something. */
export interface ProjectAi {
  speakers?: Speaker[];
  /** The digest of the voice prints of the speakers. */
  voices?: string;
  people?: Person[];
  /** The digest of the face library. */
  faces?: string;
  smart_bins?: SmartBin[];
  /** Written only where they are not `DEFAULT_SUBTITLE_SETTINGS`. */
  subtitles?: SubtitleSettings;
  /** Speaker Detection: transcripts made from now on assign speakers. Written only where true. */
  speaker_detection?: boolean;
  auto_bins?: AutoBins;
  frame_interpolation?: FrameInterpolation;
  output_super_scale?: OutputSuperScale;
}

// The analyses of the pixel store, which the page only reads.

/** The version of the analyses of transcripts, voices, faces and beats; a reader refuses another. */
export const TRANSCRIPT_VERSION = 1;
/** The least pause between words that a transcript holds as a silence of its own, shown as "(...)": half a second. */
export const SILENCE_US = 500_000;

/** A word of a transcript, or a silence (`text` empty). */
export interface Word {
  readonly start_us: number;
  readonly end_us: number;
  /** As shown, its punctuation attached. */
  readonly text: string;
  /** Left out, 1. */
  readonly confidence?: number;
  /** Written joined to the word before it, with no space (CJK, punctuation). */
  readonly joined?: boolean;
  readonly silence?: boolean;
  /** Struck out: left out of exports and of text cuts. */
  readonly deleted?: boolean;
  /** An id of the project's speakers. */
  readonly speaker?: string;
}
/** The transcript of media: its words in the order said, and its sentences as `[first word, end)` pairs over them. */
export interface Transcript {
  readonly version: number;
  readonly kind: 'transcript';
  /** The identity digest of the media. */
  readonly media: string;
  readonly language: string;
  readonly engine: string;
  readonly words: readonly Word[];
  readonly sentences: readonly (readonly [number, number])[];
}
/** The voice print of a speaker: 192 numbers, L2-normalised, and how many windows of speech it was made of. */
export interface Voice { readonly speaker: string; readonly centroid: readonly number[]; readonly count: number }
/** The voice prints of the speakers of the project. */
export interface VoicePrints { readonly version: number; readonly kind: 'voices'; readonly model: string; readonly voices: readonly Voice[] }
/** A face found at a source frame: its box in shares of the upright picture (x, y, width, height), and how surely it is one. */
export interface FaceSample { readonly frame: number; readonly rect: readonly [number, number, number, number]; readonly score: number }
/** The track of one face through media, and the person it is of. */
export interface FaceTrack {
  readonly track: number;
  readonly samples: readonly FaceSample[];
  /** The sample that the page shows. */
  readonly best: number;
  readonly embedding: readonly number[];
  readonly person?: string;
  /** Assigned by hand: never moved by clustering again. */
  readonly manual?: boolean;
}
/** The faces of one media. */
export interface MediaFaces { readonly media: string; readonly rate: Rate; readonly tracks: readonly FaceTrack[] }
/** The middle of the faces of a person. */
export interface FaceCluster { readonly person: string; readonly centroid: readonly number[] }
/** The face library of the project; it never leaves the project's folder. */
export interface Faces {
  readonly version: number; readonly kind: 'faces'; readonly model: string; readonly media: readonly MediaFaces[]; readonly people: readonly FaceCluster[];
}
/** The beats of media: their times, and which of them are downbeats, by their places in `beats_us`. */
export interface Beats {
  readonly version: number; readonly kind: 'beats'; readonly media: string; readonly beats_us: readonly number[]; readonly downbeats: readonly number[];
}

// The defaults, and what the engine writes.

/** The settings of a Smooth Cut that has none written. */
export const DEFAULT_SMOOTH_CUT: Readonly<SmoothCut> = { mode: 'better', speed_warp: true };
/** How long a new Smooth Cut lasts, in seconds, as Resolve makes one. */
export const NEW_SMOOTH_CUT_SECONDS = 1;
/** The Subtitles and Transcription settings of a project that sets none. */
export const DEFAULT_SUBTITLE_SETTINGS: Readonly<SubtitleSettings> = { max_line: 60, min_duration_ms: 3000, max_per_second: 30, lines: 1, gap_frames: 0 };

/** Whether the Subtitles and Transcription settings are those of a project that sets none, a setting left out as its default. */
export function isDefaultSubtitleSettings(settings: Partial<SubtitleSettings>): boolean {
  const first = DEFAULT_SUBTITLE_SETTINGS;
  return (settings.max_line ?? first.max_line) === first.max_line && (settings.min_duration_ms ?? first.min_duration_ms) === first.min_duration_ms
    && (settings.max_per_second ?? first.max_per_second) === first.max_per_second && (settings.lines ?? first.lines) === first.lines
    && (settings.gap_frames ?? first.gap_frames) === first.gap_frames && (settings.language ?? '') === '';
}

/** Whether no collection is made by itself. */
export const isDefaultAutoBins = (bins: AutoBins): boolean => bins.people !== true && bins.sound !== true;

/** Whether the Frame Interpolation of a project is the default: Standard Faster, Medium. */
export const isDefaultFrameInterpolation = (interpolation: FrameInterpolation): boolean =>
  (interpolation.motion ?? 'standard_faster') === 'standard_faster' && (interpolation.range ?? 'medium') === 'medium';

/** `written` without its fields that are left out, `null` or an empty list, as the engine writes none of them. */
function withoutNothing(written: Record<string, unknown>): Record<string, unknown> {
  for (const [key, value] of Object.entries(written)) {
    if (value === undefined || value === null || (Array.isArray(value) && value.length === 0)) delete written[key];
  }
  return written;
}

/** What the engine writes of what media holds of the AI features: none of what it has not, and nothing where it holds nothing. */
export function keptMediaAi(ai: MediaAi): MediaAi | undefined {
  const written = withoutNothing({ ...ai });
  return Object.keys(written).length === 0 ? undefined : written as unknown as MediaAi;
}

/** What the engine writes of what a clip sets of the AI features: a motion or a sound of no setting stays, as the engine keeps it. */
export function keptClipAi(ai: ClipAi): ClipAi | undefined {
  const written = withoutNothing({ ...ai });
  return Object.keys(written).length === 0 ? undefined : written as unknown as ClipAi;
}

/** Subtitle settings as the engine writes them: the language only where one is set. */
function keptSubtitleSettings(settings: SubtitleSettings): SubtitleSettings {
  if (settings.language !== '') return settings;
  const { language: _auto, ...rest } = settings;
  return rest;
}

/** What the engine writes of what the project holds of the AI features: none of what is as at first, and nothing where all is. */
export function keptProjectAi(ai: ProjectAi): ProjectAi | undefined {
  const written = withoutNothing({ ...ai });
  if (ai.subtitles != null) {
    if (isDefaultSubtitleSettings(ai.subtitles)) delete written.subtitles;
    else written.subtitles = keptSubtitleSettings(ai.subtitles);
  }
  if (ai.speaker_detection !== true) delete written.speaker_detection;
  if (ai.auto_bins != null && isDefaultAutoBins(ai.auto_bins)) delete written.auto_bins;
  if (ai.frame_interpolation != null && isDefaultFrameInterpolation(ai.frame_interpolation)) delete written.frame_interpolation;
  return Object.keys(written).length === 0 ? undefined : written as unknown as ProjectAi;
}

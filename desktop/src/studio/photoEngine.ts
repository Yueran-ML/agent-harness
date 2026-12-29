/**
 * What the desktop calls and hears of the tools, selections, jobs, analyses and AI models of photos (the photo tiers, spec of
 * 2026-11-27 §18; PROTOCOL.md, "Tools on photos", "Selections of photos", "Jobs on photos", "Beauty of photos" and "Inference"):
 * the params and results of each method, the params of each notification, the tools of the Photo page with their options, and
 * the jobs with their fields. `PageMethods` and `EngineNotifications` of `engine.ts` name them.
 *
 * Coordinates that a client gives are pixels of the photo as it is framed (output pixels), as the agent sees it; a layer, a set
 * of the pixel store, a job and a tool's binding are named by their ids, never by a file.
 */
import type { PhotoFlag, PhotoLabel, PhotoLayer, Qualifier } from './engine';

/** A colour of a tool, display sRGB 0..1 (the engine takes it to linear Rec.2020); on a mask, black hides and white shows. */
export type ToolColour = [red: number, green: number, blue: number];
/** A point in output pixels. */
export type OutputPoint = [x: number, y: number];
/** A rectangle in output pixels: its left, top, width and height. */
export type OutputRect = [x: number, y: number, width: number, height: number];

// --- The tools (spec §7.7) and their options.

/** How a selection made is combined with the one there is (Photoshop's New, Add, Subtract and Intersect). */
export type SelectMode = 'replace' | 'add' | 'subtract' | 'intersect';
/** Which pixels a healing or cloning tool samples: the current layer and those below it, the current layer, or every layer. */
export type SampleLayers = 'current_and_below' | 'current' | 'all';
/** The brushes of the liquify tool. */
export type LiquifyBrush =
  | 'forward' | 'reconstruct' | 'smooth' | 'twirl_cw' | 'twirl_ccw' | 'pucker' | 'bloat' | 'push_left' | 'freeze' | 'thaw';

/**
 * The brush: a round dab of `size` picture pixels (1 to 5000) whose edge falls off from `hardness` of its radius, laid by `flow`
 * within a stroke and held to `opacity` over it, every `spacing` of its size; the pen's pressure scales its size and, where asked,
 * its opacity; the points are smoothed by `smoothing`.
 */
export interface BrushOptions {
  size: number; hardness: number; opacity: number; flow: number; spacing: number;
  pressure_size: boolean; pressure_opacity: boolean; colour: ToolColour; smoothing: number;
}
/** The eraser: the brush without a colour, which lowers alpha (on a mask, paints 0). */
export type EraserOptions = Omit<BrushOptions, 'colour'>;
/** The fill: the region like the point clicked (the wand's rules), within the selection, filled with a colour. */
export interface FillOptions { colour: ToolColour; tolerance: number; contiguous: boolean; all_layers: boolean; opacity: number }
/** The gradient: a line dragged, from one colour to another, or to transparent (`to` null). */
export interface GradientOptions { shape: 'linear' | 'radial'; from: ToolColour; to: ToolColour | null; opacity: number }
/** The move tool has no options: a drag moves the pixel layer, the arrow keys by a pixel (ten with Shift). */
export type MoveOptions = Record<string, never>;
/** Free transform: whether its handles keep the layer's aspect. */
export interface TransformOptions { keep_aspect: boolean }
/** The marquee: a rectangle or an ellipse, combined by `mode`, feathered, and held to an aspect where one is given. */
export interface MarqueeOptions { shape: 'rect' | 'ellipse'; mode: SelectMode; feather: number; aspect: [width: number, height: number] | null }
/** The lasso: freehand, or click by click (`polygon`; a double click closes it). */
export interface LassoOptions { polygon: boolean; mode: SelectMode; feather: number }
/** The magic wand: what is like the point clicked, by the largest difference of a channel (0 to 255). */
export interface WandOptions { tolerance: number; contiguous: boolean; all_layers: boolean; mode: SelectMode; antialias: boolean }
/** The healing brush: Alt and a click set the source, a stroke copies from it, blended into what is about it as it is let go. */
export interface HealOptions { size: number; hardness: number; aligned: boolean; sample: SampleLayers }
/** The spot healing brush: a stroke filled from what is about it, by content or by the pixels nearest it. */
export interface SpotHealOptions { size: number; hardness: number; kind: 'content_aware' | 'proximity' }
/** The clone stamp: a plain copy from the source, laid by `flow` and held to `opacity`. */
export interface CloneOptions { size: number; hardness: number; opacity: number; flow: number; aligned: boolean; sample: SampleLayers }
/** The patch: a region lassoed and dragged, mended from where it is let go (`source`) or copied there (`destination`). */
export interface PatchOptions { mode: 'source' | 'destination' }
/** Red eye: how large the pupil is taken to be, and how much it is darkened, each 0..1. */
export interface RedEyeOptions { pupil: number; darken: number }
/** AI remove: a stroke paints what is removed, or a click names the object under it. */
export interface RemoveOptions { size: number }
/** Liquify: the brush, its size, density, pressure and rate, and whether the frozen parts are shown. */
export interface LiquifyOptions { brush: LiquifyBrush; size: number; density: number; pressure: number; rate: number; show_freeze: boolean }
/** Blemish removal: the size of a spot added by a click. */
export interface BlemishOptions { size: number }
/** AI select: a click selects the object or the sky there, a drag the object in the box; combined by `mode`. */
export interface AiSelectOptions { what: 'object' | 'sky'; mode: SelectMode }
/** The faces tool only shows the faces of the analysis and tells of the one clicked: it has no options. */
export type FacesOptions = Record<string, never>;

/** The options of each tool of the Photo page, by its kind (spec §7.7). */
export interface ToolOptionsOf {
  brush: BrushOptions;
  eraser: EraserOptions;
  fill: FillOptions;
  gradient: GradientOptions;
  move: MoveOptions;
  transform: TransformOptions;
  marquee: MarqueeOptions;
  lasso: LassoOptions;
  wand: WandOptions;
  heal: HealOptions;
  spot_heal: SpotHealOptions;
  clone: CloneOptions;
  patch: PatchOptions;
  red_eye: RedEyeOptions;
  remove: RemoveOptions;
  liquify: LiquifyOptions;
  blemish: BlemishOptions;
  ai_select: AiSelectOptions;
  faces: FacesOptions;
}
/** A tool of the Photo page. */
export type ToolKind = keyof ToolOptionsOf;
/** The options of some tool. */
export type AnyToolOptions = ToolOptionsOf[ToolKind];
/** Some options of one tool: what `photo.tool.set` changes, the others staying as they are. */
export type ToolOptionsPatch = { [K in ToolKind]: Partial<ToolOptionsOf[K]> }[ToolKind];
/** What the brush, the eraser, the fill and the gradient paint into: the layer's pixels, or its mask. */
export type ToolTarget = 'pixels' | 'mask';
/** What a bound tool is asked to do, beside its strokes. */
export type ToolAction = 'cancel' | 'commit' | 'clear_source' | 'reset';
/** Where a bound tool is: waiting, in a stroke, applying one, done, refused, or let go. */
export type ToolPhase = 'idle' | 'stroke' | 'committing' | 'done' | 'refused' | 'ended';

/**
 * A tool as `photo.tool` binds it: its kind; the layer that it works on (`layer`, where §7.7 says it takes one); its pixels or its
 * mask (`target`, of the brush, the eraser, the fill and the gradient); the name of a layer that it makes, in the page's language
 * (`name`: a Retouch, a Liquify or a beauty layer); and its options, which the engine takes over its own defaults.
 */
export interface PhotoToolSpec {
  kind: ToolKind;
  layer?: string;
  target?: ToolTarget;
  name?: string;
  options?: ToolOptionsPatch;
}
/** What `photo.tool` is asked: a tool bound on the photo shown, or none (`tool: null`), letting go of the one bound. */
export interface PhotoToolParams { photo: string; tool: PhotoToolSpec | null; revision?: number }
/** What `photo.tool` answers: the number of the binding and its kind, or none of either where none is bound. */
export interface PhotoToolBound { binding: number | null; kind: ToolKind | null }
/** What `photo.tool.set` is asked: the options that change. */
export interface PhotoToolSetParams { binding: number; options: ToolOptionsPatch }
/** What `photo.tool.action` is asked. */
export interface PhotoToolActionParams { binding: number; action: ToolAction }
/**
 * The notification `photo.tool.state`, told to the connection that bound the tool: its phase, and with it the revision that a
 * stroke made, why it was refused or let go (`reason`: `pointer` where another took the pointer, `photo` where another photo is
 * shown; with the engine's own words, `message`, where it was refused), the layer that it works on, its source (the healing brush,
 * the clone stamp), whether a selection is shown, the face clicked (the faces tool) and the job that it started (`job`, told then
 * as any job).
 */
export interface PhotoToolState {
  binding: number;
  photo: string;
  kind: ToolKind;
  phase: ToolPhase;
  revision?: number;
  reason?: string;
  message?: string;
  layer?: string;
  source?: [x: number, y: number] | null;
  selection?: boolean;
  face?: string | null;
  job?: string;
}

// --- Selections (spec §8.1), and the empty sets of the pixel store (§17.5).

/** A shape that `photo.select` selects, by its kind, in output pixels where it has coordinates. */
export type SelectShape =
  | { kind: 'rect'; x: number; y: number; width: number; height: number }
  | { kind: 'ellipse'; x: number; y: number; width: number; height: number }
  /** 3 to 100 000 points. */
  | { kind: 'polygon'; points: OutputPoint[] }
  | { kind: 'wand'; x: number; y: number; tolerance?: number; contiguous?: boolean; all_layers?: boolean; layer?: string }
  /** The qualifier of a corrector, keyed on the photo shown. */
  | { kind: 'range'; qualifier: Qualifier }
  | { kind: 'all' }
  | { kind: 'none' }
  | { kind: 'invert' }
  /** A layer's mask, or a pixel layer's alpha. */
  | { kind: 'layer'; layer: string; of: 'mask' | 'alpha' }
  | { kind: 'modify'; by: 'expand' | 'contract' | 'feather' | 'smooth'; px: number };
/** How `photo.select` combines what it selects with the selection there is (replace, no feather and anti-aliased unless said). */
export interface SelectOptions { mode?: SelectMode; feather?: number; antialias?: boolean }
/** What `photo.select` is asked. */
export interface PhotoSelectParams extends SelectOptions { photo: string; shape: SelectShape; revision?: number }
/** What `photo.select` answers: the revision (one step, or none where nothing changed), and what is selected now, in output pixels. */
export interface PhotoSelected { revision: number; empty: boolean; bounds: OutputRect | null }
/**
 * What `photo.selection.copy` is asked: the selected pixels of a pixel layer (`layer`), or of what the layers below the grade
 * layer make together (`merged`), copied into a new layer; `cut` also clears them from `layer`, as one step.
 */
export interface PhotoSelectionCopyParams { photo: string; layer?: string; merged?: boolean; cut?: boolean; add_layer?: boolean; revision?: number }
/** What `photo.selection.copy` answers: the new layer, not added (the page adds it with `add_layer`), and the revision of a cut. */
export interface PhotoSelectionCopied { layer: PhotoLayer; revision?: number }
/** The formats of the pixel store: a pixel layer's (`rgba16f`), a mask's and a selection's (`r8`), a liquify field's (`rg16f`). */
export type PixelFormat = 'rgba16f' | 'r8' | 'rg16f';
/**
 * What `photo.empty` is asked: the empty set of a format for the picture of the current version of a photo, of cell 1 (a pixel
 * layer, a mask) or 4 (a field, a freeze mask), filled with 255 where asked (an `r8` that reveals all).
 */
export interface PhotoEmptyParams { photo: string; format: PixelFormat; cell?: 1 | 4; fill?: 0 | 255 }
/** What `photo.empty` answers: the set's hash, its size in its samples' pixels, and its cell. */
export interface PhotoEmptySet { hash: string; width: number; height: number; cell: number }

// --- Jobs (spec §11).

/** The parts of a person that `people` selects. */
export type PeoplePart = 'person' | 'face_skin' | 'body_skin' | 'hair' | 'clothes' | 'others' | 'background';
/** The styles of one-click beauty. */
export type BeautyStyle = 'natural' | 'refined';
/** How Upright levels and straightens a photo. */
export type UprightMode = 'auto' | 'level' | 'vertical' | 'full';
/** A job on a photo, by its kind, with its fields (points and boxes in output pixels). */
export type PhotoJobSpec =
  /** Merge `layer` into the layer below it. */
  | { kind: 'merge'; layer: string }
  | { kind: 'flatten'; discard_hidden?: boolean }
  /** Content-aware fill of the selection, into the Retouch layer. */
  | { kind: 'fill' }
  | { kind: 'subject'; mode?: SelectMode }
  | { kind: 'people'; parts?: PeoplePart[]; mode?: SelectMode }
  /** The object at the points or in the box (the `ai_select` tool sends a box alone for a drag). */
  | { kind: 'object'; points?: OutputPoint[]; box?: OutputRect; mode?: SelectMode }
  | { kind: 'sky'; point?: OutputPoint; mode?: SelectMode }
  /** AI remove of what a mask names (an `r8` set of the picture), else of the selection, or of the object at a point. */
  | { kind: 'remove'; mask?: string; point?: OutputPoint }
  | { kind: 'upscale'; factor: 2 | 4 }
  | { kind: 'analyze'; force?: boolean }
  | { kind: 'beauty'; style: BeautyStyle; strength?: number; deform?: boolean; faces?: string[] }
  | { kind: 'skin'; strength?: number }
  | { kind: 'blemishes' }
  | { kind: 'upright'; mode: UprightMode };
/** The kind of a job. */
export type PhotoJobKind = PhotoJobSpec['kind'];
/** What `photo.job` is asked: the job, the revision it was asked at, and the name of a layer it makes in the page's language. */
export interface PhotoJobParams { photo: string; job: PhotoJobSpec; revision?: number; name?: string }
/** What `photo.job` answers: the job's id (`pj` and a number), by which its notifications name it. */
export interface PhotoJobAsked { job: string }
/** What `photo.job.cancel` is asked: the job stopped, which then ends as cancelled. */
export interface PhotoJobCancelParams { job: string }
/** The notification `photo.job.progress`: the stage it is in (`queued` first) and how far it has come, 0..1. */
export interface PhotoJobProgress {
  job: string; photo: string; kind: string; stage: string; share: number;
  ahead?: number;
  running?: { kind: string; asker: 'agent' | 'desktop' | 'cli' | 'engine' };
}
/** How a job ended. */
export type PhotoJobOutcome = 'done' | 'cancelled' | 'failed';
/**
 * What a job made, or why it failed, as `photo.job.finished` tells it (`result`), by its kind: the layer made or merged into
 * (`merge`, `flatten`, `fill`, `remove`, `skin`), whether the selection made is empty (`subject`, `people`, `object`, `sky`), the
 * version and media made (`upscale`), the analysis (`analyze`), the layers and faces changed (`beauty`), the spots found
 * (`blemishes`), the lens Transform set (`upright`); of a failure, the model missing (reason `model`) or the largest factor that
 * fits (reason `too_large`).
 */
export interface PhotoJobResult {
  layer?: string;
  empty?: boolean;
  version?: number;
  media?: string;
  analysis?: string;
  faces?: unknown;
  people?: unknown;
  layers?: string[];
  spots?: unknown;
  transform?: unknown;
  model?: string;
  models?: string[];
  omitted_layers?: number;
  most_factor?: number | null;
}
/** The notification `photo.job.finished`: how it ended, the revision of its one step, why it failed, and what it made. */
export interface PhotoJobFinished {
  job: string;
  photo: string;
  kind: string;
  outcome: PhotoJobOutcome;
  revision?: number;
  reason?: string;
  message?: string;
  result?: PhotoJobResult;
}

// --- The analysis of a photo (spec §13.2.6) and the thumbnails of its layers (§18).

/** A face of the analysis of the current version, in output pixels: its id (`f1` the widest), its size and its pose in degrees. */
export interface AnalysedFace {
  id: string; rect: OutputRect; width: number; score: number; subject: boolean; yaw: number; pitch: number; roll: number;
}
/** A person of the analysis, in output pixels, with the band of upright rows that its legs are stretched over where it has one. */
export interface AnalysedPerson { id: string; rect: OutputRect; score: number; band?: [y0: number, y1: number] }
/** What `photo.analysis` is asked: the photo whose current version's analysis is read. */
export interface PhotoAnalysisParams { photo: string }
/**
 * What `photo.analysis` answers: the cached analysis of the current version (none is run: `analysed` false where there is none),
 * and of its reshape layer how many lines its body's warp bends and how many faces of other people lie in its legs' band.
 */
export interface PhotoAnalysis {
  photo: string;
  analysed: boolean;
  faces: AnalysedFace[];
  people: AnalysedPerson[];
  reshape?: {
    bent: number; legs_faces: number; body?: number | null; body_found?: boolean | null;
    faces?: { gate: number; covered: boolean; share: number; glasses: boolean; eyes: number; chin: number; face: number }[];
  };
}
/** What `photo.layer_thumbnails` is asked: the layers drawn (all where left out), `height` pixels high (64, at most 256). */
export interface LayerThumbnailsParams { photo: string; height?: number; layers?: string[] }
/** A thumbnail of a layer: a PNG of it, and of its mask where it has one, as base64. */
export interface LayerThumbnail { layer: string; width: number; height: number; png: string; mask?: string }
/** What `photo.layer_thumbnails` answers: of the current version of the photo. */
export interface LayerThumbnails { photo: string; version: number; layers: LayerThumbnail[] }

// --- The AI runtime and models (spec §12.5).

/** Where inference runs: on the processor, or on the card through DirectML. */
export type AiDevice = 'cpu' | 'gpu';
/** Where the sessions of a model may run (video spec §8.1): on either device, on the processor only, or on the card only. */
export type AiDevices = 'any' | 'cpu' | 'gpu';
/** What is on this machine of a model or a runtime. */
export type AiModelState = 'missing' | 'installed' | 'imported' | 'corrupt' | 'unpinned' | 'partial';
/** An input or an output of a model's file, as the registry says it. */
export interface AiTensor {
  name: string;
  type: 'f32' | 'u8' | 'i64' | 'i32' | 'bool';
  /** −1 where a side is not fixed. */
  shape: number[];
  /** The name of each dimension that a session may fix (`batch`, `frames`, `height`), "" for a fixed one; none where none is named. */
  dims?: string[];
  layout?: 'nchw' | 'nhwc';
  range?: [low: number, high: number];
}
/** One entry of the key-value cache of a decoder graph: the input that takes it, the output that gives it anew, its shape (−1 its length, along `axis`), and whether it is given at the first step and kept (a cross-attention's). */
export interface AiCacheEntry { past: string; present: string; shape: number[]; axis: number; fixed?: boolean }
/** The key-value cache of a decoder graph run step by step: `{layer}` in the names of its entries runs over its layers. */
export interface AiCacheSpec { layers: number; entries: AiCacheEntry[] }
/**
 * A file of a model or of a runtime: its size and SHA-256 once the author pinned them (null before), where it is fetched from,
 * what it is (`role: "licence"` for a licence that goes with it; `data`, `vocabulary` and `config` for files that are read and not
 * run), its inputs and outputs, and where it is (or is being downloaded) under the folder of AI, and how it stands. Of a graph that
 * has a file per device (video spec §8.1): the device it is for (none: both), the graph it is, the files that go with it and are
 * downloaded with it (`with`: its external data), and the key-value cache of a decoder.
 */
export interface AiFile {
  name: string;
  size: number | null;
  sha256: string | null;
  urls: string[];
  role?: string;
  inputs?: AiTensor[];
  outputs?: AiTensor[];
  device?: AiDevice;
  graph?: string;
  with?: string[];
  cache?: AiCacheSpec;
  path: string;
  part: string;
  state: string;
}
/**
 * A runtime of the registry (the DirectML build of ONNX Runtime), with how it stands on this machine; `licence_missing` where its
 * files that run are there and one of its licence files is not.
 */
export interface AiRuntimeEntry {
  id: string; version: string; title: string; licence: string; files: AiFile[]; state: AiModelState; licence_missing?: boolean;
}
/**
 * A model of the registry, with how it stands on this machine, whether its sessions are loaded, and whether a licence file is
 * missing. Its `state` is that of the device in force (the runtime loaded, else the one wanted); an entry whose files name devices
 * tells the state of each beside it (`by_device`, video spec §8.1).
 */
export interface AiModelEntry {
  id: string;
  version: string;
  title: string;
  /** The kinds of the jobs that run it: a photo job's (`subject`), or a video job's written `video:<kind>`. */
  purpose: string[];
  licence: string;
  notice?: string;
  source: string;
  /** Estimated bytes while it is loaded. */
  memory: number;
  /** Estimated bytes on the graphics card while its sessions are made there. */
  vram?: number;
  /** Where its sessions may run; any device where none is told. */
  devices?: AiDevices;
  files: AiFile[];
  state: AiModelState;
  by_device?: { cpu: AiModelState; gpu: AiModelState };
  loaded: boolean;
  licence_missing?: boolean;
}
/**
 * The runtime of inference: whether it can run, on what, what is loaded, what is installed (the processor's library with its version
 * where it could be probed), why not (`problem`, and `detail` in words), the graphics adapter that the card's sessions use and whose
 * memory is read (the high-performance one, by its description), and the memory it holds (`gpu_models`: of the sessions made on the
 * card).
 */
export interface AiRuntimeState {
  available: boolean;
  device: AiDevice | null;
  wanted: AiDevice;
  loaded: { version: string; device: AiDevice } | null;
  cpu: { path: string; version: string | null } | null;
  gpu: { installed: boolean; version: string | null };
  problem?: string;
  detail?: string;
  adapter?: string | null;
  memory: { models: number; gpu_models?: number; card?: { used: number; budget: number } };
}
/** What `ai.models` is asked: nothing. */
export type AiModelsParams = Record<string, never>;
/** What `ai.models` answers. */
export interface AiModels { runtime: AiRuntimeState; runtimes: AiRuntimeEntry[]; models: AiModelEntry[] }
/** What `ai.configure` is asked: the device wanted. */
export interface AiConfigureParams { device: AiDevice }
/** What `ai.configure` answers: the device wanted, and whether it takes the next start of the engine. */
export interface AiConfigured { device: AiDevice; restart: boolean }
/** What `ai.remove` and `ai.verify` are asked: a model, or a runtime, by its id. */
export interface AiModelParams { model: string }
/** What `ai.import`, `ai.remove` and `ai.verify` answer: how the model (or runtime) stands now, and whether a licence file is missing. */
export interface AiModelStood { state: AiModelState; licence_missing?: boolean }
/** The notification `ai.changed`: what `ai.models` answers has changed, and is asked again. It has no params. */
export type AiChanged = Record<string, never>;
/** What `ai.import` is asked, by the main process alone: the model (or runtime) and the file chosen in the dialog of the system. */
export interface AiImportParams { model: string; path: string }

// --- What the agent sees of photos (spec §15): methods of the agent's, which the desktop does not call.

/** A rectangle in output pixels, as `photo.look` takes and gives it. */
export interface OutputArea { x: number; y: number; width: number; height: number }
/** What `photo.look` is asked: a part of a photo as it is shown (all of it where none is given), its scale, bits and version. */
export interface PhotoLookParams { photo: string; area?: OutputArea; scale?: number; bits?: 16 | 8; version?: number }
/** What `photo.look` answers: the part drawn as a PNG (base64), and its figures by channel, the shares clipped among them. */
export interface PhotoLooked {
  photo: string;
  version: number;
  width: number;
  height: number;
  area: OutputArea;
  scale: number;
  bits: 16 | 8;
  png: string;
  stats: { min: number[]; mean: number[]; max: number[]; clipped: { shadows: number[]; highlights: number[] } };
}
/** What `photos.list` is asked: the photos of an album (all where none is named), a page of them. */
export interface PhotosListParams { album?: string | null; offset?: number; limit?: number }
/** What `photos.list` answers: the albums, and a page of the photos with what the agent tells of each. */
export interface PhotosListed {
  albums: { id: string; name: string; parent?: string; photos: string[] }[];
  photos: {
    id: string; media: string; file: string; width: number; height: number; rating: number; flag: PhotoFlag; label: PhotoLabel | null;
    version: number; versions: number; layers: number; edited: boolean; selection: boolean;
  }[];
  total: number;
  offset: number;
}

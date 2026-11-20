/**
 * The presets of Quick Export (plan of phase 5, T12; DaVinci Resolve's Quick Export, Reference Manual 20, p. 650–652): which of the
 * render presets its dialog offers, what is said of one once it is applied to a timeline, and the export that it asks for. The
 * presets are the engine's (`render.presets.list`), and one is applied by the engine (`render.presets.apply`): the page works out
 * nothing of a preset itself.
 */
import type { RenderCodec, RenderOptions, RenderQuality } from '../engine';
import { isRenderPreset, quickExportPresets, type RenderPreset, type RenderPresetApplied, type RenderPresetSettings } from './queue';

/**
 * The presets that Quick Export offers, of what `render.presets.list` answered: those marked for it (`quick_export`), of the
 * studio's and of the user's, in the order they are listed, that write one film or the sound alone. A preset that renders each
 * clip as a file of its own is of the Deliver page, as only Single Clip presets are of Quick Export in DaVinci Resolve. What is
 * no preset as the page reads one is left out.
 */
export function quickPresets(listed: unknown): RenderPreset[] {
  const presets = typeof listed === 'object' && listed !== null ? (listed as { presets?: unknown }).presets : undefined;
  if (!Array.isArray(presets)) return [];
  // Which presets are marked for Quick Export is said in one place (`quickExportPresets`).
  return quickExportPresets(presets.filter(isRenderPreset)).filter(preset => preset.settings.mode !== 'clips');
}

/** What is said of a preset applied to a timeline: the size of its picture, its codec, its rate of bits or its quality, and its sound. */
export interface PresetFacts {
  /** The size of the picture of the file; null, that of the timeline. */
  size: { width: number; height: number } | null;
  /** The codec of the picture; null, the sound alone. */
  codec: RenderCodec | null;
  /** The mean megabits a second of the picture, as they are said (`8`, `7.5`); null, a constant quality. */
  megabits: string | null;
  quality: RenderQuality | null;
  /** The codec of the sound (null: the engine's own for the file) and the kilobits a second of it, where it has a rate. */
  sound: { codec: string | null; kilobits: number | null };
}

/** Megabits a second as they are said, to a tenth: `8`, `7.5`, `11.2`. */
export function megabitsOf(bits: number): string {
  return String(Math.round(bits / 100_000) / 10);
}

/** What is said of the settings that a preset gave an export. */
export function presetFacts(settings: RenderPresetSettings): PresetFacts {
  const average = settings.bitrate?.average;
  const bitrate = settings.audio?.bitrate;
  return {
    size: settings.size === undefined ? null : { width: settings.size.width, height: settings.size.height },
    codec: settings.codec ?? null,
    megabits: average === undefined ? null : megabitsOf(average),
    quality: average === undefined ? settings.quality ?? null : null,
    sound: { codec: settings.audio?.codec ?? null, kilobits: bitrate === undefined ? null : Math.round(bitrate / 1000) },
  };
}

/**
 * The export that Quick Export asks for with a preset applied: the settings that the engine gave, the name of the timeline (which
 * Save As suggests), the subtitle tracks checked, the range marked, and the extension of the preset, which Save As offers first.
 * It is started as any export of the dialog is (`render.start`), not through the queue.
 */
export function quickOptions(
  applied: RenderPresetApplied,
  more: { name: string; subtitle_tracks: string[]; range?: { from: number; to: number } | null },
): RenderOptions & { name: string } {
  const { name, subtitle_tracks, range } = more;
  return {
    ...applied.settings, name, subtitle_tracks, extension: applied.extension,
    ...(range === undefined || range === null ? {} : { range }),
  };
}

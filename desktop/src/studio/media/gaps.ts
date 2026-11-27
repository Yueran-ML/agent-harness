import type { ImportGaps } from '../engine';

/**
 * The frames missing from a sequence of CinemaDNG, as the user is told of them (PROTOCOL.md, Camera raw): as it is
 * taken in (`gaps` of the answer to `media.import`), and in the camera metadata of its details (`missing_count` and
 * `missing_frames` of `said.metadata` of `raw.get`). A gap is drawn as the frame before it; nobody is to find that out
 * by playing the clip.
 */

/** The names of the camera metadata of a sequence that say its gaps, and its sound: shown in words, not by these names. */
export const GAP_KEYS = { count: 'missing_count', runs: 'missing_frames', sound: 'sound_file' } as const;

/**
 * The first runs of the frames missing from a sequence, as they are shown: `3-4, 9`, by the numbers of the files, and
 * an ellipsis after them where more are missing than the runs hold (the engine tells the first five).
 */
export function runsOf(gaps: Pick<ImportGaps, 'missing' | 'ranges'>): string {
  const runs = gaps.ranges.map(([first, last]) => (first === last ? String(first) : `${first}-${last}`));
  const held = gaps.ranges.reduce((sum, [first, last]) => sum + Math.max(0, last - first + 1), 0);
  if (held < gaps.missing) runs.push('…');
  return runs.join(', ');
}

/** What the user is told of the sequences taken in with frames missing: a sentence of each, in the order of the answer. */
export function gapsSaid(
  gaps: readonly ImportGaps[],
  framesMissing: (name: string, missing: number, runs: string) => string,
): string {
  return gaps.map(each => framesMissing(each.name, each.missing, runsOf(each))).join(' ');
}

/**
 * The gaps of a sequence as its camera metadata says them, in one line (`3 (3, 7-8)`); none where it says none. The
 * runs are written by the engine as `runsOf` writes them.
 */
export function gapsOfMetadata(metadata: Record<string, string>): string | null {
  const count = metadata[GAP_KEYS.count];
  if (!count) return null;
  const runs = metadata[GAP_KEYS.runs];
  return runs ? `${count} (${runs})` : count;
}

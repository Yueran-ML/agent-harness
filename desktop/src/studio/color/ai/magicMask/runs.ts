/**
 * The source frames that a Magic Mask's tracking has reached, as runs (`video.series` and the progress of its jobs tell them as
 * `[first, last]` inclusive), and the frames that its buttons go to: where a run begins and ends about the playhead. Pure.
 */

/** Frames from `first` to `last`, both among them. */
export type Run = readonly [first: number, last: number];

/** Runs of frames joined into the fewest: in order, those that overlap or touch made one. Runs that are no runs are left out. */
export function mergeRuns(...lists: readonly (readonly Run[] | undefined)[]): Run[] {
  const all = lists.flatMap(list => list ?? [])
    .filter(([first, last]) => Number.isFinite(first) && Number.isFinite(last) && first <= last)
    .map(([first, last]): Run => [first, last])
    .sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const merged: [number, number][] = [];
  for (const [first, last] of all) {
    const end = merged[merged.length - 1];
    if (end !== undefined && first <= end[1] + 1) end[1] = Math.max(end[1], last);
    else merged.push([first, last]);
  }
  return merged;
}

/** Whether a frame is in one of the runs. */
export function holds(runs: readonly Run[], frame: number): boolean {
  return runs.some(([first, last]) => first <= frame && frame <= last);
}

/** The run that holds a frame, else the nearest to it (the earlier where two are as near); none where there is no run. */
export function runNear(runs: readonly Run[], frame: number): Run | null {
  let best: { run: Run; far: number } | null = null;
  for (const run of runs) {
    const far = frame < run[0] ? run[0] - frame : frame > run[1] ? frame - run[1] : 0;
    if (best === null || far < best.far) best = { run, far };
  }
  return best?.run ?? null;
}

/** The runs kept within the frames of a clip, from `first` to `last`. */
export function within(runs: readonly Run[], first: number, last: number): Run[] {
  return runs.flatMap(([from, to]): Run[] => {
    const [low, high] = [Math.max(from, first), Math.min(to, last)];
    return low <= high ? [[low, high]] : [];
  });
}

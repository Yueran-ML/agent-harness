import type { AiContext } from '../../ai/context';

/** What the Fairlight page gives the Tracker Controls of its viewer. */
export interface PanTrackerProps {
  ctx: AiContext;
  /** The timeline that the viewer shows. */
  timeline: string;
  /** The track of sound whose pan is written: the one chosen, or null where none of sound is (the controls then say why). */
  track: string | null;
  /** The frame of the timeline at the playhead. */
  frame: number;
  /** The In and Out of the timeline, Out not included (as the marks of a timeline are), or null where either is not set. */
  range: [number, number] | null;
}

/**
 * The Tracker Controls of the Fairlight viewer (spec of the video AI round, §14.7; Reference Manual 20, pp. 3900–3903): a place kept
 * for them along the viewer's lower edge, shown by Show Tracker Controls of the viewer's tools menu, which Auto, L–R, F–B, Track, the
 * Tracker Object and Show Tracker Coordinates take. V4-08 rewrites this file whole, keeping these props, which the page gives it.
 */
export function PanTracker({ timeline, track, frame, range }: PanTrackerProps) {
  return <div className="pan-tracker" data-timeline={timeline} data-track={track ?? undefined} data-frame={frame}
    data-range={range === null ? undefined : range.join(' ')} data-test="pan-tracker" />;
}

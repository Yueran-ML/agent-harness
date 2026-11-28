import { useEffect, useMemo, useState } from 'react';
import type { AiClipDrawingProps } from '../../ai/context';
import type { MediaBeats } from '../../videoAiEngine';
import { beatPaths, beatsKey, beatsOf, beatsShown, clipBeats, densityOf, drawBeats, heldBeats, NO_BEATS } from './beats';
import '../../ai/editAi.css';

/**
 * The beats and downbeats of the media of a clip of sound, drawn on the clip (spec of the video AI round, §17.6 and §13.5; Reference
 * Manual 20, p. 643: Detect Music Beats marks the beats on the clip, and they snap): a thin line at each beat, a stronger one at each
 * downbeat, from the top of the clip to its bottom, beneath the pointer, which goes on to the clip.
 *
 * `ClipView` mounts it only for a clip whose media has beats (`ai.beats`). It asks `media.beats` once for the media and the digest of
 * its analysis (`beatsOf`), so that the clips of one media share the answer, and a clip drawn again finds it at once. The beats fall
 * on the clip through its speed, its direction and its speed points (`clipBeats`); at a zoom where they would lie closer than a few
 * pixels only the downbeats are drawn, and closer still none (`densityOf`). The lines are one SVG over the clip, whose box is the
 * clip's frames, so that they stay on their frames as the clip is stretched; and the lines drawn are the targets that snapping takes
 * (`drawBeats`, `snap.ts`), so that what is dragged near a line that shows snaps to it, and to none that does not show.
 */
export function BeatLines({ clip, media, pixelsPerFrame, rate, bridge, session }: AiClipDrawingProps) {
  const digest = media.ai?.beats?.digest ?? null;
  const key = digest === null ? null : beatsKey(session, media.id, digest);
  const [got, setGot] = useState<{ key: string; beats: MediaBeats | null } | null>(() => {
    const held = key === null ? null : heldBeats(key);
    return key === null || held === null ? null : { key, beats: held.beats };
  });
  useEffect(() => {
    if (digest === null) return undefined;
    let live = true;
    const asked = beatsKey(session, media.id, digest);
    void beatsOf(bridge, session, media.id, digest).then((beats) => {
      if (live) setGot(old => (old !== null && old.key === asked && old.beats === beats ? old : { key: asked, beats }));
    });
    return () => { live = false; };
  }, [bridge, session, media.id, digest]);
  const beats = got !== null && got.key === key ? got.beats : null;
  const all = useMemo(() => (beats === null ? NO_BEATS : clipBeats(clip, rate, beats)), [beats, clip, rate]);
  // Worked out again at a zoom, not as the timeline scrolls.
  const density = useMemo(() => densityOf(all, pixelsPerFrame), [all, pixelsPerFrame]);
  const shown = useMemo(() => beatsShown(all, density), [all, density]);
  useEffect(() => (shown.length === 0 ? undefined : drawBeats(clip, shown.map(beat => beat.frame))), [clip, shown]);
  const paths = useMemo(() => beatPaths(shown, clip.start), [shown, clip.start]);
  if (shown.length === 0) return null;
  return <svg className="timeline-beats" viewBox={`0 0 ${clip.length} 1`} preserveAspectRatio="none" aria-hidden="true" data-clip={clip.id}
    data-beats={shown.length} data-test="beat-lines">
    {paths.beats !== '' && <path className="timeline-beat" d={paths.beats} />}
    {paths.downbeats !== '' && <path className="timeline-downbeat" d={paths.downbeats} />}
  </svg>;
}

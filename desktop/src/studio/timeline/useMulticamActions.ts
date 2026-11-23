import { useMemo, useRef } from 'react';
import type { EngineBridge } from '../../bridge';
import { callEngine, type Clip, type Media, type Monitor, type Timeline } from '../engine';
import { matchedSource, type MulticamActions } from './multicamClip';

/**
 * What a multicam clip of the timeline of the Edit or the Cut page may do there beyond its edits:
 * Open in Timeline shows the multicam clip on the page's timeline, as the button of the media pool
 * does (Reference Manual 20, p. 895); Match Frame loads the source viewer with the media that the
 * clip shows, of its angle for a multicam clip, and puts its playhead at the matching frame (pp. 885,
 * 899), and the keys go to the source viewer, as they do when media is opened from the pool. The
 * same object for as long as the page lives: what it reads is read when it is used.
 */
export function useMulticamActions({ bridge, timelines, media, onSelect, onFocus, onFailure }: {
  bridge: Pick<EngineBridge, 'call'>; timelines: readonly Timeline[]; media: readonly Media[];
  onSelect: (timeline: string) => void; onFocus: (monitor: Monitor) => void; onFailure: (failure: unknown) => void;
}): MulticamActions {
  const now = useRef({ bridge, timelines, media, onSelect, onFocus, onFailure });
  now.current = { bridge, timelines, media, onSelect, onFocus, onFailure };
  return useMemo<MulticamActions>(() => ({
    openTimeline: (timeline: string) => { now.current.onSelect(timeline); now.current.onFocus('timeline'); },
    matchFrame: (timeline: Timeline, clip: Clip, frame: number) => {
      const { bridge: engine, timelines: all, media: pool } = now.current;
      const found = matchedSource(all, pool, timeline, clip, frame);
      if (!found) return false;
      now.current.onFocus('source');
      void callEngine(engine, 'transport.load', { monitor: 'source', media: found.media })
        .then(() => callEngine(engine, 'transport.seek', { monitor: 'source', frame: found.frame, scrubbing: false }))
        .catch((failure: unknown) => now.current.onFailure(failure));
      return true;
    },
  }), []);
}

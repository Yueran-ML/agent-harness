import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import { callEngine, type Media } from '../engine';
import { Thumbnail, Thumbnails } from '../media/Thumbnails';
import { cameraOf, type SyncBin as Told } from './synced';
import './SyncBin.css';

/**
 * The Sync Bin of the Cut page (Reference Manual 20, pp. 572–575), in its simple form: in place of
 * the media pool, the media whose source timecode covers the clip under the playhead, in step with
 * the timeline, in the order of their cameras. A click loads one into the viewer at its frame in
 * sync with the playhead, ready for Source Overwrite. The medium of the clip under the playhead is
 * marked, as DaVinci Resolve marks the camera that is on the timeline.
 *
 * The engine is asked again as the playhead moves, one question at a time: while one is answered,
 * only the last place asked for waits, so a playing timeline does not stack up questions.
 */
export function SyncBin({ bridge, session, revision, timeline, frame, media, loaded, onLoad, onFailure, onBack }: {
  onBack?: () => void;
  bridge: Pick<EngineBridge, 'call'>;
  session: number;
  revision: number;
  /** The timeline that the Cut page edits, and the frame of its playhead. */
  timeline: string | null;
  frame: number;
  media: readonly Media[];
  /** The medium that the source monitor has. */
  loaded: string | null;
  /** Load a medium into the viewer at its frame. */
  onLoad: (media: string, frame: number) => void;
  onFailure: (failure: unknown) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.cutPage;
  const hints = words.hint.studio.cutPage;
  const [readError, setReadError] = useState(false);
  const [told, setTold] = useState<Told | null>(null);
  const wanted = useRef<{ key: string; params: Record<string, unknown> } | null>(null);
  const busy = useRef(false);
  const live = useRef(true);
  const failed = useRef(onFailure);
  failed.current = onFailure;
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);
  const ask = useCallback(() => {
    const asked = wanted.current;
    if (busy.current || asked === null) return;
    busy.current = true;
    setReadError(false);
    // The answer is shown even where the playhead has moved on since: it is one question behind at most.
    void callEngine(bridge, 'timeline.sync_bin', asked.params)
      .then(answer => { if (live.current && wanted.current?.params.timeline === asked.params.timeline) setTold(answer); },
        failure => { if (live.current && wanted.current?.key === asked.key) { setReadError(true); setTold(null); failed.current(failure); } })
      .finally(() => {
        busy.current = false;
        if (live.current && wanted.current !== null && wanted.current.key !== asked.key) ask();
      });
  }, [bridge]);
  useEffect(() => {
    if (timeline === null) { wanted.current = null; setTold(null); return; }
    wanted.current = { key: `${session}/${revision}/${timeline}/${frame}`, params: { timeline, at: frame } };
    ask();
  }, [session, revision, timeline, frame, ask]);
  const byId = useMemo(() => new Map(media.map(each => [each.id, each])), [media]);
  // The pictures of the media are those of the pool's thumbnails, kept for this project only.
  const thumbnails = useMemo(() => new Thumbnails(bridge), [bridge, session]);

  const said = timeline === null ? words.label.studio.syncBinStart
    : readError ? words.label.studio.syncReadError : told === null ? words.label.studio.askSyncBin
    : told.reference === null ? (told.why === 'no_timecode' ? hints.syncBinNoTimecode : hints.syncBinNothing)
      : told.media.length === 0 ? hints.syncBinEmpty : null;
  return <section className="sync-bin" aria-label={labels.syncBinList} data-test="sync-bin">
    <header><strong>{labels.syncBin}</strong> {onBack && <button type="button" className="btn btn-quiet" onClick={onBack}>{words.label.studio.poolReturn}</button>}</header>
    {said !== null && <p className="caption sync-bin-none" data-test="sync-bin-none">{said}</p>}
    {told !== null && told.media.length > 0 && <ul className="sync-bin-list">
      {told.media.map(item => {
        const one = byId.get(item.media);
        const camera = cameraOf(item);
        return <li key={item.media}>
          <button type="button" className="sync-bin-item" aria-pressed={loaded === item.media} title={item.name}
            data-current={item.current ? '' : undefined} data-media={item.media} data-frame={item.frame}
            onClick={() => onLoad(item.media, item.frame)} data-test="sync-bin-item">
            {one && <Thumbnail media={one} cache={thumbnails} />}
            <span className="sync-bin-name">{item.name}</span>
            {camera !== null && <span className="sync-bin-camera">{camera}</span>}
          </button>
        </li>;
      })}
    </ul>}
  </section>;
}

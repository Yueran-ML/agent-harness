/**
 * The viewer of the Color page as it grades a photo (Resolve 21): the timeline monitor shows the current photo in place of its
 * timeline (`viewer.photo`), graded by the grade of its current version through the pipeline of the Color page, fitted, at 1:1,
 * zoomed and panned by the view as the Photo page has it; and gives its timeline back as the page grades clips again or is left
 * (`viewer.photo {photo: null}`). The answer to the last asking is the one that counts. Whether the picture shown is a draft and
 * which LUTs it lacks are asked again as the project changes, and once the sharp picture has followed.
 */
import { useEffect, useRef, useState } from 'react';
import type { EngineBridge } from '../../bridge';
import { callEngine, type MissingLut, type ViewerPhoto } from '../engine';

/** How long after a change the monitor is asked again what it shows: once the engine has drawn the sharp picture after a draft. */
export const PHOTO_SETTLED_MS = 400;

/** What the monitor shows of the photo graded: being asked to show it, showing it, or unable to. */
export type PhotoMonitorState =
  | { state: 'none' }
  | { state: 'showing'; photo: string }
  | { state: 'shown'; photo: string; answer: ViewerPhoto }
  | { state: 'failed'; photo: string; message: string };

export interface PhotoMonitor {
  retry: () => void;
  shown: PhotoMonitorState;
  /** Whether the view is to be shown: once the engine has drawn a photo for it, and while the next is drawn. */
  active: boolean;
  /** Whether the photo asked for is shown now: the scopes, Highlight and the pickers then measure it. */
  ready: boolean;
  /** Whether the picture shown is a draft, and the LUTs that it lacks, as the engine last said, of the photo shown. */
  status: { draft: boolean; missing: MissingLut[] } | null;
}

export function usePhotoMonitor({ bridge, session, native, photo, revision }: {
  bridge: Pick<EngineBridge, 'call'>;
  session: number;
  /** Whether the shell lays the engine's view over the viewer: only then is a photo shown on the monitor. */
  native: boolean;
  /** The photo to show, or null where the page grades clips (or has no photo to grade): the monitor then shows its timeline. */
  photo: string | null;
  revision: number;
}): PhotoMonitor {
  const [shown, setShown] = useState<PhotoMonitorState>({ state: 'none' });
  const [status, setStatus] = useState<{ photo: string; draft: boolean; missing: MissingLut[] } | null>(null);
  const asking = useRef(0);
  // Whether the monitor was asked to show a photo and not yet to show its timeline again.
  const [attempt, retry] = useState(0);
  const showing = useRef(false);
  const everShown = useRef(false);
  const live = useRef(true);
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);

  useEffect(() => {
    const turn = ++asking.current;
    if (!native || photo === null) {
      setShown({ state: 'none' });
      everShown.current = false;
      if (showing.current) {
        showing.current = false;
        void callEngine(bridge, 'viewer.photo', { photo: null }, { expectedSession: session }).catch(() => {});
      }
      return;
    }
    showing.current = true;
    setShown({ state: 'showing', photo });
    callEngine(bridge, 'viewer.photo', { photo, ants: false }, { expectedSession: session }).then((answer) => {
      if (!live.current || turn !== asking.current) return;
      everShown.current = true;
      setShown({ state: 'shown', photo, answer });
      setStatus({ photo, draft: answer.draft === true, missing: answer.missing_luts ?? [] });
    }, (failure: unknown) => {
      if (!live.current || turn !== asking.current) return;
      setShown({ state: 'failed', photo, message: failure instanceof Error ? failure.message : String(failure) });
    });
  }, [bridge, session, native, photo, attempt]);
  // Left (another page, or another engine): the monitor shows its timeline again.
  useEffect(() => () => {
    if (!showing.current) return;
    showing.current = false;
    void callEngine(bridge, 'viewer.photo', { photo: null }, { expectedSession: session }).catch(() => {});
  }, [bridge, session]);

  const shownPhoto = shown.state === 'shown' ? shown.photo : null;
  useEffect(() => {
    if (!native || shownPhoto === null) return undefined;
    let over = false;
    const ask = () => callEngine(bridge, 'viewer.photo', {}, { expectedSession: session }).then((answer) => {
      if (!over && live.current && answer.photo === shownPhoto) {
        setStatus({ photo: shownPhoto, draft: answer.draft === true, missing: answer.missing_luts ?? [] });
      }
    }, () => {});
    void ask();
    const later = setTimeout(() => { void ask(); }, PHOTO_SETTLED_MS);
    return () => { over = true; clearTimeout(later); };
  }, [bridge, session, native, shownPhoto, revision]);

  const ready = photo !== null && shown.state === 'shown' && shown.photo === photo;
  return {
    shown,
    retry: () => retry(count => count + 1),
    active: ready || (shown.state === 'showing' && everShown.current),
    ready,
    status: status !== null && status.photo === photo ? { draft: status.draft, missing: status.missing } : null,
  };
}

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { EngineBridge } from '../../bridge';
import { useWords } from '../../app/locale';
import type { Media } from '../engine';

type Relink = { missing: ReadonlySet<string>; busy: boolean; choose: (ids: string[], folder: boolean) => void };
export const RelinkContext = createContext<Relink | null>(null);

export function useRelink(bridge: EngineBridge, session: number, language: string, media: readonly Media[],
  report: (message: { said: string; detail: string } | null) => void) {
  const labels = useWords().label.studio.media;
  const [missing, setMissing] = useState<Set<string>>(() => new Set());
  const [busy, setBusy] = useState(false);
  const [refresh, update] = useState(0);
  const active = useRef(session);
  active.current = session;
  // Only rescan after a path change, not on every proxy notification or source mark.
  const paths = useMemo(() => JSON.stringify(media.map(item => [item.id, item.path])), [media]);
  useEffect(() => {
    if (!session || !bridge.missingMedia) return;
    let current = true;
    const scan = () => {
      void bridge.missingMedia?.(session).then(ids => { if (current) setMissing(new Set(ids)); }, () => {});
    };
    scan();
    window.addEventListener('focus', scan);
    return () => { current = false; window.removeEventListener('focus', scan); };
  }, [paths, bridge, session, refresh]);
  const choose = useCallback(async (ids: string[], folder: boolean) => {
    if (busy || !bridge.relinkMedia || active.current !== session) return;
    setBusy(true);
    try {
      const answer = await bridge.relinkMedia({ session, ids, folder, language });
      if (active.current !== session) return;
      if (!answer.ok) throw new Error(answer.error.message);
      if (!answer.result) return;
      const failed = new Set(answer.result.failed);
      const names = media.filter(item => failed.has(item.id)).map(item => item.name);
      report(failed.size ? { said: labels.relinkFailed, detail: names.join(', ') } : null);
      update(value => value + 1);
    } catch (failure) {
      if (active.current === session) report({ said: labels.relinkFailed, detail: String(failure) });
    } finally { setBusy(false); }
  }, [bridge, session, busy, labels, language, media, report]);
  return useMemo(() => bridge.relinkMedia ? { missing, busy, choose } : null, [bridge, busy, choose, missing]);
}

export function OfflineMark({ id, timeline }: { id: string; timeline?: boolean }) {
  const state = useContext(RelinkContext);
  const labels = useWords().label.studio.media;
  if (!state?.missing.has(id)) return null;
  return <button type="button" className="btn btn-quiet" aria-label={labels.relink} title={labels.offlineFile + ' · ' + labels.relink}
    style={{ color: 'var(--danger, #e85a56)', pointerEvents: 'auto', padding: '0 3px', position: timeline ? 'absolute' : 'relative', right: timeline ? 6 : undefined, top: timeline ? 1 : undefined, zIndex: 3 }}
    disabled={state.busy} onPointerDown={event => event.stopPropagation()} onDoubleClick={event => event.stopPropagation()}
    onClick={event => { event.stopPropagation(); state.choose([id], false); }}>⚠</button>;
}

import { useEffect, useRef } from 'react';

/** Start immediately after a change of subject. Collapse revisions during a drag and never
 * overlap requests for that subject. The caller publishes only the most recent answer. */
export function useRevisionQuery(bridge: object, session: number, key: string | null, revision: number,
  query: (current: () => boolean) => Promise<void>) {
  const active = useRef<{ bridge: object; session: number; key: string; task?: Promise<void> } | null>(null);
  useEffect(() => {
    if (key === null) { active.current = null; return; }
    const last = active.current;
    const fresh = !last || last.bridge !== bridge || last.session !== session || last.key !== key;
    const state: NonNullable<typeof last> = fresh ? { bridge, session, key } : last;
    active.current = state;
    let live = true;
    const start = async () => {
      if (state.task) await state.task;
      if (!live) return;
      const task = query(() => live);
      state.task = task;
      try { await task; } finally { if (state.task === task) state.task = undefined; }
    };
    let timer: ReturnType<typeof setTimeout> | undefined;
    if (fresh) void start(); else timer = setTimeout(() => void start(), 220);
    return () => { live = false; clearTimeout(timer); };
  }, [bridge, session, key, revision]);
}

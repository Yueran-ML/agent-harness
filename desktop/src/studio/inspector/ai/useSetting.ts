import { useRef, useState } from 'react';

/** Merge successive edits into the value awaiting the engine's acknowledgement. */
export function useSetting<T>(key: string, stored: T) {
  const [pending, setPending] = useState<{ key: string; value: T } | null>(null);
  const latest = useRef(pending);
  const give = (next: T, work: Promise<boolean>) => {
    const entry = { key, value: next };
    latest.current = entry;
    setPending(entry);
    void work.finally(() => {
      if (latest.current === entry) { latest.current = null; setPending(null); }
    }).catch(() => {});
  };
  return [pending?.key === key ? pending.value : stored, give] as const;
}

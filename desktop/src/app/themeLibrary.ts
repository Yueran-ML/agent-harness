/**
 * The themes of the user's own as the page reaches them: through the shell in the desktop app,
 * which keeps them as files, or kept in memory for the replay in a browser (`createMockThemes`).
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import type { ThemeEntry, ThemesBridge } from '../bridge';
import { createMockThemes } from '../mock';

let replay: ThemesBridge | null = null;

/** Where the themes of the user's own are kept for this page. */
export function themeShelf(): ThemesBridge {
  return window.columbina?.themes ?? (replay ??= createMockThemes());
}

export interface ThemeLibrary {
  /** The themes of the user's own as they were read last, by the names of their files; null until they were. */
  themes: ThemeEntry[] | null;
  /** Read them again. */
  reload: () => void;
  /** Take a theme that was just kept into the list, before the folder is read again. */
  put: (entry: ThemeEntry) => void;
}

const byId = (one: ThemeEntry, other: ThemeEntry) => (one.id < other.id ? -1 : one.id > other.id ? 1 : 0);

/** The themes of the user's own, read when the page begins and again whenever their folder changes. */
export function useThemeLibrary(): ThemeLibrary {
  const [themes, setThemes] = useState<ThemeEntry[] | null>(null);
  // Each reading is counted, so that one that was overtaken by another says nothing.
  const readings = useRef(0);
  const reload = useCallback(() => {
    const reading = ++readings.current;
    void Promise.resolve().then(() => themeShelf().list()).then((listed) => {
      if (reading === readings.current) setThemes(Array.isArray(listed?.themes) ? [...listed.themes].sort(byId) : []);
    }, () => { /* What cannot be read is read at the next change. */ });
  }, []);
  useEffect(() => {
    reload();
    return themeShelf().onChanged(reload);
  }, [reload]);
  const put = useCallback((entry: ThemeEntry) => {
    readings.current += 1;
    setThemes(listed => [...(listed ?? []).filter(each => each.id !== entry.id), entry].sort(byId));
  }, []);
  return { themes, reload, put };
}

import { useCallback, useRef, useSyncExternalStore, type Dispatch, type SetStateAction } from 'react';

/** State that outlives a page, but never its project session. Cut's two views subscribe to the same editing fields. */
type Field = { value: unknown; listeners: Set<() => void> };
type Fields = Map<string, Field>;
const sessions = new WeakMap<object, { session: number; pages: Map<string, Fields> }>();

export function pageState(bridge: { call: object }, session: number, page: string, timeline?: string): Fields {
  // A new wrapper around the same session's call function is still the same connection.
  let project = sessions.get(bridge.call);
  if (project?.session !== session) {
    project = { session, pages: new Map() };
    sessions.set(bridge.call, project);
  }
  const key = JSON.stringify([page, timeline]);
  let fields = project.pages.get(key);
  if (!fields) {
    fields = new Map();
    project.pages.set(key, fields);
  }
  return fields;
}

export function usePageState<T>(fields: Fields, name: string, initial: T | (() => T)): [T, Dispatch<SetStateAction<T>>] {
  if (!fields.has(name)) {
    const value = typeof initial === 'function' ? (initial as () => T)() : initial;
    fields.set(name, { value, listeners: new Set() });
  }
  const field = fields.get(name)!;
  const subscribe = useCallback((listener: () => void) => {
    field.listeners.add(listener);
    return () => { field.listeners.delete(listener); };
  }, [field]);
  const value = useSyncExternalStore(subscribe, () => field.value as T);
  const current = useRef(field);
  current.current = field;
  // As with useState, a stable setter can also be used by the page's keyboard handlers.
  const write = useCallback((change: SetStateAction<T>) => {
    const entry = current.current;
    const next = typeof change === 'function' ? (change as (old: T) => T)(entry.value as T) : change;
    if (Object.is(next, entry.value)) return;
    entry.value = next;
    for (const listener of entry.listeners) listener();
  }, []);
  return [value, write];
}

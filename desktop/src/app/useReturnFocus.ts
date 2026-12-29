import { useLayoutEffect, useRef } from 'react';

/** The action button can be replaced by an inline editor and mounted again on cancel. */
export function useReturnFocus(open: string | null) {
  const buttons = useRef(new Map<string, HTMLButtonElement>());
  const previous = useRef<string | null>(null);
  useLayoutEffect(() => {
    const key = previous.current;
    previous.current = open;
    if (key !== null && open === null && document.activeElement === document.body) {
      buttons.current.get(key)?.focus();
    }
  }, [open]);
  return (key: string) => (button: HTMLButtonElement | null) => {
    if (button) buttons.current.set(key, button);
    else buttons.current.delete(key);
  };
}

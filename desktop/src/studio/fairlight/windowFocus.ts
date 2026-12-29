import { useLayoutEffect, type RefObject } from 'react';

export function useWindowFocus(panel: RefObject<HTMLElement | null>, enabled = true) {
  useLayoutEffect(() => {
    const node = panel.current;
    if (!node || !enabled) return;
    const opener = document.activeElement;
    node.focus({ preventScroll: true });
    return () => {
      if (opener instanceof HTMLElement && opener.isConnected &&
          (document.activeElement === document.body || node.contains(document.activeElement))) opener.focus({ preventScroll: true });
    };
  }, [panel, enabled]);
}

import {
  useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject, type SyntheticEvent,
} from 'react';
import { createPortal } from 'react-dom';
import { overlayMoved, useOverlay } from '../../app/overlay';
import { onMac } from '../../app/system';
import '../fairlight/routing.css';

/** Where a menu opens: under an element (a button), or at a point of the window (a right-click). */
export type MenuAnchor = RefObject<HTMLElement | null> | { x: number; y: number };

const MARGIN = 4;
const items = (box: HTMLElement) => [...box.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')];
const stop = (event: SyntheticEvent) => event.stopPropagation();
/** Nothing has the focus, or what had it is in the menu that is going away. */
const lost = (focus: Element | null, popup: HTMLElement) =>
  focus === null || focus === document.body || popup.contains(focus);

/**
 * A small menu of the mixer, laid over the window so that a strip that scrolls or clips its
 * overflow does not cut it off. It stays by its anchor as the page scrolls or the window is
 * resized, and within the window. It takes the focus to its first item; the arrows, Home and End
 * go along it, Enter and Space choose (with their modifiers), and Escape or a press elsewhere
 * puts it away, giving the focus back to where it was.
 *
 * It says where it lies, so that the engine's view is hidden only where the menu reaches the
 * viewer; the keys of the page are held back while it is open wherever it lies.
 */
export function PortalMenu({ anchor, label, onClose, children, className = 'route-menu', test }: {
  anchor: MenuAnchor; label: string; onClose: () => void; children: ReactNode; className?: string;
  /** What the tests find it by (`data-test`). */
  test?: string;
}) {
  const menu = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState({ left: MARGIN, top: MARGIN });
  const now = useRef({ anchor, onClose });
  now.current = { anchor, onClose };
  const [opener] = useState(() => {
    const focus = document.activeElement;
    return focus instanceof HTMLElement && focus !== document.body ? focus : null;
  });
  const boxes = useCallback(() => (menu.current ? [menu.current.getBoundingClientRect()] : []), []);
  useOverlay(true, boxes);
  // It is drawn first in the corner of the window and then put by its anchor: where it lies is looked at again.
  useLayoutEffect(() => { overlayMoved(); }, [position]);
  useLayoutEffect(() => {
    const popup = menu.current;
    if (!popup) return;
    const place = () => {
      const at = now.current.anchor, box = popup.getBoundingClientRect();
      const point = 'current' in at ? at.current?.getBoundingClientRect() : { left: at.x, bottom: at.y };
      if (!point) return;
      const left = Math.max(MARGIN, Math.min(point.left, window.innerWidth - box.width - MARGIN));
      const top = Math.max(MARGIN, Math.min(point.bottom, window.innerHeight - box.height - MARGIN));
      setPosition(old => old.left === left && old.top === top ? old : { left, top });
    };
    place();
    items(popup)[0]?.focus();
    window.addEventListener('resize', place);
    window.addEventListener('scroll', place, true);
    return () => {
      window.removeEventListener('resize', place);
      window.removeEventListener('scroll', place, true);
      const at = now.current.anchor, button = 'current' in at ? at.current : opener;
      if (!lost(document.activeElement, popup)) return;
      const restore = () => {
        if (button?.isConnected && lost(document.activeElement, popup)) button.focus({ preventScroll: true });
      };
      // An anchor disabled while the choice was sent is enabled again by the commit that puts
      // the menu away, after this: it takes the focus once that commit is done.
      if (button && 'disabled' in button && button.disabled) queueMicrotask(restore);
      else restore();
    };
  }, [opener]);
  useEffect(() => {
    const away = (event: PointerEvent) => {
      const target = event.target as Node, at = now.current.anchor;
      if (menu.current?.contains(target) || ('current' in at && at.current?.contains(target))) return;
      now.current.onClose();
    };
    document.addEventListener('pointerdown', away);
    return () => document.removeEventListener('pointerdown', away);
  }, []);
  return createPortal(<div ref={menu} className={className} data-studio-portal="" role="menu" aria-label={label} data-test={test}
    style={{ ...position, zIndex: 10000, maxHeight: 'min(250px, calc(100vh - 8px))', maxWidth: 'calc(100vw - 8px)' }}
    onPointerDown={stop} onMouseDown={stop} onClick={stop} onDoubleClick={stop}
    onContextMenu={event => { event.preventDefault(); stop(event); }}
    onKeyDown={event => {
      if (event.nativeEvent.isComposing) return;
      const buttons = items(menu.current!), at = buttons.indexOf(document.activeElement as HTMLButtonElement);
      if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) {
        const step = event.key === 'ArrowDown' ? 1 : -1, last = buttons.length - 1;
        const next = event.key === 'Home' ? 0 : event.key === 'End' ? last : (at + step + buttons.length) % buttons.length;
        buttons[next]?.focus();
      } else if (event.key === 'Escape') now.current.onClose();
      else if (['Enter', ' '].includes(event.key) && at >= 0) {
        // The click is given the keys held, and on a Mac ⌘ besides, which is held in the place of Ctrl there.
        buttons[at].dispatchEvent(new MouseEvent('click', {
          bubbles: true, ctrlKey: event.ctrlKey, altKey: event.altKey, shiftKey: event.shiftKey, metaKey: event.metaKey && onMac(),
        }));
      } else {
        // Tab leaves the menu, which is put away; any other key is not the menu's.
        if (event.key === 'Tab') now.current.onClose();
        return;
      }
      event.preventDefault();
      event.stopPropagation();
    }}>{children}</div>, opener?.closest('dialog[open]') ?? [...document.querySelectorAll('dialog[open]')].at(-1) ?? document.body);
}

import { overlayMoved, useOverlay } from '../../app/overlay';
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { ChevronRight } from 'lucide-react';
import { ariaShortcutOf, shortcutOf } from '../../app/system';
import './ColorMenu.css';

/** An item of a right-click menu: a command, or a submenu (▸) of more items. */
export interface MenuItem {
  id: string;
  label: string;
  /**
   * The key that does the same, shown at the right as DaVinci Resolve's menus show it. It is given as Windows writes it, and
   * shown as the system writes it (`shortcutOf`): ⌘ for Ctrl on a Mac, and ⌃ for Control, the Control key itself. A reader is
   * told it by the names of the keys (`ariaShortcutOf`): Meta+Alt+G on a Mac, Control+Alt+G elsewhere.
   */
  keys?: string;
  disabled?: boolean;
  disabledReason?: string;
  /** A check at its left, for a choice of several (a composite mode). */
  checked?: boolean;
  run?: () => void;
  items?: MenuItem[];
}

/** A right-click menu where it was asked for: its items, in window coordinates. */
export interface Menu { anchor?: HTMLElement; x: number; y: number; label: string; items: MenuItem[] }

const enabledItems = (box: HTMLElement | null) => [...(box?.querySelectorAll<HTMLElement>(':scope > .color-menu-entry > :is([role="menuitem"], [role="menuitemcheckbox"]):not([disabled])') ?? [])];

function List({ items, label, onClose, onBack, style, anchor, id }: {
  items: MenuItem[]; label: string; onClose: () => void; onBack?: () => void; style: CSSProperties; anchor?: HTMLElement; id?: string;
}) {
  // A submenu is laid in the shared layer, not inside its item: `aria-controls` ties the two.
  const owner = useId();
  const box = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState<CSSProperties | null>(null);
  useLayoutEffect(() => {
    if (!anchor) return;
    const place = () => {
      const bounds = box.current?.getBoundingClientRect();
      if (!bounds) return;
      const at = anchor.getBoundingClientRect();
      setPosition({ left: Math.max(0, Math.min(window.innerWidth - bounds.width,
        at.right + bounds.width <= window.innerWidth ? at.right : at.left - bounds.width)),
        top: Math.max(0, Math.min(at.top, window.innerHeight - bounds.height)) });
    };
    place(); window.addEventListener('resize', place);
    return () => window.removeEventListener('resize', place);
  }, [anchor, items]);
  const [open, setOpen] = useState<string | null>(null);
  useLayoutEffect(() => { enabledItems(box.current)[0]?.focus(); }, []);
  const key = (event: KeyboardEvent) => {
    // A key in a submenu is the submenu's.
    if (event.target instanceof Element && event.target.closest('[role="menu"]') !== box.current) return;
    const all = enabledItems(box.current);
    const at = all.indexOf(document.activeElement as HTMLElement);
    const go = (to: number) => { event.preventDefault(); event.stopPropagation(); all[(to + all.length) % all.length]?.focus(); };
    if (event.key === 'Home') go(0);
    else if (event.key === 'End') go(all.length - 1);
    else if ((event.key === ' ' || event.key === 'Enter') && at >= 0) {
      event.preventDefault(); event.stopPropagation(); all[at].click();
    } else if (event.key === 'ArrowDown') go(at + 1);
    else if (event.key === 'ArrowUp') go(at < 0 ? all.length - 1 : at - 1);
    else if (event.key === 'ArrowRight' && at >= 0) {
      const item = items.find(each => each.id === all[at].dataset.item);
      if (item?.items) { event.preventDefault(); event.stopPropagation(); setOpen(item.id); }
    } else if (event.key === 'ArrowLeft' && onBack) { event.preventDefault(); event.stopPropagation(); onBack(); }
    else if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); onClose(); }
  };
  const layer = box.current?.closest('.color-menu-layer');
  const opener = open ? enabledItems(box.current).find(button => button.dataset.item === open) : undefined;
  return <div ref={box} id={id} className="color-menu" role="menu" aria-label={label} style={position ?? style} onKeyDown={key}>
    {items.map((item) => {
      const sub = item.items;
      // The keys as the system writes them, and as a reader is told them.
      const keys = item.keys === undefined ? undefined : shortcutOf(item.keys);
      const named = item.keys === undefined ? undefined : ariaShortcutOf(item.keys);
      return <div key={item.id} className="color-menu-entry" role="none" onPointerEnter={() => setOpen(sub ? item.id : null)}>
        <button type="button" role={item.checked === undefined ? 'menuitem' : 'menuitemcheckbox'} aria-checked={item.checked} disabled={item.disabled} title={item.disabled ? item.disabledReason : undefined} data-item={item.id}
          data-test={`menu-${item.id}`} aria-label={item.label} aria-keyshortcuts={named} aria-haspopup={sub ? 'menu' : undefined} aria-expanded={sub ? open === item.id : undefined}
          aria-controls={sub && open === item.id ? `${owner}-${item.id}` : undefined}
          data-checked={item.checked || undefined}
          onClick={() => { if (sub) { setOpen(item.id); return; } onClose(); item.run?.(); }}>
          <span className="color-menu-check" aria-hidden="true">{item.checked ? '✓' : ''}</span>
          <span className="color-menu-label">{item.label}</span>
          {keys && <span className="color-menu-keys">{keys}</span>}
          {sub && <ChevronRight size={12} aria-hidden="true" />}
        </button>
        {sub && open === item.id && layer && opener && createPortal(<List items={sub} label={item.label} anchor={opener} id={`${owner}-${item.id}`} onClose={onClose} onBack={() => {
          setOpen(null); box.current?.querySelector<HTMLElement>(`[data-item="${item.id}"]`)?.focus();
        }} style={{ left: 0, top: 0 }} />, layer)}
      </div>;
    })}
  </div>;
}

/**
 * A right-click menu of the Color page, as DaVinci Resolve's: its items, each with its key, and
 * submenus (Add Node ▸, Composite Mode ▸). Escape, a choice, or a press elsewhere puts it away;
 * the arrows go along it, and into and out of a submenu. It is laid over the window (a portal of
 * the studio), so that the part of the page it was asked in does not cut it off. It takes the
 * focus while it is open and gives it back, put away, to what had it before (the panel it was
 * asked in), so that the keys go on to that panel: Ctrl+Z in the Gallery after Delete Selected.
 */
export function ColorMenu({ menu, onClose, layer }: {
  menu: Menu; onClose: () => void;
  /** Given the layer that holds the menu and its submenus, by what wants to know where they lie. */
  layer?: RefObject<HTMLDivElement | null>;
}) {
  const own = useRef<HTMLDivElement>(null);
  const root = layer ?? own;
  const boxes = useCallback(() => [...(root.current?.querySelectorAll('[role="menu"]') ?? [])].map(each => each.getBoundingClientRect()), [root]);
  useOverlay(true, boxes);
  useLayoutEffect(() => {
    const element = root.current;
    if (!element || typeof MutationObserver !== 'function') return undefined;
    const watcher = new MutationObserver(overlayMoved);
    watcher.observe(element, { childList: true, subtree: true, attributes: true, attributeFilter: ['style'] });
    return () => watcher.disconnect();
  }, [root]);
  // What had the focus before the menu took it, read before its first item is focused.
  const [opener] = useState(() => (document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : null));
  useLayoutEffect(() => {
    const held = root.current;
    return () => {
      // Where the focus went elsewhere (a press away from the menu), it stays there.
      const at = document.activeElement;
      const lost = at === null || at === document.body || (held?.contains(at) ?? false);
      if (lost && opener?.isConnected) opener.focus({ preventScroll: true });
    };
  }, [opener, root]);
  const [place, setPlace] = useState({ left: menu.x, top: menu.y });
  useLayoutEffect(() => {
    const box = root.current?.firstElementChild?.getBoundingClientRect();
    if (!box) return;
    const width = window.innerWidth || box.width;
    const height = window.innerHeight || box.height;
    setPlace({
      left: menu.x + box.width > width ? Math.max(0, width - box.width) : menu.x,
      top: menu.y + box.height > height ? Math.max(0, height - box.height) : menu.y,
    });
  }, [menu]);
  useEffect(() => {
    const away = (event: PointerEvent) => {
      if (event.target instanceof Node && (root.current?.contains(event.target) || menu.anchor?.contains(event.target))) return;
      onClose();
    };
    window.addEventListener('pointerdown', away, true);
    window.addEventListener('blur', onClose);
    return () => { window.removeEventListener('pointerdown', away, true); window.removeEventListener('blur', onClose); };
  }, [onClose, menu.anchor]);
  return createPortal(<div ref={root} className="color-menu-layer" data-studio-portal="" data-test="color-menu"
    onPointerDown={event => event.stopPropagation()} onContextMenu={event => event.preventDefault()}>
    <List items={menu.items} label={menu.label} onClose={onClose} style={{ left: place.left, top: place.top }} />
  </div>, opener?.closest('dialog[open]') ?? [...document.querySelectorAll('dialog[open]')].at(-1) ?? document.body);
}

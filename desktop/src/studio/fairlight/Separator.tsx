import { useRef } from 'react';
/** Shared layout divider; these sizes are view state, never project edits. */
export function Separator({ label, vertical = false, direction = 1, value, min, max, onChange }: {
  label: string; vertical?: boolean; direction?: 1 | -1; value: number; min: number; max: number; onChange: (value: number) => void;
}) {
  const drag = useRef<{ at: number; value: number; limit: number } | null>(null);
  const bounds = (handle: HTMLElement) => {
    const panel = direction === 1 ? handle.previousElementSibling : handle.nextElementSibling;
    if (!vertical || !(panel instanceof HTMLElement)) return { start: value, limit: max };
    const rendered = panel.getBoundingClientRect().width;
    const cap = Number.parseFloat(getComputedStyle(panel).maxWidth);
    return { start: rendered || value, limit: Number.isFinite(cap) ? Math.min(max, cap) : max };
  };
  const set = (next: number, limit: number) => onChange(Math.min(limit, Math.max(min, Math.round(next))));
  return <div className="fairlight-separator" role="separator" tabIndex={0} aria-label={label} aria-orientation={vertical ? 'vertical' : 'horizontal'} aria-valuenow={value} aria-valuemin={min} aria-valuemax={max}
    onPointerDown={event => { if (event.button) return; event.preventDefault(); event.stopPropagation(); event.currentTarget.setPointerCapture?.(event.pointerId); const { start, limit } = bounds(event.currentTarget); drag.current = { at: vertical ? event.clientX : event.clientY, value: start, limit }; }}
    onPointerMove={event => { if (drag.current) set(drag.current.value + direction * ((vertical ? event.clientX : event.clientY) - drag.current.at), drag.current.limit); }}
    onPointerUp={event => { drag.current = null; event.currentTarget.releasePointerCapture?.(event.pointerId); }} onPointerCancel={() => { drag.current = null; }}
    onKeyDown={event => { if (['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(event.key)) { event.preventDefault(); event.stopPropagation(); const { start, limit } = bounds(event.currentTarget); set(start + direction * (['ArrowLeft', 'ArrowUp'].includes(event.key) ? -16 : 16), limit); } }} />;
}

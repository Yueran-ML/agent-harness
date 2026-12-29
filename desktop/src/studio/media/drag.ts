/** Internal drags name media IDs in the current engine session, never filesystem paths. */
export const MEDIA_DRAG = 'application/x-clavilux-media';
export function draggedTimeline(data: Pick<DataTransfer, 'getData'>, session: number): string | null {
  try {
    const value = JSON.parse(data.getData(MEDIA_DRAG));
    return value.session === session && typeof value.nested === 'string' ? value.nested : null;
  } catch { return null; }
}
export function draggedMedia(data: Pick<DataTransfer, 'getData'>, session: number): string[] {
  try {
    const value = JSON.parse(data.getData(MEDIA_DRAG));
    return value.session === session && Array.isArray(value.media) && value.media.every((id: unknown) => typeof id === 'string')
      ? [...new Set<string>(value.media)] : [];
  } catch { return []; }
}

// The browser protects DataTransfer.getData during dragover. Use only our live in-window drag
// for previews. Drop still reads and validates the real payload.
let held: { session: number; ids: string[] } | null = null;
export function previewDrag(session: number, ids: string[]) {
  held = { session, ids };
  const clear = () => {
    held = null;
    window.removeEventListener('drop', clear, true);
    window.removeEventListener('dragend', clear, true);
  };
  window.addEventListener('drop', clear, true);
  window.addEventListener('dragend', clear, true);
}
export const previewMedia = (session: number) => held?.session === session ? held.ids : [];

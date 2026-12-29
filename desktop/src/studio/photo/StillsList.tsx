import { GridSpace, stripPieces } from '../strip';
import { useWindowed } from '../useWindowed';
import { itemsIn } from '../windowing';
import { useMemo, useState, type KeyboardEvent } from 'react';
import { Check, Import } from 'lucide-react';
import { useWords } from '../../app/locale';
import { onMac } from '../../app/system';
import type { Media, Photo } from '../engine';
import { MEDIA_DRAG } from '../media/drag';
import { choose, EMPTY_SELECTION, type Selection } from '../media/selection';
import { Thumbnail, type Thumbnails } from '../media/Thumbnails';
import { isStill } from './library';

/**
 * The stills of the media pool, beneath the albums: those chosen (a click, Ctrl+click, Shift+click) go into the album chosen with
 * Add to Album, a double-click or Enter, or dragged onto an album; in All Photos they become photos. Import photos opens the
 * dialog of the media pool's import, and the stills imported become photos of the album chosen. A still that is a photo already
 * is marked.
 */
export function StillsList({ media, photos, cache, session, album, onAdd, onImport }: {
  media: readonly Media[]; photos: readonly Photo[]; cache: Thumbnails; session: number;
  /** The name of the album that stills go into, or null for All Photos. */
  album: string | null;
  onAdd: (media: string[]) => void;
  onImport: () => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  const windowed = useWindowed<HTMLUListElement>('y');
  const list = windowed.ref;
  const [selection, setSelection] = useState<Selection>(EMPTY_SELECTION);
  const stills = useMemo(() => media.filter(each => isStill(each)), [media]);
  const order = useMemo(() => stills.map(each => each.id), [stills]);
  const selected = useMemo(() => new Set(selection.ids), [selection.ids]);
  const chosen = useMemo(() => order.filter(id => selected.has(id)), [order, selected]);
  const focus = selection.focus === null ? 0 : order.indexOf(selection.focus);
  const pieces = stripPieces(stills.length, itemsIn(windowed, 32, stills.length), focus < 0 ? [] : [focus], 32, 0);
  const photographed = useMemo(() => new Set(photos.map(photo => photo.media)), [photos]);
  const focusOn = (id: string) => list.current?.querySelector<HTMLElement>(`[data-media="${id}"]`)?.focus();
  // On a Mac ⌘ is held in the place of Ctrl: ⌘A chooses every still there, as a ⌘-click chooses one more.
  const keys = (event: KeyboardEvent) => {
    if (event.altKey || (event.metaKey && !onMac())) return;
    const at = order.indexOf(selection.focus ?? '');
    if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
      event.preventDefault();
      const next = order[Math.max(0, Math.min(order.length - 1, at < 0 ? 0 : at + (event.key === 'ArrowUp' ? -1 : 1)))];
      if (next === undefined) return;
      setSelection(old => (event.shiftKey ? choose(old, order, next, false, true) : { ids: [next], focus: next, anchor: next }));
      requestAnimationFrame(() => focusOn(next));
    } else if (event.key === 'Enter') {
      event.preventDefault();
      if (chosen.length > 0) onAdd(chosen);
    } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'a') {
      event.preventDefault();
      setSelection({ ids: [...order], focus: selection.focus, anchor: selection.anchor });
    } else if (event.key === 'Delete' || event.key === 'Backspace') {
      // The stills are the media pool's: nothing of them is taken away here.
      event.preventDefault();
    }
  };
  return <section className="photo-stills" aria-label={labels.stills} data-test="stills">
    <header className="photo-panel-head">
      <h2 className="overline">{labels.stills}</h2>
      <button type="button" className="btn btn-quiet" onClick={onImport} data-test="import-photos">
        <Import size={14} aria-hidden="true" />{labels.importPhotos}
      </button>
    </header>
    {stills.length === 0
      ? <p className="caption photo-empty" data-test="no-stills">{said.noStills}</p>
      : <ul ref={list} onScroll={windowed.onScroll} className="photo-still-list" role="listbox" aria-multiselectable="true" aria-label={labels.stills} onKeyDown={keys}>
        {pieces.map(piece => {
          if (piece.kind === 'space') return <GridSpace key={piece.key} height={piece.width} />;
          const at = piece.at;
          const still = stills[at];
          const isChosen = selected.has(still.id);
          const focused = selection.focus === still.id || (selection.focus === null && at === 0);
          return <li key={still.id} role="option" className="photo-still" aria-selected={isChosen} tabIndex={focused ? 0 : -1}
            data-media={still.id} data-chosen={isChosen || undefined} data-test="still" draggable
            onDragStart={(event) => {
              const ids = isChosen ? chosen : [still.id];
              event.dataTransfer.setData(MEDIA_DRAG, JSON.stringify({ session, media: ids }));
              event.dataTransfer.effectAllowed = 'copy';
            }}
            onClick={event => setSelection(old => choose(old, order, still.id, event.ctrlKey || event.metaKey, event.shiftKey))}
            onDoubleClick={() => onAdd([still.id])}>
            <Thumbnail media={still} cache={cache} />
            <span className="photo-still-name" title={still.path}>{still.name}</span>
            {photographed.has(still.id) && <span className="photo-still-mark" role="img" aria-label={labels.isPhoto} title={labels.isPhoto}
              data-test="still-is-photo"><Check size={12} aria-hidden="true" /></span>}
          </li>;
        })}
      </ul>}
    <button type="button" className="btn photo-add" disabled={chosen.length === 0} title={album ?? undefined} onClick={() => onAdd(chosen)}
      data-test="add-to-album">
      {album === null ? labels.addToPhotos : labels.addToAlbum}
    </button>
  </section>;
}

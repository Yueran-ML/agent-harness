import { useEffect, useRef, useState, type DragEvent } from 'react';
import { useWords } from '../../app/locale';
import { onMac } from '../../app/system';
import type { Media, Photo } from '../engine';
import { StripSpace, useStrip, type StripSize } from '../strip';
import { draggedPhotos, PHOTO_DRAG, pictureOf } from './library';
import { PhotoCard } from './PhotoCard';
import type { PhotoThumbnails } from './PhotoPicture';

/** How the videostrip lays its photos out, as photo.css does: a card 120 px wide, the gap and the padding of `.photo-strip-list` (`--s2`). */
export const FILMSTRIP: StripSize = { item: 120, gap: 8, pad: 8 };

/**
 * The filmstrip at the foot of the Photo page, as the Photo Album of Resolve 21 lies there in the place of a timeline: the photos
 * of the album chosen (or of All Photos), in its order, each with its picture and its marks. The current photo is kept in view
 * as it changes; the wheel scrolls it sideways, as the thumbnail timeline of the Color page does. In an album, photos dragged
 * onto it go where they are let go: before the photo under the pointer, or after it on its right half, or at the end beyond the
 * last (`onDropPhotos`).
 *
 * Only the photos that can be seen are drawn, and the current one wherever it is (`useStrip`): an album has thousands.
 */
export function Filmstrip({ photos, media, thumbnails, chosen, current, session, dragged, onPick, onOpen, onDropPhotos, describedBy }: {
  photos: readonly Photo[]; media: ReadonlyMap<string, Media>; thumbnails: PhotoThumbnails;
  chosen: ReadonlySet<string>; current: string | null; session: number;
  dragged: (photo: string) => string[];
  onPick: (photo: string, how: { ctrl: boolean; shift: boolean }) => void;
  onOpen: (photo: string) => void;
  /** Photos dropped on it, before a photo (at the end where null); none where its order is not an album's. */
  onDropPhotos?: (photos: string[], before: string | null) => void;
  /** The element that says which keys the page takes. */
  describedBy?: string;
}) {
  const labels = useWords().label.studio.photoPage;
  const at = current === null ? -1 : photos.findIndex(photo => photo.id === current);
  const strip = useStrip<HTMLOListElement>(photos.length, FILMSTRIP, at < 0 ? [] : [at]);
  const list = strip.windowed.ref;
  const { reveal } = strip;
  useEffect(() => {
    const element = list.current;
    if (!element) return undefined;
    const wheel = (event: WheelEvent) => {
      // A turn down goes right. On macOS a sideways swipe that scrolls right, and a turn of the wheel down with Shift, are told
      // with `deltaX` above zero, and go right as well; elsewhere a turn told sideways goes the other way, as it always has.
      const by = event.deltaY !== 0 ? event.deltaY : onMac() ? event.deltaX : -event.deltaX;
      if (by === 0) return;
      event.preventDefault();
      element.scrollLeft += by;
    };
    element.addEventListener('wheel', wheel, { passive: false });
    return () => element.removeEventListener('wheel', wheel);
  }, []);
  // The current photo is drawn wherever it is, and scrolled to. It is scrolled to as it changes, not as
  // the items move about it (a photo dragged in before it).
  const place = useRef(at);
  place.current = at;
  useEffect(() => {
    if (place.current >= 0) reveal(place.current);
  }, [current, reveal]);
  // The photo that photos dropped at the pointer go before: the one under it, or the one after it where the pointer is on its
  // right half; none beyond the last.
  const [inserting, setInserting] = useState<string | null | undefined>(undefined);
  const beforeAt = (event: DragEvent): string | null => {
    const card = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-photo]') : null;
    const id = card?.dataset.photo;
    if (card === null || id === undefined) return null;
    const box = card.getBoundingClientRect();
    if (box.width <= 0 || event.clientX < box.left + box.width / 2) return id;
    const at = photos.findIndex(photo => photo.id === id);
    return photos[at + 1]?.id ?? null;
  };
  return <section className="photo-strip" aria-label={labels.filmstrip}>
    <ol ref={list} className="photo-strip-list" role="listbox" aria-orientation="horizontal" aria-multiselectable="true"
      aria-label={labels.filmstrip} aria-describedby={describedBy} data-test="filmstrip" onScroll={strip.windowed.onScroll}
      onDragLeave={event => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setInserting(undefined); }}
      onDragEnd={() => setInserting(undefined)} onDragOver={(event) => {
        if (onDropPhotos === undefined || !event.dataTransfer.types.includes(PHOTO_DRAG)) return;
        event.preventDefault();
        setInserting(beforeAt(event));
        event.dataTransfer.dropEffect = 'move';
      }}
      onDrop={(event) => {
        if (onDropPhotos === undefined || !event.dataTransfer.types.includes(PHOTO_DRAG)) return;
        event.preventDefault();
        setInserting(undefined);
        onDropPhotos(draggedPhotos(event.dataTransfer, session), beforeAt(event));
      }}>
      {strip.pieces.map(piece => {
        if (piece.kind === 'space') return <StripSpace key={piece.key} width={piece.width} />;
        const photo = photos[piece.at];
        return <PhotoCard key={photo.id} insertion={inserting === photo.id ? 'before' : inserting === null && piece.at === photos.length - 1 ? 'after' : undefined} photo={photo} media={media.get(photo.media)} picture={media.get(pictureOf(photo))} thumbnails={thumbnails}
          chosen={chosen.has(photo.id)} current={photo.id === current} session={session} dragged={dragged} onPick={onPick} onOpen={onOpen} />;
      })}
    </ol>
  </section>;
}

import { useEffect, useRef, type DragEvent } from 'react';
import { useWords } from '../../app/locale';
import type { Media, Photo } from '../engine';
import { draggedPhotos, PHOTO_DRAG, pictureOf } from './library';
import { PhotoCard } from './PhotoCard';
import type { PhotoThumbnails } from './PhotoPicture';

/**
 * The filmstrip at the foot of the Photo page, as the Photo Album of Resolve 21 lies there in the place of a timeline: the photos
 * of the album chosen (or of All Photos), in its order, each with its picture and its marks. The current photo is kept in view
 * as it changes; the wheel scrolls it sideways, as the thumbnail timeline of the Color page does. In an album, photos dragged
 * onto it go where they are let go: before the photo under the pointer, or after it on its right half, or at the end beyond the
 * last (`onDropPhotos`).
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
  const list = useRef<HTMLOListElement>(null);
  useEffect(() => {
    const element = list.current;
    if (!element) return undefined;
    const wheel = (event: WheelEvent) => {
      const by = event.deltaY !== 0 ? event.deltaY : -event.deltaX;
      if (by === 0) return;
      event.preventDefault();
      element.scrollLeft += by;
    };
    element.addEventListener('wheel', wheel, { passive: false });
    return () => element.removeEventListener('wheel', wheel);
  }, []);
  useEffect(() => {
    if (current === null) return;
    const shown = [...list.current?.children ?? []].find(each => each instanceof HTMLElement && each.dataset.photo === current);
    shown?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  }, [current]);
  // The photo that photos dropped at the pointer go before: the one under it, or the one after it where the pointer is on its
  // right half; none beyond the last.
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
      aria-label={labels.filmstrip} aria-describedby={describedBy} data-test="filmstrip"
      onDragOver={(event) => {
        if (onDropPhotos === undefined || !event.dataTransfer.types.includes(PHOTO_DRAG)) return;
        event.preventDefault();
        event.dataTransfer.dropEffect = 'move';
      }}
      onDrop={(event) => {
        if (onDropPhotos === undefined || !event.dataTransfer.types.includes(PHOTO_DRAG)) return;
        event.preventDefault();
        onDropPhotos(draggedPhotos(event.dataTransfer, session), beforeAt(event));
      }}>
      {photos.map(photo => <PhotoCard key={photo.id} photo={photo} media={media.get(photo.media)} picture={media.get(pictureOf(photo))} thumbnails={thumbnails}
        chosen={chosen.has(photo.id)} current={photo.id === current} session={session} dragged={dragged} onPick={onPick} onOpen={onOpen} />)}
    </ol>
  </section>;
}

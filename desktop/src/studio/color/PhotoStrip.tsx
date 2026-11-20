import { useEffect, useRef, type KeyboardEvent } from 'react';
import { useWords } from '../../app/locale';
import type { Media, Photo } from '../engine';
import { pictureOf } from '../photo/library';
import { PhotoCard } from '../photo/PhotoCard';
import type { PhotoThumbnails } from '../photo/PhotoPicture';
import '../photo/photo.css';

/**
 * The thumbnail strip of the Color page as it grades photos (Resolve 21), in the place of the thumbnail timeline: the photos of the
 * album chosen, or of All Photos, in its order, each as the engine draws it graded and framed by its current version
 * (`photo.thumbnail`) with its marks, the current one outlined in the accent. A click makes a photo current; Ctrl+click and
 * Shift+click choose more, which Apply Grade and a paste of a grade go to. Along it the arrow keys, Home and End go from photo to
 * photo, and the wheel scrolls it sideways, as the thumbnail timeline does.
 */
export function PhotoStrip({ photos, media, thumbnails, chosen, current, session, onPick, hint }: {
  photos: readonly Photo[];
  media: ReadonlyMap<string, Media>;
  thumbnails: PhotoThumbnails;
  chosen: ReadonlySet<string>;
  current: string | null;
  session: number;
  onPick: (photo: string, how: { ctrl: boolean; shift: boolean }) => void;
  /** What is said where the strip has no photo. */
  hint: string;
}) {
  const labels = useWords().label.studio.colorPage.photos;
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
    const card = list.current?.querySelector<HTMLElement>(`[data-photo="${current}"]`);
    card?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  }, [current]);
  const keys = (event: KeyboardEvent<HTMLOListElement>) => {
    if (photos.length === 0 || event.altKey || event.metaKey) return;
    const at = photos.findIndex(photo => photo.id === current);
    const to = event.key === 'ArrowRight' ? Math.min(photos.length - 1, at + 1) : event.key === 'ArrowLeft' ? Math.max(0, at - 1)
      : event.key === 'Home' ? 0 : event.key === 'End' ? photos.length - 1 : -1;
    if (to < 0) return;
    event.preventDefault();
    event.stopPropagation();
    const photo = photos[to].id;
    onPick(photo, { ctrl: false, shift: event.shiftKey });
    list.current?.querySelector<HTMLElement>(`[data-photo="${photo}"]`)?.focus();
  };
  const dragged = (photo: string) => (chosen.has(photo) ? [...chosen] : [photo]);
  return <>
    <ol ref={list} className="color-thumbs color-photo-strip" role="listbox" aria-orientation="horizontal" aria-multiselectable="true"
      aria-label={labels.strip} onKeyDown={keys} data-test="color-photo-strip">
      {photos.map(photo => <PhotoCard key={photo.id} photo={photo} media={media.get(photo.media)} picture={media.get(pictureOf(photo))}
        thumbnails={thumbnails} chosen={chosen.has(photo.id)} current={photo.id === current} session={session} dragged={dragged} onPick={onPick} />)}
    </ol>
    {photos.length === 0 && <p className="caption color-empty" data-test="color-photo-empty">{hint}</p>}
  </>;
}

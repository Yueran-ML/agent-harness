import { useEffect, useLayoutEffect, useRef, type KeyboardEvent } from 'react';
import { useWords } from '../../app/locale';
import { onMac } from '../../app/system';
import type { Media, Photo } from '../engine';
import { StripSpace, useStrip, type StripSize } from '../strip';
import { pictureOf } from '../photo/library';
import { PhotoCard } from '../photo/PhotoCard';
import type { PhotoThumbnails } from '../photo/PhotoPicture';
import '../photo/photo.css';

/** How the strip lays its photos out, as color.css does: a card 112 px wide, the gap and the padding of `.color-thumbs` (`--s2`). */
export const PHOTO_STRIP: StripSize = { item: 112, gap: 8, pad: 8 };

/**
 * The thumbnail strip of the Color page as it grades photos (Resolve 21), in the place of the thumbnail timeline: the photos of the
 * album chosen, or of All Photos, in its order, each as the engine draws it graded and framed by its current version
 * (`photo.thumbnail`) with its marks, the current one outlined in the accent. A click makes a photo current; Ctrl+click and
 * Shift+click choose more, which Apply Grade and a paste of a grade go to. Along it the arrow keys, Home and End go from photo to
 * photo, and the wheel scrolls it sideways, as the thumbnail timeline does. Only the photos that can be seen are drawn, and the
 * current one wherever it is (`useStrip`); a key that goes to a photo not drawn yet gives it the keyboard once it is.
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
  const at = current === null ? -1 : photos.findIndex(photo => photo.id === current);
  const strip = useStrip<HTMLOListElement>(photos.length, PHOTO_STRIP, at < 0 ? [] : [at]);
  const list = strip.windowed.ref;
  const { reveal } = strip;
  /** The photo that a key went to, which is given the keyboard once it is drawn. */
  const focusing = useRef<string | null>(null);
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
  // The current photo is drawn wherever it is, and scrolled to; where a key went to it, it has the keyboard. It is scrolled to as it changes, not as
  // the items move about it (a photo dragged in before it).
  const place = useRef(at);
  place.current = at;
  useEffect(() => {
    if (place.current >= 0) reveal(place.current);
  }, [current, reveal]);
  useLayoutEffect(() => {
    const photo = focusing.current;
    if (photo === null) return;
    const card = list.current?.querySelector<HTMLElement>(`[data-photo="${photo}"]`);
    if (card) { focusing.current = null; card.focus(); }
  });
  // The arrows, Home and End go from photo to photo whether Ctrl is held or not, and on a Mac whether ⌘ is, held in its place there.
  const keys = (event: KeyboardEvent<HTMLOListElement>) => {
    if (photos.length === 0 || event.altKey || (event.metaKey && !onMac())) return;
    const at = photos.findIndex(photo => photo.id === current);
    const to = event.key === 'ArrowRight' ? Math.min(photos.length - 1, at + 1) : event.key === 'ArrowLeft' ? Math.max(0, at - 1)
      : event.key === 'Home' ? 0 : event.key === 'End' ? photos.length - 1 : -1;
    if (to < 0) return;
    event.preventDefault();
    event.stopPropagation();
    const photo = photos[to].id;
    onPick(photo, { ctrl: false, shift: event.shiftKey });
    // Drawn already, it has the keyboard now; else once the strip has drawn it as the current one.
    const card = list.current?.querySelector<HTMLElement>(`[data-photo="${photo}"]`);
    if (card) card.focus();
    else focusing.current = photo;
  };
  const dragged = (photo: string) => (chosen.has(photo) ? [...chosen] : [photo]);
  return <>
    <ol ref={list} className="color-thumbs color-photo-strip" role="listbox" aria-orientation="horizontal" aria-multiselectable="true"
      aria-label={labels.strip} onKeyDown={keys} onScroll={strip.windowed.onScroll} data-test="color-photo-strip">
      {strip.pieces.map(piece => {
        if (piece.kind === 'space') return <StripSpace key={piece.key} width={piece.width} />;
        const photo = photos[piece.at];
        return <PhotoCard key={photo.id} photo={photo} media={media.get(photo.media)} picture={media.get(pictureOf(photo))}
          thumbnails={thumbnails} chosen={chosen.has(photo.id)} current={photo.id === current} session={session} dragged={dragged} onPick={onPick} />;
      })}
    </ol>
    {photos.length === 0 && <p className="caption color-empty" data-test="color-photo-empty">{hint}</p>}
  </>;
}

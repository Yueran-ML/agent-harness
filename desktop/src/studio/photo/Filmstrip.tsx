import { useEffect, useRef } from 'react';
import { useWords } from '../../app/locale';
import type { Media, Photo } from '../engine';
import { PhotoCard } from './PhotoCard';
import type { PictureSource } from './PhotoPicture';

/**
 * The filmstrip at the foot of the Photo page, as the Photo Album of Resolve 21 lies there in the place of a timeline: the photos
 * of the album chosen (or of All Photos), in its order, each with its picture and its marks. The current photo is kept in view
 * as it changes; the wheel scrolls it sideways, as the thumbnail timeline of the Color page does.
 */
export function Filmstrip({ photos, media, source, chosen, current, session, dragged, onPick, onOpen, describedBy }: {
  photos: readonly Photo[]; media: ReadonlyMap<string, Media>; source: PictureSource;
  chosen: ReadonlySet<string>; current: string | null; session: number;
  dragged: (photo: string) => string[];
  onPick: (photo: string, how: { ctrl: boolean; shift: boolean }) => void;
  onOpen: (photo: string) => void;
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
  return <section className="photo-strip" aria-label={labels.filmstrip}>
    <ol ref={list} className="photo-strip-list" role="listbox" aria-orientation="horizontal" aria-multiselectable="true"
      aria-label={labels.filmstrip} aria-describedby={describedBy} data-test="filmstrip">
      {photos.map(photo => <PhotoCard key={photo.id} photo={photo} media={media.get(photo.media)} source={source}
        chosen={chosen.has(photo.id)} current={photo.id === current} session={session} dragged={dragged} onPick={onPick} onOpen={onOpen} />)}
    </ol>
  </section>;
}

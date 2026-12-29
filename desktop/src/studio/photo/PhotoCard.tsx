import { memo, useMemo, type DragEvent, type MouseEvent } from 'react';
import { Flag, FlagOff } from 'lucide-react';
import { useWords } from '../../app/locale';
import type { Media, Photo, PhotoLabel } from '../engine';
import { deformed } from './beauty/beauty';
import './beauty/beauty.css';
import { PHOTO_DRAG } from './library';
import { PhotoPicture, type PhotoThumbnails } from './PhotoPicture';

/** The swatch of a colour label: its colour is the page's variable of that label (`photo.css`). */
export function LabelSwatch({ label, title }: { label: PhotoLabel; title: string }) {
  return <span className="photo-swatch" role="img" aria-label={title} title={title} style={{ background: `var(--photo-label-${label})` }}
    data-label={label} data-test="photo-label" />;
}

/** The mark of a live photo, which plays a video as its live part. */
function LiveMark() {
  const labels = useWords().label.studio.photoPage;
  return <span className="photo-live" title={labels.livePhoto} data-test="photo-live">{labels.live}</span>;
}

/** The mark of a deformed photo: its current version shows a reshape or a liquify layer (spec of 2026-11-27 §13.6.5). */
function DeformedMark() {
  const words = useWords();
  const said = words.hint.studio.photoBeauty['Its faces or its body are reshaped, or it is liquified.'];
  return <span className="photo-deformed" title={said} data-test="photo-deformed">
    {words.label.studio.photoBeauty.Reshaped}</span>;
}

/** What is marked on a photo: its flag, its stars and its colour label, each where it has one. */
export function PhotoMarks({ photo }: { photo: Photo }) {
  const labels = useWords().label.studio.photoPage;
  return <span className="photo-marks">
    {photo.flag !== 'none' && <span className="photo-flag" data-flag={photo.flag} role="img" aria-label={labels.flags[photo.flag]}
      title={labels.flags[photo.flag]} data-test="photo-flag">
      {photo.flag === 'pick' ? <Flag size={11} aria-hidden="true" /> : <FlagOff size={11} aria-hidden="true" />}
    </span>}
    {photo.rating > 0 && <span className="photo-stars" role="img" aria-label={`${labels.rating} ${photo.rating}`} title={`${labels.rating} ${photo.rating}`}
      data-rating={photo.rating} data-test="photo-rating">{'★'.repeat(photo.rating)}</span>}
    {photo.label !== null && <LabelSwatch label={photo.label} title={labels.colors[photo.label]} />}
  </span>;
}

/**
 * A photo in the videostrip or the LightBox: its picture as the engine draws it, graded and framed by its current version (or the
 * still that the version starts from, where the engine cannot draw it), the name of its own file,
 * and its marks, a live photo's among them. The current photo is outlined in the accent, the others chosen in grey. A click
 * chooses it, Ctrl+click chooses more or fewer, Shift+click the range from the one chosen before; a double-click opens it in the
 * viewer; dragged onto an album the photos chosen with it go into the album, and onto the videostrip of an album they move there.
 */
export const PhotoCard = memo(function PhotoCard({ photo, insertion, media, picture, thumbnails, chosen, current, session, dragged, onPick, onOpen }: {
  /** The photo, its own still, whose name it shows, and the still that its current version shows, whose facts its picture follows. */
  photo: Photo; insertion?: "before" | "after"; media: Media | undefined; picture: Media | undefined;
  thumbnails: PhotoThumbnails; chosen: boolean; current: boolean; session: number;
  /** The photos that a drag of this one carries: those chosen, where it is one of them. */
  dragged: (photo: string) => string[];
  onPick: (photo: string, how: { ctrl: boolean; shift: boolean }) => void;
  onOpen?: (photo: string) => void;
}) {
  const name = media?.name ?? photo.id;
  const look = thumbnails.keyOf(photo, picture);
  const shown = useMemo(() => thumbnails.request(photo, picture), [thumbnails, look]);
  const versions = photo.versions.length;
  const pick = (event: MouseEvent) => onPick(photo.id, { ctrl: event.ctrlKey || event.metaKey, shift: event.shiftKey });
  const drag = (event: DragEvent) => {
    event.dataTransfer.setData(PHOTO_DRAG, JSON.stringify({ session, photos: dragged(photo.id) }));
    event.dataTransfer.effectAllowed = 'copyMove';
  };
  return <li role="option" className="photo-card" aria-selected={chosen} aria-current={current || undefined} aria-label={name}
    tabIndex={current ? 0 : -1} draggable onDragStart={drag} onClick={pick} onDoubleClick={onOpen && (() => onOpen(photo.id))}
    data-insert={insertion} data-photo={photo.id} data-current={current || undefined} data-chosen={chosen || undefined} data-flag={photo.flag} data-test="photo-thumb">
    <PhotoPicture request={shown} className="photo-card-picture" />
    <span className="photo-card-foot">
      <span className="photo-card-name" title={name}>{name}</span>
      {versions > 1 && <span className="photo-card-versions" data-test="photo-versions">{`V${photo.version + 1}/${versions}`}</span>}
      {photo.live_video !== undefined && <LiveMark />}
      {deformed(photo.versions[photo.version]) && <DeformedMark />}
      <PhotoMarks photo={photo} />
    </span>
  </li>;
});

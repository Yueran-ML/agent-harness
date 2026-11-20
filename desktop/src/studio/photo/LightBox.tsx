import { useId } from 'react';
import { useWords } from '../../app/locale';
import { MOST_STARS, PHOTO_FLAGS, PHOTO_LABELS, type Media, type Photo, type PhotoLabel } from '../engine';
import { filtering, pictureOf, type FlagFilter, type LabelFilter, type LightBoxFilter } from './library';
import { PhotoCard } from './PhotoCard';
import type { PhotoThumbnails } from './PhotoPicture';

/** The words of the choices of the rating filter, from any rating to five stars. */
const RATING_WORDS = ['any', 'one', 'two', 'three', 'four', 'five'] as const;

/**
 * The LightBox, which takes the place of the viewer as Resolve's does (the button at the top left of the page, or G): the photos
 * of the album as a grid, larger than in the filmstrip, narrowed by a rating of at least so many stars, a flag and a colour label.
 * Whether a photo is graded is a filter too in Resolve 21; it is shown, and waits for grading to come. A double-click opens a
 * photo in the viewer.
 */
export function LightBox({ photos, total, empty, media, thumbnails, chosen, current, session, filter, onFilter, dragged, onPick, onOpen }: {
  /** The photos that pass the filters, in the order of the album. */
  photos: readonly Photo[];
  /** How many photos the album has, and what is said where it has none. */
  total: number; empty: string;
  media: ReadonlyMap<string, Media>; thumbnails: PhotoThumbnails;
  chosen: ReadonlySet<string>; current: string | null; session: number;
  filter: LightBoxFilter; onFilter: (filter: LightBoxFilter) => void;
  dragged: (photo: string) => string[];
  onPick: (photo: string, how: { ctrl: boolean; shift: boolean }) => void;
  onOpen: (photo: string) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  const gradedHint = useId();
  return <div className="photo-lightbox" data-test="lightbox">
    <div className="photo-filters" role="group" aria-label={labels.filters} data-filtered={filtering(filter) || undefined}>
      <label className="photo-filter">
        <span>{labels.rating}</span>
        <select className="field" value={filter.rating} onChange={event => onFilter({ ...filter, rating: Number(event.target.value) })} data-test="filter-rating">
          {RATING_WORDS.slice(0, MOST_STARS + 1).map((each, stars) => <option key={each} value={stars}>{labels.ratings[each]}</option>)}
        </select>
      </label>
      <label className="photo-filter">
        <span>{labels.flag}</span>
        <select className="field" value={filter.flag} onChange={event => onFilter({ ...filter, flag: event.target.value as FlagFilter })} data-test="filter-flag">
          <option value="any">{labels.anyFlag}</option>
          {PHOTO_FLAGS.map(flag => <option key={flag} value={flag}>{labels.flags[flag]}</option>)}
        </select>
      </label>
      <label className="photo-filter">
        <span>{labels.label}</span>
        <select className="field" value={filter.label} onChange={event => onFilter({ ...filter, label: event.target.value as LabelFilter })} data-test="filter-label">
          <option value="any">{labels.anyLabel}</option>
          <option value="none">{labels.noLabel}</option>
          {PHOTO_LABELS.map((label: PhotoLabel) => <option key={label} value={label}>{labels.colors[label]}</option>)}
        </select>
      </label>
      {/* Graded and Ungraded, as Resolve 21 filters them: there is no grading of photos yet. */}
      <label className="photo-filter photo-filter-graded" title={said.graded}>
        <input type="checkbox" disabled aria-describedby={gradedHint} data-test="filter-graded" />
        <span>{labels.graded}</span>
        <span id={gradedHint} className="sr-only">{said.graded}</span>
      </label>
      <span className="photo-filter-count caption" data-test="lightbox-count">{`${photos.length} / ${total}`}</span>
    </div>
    {photos.length === 0
      ? <p className="caption photo-empty" data-test="lightbox-empty">{total === 0 ? empty : said.noneShown}</p>
      : <ul className="photo-grid" role="listbox" aria-multiselectable="true" aria-label={labels.lightbox} data-test="lightbox-grid">
        {photos.map(photo => <PhotoCard key={photo.id} photo={photo} media={media.get(photo.media)} picture={media.get(pictureOf(photo))} thumbnails={thumbnails}
          chosen={chosen.has(photo.id)} current={photo.id === current} session={session} dragged={dragged} onPick={onPick} onOpen={onOpen} />)}
      </ul>}
  </div>;
}

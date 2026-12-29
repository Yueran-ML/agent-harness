import { useMemo } from 'react';
import { useWords } from '../../app/locale';
import { MOST_STARS, PHOTO_FLAGS, PHOTO_LABELS, type Media, type Photo, type PhotoLabel } from '../engine';
import { GridSpace, stripPieces } from '../strip';
import { useWindowed } from '../useWindowed';
import { itemsIn } from '../windowing';
import { filtering, pictureOf, type FlagFilter, type LabelFilter, type LightBoxFilter } from './library';
import { PhotoCard } from './PhotoCard';
import type { PhotoThumbnails } from './PhotoPicture';

/**
 * How the grid of the LightBox lays its photos out, as photo.css does: columns of at least `least` pixels sharing the width,
 * `gap` between them and `pad` around them (`--s2`). A card is its picture of 3:2 inside its border and padding, 2 and 2 on each
 * side (`frame`, 8 across, and half of it above the picture), and under the picture `below`: the gap of 4 above its foot, the foot
 * of 15, and the padding and the border under it, 4.
 */
export const LIGHTBOX_GRID = { least: 150, gap: 8, pad: 8, frame: 8, below: 23 } as const;

/** How the LightBox's grid lays out `count` photos in a grid `width` pixels wide (its padding with it): its columns, its rows, and how high a row is. */
export function gridShape(width: number, count: number): { columns: number; rows: number; rowHeight: number } {
  const { least, gap, pad, frame, below } = LIGHTBOX_GRID;
  const inner = Math.max(0, width - 2 * pad);
  const columns = Math.max(1, Math.floor((inner + gap) / (least + gap)));
  const column = Math.max(frame, (inner - (columns - 1) * gap) / columns);
  return { columns, rows: Math.ceil(count / columns), rowHeight: (column - frame) * 2 / 3 + frame / 2 + below };
}

/** The words of the choices of the rating filter, from any rating to five stars. */
const RATING_WORDS = ['any', 'one', 'two', 'three', 'four', 'five'] as const;

/**
 * The LightBox, which takes the place of the viewer as Resolve's does (the button at the top left of the page, or G): the photos
 * of the album as a grid, larger than in the videostrip, narrowed by a rating of at least so many stars, a flag and a colour label.
 * Grading follows the current version. A double-click opens a
 * photo in the viewer.
 *
 * Only the rows that can be seen are drawn, and the row of the current photo wherever it is: an album has thousands. Rows that are
 * not drawn are stood for by spaces as high as they are (`gridShape`, `stripPieces`).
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
      <label className="photo-filter photo-filter-graded">
        <span>{labels.graded}</span>
        <select className="field" data-test="filter-graded" value={filter.graded === undefined ? '' : String(filter.graded)}
          onChange={event => onFilter({ ...filter, graded: event.target.value === '' ? undefined : event.target.value === 'true' })}>
          <option value="">{words.label.studio.allGrades}</option>
          <option value="true">{labels.graded}</option>
          <option value="false">{words.label.studio.ungradedPhotos}</option>
        </select>
      </label>
      <span className="photo-filter-count caption" data-test="lightbox-count">{`${photos.length} / ${total}`}</span>
    </div>
    {photos.length === 0
      ? <p className="caption photo-empty" data-test="lightbox-empty">{total === 0 ? empty : said.noneShown}</p>
      : <LightBoxGrid photos={photos} media={media} thumbnails={thumbnails} chosen={chosen} current={current} session={session} dragged={dragged}
        onPick={onPick} onOpen={onOpen} label={labels.lightbox} />}
  </div>;
}

/**
 * The grid of the LightBox, mounted while it shows photos, so that it is measured as it comes (`useWindowed`). The rows of photos
 * that can be seen are drawn, and the row of the current photo wherever it is, which the keys go to and the page gives the
 * keyboard; the rows that are not drawn are spaces as high as they are.
 */
function LightBoxGrid({ photos, media, thumbnails, chosen, current, session, dragged, onPick, onOpen, label }: {
  photos: readonly Photo[]; media: ReadonlyMap<string, Media>; thumbnails: PhotoThumbnails;
  chosen: ReadonlySet<string>; current: string | null; session: number;
  dragged: (photo: string) => string[];
  onPick: (photo: string, how: { ctrl: boolean; shift: boolean }) => void;
  onOpen: (photo: string) => void;
  label: string;
}) {
  const windowed = useWindowed<HTMLUListElement>('y');
  const shape = gridShape(windowed.width, photos.length);
  const pitch = shape.rowHeight + LIGHTBOX_GRID.gap;
  const at = current === null ? -1 : photos.findIndex(photo => photo.id === current);
  const keptRow = at < 0 ? -1 : Math.floor(at / shape.columns);
  const rows = itemsIn({ from: windowed.from - LIGHTBOX_GRID.pad, to: windowed.to - LIGHTBOX_GRID.pad }, pitch, shape.rows);
  const pieces = useMemo(() => stripPieces(shape.rows, rows, keptRow < 0 ? [] : [keptRow], pitch, LIGHTBOX_GRID.gap),
    // The rows drawn are what `rows` holds, which is a new object at each draw.
    [shape.rows, rows.from, rows.to, keptRow, pitch]);
  return <ul ref={windowed.ref} className="photo-grid" role="listbox" aria-multiselectable="true" aria-label={label} data-test="lightbox-grid"
    onScroll={windowed.onScroll} onKeyDown={event => {
      if (event.altKey || event.ctrlKey || event.metaKey) return;
      const page = Math.max(1, Math.floor(windowed.height / pitch));
      const by = ({ ArrowUp: -1, ArrowDown: 1, PageUp: -page, PageDown: page } as Record<string, number>)[event.key];
      if (by === undefined) return;
      const next = photos[Math.max(0, Math.min(photos.length - 1, Math.max(at, 0) + by * shape.columns))];
      if (next) { event.preventDefault(); onPick(next.id, { ctrl: false, shift: event.shiftKey }); }
    }}>
    {pieces.flatMap(piece => (piece.kind === 'space' ? [<GridSpace key={piece.key} height={piece.width} />]
      : photos.slice(piece.at * shape.columns, (piece.at + 1) * shape.columns).map(photo => <PhotoCard key={photo.id} photo={photo} media={media.get(photo.media)}
        picture={media.get(pictureOf(photo))} thumbnails={thumbnails} chosen={chosen.has(photo.id)} current={photo.id === current} session={session}
        dragged={dragged} onPick={onPick} onOpen={onOpen} />)))}
  </ul>;
}

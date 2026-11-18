/**
 * What the Photo page shows of the photos and albums of a project (schema 6, PROTOCOL.md "Photos"), worked out apart from the
 * page so that each part can be tried by itself: the rows of the album tree, the photos of an album, the filters of the LightBox,
 * the keys of the page, and the operations that move albums and put stills into them.
 */
import type { Key } from '../../app/keys';
import {
  albumParent, frameCanvas, MOST_ALBUM_DEPTH, orderAlbums, type Media, type Op, type Photo, type PhotoAlbum, type PhotoFlag,
  type PhotoLabel,
} from '../engine';
import { addPhotos, moveAlbum, putPhotos, setPhotos } from '../photos';

/** Internal drags of the page name ids of the engine's session, as the media pool's do (`MEDIA_DRAG`). */
export const ALBUM_DRAG = 'application/x-columbina-album';
export const PHOTO_DRAG = 'application/x-columbina-photos';

/** The album that a drag of an album names, where it is of this session. */
export function draggedAlbum(data: Pick<DataTransfer, 'getData'>, session: number): string | null {
  try {
    const value = JSON.parse(data.getData(ALBUM_DRAG));
    return value.session === session && typeof value.album === 'string' ? value.album : null;
  } catch { return null; }
}

/** The photos that a drag of photos names, where it is of this session. */
export function draggedPhotos(data: Pick<DataTransfer, 'getData'>, session: number): string[] {
  try {
    const value = JSON.parse(data.getData(PHOTO_DRAG));
    return value.session === session && Array.isArray(value.photos) && value.photos.every((id: unknown) => typeof id === 'string')
      ? [...new Set<string>(value.photos)] : [];
  } catch { return []; }
}

/** Whether media is a still of the media pool, which is what a photo is of. */
export function isStill(media: Media | undefined): boolean {
  return media?.facts.video?.still === true;
}

/** A row of the album tree: the album, how far down it is (1 at the top), how many albums it holds, and its place among those beside it. */
export interface AlbumRow { album: PhotoAlbum; level: number; children: number; position: number; siblings: number }

/**
 * The rows of the album tree, in the order of the tree as the model keeps it (`orderAlbums`): each album, then the albums inside
 * it, unless it is collapsed (`collapsed`), when they are left out.
 */
export function albumRows(albums: readonly PhotoAlbum[], collapsed: ReadonlySet<string>): AlbumRow[] {
  const ordered = orderAlbums(albums);
  const counts = new Map<string | null, number>();
  for (const album of ordered) counts.set(albumParent(album), (counts.get(albumParent(album)) ?? 0) + 1);
  const levels = new Map<string, number>();
  const hidden = new Set<string>();
  const seen = new Map<string | null, number>();
  const rows: AlbumRow[] = [];
  for (const album of ordered) {
    const parent = albumParent(album);
    const level = parent !== null && levels.has(parent) ? levels.get(parent)! + 1 : 1;
    levels.set(album.id, level);
    const position = (seen.get(parent) ?? 0) + 1;
    seen.set(parent, position);
    if (parent !== null && (hidden.has(parent) || collapsed.has(parent))) {
      hidden.add(album.id);
      continue;
    }
    rows.push({ album, level, children: counts.get(album.id) ?? 0, position, siblings: counts.get(parent) ?? 0 });
  }
  return rows;
}

/** How far down an album is: 1 at the top level, 0 where it is not there. */
export function levelOf(albums: readonly PhotoAlbum[], id: string): number {
  const byId = new Map(albums.map(album => [album.id, album]));
  const seen = new Set<string>();
  let level = 0;
  for (let at: string | null = id; at !== null && byId.has(at) && !seen.has(at); at = albumParent(byId.get(at)!)) {
    seen.add(at);
    level += 1;
  }
  return level;
}

/** How many levels an album takes with the albums inside it: 1 where it holds none. */
export function heightOf(albums: readonly PhotoAlbum[], id: string, seen: ReadonlySet<string> = new Set()): number {
  // The model keeps no loop of albums; one is not followed round all the same.
  if (seen.has(id)) return 0;
  const within = new Set([...seen, id]);
  const inside = albums.filter(album => albumParent(album) === id);
  return 1 + inside.reduce((most, album) => Math.max(most, heightOf(albums, album.id, within)), 0);
}

/** Whether `album` is `ancestor` or lies inside it, at any depth. */
export function insideOf(albums: readonly PhotoAlbum[], album: string, ancestor: string): boolean {
  const byId = new Map(albums.map(each => [each.id, each]));
  const seen = new Set<string>();
  for (let at: string | null = album; at !== null && !seen.has(at); at = byId.has(at) ? albumParent(byId.get(at)!) : null) {
    if (at === ancestor) return true;
    seen.add(at);
  }
  return false;
}

/** The albums inside `parent` (null: at the top level), in their order. */
export function albumsIn(albums: readonly PhotoAlbum[], parent: string | null): PhotoAlbum[] {
  return albums.filter(album => albumParent(album) === parent);
}

/** The photos of an album in its order, or every photo of the project in the order of the project for All Photos (`null`). */
export function photosOf(photos: readonly Photo[], albums: readonly PhotoAlbum[], album: string | null): Photo[] {
  if (album === null) return [...photos];
  const byId = new Map(photos.map(photo => [photo.id, photo]));
  const held = albums.find(each => each.id === album)?.photos ?? [];
  return held.map(id => byId.get(id)).filter((photo): photo is Photo => photo !== undefined);
}

/** A move of the album chosen in the tree: among those beside it, out of the album that it is in, or into the album above it. */
export type AlbumMove = 'up' | 'down' | 'out' | 'in';

/**
 * The `move_album` of a move of an album, or null where it cannot be made: the first cannot go up nor the last down, one at the
 * top level cannot go out, the first among those beside it has no album above it to go into, and none goes deeper than
 * `MOST_ALBUM_DEPTH` levels with the albums inside it.
 */
export function albumMove(albums: readonly PhotoAlbum[], id: string, move: AlbumMove): Op | null {
  const album = albums.find(each => each.id === id);
  if (album === undefined) return null;
  const parent = albumParent(album);
  const beside = albumsIn(albums, parent);
  const at = beside.findIndex(each => each.id === id);
  if (move === 'up') return at > 0 ? moveAlbum(id, at - 1) : null;
  if (move === 'down') return at >= 0 && at < beside.length - 1 ? moveAlbum(id, at + 1) : null;
  if (move === 'out') {
    const outer = parent === null ? undefined : albums.find(each => each.id === parent);
    if (outer === undefined) return null;
    const grand = albumParent(outer);
    // Right after the album that it was in, among the albums beside that one.
    return moveAlbum(id, albumsIn(albums, grand).findIndex(each => each.id === outer.id) + 1, grand);
  }
  if (at <= 0) return null;
  const into = beside[at - 1];
  if (levelOf(albums, into.id) + heightOf(albums, id) > MOST_ALBUM_DEPTH) return null;
  return moveAlbum(id, albumsIn(albums, into.id).length, into.id);
}

/**
 * The `move_album` of an album dropped on another (`into`) or on All Photos (`null`, the top level): to the end of the albums
 * there. Null where it cannot go there: into itself or an album inside it, deeper than `MOST_ALBUM_DEPTH` levels, or where it is
 * already the last one there.
 */
export function albumDrop(albums: readonly PhotoAlbum[], id: string, into: string | null): Op | null {
  const album = albums.find(each => each.id === id);
  if (album === undefined) return null;
  if (into !== null && (!albums.some(each => each.id === into) || insideOf(albums, into, id))) return null;
  if (into !== null && levelOf(albums, into) + heightOf(albums, id) > MOST_ALBUM_DEPTH) return null;
  const there = albumsIn(albums, into);
  const others = there.filter(each => each.id !== id);
  if (albumParent(album) === into && there.findIndex(each => each.id === id) === others.length) return null;
  return moveAlbum(id, others.length, into);
}

/**
 * The operations that put stills of the project into an album, or among the photos for All Photos (`album` null), as one
 * transaction that one undo takes back: a photo of each still that has none yet, added into the album in one `add_photos`; and,
 * into an album, the first photo of each still that has one, put into it where it is not there yet, in a `put_photos` after it.
 * What is in the album already is left as it is, so a choice that changes nothing makes no operation.
 */
export function addStillsOps(media: readonly string[], photos: readonly Photo[], albums: readonly PhotoAlbum[], album: string | null): Op[] {
  const target = album === null ? null : albums.find(each => each.id === album);
  if (target === undefined) return [];
  const first = new Map<string, string>();
  for (const photo of photos) if (!first.has(photo.media)) first.set(photo.media, photo.id);
  const chosen = [...new Set(media)];
  const fresh = chosen.filter(id => !first.has(id));
  const ops: Op[] = [];
  if (fresh.length > 0) ops.push(addPhotos(fresh, target === null ? undefined : { id: target.id }));
  if (target !== null) {
    const kept = chosen.map(id => first.get(id)).filter((id): id is string => id !== undefined && !target.photos.includes(id));
    if (kept.length > 0) ops.push(putPhotos(target.id, kept));
  }
  return ops;
}

/** What a filter of the LightBox lets through by flag: any, or one flag. */
export type FlagFilter = 'any' | PhotoFlag;
/** What a filter of the LightBox lets through by label: any, those with none, or one colour. */
export type LabelFilter = 'any' | 'none' | PhotoLabel;
/** The filters of the LightBox: a rating of at least `rating` stars (0: any), a flag and a label. */
export interface LightBoxFilter { rating: number; flag: FlagFilter; label: LabelFilter }
export const NO_FILTER: LightBoxFilter = { rating: 0, flag: 'any', label: 'any' };

/** Whether a photo passes the filters of the LightBox. */
export function passes(photo: Photo, filter: LightBoxFilter): boolean {
  if (photo.rating < filter.rating) return false;
  if (filter.flag !== 'any' && photo.flag !== filter.flag) return false;
  if (filter.label === 'none') return photo.label === null;
  return filter.label === 'any' || photo.label === filter.label;
}

/** Whether any filter of the LightBox is on. */
export function filtering(filter: LightBoxFilter): boolean {
  return filter.rating > 0 || filter.flag !== 'any' || filter.label !== 'any';
}

/** What the rating, flag or label of photos is set to: each setting given. */
export interface PhotoSettings { rating?: number; flag?: PhotoFlag; label?: PhotoLabel | null }

/**
 * The `set_photos` that gives photos a setting, of those of them that do not have it already: none where every one has it, as
 * the engine refuses a change that changes nothing.
 */
export function settingOps(photos: readonly Photo[], settings: PhotoSettings): Op[] {
  const changing = photos.filter(photo => (settings.rating !== undefined && photo.rating !== settings.rating)
    || (settings.flag !== undefined && photo.flag !== settings.flag)
    || (settings.label !== undefined && photo.label !== settings.label));
  return changing.length === 0 ? [] : [setPhotos(changing.map(photo => photo.id), settings)];
}

/** The label that a key of a label gives photos: none where every one of them has it already, as Lightroom takes it off again. */
export function toggledLabel(photos: readonly Photo[], label: PhotoLabel): PhotoLabel | null {
  return photos.length > 0 && photos.every(photo => photo.label === label) ? null : label;
}

/**
 * The labels of the keys 6 to 9, as Lightroom has red, yellow, green and blue on them. The sixteen colours of Resolve have no red,
 * so 6 is Orange, the first of them.
 */
export const LABEL_KEYS: Readonly<Record<string, PhotoLabel>> = { 6: 'orange', 7: 'yellow', 8: 'green', 9: 'blue' };

/** What a key asks of the Photo page. */
export type PhotoCommand =
  | { kind: 'rating'; rating: number }
  | { kind: 'flag'; flag: PhotoFlag }
  | { kind: 'label'; label: PhotoLabel }
  /** To the photo before or after the current one in the filmstrip (or the LightBox), the range from the anchor chosen with Shift. */
  | { kind: 'step'; by: -1 | 1; extend: boolean }
  /** To the first or the last photo. */
  | { kind: 'end'; last: boolean; extend: boolean }
  | { kind: 'all' }
  /** Take the photos chosen out of the album, or out of the project in All Photos (asked first). */
  | { kind: 'remove' }
  | { kind: 'lightbox' }
  | { kind: 'leave' }
  | { kind: 'history'; method: 'history.undo' | 'history.redo' };

/**
 * The keys of the Photo page, as Lightroom's Library and Resolve's pages have them: 0 to 5 set the rating (0 takes it off); P
 * picks, X rejects and U takes the flag off; 6 to 9 set a label (`LABEL_KEYS`); ← and → go along the filmstrip, Home and End to
 * its ends, with Shift choosing the range; Ctrl+A chooses every photo shown; Delete takes the photos chosen out; G shows the
 * LightBox or the viewer and Esc leaves the LightBox; Ctrl+Z and Ctrl+Shift+Z undo and redo in the one history of the engine.
 * A digit is taken as it is typed, or by where it lies where nothing is held: with Shift some layouts type the digits.
 */
export function photoKey(key: Key): PhotoCommand | null {
  if (key.composing || key.meta) return null;
  const letter = /^Key([A-Z])$/.exec(key.code ?? '')?.[1]?.toLowerCase() ?? (key.key.length === 1 ? key.key.toLowerCase() : '');
  if (key.ctrl) {
    if (key.alt || key.repeat) return null;
    if (letter === 'z') return { kind: 'history', method: key.shift ? 'history.redo' : 'history.undo' };
    if (letter === 'a' && !key.shift) return { kind: 'all' };
    return null;
  }
  if (key.alt) return null;
  if (key.key === 'ArrowLeft' || key.key === 'ArrowRight') return { kind: 'step', by: key.key === 'ArrowLeft' ? -1 : 1, extend: key.shift };
  if (key.key === 'Home' || key.key === 'End') return { kind: 'end', last: key.key === 'End', extend: key.shift };
  if (key.repeat) return null;
  const digit = /^[0-9]$/.test(key.key) ? key.key
    : key.shift ? null : /^(?:Digit|Numpad)([0-9])$/.exec(key.code ?? '')?.[1] ?? null;
  if (digit !== null) {
    const number = Number(digit);
    if (number <= 5) return { kind: 'rating', rating: number };
    return Object.hasOwn(LABEL_KEYS, digit) ? { kind: 'label', label: LABEL_KEYS[digit] } : null;
  }
  if (key.shift) return null;
  if (key.key === 'Delete' || key.key === 'Backspace') return { kind: 'remove' };
  if (key.key === 'Escape') return { kind: 'leave' };
  if (letter === 'p') return { kind: 'flag', flag: 'pick' };
  if (letter === 'x') return { kind: 'flag', flag: 'reject' };
  if (letter === 'u') return { kind: 'flag', flag: 'none' };
  if (letter === 'g') return { kind: 'lightbox' };
  return null;
}

/** The size of media upright, as its rotation shows it, or null where it has no picture. */
export function uprightSize(media: Media | undefined): { width: number; height: number } | null {
  const video = media?.facts.video;
  if (!video) return null;
  return Math.abs(video.rotation) % 180 === 90 ? { width: video.height, height: video.width } : { width: video.width, height: video.height };
}

/**
 * The size of a photo in pixels as its current version frames it: its crop, each side rounded to a whole pixel, or the whole
 * canvas of the picture turned by its quarter turns.
 */
export function photoSize(photo: Photo, media: Media | undefined): { width: number; height: number } | null {
  const upright = uprightSize(media);
  const look = photo.versions[photo.version];
  if (upright === null || look === undefined) return upright;
  const crop = look.frame.crop;
  return crop ? { width: Math.round(crop.width), height: Math.round(crop.height) } : frameCanvas(look.frame, upright.width, upright.height);
}

/** The size of a file, as Windows writes it: in bytes, KB, MB or GB of 1024. */
export function fileSize(bytes: number): string {
  const units = ['KB', 'MB', 'GB'];
  if (bytes < 1024) return `${bytes} B`;
  let size = bytes / 1024;
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024;
    unit += 1;
  }
  return `${size.toFixed(1)} ${units[unit]}`;
}

/**
 * What the Photo page shows of the photos and albums of a project (schema 6, PROTOCOL.md "Photos"), worked out apart from the
 * page so that each part can be tried by itself: the rows of the album tree, the photos of an album, the filters of the LightBox,
 * the keys of the page, and the operations that move albums and put stills into them.
 */
import { redoesByY, type Key } from '../../app/keys';
import { onMac } from '../../app/system';
import {
  albumParent, EARLIEST_PHOTO_TIME, frameCanvas, LATEST_PHOTO_TIME, MOST_ALBUM_DEPTH, MOST_PHOTO_ALTITUDE, MOST_PHOTO_OFFSET, orderAlbums,
  type Media, type Op, type Photo, type PhotoAlbum, type PhotoFlag, type PhotoLabel, type PhotoLocation, type PhotoTime,
} from '../engine';
import {
  addPhotos, moveAlbum, movePhotos, putPhotos, setEachPhoto, setPhotos, withKeywords, type PhotoSettings,
} from '../photos';

/** Internal drags of the page name ids of the engine's session, as the media pool's do (`MEDIA_DRAG`). */
export const ALBUM_DRAG = 'application/x-clavilux-album';
export const PHOTO_DRAG = 'application/x-clavilux-photos';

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
export interface LightBoxFilter { graded?: boolean; rating: number; flag: FlagFilter; label: LabelFilter }
export const NO_FILTER: LightBoxFilter = { rating: 0, flag: 'any', label: 'any' };

/** Whether a photo passes the filters of the LightBox. */
export function passes(photo: Photo, filter: LightBoxFilter): boolean {
  if (filter.graded !== undefined && Boolean(photo.versions[photo.version]?.grade.nodes.length) !== filter.graded) return false;
  if (photo.rating < filter.rating) return false;
  if (filter.flag !== 'any' && photo.flag !== filter.flag) return false;
  if (filter.label === 'none') return photo.label === null;
  return filter.label === 'any' || photo.label === filter.label;
}

/** Whether any filter of the LightBox is on. */
export function filtering(filter: LightBoxFilter): boolean {
  return filter.graded !== undefined || filter.rating > 0 || filter.flag !== 'any' || filter.label !== 'any';
}

/**
 * A setting of a photo as the engine compares it: a title or a caption that is not written is empty, keywords that are not
 * written none, and a label, a time, a place or a live video that is not written `null`.
 */
function settingOf(photo: Photo, setting: keyof PhotoSettings): unknown {
  switch (setting) {
    case 'title': case 'caption': return photo[setting] ?? '';
    case 'keywords': return photo.keywords ?? [];
    case 'label': case 'time': case 'place': case 'live_video': return photo[setting] ?? null;
    default: return photo[setting];
  }
}

/** Whether a photo has every setting given already. */
function hasSettings(photo: Photo, settings: PhotoSettings): boolean {
  return (Object.keys(settings) as (keyof PhotoSettings)[])
    .every(setting => settings[setting] === undefined || JSON.stringify(settingOf(photo, setting)) === JSON.stringify(settings[setting]));
}

/**
 * The `set_photos` that gives photos settings, of those of them that do not have them already: none where every one has them,
 * as the engine refuses a change that changes nothing.
 */
export function settingOps(photos: readonly Photo[], settings: PhotoSettings): Op[] {
  const changing = photos.filter(photo => !hasSettings(photo, settings));
  return changing.length === 0 ? [] : [setPhotos(changing.map(photo => photo.id), settings)];
}

/**
 * The keywords that are written in a field: separated by commas (of either width) or semicolons, each without the blanks about
 * it and in NFC, as an import writes them, each once.
 */
export function parsedKeywords(text: string): string[] {
  const keywords = text.split(/[,，;；、]/).map(each => each.trim().normalize('NFC')).filter(each => each !== '');
  return [...new Set(keywords)];
}

/** The keywords of photos, each once in the order that they come in: each with whether every one of the photos has it. */
export function keywordsOf(photos: readonly Photo[]): { keyword: string; every: boolean }[] {
  const all: string[] = [];
  for (const photo of photos) for (const keyword of photo.keywords ?? []) if (!all.includes(keyword)) all.push(keyword);
  return all.map(keyword => ({ keyword, every: photos.every(photo => (photo.keywords ?? []).includes(keyword)) }));
}

/** The `set_photos` that puts keywords at the end of those of each photo that lacks one of them, as one operation. */
export function addKeywordsOps(photos: readonly Photo[], added: readonly string[]): Op[] {
  const changes = photos.flatMap((photo) => {
    const keywords = withKeywords(photo.keywords, added);
    return keywords.length === (photo.keywords ?? []).length ? [] : [{ id: photo.id, keywords }];
  });
  return changes.length === 0 ? [] : [setEachPhoto(changes)];
}

/** The `set_photos` that takes a keyword away from each photo that has it, as one operation. */
export function removeKeywordOps(photos: readonly Photo[], keyword: string): Op[] {
  const changes = photos.filter(photo => (photo.keywords ?? []).includes(keyword))
    .map(photo => ({ id: photo.id, keywords: (photo.keywords ?? []).filter(each => each !== keyword) }));
  return changes.length === 0 ? [] : [setEachPhoto(changes)];
}

/** Where photos of an album go as they are moved by the keys: a place earlier or later, or to its start or its end. */
export type AlbumOrder = 'earlier' | 'later' | 'first' | 'last';

/**
 * The `move_photos` that moves the photos of `moving` that an album holds, in its order, a place earlier or later than the first
 * of them is, or to its start or its end; those that lie apart come together there. Null where nothing would move.
 */
export function moveWithin(album: PhotoAlbum, moving: readonly string[], to: AlbumOrder): Op | null {
  const chosen = new Set(moving);
  if (chosen.size === 0) return null;
  const ordered = album.photos.filter(id => chosen.has(id));
  if (!ordered.length) return null;
  const rest = album.photos.filter(id => !chosen.has(id));
  // The place of the first of them among the others: as many of those lie before it as before it in the album.
  const now = album.photos.findIndex(id => chosen.has(id));
  const at = to === 'first' ? 0 : to === 'last' ? rest.length
    : to === 'earlier' ? Math.max(0, now - 1) : Math.min(rest.length, now + 1);
  const after = [...rest.slice(0, at), ...ordered, ...rest.slice(at)];
  return after.every((id, k) => id === album.photos[k]) ? null : movePhotos(album.id, ordered, at);
}

/**
 * What photos dropped on the videostrip of an album do, before the photo `before` (at its end where null): those that it holds
 * are moved there in its order (`move_photos`), and those that it does not are put in after them (`put_photos`), as one
 * transaction. Nothing where they are dropped on one of themselves, or where nothing would change.
 */
export function dropIntoAlbum(album: PhotoAlbum, dragged: readonly string[], before: string | null): Op[] {
  const inside = album.photos.filter(id => dragged.includes(id));
  const outside = [...new Set(dragged.filter(id => !album.photos.includes(id)))];
  if (before !== null && (inside.includes(before) || !album.photos.includes(before))) return [];
  const rest = album.photos.filter(id => !inside.includes(id));
  const at = before === null ? rest.length : rest.indexOf(before);
  const ops: Op[] = [];
  if (inside.length > 0) {
    const after = [...rest.slice(0, at), ...inside, ...rest.slice(at)];
    if (!after.every((id, k) => id === album.photos[k])) ops.push(movePhotos(album.id, inside, at));
  }
  if (outside.length > 0) ops.push(putPhotos(album.id, outside, at + inside.length));
  return ops;
}

/** The still that a photo shows: that of its current version, where that starts from another file, else its own. */
export function pictureOf(photo: Photo): string {
  return photo.versions[photo.version]?.media ?? photo.media;
}

/**
 * What tells the look of a photo from another: its current version, its grade, its frame and the still that it starts from; the
 * facts of that still (its size, how it is turned and mirrored, and its file, which `media.refresh` reads again); and the
 * project's colour management that it is drawn through (`colour`, as the page writes it). A thumbnail of the photo is drawn again
 * where this changes.
 */
export function lookKey(photo: Photo, picture?: Media, colour = ''): string {
  const video = picture?.facts.video;
  const facts = picture === undefined ? '' : JSON.stringify([
    video?.width ?? null, video?.height ?? null, video?.rotation ?? null, video?.mirror ?? false, picture.identity,
  ]);
  return `${photo.id}/${photo.version}/${pictureOf(photo)}/${facts}/${colour}/${JSON.stringify(photo.versions[photo.version] ?? null)}`;
}

/** How a photo uses media: as its own still, as the still that one of its versions starts from, or as a live video. */
export type MediaUse = 'photo' | 'version' | 'live';

/** How a photo uses media, or null where it does not. */
export function mediaUse(photo: Photo, media: string): MediaUse | null {
  if (photo.media === media) return 'photo';
  if (photo.versions.some(look => look.media === media)) return 'version';
  if (photo.live_video === media || photo.versions.some(look => look.live_video === media)) return 'live';
  return null;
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
  /** To the photo before or after the current one in the videostrip (or the LightBox), the range from the anchor chosen with Shift. */
  | { kind: 'step'; by: -1 | 1; extend: boolean }
  /** To the first or the last photo. */
  | { kind: 'end'; last: boolean; extend: boolean }
  | { kind: 'all' }
  /** Take the photos chosen out of the album, or out of the project in All Photos (asked first). */
  | { kind: 'remove' }
  | { kind: 'lightbox' }
  | { kind: 'leave' }
  /** Move the photos chosen within the album: a place earlier or later, or to its start or its end. */
  | { kind: 'reorder'; to: AlbumOrder }
  | { kind: 'history'; method: 'history.undo' | 'history.redo' }
  /** Turn the crop tool on or off. */
  | { kind: 'crop' }
  /** Compare the photo with a look before it, or stop. */
  | { kind: 'compare' }
  /** Copy Settings (its dialog), Paste Settings onto the photos chosen, Sync Settings (its dialog), and Export (its dialog). */
  | { kind: 'copySettings' }
  | { kind: 'pasteSettings' }
  | { kind: 'syncSettings' }
  | { kind: 'export' };

/**
 * The keys of the Photo page, as Lightroom's Library and Resolve's pages have them: 0 to 5 set the rating (0 takes it off); P
 * picks, X rejects and U takes the flag off; 6 to 9 set a label (`LABEL_KEYS`); ← and → go along the videostrip, Home and End to
 * its ends, with Shift choosing the range; Ctrl+A chooses every photo shown; Delete takes the photos chosen out; G shows the
 * LightBox or the viewer and Esc leaves the LightBox; Alt with ← and → moves the photos chosen a place earlier or later in the
 * album, and with Home and End to its start or its end; Ctrl+Z and Ctrl+Shift+Z undo and redo in the one history of the engine (Ctrl+Y redoes too, not on macOS).
 * R turns the crop tool on and off, and `\` compares the photo with a look before it, as in Lightroom's Develop module.
 * Ctrl+Shift+C copies the settings of the current photo (its dialog chooses what), Ctrl+Shift+V pastes them onto the photos chosen,
 * Ctrl+Shift+S syncs those of the current photo onto the others chosen (its dialog), as in Lightroom, and Ctrl+Shift+E exports.
 * A digit is taken as it is typed, or by where it lies where nothing is held: with Shift some layouts type the digits.
 * While a tool is bound on the photo, the keys that it takes are its own (`yields`: Esc, Ctrl+A with a tool that selects,
 * Ctrl+Shift+C as Copy Merged, the arrows of the move tool; spec of 2026-11-27 §7.8): the page's yield to them. On a Mac ⌘ is
 * held in the place of Ctrl (⌘A, ⌘Z and ⇧⌘Z, ⇧⌘C there); elsewhere these keys stay with Ctrl alone.
 */
export function photoKey(key: Key, yields: (key: Key) => boolean = () => false): PhotoCommand | null {
  if (key.composing || (key.meta && !onMac()) || yields(key)) return null;
  const letter = /^Key([A-Z])$/.exec(key.code ?? '')?.[1]?.toLowerCase() ?? (key.key.length === 1 ? key.key.toLowerCase() : '');
  if (key.ctrl || key.meta) {
    if (key.alt || key.repeat) return null;
    if (letter === 'z') return { kind: 'history', method: key.shift ? 'history.redo' : 'history.undo' };
    if (redoesByY(key, letter)) return { kind: 'history', method: 'history.redo' };
    if (letter === 'a' && !key.shift) return { kind: 'all' };
    if (!key.shift) return null;
    if (letter === 'c') return { kind: 'copySettings' };
    if (letter === 'v') return { kind: 'pasteSettings' };
    if (letter === 's') return { kind: 'syncSettings' };
    if (letter === 'e') return { kind: 'export' };
    return null;
  }
  if (key.alt) {
    if (key.shift) return null;
    const to = ({ ArrowLeft: 'earlier', ArrowRight: 'later', Home: 'first', End: 'last' } as Record<string, AlbumOrder | undefined>)[key.key];
    return to === undefined ? null : { kind: 'reorder', to };
  }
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
  if (letter === 'r') return { kind: 'crop' };
  if (key.key === '\\' || key.code === 'Backslash') return { kind: 'compare' };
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

/**
 * The size of a file, as the system writes it: in bytes, or in KB, MB or GB of 1000 on a Mac, as the Finder writes them, and
 * of 1024 elsewhere, as Windows writes them. A file of 5,000,000 bytes is 5.0 MB on a Mac and 4.8 MB on Windows.
 */
export function fileSize(bytes: number): string {
  const units = ['KB', 'MB', 'GB'];
  const step = onMac() ? 1000 : 1024;
  if (bytes < step) return `${bytes} B`;
  let size = bytes / step;
  let unit = 0;
  while (size >= step && unit < units.length - 1) {
    size /= step;
    unit += 1;
  }
  return `${size.toFixed(1)} ${units[unit]}`;
}

// What the File tab writes of what a file says, and of a time and a place: figures and units as cameras write them, the same
// in every language.

/** An exposure as a camera writes it: `1/250 s`, or `2 s` and `1.5 s` from a second on. */
export function exposureText([num, den]: readonly [number, number]): string {
  if (num <= 0 || den <= 0) return '';
  if (num < den && den % num !== 0) return String(Number((num / den).toPrecision(4))) + ' s';
  if (num >= den) return `${Number((num / den).toFixed(1))} s`;
  return `1/${Math.round(den / num)} s`;
}

/** An f-number: `f/2.8`, `f/8`. */
export function apertureText(aperture: number): string {
  return `f/${Number(aperture.toFixed(1))}`;
}

/** A focal length: `35 mm`, `6.9 mm`. */
export function focalText(millimetres: number): string {
  return `${Number(millimetres.toFixed(1))} mm`;
}

/** The camera: its model, after its maker where the model does not begin with it. */
export function cameraText(make: string | null, model: string | null): string {
  if (make === null) return model ?? '';
  if (model === null) return make;
  return model.toLowerCase().startsWith(make.toLowerCase()) ? model : `${make} ${model}`;
}

/** An offset from UTC in minutes, as `UTC+08:00` and `UTC-05:30`. */
export function offsetText(minutes: number): string {
  const sign = minutes < 0 ? '-' : '+';
  const whole = Math.abs(minutes);
  return `UTC${sign}${String(Math.floor(whole / 60)).padStart(2, '0')}:${String(whole % 60).padStart(2, '0')}`;
}

/** What the EXIF says of when a photo was taken: the camera's clock, to the second, with its offset where it says it. */
export function takenText(taken: { date: string; offset: number | null }): string {
  const clock = taken.date.replace('T', ' ').replace(/\.\d+$/, '');
  return taken.offset === null ? clock : `${clock} ${offsetText(taken.offset)}`;
}

/** A time set by hand: the clock of its place where its offset is known, else UTC. */
export function timeText(time: { utc: number; offset?: number }): string {
  const offset = time.offset ?? 0;
  const clock = new Date((time.utc + offset * 60) * 1000).toISOString().replace('T', ' ').replace(/\.\d+Z$/, '');
  return `${clock} ${time.offset === undefined ? 'UTC' : offsetText(offset)}`;
}

/** The clock of a time set by hand as a field of a date and a time takes it (`YYYY-MM-DDTHH:MM:SS`): at its place where its offset is known, else UTC. */
export function clockOf(time: PhotoTime): string {
  const at = new Date((time.utc + (time.offset ?? 0) * 60) * 1000);
  const two = (value: number) => String(value).padStart(2, '0');
  return `${String(at.getUTCFullYear()).padStart(4, '0')}-${two(at.getUTCMonth() + 1)}-${two(at.getUTCDate())}T${two(at.getUTCHours())}:${two(at.getUTCMinutes())}:${two(at.getUTCSeconds())}`;
}

/** The clock that the EXIF of a file says, as the field takes it: to the second. */
export function clockOfExif(date: string): string {
  return date.replace(/\.\d+$/, '');
}

/**
 * A time set by hand from a clock as the field gives it (`YYYY-MM-DDTHH:MM`, seconds where given) and the minutes east of UTC of
 * that clock (`null`: not known, the clock is UTC): none where the clock is no day and time, the offset is not within 18 hours or
 * is not whole, or the time is not within the years 1 to 9999 (`EARLIEST_PHOTO_TIME` to `LATEST_PHOTO_TIME`).
 */
export function timeOf(clock: string, offset: number | null): PhotoTime | null {
  const found = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::(\d{2})(?:\.\d+)?)?$/.exec(clock.trim());
  if (found === null) return null;
  const [year, month, day, hours, minutes, seconds] = found.slice(1).map(part => Number(part ?? 0));
  if (offset !== null && (!Number.isInteger(offset) || Math.abs(offset) > MOST_PHOTO_OFFSET)) return null;
  // Set apart, so that a year below 100 is not taken for one of the 1900s.
  const at = new Date(0);
  at.setUTCFullYear(year, month - 1, day);
  at.setUTCHours(hours, minutes, seconds, 0);
  if (at.getUTCFullYear() !== year || at.getUTCMonth() !== month - 1 || at.getUTCDate() !== day || at.getUTCHours() !== hours
    || at.getUTCMinutes() !== minutes || at.getUTCSeconds() !== seconds) return null;
  const utc = at.getTime() / 1000 - (offset ?? 0) * 60;
  if (!Number.isFinite(utc) || utc < EARLIEST_PHOTO_TIME || utc > LATEST_PHOTO_TIME) return null;
  return offset === null ? { utc } : { utc, offset };
}

/**
 * A place set by hand from what its fields say: a latitude from −90 to 90 degrees, a longitude from −180 to 180, and an altitude
 * in metres within `MOST_PHOTO_ALTITUDE` where one is written; none where one of them is not so.
 */
export function placeOf(latitude: string, longitude: string, altitude: string): PhotoLocation | null {
  const number = (text: string) => (text.trim() === '' ? Number.NaN : Number(text.normalize('NFKC').trim().replace('−', '-').replace(/[,。、]/g, '.')));
  const [north, east] = [number(latitude), number(longitude)];
  if (!Number.isFinite(north) || Math.abs(north) > 90 || !Number.isFinite(east) || Math.abs(east) > 180) return null;
  if (altitude.trim() === '') return { latitude: north, longitude: east };
  const height = number(altitude);
  if (!Number.isFinite(height) || Math.abs(height) > MOST_PHOTO_ALTITUDE) return null;
  return { latitude: north, longitude: east, altitude: height };
}

/** The offsets that a clock may be off UTC, every quarter of an hour, from −18 to +18 hours. */
export const OFFSETS: readonly number[] = Array.from({ length: (2 * MOST_PHOTO_OFFSET) / 15 + 1 }, (_, at) => at * 15 - MOST_PHOTO_OFFSET);

/** A place: its latitude and longitude in degrees (south and west below 0), and its altitude in metres where it is known. */
export function placeText(place: { latitude: number; longitude: number; altitude?: number | null }): string {
  const where = `${place.latitude.toFixed(5)}, ${place.longitude.toFixed(5)}`;
  return place.altitude == null ? where : `${where}, ${Number(place.altitude.toFixed(1))} m`;
}

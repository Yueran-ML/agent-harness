/**
 * The Color page as it grades photos, as DaVinci Resolve 21's does (the photo plan, Q1): the Photo page owns the sliders of the
 * Photo tab, the node of the Photo tab first in a photo's grade; the curves, wheels, windows, qualifiers and the rest of the node
 * graph are done on the Color page, which shows the photos of an album in the place of the clips of a timeline and grades the
 * current version of the current one (`{"level": "photo", "photo"}`). Pure, so that the page and its tests work from the same rules.
 */
import type { Grade, Photo, PhotoAlbum, Target } from '../engine';
import { albumRows, photosOf } from '../photo/library';

/**
 * What the Color page grades where it grades photos: the album whose photos its strip shows (All Photos where null) and the photo
 * that was made current last; and the adjustment layer of that photo's current version whose grade it grades in place of the
 * photo's (`{"level": "layer"}`), where the Photo tab opened it on one (`layer`, left out for none). The studio keeps it from page to
 * page; null is the clips of the timeline.
 */
export interface PhotoSubject { album: string | null; photo: string | null; layer?: string }

/** The grade of the current version of a photo, as the edits name it. */
export const photoTarget = (photo: string): Target => ({ level: 'photo', photo });

/** The grade of the current version of a photo, where there is a photo. */
export function photoGrade(photo: Photo | null): Grade | null {
  return photo?.versions[photo.version]?.grade ?? null;
}

/**
 * What the strip shows of `subject`: the album, where it is there still (All Photos where it is not), its photos in its order, and
 * the current photo: the one made current last where it is among them, else the first.
 */
export function photosShown(photos: readonly Photo[], albums: readonly PhotoAlbum[], subject: PhotoSubject): {
  album: string | null; photos: Photo[]; current: Photo | null;
} {
  const album = subject.album !== null && albums.some(each => each.id === subject.album) ? subject.album : null;
  const shown = photosOf(photos, albums, album);
  return { album, photos: shown, current: shown.find(photo => photo.id === subject.photo) ?? shown[0] ?? null };
}

/** The albums to choose from, in the order of their tree, each with how deep it lies (1 at the top level). */
export function albumChoices(albums: readonly PhotoAlbum[]): { id: string; name: string; level: number }[] {
  return albumRows(albums, new Set()).map(({ album, level }) => ({ id: album.id, name: album.name, level }));
}

/** The photo that Up or Down goes to: the one before or after the current one in the strip, none past its ends. */
export function stepPhoto(photos: readonly Photo[], current: string | null, direction: -1 | 1): Photo | null {
  const at = photos.findIndex(photo => photo.id === current);
  if (at < 0) return photos[direction > 0 ? 0 : photos.length - 1] ?? null;
  return photos[at + direction] ?? null;
}

/**
 * The photos chosen by a click in the strip: alone; Ctrl+click added or taken away; Shift+click the range from the one clicked
 * before (`anchor`), in the order of the strip.
 */
export function pickPhotos(shown: readonly Photo[], chosen: ReadonlySet<string>, anchor: string | null, photo: string,
  how: { ctrl: boolean; shift: boolean }): Set<string> {
  if (how.ctrl) {
    const next = new Set(chosen);
    if (next.has(photo)) next.delete(photo); else next.add(photo);
    return next;
  }
  if (how.shift && anchor !== null) {
    const from = shown.findIndex(each => each.id === anchor);
    const to = shown.findIndex(each => each.id === photo);
    if (from >= 0 && to >= 0) return new Set(shown.slice(Math.min(from, to), Math.max(from, to) + 1).map(each => each.id));
  }
  return new Set([photo]);
}

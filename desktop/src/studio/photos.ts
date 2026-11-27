/**
 * The operations on the photos of a project, their versions and their albums (schema 6, PROTOCOL.md "Photos"), and on the
 * layers, the selection and the effects of their versions ("Layers of photos"), written as the engine reads them. A function here
 * only writes an operation; the engine checks it and gives back what it did.
 */
import {
  newPhoto, type AlbumPlace, type Composite, type LayerMask, type Op, type PhotoChange, type PhotoEffects, type PhotoFlag, type PhotoFrame,
  type PhotoLabel, type PhotoLayer, type PhotoLayerContent, type PhotoLens, type PhotoLook, type PhotoLocation, type PhotoPlace,
  type PhotoSelection, type PhotoTime, type Target,
} from './engine';

/** The edit of the sliders of the Photo tab, of a photo's grade or of an adjustment layer's (`layer`), as the Photo tab sends it. */
export { setPhotoBasic } from './engine';

/** The grade of the current version of a photo, as the operations and edits of grades name it. */
export function photoGrade(photo: string): Target {
  return { level: 'photo', photo };
}

/** The grade of adjustment layer `layer` of the current version of a photo, as the operations and edits of grades name it. */
export function layerGrade(photo: string, layer: string): Target {
  return { level: 'layer', photo, layer };
}

/**
 * Add a photo of each of `media` (stills of the project), in their order, at the end of the photos of the project; and, where
 * `album` is given, into it in a row from `album.at` (its end where none).
 */
export function addPhotos(media: readonly string[], album?: { id: string; at?: number | null }): Op {
  const photos: PhotoPlace[] = media.map((id, k) => {
    const place: AlbumPlace | null = album === undefined ? null
      : album.at == null ? { album: album.id } : { album: album.id, at: album.at + k };
    return place === null ? { photo: newPhoto(id) } : { photo: newPhoto(id), albums: [place] };
  });
  return { op: 'add_photos', photos };
}

/** Take photos away from the project and from every album. */
export function removePhotos(photos: readonly string[]): Op {
  return { op: 'remove_photos', photos: [...photos] };
}

/** What `setPhotos` sets of each photo: each setting given, `null` taking a label, a time, a place or a live video away. */
export interface PhotoSettings {
  rating?: number; flag?: PhotoFlag; label?: PhotoLabel | null;
  keywords?: readonly string[]; title?: string; caption?: string;
  time?: PhotoTime | null; place?: PhotoLocation | null; live_video?: string | null;
}

/** Set the settings given of several photos at once: each of them the same. Keywords are the whole list, `[]` for none. */
export function setPhotos(photos: readonly string[], settings: PhotoSettings): Op {
  const { keywords, ...rest } = settings;
  return { op: 'set_photos', photos: photos.map((id): PhotoChange => ({ id, ...rest, ...(keywords === undefined ? {} : { keywords: [...keywords] }) })) };
}

/** Each photo its own settings, as when the keywords added to several photos make a list of its own for each. */
export function setEachPhoto(changes: readonly PhotoChange[]): Op {
  return { op: 'set_photos', photos: changes.map(change => ({ ...change })) };
}

/** The keywords of a photo with `added` put at the end, those that it has already left where they are. */
export function withKeywords(keywords: readonly string[] | undefined, added: readonly string[]): string[] {
  const all = [...(keywords ?? [])];
  for (const keyword of added) if (!all.includes(keyword)) all.push(keyword);
  return all;
}

/** Set the frame of the current version of a photo, whole. */
export function setPhotoFrame(photo: string, frame: PhotoFrame): Op {
  return { op: 'set_photo_frame', photo, frame };
}

/** Set the lens corrections of the current version of a photo, whole, or take them away (`null`). */
export function setPhotoLens(photo: string, lens: PhotoLens | null): Op {
  return { op: 'set_photo_lens', photo, lens };
}

/** Add a version of a photo at `index` (the end where none): `look`, or a copy of its current one where none is given. */
export function addVersion(photo: string, look?: PhotoLook | null, index?: number | null): Op {
  return { op: 'add_version', photo, ...(look == null ? {} : { look }), ...(index == null ? {} : { index }) };
}

/** Take away a version of a photo that is not its current one. */
export function removeVersion(photo: string, index: number): Op {
  return { op: 'remove_version', photo, index };
}

/** Rename a version of a photo. */
export function renameVersion(photo: string, index: number, name: string): Op {
  return { op: 'set_version', photo, index, name };
}

/**
 * Set the still that a version starts from (`null`: the photo's own) or the live video that it plays (`null`: the photo's),
 * those given.
 */
export function setVersionMedia(photo: string, index: number, settings: { media?: string | null; live_video?: string | null }): Op {
  return { op: 'set_version', photo, index, ...settings };
}

/** Make a version of a photo its current one. */
export function chooseVersion(photo: string, index: number): Op {
  return { op: 'choose_version', photo, index };
}

/**
 * Add an album named `name`, holding `photos`, inside `parent` (at the top level where none), at `index` among the albums
 * there (after them where none).
 */
export function addAlbum(name: string, photos: readonly string[] = [], index?: number | null, parent?: string | null): Op {
  const album = parent == null ? { id: '', name, photos: [...photos] } : { id: '', name, parent, photos: [...photos] };
  return { op: 'add_album', album, ...(index == null ? {} : { index }) };
}

/** Take an album away with the albums inside it; their photos stay in the project. */
export function removeAlbum(id: string): Op {
  return { op: 'remove_album', id };
}

/** Rename an album. */
export function renameAlbum(id: string, name: string): Op {
  return { op: 'set_album', id, name };
}

/**
 * Move an album, with the albums inside it, to `index` among the albums beside it once it is moved: inside `parent`, or at the
 * top level where it is null, or among those beside it now where it is left out.
 */
export function moveAlbum(id: string, index: number, parent?: string | null): Op {
  return { op: 'move_album', id, ...(parent === undefined ? {} : { parent }), index };
}

/** Put photos that an album does not hold into it, in a row from `at` (its end where none). */
export function putPhotos(album: string, photos: readonly string[], at?: number | null): Op {
  return { op: 'put_photos', album, photos: [...photos], ...(at == null ? {} : { at }) };
}

/** Take photos out of an album; they stay in the project. */
export function takePhotos(album: string, photos: readonly string[]): Op {
  return { op: 'take_photos', album, photos: [...photos] };
}

/** Move photos of an album, in their order, to `at` of its list as it is without them. */
export function movePhotos(album: string, photos: readonly string[], at: number): Op {
  return { op: 'move_photos', album, photos: [...photos], at };
}

/**
 * Add a layer to the current version of a photo, at `index` of its layers as they are once it is in, or where the engine puts a
 * layer of its kind where none is given (`placeOfNewLayer`); a version of no layer gets the grade layer with it. An empty `id` is
 * for the engine to give it one (`y` and a number); a copy of a layer is added so, named by the page.
 */
export function addLayer(photo: string, layer: PhotoLayer, index?: number | null): Op {
  return { op: 'add_layer', photo, layer, ...(index == null ? {} : { index }) };
}

/** Take a layer that is not the grade layer away from the current version of a photo. */
export function removeLayer(photo: string, layer: string): Op {
  return { op: 'remove_layer', photo, layer };
}

/**
 * What `setLayer` sets of a layer: each setting given. `mask: null` takes its mask away; `content` is whole, of the layer's own
 * kind (a beauty or reshape content of no analysis keeps the layer's). The grade layer takes `visible` alone.
 */
export interface LayerSettings {
  name?: string; opacity?: number; blend?: Composite; visible?: boolean; locked?: boolean; mask?: LayerMask | null;
  content?: PhotoLayerContent;
}

/** Set the settings given of a layer of the current version of a photo; a drag of its opacity sends it again and again in a gesture. */
export function setLayer(photo: string, layer: string, settings: LayerSettings): Op {
  return { op: 'set_layer', photo, layer, ...settings };
}

/** Move a layer of the current version of a photo to `index` of its layers as they are without it. */
export function moveLayer(photo: string, layer: string, index: number): Op {
  return { op: 'move_layer', photo, layer, index };
}

/** Set what is selected of the current version of a photo, whole, or select nothing (`null`). */
export function setPhotoSelection(photo: string, selection: PhotoSelection | null): Op {
  return { op: 'set_photo_selection', photo, selection };
}

/** Set the effects and detail of the current version of a photo, whole, or take them away (`null`): effects of no group are none. */
export function setPhotoEffects(photo: string, effects: PhotoEffects | null): Op {
  return { op: 'set_photo_effects', photo, effects };
}

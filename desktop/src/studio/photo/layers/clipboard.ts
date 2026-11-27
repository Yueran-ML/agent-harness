/**
 * The layers copied on the Photo page, to be pasted into another photo of the project (spec of 2026-11-27 §5.7): kept for each engine
 * that the page reaches, while the page is left, as the settings copied are (`photo/settings.ts`), with the session that they are of,
 * the photo that they were copied from, the still that its version started from and the size of that still's picture, which tells
 * whether their masks and liquify fields go into another photo. Copy Merged of the Select menu puts its layer here too
 * (`keepMergedLayer`). A layer names its pixels by the hashes of the project's pixel store, so the layers of one engine's session
 * are pasted only within it.
 */
import { useCallback, useSyncExternalStore } from 'react';
import type { Media, Photo, PhotoLayer } from '../../engine';
import { pictureOf } from '../library';
import { gradeIndex, isGradeLayer, layersOf, pictureSize, type CopiedLayer } from './layers';

/** What Copy kept: the layers, from the bottom up, and where they came from. */
export interface CopiedLayers {
  /** The photo that they were copied from, and the still that its version started from. */
  from: string;
  media: string;
  /** The size of that still's picture, as its pixels are stored; none where it was not known. */
  size: { width: number; height: number } | null;
  layers: CopiedLayer[];
  session: number;
}

/** The layers copied last, for each engine the page reaches; and what is told when they change. */
const clipboards = new WeakMap<object, CopiedLayers>();
const listeners = new WeakMap<object, Set<() => void>>();

/** The layers copied last of the engine of `bridge`, where they are of `session`. */
export function copiedLayersOf(bridge: object, session: number): CopiedLayers | null {
  const copied = clipboards.get(bridge);
  return copied !== undefined && copied.session === session ? copied : null;
}

/** Keep the layers copied, in place of those before, and tell whoever listens. */
export function keepCopiedLayers(bridge: object, copied: CopiedLayers): void {
  clipboards.set(bridge, copied);
  for (const listener of [...(listeners.get(bridge) ?? [])]) listener();
}

/** Be told whenever the layers copied of the engine of `bridge` change; what this gives back stops it. */
export function subscribeCopiedLayers(bridge: object, listener: () => void): () => void {
  const held = listeners.get(bridge) ?? new Set<() => void>();
  listeners.set(bridge, held);
  held.add(listener);
  return () => { held.delete(listener); };
}

/** The layers copied last of the engine of `bridge` and of `session`, as they change. */
export function useCopiedLayers(bridge: object, session: number): CopiedLayers | null {
  const subscribe = useCallback((listener: () => void) => subscribeCopiedLayers(bridge, listener), [bridge]);
  const read = () => copiedLayersOf(bridge, session);
  return useSyncExternalStore(subscribe, read, read);
}

/**
 * The layers `ids` of the current version of `photo` as they are copied (every layer but the grade layer where `ids` is null), each
 * with whether it lies above the grade layer; `picture` is the still that the version starts from. None where nothing is copied.
 */
export function layersCopied(photo: Photo, picture: Media | undefined, ids: readonly string[] | null, session: number): CopiedLayers | null {
  const layers = layersOf(photo);
  const grade = gradeIndex(layers);
  const picked = layers
    .map((layer, at): CopiedLayer => ({ layer, above: grade >= 0 && at > grade }))
    .filter(({ layer }) => !isGradeLayer(layer) && (ids === null || ids.includes(layer.id)));
  if (picked.length === 0) return null;
  return { from: photo.id, media: picture?.id ?? pictureOf(photo), size: pictureSize(picture), layers: picked, session };
}

/**
 * Keep a layer that is in no stack yet as the layer copied: Copy Merged (`photo.selection.copy {merged: true}`), a pixel layer of
 * what the layers below the grade layer make, which a paste puts where a pixel layer goes.
 */
export function keepMergedLayer(bridge: object, session: number, photo: Photo, picture: Media | undefined, layer: PhotoLayer): void {
  keepCopiedLayers(bridge, {
    from: photo.id, media: picture?.id ?? pictureOf(photo), size: pictureSize(picture), layers: [{ layer, above: false }], session,
  });
}

/**
 * Whether the layers copied are of a picture of the size of the one that `picture` is (the still that the version pasted into starts
 * from): then their masks and liquify fields go into it as they are.
 */
export function samePicture(copied: CopiedLayers, picture: Media | undefined): boolean {
  if (picture !== undefined && picture.id === copied.media) return true;
  const size = pictureSize(picture);
  return size !== null && copied.size !== null && size.width === copied.size.width && size.height === copied.size.height;
}

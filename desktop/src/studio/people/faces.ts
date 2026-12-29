/**
 * The pictures of faces that the People Management window shows (spec of the video AI round, §13.2: `people.face {media, frame,
 * rect, size?}`, a square about the face of the picture as the job read it): asked of the engine a few at a time, the one wanted
 * last first, kept while the window is open, and let go of where the engine could not make one. The faces never leave the
 * project's folder (research Q5): a picture is kept in this window's memory alone.
 */
import { useEffect, useState } from 'react';
import type { EngineBridge } from '../../bridge';
import { callEngine } from '../engine';
import type { ShareRect } from '../videoAiEngine';

/** The side of the square of a face, in pixels, as the window asks it (the engine's own size, at most 256). */
export const FACE_SIZE = 96;

/** How many faces the window asks of the engine at once: the others wait. */
const AT_ONCE = 4;

/** How many pictures of faces the window keeps: past them, the first kept is let go. */
const KEPT = 256;

/** A face to show: its media, its source frame and its box in shares of the upright picture. */
export interface FaceShown { media: string; frame: number; rect: ShareRect }

/** What names a picture of a face: its media, its frame, its box and its size. */
export function faceImageKey(face: FaceShown, size: number): string {
  return `${face.media}/${face.frame}/${face.rect.join(',')}/${size}`;
}

/** The pictures of the faces of one window, of one session of the engine. */
export class FaceCache {
  private readonly images = new Map<string, Promise<string>>();
  private readonly waiting: { key: string; send: () => void; reject: (error: Error) => void }[] = [];
  private readonly users = new Map<string, number>();

  watch(face: FaceShown, size: number): () => void {
    const key = faceImageKey(face, size);
    this.users.set(key, (this.users.get(key) ?? 0) + 1);
    return () => {
      const left = (this.users.get(key) ?? 1) - 1;
      if (left) { this.users.set(key, left); return; }
      this.users.delete(key);
      const index = this.waiting.findIndex(item => item.key === key);
      if (index < 0) return;
      this.images.delete(key);
      this.waiting.splice(index, 1)[0].reject(new Error('Face left the visible area'));
    };
  }
  private asking = 0;

  constructor(private readonly bridge: Pick<EngineBridge, 'call'>, private readonly session: number) {}

  /** The picture of a face as a `data:` address of a PNG, asked once of the engine. */
  get(face: FaceShown, size = FACE_SIZE): Promise<string> {
    const key = faceImageKey(face, size);
    const kept = this.images.get(key);
    if (kept !== undefined) return kept;
    const image = new Promise<string>((resolve, reject) => {
      this.waiting.push({ key, reject, send: () => {
        callEngine(this.bridge, 'people.face', { media: face.media, frame: face.frame, rect: [...face.rect], size }, { expectedSession: this.session })
          .then(answer => `data:image/png;base64,${answer.png}`)
          .then(resolve, reject)
          .finally(() => { this.asking -= 1; this.next(); });
      } });
    });
    this.images.set(key, image);
    image.catch(() => { if (this.images.get(key) === image) this.images.delete(key); });
    if (this.images.size > KEPT) {
      const first = this.images.keys().next();
      if (first.done !== true) this.images.delete(first.value);
    }
    this.next();
    return image;
  }

  /** Ask the faces that wait, the one wanted last first, while fewer than `AT_ONCE` are being asked. */
  private next(): void {
    while (this.asking < AT_ONCE && this.waiting.length > 0) {
      const send = this.waiting.shift()?.send;
      if (send === undefined) return;
      this.asking += 1;
      send();
    }
  }
}

/** The picture of a face for a part of the window: none while it is asked, or where it could not be made (then `failed`). */
export function useFace(cache: FaceCache | null, face: FaceShown | null, size = FACE_SIZE): { image: string | null; failed: boolean } {
  const [shown, setShown] = useState<{ key: string; image: string | null; failed: boolean }>({ key: '', image: null, failed: false });
  const key = face === null ? '' : faceImageKey(face, size);
  useEffect(() => {
    if (cache === null || face === null) return undefined;
    let gone = false;
    const release = cache.watch(face, size);
    cache.get(face, size).then(
      (image) => { if (!gone) setShown({ key, image, failed: false }); },
      () => { if (!gone) setShown({ key, image: null, failed: true }); },
    );
    return () => { gone = true; release(); };
    // The face is named by its key: a new object of the same face asks nothing again.
  }, [cache, key, size]);
  return shown.key === key ? { image: shown.image, failed: shown.failed } : { image: null, failed: false };
}

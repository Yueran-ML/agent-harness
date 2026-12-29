import { useEffect, useRef, useState } from 'react';
import { Image as ImageIcon } from 'lucide-react';
import type { EngineBridge } from '../../bridge';
import { callEngine, type Media, type Photo } from '../engine';
import { lookKey, pictureOf } from './library';

/**
 * A picture to show: what it is of (a photo, or media), what tells it from another picture of the same (the look of a photo: it
 * is asked for again when that changes, the one before shown meanwhile), and how it is had, as a URL of an image.
 */
export interface PictureRequest { of: string; key: string; load: () => Promise<string> }

/**
 * The pictures of stills at one height, as the engine draws the frame of media (`media.thumbnail`: upright, 8 bits, 1 to 270
 * pixels high): what a photo shows where the engine cannot draw it. Kept for a session, at most `MOST_KEPT`, the first asked for
 * going first.
 */
export class StillPictures {
  static readonly MOST_KEPT = 128;
  private readonly images = new Map<string, Promise<string>>();
  constructor(private readonly bridge: Pick<EngineBridge, 'call'>, private readonly height: number) {}
  picture(media: string): Promise<string> {
    const kept = this.images.get(media);
    if (kept) return kept;
    const image = callEngine(this.bridge, 'media.thumbnail', { media, height: this.height }).then(result => `data:image/png;base64,${result.png}`);
    this.images.set(media, image);
    // One that failed is asked for again the next time.
    void image.catch(() => { if (this.images.get(media) === image) this.images.delete(media); });
    if (this.images.size > StillPictures.MOST_KEPT) this.images.delete(this.images.keys().next().value!);
    return image;
  }
}

/** A photo asked for, and what its asking is waiting for. */
interface Asked { photo: string; resolve: (src: string) => void; reject: (failure: unknown) => void }

/**
 * The thumbnails of photos at one height as the engine draws them (`photo.thumbnail`): graded and framed by their current
 * versions, as the videostrip and the LightBox show them. The photos asked for at one moment are asked for together, 64 at a
 * time. Each is kept by its look (`lookKey`), so that a change of its grade, its frame, its version or the facts of its still asks
 * for it again, and the project's colour management (`colour`) is part of each key; one that the engine cannot draw shows the
 * still that it starts from (`fallback`), and is asked for again the next time. Kept for a session, at most `MOST_KEPT`.
 */
export class PhotoThumbnails {
  static readonly MOST_KEPT = 512;
  static readonly MOST_ASKED = 64;
  private readonly kept = new Map<string, Promise<string>>();
  private waiting: Asked[] = [];
  private scheduled = false;
  constructor(
    private readonly bridge: Pick<EngineBridge, 'call'>, private readonly height: number,
    private readonly fallback: (media: string) => Promise<string>,
    private readonly colour = '',
  ) {}

  /** What a picture of a photo is kept by: its look, the facts of the still that it shows (`picture`), and the colour management. */
  keyOf(photo: Photo, picture?: Media): string {
    return lookKey(photo, picture, this.colour);
  }

  /** The picture of a photo as its look is now. */
  picture(photo: Photo, still?: Media): Promise<string> {
    const key = this.keyOf(photo, still);
    const kept = this.kept.get(key);
    if (kept) return kept;
    const drawn = new Promise<string>((resolve, reject) => {
      this.waiting.push({ photo: photo.id, resolve, reject });
      this.schedule();
    });
    // One that the engine could not draw is asked for again the next time, its file's still shown meanwhile.
    const picture: Promise<string> = drawn.catch(() => {
      if (this.kept.get(key) === picture) this.kept.delete(key);
      return this.fallback(pictureOf(photo));
    });
    this.kept.set(key, picture);
    void picture.catch(() => { if (this.kept.get(key) === picture) this.kept.delete(key); });
    if (this.kept.size > PhotoThumbnails.MOST_KEPT) this.kept.delete(this.kept.keys().next().value!);
    return picture;
  }

  /** What a card asks for: the picture of a photo, asked for again as its look or its still changes. */
  request(photo: Photo, still?: Media): PictureRequest {
    return { of: photo.id, key: this.keyOf(photo, still), load: () => this.picture(photo, still) };
  }

  private schedule(): void {
    if (this.scheduled) return;
    this.scheduled = true;
    queueMicrotask(() => {
      this.scheduled = false;
      const all = this.waiting;
      this.waiting = [];
      for (let at = 0; at < all.length; at += PhotoThumbnails.MOST_ASKED) this.ask(all.slice(at, at + PhotoThumbnails.MOST_ASKED));
    });
  }

  private ask(batch: readonly Asked[]): void {
    const photos = [...new Set(batch.map(each => each.photo))];
    callEngine(this.bridge, 'photo.thumbnail', { photos, height: this.height }).then((answer) => {
      const drawn = new Map(answer.thumbnails.map(each => [each.photo, each]));
      for (const each of batch) {
        const thumbnail = drawn.get(each.photo);
        if (thumbnail !== undefined && 'png' in thumbnail) each.resolve(`data:image/png;base64,${thumbnail.png}`);
        else each.reject(new Error(thumbnail !== undefined && 'error' in thumbnail ? thumbnail.error.message : `no thumbnail of ${each.photo}`));
      }
    }, (failure: unknown) => { for (const each of batch) each.reject(failure); });
  }
}

/**
 * A picture, asked for once it comes into view; an icon until it comes, and where it cannot be had. As the look of what it is of
 * changes, the picture before stays until the new one comes.
 */
export function PhotoPicture({ request, alt = '', className = 'photo-picture', iconSize = 20 }: {
  request: PictureRequest | null; alt?: string; className?: string; iconSize?: number;
}) {
  const box = useRef<HTMLSpanElement>(null);
  const [picture, setPicture] = useState<{ of: string; key: string; src: string } | null>(null);
  const [failed, setFailed] = useState(false);
  const latest = useRef(request);
  latest.current = request;
  const key = request?.key ?? null;
  useEffect(() => {
    setFailed(false);
    const asked = latest.current;
    if (key === null || asked === null) return undefined;
    let ended = false;
    let fetched = false;
    const fetch = () => {
      if (fetched || ended) return;
      fetched = true;
      void asked.load().then(src => { if (!ended) setPicture({ of: asked.of, key: asked.key, src }); }, () => { if (!ended) setFailed(true); });
    };
    const observer = typeof IntersectionObserver === 'function' ? new IntersectionObserver((entries) => {
      if (entries.some(entry => entry.isIntersecting)) { fetch(); observer?.disconnect(); }
    }) : null;
    if (observer && box.current) observer.observe(box.current);
    else fetch();
    return () => { ended = true; observer?.disconnect(); };
  }, [key]);
  const shown = picture !== null && request !== null && picture.of === request.of ? picture : null;
  return <span ref={box} className={className} data-failed={failed || undefined} data-fresh={shown !== null && shown.key === key ? '' : undefined}>
    {shown ? <img src={shown.src} alt={alt} draggable={false} /> : <ImageIcon size={iconSize} aria-hidden="true" />}
  </span>;
}

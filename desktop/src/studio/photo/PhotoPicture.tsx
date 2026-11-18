import { useEffect, useRef, useState } from 'react';
import { Image as ImageIcon } from 'lucide-react';
import type { EngineBridge } from '../../bridge';
import { callEngine } from '../engine';
import type { Thumbnails } from '../media/Thumbnails';

/** Where the pictures of photos come from: the picture of the still of media, as a URL of an image. */
export interface PictureSource { picture(media: string): Promise<string> }

/**
 * The pictures of stills at one height, as the engine draws the frame of media (`media.thumbnail`: upright, 8 bits, 1 to 270
 * pixels high). The engine does not draw photos yet (P3: `photo_not_drawn`), so the page shows these, as they are kept in the
 * media pool, for the LightBox and the viewer. Kept for a session, at most `MOST_KEPT`, the first asked for going first.
 */
export class StillPictures implements PictureSource {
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

/** The thumbnails of the media pool (90 pixels high), shared with the list of stills, as a source of pictures. */
export function thumbnailSource(thumbnails: Thumbnails): PictureSource {
  return { picture: media => thumbnails.at(media, 0) };
}

/**
 * The picture of the still that a photo is of, asked for once it comes into view; an icon until it comes, and where it cannot
 * be read.
 */
export function PhotoPicture({ media, source, alt = '', className = 'photo-picture', iconSize = 20 }: {
  media: string | null; source: PictureSource; alt?: string; className?: string; iconSize?: number;
}) {
  const box = useRef<HTMLSpanElement>(null);
  const [picture, setPicture] = useState<{ media: string; src: string } | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    setFailed(false);
    if (media === null) return undefined;
    let ended = false;
    let asked = false;
    const fetch = () => {
      if (asked || ended) return;
      asked = true;
      void source.picture(media).then(src => { if (!ended) setPicture({ media, src }); }, () => { if (!ended) setFailed(true); });
    };
    const observer = typeof IntersectionObserver === 'function' ? new IntersectionObserver((entries) => {
      if (entries.some(entry => entry.isIntersecting)) { fetch(); observer?.disconnect(); }
    }) : null;
    if (observer && box.current) observer.observe(box.current);
    else fetch();
    return () => { ended = true; observer?.disconnect(); };
  }, [source, media]);
  const shown = picture !== null && picture.media === media ? picture.src : null;
  return <span ref={box} className={className} data-failed={failed || undefined}>
    {shown ? <img src={shown} alt={alt} draggable={false} /> : <ImageIcon size={iconSize} aria-hidden="true" />}
  </span>;
}

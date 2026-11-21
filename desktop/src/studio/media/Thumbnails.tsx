import { useEffect, useRef, useState } from 'react';
import { Film } from 'lucide-react';
import type { EngineBridge } from '../../bridge';
import { useWords } from '../../app/locale';
import { callEngine, type Media } from '../engine';
import { framesOf, rateOf } from '../timecode';

/** How the facts of media store and turn its picture: one read again (`media.refresh`) is asked for again. */
const pictureOf = (media: Media): string => {
  const video = media.facts.video;
  return video ? `${video.width}x${video.height}/${video.rotation}${video.mirror ? 'm' : ''}${video.still ? 's' : ''}` : '';
};

/** How many pictures the rows of a list ask of the engine at once: the others wait, and those that are let go while they wait are never asked. */
const AT_ONCE = 4;

/** A picture that a row asked for (`Thumbnails.want`), and how the row lets it go when it is drawn no more. */
export interface Wanted { image: Promise<string>; release: () => void }

interface Waiting { askers: number; send: () => void; image: Promise<string> }
const nothing = () => {};

/** Cache is scoped to one project session. Bound it so a long browsing session does not keep every image. */
export class Thumbnails {
  private readonly images = new Map<string, Promise<string>>();
  // The pictures wanted and not yet asked of the engine, in the order that they were wanted in.
  private readonly waiting = new Map<string, Waiting>();
  private asking = 0;
  constructor(private readonly bridge: Pick<EngineBridge, 'call'>) {}
  /**
   * The picture of media for a row of a list that draws only the rows that can be seen. The engine reads one picture
   * for each call and has no way to take a call back, so the waiting is done here: at most `AT_ONCE` are asked at a
   * time, the one wanted last first (what was scrolled to last is what is looked at), and a picture whose every row
   * let it go before it was asked is not asked at all. One that is being read is read to its end, and is kept.
   */
  want(media: Media): Wanted {
    const frame = media.mark_in ? framesOf(media.mark_in, rateOf(media)) : 0;
    const picture = pictureOf(media);
    const key = `${media.id}/${frame}/${picture}`;
    const kept = this.images.get(key);
    if (kept) return { image: kept, release: nothing };
    let entry = this.waiting.get(key);
    if (!entry) {
      let send = nothing;
      const image = new Promise<string>((resolve, reject) => { send = () => { this.at(media.id, frame, picture).then(resolve, reject); }; });
      entry = { askers: 0, send, image };
      this.waiting.set(key, entry);
    }
    const mine = entry;
    mine.askers += 1;
    let released = false;
    this.next();
    return {
      image: mine.image,
      release: () => {
        if (released) return;
        released = true;
        mine.askers -= 1;
        if (mine.askers === 0 && this.waiting.get(key) === mine) this.waiting.delete(key);
      },
    };
  }
  private next(): void {
    while (this.asking < AT_ONCE && this.waiting.size > 0) {
      const key = [...this.waiting.keys()].at(-1)!;
      const entry = this.waiting.get(key)!;
      this.waiting.delete(key);
      this.asking += 1;
      const answered = () => { this.asking -= 1; this.next(); };
      entry.image.then(answered, answered);
      entry.send();
    }
  }
  get(media: Media): Promise<string> {
    return this.at(media.id, media.mark_in ? framesOf(media.mark_in, rateOf(media)) : 0, pictureOf(media));
  }
  /** The picture of a frame of media, counted at the media's own rate, as its facts store it (`picture`). */
  at(media: string, frame: number, picture = ''): Promise<string> {
    const key = `${media}/${frame}/${picture}`;
    const existing = this.images.get(key);
    if (existing) return existing;
    const image = callEngine(this.bridge, 'media.thumbnail', { media, frame, height: 90 })
      .then(result => `data:image/png;base64,${result.png}`);
    this.images.set(key, image);
    void image.catch(() => { if (this.images.get(key) === image) this.images.delete(key); });
    if (this.images.size > 256) this.images.delete(this.images.keys().next().value!);
    return image;
  }
}

export function Thumbnail({ media, cache }: { media: Media; cache: Thumbnails }) {
  const words = useWords();
  const box = useRef<HTMLSpanElement>(null);
  const [picture, setPicture] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let ended = false;
    // What it asked for, to let go when it is drawn no more: a row that leaves the list before its picture was asked of the engine costs nothing.
    const asked: { wanted: Wanted | null } = { wanted: null };
    setPicture(null);
    setFailed(false);
    const fetch = () => {
      if (asked.wanted || ended) return;
      asked.wanted = cache.want(media);
      void asked.wanted.image.then(image => { if (!ended) setPicture(image); }, () => { if (!ended) setFailed(true); });
    };
    const observer = typeof IntersectionObserver === 'function' ? new IntersectionObserver(entries => {
      if (entries.some(entry => entry.isIntersecting)) { fetch(); observer?.disconnect(); }
    }) : null;
    if (observer && box.current) observer.observe(box.current);
    else fetch();
    return () => { ended = true; observer?.disconnect(); asked.wanted?.release(); };
  }, [cache, media.id, media.mark_in?.ticks, media.mark_in?.scale, pictureOf(media)]);
  return <span ref={box} className="pool-thumbnail" title={failed ? words.hint.studio.thumbnailFailed : undefined}>
    {picture ? <img src={picture} alt="" draggable={false} /> : <Film size={24} aria-hidden="true" />}
  </span>;
}

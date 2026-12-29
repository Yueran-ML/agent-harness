/**
 * What the EXIF of the file of a still says, as the File tab of the Photo page shows it: read by the engine when it is asked for
 * (`media.metadata`), and kept for the session, so that going along the videostrip asks once for each file.
 */
import { useEffect, useState } from 'react';
import type { EngineBridge } from '../../bridge';
import { callEngine, type MediaMetadata } from '../engine';

/** The metadata of the files of a session, each asked for once; one that could not be read is asked for again next time. */
export class MetadataReader {
  static readonly MOST_KEPT = 512;
  private readonly read = new Map<string, Promise<MediaMetadata>>();
  constructor(private readonly bridge: Pick<EngineBridge, 'call'>) {}
  of(media: string): Promise<MediaMetadata> {
    const kept = this.read.get(media);
    if (kept) return kept;
    const asked = callEngine(this.bridge, 'media.metadata', { id: media });
    this.read.set(media, asked);
    void asked.catch(() => { if (this.read.get(media) === asked) this.read.delete(media); });
    if (this.read.size > MetadataReader.MOST_KEPT) this.read.delete(this.read.keys().next().value!);
    return asked;
  }
}

/** What is known of the metadata of a file: nothing asked, being read, what it says, or that it could not be read. */
export type MetadataState =
  | { state: 'none' }
  | { state: 'reading' }
  | { state: 'read'; metadata: MediaMetadata }
  | { state: 'failed' };

/** The metadata of the file of `media` (none where it is null), as it comes. */
export function useMetadata(reader: MetadataReader, media: string | null): MetadataState {
  const [known, setKnown] = useState<{ media: string; state: MetadataState } | null>(null);
  useEffect(() => {
    if (media === null) return undefined;
    let ended = false;
    setKnown({ media, state: { state: 'reading' } });
    reader.of(media).then(
      (metadata) => { if (!ended) setKnown({ media, state: { state: 'read', metadata } }); },
      () => { if (!ended) setKnown({ media, state: { state: 'failed' } }); },
    );
    return () => { ended = true; };
  }, [reader, media]);
  if (media === null) return { state: 'none' };
  return known !== null && known.media === media ? known.state : { state: 'reading' };
}

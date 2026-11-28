import { Thumbnail, type Thumbnails } from '../media/Thumbnails';
import type { Media } from '../engine';
import type { TranscriptWords } from './words';

/**
 * The Clips panel of the window (p. 850): a thumbnail of each clip chosen to see the transcription of, the one shown outlined; a
 * click loads its transcript. While Search is open, each says how many matches it holds, as Search looks across all of them. A clip
 * that is not transcribed says so. The window shows it only where more than one clip was chosen.
 */
export function ClipsPanel({ media, shown, thumbnails, counts, transcribed, text, onShow }: {
  media: readonly Media[];
  shown: string | null;
  thumbnails: Thumbnails;
  /** How many matches each clip holds, while a search is open; null otherwise. */
  counts: ReadonlyMap<string, number> | null;
  transcribed: (media: Media) => boolean;
  text: TranscriptWords;
  onShow: (media: string) => void;
}) {
  return <nav className="transcript-clips" aria-label={text.labels.Clips} data-test="transcript-clips">
    {media.map(each => <button key={each.id} type="button" className="transcript-clip" aria-pressed={each.id === shown} title={each.name}
      data-media={each.id} data-test="transcript-clip" onClick={() => onShow(each.id)}>
      <Thumbnail media={each} cache={thumbnails} />
      <span className="transcript-clip-name">{each.name}</span>
      {counts !== null && <span className="caption transcript-clip-count" title={text.labels.Matches} data-test="transcript-clip-count">{counts.get(each.id) ?? 0}</span>}
      {!transcribed(each) && <span className="caption transcript-clip-pending" data-test="transcript-clip-pending">{text.labels['Not transcribed']}</span>}
    </button>)}
  </nav>;
}

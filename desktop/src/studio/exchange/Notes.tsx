import { LocalNote } from './LocalNote';
import { NOTE_KINDS } from '../../messages/exchange';
import { groupedNotes, placeOf, type ExchangeNote } from './exchange';
import { useExchangeText } from './words';

/**
 * What was not carried, by its kind: under each kind, where each thing is (the timeline, a
 * track, something on a track, media) and why it was not carried, which the engine says in
 * English. The kinds are in the order that the engine first told each in, and can be folded.
 *
 * Args:
 *   title: What the list is of.
 *   notes: The notes of an export or of an import.
 *   nameOf: The name that something on a track is shown by, where the page knows it: a clip
 *     of the project by its id. The id is shown beside it, since the reasons name ids.
 */
export function NoteList({ title, notes, nameOf, test }: {
  title: string; notes: readonly ExchangeNote[]; nameOf?: (item: string) => string | null; test: string;
}) {
  const t = useExchangeText();
  if (notes.length === 0) return null;
  return <section className="exchange-notes" aria-label={title} data-test={test}>
    <h3 className="overline">{title}<span className="caption exchange-count">{notes.length}</span></h3>
    {groupedNotes(notes).map(group => <details key={group.kind} className="exchange-group" open data-kind={group.kind}>
      <summary>{t(NOTE_KINDS[group.kind] ?? 'Other')}<span className="caption exchange-count">{group.notes.length}</span></summary>
      <ul>
        {group.notes.map((note, at) => {
          const place = placeOf(note.place);
          const name = place.item === undefined ? null : nameOf?.(place.item) ?? null;
          return <li key={at}>
            <span className="exchange-place mono">
              {place.media !== undefined ? `${t('Media')} ${place.media}`
                : place.track === undefined ? t('Whole timeline')
                  : place.item === undefined ? `${t('Track')} ${place.track}` : `${place.track} · ${place.item}`}
              {name !== null && <span className="exchange-name">{name}</span>}
            </span>
            <div className="exchange-reason"><LocalNote reason={note.reason} code={note.code} /></div>
          </li>;
        })}
      </ul>
    </details>)}
  </section>;
}

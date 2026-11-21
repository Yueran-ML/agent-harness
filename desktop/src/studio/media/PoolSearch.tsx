import { useEffect, useRef } from 'react';
import { ArrowDown, ArrowUp, X } from 'lucide-react';
import { COLUMNS, KIND_WORDS, MEDIA_KINDS, type ColumnId, type MediaKind } from './columns';
import { usePoolText } from './poolWords';
import type { SearchField, SearchScope, Sort } from './search';

/**
 * The search of the media pool, as the Media Pool of DaVinci Resolve has it under its magnifying glass (Reference Manual
 * 20, pp. 401–402): a field that hides, as it is typed in, the media that do not match; where it looks, in the bin
 * selected or in all bins; and what it looks at, all the columns or one. Beside them, the kind of media shown and what
 * the pool is sorted by (the Sort Order of the Thumbnail view, p. 395; the List view sorts by the heads of its columns
 * as well). Escape leaves it. The number of matches is said while anything is asked.
 */
export function PoolSearch({ typed, onType, onLeave, scope, onScope, field, onField, kind, onKind, sort, onSort, matches }: {
  typed: string; onType: (text: string) => void; onLeave: () => void;
  scope: SearchScope; onScope: (scope: SearchScope) => void;
  field: SearchField; onField: (field: SearchField) => void;
  kind: MediaKind | 'all'; onKind: (kind: MediaKind | 'all') => void;
  sort: Sort | null; onSort: (sort: Sort | null) => void;
  /** How many media match, of how many that are looked through; null while nothing is asked. */
  matches: { found: number; of: number } | null;
}) {
  const text = usePoolText();
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => { input.current?.focus(); }, []);
  return <div className="pool-search" role="search" aria-label={text('Search')} data-test="pool-search">
    <div className="pool-search-line">
      <input ref={input} type="text" className="field pool-search-field" aria-label={text('Search media')} placeholder={text('Search media')}
        value={typed} spellCheck={false} autoComplete="off" data-test="pool-search-field"
        onChange={event => onType(event.target.value)}
        onKeyDown={(event) => {
          // The keys typed here are the field's: the pool and the page take none of them.
          event.stopPropagation();
          if (event.key !== 'Escape' || event.nativeEvent.isComposing || event.keyCode === 229) return;
          event.preventDefault();
          onLeave();
        }} />
      {typed !== '' && <button type="button" className="icon-btn" aria-label={text('Clear search')} title={text('Clear search')} data-test="pool-search-clear"
        onClick={() => { onType(''); input.current?.focus(); }}><X size={14} /></button>}
      {matches && <span className="caption pool-matches" role="status" aria-label={text('Matches')} data-test="pool-matches">{matches.found} / {matches.of}</span>}
    </div>
    <div className="pool-search-line">
      <select className="pool-search-select" aria-label={text('Search in')} title={text('Search in')} value={scope} onChange={event => onScope(event.target.value as SearchScope)}>
        <option value="bin">{text('Selected Bin')}</option>
        <option value="all">{text('All Bins')}</option>
      </select>
      <select className="pool-search-select" aria-label={text('Filter by')} title={text('Filter by')} value={field} onChange={event => onField(event.target.value as SearchField)}>
        <option value="all">{text('All Fields')}</option>
        {COLUMNS.map(column => <option key={column.id} value={column.id}>{text(column.head)}</option>)}
      </select>
      <select className="pool-search-select" aria-label={text('Media type')} title={text('Media type')} value={kind} onChange={event => onKind(event.target.value as MediaKind | 'all')}>
        <option value="all">{text('All types')}</option>
        {MEDIA_KINDS.map(each => <option key={each} value={each}>{text(KIND_WORDS[each])}</option>)}
      </select>
      <select className="pool-search-select" aria-label={text('Sort by')} title={text('Sort by')} value={sort?.by ?? ''}
        onChange={event => onSort(event.target.value === '' ? null : { by: event.target.value as ColumnId, descending: sort?.descending ?? false })}>
        <option value="">{text('Project order')}</option>
        {COLUMNS.map(column => <option key={column.id} value={column.id}>{text(column.head)}</option>)}
      </select>
      <button type="button" className="icon-btn" disabled={sort === null} aria-label={text(sort?.descending ? 'Descending' : 'Ascending')}
        title={text(sort?.descending ? 'Descending' : 'Ascending')} data-test="pool-sort-way"
        onClick={() => { if (sort) onSort({ by: sort.by, descending: !sort.descending }); }}>
        {sort?.descending ? <ArrowDown size={14} /> : <ArrowUp size={14} />}
      </button>
    </div>
  </div>;
}

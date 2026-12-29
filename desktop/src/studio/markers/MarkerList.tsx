import { memo, useContext, useRef, useLayoutEffect, useEffect, useMemo, useState, type CSSProperties } from 'react';
import { Trash2, X } from 'lucide-react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import { LONGEST_MARKER_NAME, LONGEST_MARKER_NOTE, MARKER_COLORS, type MarkerColor, type Media, type Op, type Timeline } from '../engine';
import { useHeld } from '../inspector/fields';
import { useCommit } from '../inspector/useCommit';
import { clipName, clockOf, durationCode, timecode } from '../timecode';
import { clipOf, colorName, MARKER_HEX, markerOps, shownMarkers, type ShownMarker } from '../timeline/markers';
import { useMarkerText } from '../timeline/markerWords';
import { NestedTimelines, nestedName } from '../timeline/nested';
import { listed, sortedBy, WHOLE_LIST, type ListView, type MarkerSort } from './list';
import { useExchange } from '../exchange/ExchangeDialogs';
import { useExchangeText } from '../exchange/words';
import './markerList.css';

/** The columns that the list is sorted by, in their order, each named by its head. */
const COLUMNS = [
  { sort: 'color', label: 'Color' }, { sort: 'time', label: 'Timecode' }, { sort: 'duration', label: 'Duration' },
  { sort: 'name', label: 'Name' }, { sort: 'note', label: 'Notes' }, { sort: 'clip', label: 'Clip' },
] as const satisfies readonly { sort: MarkerSort; label: string }[];

/** A line of a row that is written in place: sent when Enter is pressed or the line is left, put back by Escape. */
function Cell({ value, label, longest, onCommit }: { value: string; label: string; longest: number; onCommit: (text: string) => void }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [held, hold] = useHeld(value);
  const send = () => {
    if (draft === null) return;
    const text = draft;
    setDraft(null);
    if (text === value) return;
    hold(text);
    onCommit(text);
  };
  return <input className="field marker-list-cell" aria-label={label} value={draft ?? held?.value ?? value} maxLength={longest} autoComplete="off" spellCheck={false}
    onChange={event => setDraft(event.target.value)} onBlur={send}
    onKeyDown={(event) => {
      if (event.nativeEvent.isComposing) return;
      if (event.key === 'Enter') { event.preventDefault(); send(); }
      else if (event.key === 'Escape' && draft !== null) { event.preventDefault(); event.stopPropagation(); setDraft(null); }
    }} />;
}

/**
 * The list of markers of the Edit page, as DaVinci Resolve's Markers index (Reference Manual 20,
 * p. 871): the markers of the timeline shown and, where they are asked for, those of its clips
 * that their clips show, each with its colour, where it is, how long it lasts, its name, its
 * notes and the clip that it is of. The head of a column sorts by it, and again the other way
 * round; the list is narrowed to one colour and to what holds a text. A press on the timecode
 * of a marker takes the playhead there; its name and its notes are written in place; it is taken
 * away by the button at its end. The markers that are ticked are taken away, or given a colour,
 * together, as one step to undo.
 *
 * The markers are exported as lists (p. 878), where the shell exchanges timelines: as CSV, those of the timeline and of its clips,
 * and as an EDL of markers, those of the timeline, as DaVinci Resolve reads one. Both are of the whole timeline, however the list
 * is narrowed, and are written where Save As says.
 *
 * Every change is an edit of the timeline, worked out from the timeline as the engine has it and
 * sent with its revision, as the inspector sends its own; what the engine refuses is said above
 * the list.
 */
function MarkerTable({ bridge, session, revision, timeline, media, onSeek }: {
  bridge: Pick<EngineBridge, 'call'>; session: number; revision: number; timeline: Timeline | null; media: readonly Media[];
  onSeek: (frame: number, scrubbing: boolean) => void;
}) {
  const words = useWords();
  const t = useMarkerText();
  const exchange = useExchange();
  const exchangeText = useExchangeText();
  const { commit, refusal, setRefusal } = useCommit({ bridge, revision, session, timeline });
  const [view, setView] = useState<ListView>(WHOLE_LIST);
  const [picked, setPicked] = useState<ReadonlySet<string>>(() => new Set());
  useEffect(() => { setPicked(new Set()); }, [session, timeline?.id]);
  const nested = useContext(NestedTimelines);
  /** The name that a clip is shown by: its own, that of its media or of the timeline that it is cut from, or what it is. */
  const nameOf = useMemo(() => {
    const names = new Map<string, string>();
    return (id: string) => {
      const known = names.get(id);
      if (known !== undefined) return known;
      const clip = timeline ? clipOf(timeline, id)?.clip : undefined;
      const name = !clip ? id : clipName(clip, media)
        ?? (clip.source.kind === 'media' ? clip.source.media : clip.source.kind === 'nested' ? nestedName(clip.source, nested)
          : clip.source.kind === 'title' ? clip.source.text : words.label.studio.timeline.color);
      names.set(id, name);
      return name;
    };
  }, [timeline, media, words, nested]);
  const rows = useMemo(() => (timeline ? listed(timeline, view, nameOf) : []), [timeline, view, nameOf]);
  const clock = useMemo(() => (timeline ? clockOf(timeline) : null), [timeline]);
  // Those ticked that are listed: one that the filter hides, or that is gone, is not acted on.
  const ticked = useMemo(() => rows.filter(row => picked.has(row.key)), [rows, picked]);
  const list = useRef<HTMLDivElement>(null);
  const [windowed, setWindowed] = useState({ first: 0, count: 60 });
  useLayoutEffect(() => {
    const area = list.current;
    if (!area) return;
    const measure = () => {
      const first = Math.max(0, Math.floor(area.scrollTop / 27) - 12);
      const count = Math.max(60, Math.ceil(area.clientHeight / 27) + 24);
      setWindowed(prev => first === prev.first && count === prev.count ? prev : { first, count });
    };
    const resize = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure);
    resize?.observe(area); area.addEventListener('scroll', measure); measure();
    return () => { area.removeEventListener('scroll', measure); resize?.disconnect(); };
  }, []);
  const first = Math.min(windowed.first, Math.max(0, rows.length - windowed.count));
  const last = Math.min(rows.length, first + windowed.count);
  const spacer = (count: number) => count > 0 && <tr aria-hidden="true"><td colSpan={8} style={{ height: count * 27, padding: 0, border: 0 }} /></tr>;
  /** Do something to markers, by their keys, as one transaction: to those that are still there when it is sent. */
  const send = (keys: readonly string[], make: (shown: ShownMarker, timeline: Timeline) => Op | null) => void commit(now => {
    const ops = shownMarkers(now).filter(each => keys.includes(each.key)).flatMap(each => make(each, now) ?? []);
    return ops.length > 0 ? ops : null;
  });
  const remove = (keys: readonly string[]) => send(keys, (each, now) => markerOps.remove(now.id, each.clip, each.marker.id));
  const recolor = (keys: readonly string[], color: MarkerColor) => send(keys, (each, now) => (each.marker.color === color ? null : markerOps.set(now.id, each.clip, each.marker.id, { color })));
  const tick = (key: string, on: boolean) => setPicked(old => { const next = new Set(old); if (on) next.add(key); else next.delete(key); return next; });
  const colors = MARKER_COLORS.map(each => <option key={each} value={each}>{t(colorName(each))}</option>);
  return <section className="marker-list" aria-label={t('Marker list')} data-test="marker-list">
    <header className="pool-head"><h2 className="overline">{t('Marker list')}</h2></header>
    <div className="marker-list-bar">
      <input type="search" className="field" aria-label={t('Search markers')} placeholder={t('Search markers')} value={view.query} autoComplete="off" spellCheck={false}
        onChange={event => setView(old => ({ ...old, query: event.target.value }))} data-test="marker-search" />
      <select className="field" aria-label={t('Filter by color')} value={view.color ?? ''} data-test="marker-filter"
        onChange={event => setView(old => ({ ...old, color: event.target.value === '' ? null : event.target.value as MarkerColor }))}>
        <option value="">{t('All colors')}</option>
        {colors}
      </select>
      <label className="marker-list-clips"><input type="checkbox" checked={view.clips} data-test="marker-clips"
        onChange={event => setView(old => ({ ...old, clips: event.target.checked }))} />{t('Show clip markers')}</label>
    </div>
    {exchange !== null && timeline !== null && <div className="marker-list-bar" role="group" aria-label={exchangeText('Export')} data-test="marker-export">
      <button type="button" className="btn btn-quiet" onClick={() => exchange.exportMarkers('marker_csv', timeline)} data-test="marker-export-csv">{exchangeText('Export markers as CSV')}…</button>
      <button type="button" className="btn btn-quiet" onClick={() => exchange.exportMarkers('marker_edl', timeline)} data-test="marker-export-edl">{exchangeText('Export markers as EDL')}…</button>
    </div>}
    {ticked.length > 0 && <div className="marker-list-bar" role="group" aria-label={t('Markers')} data-test="marker-chosen">
      <span className="caption">{words.label.studio.media.selected(ticked.length)}</span>
      <select className="field" aria-label={t('Color of selected markers')} value="" data-test="marker-recolor"
        onChange={event => { if (event.target.value !== '') recolor(ticked.map(row => row.key), event.target.value as MarkerColor); }}>
        <option value="">{t('Color of selected markers')}</option>
        {colors}
      </select>
      <button type="button" className="btn btn-quiet" onClick={() => remove(ticked.map(row => row.key))} data-test="marker-delete-chosen">{t('Delete selected markers')}</button>
    </div>}
    {refusal && <div className="inspector-problem" role="alert">
      <p>{refusal.text}</p>
      <button type="button" className="icon-btn" aria-label={words.label.close} onClick={() => setRefusal(null)}><X size={14} /></button>
    </div>}
    <div ref={list} className="marker-list-rows">
      {rows.length === 0 || clock === null ? <p className="caption marker-list-none">{t('No markers')}</p> : <table className="marker-list-table" aria-rowcount={rows.length + 1}>
        <thead><tr>
          <th scope="col"><input type="checkbox" aria-label={t('Select all markers')} checked={ticked.length === rows.length}
            onChange={event => setPicked(event.target.checked ? new Set(rows.map(row => row.key)) : new Set())} data-test="marker-all" /></th>
          {COLUMNS.map(column => <th key={column.sort} scope="col" aria-sort={view.sort !== column.sort ? 'none' : view.descending ? 'descending' : 'ascending'}>
            <button type="button" className="marker-list-sort" data-sort={column.sort}
              title={t(view.sort === column.sort && !view.descending ? 'Sort descending' : 'Sort ascending')}
              onClick={() => setView(old => sortedBy(old, column.sort))}>{t(column.label)}</button>
          </th>)}
          <th scope="col" aria-label={t('Remove Marker')} />
        </tr></thead>
        <tbody>
          {spacer(first)}
          {rows.slice(first, last).map((row, index) => {
            const code = timecode(row.from, clock);
            const color = t(colorName(row.marker.color));
            return <tr key={row.key} aria-rowindex={first + index + 2} style={{ height: 27 }} data-marker={row.key} data-ticked={picked.has(row.key) || undefined}>
              <td><input type="checkbox" aria-label={`${t('Select marker')} ${code}`} checked={picked.has(row.key)} onChange={event => tick(row.key, event.target.checked)} /></td>
              <td><span className="marker-list-swatch" role="img" aria-label={color} title={color} style={{ '--marker': MARKER_HEX[row.marker.color] } as CSSProperties} /></td>
              <td><button type="button" className="marker-list-go mono" aria-label={`${t('Go to marker')} ${code}`} title={t('Go to marker')}
                onClick={() => onSeek(row.from, false)}>{code}</button></td>
              <td className="mono">{durationCode(row.span, clock)}</td>
              <td><Cell value={row.marker.name} label={t('Marker name')} longest={LONGEST_MARKER_NAME}
                onCommit={name => send([row.key], (each, now) => markerOps.set(now.id, each.clip, each.marker.id, { name: name.trim() }))} /></td>
              <td><Cell value={row.marker.note} label={t('Notes')} longest={LONGEST_MARKER_NOTE}
                onCommit={note => send([row.key], (each, now) => markerOps.set(now.id, each.clip, each.marker.id, { note }))} /></td>
              <td className="marker-list-owner" title={row.clip === null ? undefined : nameOf(row.clip)}>{row.clip === null ? t('Timeline') : nameOf(row.clip)}</td>
              <td><button type="button" className="icon-btn" aria-label={`${t('Remove Marker')} ${code}`} title={t('Remove Marker')} onClick={() => remove([row.key])}><Trash2 size={13} /></button></td>
            </tr>;
          })}
        {spacer(rows.length - last)}
        </tbody>
      </table>}
    </div>
  </section>;
}

export const MarkerList = memo(MarkerTable);

import { memo, useCallback, useId, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type MouseEvent } from 'react';
import { ArrowDown, ArrowUp, AudioLines, Film, Image } from 'lucide-react';
import { useWords } from '../../app/locale';
import type { Media, Op, ProxyEvent } from '../engine';
import { useWindowed } from '../useWindowed';
import { itemsIn, landing, pageOf } from '../windowing';
import { chosenOf, pick, pickAll, type Chosen, type Order } from './chosen';
import { COLUMNS, type ColumnId, type Said } from './columns';
import { factsOf, ProxyLine, proxyStanding } from './facts';
import { MEDIA_DRAG, previewDrag } from './drag';
import { columnsInView, layoutOf, placeIn, rowsSeen, tableOf } from './layout';
import { NameField } from './NameField';
import { usePoolText } from './poolWords';
import { OfflineMark } from './Relink';
import { RawMark } from './rawStatus';
import type { Sort } from './search';
import { Thumbnail, type Thumbnails } from './Thumbnails';
import { AiBadges, SoundCell } from './AiBadges';

const Row = memo(function Row({ media, icons, columns, place, count, told, said, chosen, loaded, tabbable, thumbnails, top, left, width, height, onChoose, onLoad, onMakeAgain, onDrag, rename, onRename, onCancel }: {
  media: Media; icons: string; columns: ReturnType<typeof columnsInView>; place: number; count: number; told: ProxyEvent | undefined; said: Said;
  chosen: boolean; loaded: boolean; tabbable: boolean; thumbnails: Thumbnails | null;
  /** Where it lies among the rows: its top and its height in pixels, its left and its width in hundredths of the width. */
  top: number; left: number; width: number; height: number;
  onChoose: (id: string, event: MouseEvent) => void; onLoad: (id: string) => void; onMakeAgain: (id: string) => void;
  onDrag: (id: string, data: DataTransfer) => void; rename: boolean; onRename: (id: string, name: string) => Promise<boolean>; onCancel: () => void;
}) {
  const words = useWords();
  // The line of facts of a card of the Thumbnail view; the List view says them in its columns.
  const facts = useMemo(() => (thumbnails ? factsOf(words, media, said.timelines).join(' · ') : ''), [thumbnails, words, media, said.timelines]);
  // A search changes a row's place and the number of matches without changing its metadata cells.
  const cells = useMemo(() => thumbnails ? null : columns.map(({ column, gridColumn }) => (column.id === 'sound'
    ? <SoundCell key={column.id} gridColumn={gridColumn} media={media} said={said} />
    : <span key={column.id} style={{ gridColumn }} className="pool-cell" data-column={column.id}>{column.cell(media, said)}</span>)), [media, said, thumbnails, columns]);
  const icon = media.facts.video?.still ? 'still' : media.facts.video ? 'video' : 'audio';
  const style: CSSProperties = { top, height, left: `${left}%`, width: `${width}%` };
  const name = rename ? <NameField name={media.name} onCommit={name => onRename(media.id, name)} onCancel={onCancel} />
    : <span className="pool-name" data-test="pool-name">{media.name}</span>;
  // Its proxy as it stands, and, of camera raw that cannot be read now, why not; and the badges of what the AI features hold of it
  // (its transcript, the class of its sound), mounted only where it holds something of them.
  const proxy = useMemo(() => {
    const standing = proxyStanding(media, told);
    return <><OfflineMark id={media.id} />
      {standing && <ProxyLine standing={standing} onMakeAgain={() => onMakeAgain(media.id)} />}
      <RawMark media={media.id} />
      {media.ai !== undefined && <AiBadges media={media} />}</>;
  }, [media, told, onMakeAgain]);
  return <li role="option" className="pool-item" aria-selected={chosen} aria-current={loaded || undefined} aria-posinset={place + 1} aria-setsize={count}
    tabIndex={tabbable ? 0 : -1} title={media.path} style={style} onClick={event => onChoose(media.id, event)} onDoubleClick={() => onLoad(media.id)}
    draggable={!rename} onDragStart={event => onDrag(media.id, event.dataTransfer)} data-test="pool-item" data-media={media.id}>
    {thumbnails ? <>
      {media.facts.video ? <Thumbnail media={media} cache={thumbnails} /> : <span className="pool-thumbnail"><AudioLines size={24} aria-hidden="true" /></span>}
      <span className="pool-words">
        {name}
        <span className="pool-facts" data-test="pool-facts">{facts}</span>
        {proxy}
      </span>
    </> : <>
      <span className="pool-cell pool-cell-name" data-column="name"><svg width={15} height={15} aria-hidden="true"><use href={`#${icons}-${icon}`} /></svg>{name}{proxy}</span>
      {/* The Audio Category cell offers its five categories to set by hand (`AiBadges.tsx`); every other says its column's words. */}
      {cells}
    </>}
  </li>;
});

/**
 * The media of the pool as a list of columns or as cards with pictures, whatever their number: only the rows in and near
 * the view are drawn (`useWindowed`), each at a place that is worked out (`layout.ts`), with the row that has the keyboard
 * kept as well wherever it is, so that the keys go on from it after it was scrolled away. What is chosen is asked of a set
 * (`chosen.ts`), and what a drag, Delete or the keys take of it is taken from the media, not from the rows drawn.
 */
export function Clips({ media, renameRequest, onRemove, order, said, proxies, loaded, chosen, onChoose, onLoad, onMakeAgain, onEdit, session, thumbnails, sort, onSort, view }: {
  /** The media shown, searched, filtered and sorted, and their order with the place of each. */
  media: readonly Media[]; order: Order; said: Said;
  renameRequest?: { id: string } | null;
  onRemove?: (items: readonly Media[]) => Promise<boolean>;
  proxies: Readonly<Record<string, ProxyEvent>>; loaded: string | null;
  chosen: Chosen; onChoose: (chosen: Chosen) => void; onLoad: (id: string) => void; onMakeAgain: (id: string) => void;
  onEdit: (ops: Op[]) => Promise<boolean>; session: number; thumbnails: Thumbnails | null;
  /** What the media are sorted by, and what a click on the head of a column asks. */
  sort: Sort | null; onSort: (by: ColumnId) => void;
  /** Names what is shown (the bin, the search, the order): the list begins at its top again when it changes. */
  view: string;
}) {
  const words = useWords();
  const text = usePoolText();
  const windowed = useWindowed<HTMLDivElement>();
  const { reveal, scrollTo } = windowed;
  const list = useRef<HTMLUListElement>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  // The size of type that the user chose, which the heights of the rows grow with.
  const [scale, setScale] = useState(1);
  const grid = thumbnails !== null;
  const layout = useMemo(() => layoutOf(grid, media.length, windowed.width, scale), [grid, media.length, windowed.width, scale]);
  const table = useMemo(() => tableOf(scale), [scale]);
  const [columnPage, setColumnPage] = useState(0);
  const tall = layout.height + layout.lead > windowed.height;
  const columns = useMemo(() => columnsInView(columnPage, windowed.width, scale, tall),
    [columnPage, windowed.width, scale, tall]);
  useLayoutEffect(() => {
    setColumnPage(pageOf(windowed.ref.current?.scrollLeft ?? 0, windowed.width));
  }, [windowed.width, windowed.ref, grid, scale]);
  const focus = chosen.focus !== null && order.at.has(chosen.focus) ? chosen.focus : loaded !== null && order.at.has(loaded) ? loaded : order.ids[0] ?? null;
  // What the handlers of the rows read as it is now, so that they stay the same functions and a row is drawn again only for what it shows.
  const now = useRef({ media, order, chosen });
  now.current = { media, order, chosen };

  useLayoutEffect(() => {
    const element = windowed.ref.current;
    if (!element) return;
    const told = Number.parseFloat(getComputedStyle(element).getPropertyValue('--type'));
    setScale(Number.isFinite(told) && told > 0 ? told : 1);
  }, [windowed.ref, windowed.width, windowed.height, windowed.from]);
  // Another bin, another search or another order is read from its top. The other view (the list, or the cards) is read from
  // the one that has the keyboard, and that one is brought into view whenever it changes: by a key, or by what the pool follows.
  const shown = useRef({ view, grid, focus: chosen.focus });
  useLayoutEffect(() => {
    const before = shown.current;
    if (before.view === view && before.grid === grid && before.focus === chosen.focus) return;
    shown.current = { view, grid, focus: chosen.focus };
    if (before.view !== view || before.grid !== grid) scrollTo(0);
    if (before.view !== view) return;
    const at = chosen.focus === null ? undefined : order.at.get(chosen.focus);
    if (at === undefined) return;
    const top = layout.lead + placeIn(layout, at).top;
    reveal(top, top + layout.rowHeight, layout.lead);
  });
  // A key moved the keyboard to a row: it is given it once it is drawn.
  const toFocus = useRef<string | null>(null);
  const previous = useRef({ focus, order });
  useLayoutEffect(() => {
    const before = previous.current;
    previous.current = { focus, order };
    if (!before.focus || order.at.has(before.focus) || document.activeElement !== document.body) return;
    const index = before.order.at.get(before.focus) ?? 0;
    const next = order.ids[Math.min(index, order.ids.length - 1)];
    if (next) { toFocus.current = next; onChoose(pick(chosen, order, next, false, false)); }
    else list.current?.focus();
  }, [focus, order, chosen, onChoose]);
  useLayoutEffect(() => {
    if (renameRequest && now.current.order.at.has(renameRequest.id)) setRenaming(renameRequest.id);
  }, [renameRequest]);
  useLayoutEffect(() => {
    const id = toFocus.current;
    if (id === null) return;
    const row = [...(list.current?.children ?? [])].find((element): element is HTMLElement => element instanceof HTMLElement && element.dataset.media === id);
    if (row) { toFocus.current = null; row.focus({ preventScroll: true }); }
  });

  const choose = useCallback((id: string, event: MouseEvent) => {
    onChoose(pick(now.current.chosen, now.current.order, id, event.ctrlKey || event.metaKey, event.shiftKey));
  }, [onChoose]);
  const drag = useCallback((id: string, data: DataTransfer) => {
    const held = now.current.chosen.ids.has(id);
    // Everything chosen is dragged with the one that is held, drawn or not, in the order shown.
    const ids = held ? chosenOf(now.current.media, now.current.chosen).map(each => each.id) : [id];
    if (!held) onChoose(pick(now.current.chosen, now.current.order, id, false, false));
    previewDrag(session, ids);
    data.setData(MEDIA_DRAG, JSON.stringify({ session, media: ids }));
    data.effectAllowed = 'copyMove';
  }, [onChoose, session]);
  const rename = useCallback((id: string, name: string) => onEdit([{ op: 'set_media', id, name }]), [onEdit]);
  const cancel = useCallback(() => {
    if (!document.activeElement || document.activeElement === document.body || list.current?.contains(document.activeElement)) toFocus.current = renaming;
    setRenaming(null);
  }, [renaming]);
  const keys = (event: KeyboardEvent) => {
    if ((event.target as HTMLElement).closest('input, textarea') || event.nativeEvent.isComposing) return;
    if (event.repeat && ['F2', 'Delete', 'Backspace', 'Enter'].includes(event.key)) { event.preventDefault(); return; }
    const current = (event.target as HTMLElement).closest<HTMLElement>('[data-media]')?.dataset.media ?? focus;
    if (!current) return;
    if (event.key === 'Enter') { event.preventDefault(); onLoad(current); }
    else if (event.key === 'F2') { event.preventDefault(); setRenaming(current); }
    else if (event.key === 'Delete' || event.key === 'Backspace') {
      event.preventDefault();
      const removed = chosenOf(media, chosen);
      if (removed.length && onRemove) void onRemove(removed);
      else if (removed.length) void onEdit(removed.map(each => ({ op: 'remove_media', id: each.id })));
    } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'a') {
      event.preventDefault(); onChoose(pickAll(order, current));
    } else {
      const at = order.at.get(current);
      const to = at === undefined ? null : landing(event.key, at, order.ids.length, layout.columns, rowsSeen(layout, windowed.height));
      if (to === null) return;
      event.preventDefault();
      const next = order.ids[to];
      toFocus.current = next;
      onChoose(pick(chosen, order, next, event.ctrlKey || event.metaKey, event.shiftKey));
    }
  };

  // The rows in the window, and beside them the one that has the keyboard and the one that is being renamed, wherever they are.
  const rows = itemsIn({ from: windowed.from - layout.lead, to: windowed.to - layout.lead }, layout.rowHeight, layout.rows);
  const first = rows.from * layout.columns;
  const end = Math.min(media.length, rows.to * layout.columns);
  const kept: number[] = [];
  for (const id of [focus, renaming]) {
    const at = id === null ? undefined : order.at.get(id);
    if (at !== undefined && (at < first || at >= end) && !kept.includes(at)) kept.push(at);
  }
  kept.sort((one, other) => one - other);
  const places = [...kept.filter(at => at < first), ...Array.from({ length: Math.max(0, end - first) }, (_, at) => first + at), ...kept.filter(at => at >= end)];
  // Keep column controls and a single copy of each icon across searches. The visible
  // rows can all change after a keystroke without mounting every icon path again.
  const icons = useId();
  const heads = useMemo(() => !grid && <>
    <svg width={0} height={0} aria-hidden="true" style={{ position: 'absolute' }}>
      <defs>
        <Film id={`${icons}-video`} size={15} />
        <Image id={`${icons}-still`} size={15} />
        <AudioLines id={`${icons}-audio`} size={15} />
      </defs>
    </svg>
    <div className="pool-columns" role="group" aria-label={text('Sort by')} style={{ height: layout.lead }} data-test="pool-columns">
      {COLUMNS.map((column) => {
        const descending = sort !== null && sort.by === column.id ? sort.descending : null;
        const head = text(column.head);
        // The heads are for the pointer: the keyboard sorts in the search, and goes from the tools of the pool straight to its rows.
        return <button key={column.id} type="button" className="pool-column" tabIndex={-1} data-column={column.id} aria-pressed={descending !== null}
          title={descending === null ? head : `${head} · ${text(descending ? 'Descending' : 'Ascending')}`} onClick={() => onSort(column.id)}>
          <span>{head}</span>
          {descending !== null && (descending ? <ArrowDown size={11} aria-hidden="true" /> : <ArrowUp size={11} aria-hidden="true" />)}
        </button>;
      })}
    </div>
  </>, [grid, icons, layout.lead, onSort, sort, text]);
  const sized = { '--pool-template': table.template, '--pool-table': `${table.width}px`, '--pool-thumb': `${layout.thumb}px` } as CSSProperties;
  return <div ref={windowed.ref} className="pool-scroll" data-layout={grid ? 'grid' : 'list'} style={sized} onScroll={event => {
    windowed.onScroll();
    if (!grid) setColumnPage(pageOf(event.currentTarget.scrollLeft, windowed.width));
  }} data-test="pool-scroll">
    {heads}
    <ul ref={list} className="pool-list" data-layout={grid ? 'grid' : 'list'} role="listbox" aria-multiselectable
      aria-label={words.label.studio.pool} style={{ height: layout.height }} onKeyDown={keys} data-test="pool-list">
      {places.map((at) => {
        const each = media[at];
        const where = placeIn(layout, at);
        return <Row key={each.id} media={each} icons={icons} columns={columns} place={at} count={media.length} told={proxies[each.id]} said={said} chosen={chosen.ids.has(each.id)}
          loaded={loaded === each.id} tabbable={focus === each.id} thumbnails={thumbnails} top={where.top} left={where.left} width={where.width}
          height={layout.rowHeight} onChoose={choose} onLoad={onLoad} onMakeAgain={onMakeAgain} onDrag={drag}
          rename={renaming === each.id} onRename={rename} onCancel={cancel} />;
      })}
    </ul>
  </div>;
}

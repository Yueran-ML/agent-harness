import { useMemo, useRef, useState, type DragEvent, type KeyboardEvent, type ReactNode } from 'react';
import {
  ArrowDown, ArrowUp, ChevronDown, ChevronRight, FolderPlus, Images, IndentDecrease, IndentIncrease, Pencil, Plus, Trash2,
} from 'lucide-react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import { shortcutOf } from '../../app/system';
import { albumParent, MOST_ALBUM_DEPTH, type Applied, type Op, type PhotoAlbum } from '../engine';
import { draggedMedia, MEDIA_DRAG } from '../media/drag';
import { NameField } from '../media/NameField';
import { addAlbum, removeAlbum, renameAlbum } from '../photos';
import {
  ALBUM_DRAG, albumDrop, albumMove, albumRows, draggedAlbum, draggedPhotos, levelOf, PHOTO_DRAG, type AlbumMove,
} from './library';

/**
 * The albums of the project at the left of the Photo page: All Photos at the top, then the albums as a tree, inside one another
 * as the folders of Apple Photos hold albums, in the order that the model keeps them. An album is made at the top level or inside
 * the one chosen, renamed (F2, or a double-click on its name), deleted once that is confirmed (Delete), and moved among those
 * beside it, out of the album that it is in, or into the album above it (Alt with the arrows, or the buttons); or dragged onto
 * another album, or onto All Photos to the top level. Stills of the list beneath and photos of the videostrip dropped on an album
 * go into it. Each change is one operation of the engine, which one undo takes back.
 */
export function AlbumTree({ albums, selected, session, onSelect, onEdit, onDropStills, onDropPhotos }: {
  albums: readonly PhotoAlbum[];
  /** The album chosen, or null for All Photos. */
  selected: string | null;
  session: number;
  onSelect: (album: string | null) => void;
  onEdit: (ops: Op[]) => Promise<Applied | null>;
  onDropStills: (album: string | null, media: string[]) => void;
  onDropPhotos: (album: string, photos: string[]) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  const tree = useRef<HTMLDivElement>(null);
  const [dropTarget, setDropTarget] = useState<string | null | undefined>(undefined);
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(new Set());
  // A name being written: of a new album (`id` null) inside `parent`, or of the album `id`.
  const [editing, setEditing] = useState<{ id: string | null; parent: string | null } | null>(null);
  const [deleting, setDeleting] = useState<PhotoAlbum | null>(null);
  const rows = useMemo(() => albumRows(albums, collapsed), [albums, collapsed]);
  const chosen = albums.find(album => album.id === selected) ?? null;
  const moves = useMemo(() => Object.fromEntries((['up', 'down', 'out', 'in'] as const).map(move => [move,
    chosen === null ? null : albumMove(albums, chosen.id, move)])) as Record<AlbumMove, Op | null>, [albums, chosen]);
  const roomInside = chosen !== null && levelOf(albums, chosen.id) < MOST_ALBUM_DEPTH;

  const toggle = (id: string) => setCollapsed((before) => {
    const next = new Set(before);
    if (next.has(id)) next.delete(id); else next.add(id);
    return next;
  });
  const expand = (id: string) => setCollapsed((before) => {
    if (!before.has(id)) return before;
    const next = new Set(before);
    next.delete(id);
    return next;
  });
  const create = (parent: string | null) => {
    if (parent !== null) expand(parent);
    setEditing({ id: null, parent });
  };
  const rename = () => { if (chosen !== null) setEditing({ id: chosen.id, parent: albumParent(chosen) }); };
  const askDelete = () => { if (chosen !== null) setDeleting(chosen); };
  const move = (how: AlbumMove) => {
    const op = moves[how];
    if (op === null) return;
    if (how === 'in' && chosen !== null) {
      // The album that it goes into is opened, so that it is seen where it went.
      const into = (op as Extract<Op, { op: 'move_album' }>).parent;
      if (typeof into === 'string') expand(into);
    }
    void onEdit([op]);
  };
  const commitNew = async (name: string, parent: string | null) => {
    const applied = await onEdit([addAlbum(name, [], null, parent)]);
    const done = applied?.done[0];
    if (done?.op === 'add_album') onSelect(done.album.id);
    return applied !== null;
  };
  const confirmDelete = async () => {
    const album = deleting;
    setDeleting(null);
    if (album === null) return;
    if (await onEdit([removeAlbum(album.id)]) !== null && selected === album.id) onSelect(albumParent(album));
  };

  /** Choose a row by the keyboard, and give it the keyboard. */
  const focusRow = (id: string | null) => {
    onSelect(id);
    tree.current?.querySelector<HTMLElement>(`[data-album="${id ?? ''}"]`)?.focus();
  };
  const keys = (event: KeyboardEvent) => {
    if ((event.target as HTMLElement).closest('input')) return;
    const order: (string | null)[] = [null, ...rows.map(row => row.album.id)];
    const at = Math.max(0, order.indexOf(selected));
    const row = rows.find(each => each.album.id === selected);
    if (event.altKey && !event.ctrlKey && !event.metaKey) {
      const how = ({ ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'out', ArrowRight: 'in' } as Record<string, AlbumMove | undefined>)[event.key];
      if (how === undefined) return;
      event.preventDefault();
      move(how);
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === 'F2') { event.preventDefault(); rename(); }
    else if (event.key === 'Delete' || event.key === 'Backspace') { event.preventDefault(); askDelete(); }
    else if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
      event.preventDefault();
      focusRow(order[Math.max(0, Math.min(order.length - 1, at + (event.key === 'ArrowUp' ? -1 : 1)))]);
    } else if (event.key === 'Home' || event.key === 'End') {
      event.preventDefault();
      focusRow(event.key === 'Home' ? null : order[order.length - 1]);
    } else if (event.key === 'ArrowRight') {
      event.preventDefault();
      if (row && row.children > 0 && collapsed.has(row.album.id)) toggle(row.album.id);
      else if (row && row.children > 0) focusRow(order[at + 1]);
    } else if (event.key === 'ArrowLeft') {
      event.preventDefault();
      if (row && row.children > 0 && !collapsed.has(row.album.id)) toggle(row.album.id);
      else if (row) focusRow(albumParent(row.album));
    }
  };

  // What is dropped on a row: an album moves there, stills and photos go into it.
  const dragOver = (target: string | null) => (event: DragEvent) => {
    const types = event.dataTransfer.types;
    if (types.includes(ALBUM_DRAG) || types.includes(MEDIA_DRAG) || (target !== null && types.includes(PHOTO_DRAG))) {
      event.preventDefault();
      setDropTarget(target);
      event.dataTransfer.dropEffect = types.includes(ALBUM_DRAG) ? 'move' : 'copy';
    }
  };
  const drop = (target: string | null) => (event: DragEvent) => {
    setDropTarget(undefined);
    const types = event.dataTransfer.types;
    if (types.includes(ALBUM_DRAG)) {
      event.preventDefault();
      const id = draggedAlbum(event.dataTransfer, session);
      const op = id === null ? null : albumDrop(albums, id, target);
      if (op !== null) {
        if (target !== null) expand(target);
        void onEdit([op]);
      }
    } else if (target !== null && types.includes(PHOTO_DRAG)) {
      event.preventDefault();
      onDropPhotos(target, draggedPhotos(event.dataTransfer, session));
    } else if (types.includes(MEDIA_DRAG)) {
      event.preventDefault();
      onDropStills(target, draggedMedia(event.dataTransfer, session));
    }
  };

  const nameOf = (album: PhotoAlbum): ReactNode => (editing?.id === album.id
    ? <NameField name={album.name} onCommit={async name => await onEdit([renameAlbum(album.id, name)]) !== null} onCancel={() => setEditing(null)} />
    : album.name);
  const newField = (parent: string | null, level: number) => (editing !== null && editing.id === null && editing.parent === parent
    ? <div className="photo-album photo-album-new" style={{ paddingLeft: (level - 1) * 14 + 4 }} data-test="album-new-field">
      <NameField name="" onCommit={name => commitNew(name, parent)} onCancel={() => setEditing(null)} />
    </div> : null);

  return <section className="photo-albums" aria-label={labels.albums} data-test="albums">
    <header className="photo-panel-head">
      <h2 className="overline">{labels.albums}</h2>
      <div className="photo-tools">
        <button type="button" className="icon-btn" aria-label={labels.newAlbum} title={labels.newAlbum} onClick={() => create(null)}
          data-test="album-new"><Plus size={14} /></button>
        <button type="button" className="icon-btn" aria-label={labels.newAlbumInside} title={labels.newAlbumInside} disabled={!roomInside}
          onClick={() => create(selected)} data-test="album-new-inside"><FolderPlus size={14} /></button>
        <button type="button" className="icon-btn" aria-label={labels.rename} title={`${labels.rename} (F2)`} disabled={chosen === null}
          onClick={rename} data-test="album-rename"><Pencil size={13} /></button>
        <button type="button" className="icon-btn" aria-label={labels.remove} title={labels.remove} disabled={chosen === null}
          onClick={askDelete} data-test="album-delete"><Trash2 size={13} /></button>
        <button type="button" className="icon-btn" aria-label={labels.moveUp} title={`${labels.moveUp} (${shortcutOf('Alt+↑')})`} disabled={moves.up === null}
          onClick={() => move('up')} data-test="album-up"><ArrowUp size={13} /></button>
        <button type="button" className="icon-btn" aria-label={labels.moveDown} title={`${labels.moveDown} (${shortcutOf('Alt+↓')})`} disabled={moves.down === null}
          onClick={() => move('down')} data-test="album-down"><ArrowDown size={13} /></button>
        <button type="button" className="icon-btn" aria-label={labels.moveOut} title={`${labels.moveOut} (${shortcutOf('Alt+←')})`} disabled={moves.out === null}
          onClick={() => move('out')} data-test="album-out"><IndentDecrease size={13} /></button>
        <button type="button" className="icon-btn" aria-label={labels.moveIn} title={`${labels.moveIn} (${shortcutOf('Alt+→')})`} disabled={moves.in === null}
          onClick={() => move('in')} data-test="album-in"><IndentIncrease size={13} /></button>
      </div>
    </header>
    <div ref={tree} className="photo-album-tree" role="tree" aria-label={labels.albums} onKeyDown={keys} data-test="album-tree">
      <div className="photo-album" role="treeitem" aria-level={1} aria-selected={selected === null} tabIndex={selected === null ? 0 : -1}
        data-album="" onClick={() => onSelect(null)} data-drop-target={dropTarget === null || undefined} onDragLeave={() => setDropTarget(undefined)} onDragOver={dragOver(null)} onDrop={drop(null)} data-test="album-all">
        <span className="photo-album-expand" aria-hidden="true" />
        <Images size={14} aria-hidden="true" />
        <span className="photo-album-name">{labels.allPhotos}</span>
      </div>
      {newField(null, 1)}
      {rows.map(({ album, level, children, position, siblings }) => <div key={album.id} role="none">
        <div className="photo-album" role="treeitem" aria-level={level} aria-setsize={siblings} aria-posinset={position}
          aria-selected={album.id === selected} aria-expanded={children > 0 ? !collapsed.has(album.id) : undefined}
          tabIndex={album.id === selected ? 0 : -1} style={{ paddingLeft: (level - 1) * 14 + 4 }} draggable={editing?.id !== album.id}
          data-album={album.id} data-level={level} data-test="album-row"
          onClick={() => onSelect(album.id)} onDoubleClick={() => { onSelect(album.id); setEditing({ id: album.id, parent: albumParent(album) }); }}
          onDragStart={(event) => {
            event.dataTransfer.setData(ALBUM_DRAG, JSON.stringify({ session, album: album.id }));
            event.dataTransfer.effectAllowed = 'move';
          }}
          data-drop-target={dropTarget === album.id || undefined} onDragLeave={() => setDropTarget(undefined)} onDragOver={dragOver(album.id)} onDrop={drop(album.id)}>
          <span className="photo-album-expand" aria-hidden="true" onClick={(event) => { if (children > 0) { event.stopPropagation(); toggle(album.id); } }}>
            {children > 0 ? (collapsed.has(album.id) ? <ChevronRight size={12} /> : <ChevronDown size={12} />) : null}
          </span>
          <Images size={14} aria-hidden="true" />
          <span className="photo-album-name" data-test="album-name">{nameOf(album)}</span>
          <span className="photo-album-count caption" aria-hidden="true">{album.photos.length}</span>
        </div>
        {newField(album.id, level + 1)}
      </div>)}
    </div>
    {deleting !== null && <Sheet title={labels.remove} onClose={() => setDeleting(null)} foot={<>
      <button type="button" className="btn" onClick={() => setDeleting(null)} data-first>{words.label.cancel}</button>
      <button type="button" className="btn btn-bad" onClick={() => void confirmDelete()} data-test="confirm-delete">{labels.delete}</button>
    </>}>
      <p className="photo-confirm-name" data-test="confirm-name">{deleting.name}</p>
      <p data-test="confirm-words">{said.deleteAlbum}</p>
    </Sheet>}
  </section>;
}

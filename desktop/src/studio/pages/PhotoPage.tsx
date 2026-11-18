import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { ArrowLeft, ArrowRight, ImageMinus, Keyboard, LayoutGrid, X } from 'lucide-react';
import { keyOf } from '../../app/keys';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { EngineBridge } from '../../bridge';
import type { Messages } from '../../messages/en';
import { callEngine, EngineError, type Applied, type Media, type Op, type Photo, type PhotoAlbum } from '../engine';
import { refusalOf } from '../inspector/refusal';
import { editingAllowed, inStudio } from '../keys';
import { choose, EMPTY_SELECTION, type Selection } from '../media/selection';
import { Thumbnails } from '../media/Thumbnails';
import { putPhotos, removePhotos, takePhotos } from '../photos';
import { AlbumTree } from '../photo/AlbumTree';
import { Filmstrip } from '../photo/Filmstrip';
import {
  addStillsOps, dropIntoAlbum, isStill, moveWithin, NO_FILTER, passes, photoKey, photosOf, pictureOf, settingOps, toggledLabel,
  type AlbumOrder, type LightBoxFilter, type PhotoCommand,
} from '../photo/library';
import { MetadataReader } from '../photo/metadata';
import { LightBox } from '../photo/LightBox';
import { PhotoInspector, type InspectorTab } from '../photo/PhotoInspector';
import { StillPictures, thumbnailSource } from '../photo/PhotoPicture';
import { PhotoViewer } from '../photo/PhotoViewer';
import { StillsList } from '../photo/StillsList';
import '../photo/photo.css';

/** How high the engine draws the stills of the LightBox and of the viewer, the viewer's the most that `media.thumbnail` draws. */
export const LIGHTBOX_HEIGHT = 180;
export const VIEWER_HEIGHT = 270;

/** The refusals of the operations on photos and albums, as this page says them (`refusalOf`, by the reason and its `what`). */
function photoRefusals(words: Messages): Partial<Record<string, string>> {
  const said = words.hint.studio.photoPage;
  return {
    'out_of_range:album_cycle': said.albumCycle, 'out_of_range:album_depth': said.albumDepth,
    'out_of_range:photo_media': said.photoMedia, 'out_of_range:version': said.currentVersion,
    'out_of_range:album_photos': said.albumPhotos, 'out_of_range:keywords': said.keywordsRefused,
    'out_of_range:title': said.titleRefused, 'out_of_range:caption': said.captionRefused,
  };
}

interface Props {
  bridge: Pick<EngineBridge, 'call' | 'onEvent' | 'importFiles'>;
  session: number;
  revision: number;
  media: readonly Media[];
  photos: readonly Photo[];
  albums: readonly PhotoAlbum[];
  /** The language that the dialog of the import is titled in. */
  language: string;
  onProblem: (said: string, failure: unknown) => void;
}

/**
 * The Photo page, laid out as the Photo page of DaVinci Resolve 21 (the author's choice, Q1): the albums and the stills of the
 * project at the left, the viewer in the middle, which the LightBox replaces, the inspector with its tabs Raw, Photo, Effects and
 * File at the right, and the filmstrip of the album at the foot, in the place of a timeline.
 *
 * What it changes goes through the operations of photos (`photos.ts`), each gesture one transaction, so the one undo of the
 * engine takes it back. It draws no photo: the engine does not draw them yet (P3), and the viewer shows the still of the media.
 * The keys are those of Lightroom's Library (`photoKey`). A new engine is a new page.
 */
export function PhotoPage(props: Props) {
  return <PhotoSession key={props.session} {...props} />;
}

function PhotoSession({ bridge, session, revision, media, photos, albums, language, onProblem }: Props) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  const keysHint = useId();
  const root = useRef<HTMLDivElement>(null);
  const [album, setAlbum] = useState<string | null>(null);
  const [selection, setSelection] = useState<Selection>(EMPTY_SELECTION);
  const [lightbox, setLightbox] = useState(false);
  const [filter, setFilter] = useState<LightBoxFilter>(NO_FILTER);
  const [tab, setTab] = useState<InspectorTab>('file');
  // What is said of the last import, until it is put away; the photos that removing from the project asks about.
  const [note, setNote] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string[] | null>(null);
  // Media imported, whose stills become photos once the copy has it: into the album that was shown.
  const [imported, setImported] = useState<{ added: string[]; revision: number; album: string | null } | null>(null);

  const thumbnails = useMemo(() => new Thumbnails(bridge), [bridge]);
  const stripSource = useMemo(() => thumbnailSource(thumbnails), [thumbnails]);
  const lightboxSource = useMemo(() => new StillPictures(bridge, LIGHTBOX_HEIGHT), [bridge]);
  const viewerSource = useMemo(() => new StillPictures(bridge, VIEWER_HEIGHT), [bridge]);
  const reader = useMemo(() => new MetadataReader(bridge), [bridge]);

  const mediaById = useMemo(() => new Map(media.map(each => [each.id, each])), [media]);
  // An album that is gone (deleted, or its making undone) leaves All Photos shown.
  const shownAlbum = album !== null && albums.some(each => each.id === album) ? album : null;
  const albumName = albums.find(each => each.id === shownAlbum)?.name ?? null;
  const inAlbum = useMemo(() => photosOf(photos, albums, shownAlbum), [photos, albums, shownAlbum]);
  const inLightBox = useMemo(() => inAlbum.filter(photo => passes(photo, filter)), [inAlbum, filter]);
  // The photos that the keys go along: those of the LightBox where it is shown, else those of the filmstrip.
  const shownIds = useMemo(() => (lightbox ? inLightBox : inAlbum).map(photo => photo.id), [lightbox, inLightBox, inAlbum]);
  const albumIds = useMemo(() => new Set(inAlbum.map(photo => photo.id)), [inAlbum]);
  const chosenIds = selection.ids.filter(id => albumIds.has(id));
  const chosenSet = new Set(chosenIds);
  // The current photo: the one clicked last, while it is chosen or nothing is; else the last one chosen.
  const current = selection.focus !== null && albumIds.has(selection.focus) && (chosenIds.length === 0 || chosenIds.includes(selection.focus))
    ? selection.focus : chosenIds.at(-1) ?? null;
  const currentPhoto = inAlbum.find(photo => photo.id === current) ?? null;
  const currentMedia = currentPhoto === null ? undefined : mediaById.get(currentPhoto.media);
  // The still that the current version of the photo shows: another file's where it starts from one.
  const currentPicture = currentPhoto === null ? undefined : mediaById.get(pictureOf(currentPhoto));
  const shownAlbumOf = albums.find(each => each.id === shownAlbum) ?? null;
  // What the keys and the File tab change: the photos chosen, or the current one.
  const targets = chosenIds.length > 0 ? inAlbum.filter(photo => chosenSet.has(photo.id)) : currentPhoto === null ? [] : [currentPhoto];

  // An album opened, or the photo shown gone: the first photo of the album is chosen.
  useEffect(() => {
    if (current !== null || inAlbum.length === 0) return;
    const first = inAlbum[0].id;
    setSelection({ ids: [first], focus: first, anchor: first });
  }, [current, inAlbum]);

  const live = useRef(true);
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);
  const told = useRef({ onProblem, words });
  told.current = { onProblem, words };
  const refused = useCallback((failure: unknown) => {
    if (!live.current) return;
    const data = failure instanceof EngineError && failure.data !== null && typeof failure.data === 'object' ? failure.data as { reason?: unknown } : null;
    // A change that changes nothing, as a key pressed again before the copy was told of the first, is no problem.
    if (data?.reason === 'empty') return;
    const { words: catalogue, onProblem: say } = told.current;
    say(refusalOf(failure, catalogue.hint.studio, photoRefusals(catalogue)).text, failure);
  }, []);
  /** Send the operations of one gesture, as one transaction: what the engine did, or null where it refused. */
  const edit = useCallback(async (ops: Op[]): Promise<Applied | null> => {
    if (ops.length === 0) return null;
    try {
      return await callEngine(bridge, 'transaction.apply', { ops }, { expectedSession: session });
    } catch (failure) {
      refused(failure);
      return null;
    }
  }, [bridge, session, refused]);
  const send = useCallback((ops: Op[]) => { void edit(ops); }, [edit]);
  const apply = useCallback(async (ops: Op[]) => (await edit(ops)) !== null, [edit]);
  const history = useCallback((method: 'history.undo' | 'history.redo') => {
    void callEngine(bridge, method, undefined, { expectedSession: session }).catch(refused);
  }, [bridge, session, refused]);

  const openAlbum = (id: string | null) => {
    if (id === shownAlbum) return;
    setAlbum(id);
    setSelection(EMPTY_SELECTION);
  };
  // What the cards are given stays the same from one moment to the next: they read what is shown now.
  const now = useRef({ shownIds, chosenIds });
  now.current = { shownIds, chosenIds };
  const pick = useCallback((id: string, how: { ctrl: boolean; shift: boolean }) => {
    setSelection(old => choose(old, now.current.shownIds, id, how.ctrl, how.shift));
  }, []);
  const dragged = useCallback((id: string) => (now.current.chosenIds.includes(id) ? [...now.current.chosenIds] : [id]), []);
  const openPhoto = useCallback((id: string) => {
    setSelection({ ids: [id], focus: id, anchor: id });
    setLightbox(false);
  }, []);

  const addStills = (into: string | null, ids: readonly string[]) => {
    send(addStillsOps(ids.filter(id => isStill(mediaById.get(id))), photos, albums, into));
  };
  const dropPhotos = (into: string, ids: readonly string[]) => {
    const target = albums.find(each => each.id === into);
    const known = new Set(photos.map(photo => photo.id));
    const fresh = target === undefined ? [] : ids.filter(id => known.has(id) && !target.photos.includes(id));
    if (fresh.length > 0) send([putPhotos(into, fresh)]);
  };
  const importPhotos = async () => {
    setNote(null);
    try {
      const answer = await bridge.importFiles({ language });
      if (!answer.ok) throw new EngineError(answer.error);
      if (live.current && answer.result !== null && answer.result.added.length > 0) {
        setImported({ added: answer.result.added, revision: answer.result.revision, album: shownAlbum });
      }
    } catch (failure) {
      if (live.current) told.current.onProblem(told.current.words.hint.studio.importFailed, failure);
    }
  };
  useEffect(() => {
    if (imported === null) return;
    const known = imported.added.filter(id => mediaById.has(id));
    // The media imported comes into the copy with the change that the engine tells of it, which is waited for.
    if (known.length < imported.added.length && revision < imported.revision) return;
    setImported(null);
    const stills = known.filter(id => isStill(mediaById.get(id)));
    if (stills.length < imported.added.length) setNote(said.notStills);
    send(addStillsOps(stills, photos, albums, imported.album));
  }, [imported, mediaById, revision]);

  const remove = (ids: readonly string[]) => {
    if (ids.length === 0) return;
    if (shownAlbum !== null) send([takePhotos(shownAlbum, ids)]);
    else setRemoving([...ids]);
  };
  // The photos chosen moved within the album shown, by the keys or the buttons of the bar; All Photos keeps the project's order.
  const reorder = (to: AlbumOrder) => {
    const op = shownAlbumOf === null ? null : moveWithin(shownAlbumOf, targets.map(photo => photo.id), to);
    if (op !== null) send([op]);
    // The key is the page's wherever it is pressed: Alt+← would otherwise go back in a browser.
    return true;
  };
  const canMove = (to: AlbumOrder) => shownAlbumOf !== null && moveWithin(shownAlbumOf, targets.map(photo => photo.id), to) !== null;
  // Photos dropped on the filmstrip of an album: moved there, or put in there where it does not hold them.
  const dropOnStrip = (ids: string[], before: string | null) => {
    if (shownAlbumOf === null) return;
    const known = new Set(photos.map(photo => photo.id));
    send(dropIntoAlbum(shownAlbumOf, ids.filter(id => known.has(id)), before));
  };
  const confirmRemove = () => {
    const ids = removing;
    setRemoving(null);
    if (ids !== null) send([removePhotos(ids)]);
  };

  // The keys, read at each press with what is shown then.
  const run = useRef<(command: PhotoCommand) => boolean>(() => false);
  run.current = (command) => {
    const set = (ops: Op[]) => {
      if (targets.length === 0) return false;
      send(ops);
      return true;
    };
    switch (command.kind) {
      case 'rating': return set(settingOps(targets, { rating: command.rating }));
      case 'flag': return set(settingOps(targets, { flag: command.flag }));
      case 'label': return set(settingOps(targets, { label: toggledLabel(targets, command.label) }));
      case 'step':
      case 'end': {
        const ids = shownIds;
        if (ids.length === 0) return false;
        const at = current === null ? -1 : ids.indexOf(current);
        const to = command.kind === 'end' ? ids[command.last ? ids.length - 1 : 0]
          : ids[at < 0 ? 0 : Math.max(0, Math.min(ids.length - 1, at + command.by))];
        const extend = command.extend;
        setSelection(old => (extend ? choose(old, ids, to, false, true) : { ids: [to], focus: to, anchor: to }));
        return true;
      }
      case 'all': {
        if (shownIds.length === 0) return false;
        const focus = current ?? shownIds[0];
        setSelection({ ids: [...shownIds], focus, anchor: focus });
        return true;
      }
      case 'remove':
        remove(targets.map(photo => photo.id));
        return targets.length > 0;
      case 'lightbox':
        setLightbox(on => !on);
        return true;
      case 'leave':
        if (!lightbox) return false;
        setLightbox(false);
        return true;
      case 'reorder':
        return reorder(command.to);
      case 'history':
        history(command.method);
        return true;
      default:
        return false;
    }
  };
  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !inStudio(event.target)) return;
      const key = keyOf(event);
      if (!editingAllowed(event.target, key)) return;
      const command = photoKey(key);
      if (command !== null && run.current(command)) event.preventDefault();
    };
    window.addEventListener('keydown', down);
    return () => window.removeEventListener('keydown', down);
  }, []);
  // Where the keyboard is on a photo, it goes with the current one as the keys move it.
  useEffect(() => {
    const active = document.activeElement;
    if (current === null || !(active instanceof HTMLElement) || !active.matches('.photo-card')) return;
    root.current?.querySelector<HTMLElement>(`${lightbox ? '.photo-grid' : '.photo-strip-list'} [data-photo="${current}"]`)?.focus();
  }, [current, lightbox]);

  const empty = photos.length === 0 ? said.noPhotos : shownAlbum !== null && inAlbum.length === 0 ? said.emptyAlbum : said.noPhoto;
  const removeWords = shownAlbum !== null ? labels.removeFromAlbum : labels.removePhotos;
  return <div ref={root} className="studio-body photo-page" data-test="photo-page" data-lightbox={lightbox || undefined}>
    <div className="photo-bar">
      <button type="button" className="photo-tool" aria-pressed={lightbox} title={`${labels.lightbox} (G)`} onClick={() => setLightbox(on => !on)}
        data-test="lightbox-toggle">
        <LayoutGrid size={14} aria-hidden="true" /><span>{labels.lightbox}</span>
      </button>
      <span className="photo-bar-title" data-test="album-title">{albumName ?? labels.allPhotos}</span>
      {chosenIds.length > 1 && <span className="caption" data-test="chosen-count">{words.label.studio.media.selected(chosenIds.length)}</span>}
      {note !== null && <span className="photo-note" role="status" data-test="photo-note">
        <span>{note}</span>
        <button type="button" className="icon-btn" aria-label={words.label.close} title={words.label.close} onClick={() => setNote(null)}><X size={12} /></button>
      </span>}
      <span className="photo-gap" />
      <button type="button" className="photo-tool" disabled={!canMove('earlier')} aria-label={labels.moveEarlier}
        title={`${labels.moveEarlier} (Alt+←)`} onClick={() => reorder('earlier')} data-test="move-earlier">
        <ArrowLeft size={14} aria-hidden="true" />
      </button>
      <button type="button" className="photo-tool" disabled={!canMove('later')} aria-label={labels.moveLater}
        title={`${labels.moveLater} (Alt+→)`} onClick={() => reorder('later')} data-test="move-later">
        <ArrowRight size={14} aria-hidden="true" />
      </button>
      <span className="photo-keys" title={said.keys} aria-hidden="true"><Keyboard size={14} /></span>
      <p id={keysHint} className="sr-only">{said.keys}</p>
      <button type="button" className="photo-tool" disabled={targets.length === 0} title={`${removeWords} (Delete)`}
        onClick={() => remove(targets.map(photo => photo.id))} data-test="remove-photos">
        <ImageMinus size={14} aria-hidden="true" /><span>{removeWords}</span>
      </button>
    </div>
    <div className="photo-side">
      <AlbumTree albums={albums} selected={shownAlbum} session={session} onSelect={openAlbum} onEdit={edit}
        onDropStills={addStills} onDropPhotos={dropPhotos} />
      <StillsList media={media} photos={photos} cache={thumbnails} session={session} album={albumName}
        onAdd={ids => addStills(shownAlbum, ids)} onImport={() => void importPhotos()} />
    </div>
    <section className="photo-center" aria-label={lightbox ? labels.lightbox : labels.viewer}>
      {lightbox
        ? <LightBox photos={inLightBox} total={inAlbum.length} empty={photos.length === 0 ? said.noPhotos : said.emptyAlbum} media={mediaById}
          source={lightboxSource} chosen={chosenSet} current={current} session={session} filter={filter} onFilter={setFilter} dragged={dragged}
          onPick={pick} onOpen={openPhoto} />
        : <PhotoViewer photo={currentPhoto} picture={currentPicture?.id ?? null} name={currentMedia?.name ?? ''} source={viewerSource}
          empty={empty} />}
    </section>
    <PhotoInspector tab={tab} onTab={setTab} photo={currentPhoto} media={currentMedia} picture={currentPicture} mediaById={mediaById}
      chosen={targets} reader={reader} onEdit={send} onApply={apply} />
    <Filmstrip photos={inAlbum} media={mediaById} source={stripSource} chosen={chosenSet} current={current} session={session}
      dragged={dragged} onPick={pick} onOpen={openPhoto} onDropPhotos={shownAlbumOf === null ? undefined : dropOnStrip} describedBy={keysHint} />
    {removing !== null && <Sheet title={labels.removePhotosTitle} onClose={() => setRemoving(null)} foot={<>
      <button type="button" className="btn" onClick={() => setRemoving(null)} data-first>{words.label.cancel}</button>
      <button type="button" className="btn btn-bad" onClick={confirmRemove} data-test="confirm-remove">{labels.removeConfirm}</button>
    </>}>
      <p data-test="confirm-remove-words">{said.removePhotos}</p>
    </Sheet>}
  </div>;
}

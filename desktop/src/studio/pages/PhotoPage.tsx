import { pageState, usePageState } from '../pageState';
import { namesOf, numberedName } from '../photo/layers/layers';
import { useCallback, useEffect, useId, useMemo, useRef, useState, type ComponentProps } from 'react';
import {
  ArrowLeft, ArrowRight, ClipboardPaste, Copy, ImageDown, ImageMinus, Keyboard, LayoutGrid, Palette, RefreshCw, RotateCcw, X,
} from 'lucide-react';
import { keyOf } from '../../app/keys';
import { useWords } from '../../app/locale';
import { deletingKey, shortcutOf } from '../../app/system';
import { Sheet } from '../../app/Sheet';
import type { EngineBridge } from '../../bridge';
import type { Messages } from '../../messages/en';
import {
  callEngine, EngineError, pastePhotoSettings, type Applied, type ColorSettings, type Media, type MissingLut, type Op, type PastedSettings,
  type Photo, type PhotoAlbum, type PhotoBefore, type PhotoCompare, type PhotoLayer,
} from '../engine';
import { refusalOf } from '../inspector/refusal';
import { editingAllowed, inStudio } from '../keys';
import { choose, EMPTY_SELECTION, type Selection } from '../media/selection';
import { Thumbnails } from '../media/Thumbnails';
import { putPhotos, removePhotos, takePhotos } from '../photos';
import { AlbumTree } from '../photo/AlbumTree';
import { Filmstrip } from '../photo/Filmstrip';
import {
  addStillsOps, dropIntoAlbum, isStill, lookKey, moveWithin, NO_FILTER, passes, photoKey, photosOf, pictureOf, settingOps, toggledLabel,
  uprightSize, type AlbumOrder, type LightBoxFilter, type PhotoCommand,
} from '../photo/library';
import { ExportDialog, PhotoExportStatus } from '../photo/ExportDialog';
import { photoExportsOf } from '../photo/exports';
import { SettingsDialog } from '../photo/SettingsDialog';
import {
  copiedOf, keepCopied, keepParts, keptParts, resetSettings, settingsGiven, settingsOf, type CopiedSettings, type PartsDialog, type SettingsParts,
} from '../photo/settings';
import { MetadataReader } from '../photo/metadata';
import { LightBox } from '../photo/LightBox';
import { PhotoInspector, type InspectorTab } from '../photo/PhotoInspector';
import { PhotoImport } from '../photo/PhotoImport';
import { PhotoThumbnails, StillPictures } from '../photo/PhotoPicture';
import { useViewerInput } from '../color/useViewerInput';
import { PhotoViewer, type Comparing, type ShownPhoto } from '../photo/PhotoViewer';
import { PresetsPanel } from '../photo/PresetsPanel';
import { layerRefusals } from '../photo/layers/layers';
import type { ProjectSettings } from '../settings/ProjectSettings';
import { CropPanel, useCropTool } from '../photo/CropTool';
import { PhotoMenu, useModelPrompt } from '../photo/tools/AiActions';
import { ColorRangeDialog } from '../photo/tools/ColorRangeDialog';
import { SelectMenu } from '../photo/tools/SelectMenu';
import { keepMergedLayer } from '../photo/layers/clipboard';
import type { ViewerNotice } from '../Viewer';
import { StillsList } from '../photo/StillsList';
import { JobBar } from '../photo/jobs/JobBar';
import { reasonHint } from '../photo/jobs/reasons';
import { useJobs } from '../photo/jobs/useJobs';
import { LayersPanel } from '../photo/layers/LayersPanel';
import { ToolBar } from '../photo/tools/ToolBar';
import { ToolOptions } from '../photo/tools/ToolOptions';
import { usePhotoTool } from '../photo/tools/usePhotoTool';
import '../photo/photo.css';

/**
 * How high the engine draws the thumbnails of photos: of the videostrip, of the LightBox, and of the viewer where it has no view
 * (the most that `photo.thumbnail` draws); and the stills of their files where it cannot draw them (`media.thumbnail` draws 270 at
 * the most).
 */
export const STRIP_HEIGHT = 90;
export const LIGHTBOX_HEIGHT = 180;
export const VIEWER_HEIGHT = 512;
export const STILL_HEIGHT = 270;
/** How long after a change the page asks again what the viewer shows: once the engine has drawn the sharp picture after a draft. */
export const SETTLED_MS = 400;
/** The panels at the left of the page: the albums and the stills, the presets, and the layers of the current photo. */
export const SIDES = ['albums', 'presets', 'layers'] as const;
type Side = (typeof SIDES)[number];
const NO_LAYERS: readonly PhotoLayer[] = [];

/** The refusals of the operations on photos and albums, as this page says them (`refusalOf`, by the reason and its `what`). */
function photoRefusals(words: Messages): Partial<Record<string, string>> {
  const said = words.hint.studio.photoPage;
  return {
    'out_of_range:album_cycle': said.albumCycle, 'out_of_range:album_depth': said.albumDepth,
    'out_of_range:photo_media': said.photoMedia, 'out_of_range:version': said.currentVersion,
    'out_of_range:album_photos': said.albumPhotos, 'out_of_range:keywords': said.keywordsRefused,
    'out_of_range:title': said.titleRefused, 'out_of_range:caption': said.captionRefused,
    // The refusals of the layers of a version, as the Layers panel and the tools change them.
    ...layerRefusals(words),
  };
}

/** A panel of the Project Settings, which the page asks the studio to open them on (the AI models, where a job lacks a model). */
export type SettingsPanel = NonNullable<ComponentProps<typeof ProjectSettings>['initialPanel']>;

interface Props {
  bridge: Pick<EngineBridge, 'call' | 'onEvent' | 'importFiles' | 'viewRect' | 'viewShow' | 'importAppleLibrary' | 'importPhotoFolder' | 'cancelPhotoImport'
    | 'importPhotoPresets' | 'exportPhotoPresets' | 'exportPhotos' | 'reveal'>;
  /** Whether the shell lays the engine's view over the viewer; what the viewer says of the engine, and opening it again. */
  native: boolean;
  noticeOf: (monitor: 'timeline') => ViewerNotice | null;
  onRetry: () => void;
  session: number;
  revision: number;
  media: readonly Media[];
  photos: readonly Photo[];
  albums: readonly PhotoAlbum[];
  /** The project's colour management, which the engine draws the photos through. */
  color?: ColorSettings;
  /** The language that the dialog of the import is titled in. */
  language: string;
  onProblem: (said: string, failure: unknown) => void;
  /**
   * Open in Color page (Resolve 21): the Color page grades the current photo, among the photos of the album shown; or, from the Photo
   * tab of an adjustment layer, the grade of that layer (`layer`).
   */
  onOpenInColor?: (photo: string, album: string | null, layer?: string) => void;
  /** Open the Project Settings on one of their panels: the AI models, where a job fails for a model that is not installed. */
  onOpenSettings?: (panel: SettingsPanel, model?: string) => void;
}

/**
 * The Photo page, laid out as the Photo page of DaVinci Resolve 21 (the author's choice, Q1): the albums and the stills of the
 * project at the left, the viewer in the middle, which the LightBox replaces, the inspector with its tabs Raw, Photo, Beauty,
 * Effects and File at the right, and the videostrip of the album at the foot, in the place of a timeline.
 *
 * What it changes goes through the operations of photos (`photos.ts`), each gesture one transaction, so the one undo of the
 * engine takes it back. The engine draws the photos: the current one on the timeline monitor in place of its timeline
 * (`viewer.photo`), given back as the page is left, and the thumbnails of the videostrip and the LightBox (`photo.thumbnail`).
 * Photos are imported from Apple Photos or a folder by the shell (`PhotoImport`). The keys are those of Lightroom's Library
 * (`photoKey`). The crop tool (R) crops and straightens the current photo on the viewer (`useCropTool`), and `\` compares it with
 * its own file or another version, side by side or split (`viewer.photo` `compare`). The settings of the current photo are copied
 * and pasted onto the photos chosen, synced onto the others chosen, or reset, each part chosen in a dialog (`paste_photo_settings`,
 * one step to undo); and the photos chosen, or those of the album, are exported into a folder that the shell asks for (`photo.export`,
 * where the shell offers it: not in a browser). A new engine is a new page.
 *
 * The tools of the photo tiers (spec of 2026-11-27 §17.1): the layers of the current version are a panel beside the albums and the
 * presets, and the layer chosen there is the page's (for the tools and the Photo tab); while the photo is edited the viewer has the
 * tool bar at its left and the options of the tool above it, and the tool chosen is bound on the photo shown as it is
 * (`usePhotoTool`), its keys winning over the page's while it is; the jobs on photos run beneath the viewer (`JobBar`).
 */
export function PhotoPage(props: Props) {
  return <PhotoSession key={props.session} {...props} />;
}

function PhotoSession({
  bridge, native, noticeOf, onRetry, session, revision, media, photos, albums, color, language, onProblem, onOpenInColor: openInColor,
  onOpenSettings,
}: Props) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  const keysHint = useId();
  const keysSaid = said.keys(shortcutOf('Alt'), shortcutOf('Ctrl+Shift+C'), shortcutOf('Ctrl+Shift+V'), shortcutOf('Ctrl+Shift+S'), shortcutOf('Ctrl+Shift+E'));
  const root = useRef<HTMLDivElement>(null);
  const keptPhoto = pageState(bridge, session, 'photo');
  const [album, setAlbum] = usePageState<string | null>(keptPhoto, 'album', null);
  const [selection, setSelection] = usePageState<Selection>(keptPhoto, 'selection', EMPTY_SELECTION);
  const [lightbox, setLightbox] = usePageState(keptPhoto, 'lightbox', false);
  const [filter, setFilter] = usePageState<LightBoxFilter>(keptPhoto, 'filter', NO_FILTER);
  const [tab, setTab] = usePageState<InspectorTab>(keptPhoto, 'tab', 'file');
  // What the left of the page shows: the albums and the stills, the presets, or the layers.
  const [side, setSide] = usePageState<Side>(keptPhoto, 'side', 'albums');
  // The preset that the pointer rests on in the Presets panel, which the viewer shows on the photo meanwhile.
  const [trying, setTrying] = useState<string | null>(null);
  // What is said of the last import, until it is put away; the photos that removing from the project asks about.
  const [note, setNote] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string[] | null>(null);
  // The dialog of Copy, Sync or Reset Settings that is open, and what it chooses; the settings copied last; the dialog of an export.
  const [partsDialog, setPartsDialog] = useState<{ kind: PartsDialog; parts: SettingsParts } | null>(null);
  const [copied, setCopied] = useState<CopiedSettings | null>(() => copiedOf(bridge, session));
  const [exporting, setExporting] = useState(false);
  const exports = useMemo(() => photoExportsOf(bridge), [bridge]);
  // Media imported, whose stills become photos once the copy has it: into the album that was shown.
  const [imported, setImported] = useState<{ added: string[]; revision: number; album: string | null } | null>(null);

  const thumbnails = useMemo(() => new Thumbnails(bridge), [bridge]);
  // The thumbnails of photos as the engine draws them; where it cannot, the stills of their files: those of the media pool in the
  // filmstrip, larger ones in the LightBox and the viewer. They are drawn through the project's colour management: another one
  // draws them all again.
  const colour = useMemo(() => JSON.stringify(color ?? null), [color]);
  const stills = useMemo(() => new StillPictures(bridge, STILL_HEIGHT), [bridge]);
  const stripThumbnails = useMemo(() => new PhotoThumbnails(bridge, STRIP_HEIGHT, still => thumbnails.at(still, 0), colour), [bridge, thumbnails, colour]);
  const lightboxThumbnails = useMemo(() => new PhotoThumbnails(bridge, LIGHTBOX_HEIGHT, still => stills.picture(still), colour), [bridge, stills, colour]);
  const viewerThumbnails = useMemo(() => new PhotoThumbnails(bridge, VIEWER_HEIGHT, still => stills.picture(still), colour), [bridge, stills, colour]);
  const reader = useMemo(() => new MetadataReader(bridge), [bridge]);

  const mediaById = useMemo(() => new Map(media.map(each => [each.id, each])), [media]);
  // An album that is gone (deleted, or its making undone) leaves All Photos shown.
  const shownAlbum = album !== null && albums.some(each => each.id === album) ? album : null;
  const albumName = albums.find(each => each.id === shownAlbum)?.name ?? null;
  // Open in Color page, from the bar and from the Photo tab of an adjustment layer: the Color page grades the photo, or that layer of
  // it, among the photos of the album given, else of the album shown (the Photo tab knows of none).
  const onOpenInColor = useMemo(() => (openInColor === undefined ? undefined
    : (photo: string, given: string | null, layer?: string) => openInColor(photo, given ?? shownAlbum, layer)), [openInColor, shownAlbum]);
  const inAlbum = useMemo(() => photosOf(photos, albums, shownAlbum), [photos, albums, shownAlbum]);
  const inLightBox = useMemo(() => inAlbum.filter(photo => passes(photo, filter)), [inAlbum, filter]);
  // The photos that the keys go along: those of the LightBox where it is shown, else those of the videostrip.
  const shownIds = useMemo(() => (lightbox ? inLightBox : inAlbum).map(photo => photo.id), [lightbox, inLightBox, inAlbum]);
  const albumIds = useMemo(() => new Set(shownIds), [shownIds]);
  const chosenIds = useMemo(() => selection.ids.filter(id => albumIds.has(id)), [selection.ids, albumIds]);
  const chosenSet = useMemo(() => new Set(chosenIds), [chosenIds]);
  // The current photo: the one clicked last, while it is chosen or nothing is; else the last one chosen.
  const current = selection.focus !== null && albumIds.has(selection.focus) && (chosenIds.length === 0 || chosenIds.includes(selection.focus))
    ? selection.focus : chosenIds.at(-1) ?? null;
  const currentPhoto = inAlbum.find(photo => photo.id === current) ?? null;
  const currentMedia = currentPhoto === null ? undefined : mediaById.get(currentPhoto.media);
  // The still that the current version of the photo shows: another file's where it starts from one.
  const currentPicture = currentPhoto === null ? undefined : mediaById.get(pictureOf(currentPhoto));
  const shownAlbumOf = albums.find(each => each.id === shownAlbum) ?? null;
  const currentLook = currentPhoto === null ? null : lookKey(currentPhoto, currentPicture, colour);
  const fallback = useMemo(() => (currentPhoto === null ? null : viewerThumbnails.request(currentPhoto, currentPicture)), [viewerThumbnails, currentLook]);
  // What the keys and the File tab change: the photos chosen, or the current one.
  const targets = useMemo(() => chosenIds.length > 0 ? inAlbum.filter(photo => chosenSet.has(photo.id)) : currentPhoto === null ? [] : [currentPhoto], [chosenIds, chosenSet, inAlbum, currentPhoto]);
  // The layer chosen in the Layers panel, of the current version of the current photo: none where it is gone, or another photo is
  // current.
  const [layer, setLayer] = usePageState<string | null>(keptPhoto, 'layer', null);
  const lastPhoto = useRef(current);
  useEffect(() => {
    if (lastPhoto.current !== current) setLayer(null);
    lastPhoto.current = current;
  }, [current, setLayer]);
  const layers = (currentPhoto === null ? undefined : currentPhoto.versions[currentPhoto.version]?.layers) ?? NO_LAYERS;
  const chosenLayer = layer !== null && layers.some(each => each.id === layer) ? layer : null;

  const previousStrip = useRef({ album: shownAlbum, ids: shownIds, current });
  const returnToCard = useRef(false);
  useEffect(() => {
    const previous = previousStrip.current;
    previousStrip.current = { album: shownAlbum, ids: shownIds, current };
    if (current !== null) {
      if (chosenIds.length !== selection.ids.length || current !== selection.focus) {
        setSelection({ ids: chosenIds, focus: current, anchor: current });
      }
      return;
    }
    if (!shownIds.length) {
      returnToCard.current = false;
      if (selection.ids.length || selection.focus !== null) setSelection(EMPTY_SELECTION);
      return;
    }
    const index = previous.album === shownAlbum && previous.current !== null ? previous.ids.indexOf(previous.current) : 0;
    const next = shownIds[Math.min(shownIds.length - 1, Math.max(0, index))];
    setSelection({ ids: [next], focus: next, anchor: next });
  }, [current, shownAlbum, shownIds, selection]);

  const live = useRef(true);
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);

  // The crop tool, on the viewer of the current photo; and the comparison of it with a look before it (Lightroom's Before/After).
  const [cropping, setCropping] = useState(false);
  const [comparing, setComparing] = useState<Comparing>({ on: false, layout: 'split', before: 'original' });
  const croppingNow = cropping && !lightbox && currentPhoto !== null;
  // The LightBox shown leaves the crop tool, keeping what it did.
  useEffect(() => { if (lightbox) setCropping(false); }, [lightbox]);
  // A version compared with that is gone leaves the file compared with.
  const before: PhotoBefore = typeof comparing.before === 'object' && (currentPhoto === null || comparing.before.version >= currentPhoto.versions.length)
    ? 'original' : comparing.before;
  const compare: PhotoCompare | null = comparing.on && !croppingNow && native ? { before, layout: comparing.layout } : null;
  const compareKey = compare === null ? '' : JSON.stringify(compare);
  // While cropping, the photo is shown again as its canvas changes: another version, a quarter turn, another file.
  const cropFrame = croppingNow && currentPhoto !== null ? currentPhoto.versions[currentPhoto.version]?.frame : undefined;
  const cropKey = croppingNow && currentPhoto !== null ? `${currentPhoto.version}/${(cropFrame?.turns ?? 0) % 2}/${pictureOf(currentPhoto)}` : '';
  // A preset that the pointer rests on is shown on the photo as it is, not while it is cropped or compared.
  const tried = trying !== null && side === 'presets' && cropKey === '' && compare === null ? trying : null;

  // The current photo, shown by the timeline monitor in place of its timeline where the engine has a view, as it is, uncropped
  // while it is cropped, or compared; the answer to the last asking is the one that counts. Leaving the page gives the monitor its
  // timeline back.
  const [shown, setShown] = useState<ShownPhoto>({ state: 'none' });
  const asking = useRef(0);
  const everShown = useRef(false);
  useEffect(() => {
    if (!native || current === null) return;
    const turn = ++asking.current;
    const photo = current;
    setShown({ state: 'showing', photo });
    const how = {
      ...(cropKey !== '' ? { uncropped: true } : {}), ...(compare !== null ? { compare } : {}), ...(tried !== null ? { preset: { preset: tried } } : {}),
    };
    callEngine(bridge, 'viewer.photo', { photo, ...how }, { expectedSession: session }).then((answer) => {
      if (!live.current || turn !== asking.current) return;
      everShown.current = true;
      setShown({ state: 'shown', photo, answer });
    }, (failure: unknown) => {
      if (!live.current || turn !== asking.current) return;
      setShown({ state: 'failed', photo, message: failure instanceof Error ? failure.message : String(failure) });
    });
  }, [bridge, session, native, current, cropKey, compareKey, tried]);
  useEffect(() => () => {
    if (asking.current > 0) void callEngine(bridge, 'viewer.photo', { photo: null }, { expectedSession: session }).catch(() => {});
  }, [bridge, session]);
  const viewport = (asked: Record<string, unknown>) => {
    void callEngine(bridge, 'view.viewport', { monitor: 'timeline', ...asked }, { expectedSession: session }).catch(() => {});
  };
  // A comparison is a picture of the view's own size: it is seen fitted.
  useEffect(() => { if (compareKey !== '') viewport({ mode: 'fit' }); }, [compareKey !== '']);
  // Whether the picture shown is a draft, the LUTs that it lacks, and whether pixels of its layers cannot be read: asked again as
  // the project changes, and once the sharp picture has followed.
  const [status, setStatus] = useState<{ photo: string; draft: boolean; missing: MissingLut[]; missingPixels: boolean; error?: string | undefined } | null>(null);
  useEffect(() => {
    if (shown.state === 'shown') {
      setStatus({
        photo: shown.photo, draft: shown.answer.draft === true, missing: shown.answer.missing_luts ?? [], missingPixels: shown.answer.missing_pixels === true,
      });
    }
  }, [shown]);
  const shownPhoto = shown.state === 'shown' ? shown.photo : null;
  useEffect(() => {
    if (!native || shownPhoto === null) return undefined;
    let over = false;
    const ask = () => callEngine(bridge, 'viewer.photo', {}, { expectedSession: session }).then((answer) => {
      if (!over && live.current && answer.photo === shownPhoto) {
        setStatus({ photo: shownPhoto, draft: answer.draft === true, missing: answer.missing_luts ?? [], missingPixels: answer.missing_pixels === true, error: answer.error });
      }
    }, () => {});
    void ask();
    const later = setTimeout(() => { void ask(); }, SETTLED_MS);
    return () => { over = true; clearTimeout(later); };
  }, [bridge, session, native, shownPhoto, revision]);
  const told = useRef({ onProblem, words });
  told.current = { onProblem, words };
  const refused = useCallback((failure: unknown) => {
    if (!live.current) return;
    const data = failure instanceof EngineError && failure.data !== null && typeof failure.data === 'object' ? failure.data as { reason?: unknown } : null;
    // A change that changes nothing, as a key pressed again before the copy was told of the first, is no problem.
    if (data?.reason === 'empty') return;
    const { words: catalogue, onProblem: say } = told.current;
    if (data?.reason === 'empty_layer') {
      say(catalogue.hint.studio.photoJobs['The selection contains no pixels on this layer.'], failure);
      return;
    }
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

  // The jobs on photos of this connection, beneath the viewer; and the tool of the page, bound on the current photo while the
  // timeline monitor shows it as it is (not the LightBox, the crop tool or a comparison).
  const jobs = useJobs({ bridge, session, onFailure: refused });
  const toolWords = words.label.studio.photoTools;
  const bindable = native && !lightbox && !croppingNow && compare === null && shown.state === 'shown' && shown.photo === current;
  const adding = useRef<{ photo: string; before: Set<string> } | null>(null);
  useEffect(() => {
    const pending = adding.current;
    if (!pending || current !== pending.photo) { adding.current = null; return; }
    const made = layers.find(layer => layer.content.kind === 'pixel' && !pending.before.has(layer.id));
    if (made) { adding.current = null; setLayer(made.id); setSide('layers'); }
  }, [layers, current, setLayer, setSide]);
  const tool = usePhotoTool({
    bridge, session, photo: current, enabled: bindable, layers, layer: chosenLayer, words: toolWords, jobs, onFailure: refused,
    onApply: async ops => {
      const op = ops[0];
      if (ops.length !== 1 || op.op !== 'add_layer') return apply(ops);
      if (op.photo !== current) return false;
      const labels = words.label.studio.photoLayers;
      const name = op.layer.name || numberedName(labels.Layer, namesOf(layers, labels));
      adding.current = { photo: op.photo, before: new Set(layers.map(layer => layer.id)) };
      const ok = await apply([{ ...op, layer: { ...op.layer, id: '', name } }]);
      if (!ok) adding.current = null;
      return ok;
    },
    // Copy Merged by its key while a tool is bound (Ctrl+Shift+C), as by the Select menu: into the page's clipboard of layers.
    onCopied: (copied, from) => {
      const source = photos.find(each => each.id === from);
      if (source !== undefined) keepMergedLayer(bridge, session, source, mediaById.get(pictureOf(source)), copied);
    },
  });
  const toolTakes = useRef(tool.takes);
  toolTakes.current = tool.takes;

  const openAlbum = (id: string | null) => {
    if (id === shownAlbum) return;
    setAlbum(id);
    setSelection(EMPTY_SELECTION);
  };
  // Select ▸ Color Range, above the view where the crop panel goes, while the photo is shown as it is (its picker samples it there);
  // and a job that lacks the model it needs opens the AI models of the settings.
  const [ranging, setRanging] = useState(false);
  const viewer = useRef<HTMLElement>(null);
  // A bound photo tool owns native pointer events until it is dismissed. Navigation
  // takes them only when the viewer is free, just as it does when grading a photo.
  useViewerInput({
    bridge, session, native, viewer, photo: current, timeline: null, loaded: bindable && !tool.chosen && !ranging,
    observeViewport: false, pointerHandoff: (bindable && !!tool.chosen && !tool.needsLayer) || ranging || croppingNow,
    tool: 'none', selection: null, intention: 0, onMenu: () => {}, onWindowState: () => {},
    comparison: { splitting: false, pointerCursor: null, handlePointer: () => {}, resetPointer: () => {} },
  });
  useEffect(() => { if (!tool.available) setRanging(false); }, [tool.available]);
  useModelPrompt(jobs.jobs, onOpenSettings);
  const rangePanel = ranging && currentPhoto !== null ? <ColorRangeDialog bridge={bridge} session={session} photo={currentPhoto} control={tool}
    onClose={() => setRanging(false)} onFailure={refused} /> : null;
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
      const answer = await bridge.importFiles({ language, stills: true });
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
    returnToCard.current = Boolean(document.activeElement?.closest('.photo-card'));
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
  const canMove = useMemo(() => {
    const ids = targets.map(photo => photo.id);
    return { earlier: !!shownAlbumOf && moveWithin(shownAlbumOf, ids, 'earlier') !== null,
      later: !!shownAlbumOf && moveWithin(shownAlbumOf, ids, 'later') !== null };
  }, [shownAlbumOf, targets]);
  // Photos dropped on the videostrip of an album: moved there, or put in there where it does not hold them.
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

  // Settings pasted onto photos: one `paste_photo_settings`, one step to undo however many photos.
  const pasteOnto = (onto: readonly Photo[], settings: PastedSettings) => {
    if (onto.length === 0 || !settingsGiven(settings)) return;
    send([pastePhotoSettings(onto.map(photo => photo.id), settings) as unknown as Op]);
  };
  const paste = () => { if (copied !== null) pasteOnto(targets, copied.settings); };
  // Sync goes from the current photo onto the others chosen.
  const syncTargets = currentPhoto === null ? [] : targets.filter(photo => photo.id !== currentPhoto.id);
  const canSync = syncTargets.length > 0;
  const canExport = bridge.exportPhotos !== undefined && (targets.length > 0 || inAlbum.length > 0);
  const settled = (kind: PartsDialog, parts: SettingsParts) => {
    setPartsDialog(null);
    keepParts(kind, parts);
    if (kind === 'reset') {
      pasteOnto(targets, resetSettings(parts));
      return;
    }
    if (currentPhoto === null) return;
    const settings = settingsOf(currentPhoto, uprightSize(currentPicture), parts);
    if (kind === 'sync') {
      pasteOnto(syncTargets, settings);
      return;
    }
    const kept = { from: currentPhoto.id, parts, settings, session };
    keepCopied(bridge, kept);
    setCopied(kept);
    setNote(said.settings.copied);
  };

  // The keys, read at each press with what is shown then.
  const chosenForRemoval = useRef(false);
  chosenForRemoval.current = chosenIds.length > 0;
  // Rating keys can arrive before the previous project notification. Compare with the pending
  // settings, keeping them until the project copy catches up with the transaction's revision.
  const marks = useRef(new Map<string, { value: Pick<Photo, 'rating' | 'flag' | 'label'>; until: number }>());
  useEffect(() => {
    for (const [id, mark] of marks.current) if (revision >= mark.until) marks.current.delete(id);
  }, [revision]);
  const run = useRef<(command: PhotoCommand) => boolean>(() => false);
  run.current = (command) => {
    const currentTargets = targets.map(photo => ({ ...photo, ...marks.current.get(photo.id)?.value }));
    const set = (settings: Parameters<typeof settingOps>[1]) => {
      if (!currentTargets.length) return false;
      const ops = settingOps(currentTargets, settings);
      if (!ops.length) return true;
      const issued = currentTargets.map(photo => {
        const mark = { until: Infinity, value: {
          rating: settings.rating ?? photo.rating, flag: settings.flag ?? photo.flag,
          label: settings.label === undefined ? photo.label : settings.label,
        } };
        marks.current.set(photo.id, mark);
        return { id: photo.id, mark };
      });
      void edit(ops).then(answer => {
        for (const { id, mark } of issued) {
          if (marks.current.get(id) !== mark) continue;
          if (answer) mark.until = answer.revision;
          else marks.current.delete(id);
        }
      });
      return true;
    };
    switch (command.kind) {
      case 'rating': return set({ rating: command.rating });
      case 'flag': return set({ flag: command.flag });
      case 'label': return set({ label: toggledLabel(currentTargets, command.label) });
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
      case 'crop':
        if (currentPhoto === null) return false;
        if (croppingNow) setCropping(false);
        else { setLightbox(false); setCropping(true); }
        return true;
      case 'compare':
        if (croppingNow || currentPhoto === null) return false;
        setComparing(old => ({ ...old, on: !old.on }));
        return true;
      case 'history':
        history(command.method);
        return true;
      case 'copySettings':
        if (currentPhoto === null) return false;
        setPartsDialog({ kind: 'copy', parts: keptParts('copy') });
        return true;
      case 'pasteSettings':
        if (copied === null || targets.length === 0) return false;
        paste();
        return true;
      case 'syncSettings':
        if (!canSync) return false;
        setPartsDialog({ kind: 'sync', parts: keptParts('sync') });
        return true;
      case 'export':
        if (!canExport) return false;
        setExporting(true);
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
      // The keys that a tool bound on the photo takes are its own: the page's yield to them.
      const command = photoKey(key, each => toolTakes.current(event.target, each));
      if (command?.kind === 'remove') {
        // A photo can be removed by the keys only from an explicit choice in its list.
        if (event.repeat || !(event.target instanceof Element)
          || !event.target.closest('.photo-strip-list, .photo-grid') || !chosenForRemoval.current) return;
      }
      if (command !== null && run.current(command)) event.preventDefault();
    };
    window.addEventListener('keydown', down);
    return () => window.removeEventListener('keydown', down);
  }, []);
  // Where the keyboard is on a photo, it goes with the current one as the keys move it.
  useEffect(() => {
    const active = document.activeElement;
    if (current === null || !(active instanceof HTMLElement)) return;
    const removed = returnToCard.current && active === document.body;
    returnToCard.current = false;
    if (!removed && !active.matches('.photo-card')) return;
    root.current?.querySelector<HTMLElement>(`${lightbox ? '.photo-grid' : '.photo-strip-list'} [data-photo="${current}"]`)?.focus();
  }, [current, lightbox]);

  const crop = useCropTool({
    bridge, session, revision, native, on: croppingNow, photo: currentPhoto, picture: currentPicture,
    answer: shown.state === 'shown' && shown.photo === current ? shown.answer : null,
    onEdit: send, onFailure: refused, onDone: () => setCropping(false),
  });
  // While the photo is edited (the viewer shows it, the crop tool is off), the tool bar at the left of the view and the options of
  // the tool above it, with why the tool was refused or let go, or that it needs a layer.
  const editing = !lightbox && currentPhoto !== null && !croppingNow;
  const selecting = currentPhoto?.versions[currentPhoto.version]?.selection !== undefined;
  const toolNote = compare !== null ? words.hint.studio.photoJobs['Exit comparison to use editing tools.']
    : tool.stopped !== null ? words.hint.studio.photoJobs[reasonHint(tool.stopped.reason)].replace('{key}', shortcutOf('Alt'))
    : selecting && tool.chosen?.kind === 'move' ? words.hint.studio.photoJobs['Move affects the entire layer, including pixels outside the selection.']
    : selecting && tool.chosen?.kind === 'patch' ? words.hint.studio.photoJobs['Draw a new patch outline. The current selection is ignored.']
    : tool.needsLayer && layers.length === 0 ? words.label.studio.addPixelsFirst
      : tool.needsLayer ? words.hint.studio.photoTools['Choose a layer in the Layers panel for this tool.'] : null;
  useEffect(() => bridge.onEvent(event => {
    if (event.kind !== 'notification' || event.session !== session || event.method !== 'view.pointer') return;
    const pointer = event.params as { monitor?: string; kind?: string };
    if (pointer.monitor === 'timeline' && pointer.kind === 'down' && !lightbox) viewer.current?.focus({ preventScroll: true });
  }), [bridge, session, lightbox]);
  const toolBar = editing ? <ToolBar tool={tool.chosen?.kind ?? null} onTool={kind => tool.pick(kind)} disabled={!tool.available} /> : null;
  const toolOptions = editing ? <>
    <ToolOptions tool={tool.chosen?.kind ?? null} options={tool.chosen?.options ?? null} onOptions={tool.setOptions}
      onAction={(action) => { void tool.action(action); }} control={tool} jobs={jobs} />
    {(tool.chosen || toolNote !== null) && <div className="caption photo-tool-note" role="status">
      {toolNote !== null && <span data-test="tool-note" title={tool.stopped?.message}>{toolNote}
        {tool.stopped?.message && ['layer_hidden', 'layer_locked'].includes(tool.stopped.reason) &&
          <span lang="en"> · {tool.stopped.message}</span>}
      </span>}
    </div>}
  </> : null;
  const empty = photos.length === 0 ? said.noPhotos : shownAlbum !== null && inAlbum.length === 0 ? said.emptyAlbum : said.noPhoto;
  const settingsLabels = labels.settings;
  const removeWords = shownAlbum !== null ? labels.removeFromAlbum : labels.removePhotos;
  return <div ref={root} onChange={event => { if (event.target instanceof HTMLSelectElement && event.target.matches(':focus:not(:focus-visible)')) event.target.blur(); }} className="studio-body photo-page"  data-test="photo-page" data-lightbox={lightbox || undefined}>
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
      <PhotoExportStatus exports={exports} mediaById={mediaById} photos={photos} />
      <span className="photo-gap" />
      <SelectMenu bridge={bridge} session={session} control={tool} photo={currentPhoto} picture={currentPicture} layers={layers} layer={chosenLayer}
        onColorRange={() => setRanging(true)} onFailure={refused} />
      <PhotoMenu photo={currentPhoto?.id ?? null} picture={currentPicture} jobs={jobs} />
      <span className="photo-tool-group" role="group" aria-label={settingsLabels.copyTitle}>
        <button type="button" className="photo-tool" disabled={currentPhoto === null} aria-label={settingsLabels.copy}
          title={`${settingsLabels.copy} (${shortcutOf('Ctrl+Shift+C')})`} onClick={() => run.current({ kind: 'copySettings' })} data-test="settings-copy">
          <Copy size={14} aria-hidden="true" />
        </button>
        <button type="button" className="photo-tool" disabled={copied === null || targets.length === 0} aria-label={settingsLabels.paste}
          title={`${settingsLabels.paste} (${shortcutOf('Ctrl+Shift+V')})`} onClick={paste} data-test="settings-paste">
          <ClipboardPaste size={14} aria-hidden="true" />
        </button>
        <button type="button" className="photo-tool" disabled={!canSync} aria-label={settingsLabels.sync}
          title={`${settingsLabels.sync} (${shortcutOf('Ctrl+Shift+S')})`} onClick={() => run.current({ kind: 'syncSettings' })} data-test="settings-sync">
          <RefreshCw size={14} aria-hidden="true" />
        </button>
        <button type="button" className="photo-tool" disabled={targets.length === 0} aria-label={settingsLabels.reset} title={settingsLabels.reset}
          onClick={() => setPartsDialog({ kind: 'reset', parts: keptParts('reset') })} data-test="settings-reset">
          <RotateCcw size={14} aria-hidden="true" />
        </button>
      </span>
      {bridge.exportPhotos !== undefined && <button type="button" className="photo-tool" disabled={!canExport}
        title={`${labels.export.open} (${shortcutOf('Ctrl+Shift+E')})`} onClick={() => run.current({ kind: 'export' })} data-test="export-open">
        <ImageDown size={14} aria-hidden="true" /><span>{labels.export.open}</span>
      </button>}
      <button type="button" className="photo-tool" disabled={!canMove.earlier} aria-label={labels.moveEarlier}
        title={`${labels.moveEarlier} (${shortcutOf('Alt+←')})`} onClick={() => reorder('earlier')} data-test="move-earlier">
        <ArrowLeft size={14} aria-hidden="true" />
      </button>
      <button type="button" className="photo-tool" disabled={!canMove.later} aria-label={labels.moveLater}
        title={`${labels.moveLater} (${shortcutOf('Alt+→')})`} onClick={() => reorder('later')} data-test="move-later">
        <ArrowRight size={14} aria-hidden="true" />
      </button>
      <span className="photo-keys" title={keysSaid} aria-hidden="true"><Keyboard size={14} /></span>
      <p id={keysHint} className="sr-only">{keysSaid}</p>
      <button type="button" className="photo-tool" disabled={targets.length === 0} title={`${removeWords} (${shortcutOf(deletingKey())})`}
        onClick={() => remove(targets.map(photo => photo.id))} data-test="remove-photos">
        <ImageMinus size={14} aria-hidden="true" /><span>{removeWords}</span>
      </button>
      {onOpenInColor && <button type="button" className="photo-tool" disabled={currentPhoto === null} title={words.label.studio.colorPage.photos.openInColor}
        onClick={() => { if (currentPhoto !== null) onOpenInColor(currentPhoto.id, shownAlbum); }} data-test="open-in-color">
        <Palette size={14} aria-hidden="true" /><span>{words.label.studio.colorPage.photos.openInColor}</span>
      </button>}
    </div>
    <div className="photo-side">
      <div className="photo-tabs photo-side-tabs" role="tablist" aria-label={`${labels.albums}, ${labels.presets.tab}, ${toolWords.Layers}`}
        onKeyDown={(event) => {
          if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
          event.preventDefault();
          const next = SIDES[(SIDES.indexOf(side) + (event.key === 'ArrowRight' ? 1 : SIDES.length - 1)) % SIDES.length];
          setSide(next);
          root.current?.querySelector<HTMLElement>(`[data-side="${next}"]`)?.focus();
        }}>
        {SIDES.map(each => <button key={each} type="button" role="tab" id={`${keysHint}-side-${each}`}
          aria-selected={side === each} aria-controls={`${keysHint}-side-panel`} tabIndex={side === each ? 0 : -1} data-side={each}
          onClick={() => { setSide(each); if (each !== 'presets') setTrying(null); }} data-test={`side-tab-${each}`}>
          {each === 'albums' ? labels.albums : each === 'presets' ? labels.presets.tab : toolWords.Layers}
        </button>)}
      </div>
      <div className="photo-side-panel" role="tabpanel" id={`${keysHint}-side-panel`} aria-labelledby={`${keysHint}-side-${side}`}>
        {side === 'albums' ? <>
          <AlbumTree albums={albums} selected={shownAlbum} session={session} onSelect={openAlbum} onEdit={edit}
            onDropStills={addStills} onDropPhotos={dropPhotos} />
          <PhotoImport bridge={bridge} session={session} language={language} onProblem={onProblem} />
          <StillsList media={media} photos={photos} cache={thumbnails} session={session} album={albumName}
            onAdd={ids => addStills(shownAlbum, ids)} onImport={() => void importPhotos()} />
        </> : side === 'presets' ? <PresetsPanel bridge={bridge} session={session} revision={revision} language={language} photo={currentPhoto}
          picture={currentPicture} colour={colour} targets={targets} onTry={setTrying} onProblem={onProblem} />
          : <LayersPanel bridge={bridge} session={session} revision={revision} photo={currentPhoto} look={currentLook} media={currentPicture}
            selected={chosenLayer} onSelected={setLayer} onEdit={send} onApply={apply} onProblem={refused} tool={tool} jobs={jobs} />}
      </div>
    </div>
    <section ref={viewer} tabIndex={-1} className="photo-center" aria-label={lightbox ? labels.lightbox : labels.viewer}>
      {lightbox
        ? <LightBox photos={inLightBox} total={inAlbum.length} empty={photos.length === 0 ? said.noPhotos : said.emptyAlbum} media={mediaById}
          thumbnails={lightboxThumbnails} chosen={chosenSet} current={current} session={session} filter={filter} onFilter={setFilter} dragged={dragged}
          onPick={pick} onOpen={openPhoto} />
        : <PhotoViewer bridge={bridge} native={native} photo={currentPhoto} name={currentMedia?.name ?? ''} shown={shown}
          active={shown.state === 'shown' || (shown.state === 'showing' && everShown.current)} notice={noticeOf('timeline')} onRetry={onRetry}
          fallback={fallback} empty={empty} onFit={() => viewport({ mode: 'fit' })}
          onActualSize={() => viewport({ mode: 'scale', scale: 1, center: { x: 0.5, y: 0.5 } })}
          cropping={croppingNow} onCrop={() => run.current({ kind: 'crop' })} cropPanel={croppingNow ? <CropPanel tool={crop} /> : rangePanel}
          comparing={{ ...comparing, before }} onCompare={setComparing}
          status={status !== null && status.photo === current ? status : null} toolBar={toolBar} toolOptions={toolOptions} />}
      <JobBar jobs={jobs.jobs} bridge={bridge} session={session} onCancel={jobs.cancel} onDismiss={jobs.dismiss}
        onModels={onOpenSettings === undefined ? undefined : model => onOpenSettings('ai', model)} />
    </section>
    <PhotoInspector tab={tab} onTab={setTab} bridge={bridge} session={session} revision={revision} look={currentLook} photo={currentPhoto}
      media={currentMedia} picture={currentPicture} mediaById={mediaById} chosen={targets} reader={reader} onEdit={send} onApply={apply}
      onProblem={refused} layer={chosenLayer} onLayer={setLayer} onOpenInColor={onOpenInColor} tool={tool} jobs={jobs} />
    <Filmstrip photos={inAlbum} media={mediaById} thumbnails={stripThumbnails} chosen={chosenSet} current={current} session={session}
      dragged={dragged} onPick={pick} onOpen={openPhoto} onDropPhotos={shownAlbumOf === null ? undefined : dropOnStrip} describedBy={keysHint} />
    {partsDialog !== null && <SettingsDialog kind={partsDialog.kind} parts={partsDialog.parts}
      onParts={parts => setPartsDialog(old => (old === null ? old : { ...old, parts }))} photo={currentPhoto}
      onConfirm={parts => settled(partsDialog.kind, parts)} onClose={() => setPartsDialog(null)} />}
    {exporting && <ExportDialog sets={{ chosen: chosenIds.length > 0 ? targets : [], album: inAlbum, inAlbum: shownAlbum !== null }}
      exports={exports} session={session} language={language} onClose={() => setExporting(false)} />}
    {removing !== null && <Sheet title={labels.removePhotosTitle} onClose={() => setRemoving(null)} foot={<>
      <button type="button" className="btn" onClick={() => setRemoving(null)} data-first>{words.label.cancel}</button>
      <button type="button" className="btn btn-bad" onClick={confirmRemove} data-test="confirm-remove">{labels.removeConfirm}</button>
    </>}>
      <p data-test="confirm-remove-words">{said.removePhotos} ({removing.length})</p>
    </Sheet>}
  </div>;
}

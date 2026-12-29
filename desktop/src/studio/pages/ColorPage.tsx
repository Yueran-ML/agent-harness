import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { pageState, usePageState } from '../pageState';
import { createPortal } from 'react-dom';
import { Expand, Film, FolderOpen, GalleryHorizontalEnd, Images, Layers3, Maximize2, Minimize2, Workflow } from 'lucide-react';
import { keyOf } from '../../app/keys';
import { useWords } from '../../app/locale';
import { onMac, shortcutOf } from '../../app/system';
import type { EngineBridge } from '../../bridge';
import {
  callEngine, EngineError, keptColor, type ClipTrack, type ColorSettings, type Group, type Media, type Photo, type PhotoAlbum, type TimelineTransportState,
  type Timeline as TimelineModel,
} from '../engine';
import { editingAllowed, inStudio, useStudioKeys } from '../keys';
import { MonitorPane } from '../MonitorPane';
import { Thumbnails } from '../media/Thumbnails';
import { clockOf, rateOf, timecode } from '../timecode';
import type { MonitorControls } from '../useMonitor';
import { Viewer, type ViewerNotice } from '../Viewer';
import { useTimelineLoad } from './useTimelineLoad';
import { LutBrowser, type RevealedLut } from '../color/LutBrowser';
import type { PreviewPlace } from '../color/lutPreview';
import { setNodeLut } from '../color/luts';
import { useFavoriteLuts, useLutLibrary } from '../color/useLuts';
import { mediaColorItems } from '../media/colorMenu';
import { ViewerOptions } from '../color/ViewerOptions';
import type { NodeLuts } from '../color/NodeEditor';
import {
  CLIP_FILTERS, currentClip, gradeOf, keptBy, levelsOf, numberedClips, shownClips, sourceFrameAt, stepClip,
  type ClipFilter, type GradeLevel,
} from '../color/clips';
import { MiniTimeline } from '../color/MiniTimeline';
import { NodeEditor } from '../color/NodeEditor';
import { useColorPageGrades } from '../color/useColorPageGrades';
import { useShotMatch } from '../color/useShotMatch';
import { Palettes, type CenterPalette, type LeftPalette, type RightPanel } from '../color/Palettes';
import { CameraRawPalette } from '../color/CameraRawPalette';
import { RawTab } from '../photo/RawTab';
import { useColorScopes } from '../color/Scopes';
import { ThumbnailTimeline } from '../color/ThumbnailTimeline';
import { placeOf, type EditedNode } from '../color/useNodeEdit';
import { keyClockOf, keyRunsOf } from '../color/keyFrames';
import { makeDefaultNode } from '../color/nodeEdits';
import { refusalText } from '../inspector/refusal';
import { useColorGallery } from '../color/Gallery';
import { appendNodeParams, appendNodeTargets, KEYFRAMES_USING } from '../color/stills';
import { WindowPalette, useWindows } from '../color/WindowPalette';
import { isComplete } from '../color/graph';
import { useViewerInput, VIEWER_ZOOM_CHOICES } from '../color/useViewerInput';
import type { ViewerTool } from '../engine';
import { useComparison, type Comparison } from '../color/useComparison';
import { ComparisonBar, comparisonMenuItems, splitMenu } from '../color/ComparisonBar';
import { CoveringMenu } from '../color/CoveringMenu';
import type { Menu } from '../color/ColorMenu';
import { PickerContext, usePickerHub } from '../color/pickers';
import { MagicMaskContext, useMagicMaskPage } from '../color/ai/magicMask/page';
import { QualifierPalette } from '../color/Qualifier';
import { KeyPalette } from '../color/KeyPalette';
import { TrackerPalette } from '../color/TrackerPalette';
import { useTracking } from '../color/useTracking';
import { EffectPageContext, useEffectPageOf, viewerTaker } from '../color/ai/effects/effectPage';
import { useViewerModes, type HighlightMode } from '../color/useViewerModes';
import { BypassButton } from '../BypassColor';
import { useGenerateLut } from '../color/generateLut';
import { useGradedThumbnails } from '../color/gradedThumbnails';
import { KeyframesPanel } from '../color/KeyframesPanel';
import { TIMELINE_CLOCK, type KeySpan } from '../color/keyTracks';
import { useKeyframeEditing } from '../color/useKeyframes';
import { PhotoStrip } from '../color/PhotoStrip';
import { usePhotoMonitor } from '../color/usePhotoMonitor';
import { albumChoices, pickPhotos, photoGrade, photosShown, photoTarget, stepPhoto, type PhotoSubject } from '../color/photoSubject';
import { PhotoThumbnails } from '../photo/PhotoPicture';
import { adjustLayerOf, filled, gradePlace, layerName, layersOf, warpedAbove } from '../photo/layers/layers';
import { layerGrade } from '../photos';
import '../color/color.css';
import '../photo/layers/layers.css';

/** Narrower than this, the left and center palettes are merged into one group (Reference Manual 20, p. 2976). */
export const MERGE_PALETTES_PX = 1280;

export type { MissingLut } from '../engine';
/** The state of the timeline monitor. */
type TimelineState = TimelineTransportState;

/**
 * How large the viewer is (pp. 2968–2969, 2993–2995): as laid out; Enhanced (Alt+F), over all that
 * lies beside and beneath it down to the palettes; Full page (Shift+F), over the palettes too; or
 * Cinema (P), over the whole window, its transport shown while the pointer is on it.
 */
export type ViewerMode = 'normal' | 'enhanced' | 'full' | 'cinema';
/** What lies at the top left, in the place of the gallery: one of three, or none (p. 2972). */
export type SidePanel = 'gallery' | 'luts' | 'pool';
/** The parts of the page that take the focus, the one that has it marked at its top edge (p. 2967). */
type Area = 'side' | 'viewer' | 'nodes' | 'thumbnails' | 'mini' | 'palettes';
/** What the timecode in the head of the viewer shows (p. 2993): the source timecode at first. */
type HeadTimecode = 'source' | 'record' | 'sourceFrame' | 'recordFrame';

const NO_GROUPS: readonly Group[] = [];
const NO_PHOTOS: readonly Photo[] = [];
const NO_ALBUMS: readonly PhotoAlbum[] = [];
/** How high the engine draws the thumbnails of the strip of photos (`photo.thumbnail`), as the Photo page's filmstrip. */
export const PHOTO_STRIP_HEIGHT = 90;

/** Whether the monitor plays in real time: it does unless a frame came late in the last second of playing. */
function useRealTime(state: TimelineState | null): 'stopped' | 'realtime' | 'dropping' {
  const seen = useRef({ late: 0, at: -Infinity });
  const [, redraw] = useState(0);
  const late = state?.late ?? 0;
  const playing = state?.playing ?? false;
  if (late > seen.current.late) seen.current.at = Date.now();
  seen.current.late = late;
  const dropping = playing && Date.now() - seen.current.at < 1000;
  useEffect(() => {
    if (!dropping) return undefined;
    const timer = setTimeout(() => redraw(count => count + 1), 1000);
    return () => clearTimeout(timer);
  }, [dropping, late]);
  return !playing ? 'stopped' : dropping ? 'dropping' : 'realtime';
}

/**
 * The Color page, laid out as DaVinci Resolve's (Reference Manual 20, pp. 2966–2977, and the
 * interaction reference, §1–2): the Interface toolbar at the top; beneath it the gallery (or the LUT
 * browser, or the media pool) at the left, the viewer of the timeline, and the node editor at the
 * right; then the thumbnail timeline and the mini-timeline; and the palettes at the foot.
 *
 * The viewer is the timeline monitor of the Cut and Edit pages, with its transport and its keys.
 * The current clip is the one at the playhead: its grade is in the node editor and its thumbnail is
 * outlined in orange. Up and Down go to the clip before and after it. Alt+F, Shift+F and P make the
 * viewer larger. The LUT browser (T18) puts LUTs on nodes; the Gallery (T26) keeps stills and
 * memories and applies their grades; the viewer wipes the frame against a still or a clip, or shows
 * a split screen (T27); the node editor shows the grade, and edits it from T16.
 */
export function ColorPage({
  bridge, native, session, revision, pool, media, timelines, groups = NO_GROUPS, selected, onSelect, timelineMonitor, noticeOf, onRetry, onProblem, color,
  nextId, project = '', language = 'en', photos = NO_PHOTOS, albums = NO_ALBUMS, photoSubject, onPhotoSubject,
}: {
  bridge: Pick<EngineBridge, 'call' | 'onEvent' | 'viewRect' | 'viewShow'> & Partial<Pick<EngineBridge, 'openLutFolder' | 'importStills' | 'exportStills' | 'exportLut'>>;
  native: boolean;
  session: number;
  revision: number;
  /** The media pool, which takes the place of the gallery when it is opened. */
  pool: ReactNode;
  media: readonly Media[];
  timelines: readonly TimelineModel[];
  groups?: readonly Group[];
  /** The timeline that the page shows and the timeline monitor plays. */
  selected: TimelineModel | null;
  onSelect: (timeline: string) => void;
  timelineMonitor: MonitorControls;
  noticeOf: (monitor: 'timeline') => ViewerNotice | null;
  onRetry: () => void;
  onProblem: (said: string, failure: unknown) => void;
  /** The colour management of the project, whose Color Viewer LUT the viewer's menu sets (T18). */
  color?: ColorSettings;
  /** The project's `next_id`: a grade without nodes is shown with the node 01 that the engine would add to it (T3d). */
  nextId?: number;
  /** The folder of the project, by which the memories of the Gallery are kept (T26). */
  project?: string;
  /** The language that the dialogs of the shell (Import and Export of stills) are titled in. */
  language?: string;
  /** The photos of the project and their albums, which the page grades in place of clips (Resolve 21). */
  photos?: readonly Photo[];
  albums?: readonly PhotoAlbum[];
  /**
   * What the page grades, as the studio keeps it from page to page (Open in Color page of the Photo page sets it): null for the
   * clips of the timeline, or the album and the photo; and how the page changes it. Without them the page keeps its own.
   */
  photoSubject?: PhotoSubject | null;
  onPhotoSubject?: (subject: PhotoSubject | null) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.colorPage;
  const said = words.hint.studio.colorPage;
  const page = useRef<HTMLDivElement>(null);
  const viewerElement = useRef<HTMLElement>(null);
  const keptPage = pageState(bridge, session, 'color-page');
  const keptTimeline = pageState(bridge, session, 'color-selection', selected?.id);
  const [viewerTool, setViewerTool] = useState<ViewerTool>('none');
  const [merged, setMerged] = useState(false);
  const [side, setSide] = usePageState<SidePanel | null>(keptPage, 'side', 'gallery');
  const [clipsOpen, setClipsOpen] = usePageState(keptPage, 'clipsOpen', true);
  const [miniOpen, setMiniOpen] = usePageState(keptPage, 'miniOpen', true);
  const [nodesOpen, setNodesOpen] = usePageState(keptPage, 'nodesOpen', true);
  const [nodesExpanded, setNodesExpanded] = usePageState(keptPage, 'nodesExpanded', false);
  const [filter, setFilter] = usePageState<ClipFilter>(keptPage, 'filter', 'all');
  const [viewerMode, setViewerMode] = useState<ViewerMode>('normal');
  const [area, setArea] = useState<Area>('viewer');
  const [headTimecode, setHeadTimecode] = usePageState<HeadTimecode>(keptPage, 'headTimecode', 'source');
  // The clip chosen last, which is current where it lies at the playhead with others; the selected clips together.
  const [chosen, setChosen] = usePageState<string | null>(keptTimeline, 'chosen', null);
  const [pickedClips, setChosenClips] = usePageState<ReadonlySet<string>>(keptTimeline, 'chosenClips', new Set());
  const anchor = useRef<string | null>(null);
  const [skipped, setSkipped] = usePageState<ReadonlySet<string>>(keptTimeline, 'skipped', new Set());
  const [pictures, setPictures] = usePageState<Record<string, number>>(keptTimeline, 'pictures', {});
  const [level, setLevel] = usePageState<GradeLevel>(keptPage, 'level', 'clip');
  // The node chosen in each grade shown, by level and clip (p. 3314: a clip keeps the node chosen in it last).
  const [nodes, setNodes] = usePageState<Record<string, string>>(keptTimeline, 'nodes', {});
  const [left, setLeft] = usePageState<LeftPalette>(keptPage, 'left', 'primaries');
  const [center, setCenter] = usePageState<CenterPalette>(keptPage, 'center', 'curves');
  const [last, setLast] = usePageState<'left' | 'center'>(keptPage, 'last', 'left');
  const [right, setRight] = usePageState<RightPanel>(keptPage, 'right', 'scopes');
  const [revealed, setRevealed] = useState<RevealedLut | null>(null);
  const thumbnails = useMemo(() => new Thumbnails(bridge), [bridge, session]);
  // What the page grades (Resolve 21): the clips of the timeline, or photos, the photos of an album in the place of its clips.
  const [ownSubject, setOwnSubject] = useState<PhotoSubject | null>(null);
  const subject = onPhotoSubject ? photoSubject ?? null : ownSubject;
  const setSubject = onPhotoSubject ?? setOwnSubject;
  const photoMode = subject !== null;
  const strip = useMemo(() => photosShown(photos, albums, subject ?? { album: null, photo: null }), [photos, albums, subject?.album, subject?.photo]);
  const currentPhoto = photoMode ? strip.current : null;
  // The adjustment layer of the current version whose grade the page grades in place of the photo's own, where the Photo tab opened
  // it on one: of the photo made current then, while that layer is there and adjusts. Highlight, Live Preview and the pickers are
  // of a photo's grade alone (the engine refuses them for a layer's): they are off on it.
  const shownLayer = currentPhoto !== null && subject !== null && subject.photo === currentPhoto.id ? adjustLayerOf(currentPhoto, subject.layer) : null;
  const onLayer = shownLayer !== null;
  const [chosenPhotos, setChosenPhotos] = usePageState<ReadonlySet<string>>(keptPage, 'chosenPhotos', new Set());
  const photoAnchor = useRef<string | null>(null);
  // The photos chosen are those of the strip shown; the current one is among them where none is.
  const chosenShown = useMemo(() => strip.photos.filter(photo => chosenPhotos.has(photo.id)).map(photo => photo.id), [strip.photos, chosenPhotos]);
  // The photos chosen with a click: the current one is chosen with those that Ctrl or Shift adds to it.
  const currentPhotoId = currentPhoto?.id ?? null;
  const pickPhoto = useCallback((photo: string, how: { ctrl: boolean; shift: boolean }) => {
    setChosenPhotos(old => pickPhotos(strip.photos, old.size === 0 && currentPhotoId !== null ? new Set([currentPhotoId]) : old,
      photoAnchor.current ?? currentPhotoId, photo, how));
    if (!how.shift) photoAnchor.current = photo;
    if (!how.ctrl && !how.shift) setSubject({ album: strip.album, photo });
  }, [strip.photos, strip.album, setSubject, currentPhotoId]);
  // The album and the photo graded last, which the page comes back to as it grades photos again.
  const lastPhotos = useRef<PhotoSubject>({ album: null, photo: null });
  if (subject !== null) lastPhotos.current = subject;
  const chooseSubject = useCallback((photosNow: boolean) => {
    setChosenPhotos(new Set());
    photoAnchor.current = null;
    setSubject(photosNow ? lastPhotos.current : null);
  }, [setSubject]);
  // The thumbnails of the photos as the engine draws them, graded and framed; where it cannot, the stills of their files.
  const colour = useMemo(() => JSON.stringify(color ?? null), [color]);
  const photoThumbnails = useMemo(() => new PhotoThumbnails(bridge, PHOTO_STRIP_HEIGHT, still => thumbnails.at(still, 0), colour), [bridge, thumbnails, colour]);
  const photoMonitor = usePhotoMonitor({ bridge, session, native, photo: currentPhoto?.id ?? null, revision });
  const now = useRef({ onProblem, words });
  now.current = { onProblem, words };
  const failed = useCallback((failure: unknown) => now.current.onProblem(now.current.words.hint.studio.failed, failure), []);

  useLayoutEffect(() => {
    const element = page.current;
    if (!element) return undefined;
    const measure = () => {
      const width = element.getBoundingClientRect().width;
      if (width > 0) setMerged(width < MERGE_PALETTES_PX);
    };
    measure();
    const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null;
    observer?.observe(element);
    window.addEventListener('resize', measure);
    return () => { observer?.disconnect(); window.removeEventListener('resize', measure); };
  }, []);

  // A timeline chosen anew, or another engine: what was chosen of the one before goes.
  useEffect(() => { anchor.current = null; }, [selected?.id, session]);

  const playing = useTimelineLoad(bridge, selected, timelineMonitor, session, failed);
  const timelineState = timelineMonitor.state?.monitor === 'timeline' && selected !== null && playing === selected.id
    ? timelineMonitor.state as TimelineState : null;
  const frame = timelineState === null ? null : timelineMonitor.frame ?? 0;
  const mediaById = useMemo(() => new Map(media.map(each => [each.id, each])), [media]);
  const numbered = useMemo(() => numberedClips(selected), [selected]);
  const numbers = useMemo(() => new Map(numbered.map(each => [each.clip.id, each.number])), [numbered]);
  const visible = useMemo(() => shownClips(numbered, skipped), [numbered, skipped]);
  const listed = useMemo(() => visible.filter(each => keptBy(filter, each.clip)), [visible, filter]);
  const chosenClips = useMemo(() => new Set(listed.filter(each => pickedClips.has(each.clip.id)).map(each => each.clip.id)), [listed, pickedClips]);
  useEffect(() => { if (chosenClips.size !== pickedClips.size) setChosenClips(chosenClips); }, [chosenClips, pickedClips, setChosenClips]);
  const current = currentClip(visible, frame, chosen);
  const source = current?.clip.source;
  const camera = source?.kind === 'nested' && timelines.find(item => item.id === source.timeline)?.multicam ? source : null;
  const levels = levelsOf(current?.clip ?? null, groups);
  const shownLevel = levels.includes(level) ? level : 'clip';
  // Of a photo, the grade of its current version, or of its adjustment layer shown; its node of the Photo tab is the Photo page's.
  const grade = photoMode ? shownLayer?.content.grade ?? photoGrade(currentPhoto) : gradeOf(shownLevel, selected, current?.clip ?? null, groups);
  const gradeKey = photoMode ? `${shownLayer === null ? 'photo' : `layer/${shownLayer.id}`}:${currentPhoto?.id ?? ''}`
    : `${shownLevel}:${shownLevel === 'timeline' ? selected?.id ?? '' : current?.clip.id ?? ''}`;
  // The grade shown, as the edits name it; undo and redo, = and -, whole grades copied and pasted, and the menu of a thumbnail.
  // A grade without nodes is shown with DaVinci's default node 01 (T3d), which the first change to it makes.
  const visibleClips = useMemo(() => listed.map(each => each.clip), [listed]);
  const shotMatch = useShotMatch({ bridge, session, revision, timeline: selected, clips: visibleClips, chosen: chosenClips,
    current: current?.clip.id ?? null, nodes, color });
  // Wipe Timeline Clip, in the menu of a thumbnail other than the current one's (p. 3002).
  const comparisonRef = useRef<Comparison | null>(null);
  const currentId = useRef<string | null>(null);
  currentId.current = current?.clip.id ?? null;
  // Generate LUT ▸ (p. 3413) and Update All Thumbnails (p. 3026), and the thumbnails as their clips are graded.
  const generateLut = useGenerateLut({ bridge, language, timeline: selected, media: mediaById, current: current?.clip.id ?? null, frame,
    words: { generateLut: labels.generateLut, sizes: labels.lutSize } });
  const graded = useGradedThumbnails({ bridge, session, timeline: selected, groups, media: mediaById, color, native });
  // The colour of the media of the clip (and of those chosen with it), as the media pool sets it: Input Color Space, 1D LUT ▸ and
  // 3D LUT ▸ of the source clip, Inverse DRT for SDR to HDR Conversion (pp. 228, 233, 3409–3410).
  const thumbLuts = useLutLibrary(bridge).library;
  const thumbFavorites = useFavoriteLuts();
  const mediaItems = useCallback((clip: string) => {
    const ids = chosenClips.has(clip) ? [...chosenClips] : [clip];
    const of = [...new Set(ids.flatMap((id) => {
      const found = visibleClips.find(each => each.id === id);
      return found?.source.kind === 'media' ? [found.source.media] : [];
    }))].flatMap(id => mediaById.get(id) ?? []);
    if (of.length === 0) return [];
    return mediaColorItems(of, keptColor({ color }), words.label.studio.media, (ops) => {
      void callEngine(bridge, 'transaction.apply', { ops }).catch(failed);
    }, { library: thumbLuts, favorites: thumbFavorites, words: labels.lutPanel });
  }, [chosenClips, visibleClips, mediaById, color, bridge, failed, thumbLuts, thumbFavorites, labels, words]);
  const thumbnailItems = useCallback((clip: string) => [
    ...(clip === currentId.current ? [] : [{ id: 'wipe-timeline-clip', label: labels.galleryPanel.wipeTimelineClip, run: () => comparisonRef.current?.wipeTimelineClip(clip) }]),
    ...shotMatch.items(clip),
    ...generateLut.items(clip),
    ...mediaItems(clip),
    ...(graded.pictures ? [{ id: 'update-thumbnails', label: labels.updateThumbnails, run: graded.updateAll }] : []),
  ], [labels, mediaItems, shotMatch.items, generateLut.items, graded.pictures, graded.updateAll]);
  const grades = useColorPageGrades({
    bridge, revision, session, area, level: shownLevel, timeline: selected, clips: visibleClips, current: current?.clip ?? null, chosen: chosenClips,
    grade, nextId, thumbnailItems, photos: photoMode ? { current: currentPhoto?.id ?? null, chosen: chosenPhotos, layer: shownLayer?.id ?? null } : null,
  });
  const shownGrade = grades.shown;
  // The node current at first is the first, past a photo's node of the Photo tab, which the Color page does not change.
  const currentNode = shownGrade === null ? null
    : shownGrade.nodes.some(node => node.id === nodes[gradeKey]) ? nodes[gradeKey]
      : (shownGrade.nodes.find(node => node.kind !== 'photo') ?? shownGrade.nodes[0])?.id ?? null;
  const onCurrentNode = useCallback((node: string) => setNodes(old => ({ ...old, [gradeKey]: node })), [gradeKey]);
  // A node added with a window opens the Window palette, and with it the viewer's window controls (pp. 3187, 3189).
  const openWindows = useCallback(() => { setCenter('window'); setLast('center'); setViewerTool('window'); }, []);
  // The node that the palettes edit: the current node, where it is, with its grade and the playhead as its keys count it (T17):
  // the frame of the clip's media whose picture is shown (T3c, `keyClockOf`).
  const clockMedia = current?.clip.source.kind === 'media' ? mediaById.get(current.clip.source.media) : undefined;
  const clock = current && selected ? keyClockOf(current.clip, selected.rate, clockMedia) : undefined;
  const clockInputs = JSON.stringify([selected?.rate, current?.clip.start, current?.clip.length, current?.clip.source,
    current?.clip.speed, current?.clip.reverse, current?.clip.retime ?? null, clockMedia?.facts.video?.rate, clockMedia?.facts.video?.still, clockMedia?.facts.duration]);
  // A photo has no frames: its grade (or its adjustment layer's) is read at frame 0, and nothing is keyed.
  const placed = photoMode ? (currentPhoto === null ? null
    : { target: shownLayer === null ? photoTarget(currentPhoto.id) : layerGrade(currentPhoto.id, shownLayer.id), frame: 0 })
    : placeOf(shownLevel, selected?.id ?? null, current?.clip ?? null, frame ?? 0, clock);
  const editedNode = shownGrade?.nodes.find(node => node.id === currentNode) ?? null;
  const defaultNode = grades.defaultNode;
  // A refusal of the palettes' edit (a locked node) is said where the node editor says one, in the page's words; one of what is of a
  // photo's grade alone, asked of an adjustment layer's (reason `layer`), as such.
  const paletteFailed = useCallback((failure: unknown) => {
    const reason = failure instanceof EngineError && failure.data !== null && typeof failure.data === 'object' ? (failure.data as { reason?: unknown }).reason : null;
    const studio = now.current.words.hint.studio;
    if (reason === 'layer') grades.editing.setProblem(studio.photoLayers['Highlight, Live Preview and the pickers work on the grade of a photo, not on that of an adjustment layer.']);
    else if (failure instanceof EngineError) grades.editing.setProblem(refusalText(failure, studio));
    else failed(failure);
  }, [grades.editing.setProblem, failed]);
  // The Keyframe Editor (phase 4, T9): the frames of the timeline over which the grade shown is shown, with the clock of its keys
  // (the clip's for its grade and its group's, the timeline's own frames for its grade); and its commands, with their keys.
  const timelineEnd = useMemo(() => {
    let end = 0;
    for (const track of selected?.tracks ?? []) if (track.kind !== 'subtitle') for (const each of track.clips) end = Math.max(end, each.start + each.length);
    return end;
  }, [selected]);
  const keySpan = useMemo<KeySpan | null>(() => {
    if (selected === null || photoMode) return null;
    if (shownLevel === 'timeline') return { first: 0, last: Math.max(timelineEnd, 1) - 1, clock: TIMELINE_CLOCK };
    if (!current) return null;
    // A clip with speed points shows its keys along them: its clock goes one way along each segment only.
    const runs = keyRunsOf(current.clip);
    return { first: current.clip.start, last: current.clip.start + Math.max(current.clip.length, 1) - 1, clock: keyClockOf(current.clip, selected.rate, clockMedia), ...(runs ? { runs } : {}) };
  }, [shownLevel, timelineEnd, clockInputs, selected === null, current === null, photoMode]);
  const seekTo = useCallback((to: number) => timelineMonitor.seek(to, false), [timelineMonitor.seek]);
  const keyframes = useKeyframeEditing({ grade: shownGrade, target: grades.target, gradeKey, current: currentNode, span: keySpan, frame,
    editing: grades.editing, onSeek: seekTo, reset: `${session}/${selected?.id ?? ''}` });
  // Auto-Keyframe of the current node's track (p. 3383): a change of a palette puts a keyframe of the node at the playhead first.
  const autoKey = !photoMode && editedNode !== null && keyframes.auto.has(editedNode.id);
  const edited = useMemo<EditedNode | null>(() => (placed === null || editedNode === null ? null
    : {
      bridge, session, revision, target: placed.target, node: editedNode, frame: placed.frame, onFailure: paletteFailed,
      clip: photoMode ? null : current?.clip.id ?? null, clock: photoMode ? '' : clockInputs, timelineFrame: photoMode ? 0 : frame ?? 0,
      playing: !photoMode && !!timelineState?.playing && !timelineMonitor.held,
      before: defaultNode !== null && editedNode.id === defaultNode.id ? [makeDefaultNode(defaultNode.target, defaultNode.after)] : undefined,
      ...(autoKey ? { autoKey } : {}),
    }),
  [bridge, session, revision, JSON.stringify(placed), editedNode, paletteFailed, defaultNode, current?.clip.id, clockInputs, frame, timelineState?.playing,
    timelineMonitor.held, autoKey, photoMode]);
  // The pickers of colour of the palettes on the viewer (T17, T21), and its Highlight modes and Bypass Color (T21, T13d). Of the grade
  // of an adjustment layer, nothing is sampled at a node nor highlighted.
  const pickers = usePickerHub(viewerTool, setViewerTool, onLayer ? null : edited, paletteFailed);
  // What the panels of the effects of a node see of the page (Object Removal, Face Refinement: video spec §16, §17.6), and the tool of a
  // panel that takes the viewer's pointer (choosing a face, moving a point of it, in shares of the clip's upright picture). Of photos, none.
  const effectPage = useEffectPageOf({ edited: photoMode ? null : edited, timeline: photoMode ? null : selected,
    clip: photoMode ? null : current?.clip ?? null, media: photoMode ? null : clockMedia ?? null, frame: frame ?? 0, onSeek: seekTo });
  // What the monitor shows: the timeline loaded, or the photo graded once the engine has drawn it.
  const shownLoaded = photoMode ? photoMonitor.ready : timelineState !== null && timelineMonitor.loaded;
  const modes = useViewerModes({ bridge, session, loaded: shownLoaded, state: timelineState,
    grade: onLayer ? null : grades.target, node: currentNode, onFailure: paletteFailed });
  // Highlight turned on by its keys on the grade of an adjustment layer goes off again: the monitor is told nothing of it.
  useEffect(() => { if (onLayer && modes.highlight !== 'off') modes.setHighlight('off'); }, [onLayer, modes.highlight]);
  // The Magic Mask palette (spec of the video AI round, §17.6): the node and the clip that it masks, the playhead, Mask Overlay as the
  // viewer's Highlight, and its tools on the viewer, which take the pointer while one is chosen, after a picker of colour that is in force.
  const setHighlight = modes.setHighlight;
  const maskOverlay = useCallback((on: boolean) => setHighlight(on ? 'highlight' : 'off'), [setHighlight]);
  const magicMask = useMagicMaskPage({ edited, timeline: photoMode ? null : selected, clip: photoMode ? null : current?.clip ?? null,
    media: photoMode ? null : clockMedia ?? null, photo: photoMode, frame: frame ?? 0, onSeek: seekTo, highlight: modes.highlight !== 'off',
    onHighlight: maskOverlay });
  // The LUTs of nodes (T18): Apply LUT to Current Node and drags from the browser, the node menu's LUT ▸, and Reveal Selected LUT.
  const lutLibrary = useLutLibrary(bridge).library;
  const favoriteLuts = useFavoriteLuts();
  const revealLut = useCallback((name: string) => { setSide('luts'); setRevealed(old => ({ name, asked: (old?.asked ?? 0) + 1 })); }, []);
  const nodeLuts = useMemo<NodeLuts>(() => ({ session, library: lutLibrary, favorites: favoriteLuts, onReveal: revealLut }),
    [session, lutLibrary, favoriteLuts, revealLut]);
  const applyLut = (name: string) => { if (grades.target !== null) grades.editing.run(setNodeLut(grades.target, editedNode ?? undefined, name)); };
  // Where the LUT browser's Live Preview shows a LUT (p. 3411): the current corrector, the current clip and the playhead.
  const lutPlace = useMemo<PreviewPlace | null>(() => {
    // Of the grade of an adjustment layer, none: the engine previews a LUT on a photo's grade alone.
    if (grades.target === null || editedNode?.kind !== 'corrector' || grades.target.level === 'layer') return null;
    // Of a photo: the photo drawn with the LUT, at no frame.
    if (grades.target.level === 'photo') {
      return { grade: grades.target, node: editedNode.id, timeline: '', clip: null, frame: 0, start: 0, length: 1, photo: grades.target.photo };
    }
    if (selected === null || current === null || frame === null) return null;
    return { grade: grades.target, node: editedNode.id, timeline: selected.id, clip: shownLevel === 'timeline' ? null : current.clip.id,
      frame, start: current.clip.start, length: current.clip.length };
  }, [JSON.stringify(grades.target), editedNode?.id, editedNode?.kind, selected?.id, current?.clip.id, current?.clip.start, current?.clip.length, frame, shownLevel]);

  // The Gallery (T26) and the comparisons of the viewer (T27). A wipe and a split screen are of frames of the timeline: where the page
  // grades photos, they are not offered, and the one on stays as it was for the clips.
  const [wiped, setWiped] = useState<string | null>(null);
  const photoModeNow = useRef(photoMode);
  photoModeNow.current = photoMode;
  const gallery = useColorGallery({
    bridge, session, project, language, revision, level: shownLevel, timeline: selected, clips: visibleClips, chosenClips, current: current?.clip ?? null,
    groups, wipedStill: wiped, onWipe: still => { if (!photoModeNow.current) comparisonRef.current?.wipeStill(still); }, onRefused: grades.editing.setProblem,
    onFailed: failed, photos: photoMode ? { current: currentPhoto?.id ?? null, chosen: chosenShown, layer: shownLayer?.id } : null,
  });
  const [viewerMenu, setViewerMenu] = useState<Menu | null>(null);
  const closeViewerMenu = useCallback(() => setViewerMenu(null), []);
  const galleryNow = useRef(gallery);
  galleryNow.current = gallery;

  // Going to a clip: it is chosen, alone, and the playhead goes to its first frame (p. 3024).
  const go = useCallback((clip: string, start: number) => {
    setChosen(clip); setChosenClips(new Set([clip])); anchor.current = clip;
    timelineMonitor.seek(start, false);
  }, [timelineMonitor.seek]);
  const pick = useCallback((clip: string, how: { ctrl: boolean; shift: boolean }) => {
    const entry = listed.find(each => each.clip.id === clip);
    if (!entry) return;
    if (how.ctrl) {
      // Ctrl+click adds a clip to those chosen, or takes it away, and leaves the playhead (pp. 3049, 3258).
      setChosenClips((old) => { const next = new Set(old); if (next.has(clip)) next.delete(clip); else next.add(clip); return next; });
      anchor.current = clip;
      return;
    }
    if (how.shift && anchor.current !== null) {
      const from = listed.findIndex(each => each.clip.id === anchor.current);
      const to = listed.indexOf(entry);
      if (from >= 0) { setChosenClips(new Set(listed.slice(Math.min(from, to), Math.max(from, to) + 1).map(each => each.clip.id))); return; }
    }
    go(clip, entry.clip.start);
  }, [listed, go]);
  const onPicture = useCallback((clip: string, offset: number) => setPictures(old => ({ ...old, [clip]: offset })), []);
  const clipPressed = useCallback((clip: string) => {
    const entry = numbered.find(each => each.clip.id === clip);
    if (entry) go(clip, entry.clip.start);
  }, [numbered, go]);
  const enable = useCallback((track: ClipTrack) => {
    if (selected === null) return;
    void callEngine(bridge, 'transaction.apply', { revision, ops: [{ op: 'set_track', timeline: selected.id, id: track.id, enabled: !track.enabled }] }).catch(failed);
  }, [bridge, selected, revision, failed]);
  const skip = useCallback((track: ClipTrack) => setSkipped((old) => {
    const next = new Set(old); if (next.has(track.id)) next.delete(track.id); else next.add(track.id); return next;
  }), []);

  // The viewer's right-click menu (p. 2999 and §1.2): Grab Still, Wipe On/Off, Split Screen ▸, and Apply Grade ▸ of the still wiped.
  const openViewerMenu = useCallback((x: number, y: number) => {
    const comparison = comparisonRef.current;
    const compare = now.current.words.label.studio.colorPage.compare;
    const galleryWords = now.current.words.label.studio.colorPage.galleryPanel;
    if (comparison === null) return;
    const wipedNow = comparison.wipedStill;
    if (photoModeNow.current) {
      setViewerMenu({ x, y, label: galleryWords.viewerMenu, items: [
        { id: 'grab-still', label: galleryWords.grabStill, keys: 'Ctrl+Alt+G', run: () => galleryNow.current.grab() },
      ] });
      return;
    }
    setViewerMenu({ x, y, label: galleryWords.viewerMenu, items: [
      { id: 'grab-still', label: galleryWords.grabStill, keys: 'Ctrl+Alt+G', run: () => galleryNow.current.grab() },
      { id: 'wipe-on-off', label: compare.wipeOnOff, keys: 'Control+W', checked: comparison.wiping, run: comparison.toggleWipe },
      splitMenu(comparison, compare),
      ...(wipedNow === null ? [] : [{ id: 'apply-wiped', label: galleryWords.applyGrade, items: KEYFRAMES_USING.map(each => ({
        id: `apply-wiped-${each}`, label: galleryWords.keyframes[each], run: () => galleryNow.current.apply(wipedNow, 'apply', each),
      })) }]),
    ] });
  }, []);
  // The right button on the picture while the view takes the pointer: the point of the view's window, in pixels of the screen.
  const onPointerMenu = useCallback((at: { x: number; y: number }) => {
    const box = viewerElement.current?.querySelector('[data-test="viewer-box"]')?.getBoundingClientRect();
    const ratio = typeof devicePixelRatio === 'number' && devicePixelRatio > 0 ? devicePixelRatio : 1;
    openViewerMenu((box?.left ?? 0) + at.x / ratio, (box?.top ?? 0) + at.y / ratio);
  }, [openViewerMenu]);
  const comparison = useComparison({
    bridge, session, native, loaded: timelineState !== null && timelineMonitor.loaded, timeline: selected, clips: visibleClips, current: current?.clip ?? null,
    frame: frame ?? 0, playing: timelineState?.playing ?? false, comparedAt: timelineState?.compared, chosen: chosenClips, stills: gallery.chosenStills,
    currentStill: gallery.currentStill,
    // A tile of Selected Clips: the playhead goes to the first frame of its clip, which is current, and the selected clips stay chosen.
    onGo: (clip) => { const entry = numbered.find(each => each.clip.id === clip); if (entry) { setChosen(clip); timelineMonitor.seek(entry.clip.start, false); } },
    onMissingReference: mode => grades.editing.setProblem(mode === 'timeline' ? words.label.studio.wipeClip : words.label.studio.wipeChoose),
    onProblem: (failure) => { if (failure instanceof EngineError) grades.editing.setProblem(refusalText(failure, now.current.words.hint.studio)); else failed(failure); },
  });
  // Of a photo, the windows of its grade (of its current version, or of the adjustment layer that the subject names: `grades.target`)
  // are bound on the photo that the viewer shows, by the photo and no timeline; the engine draws their controls over it.
  const shownPhoto = photoMode ? currentPhoto?.id ?? null : null;
  const windows = useWindows({ bridge, session, revision, timeline: photoMode ? null : selected?.id ?? null, photo: shownPhoto, target: grades.target,
    clip: photoMode ? null : current?.clip.id ?? null,
    node: editedNode, realNode: grade?.nodes.find(each => each.id === currentNode) ?? null, editing: grades.editing, tool: viewerTool,
    complete: grade !== null && isComplete(grade),
    frame: placed?.frame ?? 0, clock: photoMode ? 'clip' : shownLevel === 'timeline' ? 'timeline' : clockMedia?.facts.video && !clockMedia.facts.video.still ? 'source' : 'clip' });
  // Of a photo, the viewer takes the pointer for the windows, the pickers of colour and zooming and panning, and drags no wipe.
  const shownComparison = useMemo<Comparison>(() => (photoMode ? { ...comparison, splitting: false, wiping: false, pointerCursor: null } : comparison),
    [photoMode, comparison]);
  const viewerInput = useViewerInput({ bridge, session, native, loaded: shownLoaded,
    timeline: photoMode ? null : selected?.id ?? null, photo: shownPhoto, tool: photoMode && viewerTool === 'image_wipe' ? 'none' : viewerTool,
    selection: windows.selection,
    intention: windows.intention, creating: windows.pending, comparison: shownComparison, viewer: viewerElement, onMenu: onPointerMenu,
    onWindowState: windows.onState, onDeleted: windows.onDeleted, onIdleEscape: windows.leaveDraft,
    picker: viewerTaker(pickers.active, effectPage.tool, magicMask.tool) });
  const [savedViewport, rememberViewport] = usePageState(pageState(bridge, session, 'color-viewport'), 'viewport', viewerInput.viewport);
  const zoomSetting = useRef(viewerInput.viewport);
  zoomSetting.current = viewerInput.viewport;
  useEffect(() => {
    if (!native) return;
    if (savedViewport.mode === 'scale') void callEngine(bridge, 'view.viewport', { monitor: 'timeline', ...savedViewport }, { expectedSession: session }).catch(() => {});
    return () => {
      rememberViewport(zoomSetting.current);
      if (zoomSetting.current.mode === 'scale') void callEngine(bridge, 'view.viewport', { monitor: 'timeline', mode: 'fit' }, { expectedSession: session }).catch(() => {});
    };
  }, [bridge, session, native]);
  // The Color › Tracker menu and the track going on are the page's, as in DaVinci (p. 3231): Stop works whichever palette is open.
  // A photo has no frames to track a window through: its windows are not offered to the keys of the menu.
  const tracking = useTracking({ edited, bridge, window: photoMode ? null : windows.selected?.id ?? null, onSeek: frame => timelineMonitor.seek(frame, false) });
  useEffect(() => { if (tracking.running && current && current.clip.id !== chosen) setChosen(current.clip.id); }, [tracking.running, current, chosen, setChosen]);
  comparisonRef.current = comparison;
  useEffect(() => { setWiped(comparison.wipedStill); }, [comparison.wipedStill]);
  // Append Node to Selected Clips (Color menu, p. 3297), from the menu of the node: the current node, after the grades of the other clips chosen.
  const appendTo = appendNodeTargets(selected, visibleClips, chosenClips, current?.clip ?? null);
  // The playhead when it is run (No Keyframes keeps the node as it is there), read then: the item is not made again each frame played.
  const playhead = useRef(frame);
  playhead.current = frame;
  const appendNode = useMemo(() => ({
    label: labels.galleryPanel.appendToSelected, can: !photoMode && appendTo.length > 0 && grades.target !== null,
    run: (node: string) => {
      if (grades.target === null || appendTo.length === 0) return;
      callEngine(bridge, 'grade.append_node', appendNodeParams(grades.target, node, appendTo, gallery.settings, revision, playhead.current ?? 0)).catch(paletteFailed);
    },
  }), [labels, JSON.stringify(appendTo), grades.target, bridge, gallery.settings, revision, paletteFailed, photoMode]);

  // The keys of the transport go to the timeline monitor; Up and Down go from clip to clip, and three keys make the viewer larger.
  // Of photos, the keys of the transport play nothing: the photo has no frames.
  useStudioKeys(timelineMonitor.loaded && !photoMode, timelineMonitor.context, timelineMonitor.run);
  const keys = useRef({ listed, current, frame, go, viewerMode, photoMode, strip, currentPhoto, pickPhoto });
  keys.current = { listed, current, frame, go, viewerMode, photoMode, strip, currentPhoto, pickPhoto };
  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !inStudio(event.target)) return;
      const key = keyOf(event);
      if (!editingAllowed(event.target, key)) return;
      const letter = key.key.length === 1 ? key.key.toLowerCase() : key.key;
      const plain = !key.ctrl && !key.alt && !key.shift && !key.meta;
      const state = keys.current;
      if (plain && (letter === 'ArrowUp' || letter === 'ArrowDown') && state.photoMode) {
        // Of photos, Up and Down go from photo to photo of the strip.
        event.preventDefault();
        const to = stepPhoto(state.strip.photos, state.currentPhoto?.id ?? null, letter === 'ArrowUp' ? -1 : 1);
        if (to !== null) state.pickPhoto(to.id, { ctrl: false, shift: false });
        return;
      }
      if (plain && (letter === 'ArrowUp' || letter === 'ArrowDown')) {
        event.preventDefault();
        const to = stepClip(state.listed, state.current, state.frame ?? 0, letter === 'ArrowUp' ? -1 : 1);
        if (to !== null && state.frame !== null) state.go(to.clip.id, to.clip.start);
        return;
      }
      if (key.repeat) return;
      const toggle = (mode: ViewerMode) => { event.preventDefault(); setViewerMode(old => (old === mode ? 'normal' : mode)); };
      // Alt+F, Shift+F and P (pp. 2968–2969): by the key where it lies, as Alt changes what a letter types on some layouts.
      const isF = key.code === 'KeyF' || letter === 'f';
      if (isF && key.alt && !key.ctrl && !key.shift && !key.meta) toggle('enhanced');
      else if (isF && key.shift && !key.ctrl && !key.alt && !key.meta) toggle('full');
      else if (plain && (key.code === 'KeyP' || letter === 'p')) toggle('cinema');
      else if (plain && letter === 'Escape' && state.viewerMode !== 'normal') { event.preventDefault(); setViewerMode('normal'); }
    };
    window.addEventListener('keydown', down);
    return () => window.removeEventListener('keydown', down);
  }, []);

  // The keys of the Gallery and of comparisons (§9.1–§9.3), by where the key lies, as Ctrl+Alt is AltGr on some layouts:
  // Ctrl+Alt+G grabs a still; Ctrl+W wipes, Alt+W inverts; Ctrl+Alt+B and N go to the still before and after; Ctrl+Alt+Left
  // and Right step the clip of a timeline wipe; Ctrl+Alt+W splits the screen; Alt+1…8 saves a memory and Ctrl+1…8 loads it.
  // On a Mac ⌘ is held in the place of Ctrl, but for W alone: ⌘W closes the window there, and the wipe is Control+W.
  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !inStudio(event.target)) return;
      const key = keyOf(event);
      if ((key.meta && !onMac()) || key.shift || !editingAllowed(event.target, key)) return;
      const comparison = comparisonRef.current;
      const shown = galleryNow.current;
      if (comparison === null) return;
      const letter = /^Key([A-Z])$/.exec(key.code ?? '')?.[1]?.toLowerCase() ?? (key.key.length === 1 ? key.key.toLowerCase() : '');
      const digit = /^Digit([1-8])$/.exec(key.code ?? '')?.[1] ?? (/^[1-8]$/.test(key.key) ? key.key : null);
      const take = (run: () => void) => { event.preventDefault(); run(); };
      // Of photos, nothing is wiped or split (frames of the timeline are): the stills are still gone through.
      const photosNow = photoModeNow.current;
      const ctrl = key.ctrl || key.meta;
      if (ctrl && key.alt) {
        if (key.key === 'ArrowLeft' || key.key === 'ArrowRight') { if (!photosNow) take(() => comparison.stepReference(key.key === 'ArrowLeft' ? -1 : 1)); return; }
        if (key.repeat) return;
        if (letter === 'g') take(shown.grab);
        else if (letter === 'w') { if (!photosNow) take(comparison.toggleSplit); }
        else if (letter === 'b' || letter === 'n') {
          take(() => { const still = shown.stepStill(letter === 'b' ? -1 : 1); if (still !== null && !photosNow) comparison.showStill(still); });
        }
        return;
      }
      if (key.repeat) return;
      if (key.ctrl && !key.meta && letter === 'w') { if (!photosNow) take(comparison.toggleWipe); }
      else if (key.alt && letter === 'w') { if (!photosNow) take(comparison.invert); }
      else if (key.alt && digit !== null) take(() => shown.storeMemory(Number(digit) - 1));
      else if (ctrl && digit !== null) take(() => shown.recallMemory(Number(digit) - 1));
    };
    window.addEventListener('keydown', down);
    return () => window.removeEventListener('keydown', down);
  }, []);

  // The video scopes of the timeline monitor (T19): docked in the Scopes panel, or in their floating window.
  const scopes = useColorScopes({ bridge, session, view: 'timeline', loaded: shownLoaded, native, viewerMode, language });
  const realTime = useRealTime(timelineState);
  const maskPage = useMemo(() => ({ ...magicMask.page, suspended: effectPage.tool !== null }), [magicMask.page, effectPage.tool !== null]);
  const missing = photoMode ? photoMonitor.status?.missing ?? [] : timelineState?.missing_luts ?? [];
  const currentMedia = current?.clip.source.kind === 'media' ? mediaById.get(current.clip.source.media) : undefined;
  const headValue = (() => {
    if (frame === null || selected === null) return '';
    if (headTimecode === 'record') return timecode(frame, clockOf(selected));
    if (headTimecode === 'recordFrame') return String(frame);
    const source = current === null ? null : sourceFrameAt(current.clip, frame - current.clip.start, selected.rate, currentMedia);
    if (source === null) return headTimecode === 'source' ? '--:--:--:--' : '--';
    return headTimecode === 'source' ? timecode(source, rateOf(currentMedia)) : String(source);
  })();

  const focusOf = (each: Area) => ({
    'data-focused': area === each || undefined,
    onPointerDownCapture: () => setArea(each),
    onFocusCapture: () => setArea(each),
  });
  const sideButton = (panel: SidePanel, name: string, Icon: typeof Images) => <button type="button" className="color-tool" aria-pressed={side === panel}
    onClick={() => setSide(old => (old === panel ? null : panel))} data-test={`toggle-${panel}`}><Icon size={14} aria-hidden="true" />{name}</button>;
  const photoAnswer = photoMonitor.shown.state === 'shown' && photoMonitor.shown.photo === currentPhoto?.id ? photoMonitor.shown.answer : null;
  const viewerHead = <div className="color-viewer-head">
    {photoMode
      // Of photos, the album whose photos the strip shows, in the place of the timeline.
      ? <select className="field edit-timelines" aria-label={labels.photos.album} value={strip.album ?? ''}
        onChange={(event) => { setChosenPhotos(new Set()); setSubject({ album: event.target.value || null, photo: null }); event.currentTarget.blur(); }}
        data-test="photo-album-picker">
        <option value="">{labels.photos.allPhotos}</option>
        {albumChoices(albums).map(each => <option key={each.id} value={each.id}>{`${'\u2003'.repeat(each.level - 1)}${each.name}`}</option>)}
      </select>
      : <select className="field edit-timelines" aria-label={words.label.studio.timeline.title} value={selected?.id ?? ''} disabled={timelines.length === 0}
        onChange={(event) => { if (event.target.value) { onSelect(event.target.value); event.currentTarget.blur(); } }} data-test="timeline-picker">
        {timelines.length === 0 && <option value="">{words.label.studio.editPage.noTimeline}</option>}
        {timelines.map(each => <option key={each.id} value={each.id}>{each.name}</option>)}
      </select>}
    {!photoMode && <span className="color-realtime" data-state={realTime} role="img" aria-label={labels[realTime]} title={labels[realTime]} data-test="realtime" />}
    <span className="color-gap" />
    <select className="field color-viewer-zoom" aria-label={labels.viewerZoom} data-test="viewer-zoom"
      value={viewerInput.viewport.mode === 'fit' ? 'fit' : String(viewerInput.viewport.scale)}
      disabled={!native || (photoMode ? !photoMonitor.ready : !timelineMonitor.loaded)}
      onChange={event => { viewerInput.setZoom(event.target.value === 'fit' ? 'fit' : Number(event.target.value)); event.currentTarget.blur(); viewerElement.current?.focus({ preventScroll: true }); }}>
      <option value="fit">{labels.viewerFit}</option>
      {viewerInput.viewport.mode === 'scale' && !VIEWER_ZOOM_CHOICES.includes(viewerInput.viewport.scale)
        && <option value={String(viewerInput.viewport.scale)}>{Number((viewerInput.viewport.scale * 100).toPrecision(7))}%</option>}
      {VIEWER_ZOOM_CHOICES.map(scale => <option key={scale} value={String(scale)}>{scale * 100}%</option>)}
    </select>
    {photoMode
      // Of a photo, its size and whether the picture shown is a draft, in the place of the timecode: a photo has no frames.
      ? <>
        {photoMonitor.status?.draft === true && <span className="color-photo-badge" title={words.hint.studio.photoPage.draft} data-test="color-photo-draft">
          {words.label.studio.photoPage.preview}</span>}
        {photoAnswer?.width !== undefined && photoAnswer.height !== undefined
          && <output className="color-head-timecode" data-test="color-photo-size">{`${photoAnswer.width} × ${photoAnswer.height}`}</output>}
      </>
      : <>
        <output className="color-head-timecode" aria-label={labels.timecode} data-test="head-timecode">{headValue}</output>
        <select className="field color-head-kind" aria-label={labels.timecode} value={headTimecode} onChange={event => { setHeadTimecode(event.target.value as HeadTimecode); event.currentTarget.blur(); }}
          data-test="head-timecode-kind">
          {(['source', 'record', 'sourceFrame', 'recordFrame'] as const).map(each => <option key={each} value={each}>{labels.timecodes[each]}</option>)}
        </select>
      </>}
    {/* Of a photo, its windows are drawn on the viewer as a clip's are; nothing is wiped, so Image Wipe is not offered. */}
    <select className="field color-osc" aria-label={labels.windowControls.osc} value={viewerTool} title={photoMode ? said.photos.noComparison : undefined}
      onChange={event => { setViewerTool(event.target.value as ViewerTool); event.currentTarget.blur(); }} data-test="viewer-osc">
      {(['none', 'qualifier', 'window', 'image_wipe'] as const).map(tool => <option key={tool} value={tool}
        disabled={photoMode && tool === 'image_wipe'}>{labels.windowControls[tool]}</option>)}
    </select>
    {/* Bypass Color and Fusion (p. 2987): this studio has no Fusion, so it is the one switch; Shift+D. */}
    <BypassButton className="color-tool" bypass={modes.bypass} disabled={photoMode ? !photoMonitor.ready : !timelineMonitor.loaded} label={labels.bypass}
      onToggle={modes.toggleBypass} />
    <ViewerOptions bridge={bridge} color={keptColor({ color })} run={grades.editing.run} comparisons={[
      { id: 'highlight', label: labels.highlight.menu, disabled: onLayer, items: (['off', 'highlight', 'bw'] as const).map((mode: HighlightMode) => ({
        id: `highlight-${mode}`, label: labels.highlight[mode], keys: mode === 'highlight' ? 'Shift+H' : mode === 'bw' ? 'Alt+Shift+H' : undefined,
        checked: modes.highlight === mode, run: () => modes.setHighlight(mode),
      })) },
      ...(photoMode ? [] : comparisonMenuItems(comparison, labels.compare))]} />
    <button type="button" className="icon-btn" aria-pressed={viewerMode !== 'normal'} aria-label={labels.enhanced}
      title={`${labels.enhanced} (${shortcutOf('Alt+F')})`}
      onClick={event => setViewerMode(old => (event.altKey ? (old === 'full' ? 'normal' : 'full') : old !== 'normal' ? 'normal' : 'enhanced'))}
      data-test="enhanced-viewer">{viewerMode === 'normal' ? <Maximize2 size={14} /> : <Minimize2 size={14} />}</button>
  </div>;
  // Where a LUT of the timeline cannot be read, the viewer says so at its lower right (p. 3413): the one by its name, more as more.
  // The engine writes the words over the picture of its view (T13d); a page without one says them beneath it.
  const missingNotice = missing.length > 0 && !native && <p className="color-missing-luts" role="status"
    title={missing.map(each => `${each.name}: ${each.message}`).join('\n')} data-test="missing-luts">
    {missing.length === 1 ? labels.missingLut(missing[0].name) : labels.missingLuts}
  </p>;
  // Highlight (pp. 2986–2987, 3170): Shift+H, and Alt+Shift+H for Highlight B/W; not of the grade of an adjustment layer, which says why.
  const layerOff = words.hint.studio.photoLayers['Highlight, Live Preview and the pickers work on the grade of a photo, not on that of an adjustment layer.'];
  const highlightButtons = <>
    <button type="button" className="color-tool" aria-pressed={modes.highlight !== 'off'} disabled={onLayer}
      title={onLayer ? layerOff : `${labels.highlight.highlight} (${shortcutOf('Shift+H')})`}
      onClick={() => modes.setHighlight(modes.highlight === 'off' ? 'highlight' : 'off')} data-test="highlight">{labels.highlight.highlight}</button>
    {modes.highlight !== 'off' && <button type="button" className="color-tool" aria-pressed={modes.highlight === 'bw'} title={`${labels.highlight.bw} (${shortcutOf('Alt+Shift+H')})`}
      onClick={() => modes.setHighlight(modes.highlight === 'bw' ? 'highlight' : 'bw')} data-test="highlight-bw">{labels.highlight.bw}</button>}
  </>;
  const viewerHidden = nodesOpen && nodesExpanded && viewerMode === 'normal';
  // Of a photo, what is said under the picture: that there is none to grade, or that the engine cannot draw it.
  const photoNote = !photoMode ? null : currentPhoto === null ? (photos.length === 0 ? said.photos.noPhotos : said.photos.emptyAlbum)
    : photoMonitor.shown.state === 'failed' && photoMonitor.shown.photo === currentPhoto.id ? said.photos.notDrawn : null;
  const photoMissing = photoMode && missing.length > 0 && <p className="color-missing-luts" role="status"
    title={missing.map(each => `${each.name}: ${each.message}`).join('\n')} data-test="missing-luts">
    {missing.length === 1 ? labels.missingLut(missing[0].name) : labels.missingLuts}
  </p>;
  const viewer = <section ref={viewerElement} tabIndex={-1} className="color-viewer" aria-label={labels.viewer} data-test="color-viewer"
    data-split={(!photoMode && comparison.splitting) || undefined} data-photo={photoMode || undefined}
    {...focusOf('viewer')}
    onContextMenu={(event) => {
      if (!(event.target instanceof Element) || !event.target.closest('[data-test="viewer-box"]')) return;
      event.preventDefault();
      openViewerMenu(event.clientX, event.clientY);
    }}>
    {(!nodesOpen || viewerMode !== 'normal') && grades.editing.problem && <div className="color-nodes-problem" role="alert">
      <span>{grades.editing.problem}</span><button type="button" aria-label={words.label.close} onClick={() => grades.editing.setProblem(null)}>×</button>
    </div>}
    {!photoMode && (tracking.status || tracking.running) && <div role="status" className="color-missing-luts">
      {tracking.status}
      {tracking.running ? <button type="button" className="btn" onClick={tracking.stop}>{labels.trackerPalette.stop}</button>
        : <button type="button" className="icon-btn" aria-label={words.label.close} onClick={() => tracking.setStatus(null)}>×</button>}
    </div>}
    {/* Of a photo: the timeline monitor shows it in place of its timeline (`viewer.photo`), with no transport, as it has no frames. */}
    {photoMode ? <section className="monitor" aria-label={words.label.studio.monitor.timelineTitle} data-monitor="timeline" hidden={viewerHidden}
      data-test="color-photo-monitor">
      <header className="monitor-head"><div className="color-viewer-heads">{viewerHead}<div className="color-viewer-modes" role="toolbar" aria-label={labels.compare.modes}
        data-test="photo-viewer-modes">{highlightButtons}</div></div></header>
      <Viewer bridge={bridge} native={native} monitor="timeline" active={photoMonitor.active && !viewerHidden} notice={noticeOf('timeline')} onRetry={onRetry} />
      {photoNote !== null && <p className="caption monitor-hint" role="status"
        title={photoMonitor.shown.state === 'failed' ? photoMonitor.shown.message : undefined} data-test="color-photo-note">{photoNote}
          {photoMonitor.shown.state === 'failed' && <><span lang="en"> · {photoMonitor.shown.message}</span>
            <button type="button" className="btn" onClick={photoMonitor.retry}>{words.label.studio.retryDisplay}</button></>}
        </p>}
      {photoMissing}
    </section> : <MonitorPane controls={timelineMonitor} bridge={bridge} native={native} active hidden={viewerHidden}
      notice={noticeOf('timeline')} onRetry={onRetry} hint={words.hint.studio.timeline.empty}
      switcher={<div className="color-viewer-heads">{viewerHead}<ComparisonBar comparison={comparison}>{highlightButtons}</ComparisonBar></div>}
      footer={missingNotice || shotMatch.notice || generateLut.notice ? <>{missingNotice}{shotMatch.notice && <p role="status" aria-busy={shotMatch.busy}
        className="color-missing-luts" data-test="shot-match-notice">{shotMatch.notice}
          <button type="button" className="btn" onClick={shotMatch.busy ? shotMatch.cancel : shotMatch.dismiss}>
            {shotMatch.busy ? words.label.cancel : words.label.close}</button></p>}
        {generateLut.notice && <p role="status" className="color-missing-luts" data-test="lut-notice">
          {generateLut.notice.kind === 'done' ? said.lutGenerated(generateLut.notice.path, generateLut.notice.ignored) +
            (generateLut.notice.omissions.length ? ' ' + words.label.studio.lutExcluded + ' · ' +
             generateLut.notice.omissions.map(why => why === 'effect' ? words.label.studio.lutEffects : 'Magic Mask').join(', ') : '') : said.lutFailed(generateLut.notice.message)}
          {generateLut.notice.kind === 'done' && window.clavilux?.revealExport &&
            <button type="button" className="btn" onClick={() => {
              if (generateLut.notice?.kind === 'done') void window.clavilux?.revealExport?.(generateLut.notice.path).catch(failed);
            }}>{words.label.studio.render.reveal}</button>}
          <button type="button" className="btn" onClick={generateLut.dismiss}>{words.label.close}</button></p>}</>
        : undefined} />}
    {viewerMode === 'cinema' && <button type="button" className="btn color-cinema-exit" onClick={() => setViewerMode('normal')} data-test="exit-cinema">
      {labels.exitCinema}</button>}
  </section>;
  const noTimeline = photoMode ? (photos.length === 0 ? said.photos.noPhotos : strip.photos.length === 0 ? said.photos.emptyAlbum : said.photos.noPhoto)
    : timelines.length === 0 ? words.hint.studio.cutPage.noTimeline : said.noClip;
  // What the node editor says in place of the levels of a photo's grade: of an adjustment layer, that it is one (and a line above the
  // editor names it); of a photo with layers, where its grade layer sits among them.
  const layerWords = words.label.studio.photoLayers;
  const layerSaid = words.hint.studio.photoLayers;
  const place = gradePlace(layersOf(currentPhoto));
  const joined = (first: string, second: string) => (/[。．]$/.test(first) ? `${first}${second}` : `${first} ${second}`);
  const levelNote = shownLayer !== null
    ? { label: layerWords['Adjustment layer'], title: layerSaid['An adjustment layer has a grade of its own, done to the layers below it.'] }
    : place.below + place.above === 0 ? { label: labels.photos.level, title: said.photos.level }
      : {
        label: `${labels.photos.level} · ${filled(layerWords['Layers below: {below}, above: {above}'], place)}`,
        title: joined(said.photos.level, layerSaid['The grade layer is where the grade of this version is done: the layers below it are graded, and those above it are not.']),
      };

  return <div ref={page} className="studio-body color-page" data-viewer-mode={viewerMode} data-merged={merged || undefined}
    data-split={(!photoMode && comparison.splitting) || undefined} data-subject={photoMode ? 'photos' : 'clips'}
    data-side={side ?? undefined} data-nodes={nodesOpen || undefined} data-nodes-expanded={(nodesOpen && nodesExpanded) || undefined} data-test="color-page">
    <div className="color-bar" role="toolbar" aria-label={labels.toolbar}>
      {sideButton('gallery', labels.gallery, Images)}
      {sideButton('luts', labels.luts, Layers3)}
      {sideButton('pool', words.label.studio.pool, FolderOpen)}
      {/* What the page grades (Resolve 21): the clips of the timeline, or photos, which the Photo page also opens it on. */}
      <select className="field color-filter" aria-label={labels.photos.subject} title={labels.photos.subject} value={photoMode ? 'photos' : 'clips'}
        onChange={(event) => { chooseSubject(event.target.value === 'photos'); event.currentTarget.blur(); }} data-test="color-subject">
        <option value="clips">{labels.photos.clips}</option>
        <option value="photos">{labels.photos.photos}</option>
      </select>
      <span className="color-tool-pair">
        <button type="button" className="color-tool" aria-pressed={clipsOpen} data-filtered={(!photoMode && filter !== 'all') || undefined}
          onClick={() => setClipsOpen(open => !open)} data-test="toggle-clips"><GalleryHorizontalEnd size={14} aria-hidden="true" />{labels.clips}</button>
        {!photoMode && camera && <button type="button" className="color-tool" title={words.label.studio.angleGradeHint}
          onClick={() => {
            setFilter('all');
            setChosenClips(new Set(visible.filter(({ clip }) => clip.source.kind === 'nested' && clip.source.timeline === camera.timeline
              && clip.source.track === camera.track).map(({ clip }) => clip.id)));
          }}>{words.label.studio.sameAngle}</button>}
        {!photoMode && <select className="field color-filter" aria-label={labels.clipFilter} value={filter} onChange={event => { setFilter(event.target.value as ClipFilter); event.currentTarget.blur(); }}
          data-test="clip-filter">
          {CLIP_FILTERS.map(each => <option key={each} value={each}>{labels.filter[each]}</option>)}
        </select>}
      </span>
      {/* A photo has no timeline: the mini-timeline is not offered while the page grades photos. */}
      <button type="button" className="color-tool" aria-pressed={miniOpen && !photoMode} disabled={photoMode} title={photoMode ? said.photos.noTimeline : undefined}
        onClick={() => setMiniOpen(open => !open)} data-test="toggle-mini">
        <Film size={14} aria-hidden="true" />{labels.timeline}</button>
      <button type="button" className="color-tool" aria-pressed={nodesOpen} onClick={() => setNodesOpen(open => !open)} data-test="toggle-nodes">
        <Workflow size={14} aria-hidden="true" />{labels.nodes}</button>
    </div>
    {side !== null && <section className="color-side" aria-label={side === 'gallery' ? labels.gallery : side === 'luts' ? labels.lutBrowser : undefined}
      data-panel={side} data-test="color-side" {...focusOf('side')}>
      {side === 'pool' ? pool : side === 'luts' ? <LutBrowser bridge={bridge} session={session} onApply={applyLut}
        canApply={grades.target !== null && editedNode?.kind === 'corrector'} missing={missing} timeline={selected} groups={groups} numbers={numbers}
        revealed={revealed} native={native} place={lutPlace} interpolation={keptColor({ color }).lut_interpolation} /> : gallery.panel}
    </section>}
    {viewerMode === 'cinema' ? createPortal(<div className="color-cinema" data-studio-portal="">{viewer}</div>, document.body) : viewer}
    {nodesOpen && <section className="color-nodes" aria-label={labels.nodeEditor} data-test="node-editor" {...focusOf('nodes')}>
      {shownLayer !== null && currentPhoto !== null && <p className="caption color-layer-line" role="status" data-test="color-layer-line">
        <span title={layerOff}>{filled(layerWords['Grade of the adjustment layer “{name}”'], { name: layerName(shownLayer, layerWords) })}</span>
        <button type="button" className="btn" onClick={() => setSubject({ album: strip.album, photo: currentPhoto.id })} data-test="color-layer-back">
          {layerWords['Back to the grade of the photo']}</button>
      </p>}
      <NodeEditor grade={grade} defaultNode={defaultNode?.id ?? null} level={shownLevel} levels={levels} onLevel={setLevel} current={currentNode} onCurrent={onCurrentNode}
        hint={noTimeline} target={grades.target} gradeKey={gradeKey} views={grades.views} focused={area === 'nodes'} editing={grades.editing}
        luts={nodeLuts} appendNode={appendNode} onWindowNode={openWindows}
        levelNote={photoMode ? levelNote : null} />
      <button type="button" className="icon-btn color-expand" aria-pressed={nodesExpanded} aria-label={labels.nodeEditor} title={labels.nodeEditor}
        onClick={() => setNodesExpanded(open => !open)} data-test="expand-nodes"><Expand size={13} /></button>
    </section>}
    {clipsOpen && <div className="color-thumbs-area" {...focusOf('thumbnails')} onContextMenu={grades.onThumbnailMenu}>
      {photoMode
        ? <PhotoStrip photos={strip.photos} media={mediaById} thumbnails={photoThumbnails} chosen={chosenPhotos} current={currentPhoto?.id ?? null}
          session={session} onPick={pickPhoto} hint={photos.length === 0 ? said.photos.noPhotos : said.photos.emptyAlbum} />
        : <ThumbnailTimeline clips={listed} media={mediaById} rate={selected?.rate ?? { num: 25, den: 1 }} cache={thumbnails}
          current={current?.clip.id ?? null} selected={chosenClips} onPick={pick} pictures={pictures} onPicture={onPicture}
          hint={selected === null ? noTimeline : filter !== 'all' && visible.length ? words.label.studio.studioNoClipMatch : said.noClips} reference={comparison.referenceClip} graded={graded.pictures} />}
    </div>}
    {miniOpen && !photoMode && selected !== null && <div className="color-mini-area" {...focusOf('mini')}>
      <MiniTimeline timeline={selected} numbers={numbers} frame={frame ?? 0} current={current?.clip.id ?? null} skipped={skipped}
        onClip={clipPressed} onSeek={timelineMonitor.seek} onEnable={enable} onSkip={skip} />
    </div>}
    <div className="color-palettes-area" {...focusOf('palettes')}>
      <PickerContext.Provider value={pickers.hub}>
      <MagicMaskContext.Provider value={maskPage}>
      <EffectPageContext.Provider value={effectPage.page}>
      <Palettes merged={merged} left={left} center={center} last={last} right={right} edited={edited} scopes={scopes.docked}
        windows={edit => <WindowPalette edit={edit} controls={windows} capturing={viewerInput.capturing} busy={viewerInput.busy} status={viewerInput.status} notice={viewerInput.notice} points={viewerInput.points}
          photo={photoMode ? said.photos.noKeyframes : null} warped={shownLayer !== null && warpedAbove(currentPhoto, shownLayer.id)} />}
        bodies={{ qualifier: edit => <QualifierPalette key={edit.interaction} edit={edit} />, key: edit => <KeyPalette key={edit.interaction} edit={edit} edited={edited} />,
          // Camera Raw, of the current clip where it is camera raw (pp. 3052–3057); Use Settings gives its settings to the selected clips with it.
          // Of a photo, the Raw tab of the Photo page: how its current version develops its camera raw.
          raw: () => (photoMode ? <RawTab bridge={bridge} session={session} revision={revision} photo={currentPhoto} media={mediaById}
            onProblem={paletteFailed} />
            : <CameraRawPalette bridge={bridge} session={session} revision={revision} timeline={selected} clip={current?.clip ?? null}
              chosen={visibleClips.filter(each => chosenClips.has(each.id))} media={mediaById} onFailure={paletteFailed} photo={photoMode} />),
          // A photo has no frames: nothing is tracked through them, and its grade has no keyframes.
          tracker: () => (photoMode ? <p className="caption color-empty" data-test="photo-no-tracking">{said.photos.noTracking}</p>
            : <TrackerPalette edited={edited} window={windows.selected?.id ?? null} run={tracking} />),
          keyframes: () => (photoMode ? <p className="caption color-empty" data-test="photo-no-keyframes">{said.photos.noKeyframes}</p> : <KeyframesPanel bridge={bridge} session={session} revision={revision} grade={shownGrade} target={grades.target} current={currentNode}
            onCurrent={onCurrentNode} span={keySpan} frame={frame} keys={keyframes} editing={grades.editing} onSeek={timelineMonitor.seek}
            onFailure={paletteFailed} hint={noTimeline} />) }}
        onLeft={(each) => { setLeft(each); setLast('left'); }} onCenter={(each) => { setCenter(each); setLast('center'); if (each === 'window' || each === 'tracker') setViewerTool('window'); if (each === 'qualifier') setViewerTool('qualifier'); }} onRight={setRight} />
      </EffectPageContext.Provider>
      </MagicMaskContext.Provider>
      </PickerContext.Provider>
    </div>
    {grades.menu}
    {viewerMenu && <CoveringMenu menu={viewerMenu} onClose={closeViewerMenu} />}
    {scopes.floating}
  </div>;
}

import { pageState, usePageState } from '../pageState';
import { useCallback, useContext, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type PointerEvent, type Ref, type ReactNode, type Dispatch, type SetStateAction } from 'react';
import { X } from 'lucide-react';
import { useWords } from '../../app/locale';
import { keyOf, type Key } from '../../app/keys';
import type { EngineBridge } from '../../bridge';
import { callEngine, writtenCacheSettings, writtenClipCache, type CacheMark, type CacheMode, type ClipCache, type Media, type Monitor, type Timeline as TimelineModel } from '../engine';
import { editingAllowed } from '../keys';
import { contextClick } from '../clicks';
import { pinchZoom, wheelSteps } from '../wheel';
import { LET_GO_HOLD_MS } from '../useMonitor';
import { duration, fitZoom, frameAt, HEADER_WIDTH, RULER_HEIGHT, scrollWindow, zoomAt } from './geometry';
import { Ruler } from './Ruler';
import { Scrub } from './scrub';
import { Sheet } from '../../app/Sheet';
import { AddSubtitleTrack, pageLanguage, TimelineMenu, type TrackMenu } from './SubtitleTrack';
import { Toolbar } from './Toolbar';
import { TrackRow, type TrackClipDrawing } from './TrackRow';
import type { HeightScope } from './TrackHeader';
import { ClipView, shownName } from './ClipView';
import { drawings, laneLoad, type LaneLoad, type TimelineLayout } from './coarse';
import { trackWindow, useTrackWindow } from './useTrackWindow';
import { Waveforms } from './waveforms';
import { useEditing } from './useEditing';
import { editKey, type EditAction, type EditContext } from './editKeys';
import { snapCandidates, type Marks } from './snap';
import type { AudioClipboard } from './VolumeLine';
import { refusalText } from '../inspector/refusal';
import { CoveringMenu } from '../color/CoveringMenu';
import type { Menu, MenuItem } from '../color/ColorMenu';
import type { ChannelContext } from '../inspector/ChannelSourceMenu';
import { AudioPlayhead, type AudioOverlayContext } from './AudioOverlay';
import { ClipKeyTracks, type ClipKeyTracksContext, type KeyTracksState } from './ClipKeyMarks';
import { KeyframeTracks } from './KeyframeTracks';
import { keyTrackHeights, type KeyTrackClipboard } from './keyTrack';
import { RetimeBars } from './RetimeBars';
import { OpenRetimeControls, type RetimeControlsState } from './useRetimeControls';
import { clipLocations } from './selection';
import { clipName, clockOf, timecode } from '../timecode';
import { TimelineClock } from './clock';
import { AngleEditor } from '../media/AngleEditor';
import { NestedTimelines, nestedName } from './nested';
import { MulticamClipActions, multicamKeyDown, multicamMenu } from './multicamClip';
import type { Edit } from './commands';
import { overlayOpen } from '../../app/overlay';
import { clipOf, type ShownMarker } from './markers';
import { MarkerDialog } from './MarkerDialog';
import { MarkerMarks } from './MarkerMarks';
import { useAutoAlign } from './autoAlign';
import { useMarkerText } from './markerWords';
import { RenameClip } from './RenameClip';
import { useMarkers } from './useMarkers';
import { useFairlightText } from '../fairlight/words';
import { storeCacheMachine, storedCacheMachine } from '../settings/cacheMachine';
import { CacheBandsView, CacheJobBar, sequenceAsk, sequenceLabel, useCacheBands, useCacheRendering, type CacheAsk } from './cacheBands';
import './timeline.css';

/** A view of the accepted engine project. Scrolling, zoom and track height do not add undo steps. */
export interface TimelineHandle {
  applyEffect: (effect: import('../effects/drag').Effect) => void;
  keyDown: (key: Key) => boolean;
  /** Do an edit that a button of the page asks for, as its key would. */
  perform: (action: EditAction) => boolean;
  canPerform: (action: EditAction) => boolean;
  clearTransition: () => void;
  /** The In and Out points of the timeline, which exist only on the page: an export may be of the part between them. */
  marks: () => Marks;
  /** Clip commands shared with the page-owned context menu. */
  clipboardItems: (clip?: string) => TrackMenu['items'];
  /** The items that a multicam clip adds to a clip's right-click menu, for a page that draws the menu of a clip of sound itself. */
  multicamItems?: (clip: string) => MenuItem[];
}
/** What of a timeline a view shows: the pixels of a frame, how far it is scrolled, and how wide it is. */
export interface TimelineView { scale: number; left: number; width: number }
/** Persistent view coordinates; viewport width is measured from the current layout. */
export interface TimelineViewport { scale: number; left: number; top: number; heights: Record<string, number> }
export type TimelineScrolling = 'fixed' | 'page' | 'none';
/** What a timeline that only shows answers an edit with: nothing is sent. The same call each time, so that no row is drawn again for it. */
const noEdit = async () => false;
/** No lane drawn coarsely: what every timeline begins with. */
const NO_LANES: ReadonlySet<string> = new Set();
export function Timeline({ timeline, media, bridge, session, revision, frame, playing, onSeek, source = null, focus = 'timeline', onSpeed, onSelection, onTransition, onCue, ref,
  cut = false, overview = false, center = false, trackHeight = 72, indicator = null, detail = null, onView, label, hiddenTracks, drawClip, onClipContext, onCopyClips, onTrackSelect, selectedTracks, audioOnlyDrop, gainLine = true, trackDecoration, afterTracks, gainLineDisabled, automationRange, viewport, scrolling, trackMenuItems,
  headerDetail, renameOnClick = false, lockedHeights, groupResize = false, onMarks, curvesOpen = false, onCurves, keyTracks, retimeControls, readOnly = false, onNewTimeline, waitingForMonitor = false }: {
  onNewTimeline?: () => void; waitingForMonitor?: boolean;
  timeline: TimelineModel | null; media: readonly Media[]; bridge: Pick<EngineBridge, 'call' | 'onEvent'>; session: number;
  revision: number; frame: number; playing: boolean; onSeek: (frame: number, scrubbing: boolean) => void;
  source?: EditContext['source']; focus?: Monitor; onSpeed?: (clips: string[]) => void; onSelection?: (clips: string[]) => void;
  onTransition?: (transition: string | null) => void;
  /** The subtitle chosen, for the inspector; `open` where it was added or double-clicked, to be written in. */
  onCue?: (cue: string | null, open: boolean) => void; ref?: Ref<TimelineHandle>;
  /** A timeline of the Cut page: its Track 1 is magnetic, and the keys are those of the Cut page. */
  cut?: boolean;
  /**
   * The whole timeline at once, as the upper timeline of the Cut page: it is always fitted to its
   * width, has no tool bar, and a press on a track moves the playhead there.
   */
  overview?: boolean;
  /** The playhead kept in the middle, as the lower timeline of the Cut page keeps it. */
  center?: boolean;
  /**
   * A timeline that shows and edits nothing, as the one of the Deliver page: a press on a track moves the playhead there, the
   * wheel and the keys zoom and fit, and that is all. It has no tool bar, no menu and no markers to press; its clips are not
   * chosen, moved or dropped onto, and the switches of its tracks are not shown (a page puts its own in `headerDetail`).
   */
  readOnly?: boolean;
  /** How high a track is until it is made higher or lower. */
  trackHeight?: number;
  /** The edit point that Smart Insert would go in at, marked on the timeline. */
  indicator?: number | null;
  /** The frames that another view of this timeline shows, marked on this one. */
  detail?: { from: number; to: number } | null;
  /** Told of the view as it scrolls or zooms. */
  onView?: (view: TimelineView) => void;
  /** Optional page-owned view state; Edit and Cut keep their existing local state. */
  viewport?: { value: TimelineViewport; update: Dispatch<SetStateAction<TimelineViewport>> };
  /** Fairlight's explicit scrolling mode; absent means the existing Follow/center controls. */
  scrolling?: TimelineScrolling;
  /** The name of the region, where a page shows more than one view of a timeline. */
  label?: string;
  /** View filtering only; editing still sees the complete, accepted timeline. */
  hiddenTracks?: readonly string[];
  drawClip?: (props: TrackClipDrawing) => ReactNode;
  onClipContext?: (clip: string, x: number, y: number, channel: ChannelContext) => void;
  onCopyClips?: (clips: readonly string[]) => boolean;
  /**
   * A page's own items of a track header's right-click menu (Fairlight: Change Track Color, Lock
   * Track Height To, Create Group); given, the menu opens over the viewer and takes submenus.
   */
  trackMenuItems?: (track: string) => MenuItem[];
  /** What a page shows in each track header beside the name; made once per track, not per frame. */
  headerDetail?: (track: import('../engine').Track) => ReactNode;
  /** A single click on a header's name writes it (Fairlight). */
  renameOnClick?: boolean;
  /** Tracks whose height is locked: neither the wheel nor a drag of several tracks changes them. */
  lockedHeights?: readonly string[];
  /** Alt+drag of a header's edge sizes the selected tracks, Ctrl+Alt+drag all of them (Fairlight). */
  groupResize?: boolean;
  /** Told of the In and Out points as they change. */
  onMarks?: (marks: Marks) => void;
  /** The Curve Editor of the page: whether it is open, and what its button in the tool bar does. It must stay the same call. */
  curvesOpen?: boolean; onCurves?: () => void;
  /**
   * The keys of clips shown on the timeline (the Edit page): given, a clip of picture whose transform
   * or crop has keys shows them along its lower edge and has a button that opens its keyframe track
   * beneath it (Reference Manual 20, pp. 1108–1111); `open` are the clips whose tracks are open, which
   * the page keeps (`useKeyTracks`). Left out, no clip shows keys and nothing is mounted for them.
   */
  keyTracks?: KeyTracksState;
  /**
   * The Retime Controls of clips (the Edit page): given, Ctrl+R and Retime Controls of a clip's
   * right-click menu show them on the selected clips or put them away, and they are laid over the
   * clips that they are open on (`RetimeBars`; Reference Manual 20, pp. 1070–1077). `open` are
   * those clips, which the page keeps (`useRetimeControls`). Left out, or with none open, nothing
   * is mounted for them.
   */
  retimeControls?: RetimeControlsState;
  onTrackSelect?: (track: string) => void;
  /** View-only selection shared with the mixer; it does not change edit destination tracks. */
  selectedTracks?: readonly string[];
  audioOnlyDrop?: boolean;
  gainLine?: boolean;
  gainLineDisabled?: (id: string) => boolean;
  trackDecoration?: (track: import('../engine').Track, geometry: { scale: number; from: number; to: number; height: number; snapping: boolean }) => ReactNode;
  afterTracks?: (geometry: { scale: number; from: number; to: number; snapping: boolean }) => ReactNode;
  automationRange?: {from:number;to:number} | null;
}) {
  const words = useWords();
  const labels = words.label.studio.timeline;
  const t = useFairlightText();
  const root = useRef<HTMLElement>(null);
  const audioClipboard = useRef<AudioClipboard>({ keys: [] });
  useEffect(() => { audioClipboard.current.keys = []; }, [session]);
  // The keys copied in a keyframe track, for all the tracks open on this timeline; another session begins with none.
  const keyClipboard = useRef<KeyTrackClipboard>({ settings: [] });
  useEffect(() => { keyClipboard.current.settings = []; }, [session]);
  const scroll = useRef<HTMLDivElement>(null);
  const draw = useRef<number | null>(null);
  const page = cut ? 'cut' : readOnly ? 'read-only' : viewport ? 'fairlight' : 'edit';
  const keptPage = pageState(bridge, session, overview ? 'overview' : page, timeline?.id);
  const [localViewport, setLocalViewport] = usePageState<TimelineViewport>(keptPage, 'localViewport', { scale: 4, left: 0, top: 0, heights: {} });
  const position = viewport?.value ?? localViewport;
  const setPosition = viewport?.update ?? setLocalViewport;
  // Which tracks are drawn: those scrolled into view and a little beyond (see `useTrackWindow`).
  const rowsWindow = useTrackWindow(scroll, position.top);
  const readRows = rowsWindow.read;
  // Where the tracks lie as they are drawn, for what is worked out from where the pointer is and not from an element under it.
  const layout = useRef<TimelineLayout>({ tracks: [], rows: new Map() });
  // The track that the keyboard is in, and the one that a pointer is pressed on: they stay drawn, and the one pressed stays drawn as it is.
  const kept = useRef<{ focus: string | null; press: string | null }>({ focus: null, press: null });
  // Whether the drawing of a lane was put off because it was pressed, and a count that has it looked at again when it is let go.
  const deferred = useRef(false);
  const [settled, setSettled] = useState(0);
  const lanesBefore = useRef<ReadonlySet<string>>(NO_LANES);
  const scrolledNow = useRef<() => void>(() => {});
  const [width, setWidth] = useState(800);
  const measuredWidth = useRef(width); measuredWidth.current = width;
  const view = useMemo(() => ({ scale: position.scale, left: position.left, width }), [position.scale, position.left, width]);
  const setView = useCallback((update: SetStateAction<TimelineView>) => setPosition(old => {
    const next = typeof update === 'function' ? update({ scale: old.scale, left: old.left, width: measuredWidth.current }) : update;
    return old.scale === next.scale && old.left === next.left ? old : { ...old, scale: next.scale, left: next.left };
  }), [setPosition]);
  const heights = position.heights;
  const setHeights = useCallback((update: SetStateAction<Record<string, number>>) => setPosition(old => ({ ...old,
    heights: typeof update === 'function' ? update(old.heights) : update })), [setPosition]);
  const [follow, setFollow] = usePageState(keptPage, 'follow', true);
  // The menu of a right-click, where one is open.
  const [menu, setMenu] = useState<(TrackMenu & { clipboard?: false }) | { x: number; y: number; items: MenuItem[]; clipboard: true } | null>(null);
  // The menu of a track header with a page's own items, where one is open.
  const [headerMenu, setHeaderMenu] = useState<Menu | null>(null);
  const closeMenu = useCallback(() => { setMenu(null); setHeaderMenu(null); }, []);
  useEffect(closeMenu, [session, timeline?.id, closeMenu]);
  const [held, setHeld] = useState<{ frame: number; dragging: boolean } | null>(null);
  const drag = useRef<{ frame: number } | null>(null);
  const now = useRef({ view, onSeek, overview, frame, heights, trackHeight, lockedHeights, selectedTracks });
  const scrub = useMemo(() => new Scrub((to, scrubbing) => now.current.onSeek(to, scrubbing)), []);
  const waves = useMemo(() => new Waveforms(bridge, session), [bridge, session]);
  useEffect(() => { waves.connect(); return () => waves.disconnect(); }, [waves]);
  useEffect(() => () => scrub.cancel(), [scrub]);
  const byId = useMemo(() => new Map(media.map(item => [item.id, item])), [media]);
  // What writes the frames of the timeline as timecode: its rate, and the timecode that it starts at. The same until one of them changes.
  const clock = useMemo(() => (timeline ? clockOf(timeline) : null),
    [timeline?.rate.num, timeline?.rate.den, timeline?.start_timecode?.frame, timeline?.start_timecode?.drop_frame]);
  const end = useMemo(() => timeline ? duration(timeline) : 0, [timeline]);
  const last = end; // The cut just beyond the final picture is a valid edit position.
  // The frame under the playhead as it is shown: where it is dragged or was let go, until the
  // transport tells it. The edits, the marks and the zoom take it, as DaVinci Resolve takes the frame shown.
  const shown = held?.frame ?? frame;
  now.current = { view, onSeek, overview, frame: shown, heights, trackHeight, lockedHeights, selectedTracks };
  const tracks = useMemo(() => timeline ? [
    ...timeline.tracks.filter(track => track.kind === 'subtitle').reverse(),
    ...timeline.tracks.filter(track => track.kind === 'video').reverse(),
    ...timeline.tracks.filter(track => track.kind === 'audio'),
  ].filter(track => !hiddenTracks?.includes(track.id)) : [], [timeline, hiddenTracks]);
  const tracksNow = useRef(tracks); tracksNow.current = tracks;
  // What the wheel with Shift has turned that is no step of the heights of the tracks yet, on macOS (`wheelSteps`): for the
  // tracks of the picture and for those of the sound apart, as each part is sized apart.
  const pictureRest = useRef(0);
  const soundRest = useRef(0);
  // What the clips with keys and their keyframe tracks are given stays the same as the playhead moves:
  // they move it, and ask where it is, through these.
  const seekNow = useCallback((to: number, scrubbing: boolean) => now.current.onSeek(to, scrubbing), []);
  const playheadNow = useCallback(() => now.current.frame, []);
  const openKeyTracks = keyTracks?.open;
  const toggleKeyTrack = keyTracks?.onToggle;
  const keyContext = useMemo<ClipKeyTracksContext | null>(() => openKeyTracks && toggleKeyTrack
    ? { open: new Set(openKeyTracks), onToggle: toggleKeyTrack, onSeek: seekNow } : null, [openKeyTracks, toggleKeyTrack, seekNow]);
  // The room that a track makes beneath its clips for the keyframe tracks open on it: none, and the same map, where none is open.
  const keyHeights = useMemo(() => keyTrackHeights(timeline, openKeyTracks), [timeline, openKeyTracks]);

  useLayoutEffect(() => {
    const element = scroll.current;
    if (!element) return;
    const measure = () => {
      const width = Math.max(1, element.clientWidth - HEADER_WIDTH);
      setWidth(width);
      readRows();
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => { observer.disconnect(); if (draw.current !== null) cancelAnimationFrame(draw.current); draw.current = null; };
  }, [timeline?.id, readRows]);
  useLayoutEffect(() => {
    if (!scroll.current) return;
    if (scroll.current.scrollLeft !== view.left) scroll.current.scrollLeft = view.left;
    if (scroll.current.scrollTop !== position.top) scroll.current.scrollTop = position.top;
  }, [view.left, view.scale, position.top, timeline?.id, session]);
  useEffect(() => {
    const stop = () => { scrub.cancel(); drag.current = null; setHeld(null); };
    stop();
    window.addEventListener('blur', stop);
    return () => window.removeEventListener('blur', stop);
  }, [timeline?.id, session, scrub]);
  useEffect(() => {
    if (held && !held.dragging && (frame === held.frame || playing)) setHeld(null);
  }, [frame, playing, held]);
  useEffect(() => {
    if (!held || held.dragging) return;
    const timer = setTimeout(() => setHeld(null), LET_GO_HOLD_MS);
    return () => clearTimeout(timer);
  }, [held]);
  useEffect(() => {
    if (scrolling !== undefined || !follow || drag.current || overview) return;
    setView(old => {
      const x = frame * old.scale;
      return x >= old.left && x <= old.left + old.width * 0.9 ? old : { ...old, left: Math.max(0, x - old.width * 0.15) };
    });
  }, [frame, playing, follow, scrolling, setView, overview]);
  useEffect(() => {
    if (scrolling !== 'page' || (!playing && !held?.dragging)) return;
    setView(old => {
      const x = shown * old.scale;
      return x >= old.left && x < old.left + old.width ? old : { ...old, left: Math.max(0, Math.floor(x / old.width) * old.width) };
    });
  }, [shown, playing, held?.dragging, scrolling, setView]);

  /**
   * Zoom by `factor`, centred on the playhead as DaVinci Resolve zooms (Reference Manual 20, p. 711):
   * the playhead stays where it is in the view, and one out of the view is brought to its middle.
   */
  const zoom = useCallback((factor: number) => now.current.overview ? undefined : setView(old => {
    const playhead = now.current.frame * old.scale - old.left;
    if (playhead >= 0 && playhead <= old.width) {
      const next = zoomAt(old.scale, old.left, playhead, factor);
      return { ...old, scale: next.scale, left: next.scroll };
    }
    const scale = zoomAt(old.scale, old.left, 0, factor).scale;
    return { ...old, scale, left: Math.max(0, Math.round(now.current.frame * scale - old.width / 2)) };
  }), [setView]);
  // Fitting reads the end when it is asked for, so that the bar is not drawn again as the timeline changes.
  const ends = useRef(end);
  ends.current = end;
  // The zoom that fitting left, and the one it was at before, which Shift+Z goes back to.
  const unfit = useRef<{ fitted: number; scale: number } | null>(null);
  /**
   * Shift+Z, as DaVinci Resolve has it: the whole timeline fitted to the view; pressed again, the
   * zoom that was before, around the playhead where it is now (Reference Manual 20, p. 711).
   */
  const fit = useCallback(() => setView(old => {
    const was = unfit.current;
    if (was && was.fitted === old.scale) {
      unfit.current = null;
      return { ...old, scale: was.scale, left: Math.max(0, Math.round(now.current.frame * was.scale - old.width / 2)) };
    }
    const scale = fitZoom(ends.current, old.width);
    unfit.current = { fitted: scale, scale: old.scale };
    return { ...old, scale, left: 0 };
  }), [setView]);
  // The whole timeline is always shown in an overview, as it grows and as the view is made wider.
  useEffect(() => {
    if (!overview) return;
    setView(old => { const scale = fitZoom(end, old.width); return old.scale === scale && old.left === 0 ? old : { ...old, scale, left: 0 }; });
  }, [overview, end, view.width]);
  // The playhead in the middle of a view that keeps it there, unless the playhead is being dragged.
  const dragging = held?.dragging === true;
  useEffect(() => {
    if (!(center || scrolling === 'fixed') || dragging) return;
    setView(old => { const left = Math.max(0, Math.round(shown * old.scale - old.width / 2)); return old.left === left ? old : { ...old, left }; });
  }, [center, scrolling, dragging, shown, view.scale, view.width, setView]);
  useEffect(() => { onView?.(view); }, [view, onView]);
  const openRetime = retimeControls?.open;
  const toggleRetime = retimeControls?.onToggle;
  // What the clips with speed points read: the same until controls are opened or closed, and null while none are open.
  const retimeOpen = useMemo(() => (openRetime && openRetime.length > 0 ? new Set(openRetime) : null), [openRetime]);
  /**
   * Bring a span of a track into view: scrolled to where it is not seen, across and down; with
   * `near`, zoomed in as well, until it takes a third of the view (at least twice the zoom there
   * was), which is what a double click on a lane drawn coarsely asks for. An overview stays fitted.
   */
  const reveal = useCallback((span: { track: string; start: number; length: number }, near: boolean) => {
    if (!now.current.overview) setView(old => {
      const scale = near ? Math.min(64, Math.max(old.scale * 2, old.width / 3 / Math.max(1, span.length))) : old.scale;
      const begins = span.start * scale;
      const ends = (span.start + span.length) * scale;
      if (scale === old.scale && begins >= old.left && ends <= old.left + old.width) return old;
      return { ...old, scale, left: Math.max(0, Math.round((begins + ends) / 2 - old.width / 2)) };
    });
    const element = scroll.current;
    const row = layout.current.rows.get(span.track);
    if (!element || !row || !(element.clientHeight > 0)) return;
    const top = element.scrollTop;
    const to = row.top - RULER_HEIGHT < top ? row.top - RULER_HEIGHT : row.top + row.height > top + element.clientHeight ? row.top + row.height - element.clientHeight : top;
    if (to !== top) { element.scrollTop = Math.max(0, to); scrolledNow.current(); }
  }, [setView]);
  const scrolled = useCallback(() => scrolledNow.current(), []);
  const editing = useEditing({ page, timeline, media, bridge, session, revision, frame: shown, focus, source, root, scroll, view, onSeek, fit, zoom, onSpeed, onRetime: toggleRetime, onSelection, onTransition, onCue, onCopyClips, cut, audioOnlyDrop,
    layout, onReveal: reveal, onScrolled: scrolled });
  const mt = useMarkerText();
  // The markers of the timeline and of its clips, and their keys; an overview draws them, and no more.
  const markers = useMarkers({ timeline, frame: shown, focus, selected: editing.selected, edit: editing.edit, onSeek, setProblem: editing.setProblem, enabled: !overview && !readOnly });
  // Auto Align Clips of the clips selected (pp. 809–810), in a clip's menu.
  const aligning = useAutoAlign(bridge, session, timeline?.id ?? null, editing.setProblem, id => {
    for (const track of timeline?.tracks ?? []) {
      if (track.kind === 'subtitle') continue;
      const clip = track.clips.find(item => item.id === id);
      if (clip) return shownName(clip, clip.source.kind === 'media' ? byId.get(clip.source.media) : undefined, labels.color, nested);
    }
    return id;
  });
  // A key is the markers' first (M, Shift+M, Alt+M, Shift+Up and Shift+Down, and Delete with a marker chosen), else an edit's.
  // A timeline that only shows takes the keys that fit and zoom it, and no other.
  // A multicam clip, on a page that lets it do more: its edits, sent as one transaction each, and its keys (1 to 9, Alt with 1 to 9, F).
  const multicamActions = useContext(MulticamClipActions);
  const [removal, setRemoval] = useState<{ revision: number; op: Edit } | null>(null);
  const addTrackKind = (kind: 'video' | 'audio') => {
    if (timeline) void editing.apply({ revision, ops: [{ edit: 'add_track', timeline: timeline.id, kind }] });
  };
  const sendMulticam = (edit: Edit) => void editing.apply({ revision, ops: [edit] });
  const multicamKeys = (key: Key) => !overview && !overlayOpen() && !document.querySelector('dialog[open]') && multicamKeyDown(key, {
    timeline, frame: shown, selected: [...editing.selected], names: nested, focus, actions: multicamActions, send: sendMulticam });
  const keyDown = (key: Key) => {
    if (waitingForMonitor) return false;
    if (!readOnly) return markers.keyDown(key) || multicamKeys(key) || editing.keyDown(key);
    const action = editKey(key);
    return action !== null && (action.kind === 'fit' || action.kind === 'zoom') && editing.perform(action);
  };
  const opened = markers.open === null ? null : markers.shown.find(each => each.key === markers.open) ?? null;
  // The clip that the marker whose dialog is open is of, where it is of one.
  const openedOf = opened === null || opened.clip === null || !timeline ? null : clipOf(timeline, opened.clip)?.clip ?? null;
  // The frames that a marker dragged snaps to: what a clip snaps to, and the other markers. The same call, whatever the playhead does.
  const snapNow = useRef({ timeline, frame: shown, marks: editing.marks, markers: markers.shown });
  snapNow.current = { timeline, frame: shown, marks: editing.marks, markers: markers.shown };
  const markerCandidates = useCallback((except: string) => {
    const { timeline, frame, marks, markers } = snapNow.current;
    if (!timeline) return [];
    return [...new Set([...snapCandidates({ ...timeline, markers: [] }, [], frame, marks), ...markers.filter(each => each.key !== except).map(each => each.from)])].sort((a, b) => a - b);
  }, []);
  // The clip whose name is being written, where the dialog of it is open.
  const [renaming, setRenaming] = useState<string | null>(null);
  useEffect(() => { setRenaming(null); }, [session, timeline?.id]);
  const renamed = renaming === null || !timeline ? null : clipOf(timeline, renaming)?.clip ?? null;
  // The names of the other timelines, which a clip cut from one is called by.
  const nested = useContext(NestedTimelines);
  /** What a clip is shown by without a name of its own: the name of its media or of the timeline that it is cut from, or what it is. */
  const mediaName = (clip: NonNullable<typeof renamed>) => clipName({ source: clip.source }, media)
    ?? (clip.source.kind === 'media' ? clip.source.media : clip.source.kind === 'nested' ? nestedName(clip.source, nested)
      : clip.source.kind === 'title' ? clip.source.text : labels.color);
  // The commands of a clip's right-click menu: those of the clipboard, Rename Clip and, on a page that has them, the Retime Controls of a clip of media.
  // The render cache: its bands under the ruler, and a render of it asked for (plan of phase 6, RC9 and RC19).
  const cacheBands = useCacheBands(bridge, session, timeline?.id ?? null);
  const cacheRendering = useCacheRendering(bridge, session);
  const cacheWords = words.label.studio.cache;
  const cacheBusy = cacheRendering.job?.state === 'running' || cacheRendering.job?.state === 'paused';
  const renderCache = (asked: CacheAsk) => {
    cacheRendering.render(asked).catch((error: unknown) => editing.setProblem(refusalText(error, words.hint.studio)));
  };
  // Render Cache Fusion Output and Render Cache Color Output of a clip of picture, and Render Cache for Selected Clips (p. 204).
  const cacheItems = (clip: string): TrackMenu['items'] => {
    const found = timeline ? clipLocations(timeline).get(clip) : undefined;
    if (!timeline || !found || found.track.kind !== 'video') return [];
    const fusion: CacheMark = found.clip.cache?.fusion_output ?? 'auto';
    const color = found.clip.cache?.color_output === true;
    const mark = (next: CacheMark, colored: boolean) => {
      const cache: ClipCache = writtenClipCache({ fusion_output: next, color_output: colored }) ?? {};
      void editing.edit([{ op: 'set_clip_cache', timeline: timeline.id, clip, cache }]);
    };
    const marks = [['auto', 'Render Cache Fusion Output: Auto'], ['on', 'Render Cache Fusion Output: On'], ['off', 'Render Cache Fusion Output: Off']] as const;
    const chosen = editing.selected.has(clip) ? [...editing.selected] : [clip];
    return [
      ...marks.map(([each, label]) => ({ id: `cache-fusion-${each}`, label: cacheWords[label], checked: fusion === each, disabled: editing.pending, run: () => mark(each, color) })),
      { id: 'cache-color-output', label: cacheWords['Render Cache Color Output'], checked: color, disabled: editing.pending, run: () => mark(fusion, !color) },
      { id: 'cache-render-selected', label: cacheWords['Render Cache for Selected Clips'], disabled: cacheBusy, run: () => renderCache({ clips: chosen }) },
    ];
  };
  // The render cache items of the Playback menu (pp. 200-205): the mode of the project, the pause of the work done unasked, and a
  // render of the cache between In and Out or of the selected clips, or of the sequence (after every layer) between In and Out or of
  // the whole timeline. The settings are asked of the engine as the menu opens.
  const openPlaybackMenu = (anchor: HTMLElement) => {
    const box = anchor.getBoundingClientRect();
    const failed = (error: unknown) => editing.setProblem(refusalText(error, words.hint.studio));
    callEngine(bridge, 'cache.status').then(status => {
      const settings = status.settings ?? {};
      const mode: CacheMode = settings.mode ?? 'smart';
      const paused = status.background.paused;
      const modes = [['off', 'Render Cache: Off'], ['smart', 'Render Cache: Smart'], ['user', 'Render Cache: User']] as const;
      const { in: from, out: to } = editing.marks;
      const sequence = sequenceAsk(editing.marks);
      const chosen = [...editing.selected];
      setHeaderMenu({ x: box.left, y: box.bottom, label: cacheWords['Playback'], items: [
        ...modes.map(([each, label]) => ({ id: `cache-mode-${each}`, label: cacheWords[label], checked: mode === each, disabled: editing.pending,
          run: () => void editing.edit([{ op: 'set_cache_settings', settings: writtenCacheSettings({ ...settings, mode: each }) ?? {} }]) })),
        { id: 'cache-pause', label: cacheWords['Pause background caching'], checked: paused, run: () => {
          storeCacheMachine({ ...storedCacheMachine(), paused: !paused });
          callEngine(bridge, 'background.pause', { paused: !paused }).catch(failed);
        } },
        { id: 'cache-render-in-out', label: cacheWords['Render Cache Between In and Out'], disabled: cacheBusy || from === null || to === null || to <= from,
          run: () => { if (from !== null && to !== null) renderCache({ from, to }); } },
        { id: 'cache-render-sequence', label: cacheWords[sequenceLabel(editing.marks)], disabled: cacheBusy || sequence === null,
          run: () => { if (sequence) renderCache(sequence); } },
        { id: 'cache-render-chosen', label: cacheWords['Render Cache for Selected Clips'], disabled: cacheBusy || chosen.length === 0, run: () => renderCache({ clips: chosen }) },
      ] });
    }, failed);
  };
  // The bar is drawn again only where what it shows changes: it is given one function, which opens the menu as it is now.
  const playbackMenu = useRef(openPlaybackMenu); playbackMenu.current = openPlaybackMenu;
  const onPlaybackMenu = useCallback((anchor: HTMLElement) => playbackMenu.current(anchor), []);
  const clipItems = (clip?: string): TrackMenu['items'] => {
    const items = editing.clipboard.items(clip);
    const found = clip && timeline ? clipLocations(timeline).get(clip) : undefined;
    if (!clip || !found) return items;
    return [...items, { id: 'rename-clip', label: mt('Rename Clip'), disabled: found.track.locked || editing.pending, run: () => setRenaming(clip) },
      ...(toggleRetime && found.clip.source.kind === 'media' ? [{ id: 'retime-controls', label: t('Retime Controls'), run: () => toggleRetime([clip]) }] : []),
      ...aligning.items(editing.selected.has(clip) ? editing.selected : new Set([clip]), editing.pending),
      ...cacheItems(clip)];
  };
  // What a multicam clip adds to the menu: Switch Multicam Clip Angle, Flatten Multicam Clip, Open in Timeline and Match Frame.
  const multicamItems = (clip: string): MenuItem[] => (!multicamActions || !timeline ? [] : multicamMenu({ timeline, clip, selected: [...editing.selected], frame: shown,
    names: nested, actions: multicamActions, pending: editing.pending, text: key => words.label.studio.multicamClip[key],
    openText: words.label.studio.multicam['Open in Timeline'], send: sendMulticam }));
  const clipboardMenu = useRef(editing.clipboard.items); clipboardMenu.current = editing.clipboard.items;
  const [editingAngles, setEditingAngles] = useState(false);
  useEffect(() => setEditingAngles(false), [timeline?.id, session]);
  const toolbarState = useRef({ markers, editing, timeline, mt });
  toolbarState.current = { markers, editing, timeline, mt };
  const openEditMenu = useCallback((anchor: HTMLElement) => {
    const button = anchor.getBoundingClientRect();
    const current = toolbarState.current;
    const labels = words.label.studio;
    setMenu({ x: button.left, y: button.bottom, items: [
      { id: 'add-marker', label: current.mt('Add Marker') + ' · M', disabled: !current.timeline || current.editing.pending, run: current.markers.mark },
      ...([['insert', labels.editInsert, 'F9'], ['overwrite', labels.editOverwrite, 'F10'], ['replace', labels.editReplace, 'F11'],
        ['place_on_top', labels.cutPage.placeOnTop, 'F12'], ['append', labels.cutPage.append, 'Shift+F12']] as const).map(([edit, label, key]) =>
        ({ id: 'source-' + edit, label: label + ' · ' + key, disabled: !current.timeline || current.editing.pending,
          run: () => { current.editing.perform({ kind: 'place', edit }); } })),
      ...(timeline?.multicam ? [{ id: 'edit-angles', label: words.label.studio.multicam['Edit angles'], run: () => setEditingAngles(true) }] : []),
      ...clipboardMenu.current()], clipboard: true });
  }, [timeline?.multicam, words]);
  const audioFailure = useCallback((error: unknown) => editing.setProblem(refusalText(error, words.hint.studio)), [editing.setProblem, words.hint.studio]);
  const audioContext = useMemo<AudioOverlayContext | undefined>(() => timeline ? {
    bridge, timeline: timeline.id, revision, session, sampleRate: timeline.sample_rate,
    snapping: editing.snapping, marks: editing.marks, clipboard: audioClipboard.current, gainLine, onSeek, onFailure: audioFailure,
  } : undefined, [bridge, timeline?.id, timeline?.sample_rate, revision, session, editing.snapping, editing.marks, gainLine, onSeek, audioFailure]);
  useImperativeHandle(ref, () => ({ keyDown, applyEffect: editing.applyEffect, perform: waitingForMonitor ? () => false : editing.perform, canPerform: waitingForMonitor ? () => false : editing.canPerform, clearTransition: editing.clearTransition, marks: () => editing.marks, clipboardItems: clipItems, multicamItems }));
  useEffect(() => {
    const element = scroll.current;
    if (!element) return;
    // The wheel as DaVinci Resolve takes it on the timeline (Reference Manual 20, p. 712): with Alt
    // it zooms, with Ctrl it goes back and forward in time, with Shift it makes the tracks of the
    // part under the pointer (picture and subtitles, or sound) higher or lower; alone it scrolls the
    // tracks. A wheel turned with Shift may be told as a sideways one. The heights go by a step of
    // 8 pixels for each event, and on macOS for each detent that a swipe adds up to (`wheelSteps`).
    // On macOS a pinch of the trackpad is told as the wheel with Control held (`pinchZoom`): it
    // zooms, as it zooms the node editors and the curves, and ⌘ with the wheel goes in time.
    const wheel = (event: WheelEvent) => {
      const by = event.deltaY !== 0 ? event.deltaY : event.deltaX;
      if (by === 0) return;
      const pinch = event.metaKey || event.altKey ? null : pinchZoom(event);
      if (pinch !== null) {
        event.preventDefault();
        zoom(pinch);
      } else if (event.altKey && !event.ctrlKey && !event.metaKey) {
        event.preventDefault();
        zoom(Math.exp(-by * 0.002));
      } else if ((event.ctrlKey || event.metaKey) && !event.altKey) {
        event.preventDefault();
        element.scrollLeft = Math.max(0, element.scrollLeft + by);
        setView(old => ({ ...old, left: element.scrollLeft }));
      } else if (event.shiftKey) {
        event.preventDefault();
        const pointed = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-track]')?.dataset.kind : undefined;
        const sound = pointed === 'audio';
        const steps = wheelSteps(by, event.deltaMode, sound ? soundRest : pictureRest);
        if (steps === 0) return;
        const { heights: old, trackHeight: base, lockedHeights: locked } = now.current;
        const step = steps * 8;
        const changed: Record<string, number> = {};
        // Every track of that part, drawn or not: those out of view are sized with the rest.
        for (const each of tracksNow.current) {
          if ((each.kind === 'audio') !== sound) continue;
          const id = each.id;
          if (locked?.includes(id)) continue;
          changed[id] = Math.max(40, Math.min(240, (old[id] ?? base) + step));
        }
        setHeights(was => ({ ...was, ...changed }));
      }
    };
    element.addEventListener('wheel', wheel, { passive: false });
    return () => element.removeEventListener('wheel', wheel);
  }, [timeline?.id, zoom, setHeights, setView]);
  const onScroll = () => {
    readRows();
    if (viewport && scroll.current) {
      const { scrollLeft: left, scrollTop: top } = scroll.current;
      setPosition(old => old.left === left && old.top === top ? old : { ...old, left, top });
      return;
    }
    if (draw.current !== null) return;
    draw.current = requestAnimationFrame(() => {
      draw.current = null;
      if (scroll.current) {
        const { scrollLeft: left, scrollTop: top } = scroll.current;
        setPosition(old => old.left === left && old.top === top ? old : { ...old, left, top });
      }
    });
  };
  scrolledNow.current = onScroll;
  const onHeight = useCallback((id: string, height: number, scope: HeightScope = 'one') => {
    const { lockedHeights: locked, selectedTracks: chosen } = now.current;
    if (locked?.includes(id)) return;
    const wider = !groupResize || scope === 'one' ? []
      : scope === 'all' ? tracksNow.current.map(track => track.id) : chosen ?? [];
    const ids = [id, ...wider.filter(each => each !== id && !locked?.includes(each))];
    setHeights(old => ({ ...old, ...Object.fromEntries(ids.map(each => [each, height])) }));
  }, [setHeights, groupResize]);
  useEffect(() => { onMarks?.(editing.marks); }, [editing.marks, onMarks]);
  // The frame under the pointer; the playhead is held to the final cut, but a subtitle may be added past it.
  const under = (event: { clientX: number }) => frameAt(event.clientX - (scroll.current?.getBoundingClientRect().left ?? 0) - HEADER_WIDTH, view.scale, scroll.current?.scrollLeft ?? view.left);
  // The playhead dragged snaps to a marker that it comes near, where snapping is on, as in DaVinci Resolve.
  const at = (event: { clientX: number }) => {
    const frame = Math.min(last, under(event));
    if (!editing.snapping) return frame;
    let to = frame;
    let room = 6 / view.scale;
    for (const each of markers.shown) {
      const away = Math.abs(each.from - frame);
      if (away <= room && each.from <= last) { room = away; to = each.from; }
    }
    return to;
  };
  // A click with Control on macOS is the right click: it moves no playhead, and opens the menu of what is under it, such as a marker.
  const down = (event: PointerEvent) => {
    if (waitingForMonitor || !timeline || end === 0 || event.button !== 0 || contextClick(event)) return;
    event.preventDefault(); editing.cancel();
    root.current?.focus({ preventScroll: true });
    root.current?.setPointerCapture?.(event.pointerId);
    const frame = at(event); drag.current = { frame }; setHeld({ frame, dragging: true }); scrub.drag(frame);
  };
  const edgeTimer = useRef<number | null>(null);
  const stopHorizontal = () => {
    if (edgeTimer.current !== null) cancelAnimationFrame(edgeTimer.current);
    edgeTimer.current = null;
  };
  useEffect(() => stopHorizontal, [session, timeline?.id]);
  const movePointer = (event: PointerEvent) => {
    if (drag.current) {
      const frame = at(event);
      drag.current.frame = frame;
      setHeld({ frame, dragging: true });
      scrub.drag(frame);
    } else if (!readOnly) editing.pointerMove(event);
  };
  const moving = useRef({ movePointer, editing });
  moving.current = { movePointer, editing };
  const moveAndScroll = (event: PointerEvent) => {
    stopHorizontal();
    movePointer(event);
    const step = () => {
      edgeTimer.current = null;
      const element = scroll.current;
      // In page mode a dragged playhead already advances the viewport by a full page.
      if (!element || overview || (drag.current && scrolling === 'page') || (!drag.current && !moving.current.editing.dragging())) return;
      const box = element.getBoundingClientRect();
      if (box.width <= HEADER_WIDTH) return;
      const left = box.left + HEADER_WIDTH + 24;
      const right = box.right - 24;
      const edge = event.clientX < left ? event.clientX - left : event.clientX > right ? event.clientX - right : 0;
      if (!edge) return;
      const before = element.scrollLeft;
      element.scrollLeft += Math.sign(edge) * Math.min(32, 3 + Math.abs(edge) / 2);
      if (element.scrollLeft === before) return;
      moving.current.movePointer(event);
      edgeTimer.current = requestAnimationFrame(step);
    };
    if (drag.current || editing.dragging()) edgeTimer.current = requestAnimationFrame(step);
  };
  const release = (event: PointerEvent, cancelled = false) => {
    stopHorizontal();
    if (!drag.current) return;
    const frame = cancelled ? drag.current.frame : at(event);
    drag.current = null; setHeld({ frame, dragging: false }); scrub.finish(frame);
    root.current?.releasePointerCapture?.(event.pointerId);
  };
  // The tracks and the ruler draw a window that moves by half a view, not at every pixel of a scroll.
  const { from, to } = scrollWindow(view.left, view.width, view.scale);
  // An overview is as wide as its view; another goes on half a view past the end.
  const shownSubtitles = timeline?.tracks.find(track => track.kind === 'subtitle' && track.enabled)?.id ?? null;
  const total = HEADER_WIDTH + (overview ? view.width : Math.max(view.width, end * view.scale + view.width / 2));
  const rows = useMemo(() => {
    let rowTop = RULER_HEIGHT;
    return new Map(tracks.map(track => {
      const height = heights[track.id] ?? trackHeight, row = { top: rowTop, height };
      rowTop += height + (keyHeights.get(track.id) ?? 0);
      return [track.id, row];
    }));
  }, [tracks, heights, trackHeight, keyHeights]);
  layout.current = { tracks, rows };
  // Where each track lies, from its top to the top of the next, and which of them the window of tracks holds.
  const extents = useMemo(() => tracks.map(track => {
    const row = rows.get(track.id)!;
    return { top: row.top, bottom: row.top + row.height + (keyHeights.get(track.id) ?? 0) };
  }), [tracks, rows, keyHeights]);
  const inWindow = trackWindow(extents, rowsWindow.top, rowsWindow.height);
  const isDrawn = (id: string, index: number) => (index >= inWindow.first && index < inWindow.end) || id === kept.current.focus || id === kept.current.press;
  // The lanes that are drawn coarsely, of the tracks that are drawn (see `drawings`): looked at again where the window of
  // frames or of tracks moves, the zoom changes or the timeline does. A lane that a pointer is pressed on stays as it is
  // until the pointer is let go, so that what is dragged in it is not taken away under the drag.
  const coarse = useMemo(() => {
    const loads: LaneLoad[] = [];
    const pressed = kept.current.press;
    tracks.forEach((track, index) => {
      if ((index >= inWindow.first && index < inWindow.end) || track.id === kept.current.focus || track.id === pressed) {
        loads.push(laneLoad(track.id, track.kind === 'subtitle' ? track.cues : track.clips, from, to, view.scale));
      }
    });
    if (pressed !== null) deferred.current = true;
    const next = drawings(lanesBefore.current, loads, pressed === null ? undefined : new Set([pressed]));
    lanesBefore.current = next;
    return next;
  }, [tracks, inWindow.first, inWindow.end, from, to, view.scale, settled]);
  // The pointer is let go wherever it is, on the timeline or off it: the window is told, so that no track stays held by a press that ended elsewhere.
  useEffect(() => {
    const letGo = () => {
      kept.current.press = null;
      if (deferred.current) { deferred.current = false; setSettled(count => count + 1); }
    };
    window.addEventListener('pointerup', letGo, true);
    window.addEventListener('pointercancel', letGo, true);
    return () => { window.removeEventListener('pointerup', letGo, true); window.removeEventListener('pointercancel', letGo, true); };
  }, []);
  // The markers of clips by the track of their clip: a lane drawn coarsely draws its own as ticks.
  const clipMarks = useMemo(() => {
    const byTrack = new Map<string, ShownMarker[]>();
    for (const each of markers.shown) {
      if (each.track === null) continue;
      const list = byTrack.get(each.track);
      if (list) list.push(each); else byTrack.set(each.track, [each]);
    }
    return byTrack;
  }, [markers.shown]);
  // The clip that the keyboard chose last, and its track: a lane drawn coarsely has it as an option that is read aloud.
  const anchorTrack = editing.anchor !== null && timeline ? clipLocations(timeline).get(editing.anchor)?.track.id ?? null : null;
  // What is said of the clip that the keyboard went to: its track, its name and where it lies.
  const said = useMemo(() => {
    const found = editing.spoken !== null && timeline ? clipLocations(timeline).get(editing.spoken.clip) : undefined;
    if (!timeline || !found) return '';
    const by = clock ?? timeline.rate;
    const name = shownName(found.clip, found.clip.source.kind === 'media' ? byId.get(found.clip.source.media) : undefined, labels.color, nested);
    return `${found.track.name}: ${name} · ${timecode(found.clip.start, by)} – ${timecode(found.clip.start + found.clip.length, by)}`;
  }, [editing.spoken, timeline, clock, byId, labels.color, nested]);
  // Decorations are made once per geometry, not per frame: a new element would draw every
  // memoized row again as the playhead moves. What follows the playhead reads AudioPlayhead.
  const decorations = useMemo(() => new Map(tracks.map(track => [track.id, trackDecoration?.(track, {
    scale: view.scale, from, to, height: heights[track.id] ?? trackHeight, snapping: editing.snapping,
  })])), [tracks, trackDecoration, view.scale, from, to, heights, trackHeight, editing.snapping]);
  // A page's header details, made once per track as the decorations are.
  const details = useMemo(() => new Map(tracks.map(track => [track.id, headerDetail?.(track)])), [tracks, headerDetail]);
  // The clips a paste would put down, drawn again only when they or the view change.
  const ghosts = editing.clipboard.ghosts;
  const ghostViews = useMemo(() => timeline && ghosts.map(({ track, clip }) => {
    const row = rows.get(track.id);
    const source = clip.source.kind === 'media' ? byId.get(clip.source.media) : undefined;
    return row && track.kind !== 'subtitle' && <div key={clip.id} data-clipboard-ghost={track.id} aria-hidden="true"
      style={{ position: 'absolute', pointerEvents: 'none', opacity: .45, left: HEADER_WIDTH, right: 0, top: row.top, height: row.height }}>
      <ClipView clip={clip} kind={track.kind} media={source} rate={timeline.rate} scale={view.scale} from={from} to={to} waves={waves}>
        {drawClip?.({ clip, track, media: source, rate: timeline.rate, scale: view.scale, from, to, waves })}
      </ClipView>
    </div>;
  }), [timeline, ghosts, rows, byId, view.scale, from, to, waves, drawClip]);
  const afterRows = useMemo(() => afterTracks?.({ scale: view.scale, from, to, snapping: editing.snapping }),
    [afterTracks, view.scale, from, to, editing.snapping]);
  /** How high the run of tracks that are not drawn is, from the track at `index` on. */
  const gapFrom = (index: number) => {
    let high = 0;
    for (let at = index; at < tracks.length && !isDrawn(tracks[at].id, at); at++) high += extents[at].bottom - extents[at].top;
    return high;
  };
  return <section ref={root} className="timeline" role="region" aria-label={label ?? labels.title} aria-busy={editing.pending || waitingForMonitor || undefined} tabIndex={0} data-timeline={timeline?.id} data-scale={view.scale} data-tool={editing.tool}
    inert={waitingForMonitor || undefined} data-overview={overview || undefined} data-read-only={readOnly || undefined}
    onFocus={event => { kept.current.focus = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-track]')?.dataset.track ?? null : null; }}
    onBlur={() => { kept.current.focus = null; }}
    onPointerDownCapture={event => { kept.current.press = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-track]')?.dataset.track ?? null : null; }}
    onKeyDown={event => {
      const key = keyOf(event);
      if (!editingAllowed(event.target, key)) return;
      if (keyDown(key)) { event.preventDefault(); event.stopPropagation(); }
    }}
    onPointerDown={event => {
      const track = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-track]')?.dataset.track : undefined;
      if (track) onTrackSelect?.(track);
      // A click with Control on macOS is the right click: it chooses the track, as the right click does, and opens the menu of
      // what is under it, and chooses no clip and drags nothing.
      if (contextClick(event)) return;
      // A press on a track of a timeline that only shows, on what lies on it or beside it, moves the playhead there.
      if (readOnly) { if (event.target instanceof Element && event.target.closest('.timeline-lane')) down(event); return; }
      // A press on a track of the overview, not on what lies on it, moves the playhead there.
      if (overview && event.target instanceof Element && (event.target.classList.contains('timeline-lane') || editing.coarseEmpty(event))) down(event);
      else editing.pointerDown(event);
    }}
    onDragOver={readOnly ? undefined : editing.dragOver} onDrop={readOnly ? undefined : editing.drop} onDragLeave={readOnly ? undefined : editing.dragLeave}
    onDoubleClick={readOnly ? undefined : editing.doubleClick}
    onContextMenu={event => {
      if (readOnly) return;
      // A marker has a menu of its own: Modify Marker and Remove Marker, as its keys.
      const marked = !overview && event.target instanceof Element ? event.target.closest<HTMLElement>('[data-marker]')?.dataset.marker : undefined;
      if (marked !== undefined) {
        event.preventDefault(); markers.choose(marked);
        setMenu({ x: event.clientX, y: event.clientY, clipboard: true, items: [
          { id: 'modify-marker', label: mt('Modify Marker'), run: () => markers.show(marked) },
          { id: 'remove-marker', label: mt('Remove Marker'), disabled: editing.pending, run: () => markers.remove([marked]) },
        ] });
        return;
      }
      const hit = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-cue], [data-transition]') : null;
        const item = hit?.dataset.cue ?? hit?.dataset.transition;
        if (item && timeline) {
          event.preventDefault();
          const cue = !!hit?.dataset.cue;
          const op: Edit = cue ? { edit: 'remove_cue', timeline: timeline.id, id: item } : { edit: 'remove_transition', timeline: timeline.id, id: item };
          setMenu({ x: event.clientX, y: event.clientY, clipboard: true, items: [{
            keys: 'Delete', id: cue ? 'delete-cue' : 'delete-transition', label: cue ? words.label.studio.deleteCueHere : words.label.studio.deleteTransitionHere,
            disabled: editing.pending || hit?.closest<HTMLElement>('[data-track]')?.dataset.locked === 'true',
            run: () => void editing.apply({ revision, ops: [op] }),
          }] });
          return;
        }
        // The clip under the pointer: the element, or on a lane drawn coarsely the clip that lies there.
      const clip = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-clip]')?.dataset.clip ?? editing.coarseClip(event) ?? undefined : undefined;
      if (clip && onClipContext && event.target instanceof Element && event.target.closest<HTMLElement>('[data-track]')?.dataset.kind === 'audio') {
        const lane = event.target.closest<HTMLElement>('[data-channel]')?.dataset.channel;
        // Ctrl or ⌘ held with the right click asks for the sources alone; on macOS Control with a click is the right click
        // itself, and asks for the whole menu.
        event.preventDefault(); onClipContext(clip, event.clientX, event.clientY, {
          ...(lane === undefined ? {} : { channel: Number(lane) }), sourcesOnly: (event.ctrlKey && !contextClick(event)) || event.metaKey,
        }); return;
      }
      // As DaVinci Resolve: a track header offers Add Subtitle Track, a track of subtitles Add Subtitle (Reference Manual 20, pp. 1088–1089).
      // Resolve adds the subtitle at the playhead; here it goes where the track was clicked, as the author chose.
      const track = !overview && timeline && event.target instanceof Element ? event.target.closest<HTMLElement>('[data-track]') : null;
      if (!track || !(event.target instanceof Element)) return;
      const clicked = under(event);
      const header = event.target.closest('.timeline-track-header') !== null;
      const addTrack = { id: 'add-subtitle-track', label: labels.addSubtitleTrack, disabled: editing.pending, run: () => editing.addSubtitleTrack(pageLanguage()) };
      const pageItems = header ? trackMenuItems?.(track.dataset.track!) ?? [] : [];
      if (header && timeline) {
        const row = timeline.tracks.find(item => item.id === track.dataset.track);
        if (!row) return;
        const remove = () => {
          const op: Edit = { edit: 'remove_track', timeline: timeline.id, track: row.id };
          if (row.kind === 'subtitle' ? row.cues.length : row.clips.length) setRemoval({ revision, op });
          else void editing.apply({ revision, ops: [op] });
        };
        event.preventDefault();
        setHeaderMenu({ x: event.clientX, y: event.clientY, label: labels.trackMenu, items: [
          { id: 'add-video-track', label: labels.addVideoTrack, disabled: editing.pending, run: () => addTrackKind('video') },
          { id: 'add-audio-track', label: labels.addAudioTrack, disabled: editing.pending, run: () => addTrackKind('audio') },
          addTrack, ...pageItems,
          { id: 'remove-track', label: labels.removeTrack, disabled: editing.pending || row.locked, run: remove },
        ] });
        return;
      }
      const items: TrackMenu['items'] = header ? [addTrack]
        : track.dataset.kind === 'subtitle' ? [{ id: 'add-subtitle', label: labels.addCue, disabled: track.dataset.locked === 'true' || editing.pending, run: () => editing.addCue(track.dataset.track!, clicked) }] : clipItems(clip);
      if (items.length === 0) return;
      event.preventDefault();
      if (track.dataset.kind !== 'subtitle' && !event.target.closest('.timeline-track-header')) {
        setMenu({ x: event.clientX, y: event.clientY, items: clip ? [...items, ...multicamItems(clip)] : items, clipboard: true });
        return;
      }
      const box = root.current!.getBoundingClientRect();
      setMenu({ x: event.clientX - box.left, y: event.clientY - box.top, items });
    }}
    onPointerMove={moveAndScroll}
    onPointerUp={event => { release(event); if (!readOnly) editing.pointerUp(event); }} onPointerCancel={event => { release(event, true); editing.cancel(); }} onLostPointerCapture={() => { if (drag.current) { scrub.cancel(); drag.current = null; setHeld(null); } editing.cancel(); }}>
    {!overview && !readOnly && <Toolbar name={timeline?.name ?? labels.title} tool={editing.tool} snapping={editing.snapping} linked={editing.linked} follow={follow}
      onTool={editing.chooseTool} onSnapping={editing.setSnapping} onLinked={editing.setLinked} onZoom={zoom} onFit={fit} onFollow={setFollow} onEditMenu={openEditMenu} onPlaybackMenu={onPlaybackMenu} hideFollow={scrolling !== undefined} curves={curvesOpen} onCurves={onCurves} />}
    {editingAngles && timeline?.multicam && <AngleEditor id={timeline.id} session={session} bridge={bridge} onClose={() => setEditingAngles(false)} />}
    {removal && <Sheet title={labels.removeTrack} onClose={() => setRemoval(null)} foot={<>
      <button type="button" data-first="" onClick={() => setRemoval(null)}>{words.label.cancel}</button>
      <button type="button" disabled={editing.pending} onClick={() => {
        setRemoval(null);
        void editing.apply({ revision: removal.revision, ops: [removal.op] });
      }}>{labels.removeTrack}</button>
    </>}>{labels.removeTrackContents}</Sheet>}
    {headerMenu && <CoveringMenu menu={headerMenu} onClose={closeMenu} />}
    {menu && (menu.clipboard ? <CoveringMenu menu={{ ...menu, label: words.label.studio.page.edit }} onClose={closeMenu} /> : <TimelineMenu menu={menu} onClose={closeMenu} />)}
    {timeline && opened && <MarkerDialog key={opened.key} shown={opened} clock={clock ?? timeline.rate}
      clip={opened.clip === null ? null : openedOf ? openedOf.name ?? mediaName(openedOf) : opened.clip}
      onDone={change => markers.change(opened.key, change)} onRemove={() => markers.remove([opened.key])} onClose={() => markers.show(null)} />}
    {timeline && renamed && <RenameClip key={renamed.id} name={renamed.name ?? null} fallback={mediaName(renamed)}
      onDone={name => editing.edit([{ op: 'set_clip', timeline: timeline.id, id: renamed.id, name }])} onClose={() => setRenaming(null)} />}
    {aligning.status}
    {!overview && <CacheJobBar rendering={cacheRendering} />}
    {editing.problem && <div className="timeline-problem" role="alert"><span>{editing.problem}</span><button type="button" className="icon-btn" aria-label={words.label.close} onClick={() => editing.setProblem(null)}><X size={14} /></button></div>}
    {!editing.problem && editing.notice && <div className="timeline-problem" role="status"><span>{editing.notice}</span><button type="button" className="icon-btn" aria-label={words.label.close} onClick={() => editing.setNotice(null)}><X size={14} /></button></div>}
    {!timeline ? <div className="caption timeline-empty" data-studio-drop=""
      onDragOver={event => { if (onNewTimeline) event.preventDefault(); }} onDrop={event => { if (onNewTimeline) { event.preventDefault(); onNewTimeline(); } }}>
      {words.hint.studio.timeline.empty}
      {onNewTimeline && <button type="button" className="btn" onClick={onNewTimeline}>{words.label.studio.editPage.newTimeline}</button>}
    </div> : <div ref={scroll} className="timeline-scroll" onScroll={onScroll}>
      <div className="timeline-content" style={{ width: total, minHeight: RULER_HEIGHT + tracks.reduce((sum, track) => sum + (heights[track.id] ?? trackHeight) + (keyHeights.get(track.id) ?? 0), 0), '--scale': view.scale } as CSSProperties}>
        <div className="timeline-ruler-row"><Ruler rate={clock ?? timeline.rate} scale={view.scale} from={from} to={to}
          frame={shown} last={last} onDown={down} onSeek={onSeek} />
          <CacheBandsView bands={cacheBands} scale={view.scale} from={from} to={to} />
          {automationRange&&<span className="automation-active-range" style={{left:HEADER_WIDTH+automationRange.from*view.scale,width:(automationRange.to-automationRange.from)*view.scale}}/>}
          {editing.marks.in !== null && <span className="timeline-mark" data-edge="in" style={{ left: HEADER_WIDTH + editing.marks.in * view.scale }} />}
          {editing.marks.out !== null && <span className="timeline-mark" data-edge="out" style={{ left: HEADER_WIDTH + editing.marks.out * view.scale }} />}
          {editing.marks.in !== null && editing.marks.out !== null && <span className="timeline-mark-range" style={{ left: HEADER_WIDTH + editing.marks.in * view.scale, width: (editing.marks.out - editing.marks.in) * view.scale }} />}
          {markers.shown.length > 0 && <MarkerMarks where="ruler" markers={markers.shown} timeline={timeline} clock={clock ?? timeline.rate} scale={view.scale} from={from} to={to}
            chosen={markers.chosen} disabled={overview || readOnly} snapping={editing.snapping} candidates={markerCandidates}
            onChoose={markers.choose} onOpen={markers.show} onMove={markers.move} onRemove={markers.remove} />}
          <div className="timeline-ruler-corner">{!overview && !readOnly && <AddSubtitleTrack onTrack={addTrackKind} onAdd={editing.addSubtitleTrack} disabled={editing.pending} />}</div></div>
        <TimelineClock.Provider value={clock}><AudioPlayhead.Provider value={shown}><ClipKeyTracks.Provider value={keyContext}><OpenRetimeControls.Provider value={retimeOpen}>{tracks.map((track, index) => !isDrawn(track.id, index)
          // A run of tracks that are not drawn is one gap as high as they are, where the first of them would be.
          ? index === 0 || isDrawn(tracks[index - 1].id, index - 1) ? <div key={`gap:${track.id}`} className="timeline-track-gap" data-gap="" aria-hidden="true" style={{ height: gapFrom(index) }} /> : null
          : <TrackRow key={track.id} timeline={timeline.id} track={track} media={byId} rate={timeline.rate} scale={view.scale}
          coarse={coarse.has(track.id)} marks={coarse.has(track.id) ? clipMarks.get(track.id) : undefined} active={anchorTrack === track.id ? editing.anchor : null}
          from={from} to={to} height={heights[track.id] ?? trackHeight} keysHeight={keyHeights.get(track.id) ?? 0} waves={waves} decoration={decorations.get(track.id)} onEdit={readOnly ? noEdit : editing.edit} onHeight={onHeight} drawClip={drawClip}
          audioOverlay={track.kind === 'audio' && !cut && !overview && !readOnly && !gainLineDisabled?.(track.id) ? audioContext : undefined}
          selected={editing.selected} mixerSelected={selectedTracks?.includes(track.id)} targeted={editing.targets.video_track === track.id || editing.targets.audio_track === track.id} onTarget={editing.target}
          chosen={editing.transition !== null && track.kind !== 'subtitle' && track.transitions.some(each => each.id === editing.transition) ? editing.transition : null}
          chosenCue={editing.cue !== null && track.kind === 'subtitle' && track.cues.some(each => each.id === editing.cue) ? editing.cue : null}
          shownSubtitles={track.kind === 'subtitle' ? shownSubtitles : null}
          headerDetail={details.get(track.id)} renameOnClick={renameOnClick} heightLocked={lockedHeights?.includes(track.id)} />)}</OpenRetimeControls.Provider></ClipKeyTracks.Provider>
          {afterRows}</AudioPlayhead.Provider></TimelineClock.Provider>
        {ghostViews}
        {markers.shown.length > 0 && <MarkerMarks where="clips" markers={markers.shown} timeline={timeline} clock={clock ?? timeline.rate} scale={view.scale} from={from} to={to}
          rows={rows} chosen={markers.chosen} disabled={overview || readOnly} snapping={editing.snapping} candidates={markerCandidates}
          onChoose={markers.choose} onOpen={markers.show} onMove={markers.move} onRemove={markers.remove} coarse={coarse} />}
        {openKeyTracks && openKeyTracks.length > 0 && <KeyframeTracks bridge={bridge} session={session} revision={revision} timeline={timeline} media={media}
          open={openKeyTracks} rows={rows} scale={view.scale} playhead={playheadNow} clipboard={keyClipboard.current} />}
        {openRetime && openRetime.length > 0 && toggleRetime && <RetimeBars bridge={bridge} session={session} revision={revision} timeline={timeline}
          open={openRetime} rows={rows} playhead={playheadNow} ripple={editing.tool === 'trim'} linked={editing.linked} apply={editing.apply}
          onToggle={toggleRetime} onFailure={audioFailure} />}
        {editing.preview?.preview.map(item => { const row = rows.get(item.track); return row && <div key={item.id} className="timeline-preview" data-preview={item.id} data-clamped={editing.preview!.clamped}
          style={{ left: HEADER_WIDTH + item.start * view.scale, width: item.length * view.scale, top: row.top + 4, height: row.height - 8 }} />; })}
        {editing.preview?.covered.map(item => { const row = rows.get(item.track); return row && <div key={`covered-${item.id}`} className="timeline-covered" data-covered={item.id}
          style={{ left: HEADER_WIDTH + item.start * view.scale, width: item.length * view.scale, top: row.top + 4, height: row.height - 8 }} />; })}
        {editing.cuePreview && rows.get(editing.cuePreview.track) && (() => { const item = editing.cuePreview!; const row = rows.get(item.track)!; return <div className="timeline-preview" data-preview={item.id} data-clamped={item.clamped}
          style={{ left: HEADER_WIDTH + item.start * view.scale, width: item.length * view.scale, top: row.top + 4, height: row.height - 8 }} />; })()}
        {editing.preview?.point != null && <div className="timeline-snap" style={{ left: HEADER_WIDTH + editing.preview.point * view.scale }} />}
        {editing.effectDrop?.preview.map(item => { const row = rows.get(item.track); return row && <div key={item.id} className="timeline-preview" data-preview="effect"
          style={{ left: HEADER_WIDTH + item.start * view.scale, width: item.length * view.scale, top: row.top + 4, height: row.height - 8 }} />; })}
        {editing.effectDrop?.covered.map(item => { const row = rows.get(item.track); return row && <div key={`effect-covered-${item.id}`} className="timeline-covered" data-covered={item.id}
          style={{ left: HEADER_WIDTH + item.start * view.scale, width: item.length * view.scale, top: row.top + 4, height: row.height - 8 }} />; })}
        {editing.dropAt !== null && <div className="timeline-snap" style={{ left: HEADER_WIDTH + editing.dropAt * view.scale }} />}
        {editing.band && <div className="timeline-band" data-test="rubber-band" aria-hidden="true"
          style={{ left: HEADER_WIDTH + editing.band.from * view.scale, width: (editing.band.to - editing.band.from) * view.scale, top: editing.band.top, height: editing.band.bottom - editing.band.top }} />}
        {detail && <div className="timeline-window" data-test="detail-window" data-from={detail.from} data-to={detail.to} aria-hidden="true"
          style={{ left: HEADER_WIDTH + detail.from * view.scale, width: Math.max(1, (detail.to - detail.from) * view.scale) }} />}
        {indicator !== null && <div className="timeline-indicator" data-test="smart-indicator" data-frame={indicator} aria-hidden="true"
          style={{ left: HEADER_WIDTH + indicator * view.scale }} />}
        <div className="timeline-playhead" style={{ left: HEADER_WIDTH + shown * view.scale }} aria-hidden="true" onPointerDown={down} />
      </div>
    </div>}
    {/* The clip that the keyboard went to, said for what reads the page aloud, whatever its lane is drawn as. */}
    <div className="sr-only" aria-live="polite" aria-atomic="true" data-test="timeline-said">{said}</div>
  </section>;
}

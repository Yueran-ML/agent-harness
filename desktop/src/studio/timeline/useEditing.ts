import { pageState, usePageState } from '../pageState';
import { useCallback, useEffect, useMemo, useRef, useState, type DragEvent, type PointerEvent, type RefObject } from 'react';
import type { Key } from '../../app/keys';
import { overlayOpen } from '../../app/overlay';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import { dragRevision, callEngine, EngineError, type Applied, type Media, type Monitor, type Op, type SubtitleTrack, type Timeline } from '../engine';
import { editCommand, editKey, placedEnd, shortened, type EditAction, type EditContext } from './editKeys';
import type { Targets, Transaction } from './commands';
import { frameAt, HEADER_WIDTH, RULER_HEIGHT } from './geometry';
import { itemNear, stepClip, type Item } from './clipIndex';
import { bandClips, COARSE, trackAtY, type Band, type TimelineLayout } from './coarse';
import { beginDrag, dragTo, finishDrag, hitClip, type Dragged, type Gesture, type Hit, type Preview, type Tool } from './interact';
import { editingSelection, clipLocations, EMPTY_SELECTION, linkedClips, primaryTrack, selectClips, type Selection } from './selection';
import { snap, snapCandidates, type Marks } from './snap';
import { previewMedia, draggedMedia, draggedTimeline, MEDIA_DRAG } from '../media/drag';
import { materialLength, dropEffectOf, dropMedia, dropMode } from './drop';
import { contextClick } from '../clicks';
import { droppedEffect, effectOfTypes } from '../effects/drag';
import { effectTarget, effectTransaction } from '../effects/drop';
import { refusalText } from '../inspector/refusal';
import { useClipClipboard } from './useClipClipboard';
import { transcriptMarks } from '../transcript/marks';

interface Options {
  page?: string;
  timeline: Timeline | null; revision: number; session: number; media: readonly Media[];
  bridge: Pick<EngineBridge, 'call'>; frame: number; focus: Monitor; source: EditContext['source'];
  root: RefObject<HTMLElement | null>; scroll: RefObject<HTMLDivElement | null>; view: { scale: number; left: number };
  onSeek: (frame: number, scrubbing: boolean) => void; fit: () => void; zoom: (factor: number) => void;
  onSpeed?: (clips: string[]) => void; onSelection?: (clips: string[]) => void;
  /** Show the Retime Controls of clips, or put them away (Ctrl+R); left out by a page that has none. */
  onRetime?: (clips: readonly string[]) => void;
  onCopyClips?: (clips: readonly string[]) => boolean;
  /** The transition chosen on the timeline, for the inspector; null where none is. */
  onTransition?: (transition: string | null) => void;
  /** The subtitle chosen on the timeline, for the inspector; `open` where it was just added or double-clicked, to be written in. */
  onCue?: (cue: string | null, open: boolean) => void;
  /**
   * Whether the timeline is one of the Cut page: there Track 1 is magnetic with the selection tool
   * (an edge of its clips ripples, a move leaves no gap, an edit point takes a clip dropped on it;
   * see `primaryTrack` and `dragTo`), and the keys of editing are those of the Cut page (see
   * `EditContext.cut`).
   */
  cut?: boolean;
  /** Fairlight with Video Tracks hidden accepts only the sound from the media pool. */
  audioOnlyDrop?: boolean;
  /**
   * Where the tracks lie as the timeline draws them, read when it is needed: a press on a lane
   * drawn coarsely, a rubber band and a drop on a track that is not drawn are worked out from
   * where they are, not from an element under them.
   */
  layout?: RefObject<TimelineLayout>;
  /** Bring a span of a track into view; with `zoom`, near enough for its clips to be taken hold of (a double click on a lane drawn coarsely). */
  onReveal?: (span: { track: string; start: number; length: number }, zoom: boolean) => void;
  /** Told that a drag near the upper or lower edge has scrolled the tracks. */
  onScrolled?: () => void;
}
/** How near the upper or lower edge of the tracks a drag scrolls them, in pixels, and the most that it scrolls at each draw. */
const EDGE_PX = 28;
const EDGE_STEP = 24;
/** A rubber band being drawn: where it was begun, on the screen and on the timeline, and the clips that were chosen and stay so. */
interface Lasso { pointer: number; x: number; y: number; from: number; top: number; base: Selection; moved: boolean; last?: { clientX: number; clientY: number } }
const sameIds = (a: readonly string[], b: readonly string[]) => a.length === b.length && a.every((id, at) => id === b[at]);
/** How long a subtitle added at the playhead is, unless the next one starts sooner: 3 seconds, as in DaVinci Resolve. */
export const CUE_SECONDS = 3;
/** A subtitle dragged by its middle or by an edge: where it was, and the room between its neighbours. */
interface CueDrag {
  id: string; track: string; part: 'move' | 'in' | 'out'; x: number; y: number; pointer: number; origin: number;
  start: number; length: number; low: number; high: number; revision: number; moved: boolean; candidates: number[];
  /** Whether N was pressed during the drag, turning snapping the other way until it ends; and where the pointer was last. */
  flip?: boolean; last?: number;
}
/** Where the pointer was, and the keys held, as a drag takes them. */
interface Pointed { clientX: number; clientY: number; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean }
interface PointerDrag {
  gesture: Gesture; x: number; y: number; pointer: number; moved: boolean; clickSelection?: Selection;
  /** The points to snap to, worked out once for the gesture: what it moves does not change them. */
  candidates?: number[];
  /**
   * Whether N was pressed during the drag, an odd number of times: snapping is the other way until
   * the drag ends, and then as it was (Reference Manual 20, p. 711). And where the pointer was last.
   */
  flip?: boolean; last?: Pointed;
}
const cursor = (hit: Hit) => typeof hit === 'object' ? 'col-resize' : ({ move: 'grab', trim_in: 'w-resize', trim_out: 'e-resize', slip: 'ew-resize', slide: 'move', blade: 'crosshair' })[hit];
const defaultTargets = (timeline: Timeline | null): Targets => ({
  video_track: timeline?.tracks.find(track => track.kind === 'video')?.id ?? null,
  audio_track: timeline?.tracks.find(track => track.kind === 'audio')?.id ?? null,
});

/** Owns transient gestures. Only an accepted engine notification changes the project on screen. */
export function useEditing(options: Options) {
  const all = useWords();
  const words = all.hint.studio.edit;
  const studioWords = all.hint.studio;
  const titleText = all.label.studio.inspector.titleText;
  const keptPage = pageState(options.bridge, options.session, options.page ?? 'edit', options.timeline?.id);
  const [tool, setTool] = usePageState<Tool>(keptPage, 'tool', 'select');
  const [snapping, setSnapping] = usePageState(keptPage, 'snapping', true);
  const [linked, setLinked] = usePageState(keptPage, 'linked', true);
  const [selection, setSelection] = usePageState<Selection>(keptPage, 'selection', EMPTY_SELECTION);
  const [transition, setTransition] = usePageState<string | null>(keptPage, 'transition', null);
  const [cue, setCue] = usePageState<string | null>(keptPage, 'cue', null);
  // A subtitle being dragged, and where it would go: clamped at its neighbours, as the engine refuses overlaps.
  const cueDrag = useRef<CueDrag | null>(null);
  const [cuePreview, setCuePreview] = useState<(Preview & { clamped: boolean }) | null>(null);
  const [targets, setTargets] = usePageState<Targets>(keptPage, 'targets', () => defaultTargets(options.timeline));
  const [marks, setMarks] = usePageState<Marks>(keptPage, 'marks', { in: null, out: null });
  const [preview, setPreview] = useState<Dragged | null>(null);
  // A rubber band being drawn, as the timeline shows it; and the clip that the keyboard went to last, with a count that tells one move from the next.
  const lasso = useRef<Lasso | null>(null);
  const [band, setBand] = useState<Band | null>(null);
  const [spoken, setSpoken] = useState<{ clip: string; times: number } | null>(null);
  // The tracks scrolled by a drag held near their upper or lower edge: by how much at each draw, and what is worked out again after it.
  const edge = useRef<{ by: number; again: () => void } | null>(null);
  const edging = useRef<number | null>(null);
  const [dropAt, setDropAt] = useState<number | null>(null);
  // A title or a solid colour dragged over a track: where it would go, and what of the clips there it would overwrite.
  const [effectDrop, setEffectDrop] = useState<{ preview: Preview[]; covered: Preview[] } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  useEffect(() => {
    if (!pending) setProblem(old => old === words.pending ? null : old);
  }, [pending, words.pending]);
  const busy = useRef(false);
  // Store key intentions, not transactions calculated from an obsolete project. Drain only
  // after the local timeline has received the revision acknowledged by the preceding command.
  const queued = useRef<EditAction[]>([]);
  const cutting = useRef(false);
  const awaiting = useRef(0);
  useEffect(() => {
    cutting.current = false;
    awaiting.current = 0;
    queued.current = [];
    setPending(busy.current);
  }, [options.timeline?.id, options.session]);
  const active = useRef<PointerDrag | null>(null);
  const live = useRef(true);
  const cueText = all.label.studio.timeline.newCue;
  const now = useRef({ ...options, words, studioWords, titleText, cueText, tool, snapping, linked, selection, transition, cue, targets, marks });
  now.current = { ...options, words, studioWords, titleText, cueText, tool, snapping, linked, selection, transition, cue, targets, marks };
  const selected = useMemo(() => new Set(options.timeline ? editingSelection(options.timeline, selection.ids) : selection.ids), [selection, options.timeline]);
  const cancel = useCallback(() => {
    const pointer = active.current?.pointer ?? cueDrag.current?.pointer ?? lasso.current?.pointer;
    active.current = null; cueDrag.current = null; setPreview(null); setCuePreview(null); setDropAt(null); setEffectDrop(null);
    lasso.current = null; setBand(null); edge.current = null;
    if (edging.current !== null) { cancelAnimationFrame(edging.current); edging.current = null; }
    const root = now.current.root.current;
    if (pointer !== undefined && root?.hasPointerCapture?.(pointer)) root.releasePointerCapture(pointer);
  }, []);
  useEffect(() => {
    live.current = true;
    const away = () => cancel();
    window.addEventListener('blur', away);
    return () => {
      live.current = false; active.current = null; cueDrag.current = null; lasso.current = null; edge.current = null;
      if (edging.current !== null) { cancelAnimationFrame(edging.current); edging.current = null; }
      window.removeEventListener('blur', away);
    };
  }, [cancel]);
  useEffect(() => {
    cancel(); setProblem(null); setSpoken(null); setNotice(null);
  }, [options.timeline?.id, options.session, cancel]);
  useEffect(() => transcriptMarks.subscribe(() => {
    const selected = transcriptMarks.get();
    if (selected !== null && selected.timeline === now.current.timeline?.id) setMarks({ in: selected.in, out: selected.out });
  }), []);
  const canContinue = () => {
    const context = now.current;
    const gesture = active.current?.gesture;
    const cue = cueDrag.current;
    const drag = gesture ?? cue;
    if (!drag) return true;
    const ids = gesture ? [...gesture.ids, ...gesture.lockedPartners] : [cue!.id];
    const tracks = gesture ? ids.map(id => gesture.locations.get(id)!.track.id) : [cue!.track];
    const target = { timeline: context.timeline?.id ?? '', ids, tracks };
    const outcome = dragRevision(context.bridge, context.session, drag.revision, context.revision, target);
    if (outcome !== 'ok') {
      setProblem(outcome === 'agent' ? all.label.studio.dragAgent : context.words.stale_revision);
      return false;
    }
    drag.revision = context.revision;
    return true;
  };
  useEffect(() => {
    if (!canContinue()) cancel();
  }, [options.revision, cancel]);
  useEffect(() => {
    const timeline = options.timeline;
    if (!timeline) return;
    const locations = clipLocations(timeline);
    setSelection(old => old.ids.every(id => locations.has(id)) ? old : { ids: old.ids.filter(id => locations.has(id)), anchor: old.anchor && locations.has(old.anchor) ? old.anchor : null });
    setTransition(old => old !== null && timeline.tracks.some(track => track.kind !== 'subtitle' && track.transitions.some(each => each.id === old)) ? old : null);
    setCue(old => old !== null && timeline.tracks.some(track => track.kind === 'subtitle' && track.cues.some(each => each.id === old)) ? old : null);
    setTargets(old => {
      const next = { ...old };
      for (const key of ['video_track', 'audio_track'] as const) if (old[key] && !timeline.tracks.some(t => t.id === old[key])) next[key] = defaultTargets(timeline)[key];
      return next.video_track === old.video_track && next.audio_track === old.audio_track ? old : next;
    });
  }, [options.timeline]);
  useEffect(() => { options.onSelection?.(selection.ids); }, [selection.ids, options.onSelection]);
  useEffect(() => { options.onTransition?.(transition); }, [transition, options.onTransition]);
  // The subtitle chosen is told as it changes; `opening` says that it was added or double-clicked.
  const opening = useRef(false);
  useEffect(() => { options.onCue?.(cue, opening.current); opening.current = false; }, [cue, options.onCue]);
  // A clip chosen leaves the transition and the subtitle, as only one kind of thing is chosen at a time.
  useEffect(() => { if (selection.ids.length > 0) { setTransition(null); setCue(null); } }, [selection.ids]);

  /**
   * Send a transaction (or an undo or a redo), and say why where the engine refuses it. `retry`
   * may give, for a refusal, another transaction to send in its place, as one step of the user.
   */
  const run = useCallback(async (method: 'transaction.apply' | 'history.undo' | 'history.redo', transaction?: Transaction, then?: (applied: unknown) => void,
    retry?: (refusal: unknown, sent: Transaction) => Transaction | null, expectedSession?: number): Promise<boolean> => {
    if (busy.current || (cutting.current && expectedSession === undefined)) {
      // Ctrl+Z pressed again while an edit is applied: it is not lost, but done after it.
      if (method !== 'transaction.apply') queued.current.push({ kind: 'history', method });
      // Another edit was worked out from the project before the one under way: it says so, and is not sent.
      else if (live.current) setProblem(now.current.words.pending);
      return false;
    }
    const context = now.current;
    busy.current = true; setPending(true); setProblem(null); setNotice(null);
    let done = false;
    let sent = transaction;
    try {
      for (;;) {
        try {
          const applied = await callEngine(context.bridge, method, sent ? { ...sent } : undefined,
            { expectedSession: expectedSession ?? context.session }); done = true;
          if (live.current && context.session === now.current.session && context.timeline?.id === now.current.timeline?.id) {
            const revision = (applied as { revision?: number } | null)?.revision;
            if (typeof revision === 'number') awaiting.current = revision;
            const clamped = (applied as { clamped?: number[] } | null)?.clamped;
            if (clamped?.length) {
              const speed = clamped.some(index => {
                const op = sent?.ops[index];
                return op && 'edit' in op && ['set_speed', 'freeze_frame', 'set_segment_speed', 'reset_speed'].includes(op.edit);
              });
              setNotice(speed ? context.words.speed_limited : context.words.edit_limited);
            }
            then?.(applied);
          }
          break;
        } catch (error) {
          const again = retry && sent && error instanceof EngineError && live.current && context.session === now.current.session && context.timeline?.id === now.current.timeline?.id ? retry(error.data, sent) : null;
          if (!again) throw error;
          sent = again;
        }
      }
    }
    catch (error) {
      queued.current = [];
      if (live.current && context.session === now.current.session && context.timeline?.id === now.current.timeline?.id) {
        setProblem(refusalText(error, now.current.studioWords));
      }
    } finally { busy.current = false; if (live.current) setPending(cutting.current); }
    return done;
  }, []);
  const apply = useCallback((transaction: Transaction) => run('transaction.apply', transaction), [run]);
  const applyClipboard = useCallback((transaction: Transaction) => run('transaction.apply', transaction, undefined, undefined, now.current.session), [run]);
  const clipboard = useClipClipboard({ bridge: options.bridge, session: options.session, revision: options.revision,
    timeline: options.timeline, frame: options.frame, selected: selection.ids, linked, marks, targets, pending,
    fairlight: options.page === 'fairlight', nonClip: cue !== null || transition !== null,
    empty: () => setProblem(studioWords.inspectorEmpty),
    waiting: () => setProblem(now.current.words.pending),
    cutting: (underway, done) => {
      cutting.current = underway;
      if (!underway && !done) queued.current = [];
      setPending(underway || busy.current);
    },
    apply: applyClipboard, copied: options.onCopyClips, problem: error => setProblem(refusalText(error, now.current.studioWords)) });
  const edit = useCallback((ops: Op[]) => apply({ revision: now.current.revision, ops }), [apply]);
  const target = useCallback((id: string) => {
    const track = now.current.timeline?.tracks.find(track => track.id === id);
    if (!track || track.kind === 'subtitle') return;
    const key = track.kind === 'video' ? 'video_track' : 'audio_track';
    setTargets(old => ({ ...old, [key]: old[key] === id ? null : id }));
  }, []);
  const chooseTool = useCallback((tool: Tool) => { cancel(); setTool(tool); }, [cancel]);
  /** A track/strip choice leaves the transition, without changing the selected clips. */
  const clearTransition = useCallback(() => setTransition(null), []);
  /** Choose a subtitle (or none), leaving the clips and the transition; `open` asks for it to be written in. */
  const chooseCue = useCallback((id: string | null, open = false) => {
    setSelection(old => (old.ids.length === 0 ? old : EMPTY_SELECTION)); setTransition(null);
    if (open && id !== null && id === now.current.cue) { now.current.onCue?.(id, true); return; }
    opening.current = open; setCue(id);
  }, []);
  /** Add a track of subtitles in `language` above the others, as DaVinci Resolve adds one: one transaction. */
  const addSubtitleTrack = useCallback((language: string) => {
    const { timeline, revision } = now.current;
    if (!timeline) return;
    void apply({ revision, ops: [{ edit: 'add_track', timeline: timeline.id, kind: 'subtitle', ...(language ? { language } : {}) }] });
  }, [apply]);
  /**
   * Add a subtitle on `trackId` at the playhead, for three seconds or until the next subtitle, chosen
   * to be written in. Where a subtitle is shown at the playhead already, it is said, and nothing sent.
   */
  /** Add a subtitle at `at`, or at the playhead when no frame is given. */
  const addCue = (trackId: string, at?: number) => {
    const context = now.current;
    const track = context.timeline?.tracks.find(each => each.id === trackId);
    if (!context.timeline || !track || track.kind !== 'subtitle' || track.locked) return;
    const start = Math.max(0, at ?? context.frame);
    if (track.cues.some(each => each.start <= start && start < each.start + each.length)) { setProblem(context.words.cue_overlap); return; }
    const next = Math.min(Infinity, ...track.cues.filter(each => each.start > start).map(each => each.start));
    const length = Math.min(Math.max(1, Math.round(CUE_SECONDS * context.timeline.rate.num / context.timeline.rate.den)), next - start);
    void run('transaction.apply', { revision: context.revision, ops: [{ edit: 'add_cue', timeline: context.timeline.id, track: track.id, start, length, text: context.cueText }] },
      applied => {
        const added = (applied as Applied | null)?.done?.find(op => op.op === 'add_cue');
        if (added && added.op === 'add_cue') chooseCue(added.cue.id, true);
      });
  };
  const doubleClick = (event: { target: EventTarget | null; clientX?: number }) => {
    if (busy.current || active.current || cueDrag.current || lasso.current || overlayOpen() || !(event.target instanceof Element)) return;
    // On a lane drawn coarsely nothing can be taken hold of: a double click on a clip or a subtitle there zooms in on it, until it can.
    const coarse = event.clientX === undefined ? null : coarseUnder({ target: event.target, clientX: event.clientX });
    if (coarse) {
      if (coarse.item) now.current.onReveal?.({ track: coarse.track.id, start: coarse.item.start, length: coarse.item.length }, true);
      return;
    }
    const cueElement = event.target.closest<HTMLElement>('[data-cue]');
    const track = event.target.closest<HTMLElement>('[data-track]');
    if (!track || track.dataset.kind !== 'subtitle') return;
    if (cueElement) { chooseCue(cueElement.dataset.cue!, true); return; }
    if (!event.target.classList.contains('timeline-lane')) return;
    if (track.dataset.locked === 'true') { setProblem(now.current.words.locked); return; }
    addCue(track.dataset.track!);
  };
  const keyDown = (key: Key): boolean => {
    if (overlayOpen() || document.querySelector('dialog[open]')) return false;
    if (now.current.focus === 'timeline' && (key.key !== 'Escape' || (!active.current && !cueDrag.current)) && clipboard.keyDown(key)) return true;
    if (!key.composing && (key.ctrl || key.meta) && !key.alt && !key.shift && key.key.toLowerCase() === 'a'
        && now.current.timeline && now.current.focus === 'timeline') {
      const ids = now.current.timeline.tracks.flatMap(track => track.kind === 'subtitle' || track.locked ? [] : track.clips.map(clip => clip.id));
      setSelection({ ids, anchor: ids[0] ?? null });
      setTransition(null); setCue(null);
      return true;
    }
    const action = editKey(key);
    if (!action) return false;
    return perform(action);
  };
  /** Do what a key, or a button of the page, asks: the same edit, whichever asked for it. */
  const canPerform = (action: EditAction): boolean => editCommand(action, { ...now.current, selected: now.current.selection.ids })?.kind === 'transaction';
  useEffect(() => {
    while (queued.current.length && !busy.current && !cutting.current && awaiting.current <= now.current.revision) {
      perform(queued.current.shift()!);
    }
  }, [pending, options.revision]);
  const perform = (action: EditAction): boolean => {
    if ((active.current || cueDrag.current || lasso.current) && action.kind !== 'cancel' && action.kind !== 'snap') return true;
    // N while a clip or a subtitle is dragged turns snapping on or off for that drag alone, as in
    // DaVinci Resolve (Reference Manual 20, p. 711): it is as it was when the drag ends.
    if (action.kind === 'snap' && (active.current || cueDrag.current)) {
      const pointer = active.current;
      const drag = cueDrag.current;
      if (pointer) { pointer.flip = !pointer.flip; if (pointer.moved && pointer.last) setPreview(calculate(pointer.last, pointer)); }
      if (drag) { drag.flip = !drag.flip; if (drag.moved && drag.last !== undefined) setCuePreview(cueAt(drag, drag.last)); }
      return true;
    }
    const context = now.current;
    // Ctrl with an arrow key moves the choice from clip to clip, whatever the lanes are drawn as: the clip is found in the
    // project, brought into view, and said for what reads the page aloud.
    if (action.kind === 'select') {
      if (!context.timeline) return true;
      const to = stepClip(context.layout?.current.tracks ?? context.timeline.tracks, clipLocations(context.timeline),
        context.selection.anchor ?? context.selection.ids.at(-1) ?? null, action.to, context.frame);
      if (!to) return true;
      setSelection(selectClips(context.timeline, EMPTY_SELECTION, to.clip.id, { linked: context.linked }));
      context.onReveal?.({ track: to.track.id, start: to.clip.start, length: to.clip.length }, false);
      setSpoken(old => ({ clip: to.clip.id, times: (old?.times ?? 0) + 1 }));
      return true;
    }
    // Delete with a transition chosen, and no clip, takes the transition away, as in DaVinci Resolve.
    if (action.kind === 'delete' && context.transition !== null && context.selection.ids.length === 0 && context.timeline) {
      void apply({ revision: context.revision, ops: [{ edit: 'remove_transition', timeline: context.timeline.id, id: context.transition }] });
      return true;
    }
    // With a subtitle chosen, and no clip, the keys of deleting take it as they take a clip, as DaVinci
    // Resolve ripples subtitles "just like any other clip" (Reference Manual 20, pp. 765, 1092):
    // Backspace lifts it and leaves its gap; Delete (or Shift with either) takes it out and moves the
    // later subtitles of its track back by its length. The other tracks stay as they are.
    if (action.kind === 'delete' && context.cue !== null && context.selection.ids.length === 0 && context.timeline) {
      const timeline = context.timeline;
      const track = timeline.tracks.find(each => each.kind === 'subtitle' && each.cues.some(one => one.id === context.cue)) as SubtitleTrack | undefined;
      const removed = track?.cues.find(each => each.id === context.cue);
      const later = action.ripple && track && removed ? track.cues.filter(each => each.start >= removed.start + removed.length).map(each => each.id) : [];
      void apply({ revision: context.revision, ops: [
        { edit: 'remove_cue', timeline: timeline.id, id: context.cue },
        ...(later.length > 0 ? [{ op: 'shift_cues' as const, timeline: timeline.id, track: track!.id, cues: later, by: -removed!.length }] : []),
      ] });
      return true;
    }
    if (busy.current || cutting.current || awaiting.current > context.revision) {
      if (action.kind === 'history' || action.kind === 'delete' || editCommand(action, { ...context, selected: context.selection.ids })?.kind === 'transaction') {
        queued.current.push(action);
        return true;
      }
    }
    const result = editCommand(action, { ...context, selected: context.selection.ids });
    // A quick transition with no two clips meeting on a video track: it says so.
    if (!result) {
      if (action.kind === 'quick' || (action.kind === 'transition' && context.cut)) setProblem(context.words.no_edit_point);
      else if (action.kind === 'place') setProblem(context.source ? context.words.no_track : studioWords.cutPage.noSource);
      else if (action.kind === 'speed' || action.kind === 'delete') setProblem(studioWords.inspectorEmpty);
      return true;
    }
    switch (result.kind) {
      // Ctrl+T, and the transitions of the Cut page, take as many frames as the clips have where
      // they have too few for the standard length, as DaVinci Resolve does (Reference Manual 20,
      // p. 1020): the engine's refusal names the longest, and the transition is sent again so.
      case 'transaction': void (action.kind === 'transition' || action.kind === 'audio-transition' || action.kind === 'quick'
        ? run('transaction.apply', result.transaction, undefined, (refusal, sent) => shortened(sent, context.timeline!, refusal))
        // Consecutive source edits start after the preceding material.
        : action.kind === 'place'
          ? run('transaction.apply', result.transaction, applied => { const end = placedEnd(applied); if (end !== null) context.onSeek(end, false); })
          : apply(result.transaction)); break;
      case 'history': void run(result.method); break;
      case 'marks': setMarks(result.marks); break;
      case 'seek': context.onSeek(result.frame, false); break;
      case 'speed': context.onSpeed?.(result.clips); break;
      case 'retime': context.onRetime?.(result.clips); break;
      case 'tool': chooseTool(result.tool); break;
      case 'snap': setSnapping(value => !value); break;
      case 'linked': setLinked(value => !value); break;
      case 'fit': context.fit(); break;
      case 'zoom': context.zoom(result.direction > 0 ? 1.25 : 0.8); break;
      case 'cancel': cancel(); setProblem(null); break;
      case 'none': break;
      case 'refused': setProblem(context.words[result.reason]); break;
    }
    return true;
  };
  const at = (clientX: number) => {
    const { scroll, view } = now.current;
    return frameAt(clientX - (scroll.current?.getBoundingClientRect().left ?? 0) - HEADER_WIDTH, view.scale, scroll.current?.scrollLeft ?? view.left);
  };
  /** The place on the timeline under the pointer, in frames and parts of a frame: what lies on a lane drawn coarsely is found by it. */
  const placeAt = (clientX: number) => {
    const { scroll, view } = now.current;
    return (clientX - (scroll.current?.getBoundingClientRect().left ?? 0) - HEADER_WIDTH + (scroll.current?.scrollLeft ?? view.left)) / view.scale;
  };
  /** The pixel of the content that scrolls under the pointer, from its top. */
  const contentY = (clientY: number) => {
    const { scroll } = now.current;
    return clientY - (scroll.current?.getBoundingClientRect().top ?? 0) + (scroll.current?.scrollTop ?? 0);
  };
  /**
   * What is under the pointer on a lane drawn coarsely (see `coarse.ts`): its track, and the clip or
   * subtitle there, or the one whose edge is within a few pixels, else none. Null where the pointer
   * is not on such a lane.
   */
  const coarseUnder = (event: { target: EventTarget | null; clientX: number }): { track: Timeline['tracks'][number]; item: Item | null } | null => {
    const lane = event.target instanceof Element ? event.target.closest<HTMLElement>('.timeline-lane[data-coarse]') : null;
    const id = lane?.closest<HTMLElement>('[data-track]')?.dataset.track;
    const track = id === undefined ? undefined : now.current.timeline?.tracks.find(each => each.id === id);
    if (!track) return null;
    const items: readonly Item[] = track.kind === 'subtitle' ? track.cues : track.clips;
    const at = itemNear(items, placeAt(event.clientX), COARSE.hitPx / now.current.view.scale);
    return { track, item: at < 0 ? null : items[at] };
  };
  /** The clip under the pointer on a lane drawn coarsely, for a menu or a press of the page; null where there is none, or the lane is not such a one. */
  const coarseClip = (event: { target: EventTarget | null; clientX: number }): string | null => {
    const found = coarseUnder(event);
    return found && found.track.kind !== 'subtitle' ? found.item?.id ?? null : null;
  };
  /** Whether the pointer is on a lane drawn coarsely, on none of its clips or subtitles. */
  const coarseEmpty = (event: { target: EventTarget | null; clientX: number }): boolean => coarseUnder(event)?.item === null;
  /** The track under the pointer: the one drawn there, or, where the tracks there are not drawn, the one that lies there. */
  const trackUnder = (clientY: number): string | undefined => {
    const context = now.current;
    const drawn = [...context.root.current!.querySelectorAll<HTMLElement>('[data-track]')];
    const under = drawn.find(element => { const box = element.getBoundingClientRect(); return clientY >= box.top && clientY < box.bottom; });
    if (under) return under.dataset.track;
    const layout = context.layout?.current;
    const lying = layout ? trackAtY(layout, contentY(clientY)) : undefined;
    return lying !== undefined && !drawn.some(element => element.dataset.track === lying) ? lying : undefined;
  };
  /**
   * Scroll the tracks while a drag is held within `EDGE_PX` of their upper or lower edge, faster the
   * further it is in, for as long as there are tracks that way; `again` works out what the drag
   * shows after each step, as the tracks have moved under the pointer. A track that was not drawn
   * comes into the window as it is scrolled to.
   */
  const edgeScroll = (clientY: number, again: () => void) => {
    const element = now.current.scroll.current;
    if (!element) return;
    const box = element.getBoundingClientRect();
    const upper = box.top + RULER_HEIGHT + EDGE_PX;
    const lower = box.bottom - EDGE_PX;
    const past = clientY < upper ? clientY - upper : clientY > lower ? clientY - lower : 0;
    const room = past < 0 ? element.scrollTop > 0 : past > 0 && element.scrollTop + element.clientHeight < element.scrollHeight;
    if (!room) { edge.current = null; return; }
    edge.current = { by: Math.sign(past) * Math.min(EDGE_STEP, 4 + Math.ceil(Math.abs(past) / 2)), again };
    if (edging.current !== null) return;
    const step = () => {
      edging.current = null;
      const going = edge.current;
      const scrolled = now.current.scroll.current;
      if (!going || !scrolled) return;
      const to = Math.max(0, Math.min(scrolled.scrollHeight - scrolled.clientHeight, scrolled.scrollTop + going.by));
      if (to === scrolled.scrollTop) { edge.current = null; return; }
      scrolled.scrollTop = to;
      now.current.onScrolled?.();
      going.again();
      edging.current = requestAnimationFrame(step);
    };
    edging.current = requestAnimationFrame(step);
  };
  /** Cut with the blade at the pointer on `track`, or on all tracks with Shift. */
  const bladeAt = (clientX: number, track: string, everyTrack: boolean) => {
    const context = now.current;
    // With snapping on, the blade cuts at the playhead where it is near it, as in DaVinci Resolve.
    const pointed = at(clientX);
    const cut = context.snapping ? snap(pointed, [0], [context.frame], context.view.scale).delta : pointed;
    void apply({ revision: context.revision, ops: [{ edit: 'blade', timeline: context.timeline!.id, at: cut, ...(everyTrack ? {} : { tracks: [track] }), linked: context.linked, ...(context.timeline!.track_groups?.length ? { grouped: true } : {}) }] });
  };
  /** Where a rubber band reaches to, and the clips that it takes: they are chosen as it is drawn, with those that were chosen and stay so. */
  const bandTo = (drawn: Lasso, clientX: number, clientY: number) => {
    const context = now.current;
    const to = placeAt(clientX);
    const y = contentY(clientY);
    const next: Band = { from: Math.min(drawn.from, to), to: Math.max(drawn.from, to), top: Math.min(drawn.top, y), bottom: Math.max(drawn.top, y) };
    setBand(next);
    const layout = context.layout?.current;
    if (!context.timeline || !layout) return;
    const taken = linkedClips(context.timeline, bandClips(layout, next), context.linked);
    const ids = drawn.base.ids.length > 0 ? [...new Set([...drawn.base.ids, ...taken])] : taken;
    setSelection(old => (sameIds(old.ids, ids) ? old : { ids, anchor: drawn.base.anchor ?? ids[0] ?? null }));
  };
  /**
   * A press on a lane drawn coarsely. Its clips are too narrow to be moved or trimmed, so a press
   * only chooses: the clip under it, with Ctrl and Shift as on a clip that is an element; an empty
   * place leaves the choice. A drag from there is a rubber band, which chooses what it crosses on
   * every track that it crosses, and with Ctrl or Shift adds it to what was chosen. The blade cuts
   * as it does on an element, including a subtitle. Otherwise a subtitle is only chosen.
   */
  const coarseDown = (event: PointerEvent, found: { track: Timeline['tracks'][number]; item: Item | null }) => {
    const context = now.current;
    const { track, item } = found;
    if (track.locked) return;
    const more = event.ctrlKey || event.metaKey || event.shiftKey;
    event.preventDefault(); context.root.current?.focus();
    if (context.tool === 'blade') { if (item) bladeAt(event.clientX, track.id, event.shiftKey); return; }
    if (track.kind === 'subtitle') {
      if (item) chooseCue(item.id);
      else if (!more) { setSelection(EMPTY_SELECTION); setTransition(null); setCue(null); }
      return;
    }
    let chosen = context.selection;
    if (item) chosen = selectClips(context.timeline!, chosen, item.id, { linked: context.linked, toggle: event.ctrlKey || event.metaKey, range: event.shiftKey });
    else if (!more) { chosen = EMPTY_SELECTION; setTransition(null); setCue(null); }
    setSelection(chosen);
    lasso.current = { pointer: event.pointerId, x: event.clientX, y: event.clientY, from: placeAt(event.clientX), top: contentY(event.clientY), base: more ? chosen : EMPTY_SELECTION, moved: false };
    context.root.current?.setPointerCapture?.(event.pointerId);
  };
  const hit = (element: HTMLElement, event: PointerEvent): Hit => {
    const box = element.getBoundingClientRect();
    return hitClip(now.current.timeline!, element.dataset.clip!, now.current.tool, event.clientX - box.left, event.clientY - box.top, box.width, box.height);
  };
  const pointerDown = (event: PointerEvent) => {
    const context = now.current;
    // On a Mac the left button pressed with Control is the right one, which opens the menu: it neither chooses nor drags, as the right one does not.
    if (!context.timeline || event.button !== 0 || contextClick(event) || busy.current || active.current || cueDrag.current || lasso.current || overlayOpen()) return;
    const coarse = coarseUnder(event);
    if (coarse) { coarseDown(event, coarse); return; }
    const chosen = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-transition]') : null;
    if (chosen && context.tool !== 'blade' && chosen.closest<HTMLElement>('[data-track]')?.dataset.locked !== 'true') {
      event.preventDefault(); context.root.current?.focus();
      setSelection(EMPTY_SELECTION); setCue(null); setTransition(chosen.dataset.transition!);
      return;
    }
    const cueElement = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-cue]') : null;
    if (cueElement) { cueDown(event, cueElement); return; }
    const element = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-clip]') : null;
    if (!element) {
      if (event.target instanceof Element && event.target.classList.contains('timeline-lane')) {
        const row = event.target.closest<HTMLElement>('[data-track]')?.dataset.track;
        const track = context.timeline.tracks.find(each => each.id === row);
        if (track) coarseDown(event, { track, item: null });
      }
      return;
    }
    const id = element.dataset.clip!;
    const track = element.closest<HTMLElement>('[data-track]')!;
    if (track.dataset.locked === 'true') return;
    event.preventDefault(); context.root.current?.focus();
    const action = hit(element, event);
    if (action === 'blade') { bladeAt(event.clientX, track.dataset.track!, event.shiftKey); return; }
    let selection = !event.ctrlKey && !event.metaKey && !event.shiftKey && context.selection.ids.includes(id) ? context.selection
      : selectClips(context.timeline, context.selection, id, { linked: context.linked, toggle: event.ctrlKey || event.metaKey, range: event.shiftKey });
    // Ctrl-click toggles; Ctrl+Shift-drag shuffles in. Decide whether to deselect only on release.
    const clickSelection = !selection.ids.includes(id) ? selection
      : selection === context.selection && selection.ids.length > 1
        ? selectClips(context.timeline, EMPTY_SELECTION, id, { linked: context.linked }) : undefined;
    if (clickSelection) selection = context.selection;
    setSelection(selection);
    if (!selection.ids.includes(id)) return;
    // On the Cut page an edge of a clip of Track 1 ripples; on the tracks above it only that clip is
    // made longer or shorter (Reference Manual 20, pp. 509, 590).
    const rippleTrim = context.tool === 'trim' || (context.cut === true && context.tool === 'select' && primaryTrack(context.timeline)?.clips.has(id) === true);
    const gesture = beginDrag(context.timeline, context.revision, selection.ids, id, action, at(event.clientX), context.linked, rippleTrim);
    if (!gesture) return;
    active.current = { gesture, x: event.clientX, y: event.clientY, pointer: event.pointerId, moved: false, clickSelection };
    context.root.current?.setPointerCapture?.(event.pointerId);
  };
  const calculate = (event: Pointed, pointer: PointerDrag) => {
    const context = now.current;
    return dragTo(pointer.gesture, at(event.clientX), {
      // As in DaVinci Resolve: a drag overwrites, Ctrl+Shift shuffles it in, Shift alone only changes tracks.
      media: context.media, track: trackUnder(event.clientY), overwrite: true, ripple: (event.ctrlKey || event.metaKey) && event.shiftKey,
      vertical: event.shiftKey && !event.ctrlKey && !event.metaKey,
      candidates: context.snapping !== (pointer.flip === true) ? pointer.candidates ??= snapCandidates(pointer.gesture.timeline, pointer.gesture.ids, context.frame, context.marks) : undefined, scale: context.view.scale,
      // Alt held as it is let go copies the clips there, and they stay (Reference Manual 20, p. 811).
      duplicate: event.altKey && !event.ctrlKey && !event.metaKey,
      // Track 1 of the Cut page is magnetic: a clip moved leaves no gap there (Reference Manual 20, pp. 584–588).
      magnetic: context.cut && context.tool === 'select' ? primaryTrack(pointer.gesture.timeline) : null,
    });
  };
  /** Which part of a subtitle is under the pointer: an edge within six pixels (a third of a short one), else its middle. */
  const cuePart = (element: HTMLElement, clientX: number): CueDrag['part'] => {
    const box = element.getBoundingClientRect();
    const edge = Math.min(6, box.width / 3);
    return clientX - box.left <= edge ? 'in' : box.right - clientX <= edge ? 'out' : 'move';
  };
  const cueDown = (event: PointerEvent, element: HTMLElement) => {
    const context = now.current;
    const trackElement = element.closest<HTMLElement>('[data-track]')!;
    if (trackElement.dataset.locked === 'true') return;
    event.preventDefault(); context.root.current?.focus();
    if (context.tool === 'blade') { bladeAt(event.clientX, trackElement.dataset.track!, event.shiftKey); return; }
    const id = element.dataset.cue!;
    chooseCue(id);
    const track = context.timeline!.tracks.find(each => each.id === trackElement.dataset.track) as SubtitleTrack | undefined;
    const index = track?.cues.findIndex(each => each.id === id) ?? -1;
    if (!track || index < 0) return;
    const here = track.cues[index];
    const before = track.cues[index - 1];
    const after = track.cues[index + 1];
    cueDrag.current = {
      id, track: track.id, part: cuePart(element, event.clientX), x: event.clientX, y: event.clientY, pointer: event.pointerId, origin: at(event.clientX),
      start: here.start, length: here.length, low: before ? before.start + before.length : 0, high: after ? after.start : Infinity,
      revision: context.revision, moved: false, candidates: snapCandidates(context.timeline!, [id], context.frame, context.marks),
    };
    context.root.current?.setPointerCapture?.(event.pointerId);
  };
  /** Where a dragged subtitle goes: snapped, then held between its neighbours, never shorter than a frame. */
  const cueAt = (drag: CueDrag, clientX: number): Preview & { clamped: boolean } => {
    const { view } = now.current;
    const end = drag.start + drag.length;
    const anchors = drag.part === 'move' ? [drag.start, end] : drag.part === 'in' ? [drag.start] : [end];
    const raw = at(clientX) - drag.origin;
    const delta = now.current.snapping !== (drag.flip === true) ? snap(raw, anchors, drag.candidates, view.scale).delta : raw;
    let start = drag.start;
    let length = drag.length;
    if (drag.part === 'move') start = Math.min(Math.max(drag.start + delta, drag.low), drag.high - drag.length);
    else if (drag.part === 'in') { start = Math.min(Math.max(drag.start + delta, drag.low), end - 1); length = end - start; }
    else length = Math.min(Math.max(end + delta, drag.start + 1), drag.high) - drag.start;
    const wanted = drag.part === 'out' ? end + delta : drag.start + delta;
    const got = drag.part === 'out' ? start + length : start;
    return { id: drag.id, track: drag.track, start, length, clamped: got !== wanted };
  };
  const pointerMove = (event: PointerEvent) => {
    const drag = cueDrag.current;
    if (drag) {
      if (drag.pointer !== event.pointerId) return;
      if (!drag.moved && Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < 3) return;
      drag.moved = true; drag.last = event.clientX;
      const next = cueAt(drag, event.clientX);
      setCuePreview(old => old && old.start === next.start && old.length === next.length && old.clamped === next.clamped ? old : next);
      return;
    }
    const drawn = lasso.current;
    if (drawn) {
      if (drawn.pointer !== event.pointerId) return;
      if (!drawn.moved && Math.hypot(event.clientX - drawn.x, event.clientY - drawn.y) < 3) return;
      drawn.moved = true; drawn.last = { clientX: event.clientX, clientY: event.clientY };
      bandTo(drawn, event.clientX, event.clientY);
      edgeScroll(event.clientY, () => { if (lasso.current === drawn && drawn.last) bandTo(drawn, drawn.last.clientX, drawn.last.clientY); });
      return;
    }
    const pointer = active.current;
    if (!pointer) {
      const cueElement = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-cue]') : null;
      if (cueElement) {
        cueElement.style.cursor = cueElement.closest<HTMLElement>('[data-track]')?.dataset.locked === 'true' ? 'not-allowed'
          : ({ move: 'grab', in: 'w-resize', out: 'e-resize' } as const)[cuePart(cueElement, event.clientX)];
        return;
      }
      const element = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-clip]') : null;
      if (element && now.current.timeline) element.style.cursor = element.closest<HTMLElement>('[data-track]')?.dataset.locked === 'true' ? 'not-allowed' : cursor(hit(element, event));
      return;
    }
    if (pointer.pointer !== event.pointerId) return;
    if (!pointer.moved && Math.hypot(event.clientX - pointer.x, event.clientY - pointer.y) < 3) return;
    pointer.moved = true;
    pointer.last = { clientX: event.clientX, clientY: event.clientY, ctrlKey: event.ctrlKey, metaKey: event.metaKey, shiftKey: event.shiftKey, altKey: event.altKey };
    setPreview(calculate(pointer.last, pointer));
    // A clip moved to the upper or lower edge of the tracks scrolls them, so that it can be put on a track that was out of view.
    if (pointer.gesture.action === 'move') edgeScroll(event.clientY, () => { if (active.current === pointer && pointer.last) setPreview(calculate(pointer.last, pointer)); });
  };
  const pointerUp = (event: PointerEvent) => {
    const drag = cueDrag.current;
    if (drag) {
      if (drag.pointer !== event.pointerId) return;
      const timeline = now.current.timeline;
      const next = drag.moved && canContinue() ? cueAt(drag, event.clientX) : null;
      cancel();
      if (!next || !timeline) return;
      // One gesture, one step to undo: where it starts and how long it is, as one change.
      const change = { ...(next.start !== drag.start ? { start: next.start } : {}), ...(next.length !== drag.length ? { length: next.length } : {}) };
      if (Object.keys(change).length > 0) void apply({ revision: now.current.revision, ops: [{ edit: 'set_cue', timeline: timeline.id, id: drag.id, ...change }] });
      return;
    }
    // A rubber band let go: the clips that it took stay chosen.
    if (lasso.current) { if (lasso.current.pointer === event.pointerId) cancel(); return; }
    const pointer = active.current;
    if (!pointer || pointer.pointer !== event.pointerId) return;
    const dragged = pointer.moved && canContinue() ? calculate(event, pointer) : null;
    const transaction = dragged ? finishDrag(dragged) : null;
    if (!pointer.moved && pointer.clickSelection) setSelection(pointer.clickSelection);
    cancel();
    if (transaction) void apply({ ...transaction, revision: now.current.revision });
    // A copy with Alt that cannot be made says why, rather than doing nothing.
    else if (dragged?.refused) setProblem(now.current.words[dragged.refused]);
  };
  const dropTarget = (event: DragEvent) => {
    if (busy.current || !now.current.timeline || !(event.dataTransfer.types.includes(MEDIA_DRAG) || effectOfTypes([...event.dataTransfer.types]))) return null;
    const lane = event.target instanceof Element ? event.target.closest('.timeline-lane') : null;
    const track = lane?.closest<HTMLElement>('[data-track]');
    return track && track.dataset.kind !== 'subtitle' && track.dataset.locked !== 'true' ? track.dataset.track! : null;
  };
  // The points that a drop snaps to, kept while the timeline, the playhead and the marks stay as they are.
  const dropPoints = useRef<{ timeline: Timeline; frame: number; marks: Marks; points: number[] } | null>(null);
  const dropFrame = (event: DragEvent) => {
    const context = now.current;
    const frame = at(event.clientX);
    if (!context.snapping) return frame;
    const kept = dropPoints.current;
    const points = kept && kept.timeline === context.timeline && kept.frame === context.frame && kept.marks === context.marks ? kept.points
      : snapCandidates(context.timeline!, [], context.frame, context.marks);
    dropPoints.current = { timeline: context.timeline!, frame: context.frame, marks: context.marks, points };
    return snap(frame, [0], points, context.view.scale).delta;
  };
  const applyEffect = (effect: import('../effects/drag').Effect) => {
    const context = now.current;
    const timeline = context.timeline;
    const kind = effect === 'crossfade' ? 'audio' : 'video';
    const id = kind === 'audio' ? context.targets.audio_track : context.targets.video_track;
    const track = timeline?.tracks.find(each => each.kind === kind && (id === undefined ? !each.locked : each.id === id));
    const target = timeline && track && effectTarget(timeline, effect, track.id, context.frame, context.frame, context.view.scale);
    if (!timeline || !target) { setProblem(all.label.studio.studioNoEffectTarget); return; }
    if (target.kind === 'place' && target.covered.length && !window.confirm(all.label.studio.studioReplaceCovered + ' · ' + track?.name + ' (' + target.covered.length + ')?')) return;
    const transaction = effectTransaction(timeline, context.revision, effect, target, context.titleText);
    if (transaction.ops.length) void run('transaction.apply', transaction, undefined, (reason, sent) => shortened(sent, timeline, reason));
  };
  /** Where an effect from the library goes on the track under the pointer: at a cut, or in an empty place. */
  const effectAt = (event: DragEvent, track: string) => {
    const effect = effectOfTypes([...event.dataTransfer.types]);
    if (!effect) return null;
    const { scroll, view, timeline } = now.current;
    const position = (event.clientX - (scroll.current?.getBoundingClientRect().left ?? 0) - HEADER_WIDTH + (scroll.current?.scrollLeft ?? view.left)) / view.scale;
    const target = effectTarget(timeline!, effect, track, position, dropFrame(event), view.scale);
    return target && { effect, target };
  };
  const dragOver = (event: DragEvent) => {
    const track = dropTarget(event);
    if (!track) { setDropAt(null); setEffectDrop(null); return; }
    if (!event.dataTransfer.types.includes(MEDIA_DRAG)) {
      const found = effectAt(event, track);
      if (!found) { setDropAt(null); setEffectDrop(null); return; }
      event.preventDefault(); event.dataTransfer.dropEffect = dropEffectOf(event.dataTransfer.effectAllowed);
      const target = found.target;
      setDropAt(target.kind === 'cut' ? target.cut : target.at);
      if (target.kind === 'cut') { setEffectDrop(null); return; }
      // Drawn again only where it would go somewhere else: a drag tells of itself many times a second.
      setEffectDrop(old => old && old.preview[0]?.track === target.track && old.preview[0].start === target.at && old.preview[0].length === target.length ? old
        : { preview: [{ id: 'effect', track: target.track, start: target.at, length: target.length }], covered: target.covered });
      return;
    }
    event.preventDefault(); event.dataTransfer.dropEffect = dropEffectOf(event.dataTransfer.effectAllowed);
    const context = now.current;
    const at = dropFrame(event);
    setDropAt(at);
    const timeline = context.timeline!;
    const ids = previewMedia(context.session);
    const mode = dropMode(event);
    const transaction = dropMedia(timeline, context.revision, context.media, ids, track, context.targets, at,
      context.audioOnlyDrop ? { ...mode, picture: false, sound: true } : mode);
    if (!transaction) { setEffectDrop(null); return; }
    const preview: Preview[] = [], covered: Preview[] = [];
    let start = at;
    for (const [i, id] of ids.entries()) {
      const item = context.media.find(each => each.id === id);
      const op = transaction.ops[i];
      if (!item || !op || !('edit' in op) || (op.edit !== 'insert' && op.edit !== 'overwrite')) break;
      const length = materialLength(item, timeline.rate);
      for (const lane of timeline.tracks) {
        if (lane.kind === 'subtitle' || lane.locked) continue;
        const destination = lane.kind === 'video' ? op.video_track : op.audio_track;
        if (destination !== lane.id || (lane.kind === 'video' ? !item.facts.video : !item.facts.audio)) continue;
        preview.push({ id: 'drop-' + id + '-' + lane.id, track: lane.id, start, length });
        if (!mode.insert) for (const clip of lane.clips) {
          const from = Math.max(start, clip.start), to = Math.min(start + length, clip.start + clip.length);
          if (from < to) covered.push({ id: clip.id + '-' + id, track: lane.id, start: from, length: to - from });
        }
      }
      start += length;
    }
    setEffectDrop({ preview, covered });
  };
  const drop = (event: DragEvent) => {
    setDropAt(null); setEffectDrop(null);
    const track = dropTarget(event);
    if (!track) return;
    const context = now.current;
    if (!event.dataTransfer.types.includes(MEDIA_DRAG)) {
      const found = effectAt(event, track);
      if (!found) return;
      event.preventDefault();
      if (droppedEffect(event.dataTransfer, context.session) !== found.effect) return;
      const transaction = effectTransaction(context.timeline!, context.revision, found.effect, found.target, context.titleText);
      if (transaction.ops.length > 0) void run('transaction.apply', transaction, undefined, (reason, sent) => shortened(sent, context.timeline!, reason));
      return;
    }
    event.preventDefault();
    const ids = draggedMedia(event.dataTransfer, context.session);
    const mode = dropMode(event);
    const transaction = dropMedia(context.timeline!, context.revision, context.media, ids, track, context.targets, dropFrame(event), context.audioOnlyDrop ? { ...mode, picture: false, sound: true } : mode, draggedTimeline(event.dataTransfer, context.session));
    if (transaction) void apply(transaction);
  };
  const dragLeave = (event: DragEvent) => {
    if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) { setDropAt(null); setEffectDrop(null); }
  };
  return { applyEffect, dragging: () => Boolean(active.current || cueDrag.current || lasso.current), tool, chooseTool, snapping, setSnapping, linked, setLinked, selected, transition, targets, target, marks, preview, dropAt, effectDrop, cue, cuePreview, chooseCue, addSubtitleTrack, addCue, doubleClick, problem, setProblem, notice, setNotice, pending: pending || clipboard.reading, clipboard,
    band, spoken, anchor: selection.anchor, coarseClip, coarseEmpty,
    edit, apply, keyDown, perform, canPerform, clearTransition, pointerDown, pointerMove, pointerUp, cancel, dragOver, drop, dragLeave };
}

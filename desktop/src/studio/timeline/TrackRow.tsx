import { memo, useCallback, useContext, useLayoutEffect, useMemo, useRef, type CSSProperties, type ReactNode, type RefObject } from 'react';
import { useWords } from '../../app/locale';
import type { Clip, ClipTrack, Media, Op, Rate, Track } from '../engine';
import { timecode } from '../timecode';
import { ClipView, shownKind, shownName } from './ClipView';
import { clipDetail, type ClipDetail } from './clipDetail';
import type { Item } from './clipIndex';
import { TimelineClock } from './clock';
import { NestedTimelines } from './nested';
import { CoarseLane, type LaneTick } from './CoarseLane';
import { spanStyle, transitionSpan, visible } from './geometry';
import { MARKER_HEX, type ShownMarker } from './markers';
import { SubtitleCues } from './SubtitleTrack';
import { TrackHeader, type HeightScope } from './TrackHeader';
import type { Waveforms } from './waveforms';
import { AudioOverlay, type AudioOverlayContext } from './AudioOverlay';
export interface TrackClipDrawing { clip: Clip; track: Track; media?: Media; rate: Rate; scale: number; from: number; to: number; waves: Waveforms }

const NOTHING_CHOSEN: ReadonlySet<string> = new Set();
const NO_TICKS: readonly LaneTick[] = [];
const isClip = (item: Item): item is Clip => 'source' in item;

/**
 * A clip of a lane drawn as elements, drawn again only where what it shows changed. What it is
 * given does not change as the window moves past it: the window as far as it lies in the clip
 * (`from`–`to`), which for a clip wholly in the window is the clip itself (a clip of picture that
 * the page draws nothing in is given its own span), and its `detail`, which changes only where
 * its width crosses one of `CLIP_DETAIL`. So a scroll draws again only the clips that the window
 * comes to, leaves or cuts across; a zoom, those of sound (whose waveform is drawn at the zoom)
 * and those whose detail changes.
 *
 * A clip of picture is given no zoom (`scale` 0) unless the page draws inside it (`drawClip`),
 * which is given what the lane has. The gain line and the fades of a clip of sound are mounted only
 * where it is wide enough for them (detail 3), and what the page draws inside a clip only where it
 * shows more than its block.
 */
const LaneClip = memo(function LaneClip({ clip, track, media, rate, scale, from, to, waves, selected, detail, drawClip, audioOverlay }: {
  clip: Clip; track: ClipTrack; media: Media | undefined; rate: Rate; scale: number; from: number; to: number; waves: Waveforms;
  selected: boolean; detail: ClipDetail;
  drawClip?: (props: TrackClipDrawing) => ReactNode;
  audioOverlay?: AudioOverlayContext;
}) {
  const sound = track.kind === 'audio';
  const drawing: TrackClipDrawing = { clip, track, media, rate, scale, from, to, waves };
  return <ClipView clip={clip} kind={track.kind} selected={selected} media={media} rate={rate} scale={sound ? scale : undefined}
    from={from} to={to} waves={waves} detail={detail}
    overlay={sound && audioOverlay && detail >= 3 ? <AudioOverlay context={audioOverlay} drawing={drawing} /> : undefined}>
    {detail >= 1 ? drawClip?.(drawing) : undefined}
  </ClipView>;
});

/**
 * Mounted in a lane whose clips are elements, before them: as the lane goes to its coarse
 * drawing, it is taken away first, while the clips are still there, and where the keyboard was in
 * one of them (a handle of a fade, a key of a clip) it gives the keyboard to the timeline, which
 * would else be left with it nowhere, and the keys of the timeline with it.
 */
function LaneFocus({ lane }: { lane: RefObject<HTMLDivElement | null> }) {
  useLayoutEffect(() => () => {
    const element = lane.current;
    const active = document.activeElement;
    if (element && active && active !== element && element.contains(active)) element.closest<HTMLElement>('.timeline')?.focus({ preventScroll: true });
  }, [lane]);
  return null;
}

/**
 * A track: its header and what of it lies in the window `from`–`to` (frames). The window moves by
 * whole steps as the timeline scrolls (see `scrollWindow`), so a row is drawn again only where the
 * scroll crosses a step, or what it shows changes; not as the playhead moves.
 *
 * Where its clips are too many and too narrow to be an element each (`coarse`, which the timeline
 * decides for all its lanes, see `drawings`), the lane is one canvas (`CoarseLane`), its
 * transitions and the markers of its clips (`marks`) are ticks on it, and its name says how many
 * things it has.
 */
export const TrackRow = memo(function TrackRow({ timeline, track, media, rate, scale, from, to, height, keysHeight = 0, waves, onEdit, onHeight, selected, mixerSelected, targeted, onTarget, chosen = null, chosenCue = null, shownSubtitles = null, drawClip, audioOverlay, decoration,
  headerDetail, renameOnClick, heightLocked, coarse = false, marks, active = null }: {
  timeline: string; track: Track; media: ReadonlyMap<string, Media>; rate: Rate; scale: number; from: number; to: number;
  height: number;
  /**
   * The room beneath the clips for the keyframe tracks open on this track, in pixels (see
   * `keyTrackHeights`): the track is that much higher, and its clips stay as high as they were. 0
   * for a track with none open, which is every track of a timeline that shows no keys.
   */
  keysHeight?: number;
  waves: Waveforms; onEdit: (ops: Op[]) => Promise<boolean>; onHeight: (id: string, height: number, scope?: HeightScope) => void;
  selected: ReadonlySet<string>; targeted: boolean; onTarget: (id: string) => void;
  mixerSelected?: boolean;
  /** The transition chosen, where it is on this track. */
  chosen?: string | null;
  /** The subtitle chosen, where it is on this track. */
  chosenCue?: string | null;
  /** The subtitle track of the timeline that is shown, for a track of subtitles. */
  shownSubtitles?: string | null;
  drawClip?: (props: TrackClipDrawing) => ReactNode;
  audioOverlay?: AudioOverlayContext;
  decoration?: ReactNode;
  /** What the page shows in the header beside the name (see `TrackHeader`). */
  headerDetail?: ReactNode;
  renameOnClick?: boolean;
  heightLocked?: boolean;
  /** Whether the lane is drawn coarsely: one canvas in place of an element for each clip or subtitle. */
  coarse?: boolean;
  /** The markers of the clips of this track, for a lane drawn coarsely, which draws them as ticks. */
  marks?: readonly ShownMarker[];
  /** The clip that the keyboard chose last, where it is on this track. */
  active?: string | null;
}) {
  const all = useWords();
  const words = all.label.studio.timeline;
  // Where a thing lies is said by the clock of the timeline, as a clip drawn as an element says it.
  const clock = useContext(TimelineClock) ?? rate;
  // The names of the other timelines, which a clip cut from one is called by.
  const nested = useContext(NestedTimelines);
  const lane = useRef<HTMLDivElement>(null);
  const transitions = useMemo(() => {
    if (track.kind === 'subtitle' || track.transitions.length === 0) return [];
    const starts = new Map(track.clips.map(clip => [clip.id, clip.start]));
    return track.transitions.map(transition => ({ transition, cut: starts.get(transition.right)!, ...transitionSpan(transition, starts.get(transition.right)!) }));
  }, [track]);
  const items: readonly Item[] = track.kind === 'subtitle' ? track.cues : track.clips;
  const kind = track.kind;
  // What of the lane is chosen: its clips among those chosen on the timeline, or the one subtitle.
  const picked = useMemo(() => (kind !== 'subtitle' ? selected : chosenCue === null ? NOTHING_CHOSEN : new Set([chosenCue])), [kind, selected, chosenCue]);
  const pickedHere = useMemo(() => {
    if (!coarse || picked.size === 0) return 0;
    let count = 0;
    for (const item of items) if (picked.has(item.id)) count++;
    return count;
  }, [coarse, picked, items]);
  const ticks = useMemo<readonly LaneTick[]>(() => (!coarse ? NO_TICKS : [
    ...transitions.map(({ transition, cut }) => ({ at: cut, where: 'middle' as const, chosen: transition.id === chosen })),
    ...(marks ?? []).map(each => ({ at: each.from, where: 'top' as const, color: MARKER_HEX[each.marker.color] })),
  ]), [coarse, transitions, marks, chosen]);
  // What a coarse lane is told of each thing: the kind that names its colours, what it is called, and whether it is off.
  const kindOf = useCallback((item: Item) => (kind !== 'subtitle' && isClip(item) ? shownKind(item, kind) : 'cue'), [kind]);
  const titleOf = useCallback((item: Item) => {
    const name = !isClip(item) ? (item as Item & { text?: string }).text ?? '' : shownName(item, item.source.kind === 'media' ? media.get(item.source.media) : undefined, words.color, nested);
    return `${name} · ${timecode(item.start, clock)} – ${timecode(item.start + item.length, clock)}`;
  }, [media, words.color, clock, nested]);
  const offOf = useCallback((item: Item) => isClip(item) && !item.enabled, []);
  return <div className="timeline-track" data-track={track.id} data-kind={track.kind} data-mixer-selected={mixerSelected || undefined} data-enabled={track.enabled} data-locked={track.locked} data-keys={keysHeight > 0 || undefined}
    style={{ height: height + keysHeight, boxShadow: track.color ? `inset 3px 0 ${track.color}` : undefined, ...(keysHeight > 0 ? { '--keys': `${keysHeight}px` } : null) } as CSSProperties}>
    <TrackHeader timeline={timeline} track={track} height={height} onEdit={onEdit} onHeight={onHeight} targeted={targeted} onTarget={onTarget}
      shownSubtitles={shownSubtitles} detail={headerDetail} renameOnClick={renameOnClick} heightLocked={heightLocked} />
    <div ref={lane} className="timeline-lane" role="listbox" aria-label={coarse ? `${track.name}, ${words.items(items.length, pickedHere)}` : track.name} data-coarse={coarse || undefined}
      title={track.kind === 'subtitle' && !track.locked ? all.hint.studio.inspector.addCue : undefined} aria-multiselectable={track.kind === 'subtitle' ? undefined : true}>
      {!coarse && <LaneFocus lane={lane} />}
      {coarse ? <CoarseLane items={items} from={from} to={to} scale={scale} height={height} kind={kindOf} otherwise={track.kind === 'subtitle' ? 'cue' : track.kind}
        selected={picked} dimmed={offOf} ticks={ticks} title={titleOf} active={active} />
        : track.kind === 'subtitle' ? <SubtitleCues track={track} from={from} to={to} chosen={chosenCue} />
        // A clip of sound is given the window as far as it lies in the clip, which does not change as
        // the window moves for a clip that it holds whole, and its waveform draws the tiles of it. A
        // clip of picture is given its own span and no zoom, unless the page draws in it.
        : visible(track.clips, from, to).map(clip => <LaneClip key={clip.id} clip={clip} track={track} selected={selected.has(clip.id)}
          media={clip.source.kind === 'media' ? media.get(clip.source.media) : undefined} rate={rate}
          scale={track.kind === 'audio' || drawClip ? scale : 0} detail={clipDetail(clip.length * scale)}
          from={track.kind === 'video' && !drawClip ? clip.start : Math.max(from, clip.start)}
          to={track.kind === 'video' && !drawClip ? clip.start + clip.length : Math.min(to, clip.start + clip.length)} waves={waves}
          drawClip={drawClip} audioOverlay={track.kind === 'audio' ? audioOverlay : undefined} />)}
      {!coarse && transitions.filter(span => span.start < to && span.start + span.length > from).map(({ transition, start, length }) => <div
        key={transition.id} className="timeline-transition" data-transition={transition.id} data-kind={transition.kind} data-selected={chosen === transition.id}
        style={spanStyle(start, length)} title={words[transition.kind]}><span>{words[transition.kind]}</span></div>)}
    </div>
    {decoration}
  </div>;
});

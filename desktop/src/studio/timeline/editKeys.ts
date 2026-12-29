import { redoesByY, type Key } from '../../app/keys';
import { onMac } from '../../app/system';
import type { Applied, Media, Monitor, Op, Rate, Time, Timeline, Transition } from '../engine';
import { duration } from './geometry';
import { editPointAfter, editPointBefore, nearestClipEdge, type ClipStep } from './clipIndex';
import type { Change, Edit, Material, Targets, Transaction } from './commands';
import { clearing, type Tool } from './interact';
import { clipLocations, movableClips, primaryTrack } from './selection';
import type { Marks } from './snap';
import { materialLength } from './drop';
import { effectTransaction } from '../effects/drop';

/**
 * The edits that put the source on the timeline. Those of the Cut page: `smart_insert` (at the
 * edit point nearest the playhead), `ripple_overwrite` (in place of the clip at the playhead, the
 * rest rippled by the difference) and `source_overwrite` (over the clip under the playhead, in sync
 * with it by source timecode, Reference Manual 20, pp. 563–564).
 */
export type PlaceEdit = 'insert' | 'overwrite' | 'replace' | 'place_on_top' | 'append' | 'smart_insert' | 'ripple_overwrite' | 'source_overwrite';
export type QuickTransition = 'dissolve' | 'dip_black';
export type EditAction =
  | { kind: 'gain'; delta: -3 | -1 | 1 | 3 }
  | { kind: 'audio-transition' }
  | { kind: 'tool'; tool: Tool }
  | { kind: 'snap' | 'linked' | 'fit' | 'cancel' | 'speed' | 'retime' | 'enabled' | 'link' | 'transition' | 'blade' }
  /** Lock or unlock a track by its number among those of its kind (V1 is 1), or all tracks of that kind (`number` null). */
  | { kind: 'lock'; tracks: 'video' | 'audio'; number: number | null }
  | { kind: 'history'; method: 'history.undo' | 'history.redo' }
  | { kind: 'mark'; edge: 'in' | 'out' | 'clear' }
  | { kind: 'place'; edit: PlaceEdit }
  /** A transition of picture at the edit point nearest the playhead, as the Cut page's buttons add one. */
  | { kind: 'quick'; transition: QuickTransition }
  | { kind: 'delete'; ripple: boolean }
  | { kind: 'cut'; direction: -1 | 1 }
  /**
   * Move the choice of a clip with the keyboard, as Command (Ctrl) with the arrow keys does in DaVinci Resolve: to the clip before or after
   * on its track, or to the clip of the track above or below (Reference Manual 20, "Selecting clips using the keyboard or menu commands").
   */
  | { kind: 'select'; to: ClipStep }
  | { kind: 'zoom'; direction: -1 | 1 };

/** Classify first so modified shortcuts cannot fall through to their unmodified tool or fit key. */
export const clipShortcuts = {
  cut: 'Ctrl+X', copy: 'Ctrl+C', paste: 'Ctrl+V', lift: 'Backspace', ripple: 'Delete',
} as const;
export function editKey(key: Key): EditAction | null {
  if (key.composing || key.repeat && !key.key.startsWith('Arrow')) return null;
  // With Option a Mac types another sign for a letter (⌥X types ≈, and ⌥⌘L types ¬), so there a letter held with Option is known
  // by where it lies, as ⌥⌘L links clips and ⌥X clears the marks. Elsewhere a key is known by what it types.
  const placed = onMac() && key.alt ? /^Key([A-Z])$/.exec(key.code ?? '')?.[1]?.toLowerCase() : undefined;
  const value = placed ?? (key.key.length === 1 ? key.key.toLowerCase() : key.key);
  const control = key.ctrl || key.meta;
  // Ctrl+Alt with plus or minus changes the gain by a decibel, and Alt+Shift by three. On a Mac ⌘ is held in the place of Ctrl
  // (⌥⌘ with plus or minus), but not with Ctrl besides; elsewhere they stay with Ctrl alone.
  if ((onMac() || !key.meta) && key.alt && (key.code === 'Equal' || key.code === 'Minus')) {
    const direction = key.code === 'Equal' ? 1 : -1;
    if (key.ctrl !== key.meta && !key.shift) return { kind: 'gain', delta: direction };
    if (!control && key.shift) return { kind: 'gain', delta: direction > 0 ? 3 : -3 };
  }
  if (control) {
    // Ctrl+Alt+L links the selected clips, or unlinks them (Linked Clips, Reference Manual 20, pp. 771, 1097).
    if (value === 'l' && key.alt && !key.shift) return { kind: 'link' };
    if (key.alt) return null;
    // Ctrl with an arrow key moves the choice from clip to clip, whatever the playhead does; a key held down goes on.
    if (!key.shift && value.startsWith('Arrow')) return { kind: 'select', to: ({ ArrowLeft: 'previous', ArrowRight: 'next', ArrowUp: 'above', ArrowDown: 'below' } as const)[value as 'ArrowLeft' | 'ArrowRight' | 'ArrowUp' | 'ArrowDown'] };
    // Ctrl with plus or minus zooms the timeline, as in DaVinci Resolve; plus is often typed with Shift.
    if (value === '=' || value === '+') return { kind: 'zoom', direction: 1 };
    if (value === '-' && !key.shift) return { kind: 'zoom', direction: -1 };
    if (value === 'z') return { kind: 'history', method: key.shift ? 'history.redo' : 'history.undo' };
    // Ctrl+Y redoes as well on Windows and Linux, not on macOS.
    if (redoesByY(key, value)) return { kind: 'history', method: 'history.redo' };
    if (value === 'l' && key.shift) return { kind: 'linked' };
    if (key.shift) return null;
    if (value === 'b' || value === '\\') return { kind: 'blade' };
    if (value === 't') return { kind: 'transition' };
    // Ctrl+R shows the Retime Controls of the selected clips, or puts them away (Clip › Retime Controls, Reference Manual 20, p. 1074).
    if (value === 'r') return { kind: 'retime' };
    return null;
  }
  if (key.alt && key.shift) {
    // Alt+Shift+1 to 8 lock or unlock V1 to V8, Alt+Shift+9 all video tracks, Alt+Shift+F1 to F8
    // A1 to A8, Alt+Shift+F9 all audio tracks (Reference Manual 20, p. 762). A digit is known by
    // where it lies: with Shift it types another sign.
    const digit = /^Digit([1-9])$/.exec(key.code ?? '')?.[1] ?? (/^[1-9]$/.test(value) ? value : null);
    if (digit !== null) return { kind: 'lock', tracks: 'video', number: digit === '9' ? null : Number(digit) };
    const f = /^F([1-9])$/.exec(value)?.[1];
    return f ? { kind: 'lock', tracks: 'audio', number: f === '9' ? null : Number(f) } : null;
  }
  if (key.alt) return value === 'x' ? { kind: 'mark', edge: 'clear' } : null;
  if (key.shift) {
    if (value === 't') return { kind: 'audio-transition' };
    if (value === 'z') return { kind: 'fit' };
    if (value === 'F12') return { kind: 'place', edit: 'append' };
    if (value === 'F10') return { kind: 'place', edit: 'ripple_overwrite' };
    if (value === 'Delete' || value === 'Backspace') return { kind: 'delete', ripple: true };
    return null;
  }
  switch (value) {
    case 'a': return { kind: 'tool', tool: 'select' };
    case 't': return { kind: 'tool', tool: 'trim' };
    case 'b': return { kind: 'tool', tool: 'blade' };
    case 'n': return { kind: 'snap' };
    case 'i': return { kind: 'mark', edge: 'in' };
    case 'o': return { kind: 'mark', edge: 'out' };
    case 'r': return { kind: 'speed' };
    case 'd': return { kind: 'enabled' };
    case 'Escape': return { kind: 'cancel' };
    // As DaVinci Resolve has them: Backspace (Delete on a Mac) lifts and leaves a gap; Delete
    // (Forward Delete on a Mac), like Shift with either, ripple deletes.
    case clipShortcuts.lift: return { kind: 'delete', ripple: false };
    case clipShortcuts.ripple: return { kind: 'delete', ripple: true };
    case 'F9': return { kind: 'place', edit: 'insert' };
    case 'F10': return { kind: 'place', edit: 'overwrite' };
    case 'F11': return { kind: 'place', edit: 'replace' };
    case 'F12': return { kind: 'place', edit: 'place_on_top' };
    case 'ArrowUp': return { kind: 'cut', direction: -1 };
    case 'ArrowDown': return { kind: 'cut', direction: 1 };
    default: return null;
  }
}

/**
 * Source Overwrite (Reference Manual 20, pp. 563–564): the source over the clip under the playhead,
 * where their source timecodes meet, on the first free track above it (the engine finds the place
 * and the track, and refuses media out of sync). A source with an In point goes from it to its Out
 * point; one without, between timeline In and Out points where both are marked, the section of the
 * source in sync with them filling them; else from its frame in sync with the playhead.
 */
export function sourceOverwrite(timeline: Timeline, media: Media, marks: Marks, frame: number): Edit {
  if (media.mark_in === null && marks.in !== null && marks.out !== null && marks.out > marks.in) {
    return { edit: 'source_overwrite', timeline: timeline.id, source: { kind: 'media', media: media.id, length: marks.out - marks.in }, at: marks.in };
  }
  return { edit: 'source_overwrite', timeline: timeline.id, source: { kind: 'media', media: media.id }, at: frame };
}

/** The frame after the last of what a transaction that was applied put on last (its last `insert_clip`), or null where it put nothing. */
export function placedEnd(applied: unknown): number | null {
  const done = (applied as Partial<Applied> | null)?.done;
  if (!Array.isArray(done)) return null;
  for (let at = done.length - 1; at >= 0; at--) {
    const op = done[at];
    if (op.op === 'insert_clip') return op.clip.start + op.clip.length;
  }
  return null;
}

export interface EditContext {
  timeline: Timeline | null; revision: number; selected: readonly string[]; linked: boolean;
  cue?: string | null;
  targets: Targets; marks: Marks; frame: number; focus: Monitor;
  source: { media: Media; frame: number; rate: Rate } | null;
  /**
   * Whether the keys are those of the Cut page: there F9 is Smart Insert (F10 stays Overwrite,
   * Reference Manual 20, p. 565), and Ctrl+T puts a dissolve at the edit point nearest the playhead.
   */
  cut?: boolean;
}
export type EditResult =
  | { kind: 'transaction'; transaction: Transaction }
  | { kind: 'history'; method: 'history.undo' | 'history.redo' }
  | { kind: 'seek'; monitor: Monitor; frame: number }
  | { kind: 'marks'; marks: Marks }
  | { kind: 'speed'; clips: string[] }
  /** Show the Retime Controls of these clips, or put them away: the page keeps which are open. */
  | { kind: 'retime'; clips: string[] }
  | { kind: 'tool'; tool: Tool }
  | { kind: 'snap' | 'linked' | 'fit' | 'cancel' }
  | { kind: 'zoom'; direction: -1 | 1 }
  /** The key was for this page, and there is nothing to do: a transition of that kind and length is there already. */
  | { kind: 'none' }
  /**
   * Nothing is sent, and the page says why: the selected clips are all on locked tracks, or Ctrl+T
   * finds no two clips that meet at the playhead (on the target tracks) or at a clip chosen.
   */
  | { kind: 'refused'; reason: 'locked' | 'no_edit_at_playhead' | 'no_edit_chosen' };

/** Integer rational conversion prevents a frame boundary from rounding one source tick too early. */
export function sourceTime(frame: number, rate: Rate, scale: number): Time {
  return { ticks: Number(BigInt(Math.max(0, Math.floor(frame))) * BigInt(rate.den) * BigInt(scale) / BigInt(rate.num)), scale };
}
/** The source ticks that `frames` of a timeline at `rate` take, at speed 1, rounded up to a whole tick. */
function sourceSpan(frames: number, rate: Rate, scale: number): number {
  const product = BigInt(Math.max(0, frames)) * BigInt(rate.den) * BigInt(scale);
  const num = BigInt(rate.num);
  return Number((product + num - 1n) / num);
}

/**
 * Where an edit puts the source and which part of it, by the rules of three-point editing of
 * DaVinci Resolve (Reference Manual 20, "The Rules of Three-Point Editing"):
 *
 * - Without an In on the source, its first frame is the In; without an Out, its last frame. The
 *   engine takes the marks of the media and these defaults itself, so they are not sent. The Out
 *   frame is part of the edit, on the source and on the timeline: an Out mark is kept as the frame
 *   after it (O at frame n keeps n + 1), so In 59 and Out 180 edit 122 frames.
 * - Timeline In and Out: they decide the length, and the source In goes to the timeline In. With
 *   only an Out on the source, the edit is backtimed: the source Out goes to the timeline Out. With
 *   all four marks, those of the timeline win and the source Out is passed over.
 * - Only a timeline Out: the edit is backtimed, so that the source Out goes to the timeline Out.
 *   Where the source is longer than the time before that Out, it begins at the start of the
 *   timeline, and only its end that fits is used.
 * - Neither: the playhead of the timeline is the timeline In.
 *
 * A replace edit lines up the frame of the source monitor with the playhead of the timeline.
 */
export function threePoint(timeline: Timeline, source: NonNullable<EditContext['source']>, marks: Marks, frame: number, replace = false): { at: number; material: Material } {
  const { media } = source;
  const scale = media.facts.duration.scale;
  const material: Material = { kind: 'media', media: media.id };
  const still = media.facts.video?.still === true;
  if (replace) {
    material.from = sourceTime(source.frame, source.rate, scale);
    return { at: marks.in ?? frame, material };
  }
  const end = media.mark_out?.ticks ?? media.facts.duration.ticks;
  // Subtract absolute frame numbers when the source Out lies on a frame boundary.
  // Otherwise keep sub-frame offsets (notably for sound).
  const backtime = (frames: number): Time => {
    const unit = BigInt(scale) * BigInt(timeline.rate.den);
    const num = BigInt(timeline.rate.num);
    const last = ((BigInt(end) + 1n) * num - 1n) / unit;
    if (last * unit / num === BigInt(end)) return sourceTime(Number(last) - frames, timeline.rate, scale);
    return { ticks: Math.max(0, end - sourceSpan(frames, timeline.rate, scale)), scale };
  };
  if (marks.in !== null && marks.out !== null && marks.out > marks.in) {
    material.length = marks.out - marks.in;
    if (!media.mark_in && media.mark_out && !still) material.from = backtime(material.length);
    return { at: marks.in, material };
  }
  if (marks.in === null && marks.out !== null) {
    const length = materialLength(media, timeline.rate);
    if (length <= marks.out) return { at: marks.out - length, material };
    material.length = marks.out;
    if (!still) material.from = backtime(marks.out);
    return { at: 0, material };
  }
  return { at: marks.in ?? frame, material };
}

/** How near the playhead is to an edit point, in frames, for Place On Top on the Cut page to go there (Reference Manual 20, p. 563). */
export const PLACE_ON_TOP_FRAMES = 5;

const compare = (a: Time, b: Time) => BigInt(a.ticks) * BigInt(b.scale) - BigInt(b.ticks) * BigInt(a.scale);

/**
 * The edit point nearest `frame` that Smart Insert goes in at, as the engine finds it: the starts
 * and ends of the clips on the tracks of picture and sound that are not locked, and the start of
 * the timeline; of two as near, the earlier.
 */
export function nearestCut(timeline: Timeline, frame: number): number {
  // Asked at every frame of the playhead by the Cut page: found among the edges kept for each track, not by passing over every clip.
  return nearestClipEdge(timeline, frame);
}

/** Two clips that meet at an edit point on a video track, and the transition already there. */
export interface Meeting { track: string; left: string; right: string; existing: Transition | null }

/**
 * The edit point nearest `frame` where two clips meet on a video track that is not locked (of
 * two as near, the earlier), and the clips that meet there on each such track; null where none do.
 */
export function nearestEditPoint(timeline: Timeline, frame: number): { at: number; meetings: Meeting[] } | null {
  let at: number | null = null;
  const meetings: (Meeting & { at: number })[] = [];
  for (const track of timeline.tracks) {
    if (track.kind !== 'video' || track.locked) continue;
    for (let i = 1; i < track.clips.length; i++) {
      const left = track.clips[i - 1];
      const right = track.clips[i];
      if (left.start + left.length !== right.start) continue;
      const existing = track.transitions.find(each => each.left === left.id && each.right === right.id) ?? null;
      meetings.push({ track: track.id, left: left.id, right: right.id, existing, at: right.start });
      const distance = Math.abs(right.start - frame);
      if (at === null || distance < Math.abs(at - frame) || (distance === Math.abs(at - frame) && right.start < at)) at = right.start;
    }
  }
  return at === null ? null : { at, meetings: meetings.filter(each => each.at === at).map(({ at: _, ...meeting }) => meeting) };
}

/**
 * A transaction of transitions that the engine refused for want of frames (`no_handles`), with the
 * transition it names made as long as it can be: Ctrl+T adds the standard transition, "or however
 * long the overlapping handles of the selected edit point allow" (Reference Manual 20, p. 1020).
 * Null where the refusal is another, where no frame fits, or where no transition of the
 * transaction is of the clip that the engine names and longer than that.
 */
export function shortened(transaction: Transaction, timeline: Timeline, refusal: unknown): Transaction | null {
  const data = refusal && typeof refusal === 'object' ? refusal as { reason?: unknown; clip?: unknown; longest?: unknown } : null;
  if (data?.reason !== 'no_handles' || typeof data.clip !== 'string' || typeof data.longest !== 'number' || !(data.longest >= 1)) return null;
  const { clip, longest } = data as { clip: string; longest: number };
  const between = (id: string) => timeline.tracks.flatMap(track => track.kind === 'subtitle' ? [] : track.transitions).find(each => each.id === id);
  const at = transaction.ops.findIndex(op => {
    if (!('edit' in op)) return false;
    if (op.edit === 'add_transition') return (op.left === clip || op.right === clip) && op.length > longest;
    if (op.edit === 'set_transition' && op.length !== undefined) {
      const old = between(op.id);
      return old !== undefined && (old.left === clip || old.right === clip) && op.length > longest;
    }
    return false;
  });
  if (at < 0) return null;
  const ops = transaction.ops.slice();
  ops[at] = { ...ops[at], length: longest } as Change;
  return { ...transaction, ops };
}

/**
 * The edits that empty the frames `from`–`to` of the video and audio tracks that are not locked,
 * leaving the rest where it is (a lift of a range): clips inside are lifted, those across an end
 * are trimmed back to it, and one across both is split at the end and its first part trimmed to
 * the start. Each edit names clips as they are before it: a split keeps its id on the first part.
 */
export function liftRange(timeline: Timeline, from: number, to: number): Edit[] {
  return timeline.tracks.flatMap(track => track.kind === 'subtitle' || track.locked ? [] : clearing(timeline.id, track.clips, [[from, to]], track.id));
}

export function sourceMark(action: Extract<EditAction, { kind: 'mark' }>, source: NonNullable<EditContext['source']>): Op | null {
  const { media } = source;
  const op: Extract<Op, { op: 'set_media' }> = { op: 'set_media', id: media.id };
  if (action.edge === 'clear') { op.mark_in = null; op.mark_out = null; }
  else {
    const time = sourceTime(source.frame + (action.edge === 'out' ? 1 : 0), source.rate, media.facts.duration.scale);
    time.ticks = Math.min(time.ticks, media.facts.duration.ticks);
    if (action.edge === 'in') { op.mark_in = time; if (media.mark_out && compare(time, media.mark_out) >= 0n) op.mark_out = null; }
    else { op.mark_out = time; if (media.mark_in && compare(time, media.mark_in) <= 0n) op.mark_in = null; }
  }
  // A mark set where it is already is no change; the engine refuses a step that changes nothing.
  const same = (a: Time | null | undefined, b: Time | null) => (a ?? null) === null ? b === null : b !== null && compare(a!, b) === 0n;
  if (op.mark_in !== undefined && same(op.mark_in, media.mark_in)) delete op.mark_in;
  if (op.mark_out !== undefined && same(op.mark_out, media.mark_out)) delete op.mark_out;
  return op.mark_in === undefined && op.mark_out === undefined ? null : op;
}

export function editCommand(action: EditAction | null, context: EditContext): EditResult | null {
  if (!action) return null;
  const { timeline, source, revision, linked, marks, frame, targets } = context;
  const transaction = (ops: Change[]): EditResult | null => ops.length ? { kind: 'transaction', transaction: { revision, ops } } : null;
  if (action.kind === 'history' || action.kind === 'tool' || action.kind === 'zoom' || ['snap', 'linked', 'fit', 'cancel'].includes(action.kind)) return action as EditResult;
  if (action.kind === 'mark') {
    if (context.focus === 'source') {
      if (!source) return null;
      const op = sourceMark(action, source);
      return op ? transaction([op]) : null;
    }
    if (!timeline) return null;
    const next = { ...marks };
    if (action.edge === 'clear') { next.in = null; next.out = null; }
    else if (action.edge === 'in') { next.in = frame; if (next.out !== null && next.out <= frame) next.out = null; }
    else { next.out = frame + 1; if (next.in !== null && next.in >= next.out) next.in = null; }
    return { kind: 'marks', marks: next };
  }
  if (!timeline) return null;
  const locations = clipLocations(timeline);
  // The selected clips, with those linked to them, that an edit may change: not those on locked
  // tracks, which stay as they are while the rest of their group changes (Reference Manual 20,
  // pp. 762, 769). The engine refuses an edit that names one (`locked`), and basic operations would
  // change them all the same, so none is named.
  const { movable: selected, lockedPartners } = movableClips(timeline, context.selected, linked);
  if (action.kind === 'gain') {
    const clips = selected.filter(id => locations.get(id)!.track.kind === 'audio');
    return clips.length ? transaction([{ edit: 'nudge_clip_gain', timeline: timeline.id, clips, delta_db: action.delta, linked: false }]) : null;
  }
  const chosenTracks = [...new Set(selected.map(id => locations.get(id)!.track.id))];
  // Clips chosen, all of them on locked tracks: an edit of the selected clips does nothing, and says why.
  const bySelection = ['delete', 'blade', 'speed', 'retime', 'enabled', 'link'].includes(action.kind) || (action.kind === 'transition' && !context.cut);
  if (bySelection && selected.length === 0 && lockedPartners.length > 0) return { kind: 'refused', reason: 'locked' };
  const activeTracks = Object.values(targets).filter((id): id is string => typeof id === 'string');
  if (action.kind === 'quick') {
    // One transition of the length and alignment that DaVinci Resolve gives a standard one, on each
    // video track where clips meet at that edit point; one there already becomes of this kind.
    const point = nearestEditPoint(timeline, frame);
    if (!point) return null;
    return transaction(point.meetings.flatMap(meeting => effectTransaction(timeline, revision, action.transition,
      { kind: 'cut', track: meeting.track, left: meeting.left, right: meeting.right, cut: point.at, align: 'center', existing: meeting.existing }, '').ops)) ?? { kind: 'none' };
  }
  if (action.kind === 'place') {
    if (!source) return null;
    const edit = context.cut && action.edit === 'insert' ? 'smart_insert' : action.edit;
    const whole: Material = { kind: 'media', media: source.media.id };
    if (edit === 'source_overwrite') return transaction([sourceOverwrite(timeline, source.media, marks, frame)]);
    if (edit === 'append') return transaction([{ edit: 'append', timeline: timeline.id, source: whole, ...targets }]);
    // Smart Insert goes in at the edit point nearest the playhead, which the page shows; it is sent
    // as that point, and the engine, which finds the nearest one again, keeps it.
    if (edit === 'smart_insert') return transaction([{ edit, timeline: timeline.id, source: whole, at: nearestCut(timeline, frame), ...targets }]);
    // With timeline In and Out points, Ripple Overwrite puts the source in place of what lies between
    // them, the rest moving by the difference (Reference Manual 20, pp. 561, 842): the range is taken
    // out and the source inserted at the In, in one transaction. Without, the clip at the playhead.
    // Clips chosen do not change this, as they do for the keys of deleting (p. 760): the manual
    // describes this edit by the range alone.
    if (edit === 'ripple_overwrite' && marks.in !== null && marks.out !== null && marks.out > marks.in) {
      return transaction([
        { edit: 'ripple_delete_range', timeline: timeline.id, from: marks.in, to: marks.out },
        { edit: 'insert', timeline: timeline.id, source: whole, at: marks.in, ...targets },
      ]);
    }
    if (edit === 'ripple_overwrite') return transaction([{ edit, timeline: timeline.id, source: whole, at: frame, ...targets }]);
    // Place On Top on the Cut page, without timeline In or Out points: a playhead within five frames
    // of an edit point puts the source at that edit point, the one Smart Insert marks (Reference
    // Manual 20, p. 563); else at the playhead.
    const near = context.cut && edit === 'place_on_top' && marks.in === null && marks.out === null ? nearestCut(timeline, frame) : frame;
    const placed = threePoint(timeline, source, marks, Math.abs(near - frame) <= PLACE_ON_TOP_FRAMES ? near : frame, edit === 'replace');
    const command: Edit = edit === 'place_on_top' ? { edit, timeline: timeline.id, source: placed.material, at: placed.at }
      : { edit, timeline: timeline.id, source: placed.material, at: placed.at, ...targets };
    return transaction([command]);
  }
  if (action.kind === 'delete') {
    if (!selected.length && marks.in !== null && marks.out !== null && marks.out > marks.in) {
      // With timeline In and Out points and no clip chosen, the keys of deleting take the range on
      // the tracks that are not locked: Delete closes it, Backspace leaves it empty (Reference
      // Manual 20, p. 765). Clips chosen by hand come first: "manual selections almost always take
      // precedence over automatic selections you define using the In and Out points" (p. 760).
      return action.ripple ? transaction([{ edit: 'ripple_delete_range', timeline: timeline.id, from: marks.in, to: marks.out }])
        : transaction(liftRange(timeline, marks.in, marks.out));
    }
    if (!selected.length) return null;
    // On the Cut page, a clip of Track 1 deleted leaves no gap: "the Timeline will ripple to close
    // the gap automatically" (Reference Manual 20, p. 588). The others go as on the Edit page.
    const primary = context.cut && !action.ripple ? primaryTrack(timeline) : null;
    const first = primary ? selected.filter(id => primary.clips.has(id)) : [];
    if (first.length > 0) {
      const rest = selected.filter(id => !first.includes(id));
      return transaction([
        ...(rest.length > 0 ? [{ edit: 'lift' as const, timeline: timeline.id, clips: rest, linked: false, ...(timeline.track_groups?.length ? { grouped: true } : {}) }] : []),
        { edit: 'ripple_delete', timeline: timeline.id, clips: first, linked, ...(timeline.track_groups?.length ? { grouped: true } : {}) },
      ]);
    }
    return transaction([{ edit: action.ripple ? 'ripple_delete' : 'lift', timeline: timeline.id, clips: selected, linked, ...(timeline.track_groups?.length ? { grouped: true } : {}) }]);
  }
  if (action.kind === 'blade') {
    const subtitle = context.cue ? timeline.tracks.find(track => track.kind === 'subtitle' && track.cues.some(cue => cue.id === context.cue)) : undefined;
    if (subtitle?.locked) return { kind: 'refused', reason: 'locked' };
    const chosen = [...new Set([...chosenTracks, ...(subtitle ? [subtitle.id] : [])])];
    const tracks = chosen.length ? chosen : activeTracks;
    return tracks.length ? transaction([{ edit: 'blade', timeline: timeline.id, at: frame, tracks, linked, ...(timeline.track_groups?.length ? { grouped: true } : {}) }]) : null;
  }
  if (action.kind === 'cut') {
    // The edit points are kept for the timeline: a key held down does not gather and order them at each repeat.
    const next = action.direction < 0 ? editPointBefore(timeline, frame) ?? 0 : editPointAfter(timeline, frame) ?? duration(timeline);
    return { kind: 'seek', monitor: 'timeline', frame: Math.max(0, Math.min(duration(timeline), next)) };
  }
  if (action.kind === 'speed') return selected.length ? { kind: 'speed', clips: selected } : null;
  if (action.kind === 'retime') return selected.length ? { kind: 'retime', clips: selected } : null;
  if (action.kind === 'enabled') {
    const enabled = selected.every(id => !locations.get(id)!.clip.enabled);
    return transaction(selected.map(id => ({ op: 'set_clip', timeline: timeline.id, id, enabled })));
  }
  if (action.kind === 'lock') {
    const ofKind = timeline.tracks.filter(track => track.kind === action.tracks);
    const tracks = action.number === null ? ofKind : ofKind.slice(action.number - 1, action.number);
    const locked = !tracks.every(track => track.locked);
    return transaction(tracks.map(track => ({ op: 'set_track', timeline: timeline.id, id: track.id, locked })));
  }
  if (action.kind === 'link') {
    // Clips chosen that are one group already are unlinked; else they are linked into a new one.
    const chosen = selected.map(id => locations.get(id)!.clip);
    const groups = new Set(chosen.map(clip => clip.link));
    if (groups.size === 1 && !groups.has(null)) return transaction(chosen.map(clip => ({ op: 'set_clip', timeline: timeline.id, id: clip.id, link: null })));
    // The first names the new group, and the others join it (an empty link would make a group for each).
    return chosen.length >= 2 ? transaction(chosen.map(clip => ({ op: 'set_clip', timeline: timeline.id, id: clip.id, link: '$link' }))) : null;
  }
  if (action.kind === 'transition' || action.kind === 'audio-transition') {
    const audioOnly = action.kind === 'audio-transition';
    if (context.cut && !audioOnly) return editCommand({ kind: 'quick', transition: 'dissolve' }, context);
    const edits: Edit[] = [];
    // Whether two clips meet where the key looks: if all of them have a transition already, there
    // is nothing to do; if none do, the page says so, rather than do nothing without a word.
    let met = false;
    for (const track of timeline.tracks) if (track.kind !== 'subtitle') for (let i = 1; i < track.clips.length; i++) {
      if (audioOnly && (track.kind !== 'audio' || track.locked)) continue;
      const left = track.clips[i - 1];
      const right = track.clips[i];
      if (left.start + left.length !== right.start) continue;
      if ((audioOnly ? context.selected.length : selected.length) ? !selected.includes(left.id) && !selected.includes(right.id) : right.start !== frame || !activeTracks.includes(track.id)) continue;
      met = true;
      if (track.transitions.some(t => t.left === left.id && t.right === right.id)) continue;
      edits.push({ edit: 'add_transition', timeline: timeline.id, left: left.id, right: right.id, kind: track.kind === 'audio' ? 'crossfade' : 'dissolve', length: Math.max(1, Math.round(timeline.rate.num / timeline.rate.den)), align: 'center', ...(audioOnly ? { linked: false } : {}) });
    }
    if (edits.length) return transaction(edits);
    return met ? { kind: 'none' } : { kind: 'refused', reason: selected.length ? 'no_edit_chosen' : 'no_edit_at_playhead' };
  }
  return null;
}

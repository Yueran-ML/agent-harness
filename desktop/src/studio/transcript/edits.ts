/**
 * The operations and edits that the Transcription window sends as one step of the project (spec of 2026-11-28 §17.6; Reference
 * Manual 20, pp. 857–861): the source monitor's marks set by words chosen, a marker of the timeline at words, the range of media put on
 * a timeline by Insert, Append and Place on Top as the pages put a source today, words pasted, a subclip kept and named, and the
 * speakers of the project.
 */
import type { Media, Op, Rate, Time, Timeline } from '../engine';
import type { Edit, Material } from '../timeline/commands';
import { markerOps, taken } from '../timeline/markers';
import { framesOfUs, mediaMarks, type SpeakerOf } from './model';

/** The operation that sets media's marks. */
export type SetMedia = Extract<Op, { op: 'set_media' }>;

const sameTime = (a: Time | null, b: Time | null): boolean =>
  a === null || b === null ? a === b : BigInt(a.ticks) * BigInt(b.scale) === BigInt(b.ticks) * BigInt(a.scale);

/**
 * The marks of media set to `marks` (null for none), or null where they are so already: the engine refuses a step that changes
 * nothing, as the keys I and O know (`editCommand`).
 */
export function marksOp(media: Media, marks: { mark_in: Time | null; mark_out: Time | null }): SetMedia | null {
  const op: SetMedia = { op: 'set_media', id: media.id };
  if (!sameTime(media.mark_in, marks.mark_in)) op.mark_in = marks.mark_in;
  if (!sameTime(media.mark_out, marks.mark_out)) op.mark_out = marks.mark_out;
  return op.mark_in === undefined && op.mark_out === undefined ? null : op;
}

/** A part of media put on a timeline: its times, `to` not in it, as a placement's source takes them (PROTOCOL.md, "Edits"). */
export interface Piece { media: string; from: Time; to: Time }

/** The piece of media between two of its times (microseconds), on whole frames of it: from the frame it begins in to the one after it ends. */
export function pieceOf(media: Media, fromUs: number, toUs: number, rate: Rate): Piece {
  const marks = mediaMarks(media, framesOfUs(fromUs, toUs, rate), rate);
  return { media: media.id, from: marks.mark_in, to: marks.mark_out };
}

/** How many frames of a timeline at `rate` a piece of media lasts, one at least. */
export function pieceFrames(piece: Piece, rate: Rate): number {
  if (!(piece.from.scale > 0) || !(rate.den > 0)) return 1;
  const seconds = (piece.to.ticks - piece.from.ticks) / piece.from.scale;
  return Math.max(1, Math.round((seconds * rate.num) / rate.den));
}

/** The edits that put the source of the transcript on a timeline (pp. 851, 859). */
export type Placement = 'insert' | 'append' | 'place_on_top';

/**
 * The edits that put pieces of media on a timeline, in their order, as the source monitor's edits put a source today (`editCommand`):
 * Insert at `at`, each piece inserted there in turn from the last, so that they follow each other; Append after the latest clip,
 * one after another; Place on Top from `at` on, each where the one before ends, on the first free track above. A source with no
 * pieces given is the media whole (or as far as its marks go, as the engine takes them).
 */
export function placementEdits(kind: Placement, timeline: Timeline, media: string, pieces: readonly Piece[], at: number): Edit[] {
  if (pieces.length === 0) {
    const whole: Material = { kind: 'media', media };
    if (kind === 'append') return [{ edit: 'append', timeline: timeline.id, source: whole }];
    return [kind === 'insert' ? { edit: 'insert', timeline: timeline.id, source: whole, at } : { edit: 'place_on_top', timeline: timeline.id, source: whole, at }];
  }
  const sourceOf = (piece: Piece): Material => ({ kind: 'media', media: piece.media, from: piece.from, to: piece.to });
  if (kind === 'append') return pieces.map((piece): Edit => ({ edit: 'append', timeline: timeline.id, source: sourceOf(piece) }));
  if (kind === 'insert') return [...pieces].reverse().map((piece): Edit => ({ edit: 'insert', timeline: timeline.id, source: sourceOf(piece), at }));
  const edits: Edit[] = [];
  let place = at;
  for (const piece of pieces) {
    const length = pieceFrames(piece, timeline.rate);
    edits.push({ edit: 'place_on_top', timeline: timeline.id, source: { kind: 'media', media: piece.media, from: piece.from, to: piece.to, length }, at: place });
    place += length;
  }
  return edits;
}

/** Words cut or copied in timeline mode, pasted at `at` (p. 860): the page's insert of their media's range, in their order. */
export function pasteEdits(timeline: Timeline, pieces: readonly Piece[], at: number): Edit[] {
  return [...pieces].reverse().map((piece): Edit => ({
    edit: 'insert', timeline: timeline.id, source: { kind: 'media', media: piece.media, from: piece.from, to: piece.to }, at,
  }));
}

/**
 * A marker of the timeline at `at` (Marker, p. 851): lasting `length` frames for a range of words, a point for one; null where one
 * is there already, as the engine keeps one marker at a place.
 */
export function markerOp(timeline: Timeline, at: number, length: number): Op | null {
  if (taken(timeline, null, at)) return null;
  return markerOps.add(timeline.id, null, { id: '', at, length: Math.max(0, length) });
}

/**
 * The cuts that `scene.add_to_pool` is asked for a subclip of the frames `from` to before `to` of media of `count` frames: the shots
 * run from frame 0 to each cut and on to the end (spec §13.1), and a cut at frame 0 or at or past the end is refused (`out_of_range`
 * `cuts`), so a subclip that begins at the first frame, or ends at the last, has no cut there.
 */
export function subclipCuts(span: { from: number; to: number }, count: number): number[] {
  return [span.from, span.to].filter((cut, at, all) => cut > 0 && cut < count && all.indexOf(cut) === at);
}

/**
 * Of the media that `scene.add_to_pool` made of a subclip's cuts (a media of each shot, in the order of the shots, the first from
 * frame 0), the one that is the subclip, and the others, which are the shots before and after it: the second where a cut was asked at
 * its first frame (`cutBefore`), else the first; where the engine made one alone, that one.
 */
export function subclipOf(added: readonly string[], cutBefore: boolean): { kept: string | null; others: string[] } {
  if (added.length <= 1) return { kept: added[0] ?? null, others: [] };
  const at = cutBefore ? 1 : 0;
  return { kept: added[at] ?? null, others: added.filter((_, place) => place !== at) };
}

/** The step that keeps the subclip alone of what was made, named as it was asked: the other shots taken away, its name set. */
export function subclipOps(kept: string, others: readonly string[], name: string): Op[] {
  const named = name.trim();
  const ops: Op[] = others.map((id): Op => ({ op: 'remove_media', id }));
  if (named !== '') ops.push({ op: 'set_media', id: kept, name: named });
  return ops;
}

/** The operation that sets what the project holds of the AI features (`set_project_ai`, spec §4.1): here its speakers and Speaker Detection. */
export type SetProjectAi = Extract<Op, { op: 'set_project_ai' }>;
/** The operation that names a speaker (`set_speaker`, spec §4.1). */
export type SetSpeaker = Extract<Op, { op: 'set_speaker' }>;

/** A speaker as the project writes it: its name only where it has one. */
const writtenSpeaker = ({ id, name }: SpeakerOf): SpeakerOf => (name === undefined || name === '' ? { id } : { id, name });

/** The speakers of the project with one more, at their end (a new speaker of Assign To, p. 855; spec §12.3, a step of its own). */
export function addSpeakerOp(speakers: readonly SpeakerOf[], speaker: SpeakerOf): SetProjectAi {
  return { op: 'set_project_ai', speakers: [...speakers.map(writtenSpeaker), writtenSpeaker(speaker)] };
}

/** Speaker Detection turned on or off for the project (p. 853). */
export function speakerDetectionOp(on: boolean): SetProjectAi {
  return { op: 'set_project_ai', speaker_detection: on };
}

/** A speaker named (a double click on its name, p. 854); an empty name shows it by its place again. */
export function renameSpeakerOp(id: string, name: string): SetSpeaker {
  return { op: 'set_speaker', id, name: name.trim() };
}

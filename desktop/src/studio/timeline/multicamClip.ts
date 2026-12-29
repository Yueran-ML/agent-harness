import { createContext } from 'react';
import type { Key } from '../../app/keys';
import type { MulticamClipText } from '../../messages/multicamClip';
import type { MenuItem } from '../color/ColorMenu';
import type { Clip, ClipTrack, Media, Monitor, Rate, Timeline } from '../engine';
import { clipCourse, floorDiv } from '../retime';
import { rateOf } from '../timecode';
import type { AngleWhich, Edit } from './commands';
import type { NestedSource, TimelineNames } from './nested';
import { clipLocations } from './selection';

/**
 * A multicam clip on the timeline (Reference Manual 20, pp. 894–899): a clip cut from a track of a
 * timeline that is a multicam clip, the track of one of its angles. It is drawn with a badge before
 * its name and the name of the angle it shows; its right-click menu switches the angle of its
 * picture, its sound or both, flattens it, opens the multicam clip on the timeline, and matches its
 * frame; 1 to 9 cut it at the playhead and switch to that angle from there, and Alt with 1 to 9
 * switch the angle of the clip at the playhead without a cut (Multicam Cut and Multicam Switch,
 * p. 898); F matches the frame of the clip at the playhead (p. 885). The edits are the engine's
 * (`switch_angle`, `cut_angle`, `flatten_multicam`).
 */

/** What a page lets a multicam clip of its timeline do beyond its edits. Without it, a timeline shows the badge and the angle and does no more. */
export interface MulticamActions {
  /** Show a timeline on the page: Open in Timeline of a multicam clip (p. 895), as the button of the media pool does. */
  openTimeline?: (timeline: string) => void;
  /**
   * Load the source viewer with what a clip of `timeline` shows at `frame` (its first or last frame where the frame is
   * outside it), at that frame: Match Frame (pp. 885, 899). False where it shows no media there.
   */
  matchFrame?: (timeline: Timeline, clip: Clip, frame: number) => boolean;
  /** What a cut or a switch by the keys changes: the mode of the Multicam Viewer where a page has one (pp. 896–898); both where not said. */
  which?: AngleWhich;
}
export const MulticamClipActions = createContext<MulticamActions | null>(null);

/** The angle that a clip of a multicam clip shows: its place in the table from 0 (-1 where no angle names the track), its name, and how many angles there are. */
export interface ShownAngle { index: number; name: string; count: number }

/**
 * The angle that a clip shows, where it is cut from a track of a multicam clip: the angle whose
 * picture or sound is that track, by its name, else by the name of the track. Null for a clip that
 * is not of a multicam clip.
 */
export function clipAngle(clip: Clip, names: TimelineNames): ShownAngle | null {
  if (clip.source.kind !== 'nested') return null;
  const container = names.get(clip.source.timeline);
  if (!container?.angles) return null;
  const track = clip.source.track;
  const index = container.angles.findIndex(angle => angle.video === track || angle.audio === track);
  const named = index >= 0 ? container.angles[index].name : '';
  return { index, name: named || (container.tracks.get(track) ?? track), count: container.angles.length };
}

/** Whether a clip is of a multicam clip that the names know. */
const isMulticam = (clip: Clip, names: TimelineNames): clip is Clip & { source: NestedSource } => clip.source.kind === 'nested' && names.get(clip.source.timeline)?.angles !== undefined;

/** Switch Multicam Clip Angle: clips of a multicam clip, and those linked to them, given angle `angle` of what `which` takes. */
export const switchAngle = (timeline: string, clips: string[], angle: number, which: AngleWhich): Edit => ({ edit: 'switch_angle', timeline, clips, angle, which, linked: true });
/** Multicam Cut: the clips, and those linked, cut at `at` and switched from there to angle `angle` of what `which` takes. */
export const cutAngle = (timeline: string, clips: string[], at: number, angle: number, which: AngleWhich): Edit => ({ edit: 'cut_angle', timeline, clips, at, angle, which, linked: true });
/** Flatten Multicam Clip: the clips, and those linked, replaced by the clips of media that their angles show. */
export const flattenMulticam = (timeline: string, clips: string[]): Edit => ({ edit: 'flatten_multicam', timeline, clips, linked: true });

/**
 * The clips of a multicam clip that a right-click on `clip` acts on: the chosen clips of a multicam
 * clip, where `clip` is one of them; else `clip` alone. A clip on a locked track is not named, as
 * the engine refuses one named.
 */
export function menuClips(timeline: Timeline, clip: string, selected: readonly string[], names: TimelineNames): string[] {
  const locations = clipLocations(timeline);
  const ids = selected.includes(clip) ? selected : [clip];
  return ids.filter(id => {
    const found = locations.get(id);
    return found !== undefined && !found.track.locked && isMulticam(found.clip, names);
  });
}

/**
 * The angles that the picture and the sound of a clip of a multicam clip show: its own, and that of
 * a clip linked to it on a track of the other kind that is cut from the same multicam clip. Null
 * for a kind that it has not.
 */
export function linkedAngles(timeline: Timeline, clip: string, names: TimelineNames): { video: number | null; audio: number | null } {
  const found = clipLocations(timeline).get(clip);
  const angles = { video: null as number | null, audio: null as number | null };
  if (!found || found.clip.source.kind !== 'nested') return angles;
  const container = found.clip.source.timeline;
  angles[found.track.kind] = clipAngle(found.clip, names)?.index ?? null;
  const link = found.clip.link;
  if (link === null) return angles;
  for (const track of timeline.tracks) {
    if (track.kind === 'subtitle' || track.kind === found.track.kind || angles[track.kind] !== null) continue;
    const partner = track.clips.find(each => each.link === link && each.source.kind === 'nested' && each.source.timeline === container);
    if (partner) angles[track.kind] = clipAngle(partner, names)?.index ?? null;
  }
  return angles;
}

/**
 * The clip at `frame` that a key acts on, as DaVinci Resolve finds it (Reference Manual 20, p. 885):
 * a clip chosen that the playhead is on, one of picture first; else the clip of the highest track
 * of picture there, else of the first audio track. Only clips that `accept` takes, and none on a
 * locked track where `unlocked` is asked.
 */
export function clipAtPlayhead(timeline: Timeline, frame: number, selected: readonly string[], accept: (clip: Clip) => boolean, unlocked = false): { clip: Clip; track: ClipTrack } | null {
  const on = (clip: Clip) => clip.start <= frame && frame < clip.start + clip.length && accept(clip);
  const locations = clipLocations(timeline);
  const chosen = selected.map(id => locations.get(id)).filter(found => found !== undefined && on(found.clip) && !(unlocked && found.track.locked));
  const picked = chosen.find(found => found!.track.kind === 'video') ?? chosen[0];
  if (picked) return { clip: picked.clip, track: picked.track };
  const tracks = timeline.tracks.filter((track): track is ClipTrack => track.kind !== 'subtitle' && !(unlocked && track.locked));
  const ordered = [...tracks.filter(track => track.kind === 'video').reverse(), ...tracks.filter(track => track.kind === 'audio')];
  for (const track of ordered) {
    const clip = track.clips.find(on);
    if (clip) return { clip, track };
  }
  return null;
}

/** What a key asks of a multicam clip: a cut and a switch, or a switch, to angle `angle` (from 0); or Match Frame. */
export type MulticamKey = { kind: 'cut' | 'switch'; angle: number } | { kind: 'match' };

/**
 * The keys of a multicam clip on the Edit and Cut pages, as DaVinci Resolve has them (Reference
 * Manual 20, pp. 885, 898): 1 to 9 are Multicam Cut, Alt with 1 to 9 Multicam Switch, F Match Frame.
 * A digit is known by where it lies, as Alt types another sign on many layouts; those of the number
 * pad count too. Ctrl, Shift and Cmd with them are other keys (Alt+Shift with a digit locks a track).
 */
export function multicamKey(key: Key): MulticamKey | null {
  if (key.composing || key.repeat || key.ctrl || key.meta || key.shift) return null;
  const digit = /^(?:Digit|Numpad)([1-9])$/.exec(key.code ?? '')?.[1] ?? (/^[1-9]$/.test(key.key) ? key.key : null);
  if (digit !== null) return { kind: key.alt ? 'switch' : 'cut', angle: Number(digit) - 1 };
  if (!key.alt && (key.code === 'KeyF' || key.key.toLowerCase() === 'f')) return { kind: 'match' };
  return null;
}

/**
 * The edit of Multicam Cut or Multicam Switch at the playhead: on the multicam clip there that a
 * key acts on (`clipAtPlayhead`), to an angle that it has. Null where there is none, or where the
 * multicam clip has fewer angles.
 */
function canChangeAngle(timeline: Timeline, clip: string, names: TimelineNames, index: number, which: AngleWhich): boolean {
  const source = clipLocations(timeline).get(clip)?.clip.source;
  if (source?.kind !== 'nested') return false;
  const angle = names.get(source.timeline)?.angles?.[index];
  if (!angle) return false;
  const shown = linkedAngles(timeline, clip, names);
  return (['video', 'audio'] as const).some(kind => (which === 'both' || which === kind)
    && shown[kind] !== null && shown[kind] !== index && angle[kind] != null);
}

export function multicamKeyEdit(action: { kind: 'cut' | 'switch'; angle: number }, timeline: Timeline, frame: number, selected: readonly string[], names: TimelineNames, which: AngleWhich): Edit | null {
  const found = clipAtPlayhead(timeline, frame, selected, clip => isMulticam(clip, names), true);
  if (!found || found.clip.source.kind !== 'nested') return null;
  if (!canChangeAngle(timeline, found.clip.id, names, action.angle, which)) return null;
  return action.kind === 'cut' ? cutAngle(timeline.id, [found.clip.id], frame, action.angle, which) : switchAngle(timeline.id, [found.clip.id], action.angle, which);
}

/** What a page tells the keys of a multicam clip, and how an edit of them is sent. */
export interface MulticamKeyContext {
  timeline: Timeline | null; frame: number; selected: readonly string[]; names: TimelineNames; focus: Monitor;
  actions: MulticamActions | null; send: (edit: Edit) => void;
}

/**
 * A key of a multicam clip done: true where it was one and something was done. Only on a page that
 * lets a multicam clip do more (`MulticamActions`); F only while the timeline viewer has the keys,
 * as the source viewer's F matches the other way.
 */
export function multicamKeyDown(key: Key, context: MulticamKeyContext): boolean {
  const { actions, timeline } = context;
  if (!actions || !timeline) return false;
  const action = multicamKey(key);
  if (!action) return false;
  if (action.kind === 'match') {
    if (context.focus !== 'timeline' || !actions.matchFrame) return false;
    const found = clipAtPlayhead(timeline, context.frame, context.selected, clip => clip.source.kind === 'media' || clip.source.kind === 'nested');
    return found !== null && actions.matchFrame(timeline, found.clip, context.frame);
  }
  const edit = multicamKeyEdit(action, timeline, context.frame, context.selected, context.names, actions.which ?? 'both');
  if (!edit) {
    const found = clipAtPlayhead(timeline, context.frame, context.selected, clip => isMulticam(clip, context.names), true);
    if (!found) return false;
    const shown = linkedAngles(timeline, found.clip.id, context.names);
    const which = actions.which ?? 'both';
    return (['video', 'audio'] as const).some(kind => (which === 'both' || kind === which) && shown[kind] === action.angle);
  }
  context.send(edit);
  return true;
}

/** What a right-click on a clip of a multicam clip offers, and with what. */
export interface MulticamMenuContext {
  timeline: Timeline; clip: string; selected: readonly string[]; frame: number; names: TimelineNames;
  actions: MulticamActions; pending: boolean;
  text: (key: MulticamClipText) => string;
  /** The words of Open in Timeline, those of the media pool's button. */
  openText: string;
  send: (edit: Edit) => void;
}

const MODES: [AngleWhich, MulticamClipText][] = [['both', 'Video and Audio'], ['video', 'Video Only'], ['audio', 'Audio Only']];

/**
 * The items of a clip's right-click menu that a multicam clip adds (Reference Manual 20, pp. 895,
 * 899): Switch Multicam Clip Angle, a submenu of Video and Audio, Video Only and Audio Only, each a
 * submenu of the angles with the one shown checked; Flatten Multicam Clip; and, where the page lets
 * it, Open in Timeline and Match Frame. None for a clip that is not of a multicam clip.
 *
 * DaVinci Resolve's Flatten asks whether the grades are copied from the multicam clip or kept from
 * the angles; the engine keeps the settings of the clip, which is the first of the two, so there is
 * one item.
 */
export function multicamMenu(context: MulticamMenuContext): MenuItem[] {
  const { timeline, names, actions, text, send } = context;
  const found = clipLocations(timeline).get(context.clip);
  if (!found || !isMulticam(found.clip, names)) return [];
  const source = found.clip.source;
  const angles = names.get(source.timeline)?.angles ?? [];
  const clips = menuClips(timeline, context.clip, context.selected, names);
  const shown = linkedAngles(timeline, context.clip, names);
  const off = found.track.locked || context.pending || clips.length === 0;
  const checked = (which: AngleWhich, index: number) => (which === 'both' ? [shown.video, shown.audio].filter(each => each !== null).every(each => each === index)
    : shown[which] === index);
  const items: MenuItem[] = [
    { id: 'switch-multicam-angle', label: text('Switch Multicam Clip Angle'), disabled: off, items: MODES.map(([which, label]) => ({
      id: `switch-multicam-${which}`, label: text(label), items: angles.map((angle, index) => ({
        id: `switch-multicam-${which}-${index}`, label: angle.name, checked: checked(which, index),
      disabled: !clips.some(clip => canChangeAngle(timeline, clip, names, index, which)),
      run: () => send(switchAngle(timeline.id, clips, index, which)),
      })),
    })) },
    { id: 'flatten-multicam', label: text('Flatten Multicam Clip'), disabled: off, run: () => send(flattenMulticam(timeline.id, clips)) },
  ];
  const { openTimeline, matchFrame } = actions;
  if (openTimeline) items.push({ id: 'open-multicam-timeline', label: context.openText, run: () => openTimeline(source.timeline) });
  if (matchFrame) items.push({ id: 'match-frame', label: text('Match Frame'), keys: 'F', run: () => { matchFrame(timeline, found.clip, context.frame); } });
  return items;
}

// --- Match Frame (Reference Manual 20, pp. 885, 899).

/** What Match Frame loads in the source viewer: media, at a frame of it counted at the rate the source viewer counts it at. */
export interface Matched { media: string; frame: number }

/** The place in its source that frame `k` of a clip of a timeline at `rate` shows, in ticks of the scale of its source: along its speed, direction and speed points. */
function sourceTick(clip: Clip, k: number, rate: Rate): bigint | null {
  if (clip.source.kind !== 'media' && clip.source.kind !== 'nested') return null;
  const course = clipCourse(clip);
  return course ? course.tick(clip.source.in.ticks, k, rate, clip.source.in.scale) : null;
}

/** The frame at `rate` that a place of `ticks` of `scale` falls in, rounded down. */
const frameOfTick = (ticks: bigint, scale: number, rate: Rate): number => Number(floorDiv(ticks * BigInt(rate.num), BigInt(scale) * BigInt(rate.den)));

/**
 * What a clip of `timeline` shows at `frame` (its first frame where the frame is before it, its
 * last where after): the media and its frame, counted at the rate that the source viewer counts it
 * at (`rateOf`). A clip of a multicam clip goes through the track of its angle in the multicam
 * clip, to the clip of media there at the frame that it shows, and from that to its media: the
 * active angle, at the matching frame (p. 899). Null where it shows no media there: a title, a
 * solid colour, a gap of the angle, or media or a timeline that is not in the project.
 */
export function matchedSource(timelines: readonly Timeline[], media: readonly Media[], timeline: Timeline, clip: Clip, frame: number): Matched | null {
  const k = Math.min(Math.max(0, frame - clip.start), Math.max(0, clip.length - 1));
  const source = clip.source;
  if (source.kind === 'media') {
    const found = media.find(each => each.id === source.media);
    const tick = sourceTick(clip, k, timeline.rate);
    return found && tick !== null ? { media: found.id, frame: Math.max(0, frameOfTick(tick, source.in.scale, rateOf(found, timelines))) } : null;
  }
  if (source.kind !== 'nested') return null;
  const container = timelines.find(each => each.id === source.timeline);
  const tick = sourceTick(clip, k, timeline.rate);
  if (!container || tick === null) return null;
  const inner = Math.max(0, frameOfTick(tick, source.in.scale, container.rate));
  const track = container.tracks.find(each => each.id === source.track);
  if (!track || track.kind === 'subtitle') return null;
  const shown = track.clips.find(each => each.start <= inner && inner < each.start + each.length);
  return shown && shown.source.kind === 'media' ? matchedSource(timelines, media, container, shown, inner) : null;
}

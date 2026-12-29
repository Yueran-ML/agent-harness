import { createContext, useMemo } from 'react';
import type { Clip, ClipSource, MulticamAngle, Timeline } from '../engine';

/** A source that is a track of another timeline of the project (PROTOCOL.md, a stored `source` of the kind `nested`). */
export type NestedSource = Extract<ClipSource, { kind: 'nested' }>;

/**
 * What a timeline and its tracks are called, by their ids: all that a clip cut from one needs of it to be named; and, of a
 * multicam clip, its angles, which name the angle that such a clip shows.
 */
export interface TimelineNamed { name: string; disabled?: ReadonlySet<string>; sampleRate?: number; tracks: ReadonlyMap<string, string>; angles?: readonly MulticamAngle[] }
export type TimelineNames = ReadonlyMap<string, TimelineNamed>;

const NONE: TimelineNames = new Map();

/**
 * The names of the timelines of the project, for the clips that are cut from one. Empty outside a
 * studio. It is the same object until a timeline or a track is added, removed or renamed (see
 * `useTimelineNames`), so that no clip is drawn again for it as the project is edited.
 */
export const NestedTimelines = createContext<TimelineNames>(NONE);

/** What the names are made of, in the order of the project: each timeline's id and name, those of its tracks, and the angles of a multicam clip. */
type Named = [id: string, name: string, tracks: [id: string, name: string][], angles: MulticamAngle[] | null, sampleRate: number, disabled: string[]][];
const namedOf = (timelines: readonly Timeline[]): Named => timelines.map(each => [each.id, each.name, each.tracks.map(track => [track.id, track.name]), each.multicam?.angles ?? null, each.sample_rate, each.tracks.filter(track => !track.enabled).map(track => track.id)]);
const namesOf = (named: Named): TimelineNames => new Map(named.map(([id, name, tracks, angles, sampleRate, disabled]) => [id, { name, sampleRate, ...(disabled.length ? { disabled: new Set(disabled) } : {}), tracks: new Map(tracks), ...(angles ? { angles } : {}) }]));

/** The names of `timelines` and of their tracks. */
export const timelineNames = (timelines: readonly Timeline[]): TimelineNames => namesOf(namedOf(timelines));

/** The names of `timelines`, the same object for as long as the names are the same: the timelines themselves are new at each edit. */
export function useTimelineNames(timelines: readonly Timeline[]): TimelineNames {
  const key = JSON.stringify(namedOf(timelines));
  return useMemo(() => namesOf(JSON.parse(key) as Named), [key]);
}

/** Whether a clip is cut from a track of another timeline. */
export const isNested = (clip: Clip): clip is Clip & { source: NestedSource } => clip.source.kind === 'nested';

/**
 * What a clip that is cut from another timeline is called without a name of its own: the name of
 * that timeline, as the engine names it (`Clip::name_in`). Where the project has no such timeline
 * the engine has no name; here its id is shown, as the id of media that is not there is.
 */
export const nestedName = (source: NestedSource, names: TimelineNames): string => names.get(source.timeline)?.name ?? source.timeline;

/** Where a clip that is cut from another timeline is cut from, as the Inspector says it: "Timeline · Track", each by its id where it is not there. */
export function nestedPlace(source: NestedSource, names: TimelineNames): string {
  const timeline = names.get(source.timeline);
  return `${timeline?.name ?? source.timeline} · ${timeline?.tracks.get(source.track) ?? source.track}`;
}

import type { Clip, ClipTrack, Timeline } from '../engine';

export interface Selection { ids: string[]; anchor: string | null }
export const EMPTY_SELECTION: Selection = { ids: [], anchor: null };
export interface Located { clip: Clip; track: ClipTrack; index: number }
const located = new WeakMap<Timeline, ReadonlyMap<string, Located>>();
/**
 * Where each clip of a timeline is, by its id. A timeline from the engine is not changed in place
 * (an edit makes a new one), so this is worked out once for each, not at every pointer move.
 */
export function clipLocations(timeline: Timeline): ReadonlyMap<string, Located> {
  let locations = located.get(timeline);
  if (!locations) {
    const made = new Map<string, Located>();
    for (const track of timeline.tracks) if (track.kind !== 'subtitle') track.clips.forEach((clip, index) => made.set(clip.id, { clip, track, index }));
    located.set(timeline, made);
    locations = made;
  }
  return locations;
}

export function linkedClips(timeline: Timeline, ids: readonly string[], linked: boolean): string[] {
  const locations = clipLocations(timeline);
  const selected = [...new Set(ids)].filter(id => locations.has(id));
  if (!linked) return selected;
  const groups = new Set(selected.flatMap(id => locations.get(id)!.clip.link ?? []));
  if (groups.size === 0) return selected;
  // Whether a clip is among them already is asked of a set: a rubber band chooses thousands at once.
  const among = new Set(selected);
  for (const [id, { clip }] of locations) if (clip.link && groups.has(clip.link) && !among.has(id)) selected.push(id);
  return selected;
}

/**
 * The clips that a drag of `ids` moves, trims or slides, with those linked to them (`linked`), split
 * by their tracks: `movable` on tracks that are not locked, and `lockedPartners`, clips linked to
 * them on locked tracks. As in DaVinci Resolve, a clip on a locked track stays where it is and the
 * rest of its group moves (Reference Manual 20, pp. 762, 769): a move names the movable ones only,
 * and the engine leaves the others alone. A copy made with Alt is refused where a copy of a locked
 * partner would go on a locked track (`copy_locked`), so it is told of them apart.
 */
export function movableClips(timeline: Timeline, ids: readonly string[], linked: boolean): { movable: string[]; lockedPartners: string[] } {
  const locations = clipLocations(timeline);
  const movable: string[] = [];
  const lockedPartners: string[] = [];
  for (const id of linkedClips(timeline, ids, linked)) (locations.get(id)!.track.locked ? lockedPartners : movable).push(id);
  return { movable, lockedPartners };
}

/**
 * Track 1 of the Cut page, as DaVinci Resolve calls it: the first video track, which holds the
 * primary shots and ripples by itself (Reference Manual 20, pp. 509, 584–590); and its clips, with
 * the clips linked to them (their sound), which go with them. Null where there is no video track.
 */
export function primaryTrack(timeline: Timeline): { track: string; clips: ReadonlySet<string> } | null {
  const track = timeline.tracks.find(each => each.kind === 'video');
  if (!track || track.kind !== 'video') return null;
  const ids = new Set(track.clips.map(clip => clip.id));
  const groups = new Set(track.clips.flatMap(clip => clip.link ?? []));
  for (const [id, { clip }] of clipLocations(timeline)) if (clip.link && groups.has(clip.link)) ids.add(id);
  return { track: track.id, clips: ids };
}

export function selectClips(timeline: Timeline, before: Selection, id: string, options: { linked: boolean; toggle?: boolean; range?: boolean }): Selection {
  const locations = clipLocations(timeline);
  const clicked = locations.get(id);
  if (!clicked || clicked.track.locked) return before;
  const anchor = before.anchor ? locations.get(before.anchor) : undefined;
  let selected = [id];
  if (options.range && anchor?.track.id === clicked.track.id) {
    selected = clicked.track.clips.slice(Math.min(anchor.index, clicked.index), Math.max(anchor.index, clicked.index) + 1).map(clip => clip.id);
  }
  const group = linkedClips(timeline, selected, options.linked);
  const ids = options.toggle || (options.range && anchor && anchor.track.id !== clicked.track.id)
    ? !options.range && group.some(each => before.ids.includes(each)) ? before.ids.filter(each => !group.includes(each)) : [...new Set([...before.ids, ...group])]
    : group;
  return { ids, anchor: options.range ? before.anchor ?? id : id };
}

/** Direct active Editing groups only: membership is not transitively expanded. */
export function editingPeers(timeline: Timeline, track: string): string[] {
  if (timeline.audio?.groups_bypassed) return [];
  const contains = (group: NonNullable<Timeline['track_groups']>[number], id: string) => group.all_tracks
    ? timeline.tracks.some(row => row.id === id && row.kind === 'audio') : group.members.includes(id);
  const groups = timeline.track_groups?.filter(group => group.active !== false && (group.linked ?? ['editing']).includes('editing') && contains(group, track)) ?? [];
  return timeline.tracks.filter(row => row.id !== track && row.kind === 'audio' && !row.locked && groups.some(group => contains(group, row.id))).map(row => row.id);
}
/** Visual companions keep the explicit seeds separate, so a long bed is edited only over the seed's range. */
export function editingSelection(timeline: Timeline, ids: readonly string[]): string[] {
  const result = new Set(ids), locations = clipLocations(timeline);
  // A timeline without groups of tracks has no companions: nothing is asked of each clip chosen.
  if (!timeline.track_groups?.length || timeline.audio?.groups_bypassed) return [...result];
  // The peers of a track are the same for every clip of it: worked out once for each track.
  const peers = new Map<string, string[]>();
  for (const id of ids) {
    const source = locations.get(id); if (!source) continue;
    let tracks = peers.get(source.track.id);
    if (!tracks) { tracks = editingPeers(timeline, source.track.id); peers.set(source.track.id, tracks); }
    for (const track of tracks) {
      const row = timeline.tracks.find(row => row.id === track)!;
      if (row.kind !== 'subtitle') for (const clip of row.clips) if (clip.start < source.clip.start + source.clip.length && clip.start + clip.length > source.clip.start) result.add(clip.id);
    }
  }
  return [...result];
}

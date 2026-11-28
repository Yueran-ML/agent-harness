/**
 * The collections of the media pool (spec of the video AI round, §13.3; PROTOCOL.md, "Smart bins, sound classes and beats";
 * Reference Manual 20, pp. 414–416): the smart bins of the project and the automatic collections that its Automatic Smart Bins turn
 * on, one for each named person (`people:<id>`), each category of sound held (`sound:<category>`) and each label of sound held
 * (`sound_label:<label>`). The engine works out which media each holds (`smart_bins.members`); choosing one shows its media alone
 * in the pool.
 */
import type { Project } from '../engine';
import type { SmartBinsMembers } from '../videoAiEngine';
import type { SoundCategory } from '../videoAiModel';
import { isSoundCategory } from './sound';

/** The kinds of the automatic collections, as their ids begin. */
export type AutoKind = 'people' | 'sound' | 'sound_label';

/** An automatic collection of `smart_bins.members`: its id, its kind, the name the engine gives it, and its media. */
export interface AutoCollection { id: string; kind: AutoKind; name: string; category: SoundCategory | null; media: readonly string[] }

/** The kind of an automatic collection by its id, or none for an id of another form (a smart bin's). */
export function autoKindOf(id: string): AutoKind | null {
  if (id.startsWith('people:')) return 'people';
  if (id.startsWith('sound_label:')) return 'sound_label';
  return id.startsWith('sound:') ? 'sound' : null;
}

/** The category of sound of an automatic collection of `sound:<category>`, else none. */
export function categoryOf(id: string): SoundCategory | null {
  const category = id.startsWith('sound:') ? id.slice('sound:'.length) : null;
  return isSoundCategory(category) ? category : null;
}

/** Whether the pool has anything to ask the engine of its collections: smart bins, or an Automatic Smart Bin turned on. */
export function asksMembers(project: Project): boolean {
  const ai = project.ai;
  return (ai?.smart_bins?.length ?? 0) > 0 || ai?.auto_bins?.people === true || ai?.auto_bins?.sound === true;
}

/** The automatic collections that the engine told, each of a kind it is known by, in the order told, by kind. */
export function autoCollections(members: SmartBinsMembers | null): Record<AutoKind, AutoCollection[]> {
  const grouped: Record<AutoKind, AutoCollection[]> = { people: [], sound: [], sound_label: [] };
  const told = members !== null && Array.isArray(members.auto) ? members.auto : [];
  for (const each of told) {
    const kind = autoKindOf(each.id);
    if (kind === null || !Array.isArray(each.media)) continue;
    grouped[kind].push({ id: each.id, kind, name: typeof each.name === 'string' ? each.name : each.id, category: categoryOf(each.id), media: each.media });
  }
  return grouped;
}

/** The media of the collection `id` as the engine told them, or none where it told no such collection. */
export function membersOf(members: SmartBinsMembers | null, id: string): readonly string[] | null {
  if (members === null) return null;
  const bins = Array.isArray(members.bins) ? members.bins : [];
  const auto = Array.isArray(members.auto) ? members.auto : [];
  const bin = bins.find(each => each.id === id) ?? auto.find(each => each.id === id);
  return bin === undefined || !Array.isArray(bin.media) ? null : bin.media;
}

/** What names the media of a collection, to tell whether they changed: their ids in order. */
export function membersKey(media: readonly string[]): string {
  return media.join('\n');
}

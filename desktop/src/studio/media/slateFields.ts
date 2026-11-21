/**
 * The fields of media that a person writes in the media pool: its camera, angle, scene, shot and
 * take, the Shot & Scene group of DaVinci Resolve's Metadata Editor (Reference Manual 20, "Camera
 * #: The number assigned to a specific camera"). They are kept in the project as the `slate` of
 * media (PROTOCOL.md, "Media's `slate`") and set by `set_media_slate`: one operation for each
 * medium that changes, all in one transaction, which one undo takes back.
 */
import type { PoolText } from '../../messages/pool';
import type { Media, Op } from '../engine';

export const SLATE_FIELDS = ['camera', 'angle', 'scene', 'shot', 'take'] as const;
export type SlateField = typeof SLATE_FIELDS[number];

/** What each is called: the head of its column and the label of its field. */
export const SLATE_WORDS: Readonly<Record<SlateField, PoolText>> = { camera: 'Camera #', angle: 'Angle', scene: 'Scene', shot: 'Shot', take: 'Take' };

/** The most characters of a field, as the engine holds it to. */
export const LONGEST_SLATE_FIELD = 255;

/** What `field` of `media` says, or nothing where it is not set. */
export const slateOf = (media: Media, field: SlateField): string => media.slate?.[field] ?? '';

/** What is typed as it is kept: without the blanks at its ends, no longer than a field may be, and null where nothing is left. */
export function slateValue(typed: string): string | null {
  const text = [...typed.trim()].slice(0, LONGEST_SLATE_FIELD).join('').trim();
  return text === '' ? null : text;
}

/**
 * The transaction that sets `field` of each of `media` to what was typed: an operation for each
 * that has another value now, and none at all where every one has it already (the engine refuses
 * a step that changes nothing).
 */
export function slateOps(media: readonly Media[], field: SlateField, typed: string): Op[] {
  const value = slateValue(typed);
  return media.filter(each => (each.slate?.[field] ?? null) !== value).map(each => ({ op: 'set_media_slate', id: each.id, [field]: value }) as Op);
}

/**
 * The people of a project as the People Management window shows them (spec of the video AI round, §13.2; PROTOCOL.md, "People"):
 * what `people.list` answers, read as the window needs it, and the faces that are dragged and given to people. `people.list` tells,
 * beside the fields of the spec, each person's faces (`faces`) and the faces of nobody (`others`): a track of faces of a media by its
 * number, with the frame and the box of its best face, which is what `people.face` and `people.assign` are asked of it. An engine
 * that tells no faces leaves them empty, and the window then offers no face to drag.
 */
import type { PeopleListed, PersonAssigned, PersonListed, ShareRect } from '../videoAiEngine';

/** A face of the window: a track of faces of a media, the frame and the box of its best face, and whether it was tagged by hand. */
export interface ListedFace { media: string; track: number; frame: number; rect: ShareRect; manual: boolean }

/** The face that shows a person: its media, its source frame and its box in shares of the upright picture. */
export interface ShownFace { media: string; frame: number; rect: ShareRect }

/** A person of the project as the window shows them: names empty where none is given, the media they are seen in, and their faces. */
export interface ListedPerson {
  id: string;
  name: string;
  role: string;
  media: string[];
  tracks: number;
  sample: ShownFace | null;
  faces: ListedFace[];
}

/** The people of the project, the faces of nobody (Other People), and how many tracks those are. */
export interface Listed { people: ListedPerson[]; others: ListedFace[]; unassigned: number }

/** What `people.list` answers, as the engine tells it: a person may have no `sample`, and the faces are told beside the spec's fields. */
export type PeopleAnswered = Omit<PeopleListed, 'people' | 'others'> & {
  people: (Omit<PersonListed, 'sample' | 'faces'> & { sample?: PersonListed['sample']; faces?: unknown })[];
  others?: unknown;
};

/** Nothing listed: a project with no people and no faces. */
export const NO_ONE: Listed = { people: [], others: [], unassigned: 0 };

/** A box of four finite numbers, else none. */
function rectOf(value: unknown): ShareRect | null {
  if (!Array.isArray(value) || value.length !== 4 || !value.every(each => typeof each === 'number' && Number.isFinite(each))) return null;
  const [x, y, width, height] = value as number[];
  return [x, y, width, height];
}

/** A face as `people.list` tells one, else none. */
export function faceOf(value: unknown): ListedFace | null {
  if (value === null || typeof value !== 'object') return null;
  const told = value as { media?: unknown; track?: unknown; frame?: unknown; rect?: unknown; manual?: unknown };
  const rect = rectOf(told.rect);
  if (typeof told.media !== 'string' || typeof told.track !== 'number' || !Number.isInteger(told.track) || typeof told.frame !== 'number'
    || rect === null) return null;
  return { media: told.media, track: told.track, frame: told.frame, rect, manual: told.manual === true };
}

/** The faces of a list as `people.list` tells them: those that are faces, in their order. */
function facesOf(value: unknown): ListedFace[] {
  return Array.isArray(value) ? value.map(faceOf).filter((face): face is ListedFace => face !== null) : [];
}

/** The face that shows a person, as `people.list` tells it, else none. */
function sampleOf(value: unknown): ShownFace | null {
  if (value === null || typeof value !== 'object') return null;
  const told = value as { media?: unknown; frame?: unknown; rect?: unknown };
  const rect = rectOf(told.rect);
  return typeof told.media === 'string' && typeof told.frame === 'number' && rect !== null ? { media: told.media, frame: told.frame, rect } : null;
}

/** What `people.list` answered, as the window reads it: names and roles as text, lists as lists, a count as a whole number. */
export function listedOf(answer: PeopleAnswered | null | undefined): Listed {
  if (answer === null || answer === undefined || !Array.isArray(answer.people)) return NO_ONE;
  const people = answer.people.filter(each => typeof each?.id === 'string').map((each): ListedPerson => ({
    id: each.id,
    name: typeof each.name === 'string' ? each.name : '',
    role: typeof each.role === 'string' ? each.role : '',
    media: Array.isArray(each.media) ? each.media.filter((id): id is string => typeof id === 'string') : [],
    tracks: typeof each.tracks === 'number' && Number.isFinite(each.tracks) ? each.tracks : 0,
    sample: sampleOf(each.sample),
    faces: facesOf(each.faces),
  }));
  const others = facesOf(answer.others);
  const unassigned = typeof answer.unassigned === 'number' && Number.isFinite(answer.unassigned) ? answer.unassigned : others.length;
  return { people, others, unassigned };
}

/** What names a face among the others: its media and its track. */
export function faceKey(face: Pick<ListedFace, 'media' | 'track'>): string {
  return `${face.media}#${face.track}`;
}

/** The faces of a list that the keys name, in the order of the list. */
export function facesNamed(faces: readonly ListedFace[], keys: ReadonlySet<string>): ListedFace[] {
  return faces.filter(face => keys.has(faceKey(face)));
}

/** Faces by their media, as `people.assign` is asked them (one media a call): each media once, in the order of its first face. */
export function byMedia(faces: readonly Pick<ListedFace, 'media' | 'track'>[]): { media: string; tracks: number[] }[] {
  const groups = new Map<string, number[]>();
  for (const face of faces) {
    const tracks = groups.get(face.media);
    if (tracks === undefined) groups.set(face.media, [face.track]);
    else if (!tracks.includes(face.track)) tracks.push(face.track);
  }
  return [...groups].map(([media, tracks]) => ({ media, tracks }));
}

/** The kind of data of faces dragged in the window: the session they are of, and each face's media and track. */
export const FACES_DRAG = 'application/x-columbina-faces';

/** What a drag of faces carries. */
export function facesDragData(session: number, faces: readonly Pick<ListedFace, 'media' | 'track'>[]): string {
  return JSON.stringify({ session, faces: faces.map(face => ({ media: face.media, track: face.track })) });
}

/** The faces that a drag carries, of the session given; none of another session, or of a drag that is not of faces. */
export function draggedFaces(data: string, session: number): { media: string; track: number }[] {
  try {
    const told = JSON.parse(data) as { session?: unknown; faces?: unknown };
    if (told.session !== session || !Array.isArray(told.faces)) return [];
    return told.faces.filter((face): face is { media: string; track: number } => face !== null && typeof face === 'object'
      && typeof (face as { media?: unknown }).media === 'string' && Number.isInteger((face as { track?: unknown }).track));
  } catch {
    return [];
  }
}

/** Who faces are given to by the window: a person, nobody (Untag), or a new person of no name (New Person). */
export type FacesTo = { person: string } | { untag: true } | { new: true };

/** What `people.assign` is asked of whom faces are given to: an id, `null` for Untag, `{"new": {"name": ""}}` for New Person. */
export function assignee(to: FacesTo): PersonAssigned {
  if ('person' in to) return to.person;
  return 'untag' in to ? null : { new: { name: '' } };
}

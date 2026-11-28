/**
 * The names and roles that the People Management window gives people (spec of the video AI round, §13.2; Reference Manual 20,
 * p. 415: "You must assign a name if you want a keyword to appear for that individual in the People field"). A name is written to
 * the People of the media that the person is seen in (`Media.ai.people`, named people only, in the order of the project's people),
 * as Resolve writes the names as keywords once the window is closed; here each change is one step at once, with the media it
 * names:
 *
 * - A person who is named now is put among the People of each media they are seen in, after `set_person` (media names named
 *   people only).
 * - A person whose name is taken away leaves the People of every media that names them first (the engine refuses to leave a
 *   person that media names unnamed: `in_use`), then `set_person` gives them no name.
 * - A person named again keeps the People of media as they are.
 */
import type { Media, Op, Project } from '../engine';
import type { Person } from '../videoAiModel';

/** The most characters of a person's name and of their role (`people::Person`). */
export const LONGEST_NAME = 100;

/** What is typed as a name or a role: without the blanks at its ends, and no longer than one may be. */
export function cleanName(text: string): string {
  return [...text.trim()].slice(0, LONGEST_NAME).join('');
}

/** The people of the project, in its order. */
export function peopleOf(project: Project): readonly Person[] {
  return project.ai?.people ?? [];
}

/** A person of the project, by their id. */
export function personOf(project: Project, id: string): Person | undefined {
  return peopleOf(project).find(person => person.id === id);
}

/** Whether a person has a name. */
export const isNamed = (person: Person): boolean => (person.name ?? '') !== '';

/** The People of media, as it names them. */
const namedIn = (media: Media): readonly string[] => media.ai?.people ?? [];

/** Whether two lists of ids are the same, in the same order. */
function same(one: readonly string[], other: readonly string[]): boolean {
  return one.length === other.length && one.every((id, at) => id === other[at]);
}

/**
 * The People of media once the person `id` is named: those of the project, in its order, that it names now or that `id` is,
 * each named (the person `id` as named).
 */
function peopleWith(project: Project, media: Media, id: string): string[] {
  const named = new Set([...namedIn(media), id]);
  return peopleOf(project).filter(person => named.has(person.id) && (person.id === id || isNamed(person))).map(person => person.id);
}

/**
 * The operations that give the person `id` the name typed, as one step: `set_person {id, name}` and the People of the media that
 * the person is seen in (`seenIn`, as `people.list` tells them), in the order that the engine takes them. None where the name is
 * the one they have, or the project has no such person.
 */
export function nameOps(project: Project, id: string, typed: string, seenIn: readonly string[]): Op[] {
  const person = personOf(project, id);
  if (person === undefined) return [];
  const before = person.name ?? '';
  const name = cleanName(typed);
  if (name === before) return [];
  const set: Op = { op: 'set_person', id, name };
  if (before !== '' && name !== '') return [set];
  if (name !== '') {
    const seen = new Set(seenIn);
    const media = project.media.filter(each => seen.has(each.id)).flatMap((each): Op[] => {
      const people = peopleWith(project, each, id);
      return same(people, namedIn(each)) ? [] : [{ op: 'set_media_ai', id: each.id, people }];
    });
    return [set, ...media];
  }
  const media = project.media.filter(each => namedIn(each).includes(id))
    .map((each): Op => ({ op: 'set_media_ai', id: each.id, people: namedIn(each).filter(other => other !== id) }));
  return [...media, set];
}

/** The operation that gives the person `id` the role typed; none where it is the role they have, or the project has no such person. */
export function roleOps(project: Project, id: string, typed: string): Op[] {
  const person = personOf(project, id);
  if (person === undefined) return [];
  const role = cleanName(typed);
  return role === (person.role ?? '') ? [] : [{ op: 'set_person', id, role }];
}

/** The names of the people of the project that a list of ids names, in the order of the project; those of no name are left out. */
export function namesOf(project: Project, ids: readonly string[]): string[] {
  const named = new Set(ids);
  return peopleOf(project).filter(person => named.has(person.id) && isNamed(person)).map(person => person.name ?? '');
}

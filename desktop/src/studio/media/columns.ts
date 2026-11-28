/**
 * The columns of the media pool, in one table: what the List view shows of media, what a search
 * looks in, and what the pool is sorted by all come from it (Reference Manual 20, pp. 396–398 for
 * the columns, p. 396 for sorting by one, p. 402 for a search of All Fields or of one column).
 * They stand in the order of what is looked at most, since the pool is narrow and the List view
 * scrolls sideways to the others. How the proxy of media stands is said beside its name, and is
 * neither searched nor sorted by.
 *
 * A fact of media that the project gains later is one more row here, and is then shown, searched
 * and sorted with the rest. The fields that are written by hand (Camera #, Angle, Scene, Shot and
 * Take: `slateFields.ts`) stand after the Reel Name, as they do in DaVinci Resolve's list. After
 * them stand what the AI features hold of media (spec of the video AI round, §17.6): the People
 * seen in it, the named people of the project by their names (pp. 415–416), and the Audio Category
 * of its sound (p. 413), which a person may set by hand in its cell (`AiBadges.tsx`, `SoundCell`).
 */
import type { PoolText } from '../../messages/pool';
import type { Media, Rate } from '../engine';
import { fileName, framesOf, rateOf, rateText, timecode, timecodeText } from '../timecode';
import type { SoundCategory } from '../videoAiModel';
import { soundRank } from '../people/sound';
import type { SayPool } from './poolWords';
import { SLATE_FIELDS, SLATE_WORDS, slateOf, type SlateField } from './slateFields';

/** The kinds of media that the pool is filtered by: a picture that moves, sound alone, or a still. */
export type MediaKind = 'video' | 'audio' | 'still';
export const MEDIA_KINDS: readonly MediaKind[] = ['video', 'audio', 'still'];
export const kindOf = (media: Media): MediaKind => (media.facts.video?.still ? 'still' : media.facts.video ? 'video' : 'audio');

/** What a kind is called. */
export const KIND_WORDS: Readonly<Record<MediaKind, PoolText>> = { video: 'Video', audio: 'Audio', still: 'Still' };

/**
 * What the cells are said with: the words of the language, the timelines that say at what rate sound alone is counted, and the
 * names of the named people of the project by their ids, which the People column says (none given: it says nothing).
 */
export interface Said {
  text: SayPool;
  timelines: readonly { rate: Rate }[];
  people?: ReadonlyMap<string, string>;
}

export type ColumnId = 'name' | 'reel' | SlateField | 'people' | 'sound' | 'start' | 'duration' | 'type' | 'resolution' | 'fps' | 'bits' | 'codec'
  | 'channels' | 'file';

/** What each category of sound is called in the Audio Category column. */
export const SOUND_WORDS: Readonly<Record<SoundCategory, PoolText>> = {
  dialogue: 'Dialogue', effect: 'Effect', music: 'Music', silence: 'Silence', uncategorized: 'Uncategorized',
};

const NO_NAMES: ReadonlyMap<string, string> = new Map();

/** The names of the named people of a project by their ids, as the pool's `Said` holds them; none of no name. */
export function peopleNames(people: readonly { id: string; name?: string }[] | undefined): ReadonlyMap<string, string> {
  const named = (people ?? []).filter(person => (person.name ?? '') !== '');
  return named.length === 0 ? NO_NAMES : new Map(named.map((person): [string, string] => [person.id, person.name ?? '']));
}

/** The names of the people seen in media, in the order that it names them: those whose names the pool knows. */
function peopleIn(media: Media, said: Said): string {
  const names = said.people ?? NO_NAMES;
  return (media.ai?.people ?? []).flatMap((id): string[] => { const name = names.get(id); return name === undefined ? [] : [name]; }).join(', ');
}

/** What the Audio Category column says of media: the category of its sound, or nothing where it has no class. */
export function soundCell(media: Media, said: Said): string {
  const sound = media.ai?.sound;
  return sound === undefined ? '' : said.text(SOUND_WORDS[sound.category]);
}

export interface Column {
  id: ColumnId;
  head: PoolText;
  /** How wide it is in the List view, in pixels at the usual size of type; the first takes what is left as well. */
  width: number;
  /** What its cell says of media: what is shown, and what a search looks in. Nothing where the media has no such fact. */
  cell: (media: Media, said: Said) => string;
  /** What media is sorted by: a number, or words that are compared as they are read (`naturalKey`), of the words it is said with. */
  key: (media: Media, said: Said) => number | string;
}

/** The size of the picture as it is held upright. */
function upright(media: Media): [width: number, height: number] | null {
  const video = media.facts.video;
  if (!video) return null;
  return video.rotation === 90 || video.rotation === 270 ? [video.height, video.width] : [video.width, video.height];
}

const codecs = (media: Media): string => [media.facts.video?.codec, media.facts.audio?.codec].filter(Boolean).join(' / ');

/** The columns of what a person wrote of media: each says its field, and is sorted by it as it is read (`Scene 2` before `Scene 10`). */
const SLATE_COLUMNS: readonly Column[] = SLATE_FIELDS.map(field => ({
  id: field, head: SLATE_WORDS[field], width: 72, cell: (media: Media) => slateOf(media, field), key: (media: Media) => slateOf(media, field),
}));

export const COLUMNS: readonly Column[] = [
  { id: 'name', head: 'Clip Name', width: 200, cell: media => media.name, key: media => media.name },
  {
    id: 'duration', head: 'Duration', width: 92,
    cell: (media, said) => { const rate = rateOf(media, said.timelines); return timecode(framesOf(media.facts.duration, rate), rate); },
    key: media => (media.facts.duration.scale > 0 ? media.facts.duration.ticks / media.facts.duration.scale : 0),
  },
  {
    id: 'resolution', head: 'Resolution', width: 88,
    cell: media => { const size = upright(media); return size ? `${size[0]}×${size[1]}` : ''; },
    key: media => { const size = upright(media); return size ? size[0] * size[1] : 0; },
  },
  {
    id: 'fps', head: 'Frame Rate', width: 76,
    cell: media => (media.facts.video && !media.facts.video.still ? rateText(media.facts.video.rate) : ''),
    key: media => { const video = media.facts.video; return video && !video.still && video.rate.den > 0 ? video.rate.num / video.rate.den : 0; },
  },
  { id: 'codec', head: 'Codec', width: 120, cell: codecs, key: codecs },
  {
    id: 'type', head: 'Type', width: 96,
    cell: (media, said) => said.text(kindOf(media) === 'video' && media.facts.audio ? 'Video + Audio' : KIND_WORDS[kindOf(media)]),
    key: media => MEDIA_KINDS.indexOf(kindOf(media)) * 2 + (media.facts.audio ? 1 : 0),
  },
  { id: 'bits', head: 'Bit Depth', width: 68, cell: media => (media.facts.video ? String(media.facts.video.bits) : ''), key: media => media.facts.video?.bits ?? 0 },
  { id: 'channels', head: 'Audio Channels', width: 96, cell: media => (media.facts.audio ? String(media.facts.audio.channels) : ''), key: media => media.facts.audio?.channels ?? 0 },
  { id: 'reel', head: 'Reel Name', width: 80, cell: media => media.facts.reel ?? '', key: media => media.facts.reel ?? '' },
  ...SLATE_COLUMNS,
  // What the AI features hold of media: who is seen in it, and the category of its sound (sorted in the order of the categories).
  { id: 'people', head: 'People', width: 120, cell: peopleIn, key: peopleIn },
  { id: 'sound', head: 'Audio Category', width: 96, cell: soundCell, key: soundRank },
  {
    id: 'start', head: 'Start Timecode', width: 92,
    cell: media => (media.facts.timecode ? timecodeText(media.facts.timecode, rateOf(media)) : ''),
    key: media => media.facts.timecode?.frame ?? -1,
  },
  { id: 'file', head: 'File Name', width: 180, cell: media => fileName(media.path), key: media => fileName(media.path) },
];

export const COLUMN_IDS: readonly ColumnId[] = COLUMNS.map(column => column.id);
export const columnOf = (id: ColumnId): Column => COLUMNS.find(column => column.id === id) ?? COLUMNS[0];

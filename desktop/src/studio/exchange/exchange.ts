/**
 * The exchange of a timeline with other editors (PROTOCOL.md, "Exchanging a timeline with other
 * editors"): what the shell is asked and what the engine answers, and what the dialogs make of
 * it. The page names no file either way: an export is written where Save As says, and the file
 * of an import is chosen in the dialog of the system and known to the page by a word that is
 * worth nothing but in the shell.
 */
import type { Rate, Timeline } from '../engine';

/** What a timeline is written as (`timeline.export`). */
export type ExchangeFormat = 'otio' | 'fcpxml' | 'edl' | 'marker_edl' | 'marker_csv' | 'cdl' | 'ccc';
/** What a file is read as (`timeline.import`). */
export type ExchangeSource = 'otio' | 'otioz' | 'edl' | 'fcpxml';
/** How the CDL of a clip is written with its event of an EDL. */
export type CdlForm = 'comments' | 'reference';

/** What a note is of: the timeline, a track, something on a track, or media. */
export type NotePlace = { timeline: true } | { track: string; item?: string } | { media: string };
/** Something that was not carried: its kind for a program, where it is, and its reason for a reader, in English. */
export interface ExchangeNote { code?: string; kind: string; place: NotePlace; reason: string }

/** What the page asks of an export: Save As suggests `name`, and with `luts` a folder is asked for too. */
export interface TimelineExportAsked {
  language: string; timeline: string; format: ExchangeFormat;
  /** The video track of an EDL or of CDLs: the first, where none is named. */
  track?: string;
  /** How the CDLs of the clips go into an EDL: not at all, where it is left out. */
  cdl?: CdlForm;
  /** Whether the grade of each graded clip is baked into a LUT, in a folder that is then asked for. */
  luts?: boolean;
  /** Whether FCPXML lays its multicam clips flat, as every other format does: it writes them as multicam clips, where it is left out. */
  flatten?: boolean;
  name?: string;
}
/** What `timeline.export` answers where it wrote a file. */
export interface TimelineExported {
  path: string; notes: ExchangeNote[]; beyond: ExchangeNote[];
  luts?: { track: string; clip: string; path: string }[];
}

/** The file that the user chose to import a timeline from: the word that the shell knows it by, its name without its ending, and what it is. */
export interface TimelineChosen { file: string; name: string; format: ExchangeSource | null }
/** What the page asks of an import, of the file that was chosen. */
export interface TimelineImportAsked {
  file: string;
  /** The name of the timeline: that which the file says, where it is left out. */
  name?: string;
  /** The rate that an EDL is counted at, and the number of the first frame of its timeline. */
  rate?: Rate;
  start?: number;
  /** Whether the CDL of each clip of an EDL is put as the first node of its grade. */
  cdl?: boolean;
}
/** A CDL as the engine answers it. */
export interface Cdl { slope: [number, number, number]; offset: [number, number, number]; power: [number, number, number]; saturation: number }
/** What `timeline.import` answers: the transaction, and what the import tells. */
export interface TimelineImported {
  revision: number;
  /** The id of the timeline that was added. */
  timeline: string | null;
  notes: ExchangeNote[];
  beside: {
    offline: { id: string; name: string; path: string | null; reel: string | null }[];
    left_out: { track: string; at: number; length: number; clip: string; name: string }[];
  };
  cdls: { clip: string; cdl: Cdl; applied: boolean }[];
  cdl_references: { clip: string; id: string }[];
}

/**
 * The formats of an export, in the order of the dialog. Their names are those that every editor
 * knows them by, in every language; `words` is the key of what the catalogue says of one whose
 * name is words.
 */
export const EXPORT_FORMATS: readonly { id: ExchangeFormat; name?: string; words?: 'EDL of one track' | 'EDL of the markers' | 'CSV of the markers'; ending: string }[] = [
  { id: 'otio', name: 'OpenTimelineIO (.otio)', ending: 'otio' },
  { id: 'fcpxml', name: 'FCPXML 1.10 (.fcpxml)', ending: 'fcpxml' },
  { id: 'edl', words: 'EDL of one track', ending: 'edl' },
  { id: 'marker_edl', words: 'EDL of the markers', ending: 'edl' },
  { id: 'marker_csv', words: 'CSV of the markers', ending: 'csv' },
  { id: 'cdl', name: 'ASC CDL (.cdl)', ending: 'cdl' },
  { id: 'ccc', name: 'ASC CDL (.ccc)', ending: 'ccc' },
];

/** Whether an export is of one video track: an EDL, and the CDLs of the clips of a track. */
export const ofOneTrack = (format: ExchangeFormat): boolean => format === 'edl' || format === 'cdl' || format === 'ccc';
/** Whether an export writes the clips of the timeline, whose grades can go with it as LUTs: not a list of markers. */
export const carriesClips = (format: ExchangeFormat): boolean => format !== 'marker_edl' && format !== 'marker_csv';

/** The tracks of picture of a timeline, in its order: an EDL is of one of them. */
export function pictureTracks(timeline: Timeline | null): { id: string; name: string }[] {
  return (timeline?.tracks ?? []).filter(track => track.kind === 'video').map(track => ({ id: track.id, name: track.name }));
}

/**
 * The rate that an EDL is counted at where none is chosen, as the engine has it: that of the
 * first timeline of the project, or 24 frames a second.
 */
export function edlRate(timelines: readonly { rate: Rate }[]): Rate {
  const first = timelines[0]?.rate;
  return first ? { num: first.num, den: first.den } : { num: 24, den: 1 };
}

/** The notes of one kind, in the order that they were told in. */
export interface NoteGroup { kind: string; notes: ExchangeNote[] }
/** Notes by their kind: the kinds in the order that each was first told in, and within one the notes as they came. */
export function groupedNotes(notes: readonly ExchangeNote[]): NoteGroup[] {
  const groups: NoteGroup[] = [];
  for (const note of notes) {
    const group = groups.find(each => each.kind === note.kind);
    if (group) group.notes.push(note);
    else groups.push({ kind: note.kind, notes: [note] });
  }
  return groups;
}

/**
 * Where a note is, as it is shown: nothing for the timeline itself (which `ofTimeline` then
 * says), the track, the track and what is on it, or the media. Ids are shown as they are: they
 * are those of the project, or of the file.
 */
export function placeOf(place: NotePlace): { track?: string; item?: string; media?: string } {
  if ('media' in place) return { media: place.media };
  if ('track' in place) return place.item === undefined ? { track: place.track } : { track: place.track, item: place.item };
  return {};
}

/** Whether an answer is that of an import: what it tells is there, whatever else the transaction answered. */
export function isImported(answer: unknown): answer is TimelineImported {
  const given = answer as Partial<TimelineImported> | null;
  return typeof given === 'object' && given !== null && Array.isArray(given.notes) && typeof given.beside === 'object' && given.beside !== null
    && Array.isArray(given.beside.offline) && Array.isArray(given.beside.left_out);
}
/** Whether an answer is that of an export that wrote a file. */
export function isExported(answer: unknown): answer is TimelineExported {
  const given = answer as Partial<TimelineExported> | null;
  return typeof given === 'object' && given !== null && typeof given.path === 'string' && Array.isArray(given.notes) && Array.isArray(given.beyond);
}

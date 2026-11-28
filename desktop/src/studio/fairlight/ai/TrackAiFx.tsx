/**
 * The Track FX of models of a track of sound (Reference Manual 20, pp. 3937–3942; spec of the video AI round, §3.10, §15.1–§15.4,
 * §17.6): Voice Isolation (Amount, Strong), the Dialogue Leveler (its preset, Reduce Loud Dialogue, Lift Soft Dialogue, Background
 * Reduction, Output Gain), the Dialogue Separator (the levels of the voice, the background and the ambience) and the Music Remixer (the
 * level and the Mute of each of its four stems). Each has a fixed slot in the Track FX row of the strip, beside the Ducker, which opens
 * its window; and the strip says that it is analysing, with how far it has come, while the stems or the envelope of the media of its
 * clips are made (the jobs `stems` and `leveler`, which the engine asks itself): the sound plays as it is meanwhile.
 *
 * A track's items are its strip's (`strip.sound_ai`): each is set whole by a patch of the strip (`set_track_audio`), one step, a
 * slider dragged in a wire gesture. A clip's own are set by `set_clip_ai {sound}`, in the sound section of the inspector
 * (`inspector/ai/ClipSoundAi.tsx`), which this file gives the same sections. What is worked out here without the page (the items in
 * force, the operations, the media to analyse and the jobs that analyse them, the models that an item needs) is exported for both,
 * and for the tests.
 */
import { useContext, useEffect, useId, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { Download } from 'lucide-react';
import { useWords } from '../../../app/locale';
import type { SoundAiLabel, SoundAiSentence } from '../../../messages/soundAi';
import { callEngine, EngineError, type Clip, type ClipTrack, type Op, type Timeline } from '../../engine';
import { useAiContext, type AiBridge } from '../../ai/context';
import { subjectMedia, type VideoJob } from '../../ai/useVideoJobs';
import { ChoiceField, FieldsLocked, NumberField, type NumberFieldProps } from '../../inspector/fields';
import type { AiModels } from '../../photoEngine';
import { useAudioGesture } from '../../timeline/useAudioGesture';
import type { LevelerPreset, MusicRemixer, SoundAi, StemLevel } from '../../videoAiModel';
import { EffectWindow } from '../EffectWindow';
import { useFailureText } from '../words';

// --- The items and their settings (spec §3.10).

/** The four items of the sound by models, in the order of the Track FX of a strip (p. 3937). */
export const SOUND_AI_ITEMS = ['voice_isolation', 'dialogue_leveler', 'dialogue_separator', 'music_remixer'] as const;
/** An item of the sound by models. */
export type SoundAiItem = typeof SOUND_AI_ITEMS[number];
/** The settings of each item. */
export type SoundAiSettings = Required<SoundAi>;

/** The name of each item, by its English in `messages/soundAi.ts`. */
export const SOUND_AI_NAMES = {
  voice_isolation: 'Voice Isolation', dialogue_leveler: 'Dialogue Leveler', dialogue_separator: 'Dialogue Separator', music_remixer: 'Music Remixer',
} as const satisfies Record<SoundAiItem, SoundAiLabel>;

/**
 * Each item as the engine makes a new one (`model/src/audio/sound_ai.rs`, the defaults of each): on, Voice Isolation at an Amount of
 * 75 (the manual finds 70 to 80 natural) and not Strong, the Leveler at Allow Wider Dynamics with Reduce Loud Dialogue and Lift Soft
 * Dialogue, and every level at 0 dB, no stem muted. Its fields are in the order that the engine writes them.
 */
export const NEW_SOUND_AI: { readonly [K in SoundAiItem]: SoundAiSettings[K] } = {
  voice_isolation: { on: true, amount: 75, strong: false },
  dialogue_leveler: {
    on: true, preset: 'allow_wider_dynamics', reduce_loud: true, lift_soft: true, background_reduction: false, output_gain_db: 0,
  },
  dialogue_separator: { on: true, voice_db: 0, background_db: 0, ambience_db: 0 },
  music_remixer: {
    on: true, vocals: { gain_db: 0, mute: false }, drums: { gain_db: 0, mute: false }, bass: { gain_db: 0, mute: false },
    other: { gain_db: 0, mute: false },
  },
};

/** The bounds of the settings (spec §3.10), as the engine checks them: the lowest level of the Separator and of a stem is off. */
export const SOUND_AI_BOUNDS = { amount: [0, 100], output_gain_db: [0, 6], level_db: [-60, 12] } as const;

/** The presets of the Dialogue Leveler, in the order of its menu (p. 3938). */
const PRESETS: readonly LevelerPreset[] = ['allow_wider_dynamics', 'more_lift', 'lift_soft', 'optimize_moderate'];
/** The name of each preset of the Dialogue Leveler. */
export const LEVELER_PRESETS = {
  allow_wider_dynamics: 'Allow Wider Dynamics', more_lift: 'More Lift for Low Levels', lift_soft: 'Lift Soft Whispery Sources',
  optimize_moderate: 'Optimize Moderate Levels',
} as const satisfies Record<LevelerPreset, SoundAiLabel>;

/** A stem of the Music Remixer. */
export type Stem = 'vocals' | 'drums' | 'bass' | 'other';
/** The stems of the Music Remixer, in the order of its controls (p. 3942; no guitar stem is made, it is in the other). */
const STEMS: readonly Stem[] = ['vocals', 'drums', 'bass', 'other'];
/** The name of each stem of the Music Remixer. */
export const REMIXER_STEMS = { vocals: 'Vocals', drums: 'Drums', bass: 'Bass', other: 'Other' } as const satisfies Record<Stem, SoundAiLabel>;

/** The Music Remixer with the stem `stem` at `level`, the others as they are. */
export function withStem(remixer: MusicRemixer, stem: Stem, level: StemLevel): MusicRemixer {
  switch (stem) {
    case 'vocals': return { ...remixer, vocals: level };
    case 'drums': return { ...remixer, drums: level };
    case 'bass': return { ...remixer, bass: level };
    default: return { ...remixer, other: level };
  }
}

/**
 * The item `item` of sound by models, where it is set: none where it is left out, or taken away (`null`, as a copy that merged a patch
 * of a strip holds it until the project is read again).
 */
export function itemOf<K extends SoundAiItem>(sound: SoundAi | null | undefined, item: K): SoundAiSettings[K] | undefined {
  const value: unknown = sound?.[item];
  return value === null || value === undefined ? undefined : value as SoundAiSettings[K];
}

/** Sound by models with only the items that are set, in the order of the items. */
export function cleanSound(sound: SoundAi | null | undefined): SoundAi {
  const written: Record<string, unknown> = {};
  for (const item of SOUND_AI_ITEMS) {
    const value = itemOf(sound, item);
    if (value !== undefined) written[item] = value;
  }
  return written as unknown as SoundAi;
}

/** Sound by models with the item `item` set to `value`, or taken away (`null`), the others as they are, in the order of the items. */
export function withItem<K extends SoundAiItem>(sound: SoundAi | null | undefined, item: K, value: SoundAiSettings[K] | null): SoundAi {
  const written: Record<string, unknown> = {};
  for (const each of SOUND_AI_ITEMS) {
    const kept: unknown = each === item ? value : itemOf(sound, each);
    if (kept !== null && kept !== undefined) written[each] = kept;
  }
  return written as unknown as SoundAi;
}

/** Whether sound by models sets nothing: no item. */
export function setsNothing(sound: SoundAi | null | undefined): boolean {
  return SOUND_AI_ITEMS.every(item => itemOf(sound, item) === undefined);
}

/** Whether two values of settings are the same, field by field, whatever the order of their fields. */
export function sameSettings(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null || Array.isArray(a) !== Array.isArray(b)) return false;
  const left = a as Record<string, unknown>;
  const right = b as Record<string, unknown>;
  const keys = new Set([...Object.keys(left), ...Object.keys(right)]);
  return [...keys].every(key => sameSettings(left[key], right[key]));
}

/**
 * The sound by models in force for a clip on a track, as the engine works it out (`sound_ai::in_force`): of each item, the clip's where
 * it sets one, else the strip's of its track; an item that is not on is none, so that a clip that sets an item off plays without the
 * track's.
 */
export function soundInForce(clip: SoundAi | null | undefined, strip: SoundAi | null | undefined): SoundAi {
  const forced: Record<string, unknown> = {};
  for (const item of SOUND_AI_ITEMS) {
    const value = itemOf(clip, item) ?? itemOf(strip, item);
    if (value !== undefined && value.on) forced[item] = value;
  }
  return forced as unknown as SoundAi;
}

/** What makes the stems of a clip (spec §15.1): the Music Remixer's, the Dialogue Separator's or Voice Isolation's. */
export type StemsProcess = 'remix' | 'separate' | 'voice';
/** The item of each process. */
const PROCESS_ITEMS: Readonly<Record<StemsProcess, SoundAiItem>> = { remix: 'music_remixer', separate: 'dialogue_separator', voice: 'voice_isolation' };

/**
 * The process of the stems of sound by models in force (spec §15.1, D10): the first in force of the Music Remixer, the Dialogue
 * Separator and Voice Isolation, as the engine's plan takes it; none where none of them is.
 */
export function processOf(forced: SoundAi): StemsProcess | null {
  if (itemOf(forced, 'music_remixer') !== undefined) return 'remix';
  if (itemOf(forced, 'dialogue_separator') !== undefined) return 'separate';
  return itemOf(forced, 'voice_isolation') === undefined ? null : 'voice';
}

// --- The operations (spec §4.1, §15.3).

/**
 * The one operation that gives the strip of a track of sound `value`, whole, as its item `item`, or takes the item away (`null`): a
 * patch of the strip (`set_track_audio`), whose merge leaves its other items as they are. The last item taken away takes the strip's
 * sound by models with it, so that a strip that sets none is written as before.
 */
export function trackItemOp<K extends SoundAiItem>(timeline: string, track: ClipTrack, item: K, value: SoundAiSettings[K] | null): Op {
  const others = withItem(track.strip?.sound_ai, item, null);
  const soundAi = value !== null ? { [item]: value } : setsNothing(others) ? null : { [item]: null };
  return { op: 'set_track_audio', timeline, track: track.id, patch: { strip: { sound_ai: soundAi } } };
}

/** The one operation that sets the sound by models of a clip, whole (`set_clip_ai {sound}`): none (`null`) where it sets nothing. */
export function clipSoundOp(timeline: string, clip: string, sound: SoundAi): Op {
  return { op: 'set_clip_ai', timeline, clip, sound: setsNothing(sound) ? null : cleanSound(sound) };
}

/** The one operation that gives a clip `value` as its own item `item`, or takes its own away (`null`), its other items kept. */
export function clipItemOp<K extends SoundAiItem>(timeline: string, clip: Clip, item: K, value: SoundAiSettings[K] | null): Op {
  return clipSoundOp(timeline, clip.id, withItem(clip.ai?.sound, item, value));
}

// --- What analyses the sound (spec §7.2, §15.1).

/** What the jobs of the sound by models make: the stems of a process, and the envelope of the Dialogue Leveler. */
export type SoundJobKind = 'stems' | 'leveler';

/**
 * The media of the clips of a track of sound (of `clips` alone where they are named) that need what a job of `kind` makes: stems where
 * a process of models is in force for the clip (its own items over the track's) and its channels are not mapped one by one (such a
 * clip has no stems, spec §15.1), an envelope where its Dialogue Leveler is in force. Of clips cut from media; each once, in the order
 * of the clips.
 */
export function mediaToAnalyse(track: ClipTrack, kind: SoundJobKind, clips: readonly string[] | null = null): string[] {
  const found: string[] = [];
  for (const clip of track.clips) {
    if (clip.source.kind !== 'media' || (clips !== null && !clips.includes(clip.id))) continue;
    const forced = soundInForce(clip.ai?.sound, track.strip?.sound_ai);
    const wanted = kind === 'stems' ? processOf(forced) !== null && clip.channels == null : itemOf(forced, 'dialogue_leveler') !== undefined;
    if (wanted && !found.includes(clip.source.media)) found.push(clip.source.media);
  }
  return found;
}

/** The jobs of `kind` of any of `media` that wait or run, whoever asked them: those that analyse their sound now. */
export function analysingJobs(jobs: readonly VideoJob[], kind: SoundJobKind, media: readonly string[]): VideoJob[] {
  if (media.length === 0) return [];
  return jobs.filter(job => job.kind === kind && job.outcome === null && subjectMedia(job.subject).some(each => media.includes(each)));
}

/** How far jobs have come together, 0 to 1: the mean of their shares, 0 where there is none. */
export function shareOfJobs(jobs: readonly VideoJob[]): number {
  if (jobs.length === 0) return 0;
  return jobs.reduce((sum, job) => sum + job.share, 0) / jobs.length;
}

/** A share as a whole percentage. */
const percent = (share: number): number => Math.round(Math.min(1, Math.max(0, share)) * 100);

// --- The models that the items need (spec §8.2, §15.2, §15.4, §17.2).

/** The models of each item: DeepFilterNet3 for the voice and the dialogue, Spleeter for the stems of music, Silero for the speech that the Leveler follows. */
const ITEM_MODELS: Readonly<Record<SoundAiItem, readonly string[]>> = {
  voice_isolation: ['deepfilternet3'], dialogue_leveler: ['silero_vad'], dialogue_separator: ['deepfilternet3'], music_remixer: ['spleeter_4stems'],
};

/** The models that an item needs: those of its kind, UVR's Voc_FT first for Voice Isolation where it is strong. */
export function modelsOfItem(item: SoundAiItem, strong = false): string[] {
  return item === 'voice_isolation' && strong ? ['uvr_mdx_voc_ft', ...ITEM_MODELS[item]] : [...ITEM_MODELS[item]];
}

/** The states of a model in which it runs: installed, or imported by hand. */
const PRESENT: ReadonlySet<string> = new Set(['installed', 'imported']);

/** The models of `wanted` that `ai.models` does not list as installed: none where it has not answered. */
export function missingModels(listed: AiModels | null, wanted: readonly string[]): string[] {
  if (listed === null) return [];
  const models = Array.isArray(listed.models) ? listed.models : [];
  return wanted.filter(id => !models.some(model => model.id === id && PRESENT.has(model.state)));
}

/** The title of a model, as the registry names it; its id where the listing does not have it. */
function modelTitle(listed: AiModels | null, id: string): string {
  const models = listed !== null && Array.isArray(listed.models) ? listed.models : [];
  return models.find(model => model.id === id)?.title ?? id;
}

/**
 * What `ai.models` answers, read while `wanted` holds (a window open, a section with an item on: spec §17.2), and again each time the
 * engine says that what is installed changed (`ai.changed`); null before it answers or where it is refused.
 */
export function useSoundModels(bridge: AiBridge, session: number, wanted: boolean): AiModels | null {
  const [listed, setListed] = useState<AiModels | null>(null);
  const [changes, setChanges] = useState(0);
  useEffect(() => bridge.onEvent((event) => {
    if (event.kind === 'notification' && event.session === session && event.method === 'ai.changed') setChanges(count => count + 1);
  }), [bridge, session]);
  useEffect(() => {
    if (!wanted) return undefined;
    let live = true;
    callEngine(bridge, 'ai.models', {}, { expectedSession: session })
      .then((answer) => { if (live) setListed(answer); }, () => { if (live) setListed(null); });
    return () => { live = false; };
  }, [bridge, session, changes, wanted]);
  return listed;
}

// --- Who a section sets, and how.

/** Who owns the sound by models that a section sets: a track of sound (its strip), or a clip (its own, over its track's). */
export type SoundAiOwner =
  | { kind: 'track'; timeline: string; track: ClipTrack }
  | { kind: 'clip'; timeline: string; clip: Clip; track: ClipTrack | null };

/** What a section of an item is given: who it sets, how it reaches the engine, and what it says beside its controls. */
export interface SoundAiPlace {
  owner: SoundAiOwner;
  bridge: AiBridge;
  session: number;
  revision: number;
  /** Whether nothing may be changed: the track is locked. */
  locked: boolean;
  /** Send operations as one transaction: whether the engine took it. */
  onApply(ops: Op[]): Promise<boolean>;
  onProblem(problem: string): void;
  /** The video jobs of the project, which those that analyse the owner's media are read from. */
  jobs: readonly VideoJob[];
  /** What `ai.models` answered, or null. */
  models: AiModels | null;
  /** Open the AI models panel of the Project Settings. */
  onDownload(): void;
}

/** The owner's own sound by models: the strip's of a track, a clip's own. */
function ownSound(owner: SoundAiOwner): SoundAi | undefined {
  return owner.kind === 'track' ? owner.track.strip?.sound_ai : owner.clip.ai?.sound;
}

/** The sound by models in force for an owner: of a track, its items that are on; of a clip, its own over its track's. */
export function forcedOf(owner: SoundAiOwner): SoundAi {
  return owner.kind === 'track' ? soundInForce(null, owner.track.strip?.sound_ai) : soundInForce(owner.clip.ai?.sound, owner.track?.strip?.sound_ai);
}

/** The media that the jobs of `kind` analyse for an owner: of the clips of a track, or of the one clip. */
export function ownerMedia(owner: SoundAiOwner, kind: SoundJobKind): string[] {
  if (owner.kind === 'track') return mediaToAnalyse(owner.track, kind);
  return owner.track === null ? [] : mediaToAnalyse(owner.track, kind, [owner.clip.id]);
}

/** Where the settings that a section shows come from: the owner's own item, its track's (a clip that sets none), or none. */
export type SettingsFrom = 'own' | 'track' | 'none';

/**
 * What a section of an item shows: the owner's own settings, else (of a clip) its track's, else those of a new one, off; and where they
 * come from. Whether the item is on is that of what is shown: in force for a clip.
 */
export function shownItem<K extends SoundAiItem>(owner: SoundAiOwner, item: K): { value: SoundAiSettings[K]; from: SettingsFrom } {
  const own = itemOf(ownSound(owner), item);
  if (own !== undefined) return { value: own, from: 'own' };
  const track = owner.kind === 'clip' ? itemOf(owner.track?.strip?.sound_ai, item) : undefined;
  if (track !== undefined) return { value: track, from: 'track' };
  return { value: { ...NEW_SOUND_AI[item], on: false }, from: 'none' };
}

/** The gesture of a slider of the inspector's fields. */
type SliderGesture = NonNullable<NumberFieldProps['gesture']>;

/** How a section changes its item: each change one step, a slider's drag one wire gesture (spec §4.2, Gestures). */
export interface ItemEditing<T> {
  value: T;
  from: SettingsFrom;
  /** Whether the item is on for its owner (a clip's own over its track's). */
  on: boolean;
  /** Whether its controls are off: the track is locked, or the item is not on. */
  off: boolean;
  /** Set the item to `next`, as one step: nothing where the owner's own is so already. */
  set(next: T): void;
  /** Switch the item on or off, its settings kept: a clip that follows its track takes the track's as its own. */
  toggle(on: boolean): void;
  /** Take the owner's own item away, as one step: the clip then follows its track; the track has none. */
  clear(): void;
  /** The gesture of a slider whose value `to` gives the settings `make(start, to)`, from those at the press. */
  slide(make: (start: T, to: number) => T): SliderGesture;
}

/**
 * Whether the engine refused a change because it changes nothing (`empty`): the end of a drag of a clip's slider sends its last value
 * again, which `set_clip_ai` takes for no change (spec §4.2), as a slider let go where it was is. That is no failure.
 */
export function changedNothing(error: unknown): boolean {
  return error instanceof EngineError && typeof error.data === 'object' && error.data !== null
    && (error.data as { reason?: unknown }).reason === 'empty';
}

/**
 * The editing of the item `item` of an owner through its engine: one step for each change (`onApply`), and a slider's drag sent as
 * the transactions of one wire gesture (`useAudioGesture`), whose cancel puts back the owner's item as it was at the press.
 */
export function useItemEditing<K extends SoundAiItem>(place: SoundAiPlace, item: K): ItemEditing<SoundAiSettings[K]> {
  type Settings = SoundAiSettings[K];
  const failure = useFailureText();
  const { owner } = place;
  const shown = shownItem(owner, item);
  const of = owner.kind === 'track' ? owner.track.id : owner.clip.id;
  const gesture = useAudioGesture({
    bridge: place.bridge, session: place.session, revision: place.revision, identity: `${owner.timeline}/${of}/sound_ai/${item}`,
    locked: place.locked, onFailure: (error) => { if (!changedNothing(error)) place.onProblem(failure(error)); },
  });
  const now = useRef({ place, shown });
  now.current = { place, shown };
  const start = useRef<Settings | null>(null);
  /** The operation that gives the owner `next` as its own item, or takes its own away. */
  const opOf = (at: SoundAiOwner, next: Settings | null): Op => (at.kind === 'track'
    ? trackItemOp(at.timeline, at.track, item, next) : clipItemOp(at.timeline, at.clip, item, next));
  /** The operation that puts the owner's item back as it is now: what a cancelled gesture sends. */
  const restoreOf = (at: SoundAiOwner): Op => (at.kind === 'track'
    ? trackItemOp(at.timeline, at.track, item, itemOf(at.track.strip?.sound_ai, item) ?? null)
    : clipSoundOp(at.timeline, at.clip.id, cleanSound(at.clip.ai?.sound)));
  const send = (next: Settings | null) => { void now.current.place.onApply([opOf(now.current.place.owner, next)]); };
  const set = (next: Settings) => {
    const was = now.current.shown;
    if (now.current.place.locked || gesture.active() || (was.from === 'own' && sameSettings(was.value, next))) return;
    send(next);
  };
  return {
    value: shown.value, from: shown.from, on: shown.value.on, off: place.locked || !shown.value.on,
    set,
    toggle: on => set({ ...now.current.shown.value, on }),
    clear: () => { if (!now.current.place.locked && !gesture.active() && now.current.shown.from === 'own') send(null); },
    slide: make => ({
      start: () => {
        const at = now.current;
        if (at.place.locked || !gesture.start([restoreOf(at.place.owner)])) return false;
        start.current = at.shown.value;
        return true;
      },
      preview: (to) => {
        const from = start.current;
        if (from === null || !gesture.active()) return;
        gesture.preview([opOf(now.current.place.owner, make(from, to))]);
      },
      end: () => { start.current = null; gesture.end(); },
      cancel: () => { start.current = null; gesture.cancel(); },
      active: gesture.active,
    }),
  };
}

// --- The sections of the items, the same in the window of a strip's slot and in the inspector's sound section of a clip.

/** The words of the sound by models. */
function useSoundWords() {
  const words = useWords();
  return { labels: words.label.studio.soundAi, hints: words.hint.studio.soundAi };
}

/** The name of a field of an item, by which the tests find it (`data-field`). */
const fieldName = (item: SoundAiItem) => (field: string): string => `sound-ai-${item}-${field}`;

/** A switch of an item's settings, laid out as the inspector's switches are: its name, and a box to tick. */
function Flag({ name, label, checked, disabled, onChange }: {
  name: string; label: string; checked: boolean; disabled: boolean; onChange(checked: boolean): void;
}) {
  const id = useId();
  const locked = useContext(FieldsLocked);
  return <div className="inspector-row inspector-flag" data-field={name}>
    <label htmlFor={id} className="inspector-label">{label}</label>
    <span className="inspector-value">
      <input id={id} type="checkbox" checked={checked} disabled={locked || disabled} onChange={event => onChange(event.target.checked)} />
    </span>
  </div>;
}

/** A level of the Dialogue Separator or of a stem of the Music Remixer: −60 (off) to 12 dB, a slider dragged in a gesture. */
function LevelField<T>({ name, label, value, editing, make }: {
  name: string; label: string; value: number; editing: ItemEditing<T>; make(start: T, to: number): T;
}) {
  const [low, high] = SOUND_AI_BOUNDS.level_db;
  return <NumberField name={name} label={label} value={value} fallback={0} unit="dB" min={low} max={high} digits={1} scrub={0.1}
    slider={{ min: low, max: high, step: 0.1 }} disabled={editing.off} gesture={editing.slide(make)} onCommit={to => editing.set(make(editing.value, to))} />;
}

/** "Analysing", with how far the jobs that analyse have come, and (its title) that the sound plays as it is meanwhile. */
function Analysing({ jobs, test }: { jobs: readonly VideoJob[]; test: string }) {
  const { labels, hints } = useSoundWords();
  const share = shareOfJobs(jobs);
  return <p className="caption inspector-note" role="status" data-test={test} title={hints['The sound plays as it is until its analysis is done.']}>
    {`${labels.Analysing} ${percent(share)}%`}<progress max={1} value={share} aria-label={labels.Analysing} />
  </p>;
}

/** Whether the section of an item shows what analyses it: of the process of the stems in force, or of the Leveler in force. */
function analysesItem(item: SoundAiItem, forced: SoundAi): boolean {
  if (item === 'dialogue_leveler') return itemOf(forced, 'dialogue_leveler') !== undefined;
  const process = processOf(forced);
  return process !== null && PROCESS_ITEMS[process] === item;
}

/**
 * What a section says of its item that is on, beside its controls: that a clip whose channels are mapped one by one has no stems
 * (its Leveler alone acts), and that an item that comes first is heard in its place (the Music Remixer before the Dialogue Separator
 * before Voice Isolation, spec §15.1).
 */
export function notesOf(item: SoundAiItem, owner: SoundAiOwner, forced: SoundAi, on: boolean): SoundAiSentence[] {
  if (!on || item === 'dialogue_leveler') return [];
  const notes: SoundAiSentence[] = [];
  if (owner.kind === 'clip' && owner.clip.channels != null) notes.push('This clip maps its channels one by one, so only the Dialogue Leveler acts on it.');
  const process = processOf(forced);
  if (item === 'voice_isolation' && (process === 'remix' || process === 'separate')) {
    notes.push('The Music Remixer or the Dialogue Separator is on, so Voice Isolation is not heard.');
  }
  if (item === 'dialogue_separator' && process === 'remix') notes.push('The Music Remixer is on, so the Dialogue Separator is not heard.');
  return notes;
}

/**
 * The frame of the section of an item: its name with the switch that turns it on or off; of a clip, whether its settings are its own
 * or its track's; the models that it needs and that are not installed, with Download (spec §17.2); what is heard in its place; how
 * far the jobs that analyse it have come; its controls; and Reset (a track's item taken away) or Use Track Settings (a clip's own).
 */
function ItemFrame<T>({ item, place, editing, models, children }: {
  item: SoundAiItem; place: SoundAiPlace; editing: ItemEditing<T>; models: readonly string[]; children: ReactNode;
}) {
  const { labels, hints } = useSoundWords();
  const locked = useContext(FieldsLocked) || place.locked;
  const name = labels[SOUND_AI_NAMES[item]];
  const forced = forcedOf(place.owner);
  const kind: SoundJobKind = item === 'dialogue_leveler' ? 'leveler' : 'stems';
  const analysing = editing.on && analysesItem(item, forced) ? analysingJobs(place.jobs, kind, ownerMedia(place.owner, kind)) : [];
  const missing = editing.on ? missingModels(place.models, models) : [];
  const ofClip = place.owner.kind === 'clip';
  return <div className="inspector-sound-ai-item" data-section={`sound-ai-${item}`} data-item={item} data-on={editing.on || undefined} data-from={editing.from}>
    <div className="inspector-section-row inspector-flag">
      <h3 className="inspector-section">{name}</h3>
      <input type="checkbox" role="switch" aria-label={`${labels.Enable} ${name}`} title={labels.Enable} checked={editing.on} disabled={locked}
        data-test={`sound-ai-${item}-on`} onChange={event => editing.toggle(event.target.checked)} />
    </div>
    {ofClip && editing.from !== 'none' && <p className="caption inspector-note" data-test={`sound-ai-${item}-from`}
      title={hints[editing.from === 'own' ? 'Each setting of the clip is used in place of the same one of its track.' : 'The clip uses the settings of its track until it has its own.']}>
      {labels[editing.from === 'own' ? 'Clip Settings' : 'Track Settings']}
    </p>}
    {missing.length > 0 && <div className="inspector-problem" role="note" data-test={`sound-ai-${item}-models`}>
      <p>{hints['A model that this needs is not installed.']}</p>
      <p className="caption" data-test={`sound-ai-${item}-missing`}>{missing.map(id => modelTitle(place.models, id)).join(' · ')}</p>
      <button type="button" className="btn" onClick={() => place.onDownload()} data-test={`sound-ai-${item}-download`}>
        <Download size={13} aria-hidden="true" />{labels.Download}
      </button>
    </div>}
    {notesOf(item, place.owner, forced, editing.on).map(sentence => <p key={sentence} className="caption inspector-note" data-tone="warn"
      data-test={`sound-ai-${item}-note`}>{hints[sentence]}</p>)}
    {analysing.length > 0 && <Analysing jobs={analysing} test={`sound-ai-${item}-analysing`} />}
    {children}
    <div className="inspector-actions">
      <button type="button" className="btn btn-quiet" disabled={locked || editing.from !== 'own'} data-test={`sound-ai-${item}-clear`}
        onClick={() => editing.clear()}>{ofClip ? labels['Use Track Settings'] : labels.Reset}</button>
    </div>
  </div>;
}

/** Voice Isolation (p. 3942): Amount, 0 to 100, and Strong, which takes the voice out of the music first. */
function VoiceIsolationSection({ place }: { place: SoundAiPlace }) {
  const { labels } = useSoundWords();
  const editing = useItemEditing(place, 'voice_isolation');
  const field = fieldName('voice_isolation');
  const [low, high] = SOUND_AI_BOUNDS.amount;
  return <ItemFrame item="voice_isolation" place={place} editing={editing} models={modelsOfItem('voice_isolation', editing.value.strong)}>
    <NumberField name={field('amount')} label={labels.Amount} value={editing.value.amount} fallback={NEW_SOUND_AI.voice_isolation.amount}
      min={low} max={high} digits={0} scrub={0.5} slider={{ min: low, max: high, step: 1 }} disabled={editing.off}
      gesture={editing.slide((from, to) => ({ ...from, amount: to }))} onCommit={to => editing.set({ ...editing.value, amount: to })} />
    <Flag name={field('strong')} label={labels.Strong} checked={editing.value.strong} disabled={editing.off}
      onChange={strong => editing.set({ ...editing.value, strong })} />
  </ItemFrame>;
}

/** The Dialogue Leveler (pp. 3938–3939): its preset, Reduce Loud Dialogue, Lift Soft Dialogue, Background Reduction and Output Gain. */
function LevelerSection({ place }: { place: SoundAiPlace }) {
  const { labels } = useSoundWords();
  const editing = useItemEditing(place, 'dialogue_leveler');
  const field = fieldName('dialogue_leveler');
  const [low, high] = SOUND_AI_BOUNDS.output_gain_db;
  const value = editing.value;
  return <ItemFrame item="dialogue_leveler" place={place} editing={editing} models={modelsOfItem('dialogue_leveler')}>
    <ChoiceField name={field('preset')} label={labels.Preset} value={value.preset} disabled={editing.off}
      options={PRESETS.map(preset => ({ value: preset, label: labels[LEVELER_PRESETS[preset]] }))} onCommit={preset => editing.set({ ...value, preset })} />
    <Flag name={field('reduce_loud')} label={labels['Reduce Loud Dialogue']} checked={value.reduce_loud} disabled={editing.off}
      onChange={on => editing.set({ ...value, reduce_loud: on })} />
    <Flag name={field('lift_soft')} label={labels['Lift Soft Dialogue']} checked={value.lift_soft} disabled={editing.off}
      onChange={on => editing.set({ ...value, lift_soft: on })} />
    <Flag name={field('background_reduction')} label={labels['Background Reduction']} checked={value.background_reduction} disabled={editing.off}
      onChange={on => editing.set({ ...value, background_reduction: on })} />
    <NumberField name={field('output_gain_db')} label={labels['Output Gain']} value={value.output_gain_db} fallback={0} unit="dB" min={low} max={high}
      digits={1} scrub={0.05} slider={{ min: low, max: high, step: 0.1 }} disabled={editing.off}
      gesture={editing.slide((from, to) => ({ ...from, output_gain_db: to }))} onCommit={to => editing.set({ ...value, output_gain_db: to })} />
  </ItemFrame>;
}

/** The Dialogue Separator (p. 3939): the level of the voice, of the background and of the ambience. */
function SeparatorSection({ place }: { place: SoundAiPlace }) {
  const { labels } = useSoundWords();
  const editing = useItemEditing(place, 'dialogue_separator');
  const field = fieldName('dialogue_separator');
  return <ItemFrame item="dialogue_separator" place={place} editing={editing} models={modelsOfItem('dialogue_separator')}>
    <LevelField name={field('voice_db')} label={labels.Voice} value={editing.value.voice_db} editing={editing}
      make={(from, to) => ({ ...from, voice_db: to })} />
    <LevelField name={field('background_db')} label={labels.Background} value={editing.value.background_db} editing={editing}
      make={(from, to) => ({ ...from, background_db: to })} />
    <LevelField name={field('ambience_db')} label={labels.Ambience} value={editing.value.ambience_db} editing={editing}
      make={(from, to) => ({ ...from, ambience_db: to })} />
  </ItemFrame>;
}

/** The Music Remixer (p. 3942): the level of each of its four stems, and its Mute. */
function RemixerSection({ place }: { place: SoundAiPlace }) {
  const { labels } = useSoundWords();
  const editing = useItemEditing(place, 'music_remixer');
  const field = fieldName('music_remixer');
  return <ItemFrame item="music_remixer" place={place} editing={editing} models={modelsOfItem('music_remixer')}>
    {STEMS.map((stem) => {
      const level = editing.value[stem];
      return <div key={stem} className="inspector-sound-ai-stem" data-stem={stem}>
        <LevelField name={field(stem)} label={labels[REMIXER_STEMS[stem]]} value={level.gain_db} editing={editing}
          make={(from, to) => withStem(from, stem, { ...from[stem], gain_db: to })} />
        <Flag name={field(`${stem}-mute`)} label={labels.Mute} checked={level.mute} disabled={editing.off}
          onChange={mute => editing.set(withStem(editing.value, stem, { ...level, mute }))} />
      </div>;
    })}
  </ItemFrame>;
}

/** The section of an item of an owner: its switch, its controls, and what it says of them. */
export function SoundAiSection({ item, place }: { item: SoundAiItem; place: SoundAiPlace }) {
  switch (item) {
    case 'voice_isolation': return <VoiceIsolationSection place={place} />;
    case 'dialogue_leveler': return <LevelerSection place={place} />;
    case 'dialogue_separator': return <SeparatorSection place={place} />;
    case 'music_remixer': return <RemixerSection place={place} />;
    default: return null;
  }
}

/** No video jobs: outside the AI context of the studio. */
const NO_JOBS: readonly VideoJob[] = [];

/** The video jobs of the project as the AI context of the studio holds them (none outside it), and what opens the AI models panel. */
export function useSoundShell(): { jobs: readonly VideoJob[]; onDownload(): void } {
  const ai = useAiContext();
  return { jobs: ai?.jobs.jobs ?? NO_JOBS, onDownload: () => { ai?.openSettings('ai'); } };
}

// --- The Track FX of the strip.

/** What a channel strip of the mixer gives the sound by models of its track, in its Track FX row. */
export interface TrackAiFxProps {
  bridge: AiBridge;
  session: number;
  revision: number;
  /** The timeline as the copy has it, and the track of sound of the strip. */
  timeline: Timeline;
  track: ClipTrack;
  /** Send operations as one transaction: whether the engine took it. */
  onApply(ops: Op[]): Promise<boolean>;
  onProblem(problem: string): void;
}

/** The slots stand one under another in the narrow row of the strip, each its name cut off where it is too long. */
const ROW: CSSProperties = { display: 'flex', flexDirection: 'column', alignItems: 'stretch', gap: 1, minWidth: 0 };
const SLOT: CSSProperties = { display: 'block', maxWidth: '100%', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', textAlign: 'start' };

/** The window of a slot: the section of its item, which reads once what is installed of its models. */
function TrackAiWindow({ item, props, onClose }: { item: SoundAiItem; props: TrackAiFxProps; onClose(): void }) {
  const { labels } = useSoundWords();
  const shell = useSoundShell();
  const { bridge, session, revision, timeline, track, onApply, onProblem } = props;
  const models = useSoundModels(bridge, session, true);
  const place: SoundAiPlace = {
    owner: { kind: 'track', timeline: timeline.id, track }, bridge, session, revision, locked: track.locked, onApply, onProblem,
    jobs: shell.jobs, models, onDownload: shell.onDownload,
  };
  return <EffectWindow title={`${labels[SOUND_AI_NAMES[item]]} · ${track.name}`} close={onClose}>
    <div className="track-ai-fx-window" data-test="track-ai-window" data-item={item} data-track={track.id}>
      <SoundAiSection item={item} place={place} />
    </div>
  </EffectWindow>;
}

/**
 * The Track FX of models of a track of sound, in the Track FX row of its channel strip (spec §15.3, §17.6): a slot of each item,
 * pressed where the item is on, which opens the item's window; and, while the stems or the envelopes of the media of its clips are
 * made, "Analysing" with how far the jobs have come (the sound plays as it is meanwhile).
 */
export function TrackAiFx(props: TrackAiFxProps) {
  const { track } = props;
  const { labels, hints } = useSoundWords();
  const { jobs } = useSoundShell();
  const [open, setOpen] = useState<SoundAiItem | null>(null);
  const analysing = useMemo(() => [
    ...analysingJobs(jobs, 'stems', mediaToAnalyse(track, 'stems')),
    ...analysingJobs(jobs, 'leveler', mediaToAnalyse(track, 'leveler')),
  ], [jobs, track]);
  const own = track.strip?.sound_ai;
  return <span className="track-ai-fx" data-test="track-ai-fx" data-track={track.id} data-analysing={analysing.length > 0 || undefined} style={ROW}>
    {SOUND_AI_ITEMS.map((item) => {
      const name = labels[SOUND_AI_NAMES[item]];
      return <button key={item} type="button" className="track-ai-fx-slot" data-item={item} data-test={`track-ai-fx-${item}`}
        aria-pressed={itemOf(own, item)?.on === true} aria-label={`${name} ${track.name}`} title={name} style={SLOT}
        onClick={() => setOpen(item)}>{name}</button>;
    })}
    {analysing.length > 0 && <small role="status" data-test="track-ai-analysing" title={hints['The sound plays as it is until its analysis is done.']} style={SLOT}>
      {`${labels.Analysing} ${percent(shareOfJobs(analysing))}%`}
    </small>}
    {open !== null && <TrackAiWindow item={open} props={props} onClose={() => setOpen(null)} />}
  </span>;
}

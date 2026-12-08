// @vitest-environment jsdom
/**
 * The sound pages of the video AI round (spec of 2026-11-28 §3.10, §15.1–§15.4, §17.1, §17.6): what the Track FX of a strip and the
 * sound section of a clip work out without the page (the items in force, their operations, the media to analyse and the jobs that
 * analyse them, the models that an item needs, what is said beside an item), the strip's slots and their windows, the clip's
 * sections, and the sound actions of the AI Tools menus. None of these has been run yet.
 *
 * No bound below is a guess: every number that a test expects is one that it gave (a share of 0.42 is said as 42 %, two jobs at 0.2
 * and 0.6 have come 0.4 of the way together).
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  soundAiHintsEn, soundAiHintsJa, soundAiHintsZh, soundAiLabelsEn, soundAiLabelsJa, soundAiLabelsZh,
} from '../src/messages/soundAi';
import { audioAssistant, dialogueMatcher, setTrackCategory } from '../src/studio/ai/actions/sound';
import { AiContextOf, type AiContext } from '../src/studio/ai/context';
import type { VideoJob, VideoJobsHandle } from '../src/studio/ai/useVideoJobs';
import type { Clip, ClipTrack, Media, Op, Project, Strip, SubtitleTrack, Timeline } from '../src/studio/engine';
import {
  NEW_SOUND_AI, SOUND_AI_ITEMS, TrackAiFx, analysingJobs, cleanSound, clipItemOp, mediaToAnalyse, missingModels, modelsOfItem, notesOf,
  processOf, sameSettings, shareOfJobs, soundInForce, trackItemOp, withItem, withStem, type SoundAiOwner,
} from '../src/studio/fairlight/ai/TrackAiFx';
import { FieldsLocked } from '../src/studio/inspector/fields';
import { ClipSoundAi } from '../src/studio/inspector/ai/ClipSoundAi';
import type { AiModels } from '../src/studio/photoEngine';
import type { SoundAi, VoiceIsolation } from '../src/studio/videoAiModel';
import { likeABrowser } from './mounted';
import { clip, media as interview, timeline } from './timeline-fixture';

beforeEach(() => { likeABrowser(); localStorage.clear(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); delete document.body.dataset.overlay; });
const settle = () => act(async () => { for (let turn = 0; turn < 20; turn++) await Promise.resolve(); });

/** The one element of a `data-test`, or a failure where there is none or more. */
const one = (name: string): HTMLElement => {
  const found = [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
const none = (name: string) => document.querySelector(`[data-test="${name}"]`) === null;
/** The row of a field of the inspector's kind, by its `data-field`. */
const row = (name: string): HTMLElement => {
  const found = document.querySelector<HTMLElement>(`[data-field="${name}"]`);
  if (found === null) throw new Error(`There is no field "${name}".`);
  return found;
};
const slider = (name: string) => row(name).querySelector<HTMLInputElement>('input[type="range"]')!;
const box = (name: string) => row(name).querySelector<HTMLInputElement>('input.inspector-number')!;
const tick = (name: string) => row(name).querySelector<HTMLInputElement>('input[type="checkbox"]')!;
const control = (name: string) => one(name) as HTMLInputElement;

// --- A project: media with sound, a timeline whose tracks of sound hold clips of them.

const song: Media = { ...interview, id: 'm2', name: 'Song' };
const room: Media = { ...interview, id: 'm3', name: 'Room' };
/** Voice Isolation of an amount, on and not strong but as given. */
const isolation = (amount: number, fields: Partial<VoiceIsolation> = {}): VoiceIsolation => ({ ...NEW_SOUND_AI.voice_isolation, amount, ...fields });
/** A strip that holds sound by models (and nothing else the tests read). */
const stripWith = (sound: SoundAi): Strip => ({ sound_ai: sound }) as unknown as Strip;
/** A clip of media, from its first frame. */
const of = (id: string, media: string, fields: Partial<Clip> = {}, start = 0): Clip =>
  clip(id, start, 100, { source: { kind: 'media', media, in: { ticks: 0, scale: 25 } }, ...fields });
const soundTrack = (id: string, clips: Clip[], fields: Partial<ClipTrack> = {}): ClipTrack => ({
  id, kind: 'audio', name: id.toUpperCase(), enabled: true, locked: false, clips, transitions: [], ...fields,
});
const pictureTrack = (id: string, clips: Clip[]): ClipTrack => ({ id, kind: 'video', name: id.toUpperCase(), enabled: true, locked: false, clips, transitions: [] });
const subtitles: SubtitleTrack = { id: 's1', kind: 'subtitle', name: 'ST1', enabled: true, locked: false, language: 'en', cues: [] };
const timelineOf = (tracks: Timeline['tracks']): Timeline => ({ ...timeline(), tracks });
const projectOf = (timelines: Timeline[]): Project => ({ schema: 6, next_id: 10, bins: [], groups: [], media: [interview, song, room], timelines });

// --- What `ai.models` answers: the models of the sound by models, those named installed.

const SOUND_MODELS = ['deepfilternet3', 'uvr_mdx_voc_ft', 'spleeter_4stems', 'silero_vad'];
const listing = (installed: readonly string[]) => ({
  runtimes: [],
  models: SOUND_MODELS.map(id => ({ id, title: `Title of ${id}`, state: installed.includes(id) ? 'installed' : 'missing' })),
});

/** A video job of media as the studio follows it: running, or ended as it says. */
const job = (id: string, kind: string, media: string, share: number, outcome: VideoJob['outcome'] = null): VideoJob => ({
  job: id, kind, subject: { media }, lane: 'cpu', state: outcome === null ? 'running' : 'ended', stage: 'running_model', share, own: true,
  outcome, cancelling: false,
});
const jobsOf = (jobs: VideoJob[]): VideoJobsHandle => ({
  jobs, ask: vi.fn(async () => 'vj1'), cancel: vi.fn(), dismiss: vi.fn(), of: () => [], onFinished: () => () => {},
});

/** What the engine answers a transaction that changes nothing: the end of a gesture that sends a `set_clip_ai` of its last value again. */
const changesNothing = { ok: false as const, error: { code: -32001, message: 'the transaction has no operations', data: { reason: 'empty' } } };

/**
 * The AI context of the studio on a bridge of the test's, which lists the models `installed` and takes every transaction, but, where
 * `endsEmpty`, refuses the end of a gesture as one that changes nothing.
 */
function contextOf(project: Project, jobs: VideoJob[] = [], installed: readonly string[] = SOUND_MODELS, endsEmpty = false) {
  const call = vi.fn(async (method: string, params?: Record<string, unknown>, _context?: unknown) => {
    if (method === 'ai.models') return { ok: true as const, result: listing(installed) };
    const ending = (params?.gesture as { end?: boolean } | undefined)?.end === true;
    if (method === 'transaction.apply' && endsEmpty && ending) return changesNothing;
    if (method === 'transaction.apply') return { ok: true as const, result: { revision: 8, done: [], next_id: 10 } };
    return { ok: true as const, result: {} };
  });
  const ctx: AiContext = {
    bridge: { call, onEvent: () => () => {} } as unknown as AiContext['bridge'],
    session: 1, revision: 7, project, onProblem: vi.fn(), openWindow: vi.fn(), openSettings: vi.fn(), jobs: jobsOf(jobs),
  };
  return { ctx, call };
}
/** The params of each transaction sent through the bridge, whatever it was sent as. */
const sent = (call: { mock: { calls: unknown[][] } }) => call.mock.calls.filter(([method]) => method === 'transaction.apply').map(([, params]) => params);
/** The operations of each transaction sent. */
const applied = (call: { mock: { calls: unknown[][] } }) => sent(call).map(params => (params as { ops: unknown[] }).ops);

describe('the sound by models worked out without the page', () => {
  it('makes each item as the engine makes a new one, and reads an item that a merged patch took away as none', () => {
    expect(SOUND_AI_ITEMS).toEqual(['voice_isolation', 'dialogue_leveler', 'dialogue_separator', 'music_remixer']);
    expect(NEW_SOUND_AI.voice_isolation).toEqual({ on: true, amount: 75, strong: false });
    expect(NEW_SOUND_AI.dialogue_leveler).toEqual({
      on: true, preset: 'allow_wider_dynamics', reduce_loud: true, lift_soft: true, background_reduction: false, output_gain_db: 0,
    });
    expect(NEW_SOUND_AI.dialogue_separator).toEqual({ on: true, voice_db: 0, background_db: 0, ambience_db: 0 });
    expect(Object.values(NEW_SOUND_AI.music_remixer).slice(1)).toEqual(Array(4).fill({ gain_db: 0, mute: false }));
    // A copy that merged `{voice_isolation: null}` into a strip holds the null until the project is read again.
    const merged = { voice_isolation: null, dialogue_leveler: NEW_SOUND_AI.dialogue_leveler } as unknown as SoundAi;
    expect(cleanSound(merged)).toEqual({ dialogue_leveler: NEW_SOUND_AI.dialogue_leveler });
    expect(Object.keys(withItem(merged, 'voice_isolation', isolation(60)))).toEqual(['voice_isolation', 'dialogue_leveler']);
    expect(withItem({ voice_isolation: isolation(60) }, 'voice_isolation', null)).toEqual({});
    expect(sameSettings({ on: true, amount: 60, strong: false }, { strong: false, amount: 60, on: true })).toBe(true);
    expect(sameSettings(isolation(60), isolation(61))).toBe(false);
    expect(sameSettings(NEW_SOUND_AI.music_remixer, withStem(NEW_SOUND_AI.music_remixer, 'bass', { gain_db: 0, mute: true }))).toBe(false);
    expect(withStem(NEW_SOUND_AI.music_remixer, 'other', { gain_db: -6, mute: true })).toEqual({ ...NEW_SOUND_AI.music_remixer, other: { gain_db: -6, mute: true } });
  });

  it('takes the item of a clip over its track\'s and an item that is off as none, and the Remixer before the Separator before Voice Isolation', () => {
    const track: SoundAi = { voice_isolation: isolation(80), dialogue_leveler: NEW_SOUND_AI.dialogue_leveler };
    expect(soundInForce(undefined, track)).toEqual(track);
    expect(soundInForce({ voice_isolation: isolation(40) }, track)).toEqual({ voice_isolation: isolation(40), dialogue_leveler: NEW_SOUND_AI.dialogue_leveler });
    // A clip that sets its item off plays without the track's.
    expect(soundInForce({ voice_isolation: isolation(40, { on: false }) }, track)).toEqual({ dialogue_leveler: NEW_SOUND_AI.dialogue_leveler });
    expect(soundInForce(null, { music_remixer: { ...NEW_SOUND_AI.music_remixer, on: false } })).toEqual({});
    const every: SoundAi = { voice_isolation: isolation(75), dialogue_separator: NEW_SOUND_AI.dialogue_separator, music_remixer: NEW_SOUND_AI.music_remixer };
    expect(processOf(every)).toBe('remix');
    expect(processOf({ voice_isolation: isolation(75), dialogue_separator: NEW_SOUND_AI.dialogue_separator })).toBe('separate');
    expect(processOf({ voice_isolation: isolation(75) })).toBe('voice');
    expect(processOf({ dialogue_leveler: NEW_SOUND_AI.dialogue_leveler })).toBeNull();
  });

  it('sets a track\'s item whole by a patch of its strip, takes one away by null among others, and its sound by models with the last', () => {
    const both = soundTrack('a1', [], { strip: stripWith({ voice_isolation: isolation(60), dialogue_leveler: NEW_SOUND_AI.dialogue_leveler }) });
    const patched = (track: string, soundAi: unknown): Op => ({ op: 'set_track_audio', timeline: 't1', track, patch: { strip: { sound_ai: soundAi } } });
    expect(trackItemOp('t1', both, 'voice_isolation', isolation(70))).toEqual(patched('a1', { voice_isolation: isolation(70) }));
    expect(trackItemOp('t1', both, 'voice_isolation', null)).toEqual(patched('a1', { voice_isolation: null }));
    const alone = soundTrack('a1', [], { strip: stripWith({ voice_isolation: isolation(60) }) });
    expect(trackItemOp('t1', alone, 'voice_isolation', null)).toEqual(patched('a1', null));
    // A track whose strip the copy does not hold takes its first item the same way.
    expect(trackItemOp('t1', soundTrack('a2', []), 'music_remixer', NEW_SOUND_AI.music_remixer)).toEqual(patched('a2', { music_remixer: NEW_SOUND_AI.music_remixer }));
  });

  it('sets the sound by models of a clip whole, and none where nothing is left of it', () => {
    const own = of('c1', 'm1', { ai: { sound: { voice_isolation: isolation(40) } } });
    expect(clipItemOp('t1', own, 'dialogue_leveler', NEW_SOUND_AI.dialogue_leveler)).toEqual({
      op: 'set_clip_ai', timeline: 't1', clip: 'c1', sound: { voice_isolation: isolation(40), dialogue_leveler: NEW_SOUND_AI.dialogue_leveler },
    });
    expect(clipItemOp('t1', own, 'voice_isolation', null)).toEqual({ op: 'set_clip_ai', timeline: 't1', clip: 'c1', sound: null });
    expect(clipItemOp('t1', of('c2', 'm1'), 'voice_isolation', isolation(75))).toEqual({
      op: 'set_clip_ai', timeline: 't1', clip: 'c2', sound: { voice_isolation: isolation(75) },
    });
  });

  it('analyses the media of the clips that have a process or the Leveler in force, each once, and none whose channels are mapped', () => {
    const nested = clip('n1', 400, 100, { source: { kind: 'nested', timeline: 't2', track: 'A1', in: { ticks: 0, scale: 25 } } });
    const track = soundTrack('a1', [
      of('c1', 'm1'), of('c2', 'm2', { ai: { sound: { dialogue_leveler: NEW_SOUND_AI.dialogue_leveler } } }, 100),
      of('c3', 'm3', { channels: [{ enabled: true }, { enabled: true }] }, 200), of('c4', 'm1', {}, 300), nested,
    ], { strip: stripWith({ voice_isolation: isolation(75) }) });
    expect(mediaToAnalyse(track, 'stems')).toEqual(['m1', 'm2']);
    expect(mediaToAnalyse(track, 'leveler')).toEqual(['m2']);
    expect(mediaToAnalyse(track, 'stems', ['c2', 'c3'])).toEqual(['m2']);
    // A clip that sets Voice Isolation off has no stems of the track's.
    const off = soundTrack('a1', [of('c1', 'm1', { ai: { sound: { voice_isolation: isolation(75, { on: false }) } } })], { strip: track.strip });
    expect(mediaToAnalyse(off, 'stems')).toEqual([]);
  });

  it('finds the jobs that analyse media among those that wait or run, whoever asked them, and how far they have come together', () => {
    const jobs = [
      job('vj1', 'stems', 'm1', 0.2), job('vj2', 'stems', 'm2', 0.6), job('vj3', 'leveler', 'm2', 0.5), job('vj4', 'stems', 'm9', 0.9),
      job('vj5', 'stems', 'm1', 1, 'done'), job('vj6', 'transcribe', 'm1', 0.1),
    ];
    const stems = analysingJobs(jobs, 'stems', ['m1', 'm2']);
    expect(stems.map(each => each.job)).toEqual(['vj1', 'vj2']);
    expect(shareOfJobs(stems)).toBeCloseTo(0.4, 12);
    expect(analysingJobs(jobs, 'leveler', ['m2']).map(each => each.job)).toEqual(['vj3']);
    expect(analysingJobs(jobs, 'stems', [])).toEqual([]);
    expect(shareOfJobs([])).toBe(0);
    // A job of several media is a job of each of them.
    expect(analysingJobs([{ ...job('vj7', 'stems', 'm8', 0.5), subject: { media: ['m8', 'm2'] } }], 'stems', ['m2'])).toHaveLength(1);
  });

  it('wants DeepFilterNet3 for the voice and the dialogue, Voc_FT first where strong, Spleeter for the remixer, Silero for the leveler', () => {
    expect(modelsOfItem('voice_isolation')).toEqual(['deepfilternet3']);
    expect(modelsOfItem('voice_isolation', true)).toEqual(['uvr_mdx_voc_ft', 'deepfilternet3']);
    expect(modelsOfItem('dialogue_separator', true)).toEqual(['deepfilternet3']);
    expect(modelsOfItem('music_remixer')).toEqual(['spleeter_4stems']);
    expect(modelsOfItem('dialogue_leveler')).toEqual(['silero_vad']);
    const listed = listing(['deepfilternet3']) as unknown as AiModels;
    expect(missingModels(listed, modelsOfItem('voice_isolation', true))).toEqual(['uvr_mdx_voc_ft']);
    expect(missingModels(null, ['spleeter_4stems'])).toEqual([]);
    const imported: AiModels = { ...listed, models: [{ ...listed.models[1], state: 'imported' }] };
    expect(missingModels(imported, ['uvr_mdx_voc_ft', 'silero_vad'])).toEqual(['silero_vad']);
  });

  it('says what is heard in place of an item that is on, and that a clip whose channels are mapped has only its Leveler', () => {
    const owner = (fields: Partial<Clip> = {}): SoundAiOwner => ({ kind: 'clip', timeline: 't1', clip: of('c1', 'm1', fields), track: null });
    const every: SoundAi = { voice_isolation: isolation(75), dialogue_separator: NEW_SOUND_AI.dialogue_separator, music_remixer: NEW_SOUND_AI.music_remixer };
    expect(notesOf('voice_isolation', owner(), every, true)).toEqual(['The Music Remixer or the Dialogue Separator is on, so Voice Isolation is not heard.']);
    expect(notesOf('dialogue_separator', owner(), every, true)).toEqual(['The Music Remixer is on, so the Dialogue Separator is not heard.']);
    expect(notesOf('music_remixer', owner(), every, true)).toEqual([]);
    expect(notesOf('voice_isolation', owner(), every, false)).toEqual([]);
    const mapped = owner({ channels: [{ enabled: true }] });
    expect(notesOf('music_remixer', mapped, every, true)).toEqual(['This clip maps its channels one by one, so only the Dialogue Leveler acts on it.']);
    expect(notesOf('dialogue_leveler', mapped, every, true)).toEqual([]);
  });

  it('has its words in Chinese and Japanese for every label and sentence of English, the sentences ended as each writes them', () => {
    expect(Object.keys(soundAiLabelsZh)).toEqual(Object.keys(soundAiLabelsEn));
    expect(Object.keys(soundAiLabelsJa)).toEqual(Object.keys(soundAiLabelsEn));
    expect(Object.keys(soundAiHintsJa)).toEqual(Object.keys(soundAiHintsEn));
    for (const [key, english] of Object.entries(soundAiLabelsEn)) {
      expect(english).toBe(key);
      // The names of the standards of loudness read the same in Chinese.
      if (!['EBU R128 (−23 LUFS)', 'ATSC A/85 (−24 LUFS)'].includes(key)) expect(soundAiLabelsZh[key as keyof typeof soundAiLabelsZh], key).not.toBe(english);
      expect(soundAiLabelsJa[key as keyof typeof soundAiLabelsJa], key).not.toBe(english);
    }
    for (const sentence of Object.keys(soundAiHintsEn) as (keyof typeof soundAiHintsEn)[]) {
      expect(sentence.endsWith('.'), sentence).toBe(true);
      expect(soundAiHintsZh[sentence].endsWith('。'), sentence).toBe(true);
      expect(soundAiHintsJa[sentence].endsWith('。'), sentence).toBe(true);
    }
  });
});

// --- The sound actions of the menus.

const main = (category?: ClipTrack['category']): Timeline => timelineOf([
  pictureTrack('v1', [of('p1', 'm1')]),
  soundTrack('a1', [of('c1', 'm1'), of('c2', 'm2', {}, 100)]),
  soundTrack('a2', [of('c3', 'm3')], category === undefined ? {} : { category }),
  subtitles,
]);
const silent = (): Timeline => ({ ...timelineOf([pictureTrack('v1', [of('p1', 'm1')]), soundTrack('a1', [])]), id: 't2', name: 'Silent' });

describe('the sound actions of the AI Tools menus', () => {
  it('set the Track Category of a track of sound as one step, take it away by null, send nothing where it is so already, and refuse other tracks', async () => {
    const { ctx, call } = contextOf(projectOf([main('dialogue'), silent()]));
    setTrackCategory(ctx, 't1', 'a1', 'music');
    await settle();
    setTrackCategory(ctx, 't1', 'a2', 'dialogue');
    setTrackCategory(ctx, 't1', 'a2', null);
    await settle();
    expect(applied(call)).toEqual([
      [{ op: 'set_track_ai', timeline: 't1', track: 'a1', category: 'music' }], [{ op: 'set_track_ai', timeline: 't1', track: 'a2', category: null }],
    ]);
    expect(sent(call).map(params => (params as { revision: number }).revision)).toEqual([7, 7]);
    expect(ctx.onProblem).not.toHaveBeenCalled();
    setTrackCategory(ctx, 't1', 'v1', 'music');
    setTrackCategory(ctx, 't1', 's1', 'other');
    setTrackCategory(ctx, 't9', 'a1', 'effects');
    await settle();
    expect(applied(call)).toHaveLength(2);
    expect(vi.mocked(ctx.onProblem).mock.calls).toEqual(Array(3).fill(['Only a track of sound has a Track Category.']));
  });

  it('open the AI Audio Assistant on a timeline with sound, and say that one without sound has nothing to mix', () => {
    const { ctx } = contextOf(projectOf([main(), silent()]));
    audioAssistant(ctx, 't1');
    expect(vi.mocked(ctx.openWindow).mock.calls).toEqual([['audio_assistant', { timeline: 't1' }]]);
    audioAssistant(ctx, 't2');
    audioAssistant(ctx, 't9');
    expect(ctx.openWindow).toHaveBeenCalledTimes(1);
    expect(vi.mocked(ctx.onProblem).mock.calls).toEqual(Array(2).fill(['This timeline has no sound to mix.']));
  });

  it('open the Dialogue Matcher on the clips of sound chosen, in their order and once each, and say that a timeline has none', () => {
    const { ctx } = contextOf(projectOf([main(), silent()]));
    dialogueMatcher(ctx, 't1', ['c3', 'p1', 'c1', 'c3', 'gone']);
    dialogueMatcher(ctx, 't1', []);
    expect(vi.mocked(ctx.openWindow).mock.calls).toEqual([
      ['dialogue_matcher', { timeline: 't1', clips: ['c3', 'c1'] }], ['dialogue_matcher', { timeline: 't1', clips: [] }],
    ]);
    dialogueMatcher(ctx, 't2', ['c1']);
    expect(ctx.openWindow).toHaveBeenCalledTimes(2);
    expect(ctx.onProblem).toHaveBeenCalledWith('This timeline has no clips of sound.');
  });
});

// --- The Track FX of a strip.

/** A track of sound whose strip has Voice Isolation on at 60 and the Dialogue Leveler set off, with clips of m1 and m2. */
const voiced = (fields: Partial<ClipTrack> = {}): ClipTrack => soundTrack('a1', [of('c1', 'm1'), of('c2', 'm2', {}, 100)], {
  strip: stripWith({ voice_isolation: isolation(60), dialogue_leveler: { ...NEW_SOUND_AI.dialogue_leveler, on: false } }), ...fields,
});

/** The Track FX of a track as the strip mounts them, in an AI context whose jobs and models are the test's. */
function fxOf(track: ClipTrack, { jobs = [], installed = SOUND_MODELS }: { jobs?: VideoJob[]; installed?: readonly string[] } = {}) {
  const shown = timelineOf([track]);
  const { ctx, call } = contextOf(projectOf([shown]), jobs, installed);
  const onApply = vi.fn(async (_ops: Op[]) => true);
  const onProblem = vi.fn();
  const view = render(<AiContextOf.Provider value={ctx}>
    <TrackAiFx bridge={ctx.bridge} session={1} revision={7} timeline={shown} track={track} onApply={onApply} onProblem={onProblem} />
  </AiContextOf.Provider>);
  return { ctx, call, onApply, onProblem, view };
}
const isolated = (amount: number): Op => ({
  op: 'set_track_audio', timeline: 't1', track: 'a1', patch: { strip: { sound_ai: { voice_isolation: isolation(amount) } } },
});

describe('the Track FX of a strip', () => {
  it('have a slot of each item, pressed where it is on, and the strip analysing with how far the jobs of its media have come', () => {
    const { view } = fxOf(voiced(), { jobs: [job('vj1', 'stems', 'm1', 0.42), job('vj2', 'stems', 'm7', 0.9)] });
    expect(one('track-ai-fx').dataset.track).toBe('a1');
    expect(SOUND_AI_ITEMS.map(item => one(`track-ai-fx-${item}`).getAttribute('aria-pressed'))).toEqual(['true', 'false', 'false', 'false']);
    expect(SOUND_AI_ITEMS.map(item => one(`track-ai-fx-${item}`).textContent)).toEqual(['Voice Isolation', 'Dialogue Leveler', 'Dialogue Separator', 'Music Remixer']);
    expect(one('track-ai-analysing').textContent).toBe('Analysing 42%');
    expect(one('track-ai-analysing').title).toBe('The sound plays as it is until its analysis is done.');
    expect(one('track-ai-fx').dataset.analysing).toBe('true');
    view.unmount();
    // Without a job of its media, nothing analyses it; nor does a job of a track whose items are all off.
    fxOf(voiced());
    expect([none('track-ai-analysing'), one('track-ai-fx').dataset.analysing]).toEqual([true, undefined]);
    cleanup();
    fxOf(soundTrack('a1', [of('c1', 'm1')]), { jobs: [job('vj1', 'stems', 'm1', 0.42)] });
    expect(none('track-ai-analysing')).toBe(true);
  });

  it('open the window of a slot, whose switch sets the item whole as one step and whose Reset takes it away', () => {
    const { onApply } = fxOf(voiced());
    expect(none('track-ai-window')).toBe(true);
    fireEvent.click(one('track-ai-fx-dialogue_leveler'));
    expect([one('track-ai-window').dataset.item, one('track-ai-window').dataset.track]).toEqual(['dialogue_leveler', 'a1']);
    // The Leveler is set off: its controls are off, and its switch turns it on with its settings.
    expect([control('sound-ai-dialogue_leveler-on').checked, (row('sound-ai-dialogue_leveler-preset').querySelector('select') as HTMLSelectElement).disabled])
      .toEqual([false, true]);
    fireEvent.click(control('sound-ai-dialogue_leveler-on'));
    expect(onApply).toHaveBeenLastCalledWith([{
      op: 'set_track_audio', timeline: 't1', track: 'a1', patch: { strip: { sound_ai: { dialogue_leveler: NEW_SOUND_AI.dialogue_leveler } } },
    }]);
    fireEvent.click(one('sound-ai-dialogue_leveler-clear'));
    expect(onApply).toHaveBeenLastCalledWith([{ op: 'set_track_audio', timeline: 't1', track: 'a1', patch: { strip: { sound_ai: { dialogue_leveler: null } } } }]);
    // Another slot shows its own item in the same window; one set nowhere has nothing to take away.
    fireEvent.click(one('track-ai-fx-music_remixer'));
    expect(one('track-ai-window').dataset.item).toBe('music_remixer');
    expect([control('sound-ai-music_remixer-on').checked, (one('sound-ai-music_remixer-clear') as HTMLButtonElement).disabled]).toEqual([false, true]);
    expect(onApply).toHaveBeenCalledTimes(2);
  });

  it('send a slider dragged as the transactions of one wire gesture, and a value typed as one step', async () => {
    const { call, onApply } = fxOf(voiced());
    fireEvent.click(one('track-ai-fx-voice_isolation'));
    expect(box('sound-ai-voice_isolation-amount').value).toBe('60');
    fireEvent.pointerDown(slider('sound-ai-voice_isolation-amount'));
    fireEvent.input(slider('sound-ai-voice_isolation-amount'), { target: { value: '45' } });
    await settle();
    fireEvent.change(slider('sound-ai-voice_isolation-amount'), { target: { value: '45' } });
    await settle();
    const [first, last] = sent(call) as { revision: number; ops: Op[]; gesture: { id: string; end?: boolean } }[];
    expect(sent(call)).toHaveLength(2);
    expect([first.revision, first.ops, first.gesture.end]).toEqual([7, [isolated(45)], undefined]);
    expect([last.revision, last.ops, last.gesture]).toEqual([7, [isolated(45)], { id: first.gesture.id, end: true }]);
    expect(first.gesture.id).toMatch(/^audio-/);
    expect(onApply).not.toHaveBeenCalled();
    // Typed and sent with Enter, a value is one step.
    fireEvent.change(box('sound-ai-voice_isolation-amount'), { target: { value: '55' } });
    fireEvent.keyDown(box('sound-ai-voice_isolation-amount'), { key: 'Enter' });
    expect(onApply).toHaveBeenLastCalledWith([isolated(55)]);
    // Strong is a switch of the same item.
    fireEvent.click(tick('sound-ai-voice_isolation-strong'));
    expect(onApply).toHaveBeenLastCalledWith([{
      op: 'set_track_audio', timeline: 't1', track: 'a1', patch: { strip: { sound_ai: { voice_isolation: isolation(60, { strong: true }) } } },
    }]);
  });

  it('say which models an item that is on needs and are not installed, with Download opening the AI models panel', async () => {
    const { ctx } = fxOf(voiced(), { installed: ['silero_vad'] });
    fireEvent.click(one('track-ai-fx-voice_isolation'));
    await settle();
    expect(one('sound-ai-voice_isolation-missing').textContent).toBe('Title of deepfilternet3');
    fireEvent.click(one('sound-ai-voice_isolation-download'));
    expect(ctx.openSettings).toHaveBeenCalledWith('ai');
    // An item that is off says nothing of its models.
    fireEvent.click(one('track-ai-fx-dialogue_separator'));
    await settle();
    expect(none('sound-ai-dialogue_separator-models')).toBe(true);
  });

  it('keep every control of a locked track off', () => {
    const { onApply } = fxOf(voiced({ locked: true }));
    fireEvent.click(one('track-ai-fx-voice_isolation'));
    expect([control('sound-ai-voice_isolation-on').disabled, box('sound-ai-voice_isolation-amount').disabled, tick('sound-ai-voice_isolation-strong').disabled,
      (one('sound-ai-voice_isolation-clear') as HTMLButtonElement).disabled]).toEqual([true, true, true, true]);
    fireEvent.click(control('sound-ai-voice_isolation-on'));
    expect(onApply).not.toHaveBeenCalled();
  });
});

// --- The sound section of a clip.

/** The sound section of a clip of a track as the inspector mounts it, in an AI context whose jobs are the test's. */
function sectionOf(track: ClipTrack, chosen: string, { jobs = [], locked = false, endsEmpty = false }: {
  jobs?: VideoJob[]; locked?: boolean; endsEmpty?: boolean;
} = {}) {
  const shown = timelineOf([track]);
  const { ctx, call } = contextOf(projectOf([shown]), jobs, SOUND_MODELS, endsEmpty);
  const picked = track.clips.find(each => each.id === chosen)!;
  const onApply = vi.fn(async (_ops: Op[]) => true);
  const onProblem = vi.fn();
  render(<AiContextOf.Provider value={ctx}><FieldsLocked.Provider value={locked}>
    <ClipSoundAi bridge={ctx.bridge} session={1} revision={7} project={ctx.project} timeline={shown} clip={picked} onApply={onApply} onProblem={onProblem} />
  </FieldsLocked.Provider></AiContextOf.Provider>);
  return { ctx, call, onApply, onProblem };
}

describe('the sound section of a clip', () => {
  it('keeps the place that the inspector mounts, and shows the track\'s settings on a clip that has none, which a change makes its own', () => {
    const { onApply } = sectionOf(voiced(), 'c1');
    expect(one('clip-sound-ai').dataset.clip).toBe('c1');
    expect(one('sound-ai-voice_isolation-from').textContent).toBe('Track Settings');
    expect([control('sound-ai-voice_isolation-on').checked, box('sound-ai-voice_isolation-amount').value]).toEqual([true, '60']);
    expect((one('sound-ai-voice_isolation-clear') as HTMLButtonElement).textContent).toBe('Use Track Settings');
    expect((one('sound-ai-voice_isolation-clear') as HTMLButtonElement).disabled).toBe(true);
    // The track's Leveler is off, and so is the clip's; nothing is set of the other two.
    expect([control('sound-ai-dialogue_leveler-on').checked, none('sound-ai-dialogue_separator-from'), none('sound-ai-music_remixer-from')]).toEqual([false, true, true]);
    fireEvent.click(control('sound-ai-voice_isolation-on'));
    expect(onApply).toHaveBeenLastCalledWith([{ op: 'set_clip_ai', timeline: 't1', clip: 'c1', sound: { voice_isolation: isolation(60, { on: false }) } }]);
    fireEvent.click(control('sound-ai-dialogue_separator-on'));
    expect(onApply).toHaveBeenLastCalledWith([{ op: 'set_clip_ai', timeline: 't1', clip: 'c1', sound: { dialogue_separator: NEW_SOUND_AI.dialogue_separator } }]);
  });

  it('takes the clip\'s own item away with Use Track Settings, its other items kept and its sound none where nothing is left', () => {
    const own = { voice_isolation: isolation(30), dialogue_leveler: NEW_SOUND_AI.dialogue_leveler };
    const { onApply } = sectionOf(voiced({ clips: [of('c1', 'm1', { ai: { sound: own } })] }), 'c1');
    expect([one('sound-ai-voice_isolation-from').textContent, box('sound-ai-voice_isolation-amount').value]).toEqual(['Clip Settings', '30']);
    fireEvent.click(one('sound-ai-voice_isolation-clear'));
    expect(onApply).toHaveBeenLastCalledWith([{ op: 'set_clip_ai', timeline: 't1', clip: 'c1', sound: { dialogue_leveler: NEW_SOUND_AI.dialogue_leveler } }]);
    cleanup();
    const alone = sectionOf(voiced({ clips: [of('c1', 'm1', { ai: { sound: { voice_isolation: isolation(30) } } })] }), 'c1');
    fireEvent.click(one('sound-ai-voice_isolation-clear'));
    expect(alone.onApply).toHaveBeenLastCalledWith([{ op: 'set_clip_ai', timeline: 't1', clip: 'c1', sound: null }]);
  });

  it('says how far the stems of its media have come in the section of the process in force, and what is heard in place of another', () => {
    const remixed = of('c1', 'm1', { ai: { sound: { music_remixer: NEW_SOUND_AI.music_remixer } } });
    sectionOf(voiced({ clips: [remixed] }), 'c1', { jobs: [job('vj1', 'stems', 'm1', 0.5), job('vj2', 'leveler', 'm1', 0.25)] });
    expect(one('sound-ai-music_remixer-analysing').textContent).toBe('Analysing 50%');
    // Voice Isolation, the track's and on, is not heard beside the clip's Remixer; the Leveler is off, and nothing analyses it here.
    expect([none('sound-ai-voice_isolation-analysing'), none('sound-ai-dialogue_leveler-analysing')]).toEqual([true, true]);
    expect(one('sound-ai-voice_isolation-note').textContent).toBe('The Music Remixer or the Dialogue Separator is on, so Voice Isolation is not heard.');
    expect([...document.querySelectorAll('[data-stem]')].map(each => (each as HTMLElement).dataset.stem)).toEqual(['vocals', 'drums', 'bass', 'other']);
  });

  it('sends a slider of the clip dragged in one wire gesture, and says nothing where its end, its last value again, changes nothing', async () => {
    const own = of('c1', 'm1', { ai: { sound: { dialogue_separator: NEW_SOUND_AI.dialogue_separator } } });
    const { call, onApply, onProblem } = sectionOf(voiced({ clips: [own] }), 'c1', { endsEmpty: true });
    fireEvent.pointerDown(slider('sound-ai-dialogue_separator-ambience_db'));
    fireEvent.input(slider('sound-ai-dialogue_separator-ambience_db'), { target: { value: '-12' } });
    await settle();
    fireEvent.change(slider('sound-ai-dialogue_separator-ambience_db'), { target: { value: '-12' } });
    await settle();
    const drier: Op = {
      op: 'set_clip_ai', timeline: 't1', clip: 'c1', sound: { dialogue_separator: { ...NEW_SOUND_AI.dialogue_separator, ambience_db: -12 } },
    };
    expect(applied(call)).toEqual([[drier], [drier]]);
    expect(sent(call).map(params => (params as { gesture: { end?: boolean } }).gesture.end)).toEqual([undefined, true]);
    expect([onApply.mock.calls.length, onProblem.mock.calls.length]).toEqual([0, 0]);
  });

  it('mutes a stem of its Music Remixer as one step, and says that a clip whose channels are mapped has only its Leveler', () => {
    const remixed = of('c1', 'm1', { ai: { sound: { music_remixer: NEW_SOUND_AI.music_remixer } }, channels: [{ enabled: true }] });
    const { onApply } = sectionOf(voiced({ clips: [remixed] }), 'c1');
    expect(one('sound-ai-music_remixer-note').textContent).toBe('This clip maps its channels one by one, so only the Dialogue Leveler acts on it.');
    fireEvent.click(tick('sound-ai-music_remixer-drums-mute'));
    expect(onApply).toHaveBeenLastCalledWith([{
      op: 'set_clip_ai', timeline: 't1', clip: 'c1',
      sound: { music_remixer: withStem(NEW_SOUND_AI.music_remixer, 'drums', { gain_db: 0, mute: true }) },
    }]);
  });

  it('turns its controls off where the inspector holds the clip locked, and has no sections of a clip cut from another timeline', () => {
    const nested = clip('n1', 0, 100, { source: { kind: 'nested', timeline: 't2', track: 'A1', in: { ticks: 0, scale: 25 } } });
    sectionOf(voiced(), 'c1', { locked: true });
    expect([control('sound-ai-voice_isolation-on').disabled, box('sound-ai-voice_isolation-amount').disabled]).toEqual([true, true]);
    cleanup();
    sectionOf(voiced({ clips: [nested] }), 'n1');
    expect([one('clip-sound-ai').dataset.clip, document.querySelectorAll('[data-section^="sound-ai-"]').length]).toEqual(['n1', 0]);
  });
});

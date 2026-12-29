// @vitest-environment jsdom
/**
 * The sound pages of wave 4 of the video AI round (spec of 2026-11-28 §15.5–§15.7, §17.2, §17.6): the dialog of the AI Audio
 * Assistant, the Dialogue Matcher's and the AI Music Editor of the inspector, what each works out without the page, and their words.
 * None of these has been run yet.
 *
 * Guessed bounds: none. Every number that a test expects is one that it gave: a share of 0.4 is said as 40 %, 250 frames at 25 a
 * second are 00:00:10:00, a typed 1200 is 12 seconds, and the revisions are those that the test's engine answers.
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  soundAiHintsEn, soundAiHintsJa, soundAiHintsZh, soundAiLabelsEn, soundAiLabelsJa, soundAiLabelsZh,
} from '../src/messages/soundAi';
import { AiContextOf, type AiContext } from '../src/studio/ai/context';
import type { VideoJob, VideoJobsHandle } from '../src/studio/ai/useVideoJobs';
import { defaultEq } from '../src/studio/audio/processorModel';
import type { Clip, ClipTrack, Equalizer, LoudnessStandard, Media, Op, Project, Timeline } from '../src/studio/engine';
import {
  AudioAssistantDialog, DELIVERY_STANDARDS, STANDARD_NAMES, mixedItems, standardOf,
} from '../src/studio/fairlight/ai/AudioAssistantDialog';
import {
  DialogueMatcherDialog, beforeOf, chosenClips, firstReference, firstTicked, isProfile, matcherStore, removeOps,
  restoreOps, reverbText, type CapturedProfile,
} from '../src/studio/fairlight/ai/DialogueMatcherDialog';
import { missingFor } from '../src/studio/fairlight/ai/soundJobs';
import { FieldsLocked } from '../src/studio/inspector/fields';
import { LIVE_TRIM_MS, MusicEditorSection, versionsOf, workedAt } from '../src/studio/inspector/ai/MusicEditorSection';
import type { AiModels } from '../src/studio/photoEngine';
import type { Change } from '../src/studio/timeline/commands';
import type { DialogueProfile, VideoJobResult } from '../src/studio/videoAiEngine';
import type { BeatsRef } from '../src/studio/videoAiModel';
import { composing } from './composing';
import { likeABrowser } from './mounted';
import { clip, media as interview, timeline } from './timeline-fixture';

beforeEach(() => { likeABrowser(); localStorage.clear(); });
afterEach(() => {
  cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); vi.useRealTimers(); delete document.body.dataset.overlay;
});
const settle = () => act(async () => { for (let turn = 0; turn < 20; turn++) await Promise.resolve(); });

/** The one element of a `data-test`, or a failure where there is none or more. */
const one = (name: string): HTMLElement => {
  const found = [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
const none = (name: string) => document.querySelector(`[data-test="${name}"]`) === null;
const control = (name: string) => one(name) as HTMLInputElement;
const button = (name: string) => one(name) as HTMLButtonElement;

// --- A project: media of speech and of music, timelines whose tracks of sound hold clips of them.

const BEATS: BeatsRef = { digest: 'b'.repeat(64), bpm: 120, meter: 4, model: 'beat_this/1' };
/** Music with its beats, and music whose beats are not found yet. */
const song: Media = { ...interview, id: 'm2', name: 'Song', ai: { sound: { category: 'music', model: 'yamnet/1' }, beats: BEATS } };
const tune: Media = { ...interview, id: 'm3', name: 'Tune', ai: { sound: { category: 'music', model: 'yamnet/1' } } };
/** A clip of media, from its first frame. */
const of = (id: string, media: string, fields: Partial<Clip> = {}, start = 0, length = 250): Clip =>
  clip(id, start, length, { source: { kind: 'media', media, in: { ticks: 0, scale: 25 } }, ...fields });
const soundTrack = (id: string, clips: Clip[], fields: Partial<ClipTrack> = {}): ClipTrack => ({
  id, kind: 'audio', name: id.toUpperCase(), enabled: true, locked: false, clips, transitions: [], ...fields,
});
const pictureTrack = (id: string, clips: Clip[]): ClipTrack => ({ id, kind: 'video', name: id.toUpperCase(), enabled: true, locked: false, clips, transitions: [] });
const timelineOf = (tracks: Timeline['tracks']): Timeline => ({ ...timeline(), tracks });
const projectOf = (timelines: Timeline[], media: Media[] = [interview, song, tune]): Project => ({ schema: 6, next_id: 10, bins: [], groups: [], media, timelines });

// --- The engine of the tests and the AI context of the studio on it.

type Answer = { ok: true; result: unknown } | { ok: false; error: { code: number; message: string; data: unknown } };
type Answers = Record<string, (params: Record<string, unknown> | undefined) => Answer>;

/** What `ai.models` answers: the models given, each with its purposes, installed or missing. */
const listing = (models: { id: string; purpose: string[]; installed: boolean }[]) => ({
  runtimes: [], models: models.map(each => ({ id: each.id, title: `Title of ${each.id}`, purpose: each.purpose, state: each.installed ? 'installed' : 'missing' })),
});
/** What `transaction.apply` answers, at a revision. */
const appliedAt = (revision: number): Answer => ({ ok: true, result: { revision, done: [], next_id: 10, names: {}, clamped: [] } });
/** What the engine answers a transaction or a job bound to a revision that the project is no longer at. */
const staleAt = (expected: number): Answer => ({
  ok: false, error: { code: -32001, message: 'stale revision', data: { reason: 'stale_revision', expected, actual: expected + 1 } },
});
/** Answers given one after another, the last again once they run out. */
const inTurn = (...answers: Answer[]) => {
  let at = 0;
  return () => answers[Math.min(at++, answers.length - 1)];
};

/** A video job as the studio follows it: running, unless the fields say otherwise. */
const job = (id: string, kind: string, subject: VideoJob['subject'], fields: Partial<VideoJob> = {}): VideoJob => ({
  job: id, kind, subject, lane: 'cpu', state: 'running', stage: 'running_model', share: 0, own: false, outcome: null, cancelling: false, ...fields,
});
/** A video job that has ended: done, unless the fields say otherwise. */
const ended = (id: string, kind: string, subject: VideoJob['subject'], fields: Partial<VideoJob> = {}): VideoJob =>
  job(id, kind, subject, { state: 'ended', share: 1, outcome: 'done', ...fields });

/**
 * The AI context of the studio at a revision, on a bridge of the test's that answers what `answers` says and else lists no model and
 * takes every transaction (at revision 9); its jobs are those given, and each job asked is named `vj1`, `vj2` and so on.
 */
function contextOf(project: Project, { jobs = [], revision = 7, answers = {} }: { jobs?: VideoJob[]; revision?: number; answers?: Answers } = {}) {
  const call = vi.fn(async (method: string, params?: Record<string, unknown>, _context?: unknown): Promise<Answer> => {
    const answer = answers[method];
    if (answer !== undefined) return answer(params);
    if (method === 'ai.models') return { ok: true, result: listing([]) };
    if (method === 'transaction.apply') return appliedAt(9);
    return { ok: true, result: {} };
  });
  let asked = 0;
  const handle: VideoJobsHandle = {
    jobs, ask: vi.fn(async () => { asked += 1; return `vj${asked}`; }), cancel: vi.fn(), dismiss: vi.fn(), of: () => [], onFinished: () => () => {},
  };
  const ctx: AiContext = {
    bridge: { call, onEvent: () => () => {} } as unknown as AiContext['bridge'],
    session: 1, revision, project, onProblem: vi.fn(), openWindow: vi.fn(), openSettings: vi.fn(), jobs: handle,
  };
  /** The same context drawn anew: of the same bridge and jobs' handle, with what is given, and the jobs given. */
  const later = (fields: Partial<AiContext>, listed: VideoJob[] = []): AiContext => ({ ...ctx, ...fields, jobs: { ...handle, jobs: listed } });
  return { ctx, call, handle, later };
}
/** The params of each call of a method sent through the bridge. */
const calls = (call: { mock: { calls: unknown[][] } }, method: string) => call.mock.calls.filter(([name]) => name === method).map(([, params]) => params);

describe('the words of the sound pages of wave 4', () => {
  it('say the AI Audio Assistant, the Dialogue Matcher and the Music Editor in three languages, each sentence of Japanese in the polite form', () => {
    const labels = [
      'Delivery Standard', 'EBU R128 (−23 LUFS)', 'Auto Mix', 'Undo Mix', 'Capture Dialogue Profile', 'Apply Dialogue Profile', 'Remove Applied Profile',
      'Target Length', 'Adjust', 'Live Trim', 'Version {n}',
    ] as const;
    const standards = new Set<string>(['EBU R128 (−23 LUFS)', 'ATSC A/85 (−24 LUFS)']);
    for (const label of labels) {
      expect(soundAiLabelsEn[label]).toBe(label);
      if (!standards.has(label)) {
        expect(soundAiLabelsZh[label], label).not.toBe(label);
        expect(soundAiLabelsJa[label], label).not.toBe(label);
      }
      expect([soundAiLabelsZh[label], soundAiLabelsJa[label]].some(text => /[.。]$/.test(text)), label).toBe(false);
    }
    const polite = /(です|ます|ました|ません|でした|ください)$/;
    for (const sentence of Object.keys(soundAiHintsEn) as (keyof typeof soundAiHintsEn)[]) {
      expect(soundAiHintsZh[sentence].endsWith('。'), sentence).toBe(true);
      for (const part of soundAiHintsJa[sentence].split('。').filter(Boolean)) expect(part, sentence).toMatch(polite);
    }
    // A number beside Chinese or Japanese has a blank before and after it, as the catalogues write one.
    expect(soundAiHintsZh['Remove is available only for profiles applied since this project was opened.']).toContain('本次打开项目后');
    expect(soundAiLabelsJa['Version {n}'].replace('{n}', '3')).toBe('バージョン 3');
  });
});

// --- The AI Audio Assistant.

describe('the AI Audio Assistant worked out without the page', () => {
  it('offers the three standards with the loudness that each asks of the main bus, that of the timeline\'s meter first', () => {
    expect(DELIVERY_STANDARDS).toEqual(['ebu_r128', 'atsc_a85', 'streaming']);
    expect(DELIVERY_STANDARDS.map(each => STANDARD_NAMES[each])).toEqual(['EBU R128 (−23 LUFS)', 'ATSC A/85 (−24 LUFS)', 'Streaming (−14 LUFS)']);
    const metered = (standard: LoudnessStandard, target: number) => ({ ...timeline(), audio: { loudness: { standard, target } } }) as unknown as Timeline;
    expect(standardOf(undefined)).toBe('ebu_r128');
    expect(standardOf(timeline())).toBe('ebu_r128');
    expect(standardOf(metered('atsc_a85', -24))).toBe('atsc_a85');
    expect(standardOf(metered('ebu_r128', -23))).toBe('ebu_r128');
    expect(standardOf(metered('youtube', -14))).toBe('streaming');
    expect(standardOf(metered('netflix', -27))).toBe('ebu_r128');
  });

  it('reads what the mix turned on for each track from the result of its job, and nothing of a track or a result that tells none', () => {
    const result = {
      tracks: [
        { track: 'a1', category: 'dialogue', set: false, leveler: true, voice_isolation: false, de_esser: true },
        { track: 'a2', category: 'music', set: false, ducker: ['a1'] }, { track: 'a3', category: 'music', set: false, ducker: [] },
      ],
    } as unknown as VideoJobResult;
    expect(mixedItems(result, 'a1')).toEqual(['leveler', 'de_esser']);
    expect(mixedItems(result, 'a2')).toEqual(['ducker']);
    expect(mixedItems(result, 'a3')).toEqual([]);
    expect(mixedItems(result, 'a9')).toEqual([]);
    expect(mixedItems(undefined, 'a1')).toEqual([]);
    expect(mixedItems({ tracks: 'none' } as unknown as VideoJobResult, 'a1')).toEqual([]);
  });

  it('names the models that a kind of job runs and that are not installed, by their purposes', () => {
    const listed = listing([
      { id: 'yamnet', purpose: ['video:classify_sound', 'video:audio_assistant'], installed: false },
      { id: 'deepfilternet3', purpose: ['video:stems', 'video:audio_assistant'], installed: true },
      { id: 'beat_this', purpose: ['video:beats', 'video:music_edit'], installed: false },
    ]) as unknown as AiModels;
    expect(missingFor(listed, 'audio_assistant')).toEqual([{ id: 'yamnet', title: 'Title of yamnet' }]);
    expect(missingFor(listed, 'music_edit')).toEqual([{ id: 'beat_this', title: 'Title of beat_this' }]);
    expect(missingFor(null, 'audio_assistant')).toEqual([]);
    // A listing that tells no purposes names none.
    expect(missingFor({ runtimes: [], models: [{ id: 'yamnet', title: 'YAMNet', state: 'missing' }] } as unknown as AiModels, 'audio_assistant')).toEqual([]);
  });
});

/** A timeline whose tracks of sound hold a clip of speech and one of music. */
const mixable = (): Timeline => timelineOf([soundTrack('a1', [of('c1', 'm1')]), soundTrack('a2', [of('c2', 'm2', {}, 0, 500)])]);

/** The dialog of the AI Audio Assistant as the windows of the AI tools open it on timeline t1. */
function assistantOf(project: Project, options: { jobs?: VideoJob[]; revision?: number; answers?: Answers } = {}) {
  const made = contextOf(project, options);
  const onClose = vi.fn();
  const view = render(<AudioAssistantDialog ctx={made.ctx} onClose={onClose} timeline="t1" />);
  /** Draw the dialog again in the context as it is later. */
  const again = (fields: Partial<AiContext>, listed: VideoJob[] = []) => {
    view.rerender(<AudioAssistantDialog ctx={made.later(fields, listed)} onClose={onClose} timeline="t1" />);
  };
  return { ...made, onClose, view, again };
}

describe('the dialog of the AI Audio Assistant', () => {
  it('asks the mix of the timeline at the standard chosen, follows it with Cancel, and lists the tracks by their categories once it is done', async () => {
    const undo = { 'history.undo': () => ({ ok: true as const, result: { revision: 9, done: [] } }) };
    const { handle, call, again } = assistantOf(projectOf([mixable()]), { answers: undo });
    expect(control('audio-assistant-standard').value).toBe('ebu_r128');
    fireEvent.change(one('audio-assistant-standard'), { target: { value: 'streaming' } });
    fireEvent.click(one('audio-assistant-mix'));
    await settle();
    expect(vi.mocked(handle.ask).mock.calls).toEqual([[{ kind: 'audio_assistant', timeline: 't1', standard: 'streaming' }, undefined]]);
    expect([one('audio-assistant-progress').textContent, one('audio-assistant-job-stage').textContent]).toEqual(['Mix Progress', 'Queued']);
    expect(none('audio-assistant-mix')).toBe(true);
    again({}, [job('vj1', 'audio_assistant', { timeline: 't1' }, { share: 0.4, eta: 30 })]);
    expect([one('audio-assistant-job-kind').textContent, one('audio-assistant-job-stage').textContent, one('audio-assistant-job-share').textContent])
      .toEqual(['AI Audio Assistant', 'Running the model', '40%']);
    expect(one('audio-assistant-job-left').textContent).toBe('Less than a minute left');
    fireEvent.click(one('audio-assistant-job-cancel'));
    expect(handle.cancel).toHaveBeenCalledWith('vj1');
    // Done: the tracks with the categories that the mix gave them and what it turned on for each, and Undo Mix while the project is
    // at the revision of its commit.
    const mixed = timelineOf([soundTrack('a1', [of('c1', 'm1')], { category: 'dialogue' }), soundTrack('a2', [of('c2', 'm2', {}, 0, 500)], { category: 'music' })]);
    const told = {
      tracks: [
        { track: 'a1', category: 'dialogue', set: true, leveler: true, voice_isolation: true, de_esser: false },
        { track: 'a2', category: 'music', set: true, ducker: ['a1'] },
      ],
    } as unknown as VideoJobResult;
    again({ project: projectOf([mixed]), revision: 8 }, [ended('vj1', 'audio_assistant', { timeline: 't1' }, { revision: 8, result: told })]);
    await settle();
    expect(one('audio-assistant-done').querySelector('p')?.textContent).toBe('The mix is done. Play it back and change what you like, or undo it in one step.');
    expect([...one('audio-assistant-tracks').querySelectorAll('li')].map(each => each.textContent))
      .toEqual(['A1 · Dialogue · Dialogue Leveler · Voice Isolation', 'A2 · Music · Ducker']);
    expect(button('audio-assistant-undo').disabled).toBe(false);
    fireEvent.click(one('audio-assistant-undo'));
    await settle();
    expect(calls(call, 'history.undo')).toEqual([{ revision: 8 }]);
    expect(one('audio-assistant-undone').textContent).toBe('The mix is undone.');
    expect([none('audio-assistant-done'), none('audio-assistant-undo')]).toEqual([true, true]);
  });

  it('undoes the original mix across an engine-only background update', async () => {
    const { call, again } = assistantOf(projectOf([mixable()]), {
      answers: { 'history.undo': () => ({ ok: true, result: { revision: 10, done: [] } }) },
    });
    fireEvent.click(one('audio-assistant-mix'));
    await settle();
    again({ revision: 9 }, [ended('vj1', 'audio_assistant', { timeline: 't1' }, { revision: 8 })]);
    await settle();
    expect(button('audio-assistant-undo').disabled).toBe(false);
    fireEvent.click(one('audio-assistant-undo'));
    await settle();
    expect(calls(call, 'history.undo')).toEqual([{ revision: 8 }]);
    expect(one('audio-assistant-undone').textContent).toBe('The mix is undone.');
  });

  it('follows a mix of its timeline that waits or runs when it opens, whoever asked it, and none of another timeline', async () => {
    const jobs = [
      job('vj7', 'audio_assistant', { timeline: 't9' }, { share: 0.9 }),
      job('vj5', 'audio_assistant', { timeline: 't1' }, { asker: 'agent', share: 0.25 }),
    ];
    const { handle } = assistantOf(projectOf([mixable()]), { jobs });
    await settle();
    expect(one('audio-assistant-job-share').textContent).toBe('25%');
    expect(none('audio-assistant-mix')).toBe(true);
    fireEvent.click(one('audio-assistant-job-cancel'));
    expect(vi.mocked(handle.cancel).mock.calls).toEqual([['vj5']]);
  });

  it('says that a timeline without sound has nothing to mix and keeps Auto Mix off, and names the models of the mix that are missing', async () => {
    const models = {
      'ai.models': () => ({ ok: true as const, result: listing([{ id: 'yamnet', purpose: ['video:audio_assistant'], installed: false }]) }),
    };
    const { ctx, handle } = assistantOf(projectOf([timelineOf([soundTrack('a1', [])])]), { answers: models });
    await settle();
    expect(one('audio-assistant-no-sound').textContent).toBe('This timeline has no sound to mix.');
    expect(button('audio-assistant-mix').disabled).toBe(true);
    fireEvent.click(one('audio-assistant-mix'));
    expect(handle.ask).not.toHaveBeenCalled();
    expect(one('audio-assistant-models-missing').textContent).toBe('Title of yamnet');
    fireEvent.click(one('audio-assistant-models-download'));
    expect(ctx.openSettings).toHaveBeenCalledWith('ai', 'yamnet');
  });

  it('keeps Undo Mix off after the engine reports a newer history step, and offers Download when a mix needs a missing model', async () => {
    const { ctx, call, handle, again } = assistantOf(projectOf([mixable()]), { answers: { 'history.undo': () => staleAt(8) } });
    fireEvent.click(one('audio-assistant-mix'));
    await settle();
    again({ revision: 9 }, [ended('vj1', 'audio_assistant', { timeline: 't1' }, { revision: 8 })]);
    await settle();
    fireEvent.click(one('audio-assistant-undo'));
    await settle();
    expect(calls(call, 'history.undo')).toEqual([{ revision: 8 }]);
    expect(ctx.onProblem).toHaveBeenCalledWith('The project changed after the mix, so Undo Mix would take back another change.');
    expect([button('audio-assistant-undo').disabled, button('audio-assistant-undo').title])
      .toEqual([true, 'The project changed after the mix, so Undo Mix would take back another change.']);
    fireEvent.click(one('audio-assistant-mix'));
    await settle();
    expect(handle.ask).toHaveBeenCalledTimes(2);
    again({ revision: 9 }, [ended('vj2', 'audio_assistant', { timeline: 't1' }, { outcome: 'failed', reason: 'model', result: { model: 'yamnet' } })]);
    await settle();
    expect(one('audio-assistant-job-why').textContent).toBe('AI Audio Assistant · Failed · A model that this needs is not installed.');
    expect(none('audio-assistant-done')).toBe(true);
    fireEvent.click(one('audio-assistant-job-download'));
    expect(ctx.openSettings).toHaveBeenCalledWith('ai', 'yamnet');
  });
});

// --- The Dialogue Matcher.

const PROFILE: DialogueProfile = { loudness: -23.4, spectrum: Array.from({ length: 31 }, () => -40), rt60: 0.42, model: 'dsp/1' };
const CAPTURED: CapturedProfile = { timeline: 't1', clip: 'c1', label: 'Main / Interview', profile: PROFILE };
/** The equaliser that a match fitted: on, a low shelf, two peaks and a high shelf, each band on. */
const fitted: Equalizer = {
  on: true, gain_db: 0, bands: [
    { on: true, kind: 'low_shelf', freq: 120, gain_db: -2, q: 1, slope: 12, range: null },
    { on: true, kind: 'bell', freq: 400, gain_db: 1.5, q: 1.2, slope: 12, range: null },
    { on: true, kind: 'bell', freq: 2500, gain_db: 3, q: 2, slope: 12, range: null },
    { on: true, kind: 'high_shelf', freq: 8000, gain_db: -1, q: 1, slope: 12, range: null },
  ],
};
/** An equaliser set by hand: that of a new clip, turned on, its second band lifted by 3 dB. */
const byHand: Equalizer = { ...defaultEq(true), on: true, bands: defaultEq(true).bands.map((band, place) => (place === 1 ? { ...band, gain_db: 3 } : band)) };
const separator = (ambience: number) => ({ dialogue_separator: { on: true, voice_db: 0, background_db: 0, ambience_db: ambience } });

describe('the Dialogue Matcher worked out without the page', () => {
  it('takes the clips of sound chosen in their order, each once, and opens on the clip that the profile was captured from', () => {
    const shown = timelineOf([
      pictureTrack('v1', [of('p1', 'm1')]), soundTrack('a1', [of('c1', 'm1'), of('c2', 'm1', {}, 250)]), soundTrack('a2', [of('c3', 'm1')], { locked: true }),
    ]);
    const chosen = chosenClips(shown, ['c2', 'p1', 'c1', 'c2', 'gone', 'c3']);
    expect(chosen.map(each => each.clip.id)).toEqual(['c2', 'c1', 'c3']);
    expect(chosenClips(undefined, ['c1'])).toEqual([]);
    expect(firstReference(chosen, 't1', null)).toBe('c2');
    expect(firstReference(chosen, 't1', CAPTURED)).toBe('c1');
    expect(firstReference(chosen, 't2', CAPTURED)).toBe('c2');
    expect(firstReference([], 't1', CAPTURED)).toBeNull();
    // Ticked: every clip not on a locked track but the one captured from, or, before one is, the reference.
    expect([...firstTicked(chosen, 't1', CAPTURED, 'c1')]).toEqual(['c2']);
    expect([...firstTicked(chosen, 't1', null, 'c2')]).toEqual(['c1']);
    expect([...firstTicked(chosen, 't2', CAPTURED, 'c2')]).toEqual(['c2', 'c1']);
  });

  it('reads a dialogue profile only as the engine answers one, a room whose ring could not be timed among them', () => {
    expect(isProfile(PROFILE)).toBe(true);
    expect(reverbText(PROFILE)).toBe('0.42 s');
    const untimed: unknown = { ...PROFILE, rt60: null };
    expect(isProfile(untimed)).toBe(true);
    expect(reverbText(untimed as DialogueProfile)).toBe('—');
    expect(isProfile({ ...PROFILE, spectrum: [] })).toBe(false);
    expect(isProfile({ ...PROFILE, rt60: Number.NaN })).toBe(false);
    expect(isProfile({ ...PROFILE, loudness: null })).toBe(false);
    expect(isProfile({ ...PROFILE, spectrum: [1, 'loud'] })).toBe(false);
    expect(isProfile({ loudness: -20, spectrum: [1], rt60: 0.3 })).toBe(false);
    expect(isProfile(null)).toBe(false);
  });

  it('puts back recorded settings and preserves every setting when no matching history is available', () => {
    const before = of('c1', 'm1', { gain_db: -2, eq: defaultEq(true), ai: { sound: separator(0) } });
    const kept = beforeOf(before);
    expect(kept).toEqual({ gain_db: -2, eq: defaultEq(true), sound: separator(0) });
    const matched = of('c1', 'm1', { gain_db: 4.5, eq: fitted, ai: { sound: separator(-6) } });
    expect(restoreOps('t1', matched, kept)).toEqual([
      { op: 'set_clip', timeline: 't1', id: 'c1', gain_db: -2, eq: defaultEq(true) },
      { op: 'set_clip_ai', timeline: 't1', clip: 'c1', sound: separator(0) },
    ]);
    // What the match left as it was is not sent again, and a clip as it was before has nothing to take back.
    expect(restoreOps('t1', of('c1', 'm1', { gain_db: 4.5, eq: defaultEq(true), ai: { sound: separator(0) } }), kept))
      .toEqual([{ op: 'set_clip', timeline: 't1', id: 'c1', gain_db: -2 }]);
    expect(restoreOps('t1', before, kept)).toEqual([]);
    // A clip that had no sound by models of its own gets none back; one that had no equaliser gets the one of a new clip, off.
    expect(restoreOps('t1', of('c1', 'm1', { ai: { sound: separator(-6) } }), { gain_db: 0, eq: null, sound: null }))
      .toEqual([{ op: 'set_clip_ai', timeline: 't1', clip: 'c1', sound: null }]);
    expect(restoreOps('t1', of('c1', 'm1', { eq: fitted }), { gain_db: 0, eq: null, sound: null }))
      .toEqual([{ op: 'set_clip', timeline: 't1', id: 'c1', eq: defaultEq(true) }]);
    // EQ shape is not proof of a match. Without history, scalar/keyed gain, EQ and model sound all stay.
    expect(restoreOps('t1', matched, undefined)).toEqual([]);
    expect(restoreOps('t1', of('c1', 'm1', { gain_db: -6, eq: fitted }), undefined)).toEqual([]);
    expect(restoreOps('t1', of('c1', 'm1', { eq: { ...fitted, on: false } }), undefined)).toEqual([]);
    expect(restoreOps('t1', of('c1', 'm1', { gain_db: { keys: [] }, eq: fitted }), undefined)).toEqual([]);
    expect(restoreOps('t1', of('c1', 'm1', { gain_db: 3, eq: byHand }), undefined)).toEqual([]);
    expect(restoreOps('t1', of('c1', 'm1', { gain_db: 3 }), undefined)).toEqual([]);
    // Remove of several clips: each its own, in the order given, but a clip on a locked track.
    const shown = timelineOf([
      soundTrack('a1', [matched, of('c2', 'm1', { gain_db: 3, eq: fitted }, 250), of('c4', 'm1', { gain_db: 3, eq: byHand }, 500)]),
      soundTrack('a2', [of('c3', 'm1', { gain_db: 3, eq: fitted })], { locked: true }),
    ]);
    expect(removeOps('t1', chosenClips(shown, ['c1', 'c2', 'c3', 'c4']), id => (id === 'c1' ? kept : undefined))).toEqual([
      { op: 'set_clip', timeline: 't1', id: 'c1', gain_db: -2, eq: defaultEq(true) },
      { op: 'set_clip_ai', timeline: 't1', clip: 'c1', sound: separator(0) },
    ]);
  });

  it('keeps what it captured for the session of a bridge, and begins anew in another session or on another bridge', () => {
    const bridge = {};
    const store = matcherStore(bridge, 1);
    store.captured = CAPTURED;
    expect(matcherStore(bridge, 1)).toBe(store);
    expect(matcherStore(bridge, 2).captured).toBeNull();
    expect(matcherStore({}, 1).captured).toBeNull();
  });
});

/** A timeline of dialogue: two clips on A1, one on A2, which is locked. */
const talk = (second: Partial<Clip> = { gain_db: -1 }): Timeline => timelineOf([
  soundTrack('a1', [of('c1', 'm1'), of('c2', 'm1', second, 250)]), soundTrack('a2', [of('c3', 'm1')], { locked: true }),
]);
const profiled: Answers = { 'sound.dialogue_profile': () => ({ ok: true, result: { profile: PROFILE } }) };
/** The box of a clip among the clips to match. */
const targetBox = (clipId: string) => document.querySelector<HTMLInputElement>(`[data-clip="${clipId}"] input`)!;

/** The dialog of the Dialogue Matcher as the windows of the AI tools open it on timeline t1 and the clips given. */
function matcherOf(project: Project, clips: string[] | undefined, options: { answers?: Answers } = {}) {
  const made = contextOf(project, options);
  const onClose = vi.fn();
  const view = render(<DialogueMatcherDialog ctx={made.ctx} onClose={onClose} timeline="t1" clips={clips} />);
  const again = (fields: Partial<AiContext>) => {
    view.rerender(<DialogueMatcherDialog ctx={made.later(fields)} onClose={onClose} timeline="t1" clips={clips} />);
  };
  return { ...made, onClose, view, again };
}

describe('the dialog of the Dialogue Matcher', () => {
  it('captures the profile of the reference clip and keeps it for the session, with its loudness and how long its room rings', async () => {
    const { call, view, ctx } = matcherOf(projectOf([talk()]), ['c1', 'c2'], { answers: profiled });
    expect(one('dialogue-matcher-no-profile').textContent).toBe('No dialogue profile is captured yet.');
    expect(control('dialogue-matcher-reference').value).toBe('c1');
    expect([targetBox('c1').checked, targetBox('c2').checked]).toEqual([false, true]);
    fireEvent.click(one('dialogue-matcher-capture'));
    await settle();
    expect(calls(call, 'sound.dialogue_profile')).toEqual([{ timeline: 't1', clip: 'c1' }]);
    expect([one('dialogue-matcher-source').textContent, one('dialogue-matcher-loudness').textContent, one('dialogue-matcher-rt60').textContent])
      .toEqual(['Main / Interview', '-23.4 LUFS', '0.42 s']);
    expect(one('dialogue-matcher-said').textContent).toBe('The profile is captured.');
    view.unmount();
    // Opened again on another clip of the same session, it holds the profile still, and the clip is ticked.
    render(<DialogueMatcherDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c2']} />);
    expect(one('dialogue-matcher-source').textContent).toBe('Main / Interview');
    expect(targetBox('c2').checked).toBe(true);
  });

  it('applies the profile to the clips ticked at the revision of the copy as one step, and Remove puts back what each had before', async () => {
    const answers: Answers = { ...profiled, 'sound.match_dialogue': () => appliedAt(8), 'transaction.apply': () => appliedAt(9) };
    const { call, again } = matcherOf(projectOf([talk()]), ['c1', 'c2'], { answers });
    expect(button('dialogue-matcher-apply').disabled).toBe(true);
    fireEvent.click(one('dialogue-matcher-capture'));
    await settle();
    fireEvent.click(one('dialogue-matcher-apply'));
    await settle();
    expect(calls(call, 'sound.match_dialogue')).toEqual([{ timeline: 't1', clips: ['c2'], profile: PROFILE, revision: 7 }]);
    expect(one('dialogue-matcher-said').textContent).toBe('The profile is applied.');
    // The copy holds what the match did; Remove puts back c2's volume, and gives it the equaliser of a new clip, which it had none of.
    again({ project: projectOf([talk({ gain_db: 2.5, eq: fitted })]), revision: 8 });
    fireEvent.click(one('dialogue-matcher-remove'));
    await settle();
    expect(calls(call, 'transaction.apply')).toEqual([{ revision: 8, ops: [{ op: 'set_clip', timeline: 't1', id: 'c2', gain_db: -1, eq: defaultEq(true) }] }]);
    expect(one('dialogue-matcher-said').textContent).toBe('The applied profile is removed.');
  });

  it('leaves a clip on a locked track out, and keeps Remove off where there is nothing to take back', async () => {
    matcherOf(projectOf([talk()]), ['c3', 'c1'], { answers: profiled });
    await settle();
    expect([targetBox('c3').disabled, targetBox('c3').checked, targetBox('c1').checked]).toEqual([true, false, true]);
    expect(document.querySelector('[data-clip="c3"]')?.textContent).toContain('Locked');
    expect([button('dialogue-matcher-remove').disabled, button('dialogue-matcher-remove').title])
      .toEqual([true, 'There is nothing to remove from the selected clips.']);
    expect(button('dialogue-matcher-apply').disabled).toBe(true);
  });

  it('says what the engine refused, with Download where a model is missing, and that clips of sound are to be chosen where none was', async () => {
    const refusing: Answers = {
      'sound.dialogue_profile': () => ({ ok: false, error: { code: -32001, message: 'no model', data: { reason: 'model', model: 'silero_vad' } } }),
      'ai.models': () => ({ ok: true, result: listing([{ id: 'silero_vad', purpose: ['video:transcribe', 'video:leveler'], installed: false }]) }),
    };
    const { ctx } = matcherOf(projectOf([talk()]), ['c1'], { answers: refusing });
    await settle();
    // The model that finds speech is said above the controls, before anything is asked.
    expect(one('dialogue-matcher-models-missing').textContent).toBe('Title of silero_vad');
    fireEvent.click(one('dialogue-matcher-capture'));
    await settle();
    expect(one('dialogue-matcher-problem').querySelector('p')?.textContent).toBe('A model that this needs is not installed.');
    expect(none('dialogue-matcher-said')).toBe(true);
    fireEvent.click(one('dialogue-matcher-download'));
    expect(ctx.openSettings).toHaveBeenCalledWith('ai', 'silero_vad');
    cleanup();
    matcherOf(projectOf([talk()]), undefined);
    expect(one('dialogue-matcher-no-clips').textContent).toBe('Choose one or more clips of sound on the timeline.');
  });
});

// --- The AI Music Editor.

const BLADE: Change = { edit: 'blade', timeline: 't1', at: 125, tracks: ['a1'], linked: false };
/** What a `music_edit` job gives: a version of each length, each made of one blade of its own. */
const optionsOf = (...lengths: number[]): VideoJobResult => ({ options: lengths.map((length, place) => ({ length, changes: [{ ...BLADE, at: 100 + place }] })) });
/** The edits of the version of a place, as `optionsOf` makes them. */
const editsOf = (place: number) => [{ ...BLADE, at: 100 + place }];

describe('the AI Music Editor worked out without the page', () => {
  it('reads at most four versions of what the job gives, each numbered by its place, and leaves out any that is no version', () => {
    const options = [
      { length: 250, jumps: 1, ending: true, changes: [BLADE] }, { length: 0, changes: [] }, { length: 251, changes: [{ nothing: true }] },
      { length: 249, jumps: 2, ending: false, changes: [] }, { length: 252, changes: [BLADE] },
    ];
    expect(versionsOf({ options } as unknown as VideoJobResult)).toEqual([
      { number: 1, length: 250, changes: [BLADE], ending: true }, { number: 4, length: 249, changes: [], ending: false },
    ]);
    expect(versionsOf(undefined)).toEqual([]);
    expect(versionsOf({})).toEqual([]);
  });

  it('applies the versions at the revision of the commit where the job committed the beats, else at that of its snapshot, else as asked', () => {
    const result = (fields: Record<string, unknown>) => fields as unknown as VideoJobResult;
    expect(workedAt({ revision: 13, result: result({ revision: 12, made: true }) }, 7)).toBe(13);
    expect(workedAt({ revision: 13, result: result({ revision: 12, made: false }) }, 7)).toBe(12);
    expect(workedAt({ result: result({ revision: 12, made: true }) }, 7)).toBe(12);
    expect(workedAt({ result: result({}) }, 7)).toBe(7);
    expect(workedAt({}, 7)).toBe(7);
  });
});

/** A timeline whose track of sound, of the category music, holds a clip of the media given, of the length given. */
const music = (media = 'm2', length = 500, fields: Partial<ClipTrack> = {}): Timeline => timelineOf([
  soundTrack('a1', [of('c1', media, {}, 0, length)], { category: 'music', ...fields }),
]);
const MUSIC_JOB = { timeline: 't1', clip: 'c1' };
const versionButtons = () => [...document.querySelectorAll<HTMLButtonElement>('[data-test="music-editor-version"]')];
const pressed = () => versionButtons().map(each => each.getAttribute('aria-pressed'));

/** The Music Editor of a clip as the inspector mounts it, in an AI context whose jobs and engine are the test's. */
function editorOf(project: Project, chosen: string, options: { revision?: number; answers?: Answers; locked?: boolean } = {}) {
  const made = contextOf(project, options);
  const onApply = vi.fn(async (_ops: Op[]) => true);
  const onProblem = vi.fn();
  const element = (ctx: AiContext) => {
    const shown = ctx.project.timelines[0];
    const picked = shown.tracks.flatMap(track => (track.kind === 'subtitle' ? [] : track.clips)).find(each => each.id === chosen)!;
    return <AiContextOf.Provider value={ctx}><FieldsLocked.Provider value={options.locked ?? false}>
      <MusicEditorSection bridge={ctx.bridge} session={ctx.session} revision={ctx.revision} project={ctx.project} timeline={shown} clip={picked}
        onApply={onApply} onProblem={onProblem} />
    </FieldsLocked.Provider></AiContextOf.Provider>;
  };
  const view = render(element(made.ctx));
  /** Draw the section again in the context as it is later. */
  const again = (fields: Partial<AiContext>, listed: VideoJob[] = []) => {
    const ctx = made.later(fields, listed);
    view.rerender(element(ctx));
    return ctx;
  };
  return { ...made, onApply, onProblem, view, again, element };
}

describe('the AI Music Editor of the inspector', () => {
  it('finds the beats of media that has none first, then asks the versions at the revision of the copy that holds them, and applies the first', async () => {
    const { handle, call, again, onApply } = editorOf(projectOf([music('m3')]), 'c1');
    fireEvent.change(one('music-editor-length'), { target: { value: '00:00:10:00' } });
    fireEvent.click(one('music-editor-adjust'));
    await settle();
    expect(vi.mocked(handle.ask).mock.calls).toEqual([[{ kind: 'beats', media: 'm3' }, undefined]]);
    expect(one('music-editor-beats-first').textContent).toBe('The beats of the music are found first, as a step of their own.');
    expect(button('music-editor-adjust').disabled).toBe(true);
    // The beats are found: the copy holds them at the revision of their step, and the versions are asked at it.
    const beaten = projectOf([music('m3')], [interview, song, { ...tune, ai: { ...tune.ai, beats: BEATS } }]);
    again({ project: beaten, revision: 8 }, [ended('vj1', 'beats', { media: 'm3' }, { revision: 8 })]);
    await settle();
    expect(vi.mocked(handle.ask).mock.calls[1]).toEqual([{ kind: 'music_edit', timeline: 't1', clip: 'c1', length: 250 }, 8]);
    // The versions are worked out: the first is applied as one step at the revision that they were worked out at.
    again({ project: beaten, revision: 8 }, [ended('vj2', 'music_edit', MUSIC_JOB, { result: optionsOf(250, 248, 252) })]);
    await settle();
    expect(calls(call, 'transaction.apply')).toEqual([{ revision: 8, ops: editsOf(0) }]);
    expect(onApply).not.toHaveBeenCalled();
    expect(versionButtons().map(each => each.textContent)).toEqual(['1', '2', '3']);
    expect(pressed()).toEqual(['true', 'false', 'false']);
    expect(versionButtons()[1].title).toBe('Version 2 · 00:00:09:23');
  });

  it('asks the versions at once of media that has beats, of the length typed as timecode, and refuses a length that is no timecode', async () => {
    const { handle } = editorOf(projectOf([music()]), 'c1');
    expect(control('music-editor-length').value).toBe('00:00:20:00');
    fireEvent.change(one('music-editor-length'), { target: { value: 'soon' } });
    fireEvent.click(one('music-editor-adjust'));
    await settle();
    expect(handle.ask).not.toHaveBeenCalled();
    expect(one('music-editor-note').textContent).toBe('Type the length as timecode.');
    fireEvent.change(one('music-editor-length'), { target: { value: '1200' } });
    fireEvent.keyDown(one('music-editor-length'), { key: 'Enter' });
    expect(control('music-editor-length').value).toBe('00:00:12:00');
    fireEvent.click(one('music-editor-adjust'));
    await settle();
    expect(vi.mocked(handle.ask).mock.calls).toEqual([[{ kind: 'music_edit', timeline: 't1', clip: 'c1', length: 300 }, 7]]);
    expect(one('music-editor-job-stage').textContent).toBe('Queued');
  });

  it('leaves Enter and Escape in the length to an input method that is putting a timecode together', () => {
    editorOf(projectOf([music()]), 'c1');
    fireEvent.change(one('music-editor-length'), { target: { value: '1200' } });
    fireEvent.keyDown(one('music-editor-length'), composing('Enter'));
    expect(control('music-editor-length').value).toBe('1200');
    fireEvent.keyDown(one('music-editor-length'), composing('Escape'));
    expect(control('music-editor-length').value).toBe('1200');
    fireEvent.keyDown(one('music-editor-length'), { key: 'Enter' });
    expect(control('music-editor-length').value).toBe('00:00:12:00');
  });

  it('puts another version in the place of the one applied by taking its step back while it is the latest, and none once the project changed', async () => {
    const answers: Answers = {
      'transaction.apply': inTurn(appliedAt(9), appliedAt(11)),
      'history.undo': inTurn({ ok: true, result: { revision: 10, done: [] } }, staleAt(11)),
    };
    const { handle, call, again } = editorOf(projectOf([music()]), 'c1', { answers });
    fireEvent.click(one('music-editor-adjust'));
    await settle();
    const first = [ended('vj1', 'music_edit', MUSIC_JOB, { result: optionsOf(500, 499, 501, 498) })];
    again({}, first);
    await settle();
    // The copy takes in the step of version 1; version 3 then takes its place.
    again({ revision: 9 }, first);
    fireEvent.click(versionButtons()[2]);
    await settle();
    expect(calls(call, 'history.undo')).toEqual([{ revision: 9 }]);
    expect(vi.mocked(handle.ask).mock.calls.map(([asked, at]) => ['length' in asked ? asked.length : null, at])).toEqual([[500, 7], [500, 10]]);
    again({ revision: 10 }, [ended('vj2', 'music_edit', MUSIC_JOB, { result: optionsOf(500, 499, 501, 498) })]);
    await settle();
    expect(calls(call, 'transaction.apply')).toEqual([{ revision: 7, ops: editsOf(0) }, { revision: 10, ops: editsOf(2) }]);
    expect(pressed()).toEqual(['false', 'false', 'true', 'false']);
    // Someone else's step after it: the version applied is no longer the latest step, and stays.
    again({ revision: 12 }, [ended('vj2', 'music_edit', MUSIC_JOB, { result: optionsOf(500, 499, 501, 498) })]);
    fireEvent.click(versionButtons()[1]);
    await settle();
    expect(calls(call, 'history.undo')).toEqual([{ revision: 9 }, { revision: 11 }]);
    expect(calls(call, 'transaction.apply')).toEqual([{ revision: 7, ops: editsOf(0) }, { revision: 10, ops: editsOf(2) }]);
    expect(handle.ask).toHaveBeenCalledTimes(2);
    expect(pressed()).toEqual(['false', 'false', 'true', 'false']);
    expect(one('music-editor-note').textContent).toBe('The project changed after this version was applied, so another version cannot take its place.');
  });

  it('works the versions out again where the project changed before the one wanted was applied', async () => {
    const answers: Answers = { 'transaction.apply': inTurn(staleAt(7), appliedAt(9)) };
    const { handle, call, again } = editorOf(projectOf([music()]), 'c1', { answers });
    fireEvent.click(one('music-editor-adjust'));
    await settle();
    again({}, [ended('vj1', 'music_edit', MUSIC_JOB, { result: optionsOf(500, 498) })]);
    await settle();
    expect(one('music-editor-note').textContent).toBe('The project changed, so the versions are worked out again.');
    expect(handle.ask).toHaveBeenCalledTimes(1);
    // Once the copy has moved past the revision refused, the versions are asked at its revision, and the first is applied there.
    again({ revision: 8 }, []);
    await settle();
    expect(vi.mocked(handle.ask).mock.calls[1]).toEqual([{ kind: 'music_edit', timeline: 't1', clip: 'c1', length: 500 }, 8]);
    again({ revision: 8 }, [ended('vj2', 'music_edit', MUSIC_JOB, { result: optionsOf(500, 498) })]);
    await settle();
    expect(calls(call, 'transaction.apply')).toEqual([{ revision: 7, ops: editsOf(0) }, { revision: 8, ops: editsOf(0) }]);
    expect(pressed()).toEqual(['true', 'false']);
  });

  it('with Live Trim on, works the music out again for the clip\'s new length once a trim stops, and its own step is no trim', async () => {
    vi.useFakeTimers();
    const { handle, call, again } = editorOf(projectOf([music()]), 'c1');
    fireEvent.click(one('music-editor-live-trim'));
    expect(control('music-editor-live-trim').checked).toBe(true);
    // A trim: the clip is 400 frames long now, at the revision of the trim.
    again({ project: projectOf([music('m2', 400)]), revision: 8 });
    expect(handle.ask).not.toHaveBeenCalled();
    act(() => { vi.advanceTimersByTime(LIVE_TRIM_MS); });
    await settle();
    expect(vi.mocked(handle.ask).mock.calls).toEqual([[{ kind: 'music_edit', timeline: 't1', clip: 'c1', length: 400 }, 8]]);
    expect(control('music-editor-length').value).toBe('00:00:16:00');
    again({ project: projectOf([music('m2', 400)]), revision: 8 }, [ended('vj1', 'music_edit', MUSIC_JOB, { result: optionsOf(400, 398) })]);
    await settle();
    expect(calls(call, 'transaction.apply')).toEqual([{ revision: 8, ops: editsOf(0) }]);
    // The step of the version applied changes the clip's length too: that is no trim, and nothing is asked again.
    again({ project: projectOf([music('m2', 399)]), revision: 9 }, [ended('vj1', 'music_edit', MUSIC_JOB, { result: optionsOf(400, 398) })]);
    act(() => { vi.advanceTimersByTime(LIVE_TRIM_MS * 2); });
    await settle();
    expect(handle.ask).toHaveBeenCalledTimes(1);
  });

  it('shows how far the job has come with Cancel, why it failed, and that no version comes within half a beat', async () => {
    const { handle, again } = editorOf(projectOf([music()]), 'c1');
    fireEvent.click(one('music-editor-adjust'));
    await settle();
    again({}, [job('vj1', 'music_edit', MUSIC_JOB, { share: 0.6 })]);
    expect([one('music-editor-job-kind').textContent, one('music-editor-job-share').textContent]).toEqual(['AI Music Editor', '60%']);
    expect(button('music-editor-adjust').disabled).toBe(true);
    fireEvent.click(one('music-editor-job-cancel'));
    expect(handle.cancel).toHaveBeenCalledWith('vj1');
    again({}, [ended('vj1', 'music_edit', MUSIC_JOB, { outcome: 'failed', reason: 'no_beats' })]);
    await settle();
    expect(one('music-editor-job-why').textContent).toBe('AI Music Editor · Failed · No beats were found in the sound.');
    expect(button('music-editor-adjust').disabled).toBe(false);
    fireEvent.click(one('music-editor-adjust'));
    await settle();
    again({}, [ended('vj2', 'music_edit', MUSIC_JOB, { result: { options: [] } })]);
    await settle();
    expect(one('music-editor-note').textContent).toBe('No version of this music comes within half a beat of that length.');
    expect(versionButtons()).toEqual([]);
  });

  it('says which versions cut the original\'s ending, and keeps the versions and the one applied while its section is not shown', async () => {
    const { again, view, element, ctx } = editorOf(projectOf([music()]), 'c1');
    fireEvent.click(one('music-editor-adjust'));
    await settle();
    const result = { options: [{ length: 500, jumps: 0, ending: true, changes: editsOf(0) }, { length: 498, jumps: 1, ending: false, changes: editsOf(1) }] };
    again({}, [ended('vj1', 'music_edit', MUSIC_JOB, { result })]);
    await settle();
    expect(pressed()).toEqual(['true', 'false']);
    expect(versionButtons().map(each => each.title)).toEqual(['Version 1 · 00:00:20:00', 'Version 2 · 00:00:19:23 · Cuts the Ending']);
    view.unmount();
    render(element({ ...ctx, revision: 9 }));
    expect(pressed()).toEqual(['true', 'false']);
  });

  it('says that only a clip cut from media has a Music Editor, that beats are found without their model where it is missing, and keeps a locked one off', async () => {
    const nested = clip('n1', 0, 100, { source: { kind: 'nested', timeline: 't2', track: 'A1', in: { ticks: 0, scale: 25 } } });
    editorOf(projectOf([timelineOf([soundTrack('a1', [nested], { category: 'music' })])]), 'n1');
    expect(one('music-editor-not-media').textContent).toBe('Only a clip cut from media has a Music Editor.');
    expect(none('music-editor-adjust')).toBe(true);
    cleanup();
    const models: Answers = {
      'ai.models': () => ({ ok: true, result: listing([{ id: 'beat_this', purpose: ['video:beats', 'video:music_edit'], installed: false }]) }),
    };
    const { ctx } = editorOf(projectOf([music('m3')]), 'c1', { answers: models });
    await settle();
    expect(one('music-editor-models').querySelector('p')?.textContent)
      .toBe('The model that finds beats is not installed, so the beats are found from the sound alone and the bars are guessed.');
    expect(one('music-editor-models-missing').textContent).toBe('Title of beat_this');
    fireEvent.click(one('music-editor-models-download'));
    expect(ctx.openSettings).toHaveBeenCalledWith('ai', 'beat_this');
    cleanup();
    // Media whose beats are found needs no model; a locked track, or fields the inspector holds locked, keep every control off.
    editorOf(projectOf([music('m2', 500, { locked: true })]), 'c1', { answers: models });
    await settle();
    expect(none('music-editor-models')).toBe(true);
    expect([control('music-editor-length').disabled, control('music-editor-live-trim').disabled, button('music-editor-adjust').disabled]).toEqual([true, true, true]);
    cleanup();
    editorOf(projectOf([music()]), 'c1', { locked: true });
    expect(button('music-editor-adjust').disabled).toBe(true);
  });
});

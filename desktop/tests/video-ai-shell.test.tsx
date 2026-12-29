// @vitest-environment jsdom
/**
 * The frame of the AI tools of video (spec of the video AI round, §17.1 and §17.2): the words of the video jobs (`ai/reasons.ts`) and
 * the frame's own (`messages/aiShell.ts`), the video jobs that the studio follows (`useVideoJobs`) on a bridge of the test's, the job
 * bar (`VideoJobBar`) with a model that is missing, the items of the menus of AI Tools and what each asks (`ai/menus.ts`), the
 * windows and dialogs that the host opens by their names (`ai/windows.tsx`), the places that the pages mount (the Media page, the
 * inspector, the Project Settings, the media pool and the job bar of the studio), and what the replay of the browser answers.
 *
 * Every number checked is worked out exactly; none is a guessed bound.
 */
import { act, cleanup, fireEvent, render, renderHook, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import type { EngineBridge } from '../src/bridge';
import { aiShellHintsEn, aiShellHintsJa, aiShellHintsZh, aiShellLabelsEn, aiShellLabelsJa, aiShellLabelsZh } from '../src/messages/aiShell';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import { createMockEngine } from '../src/mock';
import { AI_WINDOWS, AiContextOf, type AiContext, type AiWindow } from '../src/studio/ai/context';
import { fairlightAiItems, multicamAiItems, poolAiItems, timelineAiItems, trackAiItems } from '../src/studio/ai/menus';
import { jobKindLabel, jobStageLabel, outcomeLabel, reasonHint, refusalSentence, timeLeft } from '../src/studio/ai/reasons';
import { shellWordsOf } from '../src/studio/ai/shellWords';
import { ENDED_SHOWN_MS, subjectMatches, subjectOfAsk, useVideoJobs, type VideoJob, type VideoJobsHandle } from '../src/studio/ai/useVideoJobs';
import { subjectName, VideoJobBar } from '../src/studio/ai/VideoJobBar';
import { AiWindows, useAiWindows, type AiWindowsHandle } from '../src/studio/ai/windows';
import * as Checkerboard from '../src/studio/ai/CheckerboardDialog';
import * as IntelliScript from '../src/studio/ai/IntelliScriptDialog';
import * as RemoveSilence from '../src/studio/ai/RemoveSilenceDialog';
import * as AudioAssistant from '../src/studio/fairlight/ai/AudioAssistantDialog';
import * as DialogueMatcher from '../src/studio/fairlight/ai/DialogueMatcherDialog';
import * as Voiceover from '../src/studio/fairlight/ai/VoiceoverDialog';
import * as SmartSwitch from '../src/studio/multicam/SmartSwitchDialog';
import * as People from '../src/studio/people/PeopleWindow';
import * as DetectCuts from '../src/studio/scenes/DetectCutsDialog';
import * as SceneDetect from '../src/studio/scenes/SceneDetectWindow';
import * as ImportSubtitles from '../src/studio/subtitles/ImportSubtitles';
import * as Subtitles from '../src/studio/subtitles/SubtitlesDialog';
import * as Transcript from '../src/studio/transcript/TranscriptWindow';
import type { MenuItem } from '../src/studio/color/ColorMenu';
import {
  emptyGrade, EngineError, ProjectCopy, type Clip, type ClipTrack, type EngineEvent, type Media, type Project, type Timeline, type TransportState,
} from '../src/studio/engine';
import { Inspector } from '../src/studio/inspector/Inspector';
import { MediaPage } from '../src/studio/pages/MediaPage';
import { isSettingsPanel, ProjectSettings } from '../src/studio/settings/ProjectSettings';
import { Studio } from '../src/studio/Studio';
import { VIDEO_JOB_KINDS, type VideoJobAsk } from '../src/studio/videoAiEngine';
import { likeABrowser } from './mounted';
import { clip, media } from './timeline-fixture';

beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); delete document.body.dataset.overlay; });

const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });
const one = (name: string, inside: ParentNode = document) => {
  const found = [...inside.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
const none = (name: string) => document.querySelector(`[data-test="${name}"]`) === null;

// --- The project of the tests: an interview with sound and picture, a still, a song, a timeline and a multicam clip.

const transcribed = { digest: 'a'.repeat(64), language: 'en', engine: 'srt', of: '0'.repeat(64) };
const still: Media = { ...media, id: 'm2', name: 'Poster', facts: { ...media.facts, video: { ...media.facts.video!, still: true }, audio: null } };
const song: Media = { ...media, id: 'm3', name: 'Song', facts: { ...media.facts, video: null }, ai: { sound: { category: 'music', model: 'yamnet/1' } } };
const track = (id: string, kind: 'video' | 'audio', clips: Clip[], fields: Partial<ClipTrack> = {}): ClipTrack => ({
  id, kind, name: id, enabled: true, locked: false, clips, transitions: [], ...fields,
});
const multicamClip = clip('mc1', 200, 50, { source: { kind: 'nested', timeline: 't2', track: 'V1', in: { ticks: 0, scale: 25 } } });
const main = (audio: Partial<ClipTrack> = {}): Timeline => ({
  id: 't1', name: 'Main', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000, grade: emptyGrade(),
  tracks: [track('V1', 'video', [clip('c1', 0, 100), clip('c2', 100, 100), multicamClip]), track('A1', 'audio', [clip('a1', 0, 100)], audio),
    track('A2', 'audio', [clip('a3', 0, 100, { source: { kind: 'media', media: 'm3', in: { ticks: 0, scale: 25 } } })])],
});
const angles: Timeline = {
  id: 't2', name: 'Angles', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000, grade: emptyGrade(),
  tracks: [track('V1', 'video', [clip('ac1', 0, 300)])], multicam: { angles: [{ name: 'Angle 1', video: 'V1' }], sync: 'timecode', bin: null },
};
const projectOf = (fields: Partial<Project> = {}): Project => ({
  schema: 6, next_id: 10, bins: [], groups: [], media: [media, still, song], timelines: [main(), angles], ...fields,
});

/** The jobs of a context of the test's: what is asked is kept, and nothing runs. */
function jobsHandle(jobs: VideoJob[] = []) {
  const asked: { job: VideoJobAsk; revision?: number }[] = [];
  const handle: VideoJobsHandle = {
    jobs,
    ask: vi.fn(async (job: VideoJobAsk, revision?: number) => {
      asked.push({ job, ...(revision === undefined ? {} : { revision }) });
      return `vj${asked.length}`;
    }),
    cancel: vi.fn(), dismiss: vi.fn(), of: () => [], onFinished: () => () => {},
  };
  return { handle, asked };
}

/** The AI context of the studio on a bridge of the test's, which takes every transaction and lists one model. */
function contextOf(project: Project = projectOf(), jobs: VideoJob[] = []) {
  const call = vi.fn(async (method: string, _params?: Record<string, unknown>, _context?: unknown) => (method === 'ai.models'
    ? { ok: true as const, result: { runtimes: [], models: [{ id: 'qwen3_asr_06b', title: 'Qwen3-ASR 0.6B' }] } }
    : { ok: true as const, result: {} }));
  const given = jobsHandle(jobs);
  const ctx: AiContext = {
    bridge: { call, onEvent: () => () => {} } as unknown as AiContext['bridge'],
    session: 1, revision: 7, project, onProblem: vi.fn(), openWindow: vi.fn(), openSettings: vi.fn(), jobs: given.handle,
  };
  return { ctx, call, asked: given.asked };
}
/** The operations of each transaction sent, whatever revision it was sent at. */
const applied = (call: { mock: { calls: unknown[][] } }) => call.mock.calls.filter(([method]) => method === 'transaction.apply')
  .map(([, params]) => (params as { ops: unknown[] }).ops);

/** An item of a menu, at any depth, by its id. */
function itemOf(items: readonly MenuItem[], id: string): MenuItem {
  const search = (list: readonly MenuItem[]): MenuItem | undefined => {
    for (const each of list) {
      if (each.id === id) return each;
      const inner = each.items === undefined ? undefined : search(each.items);
      if (inner !== undefined) return inner;
    }
    return undefined;
  };
  const found = search(items);
  if (found === undefined) throw new Error(`There is no item "${id}".`);
  return found;
}
const labelsOf = (items: readonly MenuItem[]) => items.map(each => each.label);

describe('the words of the video jobs', () => {
  it('name every kind, stage and outcome of a job and say a sentence of its own for every reason, in every language', () => {
    expect(VIDEO_JOB_KINDS).toHaveLength(28);
    expect(VIDEO_JOB_KINDS.map(jobKindLabel).filter(label => label === null)).toEqual([]);
    expect([jobKindLabel('transcribe'), jobKindLabel('audio_pan'), jobKindLabel('another'), jobKindLabel(null)])
      .toEqual(['Transcribe', 'Audio Panning to Video', null, null]);
    expect([jobStageLabel('queued'), jobStageLabel('recognising_speech'), jobStageLabel('tiling')]).toEqual(['Queued', 'Recognizing speech', 'Running the model']);
    expect([outcomeLabel('done'), outcomeLabel('cancelled'), outcomeLabel('failed')]).toEqual(['Done', 'Canceled', 'Failed']);
    const reasons = ['stale', 'model', 'cancelled', 'not_yet', 'job_kind', 'job_fields', 'mock', 'disk_space', 'vram', 'vda_cpu', 'no_transcript',
      'no_speech', 'no_media', 'no_beats', 'with_missing', 'language'];
    const said = reasons.map(reasonHint);
    expect(new Set(said).size).toBe(reasons.length);
    expect(said).not.toContain('Try again. If the problem persists, check the log for details.');
    expect([reasonHint('failed'), reasonHint('something else'), reasonHint(undefined), reasonHint(null), reasonHint('toString')]).toEqual(Array(5).fill('Try again. If the problem persists, check the log for details.'));
    for (const catalogue of [en, zhCN, ja]) {
      const labels = catalogue.label.studio.videoAi;
      const hints = catalogue.hint.studio.videoAi;
      for (const kind of VIDEO_JOB_KINDS) expect(labels[jobKindLabel(kind)!], kind).toBeTruthy();
      for (const reason of [...reasons, 'failed']) expect(hints[reasonHint(reason)], reason).toBeTruthy();
    }
  });

  it('say the time left as less than a minute or as whole minutes, and nothing without an estimate', () => {
    const labels = en.label.studio.videoAi;
    expect([undefined, -1, Number.NaN, 0, 59, 60, 150, 3600].map(eta => timeLeft(eta, labels))).toEqual([
      null, null, null, 'Less than a minute left', 'Less than a minute left', 'About 1 min left', 'About 3 min left', 'About 60 min left',
    ]);
    expect(timeLeft(150, zhCN.label.studio.videoAi)).toBe('大约还剩 3 分钟');
  });

  it('say a refusal of the engine by its reason, and any other failure as a failure', () => {
    const hints = en.hint.studio.videoAi;
    expect(refusalSentence(new EngineError({ code: -32601, message: 'the replay has no video.job', data: { reason: 'mock' } }), hints))
      .toBe('This needs the engine, and this preview has none.');
    expect(refusalSentence(new EngineError({ code: -32602, message: 'stale', data: null }), hints)).toBe('Try again. If the problem persists, check the log for details. stale');
    expect(refusalSentence(new Error('broken'), hints)).toBe('Try again. If the problem persists, check the log for details. broken');
  });

  it('of the frame that no table of the round holds are said in every language as the catalogues say theirs', () => {
    const tables = [[aiShellLabelsEn, aiShellHintsEn], [aiShellLabelsZh, aiShellHintsZh], [aiShellLabelsJa, aiShellHintsJa]] as const;
    for (const [labels, hints] of tables) {
      expect(Object.keys(labels).sort()).toEqual(['Master Settings', 'Show Tracker Controls', 'Subtitles and Transcription']);
      expect(Object.keys(hints)).toEqual(['Load a clip in the viewer to find its scene cuts.']);
      for (const label of Object.values(labels)) expect(label).not.toMatch(/[.。]$/);
      for (const said of [...Object.values(labels), ...Object.values(hints)]) expect(said.trim()).toBe(said);
    }
    expect(Object.values(aiShellHintsEn).every(said => said.endsWith('.'))).toBe(true);
    for (const said of [...Object.values(aiShellLabelsZh), ...Object.values(aiShellHintsZh)]) expect(said).toMatch(/[\u4e00-\u9fff]/);
    for (const said of Object.values(aiShellHintsZh)) expect(said.endsWith('。')).toBe(true);
    for (const said of [...Object.values(aiShellLabelsJa), ...Object.values(aiShellHintsJa)]) expect(said).toMatch(/[\u3040-\u30ff]/);
    for (const said of Object.values(aiShellHintsJa)) expect(said).toMatch(/(です|ます|ません|ください)。$/);
    expect([en, zhCN, ja].map(catalogue => shellWordsOf(catalogue).labels['Master Settings'])).toEqual(['Master Settings', '主设置', 'マスター設定']);
  });
});

// --- The video jobs that the studio follows.

/** A bridge of the test's for the jobs: it lists the jobs given, numbers the jobs asked, refuses a job of beats, and tells what the test tells. */
function jobsBridge(listed: unknown[] = []) {
  const listeners = new Set<(event: EngineEvent) => void>();
  let asked = 0;
  const call = vi.fn(async (method: string, params?: Record<string, unknown>) => {
    if (method === 'video.jobs') return { ok: true as const, result: { jobs: listed } };
    if (method === 'video.job') {
      if ((params?.job as { kind?: string } | undefined)?.kind === 'beats') {
        return { ok: false as const, error: { code: -32602, message: 'fields that the kind does not know', data: { reason: 'job_fields' } } };
      }
      asked += 1;
      return { ok: true as const, result: { job: `vj${asked}` } };
    }
    return { ok: true as const, result: {} };
  });
  const bridge = {
    call, onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;
  const tell = (event: EngineEvent) => act(() => { for (const listener of [...listeners]) listener(event); });
  return { bridge, call, tell };
}
const told = (method: string, params: Record<string, unknown>, session = 1): EngineEvent => ({ kind: 'notification', session, method, params });
const progress = (job: string, fields: Record<string, unknown>, session = 1) =>
  told('video.job.progress', { job, kind: 'transcribe', subject: { media: ['m1', 'm2'] }, stage: 'queued', share: 0, ...fields }, session);
const finished = (job: string, outcome: string, fields: Record<string, unknown> = {}) =>
  told('video.job.finished', { job, kind: 'transcribe', subject: { media: ['m1', 'm2'] }, outcome, ...fields });

/** The jobs of the studio on a bridge of the test's. */
async function followJobs(listed: unknown[] = []) {
  const given = jobsBridge(listed);
  const failures: unknown[] = [];
  const hook = renderHook(() => useVideoJobs({ bridge: given.bridge, session: 1, onFailure: (failure) => { failures.push(failure); } }));
  await settle();
  return { ...given, hook, failures };
}

describe('the video jobs that the studio follows', () => {
  it('ask the engine for the jobs of the project first, then follow each as its notifications tell it, whoever asked it', async () => {
    const given = await followJobs([{ job: 'vj7', kind: 'stems', subject: { media: 'm1' }, lane: 'cpu', state: 'running', stage: 'running_model', share: 0.25, own: true }]);
    expect(given.call.mock.calls[0][0]).toBe('video.jobs');
    expect(given.hook.result.current.jobs).toEqual([{
      job: 'vj7', kind: 'stems', subject: { media: 'm1' }, lane: 'cpu', state: 'running', stage: 'running_model', share: 0.25, own: true, outcome: null,
      cancelling: false,
    }]);
    // A job that the agent asked is told to every connection: it is followed from its first news.
    given.tell(progress('vj8', {}));
    expect(given.hook.result.current.jobs.map(each => [each.job, each.state, each.stage])).toEqual([['vj7', 'running', 'running_model'], ['vj8', 'queued', 'queued']]);
    given.tell(progress('vj8', { stage: 'recognising_speech', share: 0.5, eta: 90, done: [[0, 15]] }));
    expect(given.hook.result.current.jobs[1]).toMatchObject({ state: 'running', stage: 'recognising_speech', share: 0.5, eta: 90, done: [[0, 15]] });
    // The estimate is kept within a stage that tells none, and dropped with the stage; a share beyond the bounds is held within them.
    given.tell(progress('vj8', { stage: 'recognising_speech', share: 0.6 }));
    expect(given.hook.result.current.jobs[1].eta).toBe(90);
    given.tell(progress('vj8', { stage: 'aligning_words', share: 1.5 }));
    expect(given.hook.result.current.jobs[1]).toMatchObject({ stage: 'aligning_words', share: 1, eta: undefined });
    // News of the engine of another session is not this one's.
    given.tell(progress('vj9', {}, 2));
    expect(given.hook.result.current.jobs).toHaveLength(2);
    // A panel asks for the jobs of its subject: of media among those of a job, of a timeline.
    expect(given.hook.result.current.of({ media: 'm1' }).map(each => each.job)).toEqual(['vj7', 'vj8']);
    expect(given.hook.result.current.of({ media: 'm2' }).map(each => each.job)).toEqual(['vj8']);
    expect(given.hook.result.current.of({ timeline: 't1' })).toEqual([]);
  });

  it('end a job as the engine tells, show it for six seconds, and then let it go', async () => {
    vi.useFakeTimers();
    const given = await followJobs();
    const heard: string[] = [];
    act(() => { given.hook.result.current.onFinished(ended => { heard.push(`${ended.job} ${ended.outcome}`); }); });
    given.tell(progress('vj8', { stage: 'writing', share: 0.9 }));
    given.tell(finished('vj8', 'done', { revision: 12, result: { transcript: 'b'.repeat(64), language: 'en', words: 120, engine: 'whisper' } }));
    expect(given.hook.result.current.jobs[0]).toMatchObject({ state: 'ended', outcome: 'done', share: 1, revision: 12, result: { words: 120 } });
    expect(heard).toEqual(['vj8 done']);
    // News that comes after the end, out of its order, changes nothing.
    given.tell(progress('vj8', { stage: 'writing', share: 0.2 }));
    expect(given.hook.result.current.jobs[0]).toMatchObject({ outcome: 'done', share: 1 });
    act(() => { vi.advanceTimersByTime(ENDED_SHOWN_MS - 1); });
    expect(given.hook.result.current.jobs).toHaveLength(1);
    act(() => { vi.advanceTimersByTime(1); });
    expect(given.hook.result.current.jobs).toEqual([]);
    // One that ended is put away at once where it is dismissed.
    given.tell(finished('vj10', 'failed', { reason: 'model', result: { model: 'qwen3_asr_06b' } }));
    act(() => { vi.advanceTimersByTime(ENDED_SHOWN_MS * 2); });
    expect(given.hook.result.current.jobs[0]).toMatchObject({ job: 'vj10', outcome: 'failed' });
    act(() => { given.hook.result.current.dismiss('vj10'); });
    expect(given.hook.result.current.jobs).toEqual([]);
  });

  it('ask for a job at a revision, say a refusal, and cancel one', async () => {
    const given = await followJobs();
    let id: string | null = null;
    await act(async () => { id = await given.hook.result.current.ask({ kind: 'transcribe', media: 'm3' }, 5); });
    expect(id).toBe('vj1');
    expect(given.call.mock.calls.filter(([method]) => method === 'video.job').map(([, params]) => params)).toEqual([{ job: { kind: 'transcribe', media: 'm3' }, revision: 5 }]);
    expect(given.hook.result.current.jobs).toEqual([{
      job: 'vj1', kind: 'transcribe', subject: { media: 'm3' }, lane: null, state: 'queued', stage: 'queued', share: 0, own: false, outcome: null, cancelling: false,
    }]);
    await act(async () => { id = await given.hook.result.current.ask({ kind: 'beats', media: 'm3' }); });
    expect(id).toBeNull();
    expect(given.failures).toHaveLength(1);
    expect(refusalSentence(given.failures[0], en.hint.studio.videoAi)).toBe('The job was asked with settings that its kind does not take.');
    act(() => { given.hook.result.current.cancel('vj1'); });
    await settle();
    expect(given.call.mock.calls.filter(([method]) => method === 'video.job.cancel').map(([, params]) => params)).toEqual([{ job: 'vj1' }]);
    expect(given.hook.result.current.jobs[0].cancelling).toBe(true);
  });

  it('tell what a job asked is of before the engine says it: its media, its node, its timeline and clip, or nothing', () => {
    expect(subjectOfAsk({ kind: 'people', media: ['m1', 'm2'] })).toEqual({ media: ['m1', 'm2'] });
    expect(subjectOfAsk({ kind: 'speakers' })).toBeNull();
    expect(subjectOfAsk({ kind: 'speed_warp', timeline: 't1', clip: 'c1' })).toEqual({ timeline: 't1', clip: 'c1' });
    expect(subjectOfAsk({ kind: 'checkerboard', timeline: 't1', clips: ['a1'] })).toEqual({ timeline: 't1' });
    expect(subjectOfAsk({ kind: 'magic_mask', target: { grade: { level: 'clip', timeline: 't1', clip: 'c1' }, node: 'n2' }, direction: 'both', frame: 10 }))
      .toEqual({ timeline: 't1', clip: 'c1', node: 'n2' });
    expect(subjectOfAsk({ kind: 'depth', target: { fusion: { timeline: 't1', clip: 'c1', node: 'Depth1' } } })).toEqual({ timeline: 't1', clip: 'c1', node: 'Depth1' });
    expect(subjectOfAsk({ kind: 'depth', target: { grade: { level: 'pre_clip', group: 'g1' }, node: 'n1' } })).toBeNull();
    expect(subjectMatches({ timeline: 't1', clip: 'c1', node: 'n2' }, { timeline: 't1', clip: 'c1' })).toBe(true);
    expect(subjectMatches({ timeline: 't1', clip: 'c1', node: 'n2' }, { timeline: 't1', node: 'n3' })).toBe(false);
    expect(subjectMatches(null, {})).toBe(false);
  });

  it('keeps jobs of different tracks and transitions apart', () => {
    const pan = subjectOfAsk({ kind: 'audio_pan', timeline: 't1', track: 'A1', from: 0, to: 30, axis: 'x', point: [0.5, 0.5] });
    const cut = subjectOfAsk({ kind: 'smooth_cut', timeline: 't1', transition: 'x1' });
    expect(pan).toEqual({ timeline: 't1', track: 'A1' });
    expect(cut).toEqual({ timeline: 't1', transition: 'x1' });
    expect(subjectMatches(pan, { timeline: 't1', track: 'A1' })).toBe(true);
    expect(subjectMatches(pan, { timeline: 't1', track: 'A2' })).toBe(false);
    expect(subjectMatches(cut, { timeline: 't1', transition: 'x1' })).toBe(true);
    expect(subjectMatches(cut, { timeline: 't1', transition: 'x2' })).toBe(false);
    expect(subjectMatches({}, { track: 'A1' })).toBe(false);
  });
});

// --- The job bar.

const job = (fields: Partial<VideoJob>): VideoJob => ({
  job: 'vj1', kind: 'transcribe', subject: { media: 'm1' }, lane: 'gpu', state: 'running', stage: 'recognising_speech', share: 0.4, own: false,
  outcome: null, cancelling: false, ...fields,
});

describe('the job bar', () => {
  it('shows each job that runs with its kind, what it is of, its stage, how far it has come, the time left and Cancel', () => {
    const { ctx } = contextOf(projectOf(), [job({ eta: 150 }), job({ job: 'vj2', kind: 'stems', subject: { media: ['m1', 'm2', 'm3', 'm9'] }, cancelling: true })]);
    render(<VideoJobBar ctx={ctx} />);
    const [first, second] = [...document.querySelectorAll<HTMLElement>('[data-test="video-job"]')];
    expect(['video-job-kind', 'video-job-subject', 'video-job-stage', 'video-job-share', 'video-job-left'].map(name => one(name, first).textContent))
      .toEqual(['Transcribe', 'Interview', 'Recognizing speech', '40%', 'About 3 min left']);
    fireEvent.click(one('video-job-cancel', first));
    expect(ctx.jobs.cancel).toHaveBeenCalledWith('vj1');
    // Of several media, the first three are named; one being cancelled cannot be cancelled again, and has no estimate to say.
    expect([one('video-job-kind', second).textContent, one('video-job-subject', second).textContent]).toEqual(['AI Audio Separation', 'Interview, Poster, Song, …']);
    expect((one('video-job-cancel', second) as HTMLButtonElement).disabled).toBe(true);
    expect(second.querySelector('[data-test="video-job-left"]')).toBeNull();
  });

  it('shows a runtime diagnostic without offering to install an already installed model', () => {
    const { ctx } = contextOf(projectOf(), [job({
      state: 'ended', outcome: 'failed', reason: 'model_runtime', message: 'ONNX Runtime could not be loaded',
      result: { model: 'transnetv2' },
    })]);
    render(<VideoJobBar ctx={ctx} />);
    expect(one('video-job-why').textContent).toContain('ONNX Runtime could not be loaded');
    expect(one('video-job-why').textContent).not.toContain('not installed');
    expect(document.querySelector('[data-test="video-job-download"]')).toBeNull();
  });

  it('shows how a job ended and why it failed, names a model that is missing and opens the AI models panel at it', async () => {
    const { ctx, call } = contextOf(projectOf(), [
      job({ job: 'vj2', subject: { timeline: 't1', clip: 'c1' }, state: 'ended', outcome: 'failed', reason: 'model', result: { model: 'qwen3_asr_06b' } }),
      job({ job: 'vj3', state: 'ended', outcome: 'done', share: 1 }),
    ]);
    render(<VideoJobBar ctx={ctx} />);
    const [failed, done] = [...document.querySelectorAll<HTMLElement>('[data-test="video-job"]')];
    expect(['video-job-subject', 'video-job-outcome', 'video-job-why', 'video-job-model'].map(name => one(name, failed).textContent))
      .toEqual(['Main · Interview', 'Failed', 'A model that this needs is not installed.', 'qwen3_asr_06b']);
    await settle();
    // The title of the model, asked of the engine once.
    expect(one('video-job-model', failed).textContent).toBe('Qwen3-ASR 0.6B');
    expect(call.mock.calls.filter(([method]) => method === 'ai.models')).toHaveLength(1);
    expect(one('video-job-download', failed).textContent).toBe('AI models…');
    fireEvent.click(one('video-job-download', failed));
    expect(ctx.openSettings).toHaveBeenCalledWith('ai', 'qwen3_asr_06b');
    fireEvent.click(one('video-job-dismiss', failed));
    expect(ctx.jobs.dismiss).toHaveBeenCalledWith('vj2');
    expect([one('video-job-outcome', done).textContent, done.querySelector('[data-test="video-job-why"]'), done.querySelector('[data-test="video-job-cancel"]')])
      .toEqual(['Done', null, null]);
  });

  it('shows nothing where there is no job, and its words in the language of the page', () => {
    const empty = contextOf(projectOf(), []);
    const view = render(<VideoJobBar ctx={empty.ctx} />);
    expect(none('video-jobs')).toBe(true);
    view.unmount();
    const { ctx } = contextOf(projectOf(), [job({})]);
    render(<Words.Provider value={zhCN}><VideoJobBar ctx={ctx} /></Words.Provider>);
    expect([one('video-job-kind').textContent, one('video-job-stage').textContent, one('video-job-cancel').textContent]).toEqual(['转录', '正在识别语音', '取消']);
    expect(subjectName(projectOf(), { timeline: 't9' })).toBe('t9');
    expect(subjectName(projectOf(), null)).toBeNull();
  });
});

// --- The menus of AI Tools.

describe('the menus of AI Tools', () => {
  it('give the media pool the AI tools of the media chosen, each off where it has nothing to work on', async () => {
    const { ctx, asked } = contextOf();
    expect(poolAiItems(ctx, [])).toEqual([]);
    expect(poolAiItems(ctx, ['m9'])).toEqual([]);
    const items = poolAiItems(ctx, ['m1', 'm9']);
    expect(labelsOf(items)).toEqual(['Audio Transcription', 'Analyze clips for people', 'Audio Classification', 'Detect Music Beats',
      'Create New Timeline Using IntelliScript', 'Scene Cut Detector', 'People']);
    const transcription = itemOf(items, 'ai-transcription').items!;
    expect(transcription.map(each => [each.label, each.disabled ?? false])).toEqual([
      ['Transcribe', false], ['Clear Transcription', true], ['Open Transcription', false], ['Speaker Detection', true],
    ]);
    expect(itemOf(items, 'ai-classification').items!.map(each => [each.label, each.disabled ?? false])).toEqual([['Analyze', false], ['Clear Classification', true]]);
    itemOf(items, 'ai-transcribe').run!();
    itemOf(items, 'ai-classify').run!();
    itemOf(items, 'ai-people').run!();
    itemOf(items, 'ai-beats').run!();
    await settle();
    expect(asked).toEqual([
      { job: { kind: 'transcribe', media: 'm1' } }, { job: { kind: 'classify_sound', media: ['m1'] } }, { job: { kind: 'people', media: ['m1'] } },
      { job: { kind: 'beats', media: 'm1' } },
    ]);
    itemOf(items, 'ai-open-transcription').run!();
    itemOf(items, 'ai-intelliscript').run!();
    itemOf(items, 'ai-scene-detector').run!();
    itemOf(items, 'ai-people-window').run!();
    expect(vi.mocked(ctx.openWindow).mock.calls).toEqual([
      ['transcript', { subject: { media: ['m1'] } }], ['intelliscript', { media: ['m1'] }], ['scene_detect', { media: 'm1' }], ['people'],
    ]);
    // A still has no sound and no moving pictures: none of the tools has anything to work on but People.
    const stills = poolAiItems(ctx, ['m2']);
    expect(['ai-transcribe', 'ai-people', 'ai-classify', 'ai-beats', 'ai-intelliscript', 'ai-scene-detector', 'ai-people-window']
      .map(id => itemOf(stills, id).disabled ?? false)).toEqual([true, true, true, true, true, true, false]);
  });

  it('offer to take a transcript and a class of sound away where media chosen has them, and find the speakers of those transcribed', async () => {
    const { ctx, call } = contextOf(projectOf({ media: [{ ...media, ai: { transcript: transcribed, sound: { category: 'dialogue', model: 'yamnet/1' } } }, still, song] }));
    const items = poolAiItems(ctx, ['m1', 'm2', 'm3']);
    expect([itemOf(items, 'ai-clear-transcription').disabled, itemOf(items, 'ai-speaker-detection').disabled, itemOf(items, 'ai-clear-classification').disabled])
      .toEqual([false, false, false]);
    // Of the song alone, which has a class and no transcript, only the class can be taken away.
    const ofSong = poolAiItems(ctx, ['m3']);
    expect([itemOf(ofSong, 'ai-clear-transcription').disabled, itemOf(ofSong, 'ai-speaker-detection').disabled, itemOf(ofSong, 'ai-clear-classification').disabled])
      .toEqual([true, true, false]);
    itemOf(items, 'ai-clear-transcription').run!();
    await settle();
    expect(applied(call)).toEqual([[{ op: 'set_media_ai', id: 'm1', transcript: null }]]);
    itemOf(items, 'ai-speaker-detection').run!();
    await settle();
    expect(ctx.jobs.ask).toHaveBeenLastCalledWith({ kind: 'speakers', media: ['m1'] });
  });

  it('give the timeline the AI tools of the timeline and of the clips chosen on it, and SmartSwitch of a multicam clip', () => {
    const { ctx } = contextOf();
    expect(timelineAiItems(ctx, 't9', [])).toEqual([]);
    const items = timelineAiItems(ctx, 't1', ['a1']);
    expect(labelsOf(items)).toEqual(['Audio Transcription', 'Create Subtitles from Audio', 'Import Subtitles', 'Detect Scene Cuts', 'Remove Silence',
      'AI Checkerboard to New Tracks', 'Detect Music Beats']);
    expect(labelsOf(itemOf(items, 'ai-transcription').items!)).toEqual(['Transcribe', 'Transcribe Missing Clips', 'Open Transcription', 'Speaker Detection']);
    for (const id of ['ai-subtitles', 'ai-import-subtitles', 'ai-detect-cuts', 'ai-remove-silence', 'ai-checkerboard', 'ai-open-transcription']) itemOf(items, id).run!();
    expect(vi.mocked(ctx.openWindow).mock.calls).toEqual([
      ['subtitles', { timeline: 't1' }], ['import_subtitles', { timeline: 't1' }], ['detect_cuts', { timeline: 't1' }],
      ['remove_silence', { timeline: 't1', clips: ['a1'] }], ['checkerboard', { timeline: 't1', clips: ['a1'] }], ['transcript', { subject: { timeline: 't1' } }],
    ]);
    // The In and Out points of the page are what Create Subtitles from Audio and the Checkerboard work on, from In to the frame after Out.
    const marked = timelineAiItems(ctx, 't1', ['a1'], en.label.studio.videoAi, { in: 10, out: 50 });
    itemOf(marked, 'ai-subtitles').run!();
    itemOf(marked, 'ai-checkerboard').run!();
    expect(vi.mocked(ctx.openWindow).mock.calls.slice(-2)).toEqual([
      ['subtitles', { timeline: 't1', from: 10, to: 50 }], ['checkerboard', { timeline: 't1', clips: ['a1'], from: 10, to: 50 }],
    ]);
    // Without clips of sound chosen, Remove Silence and the Checkerboard have nothing to work on.
    const picture = timelineAiItems(ctx, 't1', ['c1']);
    expect([itemOf(picture, 'ai-remove-silence').disabled, itemOf(picture, 'ai-checkerboard').disabled, itemOf(picture, 'ai-beats').disabled]).toEqual([true, true, true]);
    expect(labelsOf(timelineAiItems(ctx, 't1', ['mc1'])).at(-1)).toBe('Multicam SmartSwitch');
    expect(multicamAiItems(ctx, 't1', 'c1')).toEqual([]);
    expect(multicamAiItems(ctx, 't9', 'mc1')).toEqual([]);
    const smart = multicamAiItems(ctx, 't1', 'mc1');
    expect(smart.map(each => [each.label, each.disabled])).toEqual([['Multicam SmartSwitch', false]]);
    smart[0].run!();
    expect(ctx.openWindow).toHaveBeenLastCalledWith('smart_switch', { timeline: 't1', clip: 'mc1' });
  });

  it('give the Fairlight page IntelliCut and its AI tools on the clips of sound chosen', async () => {
    const { ctx, asked } = contextOf();
    expect(fairlightAiItems(ctx, 't9', [])).toEqual([]);
    const items = fairlightAiItems(ctx, 't1', ['a1', 'a3', 'c1']);
    expect(labelsOf(items)).toEqual(['IntelliCut', 'AI Audio Assistant', 'Dialogue Matcher', 'Detect Music Beats', 'Voiceover…']);
    expect(labelsOf(itemOf(items, 'ai-intellicut').items!)).toEqual(['Remove Silence', 'AI Checkerboard to New Tracks']);
    itemOf(items, 'ai-remove-silence').run!();
    itemOf(items, 'ai-audio-assistant').run!();
    itemOf(items, 'ai-dialogue-matcher').run!();
    itemOf(items, 'ai-beats').run!();
    // Voiceover is placed on the track chosen, else on that of the first clip of sound chosen, else on a new one.
    itemOf(items, 'ai-voiceover').run!();
    itemOf(fairlightAiItems(ctx, 't1', ['a1'], undefined, null, 'A2'), 'ai-voiceover').run!();
    itemOf(fairlightAiItems(ctx, 't1', []), 'ai-voiceover').run!();
    await settle();
    expect(vi.mocked(ctx.openWindow).mock.calls).toEqual([
      ['remove_silence', { timeline: 't1', clips: ['a1', 'a3'] }], ['audio_assistant', { timeline: 't1' }], ['dialogue_matcher', { timeline: 't1', clips: ['a1', 'a3'] }],
      ['voiceover', { timeline: 't1', track: 'A1' }], ['voiceover', { timeline: 't1', track: 'A2' }], ['voiceover', { timeline: 't1' }],
    ]);
    expect(asked).toEqual([{ job: { kind: 'beats', media: 'm1' } }, { job: { kind: 'beats', media: 'm3' } }]);
    expect(itemOf(fairlightAiItems(ctx, 't1', []), 'ai-remove-silence').disabled).toBe(true);
  });

  it('give the header of a track of sound its Track Category, the one in force checked, and set another as one step', async () => {
    const { ctx, call } = contextOf(projectOf({ timelines: [main({ category: 'dialogue' }), angles] }));
    expect(trackAiItems(ctx, 't1', 'V1')).toEqual([]);
    expect(trackAiItems(ctx, 't1', 'A9')).toEqual([]);
    const [category] = trackAiItems(ctx, 't1', 'A1');
    expect(category.label).toBe('Track Category');
    expect(category.items!.map(each => [each.label, each.checked])).toEqual([['Dialogue', true], ['Music', false], ['Effects', false], ['Other', false], ['None', false]]);
    itemOf(category.items!, 'ai-track-category-dialogue').run!();
    itemOf(category.items!, 'ai-track-category-music').run!();
    await settle();
    itemOf(category.items!, 'ai-track-category-none').run!();
    await settle();
    expect(applied(call)).toEqual([
      [{ op: 'set_track_ai', timeline: 't1', track: 'A1', category: 'music' }], [{ op: 'set_track_ai', timeline: 't1', track: 'A1', category: null }],
    ]);
    expect(itemOf(trackAiItems(ctx, 't1', 'A2'), 'ai-track-category-none').checked).toBe(true);
    expect(trackAiItems(ctx, 't1', 'A2', zhCN.label.studio.videoAi)[0].label).toBe('轨道类别');
  });
});

// --- The windows of the AI tools.

/** The host of the windows on a session, with what opens and closes them. */
function Host({ ctx, session, held }: { ctx: AiContext; session: number; held: { now: AiWindowsHandle | null } }) {
  const windows = useAiWindows(session);
  held.now = windows;
  return <AiWindows ctx={ctx} windows={windows} />;
}

describe('the windows of the AI tools', () => {
  it('open each window and dialog by its name on what it is given, one of a name at a time, and none in another session', () => {
    const { ctx } = contextOf();
    const views = {
      transcript: vi.spyOn(Transcript, 'TranscriptWindow'),
      subtitles: vi.spyOn(Subtitles, 'SubtitlesDialog'),
      import_subtitles: vi.spyOn(ImportSubtitles, 'ImportSubtitles'),
      intelliscript: vi.spyOn(IntelliScript, 'IntelliScriptDialog'),
      remove_silence: vi.spyOn(RemoveSilence, 'RemoveSilenceDialog'),
      checkerboard: vi.spyOn(Checkerboard, 'CheckerboardDialog'),
      scene_detect: vi.spyOn(SceneDetect, 'SceneDetectWindow'),
      detect_cuts: vi.spyOn(DetectCuts, 'DetectCutsDialog'),
      people: vi.spyOn(People, 'PeopleWindow'),
      smart_switch: vi.spyOn(SmartSwitch, 'SmartSwitchDialog'),
      audio_assistant: vi.spyOn(AudioAssistant, 'AudioAssistantDialog'),
      dialogue_matcher: vi.spyOn(DialogueMatcher, 'DialogueMatcherDialog'),
      voiceover: vi.spyOn(Voiceover, 'VoiceoverDialog'),
    };
    const held: { now: AiWindowsHandle | null } = { now: null };
    const view = render(<Host ctx={ctx} session={1} held={held} />);
    const opened: [AiWindow, Record<string, unknown>, string][] = [
      ['transcript', { subject: { media: ['m1'] } }, 'transcript-window'],
      ['subtitles', { timeline: 't1' }, 'subtitles-dialog'],
      ['import_subtitles', { timeline: 't1' }, 'import-subtitles'],
      ['intelliscript', { media: ['m1', 'm3'] }, 'intelliscript-dialog'],
      ['remove_silence', { timeline: 't1', clips: ['a1'] }, 'remove-silence-dialog'],
      ['checkerboard', { timeline: 't1', clips: ['a1'] }, 'checkerboard-dialog'],
      ['scene_detect', { media: 'm1' }, 'scene-detect-window'],
      ['detect_cuts', { timeline: 't1' }, 'detect-cuts-dialog'],
      ['people', {}, 'people-window'],
      ['smart_switch', { timeline: 't1', clip: 'mc1' }, 'smart-switch-dialog'],
      ['audio_assistant', { timeline: 't1' }, 'audio-assistant-dialog'],
      ['dialogue_matcher', { timeline: 't1', clips: ['a1', 'a3'] }, 'dialogue-matcher-dialog'],
      ['voiceover', { timeline: 't1', track: 'A1' }, 'voiceover-dialog'],
    ];
    expect(opened.map(([name]) => name).sort()).toEqual([...AI_WINDOWS].sort());
    for (const [name, params, test] of opened) {
      act(() => { held.now!.openWindow(name, params); });
      expect(one(test), name).toBeTruthy();
      const props = views[name].mock.lastCall?.[0];
      expect(props, name).toMatchObject(params);
      expect(props?.ctx, name).toBe(ctx);
      expect(props?.onClose, name).toEqual(expect.any(Function));
    }
    expect(one('ai-windows').children).toHaveLength(opened.length);
    // Opened again, a window is opened anew on what it is given; without what it needs, it is not shown.
    act(() => { held.now!.openWindow('transcript', { subject: { timeline: 't1' } }); });
    expect(one('transcript-window').dataset.timeline).toBe('t1');
    act(() => { held.now!.openWindow('subtitles', {}); });
    expect(none('subtitles-dialog')).toBe(true);
    act(() => { held.now!.openWindow('smart_switch', { timeline: 't1', clip: 3 }); });
    expect(none('smart-switch-dialog')).toBe(true);
    act(() => { held.now!.close('people'); });
    expect(none('people-window')).toBe(true);
    view.rerender(<Host ctx={ctx} session={2} held={held} />);
    expect(held.now!.open).toEqual([]);
    expect(one('ai-windows').children).toHaveLength(0);
  });
});

// --- The places of the AI features on the pages.

describe('the places of the AI features on the pages', () => {
  it('offer the Scene Cut Detector of the media loaded and People above the viewer of the Media page, and nothing without the AI context', () => {
    const { ctx } = contextOf();
    const pool = <section data-test="a-pool" />;
    const monitor = <section data-test="a-monitor" />;
    const view = render(<AiContextOf.Provider value={ctx}><MediaPage pool={pool} monitor={monitor} /></AiContextOf.Provider>);
    const detector = one('scene-cut-detector') as HTMLButtonElement;
    expect([detector.disabled, detector.title]).toEqual([true, 'Load a clip in the viewer to find its scene cuts.']);
    fireEvent.click(one('open-people'));
    expect(ctx.openWindow).toHaveBeenLastCalledWith('people');
    view.rerender(<AiContextOf.Provider value={ctx}><MediaPage pool={pool} monitor={monitor} loaded="m1" /></AiContextOf.Provider>);
    fireEvent.click(one('scene-cut-detector'));
    expect(ctx.openWindow).toHaveBeenLastCalledWith('scene_detect', { media: 'm1' });
    view.rerender(<MediaPage pool={pool} monitor={monitor} loaded="m1" />);
    expect(none('media-page-ai')).toBe(true);
    expect([one('a-pool').parentElement, one('a-monitor').parentElement]).toEqual([document.querySelector('.media-page'), document.querySelector('.media-page')]);
  });

  it('mount the sections of one clip chosen in the Video and Audio tabs of the inspector, the Music Editor on a clip of music', () => {
    const project = projectOf();
    const { ctx } = contextOf(project);
    const inspector = (timeline: Timeline, clips: string[], given: AiContext | null = ctx) => <AiContextOf.Provider value={given}>
      <Inspector bridge={ctx.bridge} session={1} revision={7} timeline={timeline} media={project.media} clips={clips} transition={null} onSpeed={() => {}} />
    </AiContextOf.Provider>;
    const view = render(inspector(main(), ['c1']));
    expect(['motion-section', 'super-scale-section', 'smart-reframe'].map(name => one(name).dataset.clip)).toEqual(['c1', 'c1', 'c1']);
    view.rerender(inspector(main(), ['c1', 'c2']));
    expect(['motion-section', 'super-scale-section', 'smart-reframe'].map(none)).toEqual([true, true, true]);
    view.rerender(inspector(main(), ['a1']));
    expect([one('clip-sound-ai').dataset.clip, none('music-editor-section')]).toEqual(['a1', true]);
    // Of a song, or on a track whose Track Category is music, the Music Editor is there too.
    view.rerender(inspector(main(), ['a3']));
    expect(one('music-editor-section').dataset.clip).toBe('a3');
    view.rerender(inspector(main({ category: 'music' }), ['a1']));
    expect(one('music-editor-section').dataset.clip).toBe('a1');
    view.rerender(inspector(main(), ['a1'], null));
    expect([none('clip-sound-ai'), none('music-editor-section')]).toEqual([true, true]);
  });

  it('have the Project Settings open on Master Settings and Subtitles and Transcription, in the order of their sidebar', async () => {
    const call = vi.fn(async (method: string) => (method === 'luts.list' ? { ok: true, result: { roots: [], luts: [], truncated: false } } : { ok: true, result: {} }));
    const bridge = { call, onEvent: () => () => {} } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;
    render(<ProjectSettings bridge={bridge} project={projectOf()} onClose={() => {}} initialPanel="master" session={1} revision={7} />);
    await settle();
    const panels = [...document.querySelectorAll<HTMLElement>('[data-test^="settings-panel-"]')];
    expect(panels.map(each => each.dataset.test)).toEqual(['settings-panel-master', 'settings-panel-color', 'settings-panel-general', 'settings-panel-raw',
      'settings-panel-cache', 'settings-panel-subtitles', 'settings-panel-ai']);
    expect([panels[0].textContent, panels[5].textContent]).toEqual(['Master Settings', 'Subtitles and Transcription']);
    expect(one('master-panel')).toBeTruthy();
    fireEvent.click(one('settings-panel-subtitles'));
    expect(none('master-panel')).toBe(true);
    expect(within(one('subtitles-panel')).getAllByRole('region').map(each => each.getAttribute('aria-label')))
      .toEqual(['Subtitles', 'Transcription']);
    expect([isSettingsPanel('master'), isSettingsPanel('subtitles'), isSettingsPanel('ai'), isSettingsPanel('nothing')]).toEqual([true, true, true, false]);
  });
});

// --- The studio on an engine of the test's.

/** The studio on an engine that keeps the project of the tests, numbers the jobs asked, refuses the AI models, and tells what the test tells. */
async function studio(project: Project = projectOf()) {
  const listeners = new Set<(event: EngineEvent) => void>();
  const tell = (method: string, params: unknown) => act(() => { for (const listener of [...listeners]) listener({ kind: 'notification', session: 1, method, params }); });
  const state: TransportState = {
    monitor: 'timeline', timeline: null, frame: null, shown: null, last: null, speed: 1, playing: false, proxies: true, exact: true, sound: 'off', source: null, late: 0,
  } as TransportState;
  let jobs = 0;
  const bridge = {
    open: vi.fn(async () => {
      const said = { session: 1, project: 'F:/film/.clavilux/studio', owned: true, pid: 9, revision: 0 };
      for (const listener of [...listeners]) listener({ kind: 'opened', ...said });
      return said;
    }),
    call: vi.fn(async (method: string, params?: Record<string, unknown>) => {
      if (method === 'project.get') return { ok: true, result: { project, revision: 0, next_id: project.next_id } };
      if (method === 'media.thumbnail') return new Promise(() => {});
      if (method === 'transport.state') return { ok: true, result: params?.monitor === 'timeline' ? state : { ...state, monitor: 'source', media: null } };
      if (method === 'video.jobs') return { ok: true, result: { jobs: [] } };
      if (method === 'video.job') { jobs += 1; return { ok: true, result: { job: `vj${jobs}` } }; }
      if (method === 'ai.models') return { ok: false, error: { code: -32601, message: 'the replay has no ai.models', data: { reason: 'mock' } } };
      if (method === 'luts.list') return { ok: true, result: { roots: [], luts: [], truncated: false } };
      return { ok: true, result: {} };
    }),
    importFiles: vi.fn(async () => ({ ok: true, result: null })), viewRect: vi.fn(async () => {}), viewShow: vi.fn(async () => {}), close: vi.fn(async () => {}),
    onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  } as unknown as EngineBridge & { call: ReturnType<typeof vi.fn> };
  render(<Studio cwd="F:/film" engine={{ bridge, copy: new ProjectCopy(bridge), native: true }} language="en" onClose={() => {}} />);
  await settle();
  return { bridge, tell };
}
const item = (id: string) => document.querySelector<HTMLElement>(`[data-test="pool-item"][data-media="${id}"]`)!;

describe('the AI tools of the studio', () => {
  it('transcribe the media chosen from the tool bar of the pool, and show the job in the job bar from its asking to its end', async () => {
    const { bridge, tell } = await studio();
    expect(one('collections')).toBeTruthy();
    expect(one('media-page-ai')).toBeTruthy();
    const transcribe = one('transcribe-audio') as HTMLButtonElement;
    expect(transcribe.disabled).toBe(true);
    fireEvent.click(item('m1'));
    expect((one('transcribe-audio') as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(one('transcribe-audio'));
    await settle();
    expect(bridge.call.mock.calls.filter(([method]) => method === 'video.job').map(([, params]) => params)).toEqual([{ job: { kind: 'transcribe', media: 'm1' } }]);
    expect(['video-job-kind', 'video-job-subject', 'video-job-stage', 'video-job-share'].map(name => one(name).textContent)).toEqual(['Transcribe', 'Interview', 'Queued', '0%']);
    tell('video.job.progress', { job: 'vj1', kind: 'transcribe', subject: { media: 'm1' }, stage: 'recognising_speech', share: 0.5, eta: 30 });
    expect(['video-job-stage', 'video-job-share', 'video-job-left'].map(name => one(name).textContent)).toEqual(['Recognizing speech', '50%', 'Less than a minute left']);
    tell('video.job.finished', { job: 'vj1', kind: 'transcribe', subject: { media: 'm1' }, outcome: 'failed', reason: 'model',
      result: { model: 'qwen3_asr_06b', or: ['whisper_large_v3_turbo'] } });
    await settle();
    // The engine could not say the title of the model: it is named by its id, and AI models… opens the AI models panel.
    expect([one('video-job-outcome').textContent, one('video-job-model').textContent]).toEqual(['Failed', 'qwen3_asr_06b']);
    fireEvent.click(one('video-job-download'));
    await settle();
    expect(one('settings-panel-ai').getAttribute('aria-pressed')).toBe('true');
  });

  it('offer AI Tools in the right-click menu of the media pool, whose items ask their jobs', async () => {
    const { bridge } = await studio();
    fireEvent.contextMenu(item('m3'), { clientX: 40, clientY: 40 });
    const menu = screen.getByRole('menu', { name: 'Media menu' });
    fireEvent.click(within(menu).getByRole('menuitem', { name: 'AI Tools' }));
    const tools = screen.getByRole('menu', { name: 'AI Tools' });
    expect(within(tools).getAllByRole('menuitem').map(each => each.getAttribute('aria-label'))).toEqual(['Audio Transcription', 'Analyze clips for people',
      'Audio Classification', 'Detect Music Beats', 'Create New Timeline Using IntelliScript', 'Scene Cut Detector', 'People']);
    fireEvent.click(within(tools).getByRole('menuitem', { name: 'Detect Music Beats' }));
    await settle();
    expect(bridge.call.mock.calls.filter(([method]) => method === 'video.job').map(([, params]) => params)).toEqual([{ job: { kind: 'beats', media: 'm3' } }]);
  });
});

// --- The replay of the browser.

describe('the replay of the browser', () => {
  it('runs no video job, keeps no cache of AI, refuses every other method of video AI as the replay, and chooses no text file', async () => {
    const bridge = createMockEngine();
    expect(await bridge.call('video.jobs', {})).toEqual({ ok: true, result: { jobs: [] } });
    expect(await bridge.call('video.cache', {})).toEqual({ ok: true, result: { bytes: 0, room: 64 * 2 ** 30, kinds: [] } });
    for (const method of [
      'video.job', 'video.job.cancel', 'video.cache.clear', 'video.series', 'media.transcript', 'transcript.edit', 'transcript.export', 'transcript.import',
      'timeline.transcript', 'timeline.text_edit', 'subtitles.import', 'subtitles.export', 'scene.probabilities', 'scene.add_to_pool', 'people.list',
      'people.face', 'people.assign', 'people.reset', 'smart_bins.members', 'media.beats', 'video.nr_analyze', 'face.detect', 'sound.dialogue_profile',
      'sound.match_dialogue',
    ] as const) {
      const answer = await bridge.call(method, {});
      expect(answer.ok, method).toBe(false);
      expect(!answer.ok && answer.error.data, method).toEqual({ reason: 'mock' });
    }
    expect(await bridge.chooseTextFile?.({ language: 'en', kind: 'script' })).toEqual({ ok: true, result: null });
    expect(await bridge.saveTextFile?.({ language: 'en', kind: 'subtitles', name: 'Main.srt', text: '1\n' })).toEqual({ ok: true, result: null });
  });
});

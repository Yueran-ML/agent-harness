// @vitest-environment jsdom
/**
 * The speech pages of the studio (spec of 2026-11-28 §17.1, §17.6): the speech actions of the AI Tools menus, which ask their jobs
 * through the context and open their windows; Create Subtitles from Audio, Import Subtitles, IntelliScript, Remove Silence and AI
 * Checkerboard to New Tracks, which ask their jobs and follow them by the notifications of the engine; and the Subtitles and
 * Transcription panel of the Project Settings, which sends `set_project_ai`. None of these has been run yet.
 *
 * No bound below is a guess: every number that a test expects is one that it gave.
 */
import { act, cleanup, configure, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { Clip, ClipTrack, EngineEvent, Media, Project, SubtitleTrack } from '../src/studio/engine';
import type { AiContext } from '../src/studio/ai/context';
import {
  checkerboard, clearTranscription, createSubtitles, detectSpeakers, importSubtitles, intelliScript, jobNews, openTranscript, QUEUED,
  removeSilence, SUBTITLE_DEFAULTS, soundClips, subtitleSetupOf, transcribe, transcribeMissing, writtenSubtitleSetup,
} from '../src/studio/ai/actions/speech';
import { SubtitlesDialog } from '../src/studio/subtitles/SubtitlesDialog';
import { ImportSubtitles } from '../src/studio/subtitles/ImportSubtitles';
import { IntelliScriptDialog } from '../src/studio/ai/IntelliScriptDialog';
import { RemoveSilenceDialog } from '../src/studio/ai/RemoveSilenceDialog';
import { CheckerboardDialog } from '../src/studio/ai/CheckerboardDialog';
import { SubtitlesPanel } from '../src/studio/settings/SubtitlesPanel';
import { clip, media as interview, timeline } from './timeline-fixture';
import { likeABrowser } from './mounted';

// The studio marks what its tests find with `data-test`, as the other tests read it.
configure({ testIdAttribute: 'data-test' });

beforeEach(() => { likeABrowser(); localStorage.clear(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); });
const settle = () => act(async () => { for (let turn = 0; turn < 8; turn++) await Promise.resolve(); });

// --- A project: media transcribed, not transcribed, transcribed of another file, and without sound; a timeline of them.

const NOW = 'a'.repeat(64);
const transcript = (of: string, speakers = false) => ({
  digest: 'b'.repeat(64), language: 'en', engine: 'qwen3_asr_06b/1+qwen3_aligner_06b/1', of, ...(speakers ? { speakers: true } : {}),
});
const talk: Media = { ...interview, id: 'm1', identity: { ...interview.identity, digest: NOW }, ai: { transcript: transcript(NOW) } };
const fresh: Media = { ...interview, id: 'm2', name: 'Fresh', identity: { ...interview.identity, digest: 'c'.repeat(64) } };
const stale: Media = { ...interview, id: 'm3', name: 'Stale', identity: { ...interview.identity, digest: 'd'.repeat(64) }, ai: { transcript: transcript(NOW) } };
const silent: Media = { ...interview, id: 'm4', name: 'Picture', facts: { ...interview.facts, audio: null } };

const of = (id: string, media: string, start: number, fields: Partial<Clip> = {}): Clip =>
  clip(id, start, 100, { source: { kind: 'media', media, in: { ticks: 0, scale: 25 } }, ...fields });
const track = (id: string, kind: 'video' | 'audio', clips: Clip[], fields: Partial<ClipTrack> = {}): ClipTrack => ({
  id, kind, name: id.toUpperCase(), enabled: true, locked: false, clips, transitions: [], ...fields,
});
const subtitleTrack: SubtitleTrack = { id: 's1', kind: 'subtitle', name: 'ST1', enabled: true, locked: false, language: 'en', cues: [] };
const main = {
  ...timeline(),
  tracks: [
    track('v1', 'video', [of('p1', 'm1', 0, { link: 'L1' })]),
    track('a1', 'audio', [of('c1', 'm1', 0, { link: 'L1' }), of('c2', 'm2', 100)]),
    track('a2', 'audio', [of('c3', 'm3', 0)]),
    track('a3', 'audio', [of('c4', 'm2', 0)], { locked: true }),
    track('a4', 'audio', [of('c5', 'm4', 0)], { enabled: false }),
    subtitleTrack,
  ],
};
const project = (fields: Partial<Project> = {}): Project => ({
  schema: 6, next_id: 10, bins: [], groups: [], media: [talk, fresh, stale, silent], timelines: [main], ...fields,
});
const set = { max_line: 42, min_duration_ms: 2500, max_per_second: 20, lines: 2, gap_frames: 2, language: 'zh' } as const;

// --- What `ai.models` answers: the models of speech, those named installed.

const SPEECH_MODELS = ['silero_vad', 'qwen3_asr_06b', 'qwen3_aligner_06b', 'whisper_large_v3_turbo', 'campplus_zh_en'];
const listing = (installed: readonly string[]) => ({
  runtime: { available: true, device: 'cpu', wanted: 'cpu', loaded: null, cpu: null, gpu: { installed: false, version: null }, memory: { models: 0 } },
  runtimes: [],
  models: SPEECH_MODELS.map(id => ({
    id, version: '1', title: `Title of ${id}`, purpose: [], licence: 'MIT', source: '', memory: 0, files: [],
    state: installed.includes(id) ? 'installed' : 'missing', loaded: false,
  })),
});

/** A context of the AI windows as the shell gives one, with what each part of it was asked, and a way to tell notifications. */
function contextOf({ given = project(), installed = SPEECH_MODELS, ask, chooser = true, chosen }: {
  given?: Project;
  installed?: readonly string[];
  ask?: (job: unknown) => Promise<string | null>;
  chooser?: boolean;
  chosen?: { name: string; text: string } | null;
} = {}) {
  const listeners: ((event: EngineEvent) => void)[] = [];
  const call = vi.fn(async (method: string, _params?: Record<string, unknown>, _context?: unknown) => {
    if (method === 'ai.models') return { ok: true, result: listing(installed) };
    if (method === 'transaction.apply') return { ok: true, result: { revision: 6, done: [], next_id: 10 } };
    if (method === 'subtitles.import') return { ok: true, result: { revision: 6, track: 's2', cues: 1 } };
    return { ok: true, result: {} };
  });
  const chooseTextFile = vi.fn(async (_asked: { language: string; kind: string }) => ({
    ok: true, result: chosen === undefined ? { name: 'talk.zh.srt', text: '1\n00:00:01,000 --> 00:00:02,000\nHello there.\n' } : chosen,
  }));
  const bridge = {
    call,
    onEvent: (listener: (event: EngineEvent) => void) => {
      listeners.push(listener);
      return () => { listeners.splice(listeners.indexOf(listener), 1); };
    },
    ...(chooser ? { chooseTextFile } : {}),
  };
  const jobs = { jobs: [], ask: vi.fn(ask ?? (async () => 'vj7')), cancel: vi.fn() };
  const onProblem = vi.fn();
  const openWindow = vi.fn();
  const openSettings = vi.fn();
  const ctx = { bridge, session: 1, revision: 5, project: given, onProblem, openWindow, openSettings, jobs } as unknown as AiContext;
  const emit = (method: string, params: Record<string, unknown>) => act(() => {
    for (const listener of [...listeners]) listener({ kind: 'notification', session: 1, method, params });
  });
  return { ctx, call, chooseTextFile, jobs, onProblem, openWindow, openSettings, emit };
}

const input = (test: string) => screen.getByTestId(test) as HTMLInputElement;
const select = (test: string) => screen.getByTestId(test) as HTMLSelectElement;
const asked = (jobs: { ask: { mock: { calls: unknown[][] } } }) => jobs.ask.mock.calls.map(([job]) => job);

describe('the speech actions of the menus', () => {
  it('ask a transcription of each media chosen that holds sound, again of what is transcribed, and say so where none holds sound', () => {
    const { ctx, jobs, onProblem } = contextOf();
    transcribe(ctx, ['m1', 'm2', 'm4', 'gone']);
    expect(asked(jobs)).toEqual([{ kind: 'transcribe', media: 'm1', again: true }, { kind: 'transcribe', media: 'm2' }]);
    expect(onProblem).not.toHaveBeenCalled();

    transcribe(ctx, ['m4']);
    expect(jobs.ask).toHaveBeenCalledTimes(2);
    expect(onProblem).toHaveBeenCalledWith('None of the media chosen has sound to transcribe.');
  });

  it('transcribe the media of the clips of sound that have no transcript of their file as it is now, on the tracks that are on', () => {
    const { ctx, jobs } = contextOf();
    transcribeMissing(ctx, 't1');
    expect(asked(jobs)).toEqual([{ kind: 'transcribe', media: 'm2' }, { kind: 'transcribe', media: 'm3' }]);

    const quiet = { ...main, tracks: [track('a1', 'audio', [of('c1', 'm1', 0)])] };
    const done = contextOf({ given: project({ media: [talk, silent], timelines: [quiet] }) });
    transcribeMissing(done.ctx, 't1');
    expect(done.jobs.ask).not.toHaveBeenCalled();
    expect(done.onProblem).toHaveBeenCalledWith('Every clip of this timeline is transcribed already.');
  });

  it('clear the transcripts of the media chosen that have one, stale ones too, in one transaction', async () => {
    const { ctx, call, onProblem } = contextOf();
    clearTranscription(ctx, ['m1', 'm2', 'm3']);
    await settle();
    expect(call).toHaveBeenCalledWith('transaction.apply', {
      ops: [{ op: 'set_media_ai', id: 'm1', transcript: null }, { op: 'set_media_ai', id: 'm3', transcript: null }],
    }, { expectedSession: 1 });

    clearTranscription(ctx, ['m2']);
    expect(onProblem).toHaveBeenCalledWith('None of the media chosen has a transcription.');
  });

  it('find the speakers of the media chosen that are transcribed of their files as they are, in one job', () => {
    const { ctx, jobs, onProblem } = contextOf();
    detectSpeakers(ctx, ['m1', 'm2', 'm3']);
    expect(asked(jobs)).toEqual([{ kind: 'speakers', media: ['m1'] }]);

    detectSpeakers(ctx, ['m2']);
    expect(onProblem).toHaveBeenCalledWith('Transcribe the media first: speakers are found in its transcription.');
  });

  it('open the windows of speech with what each works on', () => {
    const { ctx, openWindow, onProblem } = contextOf();
    openTranscript(ctx, { media: ['m1'] });
    createSubtitles(ctx, 't1', { in: 10, out: 50 });
    createSubtitles(ctx, 't1', { in: 50, out: 50 });
    importSubtitles(ctx, 't1');
    intelliScript(ctx, ['m4', 'm2']);
    removeSilence(ctx, 't1', ['p1']);
    checkerboard(ctx, 't1', ['c1', 'c2'], { in: 0, out: 150 });
    expect(openWindow.mock.calls).toEqual([
      ['transcript', { subject: { media: ['m1'] } }],
      ['subtitles', { timeline: 't1', from: 10, to: 50 }],
      ['subtitles', { timeline: 't1' }],
      ['import_subtitles', { timeline: 't1' }],
      ['intelliscript', { media: ['m2'] }],
      ['remove_silence', { timeline: 't1', clips: ['c1'] }],
      ['checkerboard', { timeline: 't1', clips: ['c1', 'c2'], from: 0, to: 150 }],
    ]);
    expect(onProblem).not.toHaveBeenCalled();

    // A clip of a locked track is not cut, and media without sound has nothing to match a script with.
    removeSilence(ctx, 't1', ['c4']);
    intelliScript(ctx, ['m4']);
    expect(openWindow).toHaveBeenCalledTimes(7);
    expect(onProblem.mock.calls).toEqual([['Choose one or more clips of sound on the timeline.'], ['Choose media with sound in the media pool.']]);
  });

  it('take as clips of sound those chosen on audio tracks that are not locked, and those linked to a picture chosen', () => {
    expect(soundClips(main, ['p1', 'c3', 'c4']).map(each => each.id)).toEqual(['c1', 'c3']);
    expect(soundClips(null, ['c1'])).toEqual([]);
  });

  it('read the settings of the project, the defaults where it sets none, and write them as the engine writes them', () => {
    expect(subtitleSetupOf(project())).toEqual(SUBTITLE_DEFAULTS);
    expect(subtitleSetupOf(project({ ai: { subtitles: set } }))).toEqual(set);
    expect(writtenSubtitleSetup(SUBTITLE_DEFAULTS)).toEqual({ max_line: 60, min_duration_ms: 3000, max_per_second: 30, lines: 1, gap_frames: 0 });
    expect(writtenSubtitleSetup(set)).toEqual(set);
  });

  it('tell how a job goes from its notifications, how it ended, and nothing after its end', () => {
    const going = jobNews('video.job.progress', { job: 'vj1', stage: 'recognising', share: 0.4, eta: 30 }, undefined);
    expect(going).toEqual({ ...QUEUED, stage: 'recognising', share: 0.4, eta: 30 });
    expect(jobNews('video.job.progress', { job: 'vj1', share: 3 }, going ?? undefined)?.share).toBe(1);
    const failed = jobNews('video.job.finished', { job: 'vj1', outcome: 'failed', reason: 'model', result: { model: 'qwen3_asr_06b' } }, going ?? undefined);
    expect(failed).toEqual({ ...QUEUED, stage: 'recognising', share: 0.4, outcome: 'failed', reason: 'model', result: { model: 'qwen3_asr_06b' } });
    expect(jobNews('video.job.progress', { job: 'vj1', stage: 'writing', share: 0.9 }, failed ?? undefined)).toEqual(failed);
    expect(jobNews('video.job.finished', { job: 'vj1', outcome: 'done' }, going ?? undefined)?.share).toBe(1);
    expect(jobNews('photo.job.progress', { job: 'vj1' }, undefined)).toBeNull();
  });
});

describe('Create Subtitles from Audio', () => {
  it('starts from the settings of the project, asks the job with what is chosen, and shows its progress until the subtitles are made', async () => {
    const { ctx, jobs, emit } = contextOf({ given: project({ ai: { subtitles: set } }) });
    const onClose = vi.fn();
    render(<SubtitlesDialog ctx={ctx} onClose={onClose} timeline="t1" from={10} to={50} />);
    await settle();
    expect(input('subtitles-max-line').value).toBe('42');
    expect(select('subtitles-lines').value).toBe('2');
    expect(input('subtitles-gap').value).toBe('2');
    expect(select('subtitles-language').value).toBe('zh');
    expect(input('subtitles-in-out').checked).toBe(true);

    fireEvent.change(input('subtitles-max-line'), { target: { value: '30' } });
    fireEvent.click(screen.getByTestId('subtitles-create'));
    await settle();
    expect(asked(jobs)).toEqual([{ kind: 'subtitles', timeline: 't1', max_line: 30, lines: 2, gap_frames: 2, language: 'zh', from: 10, to: 50 }]);

    emit('video.job.progress', { job: 'vj7', kind: 'subtitles', subject: { timeline: 't1' }, stage: 'recognising', share: 0.5 });
    expect(screen.getByTestId('speech-stage').textContent).toBe('Recognising speech');
    expect(screen.getByTestId('speech-percent').textContent).toContain('50%');
    fireEvent.click(screen.getByTestId('subtitles-stop'));
    expect(jobs.cancel).toHaveBeenCalledWith('vj7');

    emit('video.job.finished', { job: 'vj7', kind: 'subtitles', subject: { timeline: 't1' }, outcome: 'done', result: { track: 's1', cues: 12 } });
    await settle();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('takes the whole timeline where the page gave no In and Out points, and Auto where the project sets no language', async () => {
    const { ctx, jobs } = contextOf();
    render(<SubtitlesDialog ctx={ctx} onClose={vi.fn()} timeline="t1" />);
    await settle();
    expect(input('subtitles-in-out').disabled).toBe(true);
    expect(input('subtitles-in-out').checked).toBe(false);
    expect(screen.getByTestId('subtitles-whole')).toBeTruthy();
    expect(select('subtitles-language').value).toBe('');

    fireEvent.click(screen.getByTestId('subtitles-create'));
    await settle();
    expect(asked(jobs)).toEqual([{ kind: 'subtitles', timeline: 't1', max_line: 60, lines: 1, gap_frames: 0 }]);
  });

  it('cannot be asked with a line length out of its bounds', async () => {
    const { ctx } = contextOf();
    render(<SubtitlesDialog ctx={ctx} onClose={vi.fn()} timeline="t1" />);
    fireEvent.change(input('subtitles-max-line'), { target: { value: '0' } });
    expect((screen.getByTestId('subtitles-create') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(input('subtitles-max-line'), { target: { value: '200' } });
    expect((screen.getByTestId('subtitles-create') as HTMLButtonElement).disabled).toBe(false);
  });

  it('says which models are missing where media of the timeline is not transcribed, and opens the AI models panel', async () => {
    const { ctx, openSettings } = contextOf({ installed: [] });
    render(<SubtitlesDialog ctx={ctx} onClose={vi.fn()} timeline="t1" />);
    await settle();
    const lines = screen.getAllByTestId('speech-model').map(each => each.textContent);
    expect(lines).toEqual([
      'Title of qwen3_asr_06b + Title of qwen3_aligner_06b or Title of whisper_large_v3_turbo',
      'Title of silero_vad',
    ]);
    fireEvent.click(screen.getByTestId('speech-models-download'));
    expect(openSettings).toHaveBeenCalledWith('ai');
  });

  it('says why a job failed, and offers the AI models panel where a model was missing', async () => {
    const { ctx, emit, openSettings } = contextOf();
    const onClose = vi.fn();
    render(<SubtitlesDialog ctx={ctx} onClose={onClose} timeline="t1" />);
    fireEvent.click(screen.getByTestId('subtitles-create'));
    await settle();
    emit('video.job.finished', { job: 'vj7', kind: 'subtitles', subject: { timeline: 't1' }, outcome: 'failed', reason: 'model', result: { model: 'qwen3_asr_06b' } });
    await settle();
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByTestId('speech-ended').getAttribute('data-outcome')).toBe('failed');
    expect(screen.getByTestId('speech-ended-text').textContent).toBe('Failed · A model that this needs is not installed.');
    fireEvent.click(screen.getByTestId('speech-ended-download'));
    expect(openSettings).toHaveBeenCalledWith('ai');
    // The form is there again, to be asked once more.
    expect(screen.getByTestId('subtitles-create')).toBeTruthy();
  });
});

describe('Import Subtitles', () => {
  it('asks for a file as it opens, and imports its text and its name into a new track', async () => {
    const { ctx, call, chooseTextFile } = contextOf();
    const onClose = vi.fn();
    render(<ImportSubtitles ctx={ctx} onClose={onClose} timeline="t1" />);
    await settle();
    expect(chooseTextFile).toHaveBeenCalledWith({ language: 'en', kind: 'subtitles' });
    expect(screen.getByTestId('import-subtitles-file').textContent).toBe('talk.zh.srt');

    fireEvent.click(screen.getByTestId('import-subtitles-import'));
    await settle();
    expect(call).toHaveBeenCalledWith('subtitles.import', {
      timeline: 't1', text: '1\n00:00:01,000 --> 00:00:02,000\nHello there.\n', name: 'talk.zh.srt',
    }, { expectedSession: 1 });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('puts the subtitles in place of those of a track chosen', async () => {
    const { ctx, call } = contextOf();
    render(<ImportSubtitles ctx={ctx} onClose={vi.fn()} timeline="t1" />);
    await settle();
    fireEvent.change(select('import-subtitles-into'), { target: { value: 's1' } });
    fireEvent.click(screen.getByTestId('import-subtitles-import'));
    await settle();
    expect(call.mock.calls.find(([method]) => method === 'subtitles.import')?.[1]).toMatchObject({ track: 's1', name: 'talk.zh.srt' });
  });

  it('closes where no file is chosen as it opens', async () => {
    const { ctx, call } = contextOf({ chosen: null });
    const onClose = vi.fn();
    render(<ImportSubtitles ctx={ctx} onClose={onClose} timeline="t1" />);
    await settle();
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(call.mock.calls.filter(([method]) => method === 'subtitles.import')).toEqual([]);
  });

  it('says so where the shell cannot choose a file', async () => {
    const { ctx } = contextOf({ chooser: false });
    render(<ImportSubtitles ctx={ctx} onClose={vi.fn()} timeline="t1" />);
    await settle();
    expect(screen.getByTestId('import-subtitles-problem').textContent).toBe('Files can be chosen only in the desktop app.');
    expect((screen.getByTestId('import-subtitles-import') as HTMLButtonElement).disabled).toBe(true);
  });
});

describe('Create New Timeline Using IntelliScript', () => {
  it('asks for the script as it opens, and asks the job of the media with sound, the script and the name given', async () => {
    const script = 'We came back late.\nNobody was there.\n';
    const { ctx, jobs, chooseTextFile } = contextOf({ chosen: { name: 'scene12.txt', text: script } });
    render(<IntelliScriptDialog ctx={ctx} onClose={vi.fn()} media={['m1', 'm4', 'm2']} />);
    await settle();
    expect(chooseTextFile).toHaveBeenCalledWith({ language: 'en', kind: 'script' });
    expect(screen.getByTestId('intelliscript-takes').textContent).toBe('2');
    expect(screen.getByTestId('intelliscript-file').textContent).toBe('scene12.txt');

    fireEvent.change(input('intelliscript-name'), { target: { value: '  Scene 12 ' } });
    fireEvent.click(screen.getByTestId('intelliscript-create'));
    await settle();
    expect(asked(jobs)).toEqual([{ kind: 'intelliscript', media: ['m1', 'm2'], script, name: 'Scene 12' }]);
  });

  it('leaves the name to the engine where none is given', async () => {
    const { ctx, jobs } = contextOf({ chosen: { name: 'scene12.txt', text: 'One line.' } });
    render(<IntelliScriptDialog ctx={ctx} onClose={vi.fn()} media={['m2']} />);
    await settle();
    fireEvent.click(screen.getByTestId('intelliscript-create'));
    await settle();
    expect(asked(jobs)).toEqual([{ kind: 'intelliscript', media: ['m2'], script: 'One line.' }]);
  });
});

describe('Remove Silence', () => {
  it('starts from the defaults of the job, with Ripple off, and asks it on the clips of sound chosen', async () => {
    const { ctx, jobs } = contextOf();
    render(<RemoveSilenceDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['p1', 'c3']} />);
    await settle();
    expect(screen.getByTestId('remove-silence-count').textContent).toBe('2');
    expect(input('remove-silence-threshold').value).toBe('-40');
    expect(input('remove-silence-pre-head').value).toBe('100');
    expect(input('remove-silence-post-tail').value).toBe('100');
    expect(input('remove-silence-minimum').value).toBe('500');
    expect(input('remove-silence-fades').checked).toBe(true);
    expect(input('remove-silence-ripple').checked).toBe(false);
    expect(input('remove-silence-by-level').checked).toBe(true);

    fireEvent.click(screen.getByTestId('remove-silence-remove'));
    await settle();
    expect(asked(jobs)).toEqual([{
      kind: 'remove_silence', timeline: 't1', clips: ['c1', 'c3'], by: 'level', threshold_db: -40, pre_head_ms: 100, post_tail_ms: 100,
      minimum_ms: 500, fades: true, ripple: false,
    }]);
  });

  it('finds silence by speech without a threshold, and ripples where asked', async () => {
    const { ctx, jobs } = contextOf();
    render(<RemoveSilenceDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c1']} />);
    await settle();
    fireEvent.click(screen.getByTestId('remove-silence-by-speech'));
    expect(input('remove-silence-threshold').disabled).toBe(true);
    fireEvent.change(input('remove-silence-pre-head'), { target: { value: '250' } });
    fireEvent.click(screen.getByTestId('remove-silence-fades'));
    fireEvent.click(screen.getByTestId('remove-silence-ripple'));
    fireEvent.click(screen.getByTestId('remove-silence-remove'));
    await settle();
    expect(asked(jobs)).toEqual([{
      kind: 'remove_silence', timeline: 't1', clips: ['c1'], by: 'speech', pre_head_ms: 250, post_tail_ms: 100, minimum_ms: 500,
      fades: false, ripple: true,
    }]);
  });

  it('says that finding speech needs its model where the media of a clip has no transcript', async () => {
    const { ctx } = contextOf({ installed: [] });
    render(<RemoveSilenceDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c2']} />);
    await settle();
    expect(screen.queryByTestId('speech-models')).toBeNull();
    fireEvent.click(screen.getByTestId('remove-silence-by-speech'));
    expect(screen.getAllByTestId('speech-model').map(each => each.textContent)).toEqual(['Title of silero_vad']);
  });
});

describe('AI Checkerboard to New Tracks', () => {
  it('asks the job on the clips chosen, shows the progress under Transcribing Audio, and Cancel stops it', async () => {
    const { ctx, jobs, emit } = contextOf();
    render(<CheckerboardDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c1', 'c2']} />);
    await settle();
    fireEvent.click(screen.getByTestId('checkerboard-start'));
    await settle();
    expect(asked(jobs)).toEqual([{ kind: 'checkerboard', timeline: 't1', clips: ['c1', 'c2'] }]);

    emit('video.job.progress', { job: 'vj7', kind: 'checkerboard', subject: { timeline: 't1' }, stage: 'speakers', share: 0.25, eta: 90 });
    expect(screen.getByTestId('speech-progress-title').textContent).toBe('Transcribing Audio');
    expect(screen.getByTestId('speech-stage').textContent).toBe('Speakers');
    expect(screen.getByTestId('speech-eta').textContent).toBe('Time left 1 min 30 s');
    fireEvent.click(screen.getByTestId('checkerboard-stop'));
    expect(jobs.cancel).toHaveBeenCalledWith('vj7');

    emit('video.job.finished', { job: 'vj7', kind: 'checkerboard', subject: { timeline: 't1' }, outcome: 'cancelled' });
    await settle();
    expect(screen.getByTestId('speech-ended-text').textContent).toBe('Cancelled · It was cancelled.');
    expect(screen.getByTestId('checkerboard-start')).toBeTruthy();
  });

  it('works on the In to Out range of the track of the clips where the page gave one, and only of one track', async () => {
    const { ctx, jobs } = contextOf();
    render(<CheckerboardDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c1', 'c2']} from={20} to={180} />);
    await settle();
    fireEvent.click(screen.getByTestId('checkerboard-range'));
    fireEvent.click(screen.getByTestId('checkerboard-start'));
    await settle();
    expect(asked(jobs)).toEqual([{ kind: 'checkerboard', timeline: 't1', track: 'a1', from: 20, to: 180 }]);
    cleanup();

    const two = contextOf();
    render(<CheckerboardDialog ctx={two.ctx} onClose={vi.fn()} timeline="t1" clips={['c1', 'c3']} from={20} to={180} />);
    await settle();
    expect(input('checkerboard-range').disabled).toBe(true);
    expect(screen.getByTestId('checkerboard-one-track')).toBeTruthy();
  });

  it('follows a job that ends before the engine has named it', async () => {
    let answer: (job: string | null) => void = () => {};
    const { ctx, emit } = contextOf({ ask: () => new Promise<string | null>((resolve) => { answer = resolve; }) });
    const onClose = vi.fn();
    render(<CheckerboardDialog ctx={ctx} onClose={onClose} timeline="t1" clips={['c1']} />);
    await settle();
    fireEvent.click(screen.getByTestId('checkerboard-start'));
    await settle();
    emit('video.job.finished', { job: 'vj9', kind: 'checkerboard', subject: { timeline: 't1' }, outcome: 'done', result: { tracks: ['a5'] } });
    expect(onClose).not.toHaveBeenCalled();
    await act(async () => { answer('vj9'); });
    await settle();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('says what models it needs: speakers where the media is transcribed without them, all of speech where it is not', async () => {
    const { ctx } = contextOf({ installed: ['qwen3_asr_06b', 'qwen3_aligner_06b'] });
    render(<CheckerboardDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c1']} />);
    await settle();
    expect(screen.getAllByTestId('speech-model').map(each => each.textContent)).toEqual(['Title of silero_vad', 'Title of campplus_zh_en']);
  });
});

describe('the Subtitles and Transcription panel', () => {
  const mount = (given: Project = project(), refuse = false) => {
    const onProblem = vi.fn();
    const call = vi.fn(async (method: string, _params?: Record<string, unknown>, _context?: unknown) => (refuse && method === 'transaction.apply'
      ? { ok: false, error: { code: -32001, message: 'refused', data: { reason: 'out_of_range' } } }
      : { ok: true, result: { revision: 6, done: [], next_id: 10 } }));
    render(<SubtitlesPanel bridge={{ call } as unknown as Pick<EngineBridge, 'call'>} session={1} revision={5} project={given} onProblem={onProblem} />);
    const sent = () => call.mock.calls.filter(([method]) => method === 'transaction.apply').map(([, params]) => params);
    return { call, onProblem, sent };
  };
  const commit = (test: string, value: string) => {
    fireEvent.change(input(test), { target: { value } });
    fireEvent.blur(input(test));
  };

  it('shows the settings of the project, the defaults where it sets none', () => {
    mount();
    expect(input('subtitles-max-line').value).toBe('60');
    expect(input('subtitles-min-duration').value).toBe('3');
    expect(input('subtitles-per-second').value).toBe('30');
    expect(select('subtitles-lines').value).toBe('1');
    expect(input('subtitles-gap').value).toBe('0');
    expect(select('subtitles-language').value).toBe('');
  });

  it('sends each change at once as the settings whole, on top of the one before, and nothing that changes nothing', async () => {
    const { sent } = mount();
    commit('subtitles-max-line', '42');
    await settle();
    fireEvent.change(select('subtitles-lines'), { target: { value: '2' } });
    await settle();
    commit('subtitles-gap', '0');
    commit('subtitles-min-duration', '2.5');
    await settle();
    fireEvent.change(select('subtitles-language'), { target: { value: 'ja' } });
    await settle();
    expect(sent()).toEqual([
      { ops: [{ op: 'set_project_ai', subtitles: { max_line: 42, min_duration_ms: 3000, max_per_second: 30, lines: 1, gap_frames: 0 } }] },
      { ops: [{ op: 'set_project_ai', subtitles: { max_line: 42, min_duration_ms: 3000, max_per_second: 30, lines: 2, gap_frames: 0 } }] },
      { ops: [{ op: 'set_project_ai', subtitles: { max_line: 42, min_duration_ms: 2500, max_per_second: 30, lines: 2, gap_frames: 0 } }] },
      { ops: [{ op: 'set_project_ai', subtitles: { max_line: 42, min_duration_ms: 2500, max_per_second: 30, lines: 2, gap_frames: 0, language: 'ja' } }] },
    ]);
  });

  it('sends no number out of its bounds', async () => {
    const { sent } = mount();
    commit('subtitles-max-line', '201');
    commit('subtitles-per-second', '0');
    commit('subtitles-gap', '1.5');
    await settle();
    expect(sent()).toEqual([]);
    expect(input('subtitles-max-line').value).toBe('60');
  });

  it('says what the engine refused, and shows the settings of the project again', async () => {
    const { onProblem } = mount(project(), true);
    commit('subtitles-max-line', '42');
    await settle();
    expect(onProblem).toHaveBeenCalledTimes(1);
    expect(input('subtitles-max-line').value).toBe('60');
  });
});

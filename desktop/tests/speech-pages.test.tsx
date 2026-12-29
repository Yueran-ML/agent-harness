// @vitest-environment jsdom
/**
 * The speech pages of the studio (spec of 2026-11-28 §17.1, §17.6): the speech actions of the AI Tools menus, which ask their jobs
 * through the context and open their windows; Create Subtitles from Audio, Import Subtitles, IntelliScript, Remove Silence and AI
 * Checkerboard to New Tracks, which ask their jobs and follow them among the jobs of the project, mounted in an AI context whose
 * jobs the shell's own `useVideoJobs` follows on a bridge of the test's; and the Subtitles and Transcription panel of the Project
 * Settings, which sends `set_project_ai`. None of these has been run yet.
 *
 * No bound below is a guess: every number that a test expects is one that it gave, or the words of the job bar for it (90 s
 * left is "About 2 min left": 1.5 minutes rounded).
 */
import { act, cleanup, configure, fireEvent, render, screen } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { Clip, ClipTrack, EngineEvent, Media, Project, SubtitleTrack } from '../src/studio/engine';
import type { AiContext } from '../src/studio/ai/context';
import { useVideoJobs, type VideoJobsHandle } from '../src/studio/ai/useVideoJobs';
import type { VideoJobAsk } from '../src/studio/videoAiEngine';
import {
  checkerboard, clearTranscription, createSubtitles, detectSpeakers, importSubtitles, intelliScript, openTranscript, removeSilence,
  SUBTITLE_DEFAULTS, soundClips, subtitleSetupOf, transcribe, transcribeMissing, writtenSubtitleSetup,
} from '../src/studio/ai/actions/speech';
import { SubtitlesDialog } from '../src/studio/subtitles/SubtitlesDialog';
import { ImportSubtitles } from '../src/studio/subtitles/ImportSubtitles';
import { IntelliScriptDialog } from '../src/studio/ai/IntelliScriptDialog';
import { RemoveSilenceDialog } from '../src/studio/ai/RemoveSilenceDialog';
import { CheckerboardDialog } from '../src/studio/ai/CheckerboardDialog';
import { SubtitlesPanel } from '../src/studio/settings/SubtitlesPanel';
import { clip, media as interview, timeline } from './timeline-fixture';
import { composing } from './composing';
import { likeABrowser } from './mounted';

// The studio marks what its tests find with `data-test`, as the other tests read it.
configure({ testIdAttribute: 'data-test' });

beforeEach(() => { likeABrowser(); localStorage.clear(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); });
const settle = () => act(async () => { for (let turn = 0; turn < 20; turn++) await Promise.resolve(); });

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
  runtime: { available: true, device: 'cpu' as const, wanted: 'cpu' as const, loaded: null, cpu: null, gpu: { installed: false, version: null }, memory: { models: 0 } },
  runtimes: [],
  models: SPEECH_MODELS.map(id => ({
    id, version: '1', title: `Title of ${id}`, purpose: [], licence: 'MIT', source: '', memory: 0, files: [],
    state: installed.includes(id) ? 'installed' as const : 'missing' as const, loaded: false,
  })),
});

/** The fake handle of the jobs that the actions of the menus are given: each ask is named `vj7`. */
function jobsOf() {
  const ask = vi.fn(async (_job: VideoJobAsk, _revision?: number): Promise<string | null> => 'vj7');
  const handle: VideoJobsHandle = { jobs: [], ask, cancel: vi.fn(), dismiss: vi.fn(), of: () => [], onFinished: () => () => {} };
  return { ask, handle };
}

/** A context of the actions of the menus, as the shell gives one, with what each part of it was asked. */
function actionsOf(given: Project = project()) {
  const call = vi.fn(async (_method: string, _params?: Record<string, unknown>, _context?: unknown) => ({ ok: true as const, result: {} }));
  const bridge = { call, onEvent: () => () => {} };
  const { ask, handle } = jobsOf();
  const onProblem = vi.fn();
  const openWindow = vi.fn();
  const ctx: AiContext = { bridge, session: 1, revision: 5, project: given, onProblem, openWindow, openSettings: vi.fn(), jobs: handle };
  const asked = () => ask.mock.calls.map(([job]) => job);
  return { ctx, call, ask, asked, onProblem, openWindow };
}

/**
 * The shell of a dialog of speech: a bridge of the test's (which answers `ai.models` with the models `installed`, names the job
 * that `video.job` asks by `naming`, and reads the file `chosen` where the shell can choose files), and a way to mount a dialog as
 * the windows of the studio mount it, in an AI context whose jobs the shell's `useVideoJobs` follows.
 */
function shellOf({ given = project(), installed = SPEECH_MODELS, naming = () => 'vj7', chooser = true, chosen, imported }: {
  given?: Project;
  installed?: readonly string[];
  naming?: () => string | Promise<string>;
  chooser?: boolean;
  chosen?: { name: string; text: string } | null;
  /** What `subtitles.import` answers: the track made, or the engine's refusal. */
  imported?: { refused: string };
} = {}) {
  const listeners = new Set<(event: EngineEvent) => void>();
  const models = { installed: [...installed] };
  const call = vi.fn(async (method: string, _params?: Record<string, unknown>, _context?: unknown) => {
    if (method === 'ai.models') return { ok: true as const, result: listing(models.installed) };
    if (method === 'video.jobs') return { ok: true as const, result: { jobs: [] } };
    if (method === 'video.job') return { ok: true as const, result: { job: await naming() } };
    if (method === 'subtitles.import' && imported !== undefined) {
      return { ok: false as const, error: { code: -32602, message: imported.refused, data: { reason: 'subtitles' } } };
    }
    if (method === 'subtitles.import') return { ok: true as const, result: { revision: 6, track: 's2', cues: 1 } };
    return { ok: true as const, result: {} };
  });
  const chooseTextFile = vi.fn(async (_asked: { language: string; kind: string }) => ({
    ok: true as const, result: chosen === undefined ? { name: 'talk.zh.srt', text: '1\n00:00:01,000 --> 00:00:02,000\nHello there.\n' } : chosen,
  }));
  const onEvent = (listener: (event: EngineEvent) => void) => {
    listeners.add(listener);
    return () => { listeners.delete(listener); };
  };
  const bridge = { call, onEvent, ...(chooser ? { chooseTextFile } : {}) };
  const onProblem = vi.fn();
  const openWindow = vi.fn();
  const openSettings = vi.fn();
  const shown: { jobs: VideoJobsHandle | null } = { jobs: null };
  const mount = (dialog: (ctx: AiContext) => ReactNode) => {
    function Hosted() {
      const jobs = useVideoJobs({ bridge, session: 1, onFailure: onProblem });
      shown.jobs = jobs;
      const ctx: AiContext = { bridge, session: 1, revision: 5, project: given, onProblem, openWindow, openSettings, jobs };
      return <>{dialog(ctx)}</>;
    }
    return render(<Hosted />);
  };
  const emit = (method: string, params: Record<string, unknown>) => act(() => {
    for (const listener of [...listeners]) listener({ kind: 'notification', session: 1, method, params });
  });
  const asked = () => call.mock.calls.filter(([method]) => method === 'video.job').map(([, params]) => params?.job);
  return { call, chooseTextFile, onProblem, openSettings, models, shown, mount, emit, asked };
}

const input = (test: string) => screen.getByTestId(test) as HTMLInputElement;
const select = (test: string) => screen.getByTestId(test) as HTMLSelectElement;
const button = (test: string) => screen.getByTestId(test) as HTMLButtonElement;

describe('the speech actions of the menus', () => {
  it('transcribe the media chosen that hold sound and have no transcript of their files as they are, and say so where none holds sound', () => {
    const { ctx, asked, onProblem, openWindow } = actionsOf();
    transcribe(ctx, ['m1', 'm2', 'm3', 'm4', 'gone']);
    expect(asked()).toEqual([{ kind: 'transcribe', media: 'm2' }, { kind: 'transcribe', media: 'm3' }]);
    expect(openWindow).not.toHaveBeenCalled();
    expect(onProblem).not.toHaveBeenCalled();

    transcribe(ctx, ['m4']);
    expect(asked()).toHaveLength(2);
    expect(onProblem).toHaveBeenCalledWith('None of the selected media has sound to transcribe.');
  });

  it('open the Transcription window where every media chosen is transcribed already, and transcribe none of it again', () => {
    const { ctx, ask, openWindow } = actionsOf();
    transcribe(ctx, ['m1', 'm4']);
    expect(ask).not.toHaveBeenCalled();
    expect(openWindow.mock.calls).toEqual([['transcript', { subject: { media: ['m1'] } }]]);
  });

  it('transcribe the media of the clips of sound that have no transcript of their file as it is now, on the tracks that are on', () => {
    const { ctx, asked } = actionsOf();
    transcribeMissing(ctx, 't1');
    expect(asked()).toEqual([{ kind: 'transcribe', media: 'm2' }, { kind: 'transcribe', media: 'm3' }]);

    const quiet = { ...main, tracks: [track('a1', 'audio', [of('c1', 'm1', 0)])] };
    const done = actionsOf(project({ media: [talk, silent], timelines: [quiet] }));
    transcribeMissing(done.ctx, 't1');
    expect(done.ask).not.toHaveBeenCalled();
    expect(done.onProblem).toHaveBeenCalledWith('Every clip of this timeline is transcribed already.');
  });

  it('clear the transcripts of the media chosen that have one, stale ones too, in one transaction', async () => {
    const { ctx, call, onProblem } = actionsOf();
    clearTranscription(ctx, ['m1', 'm2', 'm3']);
    await settle();
    expect(call).toHaveBeenCalledWith('transaction.apply', {
      ops: [{ op: 'set_media_ai', id: 'm1', transcript: null }, { op: 'set_media_ai', id: 'm3', transcript: null }],
    }, { expectedSession: 1 });

    clearTranscription(ctx, ['m2']);
    expect(onProblem).toHaveBeenCalledWith('None of the selected media has a transcription.');
  });

  it('find the speakers of the media chosen that are transcribed of their files as they are, in one job', () => {
    const { ctx, asked, onProblem } = actionsOf();
    detectSpeakers(ctx, ['m1', 'm2', 'm3']);
    expect(asked()).toEqual([{ kind: 'speakers', media: ['m1'] }]);

    detectSpeakers(ctx, ['m2']);
    expect(onProblem).toHaveBeenCalledWith('Transcribe the media first: speakers are found in its transcription.');
  });

  it('open the windows of speech with what each works on', () => {
    const { ctx, openWindow, onProblem } = actionsOf();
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
});

describe('Create Subtitles from Audio', () => {
  it('starts from the settings of the project, asks the job with what is chosen, and shows its progress until the subtitles are made', async () => {
    const { call, emit, asked, mount } = shellOf({ given: project({ ai: { subtitles: set } }) });
    const onClose = vi.fn();
    mount(ctx => <SubtitlesDialog ctx={ctx} onClose={onClose} timeline="t1" from={10} to={50} />);
    await settle();
    expect(input('subtitles-max-line').value).toBe('42');
    expect(select('subtitles-lines').value).toBe('2');
    expect(input('subtitles-gap').value).toBe('2');
    expect(select('subtitles-language').value).toBe('zh');
    expect(input('subtitles-in-out').checked).toBe(true);

    fireEvent.change(input('subtitles-max-line'), { target: { value: '30' } });
    fireEvent.click(button('subtitles-create'));
    await settle();
    expect(asked()).toEqual([{ kind: 'subtitles', timeline: 't1', max_line: 30, lines: 2, gap_frames: 2, language: 'zh', from: 10, to: 50 }]);
    // Asked and not told of yet, it is queued.
    expect(screen.getByTestId('speech-stage').textContent).toBe('Queued');

    emit('video.job.progress', { job: 'vj7', kind: 'subtitles', subject: { timeline: 't1' }, stage: 'recognising_speech', share: 0.5 });
    expect(screen.getByTestId('speech-stage').textContent).toBe('Recognizing speech');
    expect(screen.getByTestId('speech-percent').textContent).toContain('50%');
    fireEvent.click(button('subtitles-stop'));
    await settle();
    expect(call).toHaveBeenCalledWith('video.job.cancel', { job: 'vj7' }, { expectedSession: 1 });

    emit('video.job.finished', { job: 'vj7', kind: 'subtitles', subject: { timeline: 't1' }, outcome: 'done', result: { track: 's1', cues: 12 } });
    await settle();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('takes the whole timeline where the page gave no In and Out points, and Auto where the project sets no language', async () => {
    const { asked, mount } = shellOf();
    mount(ctx => <SubtitlesDialog ctx={ctx} onClose={vi.fn()} timeline="t1" />);
    await settle();
    expect(input('subtitles-in-out').disabled).toBe(true);
    expect(input('subtitles-in-out').checked).toBe(false);
    expect(screen.getByTestId('subtitles-whole')).toBeTruthy();
    expect(select('subtitles-language').value).toBe('');

    fireEvent.click(button('subtitles-create'));
    await settle();
    expect(asked()).toEqual([{ kind: 'subtitles', timeline: 't1', max_line: 32, lines: 2, gap_frames: 0 }]);
  });

  it('cannot be asked with a line length out of its bounds', async () => {
    const { asked, mount } = shellOf();
    mount(ctx => <SubtitlesDialog ctx={ctx} onClose={vi.fn()} timeline="t1" />);
    await settle();
    fireEvent.change(input('subtitles-max-line'), { target: { value: '0' } });
    expect(button('subtitles-create').disabled).toBe(true);
    fireEvent.click(button('subtitles-create'));
    await settle();
    expect(asked()).toEqual([]);
    fireEvent.change(input('subtitles-max-line'), { target: { value: '200' } });
    expect(button('subtitles-create').disabled).toBe(false);
  });

  it('says which models are missing where media of the timeline is not transcribed, and opens the AI models panel', async () => {
    const { openSettings, mount } = shellOf({ installed: [] });
    mount(ctx => <SubtitlesDialog ctx={ctx} onClose={vi.fn()} timeline="t1" />);
    await settle();
    const lines = screen.getAllByTestId('speech-model').map(each => each.textContent);
    expect(lines).toEqual([
      'Title of qwen3_asr_06b + Title of qwen3_aligner_06b or Title of whisper_large_v3_turbo',
      'Title of silero_vad',
    ]);
    expect(button('subtitles-create').disabled).toBe(true);
    fireEvent.click(screen.getByTestId('speech-models-download'));
    expect(openSettings).toHaveBeenCalledWith('ai', 'qwen3_asr_06b');
  });

  it('needs the models of speech only where a clip of the range that it works on has no transcript', async () => {
    const short = { ...main, tracks: [track('a1', 'audio', [of('c1', 'm1', 0), of('c2', 'm2', 100)])] };
    const { mount } = shellOf({ given: project({ timelines: [short] }), installed: [] });
    mount(ctx => <SubtitlesDialog ctx={ctx} onClose={vi.fn()} timeline="t1" from={0} to={100} />);
    await settle();
    // Between In and Out, only the clip of the media transcribed is heard.
    expect(screen.queryByTestId('speech-models')).toBeNull();
    fireEvent.click(input('subtitles-in-out'));
    expect(screen.getAllByTestId('speech-model')).toHaveLength(2);
  });

  it('asks again what is installed when the engine says that it changed, and then says nothing of what was missing', async () => {
    const { models, emit, mount } = shellOf({ installed: [] });
    mount(ctx => <SubtitlesDialog ctx={ctx} onClose={vi.fn()} timeline="t1" />);
    await settle();
    expect(screen.getByTestId('speech-models')).toBeTruthy();
    models.installed = [...SPEECH_MODELS];
    emit('ai.changed', {});
    await settle();
    expect(screen.queryByTestId('speech-models')).toBeNull();
  });

  it('says why a job failed, and offers the AI models panel where a model was missing', async () => {
    const { emit, openSettings, mount } = shellOf();
    const onClose = vi.fn();
    mount(ctx => <SubtitlesDialog ctx={ctx} onClose={onClose} timeline="t1" />);
    await settle();
    fireEvent.click(button('subtitles-create'));
    await settle();
    emit('video.job.finished', { job: 'vj7', kind: 'subtitles', subject: { timeline: 't1' }, outcome: 'failed', reason: 'model', result: { model: 'qwen3_asr_06b' } });
    await settle();
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByTestId('speech-ended').getAttribute('data-outcome')).toBe('failed');
    expect(screen.getByTestId('speech-ended-text').textContent).toBe('Failed · A model that this needs is not installed.');
    fireEvent.click(screen.getByTestId('speech-ended-download'));
    expect(openSettings).toHaveBeenCalledWith('ai', 'qwen3_asr_06b');
    // The form is there again, to be asked once more.
    expect(screen.getByTestId('subtitles-create')).toBeTruthy();
  });

  it('still says how a job ended once the jobs of the project have let it go', async () => {
    const { emit, shown, mount } = shellOf();
    mount(ctx => <SubtitlesDialog ctx={ctx} onClose={vi.fn()} timeline="t1" />);
    await settle();
    fireEvent.click(button('subtitles-create'));
    await settle();
    emit('video.job.finished', { job: 'vj7', kind: 'subtitles', subject: { timeline: 't1' }, outcome: 'failed', reason: 'no_speech' });
    await settle();
    await act(async () => { shown.jobs?.dismiss('vj7'); });
    await settle();
    expect(shown.jobs?.jobs).toEqual([]);
    expect(screen.getByTestId('speech-ended').getAttribute('data-outcome')).toBe('failed');
    expect(screen.getByTestId('speech-ended-text').textContent).toBe('Failed · No speech was found in the sound.');
  });
});

describe('Import Subtitles', () => {
  it('asks for a file as it opens, and imports its text and its name into a new track', async () => {
    const { call, chooseTextFile, mount } = shellOf();
    const onClose = vi.fn();
    mount(ctx => <ImportSubtitles ctx={ctx} onClose={onClose} timeline="t1" />);
    await settle();
    expect(chooseTextFile).toHaveBeenCalledWith({ language: 'en', kind: 'subtitles' });
    expect(screen.getByTestId('import-subtitles-file').textContent).toBe('talk.zh.srt');

    fireEvent.click(button('import-subtitles-import'));
    await settle();
    expect(call).toHaveBeenCalledWith('subtitles.import', {
      timeline: 't1', text: '1\n00:00:01,000 --> 00:00:02,000\nHello there.\n', name: 'talk.zh.srt',
    }, { expectedSession: 1 });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('puts the subtitles in place of those of a track chosen', async () => {
    const { call, mount } = shellOf();
    mount(ctx => <ImportSubtitles ctx={ctx} onClose={vi.fn()} timeline="t1" />);
    await settle();
    fireEvent.change(select('import-subtitles-into'), { target: { value: 's1' } });
    fireEvent.click(button('import-subtitles-import'));
    await settle();
    expect(call.mock.calls.find(([method]) => method === 'subtitles.import')?.[1]).toMatchObject({ track: 's1', name: 'talk.zh.srt' });
  });

  it('says what the engine refused, and stays open with the file', async () => {
    const { mount } = shellOf({ imported: { refused: 'no subtitle could be read' } });
    const onClose = vi.fn();
    mount(ctx => <ImportSubtitles ctx={ctx} onClose={onClose} timeline="t1" />);
    await settle();
    fireEvent.click(button('import-subtitles-import'));
    await settle();
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByTestId('import-subtitles-problem').textContent).toContain('no subtitle could be read');
    expect(button('import-subtitles-import').disabled).toBe(false);
  });

  it('closes where no file is chosen as it opens', async () => {
    const { call, mount } = shellOf({ chosen: null });
    const onClose = vi.fn();
    mount(ctx => <ImportSubtitles ctx={ctx} onClose={onClose} timeline="t1" />);
    await settle();
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(call.mock.calls.filter(([method]) => method === 'subtitles.import')).toEqual([]);
  });

  it('says so where the shell cannot choose a file', async () => {
    const { mount } = shellOf({ chooser: false });
    mount(ctx => <ImportSubtitles ctx={ctx} onClose={vi.fn()} timeline="t1" />);
    await settle();
    expect(screen.getByTestId('import-subtitles-problem').textContent).toBe('Files can be chosen only in the desktop app.');
    expect(button('import-subtitles-import').disabled).toBe(true);
  });
});

describe('Create New Timeline Using IntelliScript', () => {
  it('asks for the script as it opens, and asks the job of the media with sound, the script and the name given', async () => {
    const script = 'We came back late.\nNobody was there.\n';
    const { chooseTextFile, asked, mount } = shellOf({ chosen: { name: 'scene12.txt', text: script } });
    mount(ctx => <IntelliScriptDialog ctx={ctx} onClose={vi.fn()} media={['m1', 'm4', 'm2']} />);
    await settle();
    expect(chooseTextFile).toHaveBeenCalledWith({ language: 'en', kind: 'script' });
    expect(screen.getByTestId('intelliscript-takes').textContent).toBe('2');
    expect(screen.getByTestId('intelliscript-file').textContent).toBe('scene12.txt');

    fireEvent.change(input('intelliscript-name'), { target: { value: '  Scene 12 ' } });
    fireEvent.click(button('intelliscript-create'));
    await settle();
    expect(asked()).toEqual([{ kind: 'intelliscript', media: ['m1', 'm2'], script, name: 'Scene 12' }]);
    expect(screen.getByTestId('speech-progress-title').textContent).toBe('Transcribing Audio');
  });

  it('leaves the name to the engine where none is given, and closes once the timeline is made', async () => {
    const { asked, emit, mount } = shellOf({ chosen: { name: 'scene12.txt', text: 'One line.' } });
    const onClose = vi.fn();
    mount(ctx => <IntelliScriptDialog ctx={ctx} onClose={onClose} media={['m2']} />);
    await settle();
    fireEvent.click(button('intelliscript-create'));
    await settle();
    expect(asked()).toEqual([{ kind: 'intelliscript', media: ['m2'], script: 'One line.' }]);
    emit('video.job.finished', { job: 'vj7', kind: 'intelliscript', subject: { media: ['m2'] }, outcome: 'done', result: { timeline: 't2' } });
    await settle();
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe('Remove Silence', () => {
  it('starts from the defaults of the job, with Ripple off, and asks it on the clips of sound chosen', async () => {
    const { asked, mount } = shellOf();
    mount(ctx => <RemoveSilenceDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['p1', 'c3']} />);
    await settle();
    expect(screen.getByTestId('remove-silence-count').textContent).toBe('2');
    expect(input('remove-silence-threshold').value).toBe('-40');
    expect(input('remove-silence-pre-head').value).toBe('100');
    expect(input('remove-silence-post-tail').value).toBe('100');
    expect(input('remove-silence-minimum').value).toBe('500');
    expect(input('remove-silence-fades').checked).toBe(true);
    expect(input('remove-silence-ripple').checked).toBe(false);
    expect(input('remove-silence-by-level').checked).toBe(true);

    fireEvent.click(button('remove-silence-remove'));
    await settle();
    expect(asked()).toEqual([{
      kind: 'remove_silence', timeline: 't1', clips: ['c1', 'c3'], by: 'level', threshold_db: -40, pre_head_ms: 100, post_tail_ms: 100,
      minimum_ms: 500, fades: true, ripple: false,
    }]);
  });

  it('finds silence by speech without a threshold, and ripples where asked', async () => {
    const { asked, mount } = shellOf();
    mount(ctx => <RemoveSilenceDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c1']} />);
    await settle();
    fireEvent.click(screen.getByTestId('remove-silence-by-speech'));
    expect(input('remove-silence-threshold').disabled).toBe(true);
    fireEvent.change(input('remove-silence-pre-head'), { target: { value: '250' } });
    fireEvent.click(screen.getByTestId('remove-silence-fades'));
    fireEvent.click(screen.getByTestId('remove-silence-ripple'));
    fireEvent.click(button('remove-silence-remove'));
    await settle();
    expect(asked()).toEqual([{
      kind: 'remove_silence', timeline: 't1', clips: ['c1'], by: 'speech', pre_head_ms: 250, post_tail_ms: 100, minimum_ms: 500,
      fades: false, ripple: true,
    }]);
  });

  it('cannot be asked with a Minimum to Strip out of its bounds', async () => {
    const { asked, mount } = shellOf();
    mount(ctx => <RemoveSilenceDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c1']} />);
    await settle();
    fireEvent.change(input('remove-silence-minimum'), { target: { value: '-5' } });
    expect(button('remove-silence-remove').disabled).toBe(true);
    expect(input('remove-silence-minimum').getAttribute('aria-invalid')).toBe('true');
    fireEvent.click(button('remove-silence-remove'));
    await settle();
    expect(asked()).toEqual([]);
  });

  it('says that finding speech needs its model where the media of a clip has no transcript', async () => {
    const { mount } = shellOf({ installed: [] });
    mount(ctx => <RemoveSilenceDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c2']} />);
    await settle();
    expect(screen.queryByTestId('speech-models')).toBeNull();
    fireEvent.click(screen.getByTestId('remove-silence-by-speech'));
    expect(screen.getAllByTestId('speech-model').map(each => each.textContent)).toEqual(['Title of silero_vad']);
  });
});

describe('AI Checkerboard to New Tracks', () => {
  it('asks the job on the clips chosen, shows the progress under Transcribing Audio, and Cancel stops it', async () => {
    const { call, emit, asked, mount } = shellOf();
    mount(ctx => <CheckerboardDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c1', 'c2']} />);
    await settle();
    fireEvent.click(button('checkerboard-start'));
    await settle();
    expect(asked()).toEqual([{ kind: 'checkerboard', speaker_label: 'Speaker', timeline: 't1', clips: ['c1', 'c2'] }]);

    emit('video.job.progress', { job: 'vj7', kind: 'checkerboard', subject: { timeline: 't1' }, stage: 'speakers', share: 0.25, eta: 90 });
    expect(screen.getByTestId('speech-progress-title').textContent).toBe('Transcribing Audio');
    expect(screen.getByTestId('speech-stage').textContent).toBe('Speakers');
    expect(screen.getByTestId('speech-eta').textContent).toBe('About 2 min left');
    fireEvent.click(button('checkerboard-stop'));
    await settle();
    expect(call).toHaveBeenCalledWith('video.job.cancel', { job: 'vj7' }, { expectedSession: 1 });

    emit('video.job.finished', { job: 'vj7', kind: 'checkerboard', subject: { timeline: 't1' }, outcome: 'cancelled' });
    await settle();
    expect(screen.getByTestId('speech-ended-text').textContent).toBe('Canceled · It was canceled.');
    expect(screen.getByTestId('checkerboard-start')).toBeTruthy();
  });

  it('works on the In to Out range of the track of the clips where the page gave one, and only of one track', async () => {
    const first = shellOf();
    first.mount(ctx => <CheckerboardDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c1', 'c2']} from={20} to={180} />);
    await settle();
    fireEvent.click(screen.getByTestId('checkerboard-range'));
    fireEvent.click(button('checkerboard-start'));
    await settle();
    expect(first.asked()).toEqual([{ kind: 'checkerboard', speaker_label: 'Speaker', timeline: 't1', track: 'a1', from: 20, to: 180 }]);
    cleanup();

    const two = shellOf();
    two.mount(ctx => <CheckerboardDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c1', 'c3']} from={20} to={180} />);
    await settle();
    expect(input('checkerboard-range').disabled).toBe(true);
    expect(screen.getByTestId('checkerboard-one-track')).toBeTruthy();
    cleanup();

    // Opened on a track, the range is of that track.
    const named = shellOf();
    named.mount(ctx => <CheckerboardDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c1', 'c3']} from={20} to={180} track="a2" />);
    await settle();
    fireEvent.click(screen.getByTestId('checkerboard-range'));
    fireEvent.click(button('checkerboard-start'));
    await settle();
    expect(named.asked()).toEqual([{ kind: 'checkerboard', speaker_label: 'Speaker', timeline: 't1', track: 'a2', from: 20, to: 180 }]);
  });

  it('follows a job that ends before the engine has named it', async () => {
    let answer: (job: string) => void = () => {};
    const { emit, mount } = shellOf({ naming: () => new Promise<string>((resolve) => { answer = resolve; }) });
    const onClose = vi.fn();
    mount(ctx => <CheckerboardDialog ctx={ctx} onClose={onClose} timeline="t1" clips={['c1']} />);
    await settle();
    fireEvent.click(button('checkerboard-start'));
    await settle();
    emit('video.job.finished', { job: 'vj9', kind: 'checkerboard', subject: { timeline: 't1' }, outcome: 'done', result: { tracks: ['a5'] } });
    expect(onClose).not.toHaveBeenCalled();
    await act(async () => { answer('vj9'); });
    await settle();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('says what models it needs: speakers where the media is transcribed without them, all of speech where it is not', async () => {
    const { mount } = shellOf({ installed: ['qwen3_asr_06b', 'qwen3_aligner_06b'] });
    mount(ctx => <CheckerboardDialog ctx={ctx} onClose={vi.fn()} timeline="t1" clips={['c1']} />);
    await settle();
    expect(screen.getAllByTestId('speech-model').map(each => each.textContent)).toEqual(['Title of silero_vad', 'Title of campplus_zh_en']);
  });
});

describe('the Subtitles and Transcription panel', () => {
  const mount = (given: Project = project(), refuse = false) => {
    const onProblem = vi.fn();
    const call = vi.fn(async (method: string, _params?: Record<string, unknown>, _context?: unknown) => (refuse && method === 'transaction.apply'
      ? { ok: false as const, error: { code: -32001, message: 'refused', data: { reason: 'out_of_range' } } }
      : { ok: true as const, result: { revision: 6, done: [], next_id: 10 } }));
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

  it('shows the settings that the project sets', () => {
    mount(project({ ai: { subtitles: set } }));
    expect(input('subtitles-max-line').value).toBe('42');
    expect(input('subtitles-min-duration').value).toBe('2.5');
    expect(input('subtitles-per-second').value).toBe('20');
    expect(select('subtitles-lines').value).toBe('2');
    expect(input('subtitles-gap').value).toBe('2');
    expect(select('subtitles-language').value).toBe('zh');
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
    const setup = { max_line: 200, min_duration_ms: 3000, max_per_second: 30, lines: 1, gap_frames: 0 };
    expect(sent()).toEqual([
      { ops: [{ op: 'set_project_ai', subtitles: setup }] },
      { ops: [{ op: 'set_project_ai', subtitles: { ...setup, max_per_second: 1 } }] },
      { ops: [{ op: 'set_project_ai', subtitles: { ...setup, max_per_second: 1, gap_frames: 2 } }] },
    ]);
    expect(input('subtitles-max-line').value).toBe('200');
  });

  it('says what the engine refused, and shows the settings of the project again', async () => {
    const { onProblem } = mount(project(), true);
    commit('subtitles-max-line', '42');
    await settle();
    expect(onProblem.mock.calls).toEqual([[null], ['A setting is outside its allowed range. refused']]);
    expect(input('subtitles-max-line').value).toBe('60');
  });

  it('leaves Enter and Escape in a number to an input method that is putting it together', async () => {
    const { sent } = mount();
    fireEvent.change(input('subtitles-max-line'), { target: { value: '42' } });
    fireEvent.keyDown(input('subtitles-max-line'), composing('Enter'));
    await settle();
    expect(sent()).toEqual([]);
    fireEvent.keyDown(input('subtitles-max-line'), composing('Escape'));
    expect(input('subtitles-max-line').value).toBe('42');
    fireEvent.keyDown(input('subtitles-max-line'), { key: 'Enter' });
    await settle();
    expect(sent()).toEqual([{ ops: [{ op: 'set_project_ai', subtitles: { max_line: 42, min_duration_ms: 3000, max_per_second: 30, lines: 1, gap_frames: 0 } }] }]);
  });
});

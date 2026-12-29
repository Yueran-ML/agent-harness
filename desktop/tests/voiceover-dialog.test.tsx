// @vitest-environment jsdom
/**
 * The Voiceover dialog of the Fairlight page (`VoiceoverDialog`): a text spoken by Breeze TTS 2 with a saved voice, a description or
 * a part of a clip of the pool; the tick that a clone is the user's own voice or one they may use, asked at each take and cleared
 * after it, and sent only then; how a take goes, with Cancel; the take played, saved as a voice and placed at the playhead of the
 * timeline on the track chosen or a new one; and what it says where Breeze is not installed or not available. The shell is a fake.
 */
import { act, cleanup, configure, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { VoiceBridge } from '../src/bridge';
import type { AiContext } from '../src/studio/ai/context';
import type { Clip, ClipTrack, Media, Project, Timeline } from '../src/studio/engine';
import { rangeOf, seedOf, VoiceoverDialog } from '../src/studio/fairlight/ai/VoiceoverDialog';
import type { VoiceAnswer, VoiceEvent, VoiceSayAsked, VoiceTake } from '../src/studio/voiceModel';
import { likeABrowser } from './mounted';
import { clip, media } from './timeline-fixture';

configure({ testIdAttribute: 'data-test' });

beforeEach(() => {
  likeABrowser();
  URL.createObjectURL = vi.fn(() => 'blob:take');
  URL.revokeObjectURL = vi.fn();
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const settle = () => act(async () => { for (let turn = 0; turn < 10; turn++) await Promise.resolve(); });

// --- A project with an interview marked from 2 to 8 seconds, a still with no sound, and a timeline with a track of sound.

const interview: Media = { ...media, mark_in: { ticks: 50, scale: 25 }, mark_out: { ticks: 200, scale: 25 } };
const still: Media = { ...media, id: 'm2', name: 'Poster', facts: { ...media.facts, audio: null } };
const track = (id: string, kind: 'video' | 'audio', clips: Clip[], fields: Partial<ClipTrack> = {}): ClipTrack => ({
  id, kind, name: id, enabled: true, locked: false, clips, transitions: [], ...fields,
});
const main: Timeline = {
  id: 't1', name: 'Main', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000,
  grade: { nodes: [], links: [], output: null } as unknown as Timeline['grade'],
  tracks: [track('V1', 'video', [clip('c1')]), track('A1', 'audio', [clip('a1')]), track('A2', 'audio', [], { locked: true })],
};
const project: Project = { schema: 6, next_id: 10, bins: [], groups: [], media: [interview, still], timelines: [main] };
// What the interview's transcription says: two words from 2 to 3 seconds, and one after the part marked.
const words = [
  { start_us: 2_000_000, end_us: 2_400_000, text: '你好' }, { start_us: 2_400_000, end_us: 2_500_000, text: '，', joined: true },
  { start_us: 2_600_000, end_us: 3_000_000, text: 'world.' }, { start_us: 3_000_000, end_us: 4_000_000, text: '', silence: true },
  { start_us: 9_000_000, end_us: 9_500_000, text: 'Later' },
];
const TAKE: VoiceTake = { take: 'take-1', name: 'voiceover-20261209-070503.wav', seconds: 3.2 };

/**
 * The fake shell: Breeze stands as `status` says, the voices are those given, a take waits until the test ends it, and the engine
 * answers the playhead of the timeline monitor at frame 120 of `t1` and the transcription of the interview.
 */
function dialogOf({ status = { installed: true }, voices = [] as unknown[], withVoice = true, track: chosen }: {
  status?: Record<string, unknown>; voices?: unknown[]; withVoice?: boolean; track?: string;
} = {}) {
  const listeners = new Set<(event: VoiceEvent) => void>();
  let ended: (answer: VoiceAnswer<VoiceTake>) => void = () => {};
  const voice = {
    status: vi.fn(async (): Promise<VoiceAnswer> => ({ ok: true, result: {
      platform: 'wsl', url: 'http://127.0.0.1:7860', external: false, installed: false, running: false, idle_minutes: 5, port: 7860, problems: [], ...status,
    } })),
    settings: vi.fn(),
    install: vi.fn(),
    start: vi.fn(),
    stop: vi.fn(),
    uninstall: vi.fn(),
    voices: vi.fn(async (): Promise<VoiceAnswer> => ({ ok: true, result: { voices } })),
    saveVoice: vi.fn(async (): Promise<VoiceAnswer> => ({ ok: true, result: 'saved' })),
    deleteVoice: vi.fn(),
    say: vi.fn((_asked: VoiceSayAsked) => new Promise<VoiceAnswer<VoiceTake>>((resolve) => { ended = resolve; })),
    cancel: vi.fn(async () => true),
    jobs: vi.fn(async () => []),
    take: vi.fn(async () => new Uint8Array([82, 73, 70, 70])),
    place: vi.fn(async () => ({ ok: true as const, result: { revision: 8 } })),
    openLicence: vi.fn(),
    onEvent: vi.fn((listener: (event: VoiceEvent) => void) => {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    }),
  } satisfies VoiceBridge;
  const call = vi.fn(async (method: string) => {
    if (method === 'transport.state') return { ok: true as const, result: { monitor: 'timeline', timeline: 't1', frame: 120, playing: false } };
    if (method === 'media.transcript') return { ok: true as const, result: { media: 'm1', transcript: { words } } };
    return { ok: true as const, result: {} };
  });
  const ctx: AiContext = {
    bridge: { call, onEvent: () => () => {}, ...(withVoice ? { voice } : {}) } as unknown as AiContext['bridge'],
    session: 1, revision: 7, project, onProblem: vi.fn(), openWindow: vi.fn(), openSettings: vi.fn(), jobs: {} as AiContext['jobs'],
  };
  const onClose = vi.fn();
  render(<VoiceoverDialog ctx={ctx} onClose={onClose} timeline="t1" {...(chosen === undefined ? {} : { track: chosen })} />);
  const tell = (event: VoiceEvent) => act(() => { for (const listener of listeners) listener(event); });
  const end = async (answer: VoiceAnswer<VoiceTake>) => {
    await act(async () => { ended(answer); });
    await settle();
  };
  return { voice, call, ctx, onClose, tell, end };
}

const input = (name: string) => screen.getByTestId(name) as HTMLInputElement;
const button = (name: string) => screen.getByTestId(name) as HTMLButtonElement;
const type = (name: string, value: string) => fireEvent.change(screen.getByTestId(name), { target: { value } });

describe('the Voiceover dialog', () => {
  it('clones a voice from the part of a clip marked, its words filled in, only once the tick is given, which each take clears', async () => {
    const { voice, end } = dialogOf();
    await settle();
    expect(screen.getByTestId('voiceover-dialog').dataset.state).toBe('ready');
    // With no voice saved, a voice is described; a saved one cannot be chosen.
    expect(input('voiceover-mode-design').checked).toBe(true);
    expect(input('voiceover-mode-saved').disabled).toBe(true);
    type('voiceover-text', '大家好 [笑]');
    fireEvent.click(screen.getByTestId('voiceover-mode-clone'));
    // A clip without sound cannot be cloned from.
    expect([...(screen.getByTestId('voiceover-media') as HTMLSelectElement).options].map(option => option.value)).toEqual(['', 'm1']);
    type('voiceover-media', 'm1');
    await settle();
    expect([input('voiceover-start').value, input('voiceover-end').value]).toEqual(['2', '8']);
    expect(input('voiceover-transcript').value).toBe('你好， world.');
    expect(screen.getByTestId('voiceover-transcript-filled')).toBeTruthy();

    expect(input('voiceover-confirm').checked).toBe(false);
    expect(button('voiceover-generate').disabled).toBe(true);
    fireEvent.click(screen.getByTestId('voiceover-confirm'));
    expect(button('voiceover-generate').disabled).toBe(false);
    fireEvent.click(screen.getByTestId('voiceover-generate'));
    expect(voice.say).toHaveBeenCalledWith({
      text: '大家好 [笑]', reference: { media: 'm1', start: 2, end: 8, transcript: '你好， world.' }, seed: expect.any(Number), confirmed_clone: true,
    });
    expect(input('voiceover-confirm').checked).toBe(false);
    await end({ ok: true, result: TAKE });
    // The next take asks for the tick again.
    expect(button('voiceover-generate').disabled).toBe(true);
    fireEvent.click(screen.getByTestId('voiceover-confirm'));
    expect(button('voiceover-generate').disabled).toBe(false);
  });

  it('takes the words typed over those filled in, and no part of a clip longer than 15 seconds', async () => {
    const { voice } = dialogOf();
    await settle();
    type('voiceover-text', 'Hello');
    fireEvent.click(screen.getByTestId('voiceover-mode-clone'));
    type('voiceover-media', 'm1');
    await settle();
    type('voiceover-transcript', 'Hello, world.');
    expect(screen.queryByTestId('voiceover-transcript-filled')).toBeNull();
    fireEvent.click(screen.getByTestId('voiceover-confirm'));
    type('voiceover-end', '20');
    expect(button('voiceover-generate').disabled).toBe(true);
    type('voiceover-end', '6.5');
    fireEvent.click(screen.getByTestId('voiceover-generate'));
    expect(voice.say.mock.lastCall?.[0].reference).toEqual({ media: 'm1', start: 2, end: 6.5, transcript: 'Hello, world.' });
  });

  it('sends no tick for a voice that is described, nor for a saved one of a description, and asks it for a saved recording', async () => {
    const { voice, end } = dialogOf({ voices: [
      { name: 'Narrator', kind: 'design', instruction: 'A calm, deep voice.' }, { name: 'Me', kind: 'recording', transcript: 'a', seconds: 6 },
    ] });
    await settle();
    expect(input('voiceover-mode-saved').checked).toBe(true);
    expect((screen.getByTestId('voiceover-voice') as HTMLSelectElement).value).toBe('Narrator');
    expect(screen.queryByTestId('voiceover-confirm')).toBeNull();
    type('voiceover-text', 'Hello');
    type('voiceover-seed', '42');
    fireEvent.click(screen.getByTestId('voiceover-generate'));
    expect(voice.say).toHaveBeenLastCalledWith({ text: 'Hello', voice: 'Narrator', seed: 42 });
    await end({ ok: true, result: TAKE });
    // A take of a saved voice is no new voice to save.
    expect(screen.queryByTestId('voiceover-save-row')).toBeNull();

    type('voiceover-voice', 'Me');
    expect(button('voiceover-generate').disabled).toBe(true);
    fireEvent.click(screen.getByTestId('voiceover-confirm'));
    fireEvent.click(screen.getByTestId('voiceover-generate'));
    expect(voice.say).toHaveBeenLastCalledWith({ text: 'Hello', voice: 'Me', seed: 42, confirmed_clone: true });
    await end({ ok: false, error: { code: 'clone_unconfirmed', message: 'Confirm it.' } });
    expect(screen.getByTestId('voiceover-problem').textContent).toBe("Confirm that this is your own voice, or that you have the speaker's permission.");

    fireEvent.click(screen.getByTestId('voiceover-mode-design'));
    type('voiceover-instruction', 'A bright young voice.');
    type('voiceover-seed', '-1');
    expect(button('voiceover-generate').disabled).toBe(true);
    // An empty seed is a random one, which the page picks at each take and shows beside the take.
    vi.spyOn(Math, 'random').mockReturnValue(0.25);
    type('voiceover-seed', '');
    fireEvent.click(screen.getByTestId('voiceover-generate'));
    expect(voice.say).toHaveBeenLastCalledWith({ text: 'Hello', instruction: 'A bright young voice.', seed: 2 ** 30 });
    expect(input('voiceover-seed').value).toBe('');
    await end({ ok: true, result: TAKE });
    expect(screen.getByTestId('voiceover-take-seed').textContent).toBe(`Seed ${2 ** 30}`);
  });

  it('shows the sentences and seconds made with Cancel, and says that a take was cancelled', async () => {
    const { voice, tell, end } = dialogOf();
    await settle();
    type('voiceover-text', 'One. Two. Three.');
    type('voiceover-instruction', 'Warm.');
    fireEvent.click(screen.getByTestId('voiceover-generate'));
    expect(screen.getByTestId('voiceover-progress-text').textContent).toBe('Speaking');
    expect(input('voiceover-text').disabled).toBe(true);
    tell({ job: 'say', state: 'running', progress: { step: 'say', sentence: 1, sentences: 3, seconds: 2.5 } });
    expect(screen.getByTestId('voiceover-progress-text').textContent).toBe('Speaking · Sentence 1 of 3 · 2.5 s of speech');
    // How an install goes is not the take's.
    tell({ job: 'install', state: 'running', progress: { step: 'weights', done: 1, total: 2 } });
    expect(screen.getByTestId('voiceover-progress-text').textContent).toBe('Speaking · Sentence 1 of 3 · 2.5 s of speech');
    expect(screen.queryByTestId('voiceover-generate')).toBeNull();
    fireEvent.click(screen.getByTestId('voiceover-cancel'));
    expect(voice.cancel).toHaveBeenCalledWith('say');
    await end({ ok: false, error: { code: 'cancelled', message: 'It was cancelled.' } });
    expect(screen.queryByTestId('voiceover-progress')).toBeNull();
    expect(screen.getByTestId('voiceover-note').textContent).toBe('Generating was canceled.');
    expect(screen.queryByTestId('voiceover-take')).toBeNull();
  });

  it('plays the take, saves a described voice with its seed, and places the take at the playhead as one call', async () => {
    const { voice, call, end } = dialogOf({ track: 'A1' });
    await settle();
    type('voiceover-text', 'Hello');
    type('voiceover-instruction', 'Warm.');
    type('voiceover-seed', '7');
    fireEvent.click(screen.getByTestId('voiceover-generate'));
    await end({ ok: true, result: TAKE });
    expect(voice.take).toHaveBeenCalledWith('take-1');
    expect((screen.getByTestId('voiceover-preview') as HTMLAudioElement).getAttribute('src')).toBe('blob:take');
    expect(screen.getByTestId('voiceover-take').textContent).toContain('3.2 s of speech');

    expect(button('voiceover-save').disabled).toBe(true);
    type('voiceover-save-name', 'Warm one');
    fireEvent.click(screen.getByTestId('voiceover-save'));
    await settle();
    expect(voice.saveVoice).toHaveBeenCalledWith({ name: 'Warm one', instruction: 'Warm.', seed: 7 });
    expect(screen.getByTestId('voiceover-note').textContent).toBe('The voice is saved.');

    // The track chosen on the page is offered first; a locked one cannot be chosen.
    const tracks = screen.getByTestId('voiceover-track') as HTMLSelectElement;
    expect(tracks.value).toBe('A1');
    expect([...tracks.options].map(option => [option.value, option.disabled])).toEqual([['A1', false], ['A2', true], ['', false]]);
    const overwrite = vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true);
    fireEvent.click(screen.getByTestId('voiceover-place'));
    await settle();
    expect(voice.place).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId('voiceover-place'));
    await settle();
    expect(overwrite).toHaveBeenCalledTimes(2);
    expect(call).toHaveBeenCalledWith('transport.state', { monitor: 'timeline' }, { expectedSession: 1 });
    expect(voice.place).toHaveBeenLastCalledWith({ take: 'take-1', timeline: 't1', track: 'A1', at: 120, revision: 7, name: 'Voiceover' });
    expect(screen.getByTestId('voiceover-note').textContent).toBe('The voiceover is placed at the playhead.');
    type('voiceover-track', '');
    fireEvent.click(screen.getByTestId('voiceover-place'));
    await settle();
    expect(voice.place).toHaveBeenLastCalledWith({ take: 'take-1', timeline: 't1', track: null, at: 120, revision: 7, name: 'Voiceover' });
  });

  it('saves a cloned voice with its part of the clip only with the tick given again', async () => {
    const { voice, end } = dialogOf();
    await settle();
    type('voiceover-text', 'Hello');
    fireEvent.click(screen.getByTestId('voiceover-mode-clone'));
    type('voiceover-media', 'm1');
    await settle();
    fireEvent.click(screen.getByTestId('voiceover-confirm'));
    fireEvent.click(screen.getByTestId('voiceover-generate'));
    await end({ ok: true, result: TAKE });
    type('voiceover-save-name', 'Interviewee');
    expect(button('voiceover-save').disabled).toBe(true);
    fireEvent.click(screen.getByTestId('voiceover-confirm'));
    fireEvent.click(screen.getByTestId('voiceover-save'));
    expect(voice.saveVoice).toHaveBeenCalledWith({
      name: 'Interviewee', reference: { media: 'm1', start: 2, end: 8, transcript: '你好， world.' }, confirmed_clone: true,
    });
    expect(input('voiceover-confirm').checked).toBe(false);
  });

  it('says that Breeze is not installed, with a way to the Voice section of the settings, and generates nothing', async () => {
    const { voice, ctx, onClose } = dialogOf({ status: { installed: false } });
    await settle();
    expect(screen.getByTestId('voiceover-dialog').dataset.state).toBe('not-installed');
    expect(screen.getByTestId('voiceover-not-installed').textContent)
      .toContain('Breeze TTS 2 is not installed. Install it in the Voice section of the settings.');
    type('voiceover-text', 'Hello');
    type('voiceover-instruction', 'Warm.');
    expect(button('voiceover-generate').disabled).toBe(true);
    fireEvent.click(screen.getByTestId('voiceover-open-settings'));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(ctx.openSettings).toHaveBeenCalledWith('ai', 'voice');
    expect(voice.say).not.toHaveBeenCalled();
    expect(screen.getByTestId('voiceover-footnote').textContent).toBe('Generated speech may be used for non-commercial purposes only (Breeze license).');
  });

  it('generates with a server of the user\'s own though nothing is installed, and says where voice is not available', async () => {
    dialogOf({ status: { installed: false, external: true, url: 'http://192.168.1.20:7860' } });
    await settle();
    expect(screen.getByTestId('voiceover-dialog').dataset.state).toBe('ready');
    cleanup();

    dialogOf({ status: { platform: 'unsupported', problems: [{ code: 'unsupported', message: '' }] } });
    await settle();
    expect(screen.getByTestId('voiceover-dialog').dataset.state).toBe('unsupported');
    expect(screen.getByTestId('voiceover-unavailable').textContent).toContain('Voice generation is not available on this system.');
    expect(screen.getByTestId('voiceover-open-settings')).toBeTruthy();
    cleanup();

    dialogOf({ withVoice: false });
    expect(screen.getByTestId('voiceover-dialog').dataset.state).toBe('unsupported');
    expect(screen.queryByTestId('voiceover-generate')).toBeNull();
  });
});

describe('what the Voiceover dialog takes as typed', () => {
  it('takes an empty seed as a random one and refuses one that is no whole number of 32 bits', () => {
    expect([seedOf(''), seedOf('0'), seedOf('4294967295'), seedOf('4294967296'), seedOf('-1'), seedOf('1.5'), seedOf('x')])
      .toEqual([undefined, 0, 4294967295, null, null, null, null]);
  });

  it('takes a part of a clip that lies in it, in order, and is at most 15 seconds long', () => {
    expect(rangeOf('2', '8', media)).toEqual({ start: 2, end: 8 });
    expect(rangeOf('0', '15', media)).toEqual({ start: 0, end: 15 });
    expect([rangeOf('0', '15.5', media), rangeOf('8', '2', media), rangeOf('', '2', media), rangeOf('1', '2', undefined)]).toEqual([null, null, null, null]);
    expect(rangeOf('3990', '4001', media)).toBeNull();
  });
});

// @vitest-environment jsdom
/**
 * The Voice section of the AI models panel (`VoiceSettings`): Breeze TTS 2 as the program says it stands, with its platform, the
 * distribution of WSL, the graphics card and each problem said with what to do; the licence, which is accepted before Install; an
 * install that shows its step and its bytes, is cancelled and said to go on where it stopped; an install that is there, its server
 * stopped and itself uninstalled after a question; the minutes after which the server stops; the user's own server, with which
 * nothing is installed; and a system where voice is not available. The shell is a fake: nothing of Breeze is run.
 */
import { act, cleanup, configure, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge, VoiceBridge } from '../src/bridge';
import { AiModels } from '../src/studio/settings/AiModels';
import { VoiceSettings } from '../src/studio/settings/VoiceSettings';
import type { VoiceAnswer, VoiceEvent, VoiceJobRunning, VoiceSettingsChange } from '../src/studio/voiceModel';
import { likeABrowser } from './mounted';

configure({ testIdAttribute: 'data-test' });

beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const settle = () => act(async () => { for (let turn = 0; turn < 8; turn++) await Promise.resolve(); });

/** What `status` says of a computer with WSL, two distributions, a card with 10 of its 12 GB free, and nothing installed yet. */
function statusOf(given: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    platform: 'wsl', distros: ['Ubuntu', 'Debian'], distro: 'Ubuntu', url: 'http://127.0.0.1:7860', external: false, installed: false, running: false,
    gpu: { name: 'NVIDIA GeForce RTX 4070', total_mib: 12288, free_mib: 10240 }, idle_minutes: 5, port: 7860,
    problems: [{ code: 'not_installed', message: 'Breeze is not installed.' }], ...given,
  };
}

/**
 * The voice of a fake shell, whose program answers `status` with what the test sets (a change of the settings is kept in it), and
 * whose install waits until the test ends it. What the page told the shell is in the mocks; `tell` says what a job does.
 */
function voiceOf(status: Record<string, unknown>, running: VoiceJobRunning[] = []) {
  let now = status;
  const listeners = new Set<(event: VoiceEvent) => void>();
  let ended: (answer: VoiceAnswer) => void = () => {};
  const answered = (): Promise<VoiceAnswer> => Promise.resolve({ ok: true, result: now });
  const voice = {
    status: vi.fn(answered),
    settings: vi.fn((changes: VoiceSettingsChange) => {
      const { licence_accepted: accepted, url, ...rest } = changes;
      now = {
        ...now, ...rest,
        ...(accepted === true ? { licence_accepted: '2026-12-09T07:00:00Z' } : {}),
        ...(url === undefined ? {} : url === '' ? { external: false, url: 'http://127.0.0.1:7860' } : { external: true, url }),
      };
      return answered();
    }),
    install: vi.fn(() => new Promise<VoiceAnswer>((resolve) => { ended = resolve; })),
    start: vi.fn(answered),
    stop: vi.fn(() => {
      now = { ...now, running: false };
      return Promise.resolve<VoiceAnswer>({ ok: true, result: 'stopped' });
    }),
    uninstall: vi.fn(() => {
      now = { ...now, installed: false, running: false };
      return Promise.resolve<VoiceAnswer>({ ok: true, result: 'removed' });
    }),
    voices: vi.fn(async (): Promise<VoiceAnswer> => ({ ok: true, result: { voices: [] } })),
    saveVoice: vi.fn(answered),
    deleteVoice: vi.fn(answered),
    say: vi.fn(),
    cancel: vi.fn(async () => true),
    jobs: vi.fn(async () => running),
    take: vi.fn(async () => null),
    place: vi.fn(),
    openLicence: vi.fn(async () => {}),
    onEvent: vi.fn((listener: (event: VoiceEvent) => void) => {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    }),
  } satisfies VoiceBridge;
  const tell = (event: VoiceEvent) => act(() => { for (const listener of listeners) listener(event); });
  const end = async (answer: VoiceAnswer) => {
    await act(async () => { ended(answer); });
    await settle();
  };
  const set = (next: Record<string, unknown>) => { now = next; };
  return { voice, tell, end, set };
}

async function shown(voice: VoiceBridge) {
  render(<VoiceSettings voice={voice} />);
  await settle();
  return screen.getByTestId('ai-voice');
}

describe('the Voice section of the AI models', () => {
  it('says where Breeze runs, its card and its free memory, and asks that the license be accepted before it installs', async () => {
    const { voice } = voiceOf(statusOf());
    const section = await shown(voice);
    expect(section.dataset.state).toBe('licence');
    expect(screen.getByTestId('voice-platform').textContent).toContain('WSL on this computer');
    expect(screen.getByTestId('voice-gpu').textContent).toContain('NVIDIA GeForce RTX 4070');
    expect(screen.getByTestId('voice-gpu-memory').textContent).toBe('10.00 GB free of 12.00 GB');
    expect(screen.getByTestId('voice-installed-state').textContent).toBe('Not installed');
    expect(screen.getByTestId('voice-licence-url').textContent).toBe('https://huggingface.co/BreezeBlue/Breeze-TTS-2/blob/main/LICENSE');
    expect(screen.getByTestId('voice-licence-ask').textContent).toBe('Read the license and accept it before installing.');
    // Not installed is the state shown above, and no problem besides.
    expect(screen.queryByTestId('voice-problems')).toBeNull();
    expect((screen.getByTestId('voice-install') as HTMLButtonElement).disabled).toBe(true);

    fireEvent.click(screen.getByTestId('voice-read-licence'));
    expect(voice.openLicence).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId('voice-accept'));
    await settle();
    expect(voice.settings).toHaveBeenCalledWith({ licence_accepted: true });
    expect(section.dataset.state).toBe('not-installed');
    const date = new Intl.DateTimeFormat(document.documentElement.lang || navigator.language, { dateStyle: 'medium' }).format(new Date('2026-12-09T07:00:00Z'));
    expect(screen.getByTestId('voice-licence-accepted').textContent).toBe('Accepted on ' + date);
    expect(screen.queryByTestId('voice-accept')).toBeNull();
    expect((screen.getByTestId('voice-install') as HTMLButtonElement).disabled).toBe(false);
  });

  it('installs with its step and its bytes, is cancelled, and says that Install goes on where it stopped', async () => {
    const { voice, tell, end } = voiceOf(statusOf({ licence_accepted: '2026-12-01T10:00:00Z' }));
    const section = await shown(voice);
    fireEvent.click(screen.getByTestId('voice-install'));
    expect(voice.install).toHaveBeenCalledTimes(1);
    expect(section.dataset.state).toBe('installing');
    expect(screen.getByTestId('voice-progress-text').textContent).toBe('Checking the system');
    tell({ job: 'install', state: 'running', progress: { step: 'weights', message: 'model.safetensors', done: 1024 ** 3, total: 4 * 1024 ** 3 } });
    expect(screen.getByTestId('voice-progress').dataset.step).toBe('weights');
    expect(screen.getByTestId('voice-progress-text').textContent).toBe('Downloading the model · 1.00 GB / 4.00 GB');
    expect(screen.getByTestId('voice-progress-message').textContent).toBe('model.safetensors');
    const bar = within(screen.getByTestId('voice-progress')).getByRole('progressbar') as HTMLProgressElement;
    expect([bar.value, bar.max]).toEqual([1024 ** 3, 4 * 1024 ** 3]);
    // A job of another kind is not the install's.
    tell({ job: 'say', state: 'running', progress: { step: 'say', sentence: 1, sentences: 3 } });
    expect(screen.getByTestId('voice-progress').dataset.step).toBe('weights');
    expect(screen.queryByTestId('voice-install')).toBeNull();
    expect(screen.queryByTestId('voice-uninstall')).toBeNull();

    fireEvent.click(screen.getByTestId('voice-cancel'));
    expect(voice.cancel).toHaveBeenCalledWith('install');
    await end({ ok: false, error: { code: 'cancelled', message: 'It was cancelled.' } });
    expect(section.dataset.state).toBe('not-installed');
    expect(screen.getByTestId('voice-install-cancelled').textContent).toBe('Installing was canceled. Install again to continue where it left off.');
    expect(screen.getByTestId('voice-install')).toBeTruthy();
  });

  it('follows an install that runs already, and says that it is installed once it ends', async () => {
    const { voice, tell, end, set } = voiceOf(statusOf({ licence_accepted: '2026-12-01T10:00:00Z' }),
      [{ job: 'install', progress: { step: 'packages', message: 'torch' } }]);
    const section = await shown(voice);
    expect(section.dataset.state).toBe('installing');
    expect(screen.getByTestId('voice-progress-text').textContent).toBe('Installing packages');
    set(statusOf({ licence_accepted: '2026-12-01T10:00:00Z', installed: true, problems: [] }));
    tell({ job: 'install', state: 'done' });
    await settle();
    expect(section.dataset.state).toBe('installed');
    expect(screen.getByTestId('voice-install-done').textContent).toBe('Breeze TTS 2 is installed.');
    await end({ ok: true, result: 'installed' });
  });

  it('says why an install failed, in the words of the page where it knows the code and in the program\'s where it does not', async () => {
    const { voice, end } = voiceOf(statusOf({ licence_accepted: '2026-12-01T10:00:00Z' }));
    await shown(voice);
    fireEvent.click(screen.getByTestId('voice-install'));
    await end({ ok: false, error: { code: 'gpu_memory', message: 'Only 3 GB free.' } });
    expect(screen.getByTestId('voice-install-failed').textContent)
      .toBe('Less than 8 GB of graphics memory is free right now. Close games or other models that use the graphics card, then try again.');
    fireEvent.click(screen.getByTestId('voice-install'));
    await end({ ok: false, error: { code: 'pip_failed', message: 'pip could not install flash-attn.' } });
    expect(screen.getByTestId('voice-install-failed').textContent).toBe('pip could not install flash-attn.');
  });

  it('stops the server of an install that is there, and uninstalls it after saying what it deletes', async () => {
    const { voice } = voiceOf(statusOf({
      licence_accepted: '2026-12-01T10:00:00Z', installed: true, running: true, problems: [], distros: ['Ubuntu'],
      install: { code: '0123456789abcdef', weights: 'fedcba9876543210', finished: '2026-12-01T11:00:00Z' },
    }));
    const section = await shown(voice);
    expect(section.dataset.state).toBe('installed');
    expect(screen.getByTestId('voice-installed-state').textContent).toBe('Installed');
    expect(screen.getByTestId('voice-revision').textContent).toBe('fedcba987654');
    expect(screen.getByTestId('voice-running').textContent).toBe('Running');
    // With one distribution there is nothing to choose: it is named.
    expect(screen.queryByTestId('voice-distro')).toBeNull();
    expect(screen.getByTestId('voice-distro-name').textContent).toContain('Ubuntu');
    fireEvent.click(screen.getByTestId('voice-stop'));
    await settle();
    expect(voice.stop).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId('voice-running').textContent).toBe('Stopped');

    fireEvent.click(screen.getByTestId('voice-uninstall'));
    expect(voice.uninstall).not.toHaveBeenCalled();
    expect(screen.getByTestId('voice-uninstall-confirm').textContent)
      .toContain('Uninstall Breeze TTS 2? This deletes about 7 GB of downloaded files inside WSL. Saved voices are kept.');
    fireEvent.click(screen.getByTestId('voice-uninstall-no'));
    expect(screen.queryByTestId('voice-uninstall-confirm')).toBeNull();
    fireEvent.click(screen.getByTestId('voice-uninstall'));
    fireEvent.click(screen.getByTestId('voice-uninstall-yes'));
    await settle();
    expect(voice.uninstall).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId('voice-installed-state').textContent).toBe('Not installed');
  });

  it('says what to do of each problem, and does not install where WSL or a distribution of it is missing', async () => {
    const { voice } = voiceOf(statusOf({
      licence_accepted: '2026-12-01T10:00:00Z', distros: [], distro: undefined, gpu: undefined,
      problems: [{ code: 'no_wsl', message: 'WSL is missing.' }, { code: 'brand_new', message: 'Something the page has no words of.' }],
    }));
    await shown(voice);
    const rows = screen.getAllByTestId('voice-problem-row');
    expect(rows.map(row => [row.dataset.code, row.textContent])).toEqual([
      ['no_wsl', 'WSL is not installed. Open PowerShell as administrator, run wsl --install, restart the computer, then come back here.'],
      ['brand_new', 'Something the page has no words of.'],
    ]);
    expect(rows[0].querySelector('a')).toBeNull();
    expect(screen.queryByTestId('voice-gpu')).toBeNull();
    expect((screen.getByTestId('voice-install') as HTMLButtonElement).disabled).toBe(true);
  });

  it('says of a card that cannot be seen what to do in WSL, and on Linux what to do there', async () => {
    const { voice } = voiceOf(statusOf({ platform: 'linux', distros: undefined, distro: undefined, gpu: undefined, problems: [{ code: 'no_gpu', message: '' }] }));
    await shown(voice);
    expect(screen.getByTestId('voice-platform').textContent).toContain('Linux on this computer');
    expect(screen.getByTestId('voice-problem-row').textContent).toBe('No NVIDIA graphics card was found. Install the NVIDIA driver and check that nvidia-smi works.');
    expect(screen.queryByTestId('voice-distro-row')).toBeNull();
    expect(screen.queryByTestId('voice-distro-name')).toBeNull();
  });

  it('changes the distribution of WSL and the minutes after which an idle server stops, and keeps no minutes out of bounds', async () => {
    const { voice } = voiceOf(statusOf());
    await shown(voice);
    fireEvent.change(screen.getByTestId('voice-distro'), { target: { value: 'Debian' } });
    await settle();
    expect(voice.settings).toHaveBeenLastCalledWith({ distro: 'Debian' });
    expect((screen.getByTestId('voice-distro') as HTMLSelectElement).value).toBe('Debian');

    const idle = screen.getByTestId('voice-idle') as HTMLInputElement;
    expect(idle.value).toBe('5');
    fireEvent.change(idle, { target: { value: '90' } });
    fireEvent.blur(idle);
    expect(voice.settings).toHaveBeenCalledTimes(1);
    expect(idle.value).toBe('5');
    fireEvent.change(idle, { target: { value: '12' } });
    fireEvent.keyDown(idle, { key: 'Enter' });
    await settle();
    expect(voice.settings).toHaveBeenLastCalledWith({ idle_minutes: 12 });
    expect(idle.value).toBe('12');
  });

  it('uses the user\'s own server, with which it installs, starts and stops nothing, and forgets it when it is unticked', async () => {
    const { voice } = voiceOf(statusOf({ licence_accepted: '2026-12-01T10:00:00Z' }));
    const section = await shown(voice);
    expect(screen.queryByTestId('voice-url')).toBeNull();
    fireEvent.click(screen.getByTestId('voice-own'));
    const address = screen.getByTestId('voice-url') as HTMLInputElement;
    expect((screen.getByTestId('voice-url-save') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(address, { target: { value: ' http://192.168.1.20:7860 ' } });
    fireEvent.click(screen.getByTestId('voice-url-save'));
    await settle();
    expect(voice.settings).toHaveBeenLastCalledWith({ url: 'http://192.168.1.20:7860' });
    expect(section.dataset.state).toBe('external');
    expect(screen.getByTestId('voice-server').textContent).toContain('Your own server');
    expect(screen.getByTestId('voice-server').textContent).toContain('http://192.168.1.20:7860');
    for (const gone of ['voice-install', 'voice-uninstall', 'voice-stop', 'voice-licence', 'voice-idle', 'voice-installed', 'voice-distro']) {
      expect(screen.queryByTestId(gone), gone).toBeNull();
    }

    fireEvent.click(screen.getByTestId('voice-own'));
    await settle();
    expect(voice.settings).toHaveBeenLastCalledWith({ url: '' });
    expect(section.dataset.state).toBe('not-installed');
    expect(screen.getByTestId('voice-install')).toBeTruthy();
  });

  it('shows a server that the user set before as theirs, with its address in the field', async () => {
    const { voice } = voiceOf(statusOf({ external: true, url: 'https://tts.example.lan', installed: false }));
    const section = await shown(voice);
    expect(section.dataset.state).toBe('external');
    expect((screen.getByTestId('voice-own') as HTMLInputElement).checked).toBe(true);
    expect((screen.getByTestId('voice-url') as HTMLInputElement).value).toBe('https://tts.example.lan');
    expect(screen.queryByTestId('voice-install')).toBeNull();
  });

  it('offers an external server on systems without local voice support, including macOS', async () => {
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    const { voice } = voiceOf(statusOf({ platform: 'unsupported', gpu: undefined, problems: [{ code: 'unsupported', message: '' }] }));
    const section = await shown(voice);
    expect(voice.status).toHaveBeenCalled();
    expect(section.dataset.state).toBe('unsupported');
    expect(screen.getByTestId('voice-unsupported').textContent).toBe('To generate speech on this system, connect to your own server.');
    for (const local of ['voice-install', 'voice-licence', 'voice-idle', 'voice-stop', 'voice-uninstall']) {
      expect(screen.queryByTestId(local)).toBeNull();
    }
    fireEvent.click(screen.getByTestId('voice-own'));
    fireEvent.change(screen.getByTestId('voice-url'), { target: { value: 'https://tts.example.lan' } });
    fireEvent.click(screen.getByTestId('voice-url-save'));
    await settle();
    expect(voice.settings).toHaveBeenCalledWith({ url: 'https://tts.example.lan' });
    expect(section.dataset.state).toBe('external');
    expect(screen.queryByTestId('voice-unsupported')).toBeNull();
    expect(screen.getByTestId('voice-server').textContent).toContain('https://tts.example.lan');
    expect(voice.install).not.toHaveBeenCalled();
    expect(voice.start).not.toHaveBeenCalled();
  });

  it('is not there without the voice of the shell, and the AI models panel opened for voice brings it into view', async () => {
    const { container } = render(<VoiceSettings voice={undefined} />);
    expect(container.innerHTML).toBe('');
    cleanup();

    const scrolled = vi.spyOn(Element.prototype, 'scrollIntoView');
    const { voice } = voiceOf(statusOf());
    const call = vi.fn(async () => ({ ok: true as const, result: {
      runtime: { available: true, device: 'cpu', wanted: 'cpu', loaded: null, cpu: { path: 'ort.dll', version: '1.32.0' }, gpu: { installed: false, version: null }, memory: { models: 0 } },
      runtimes: [], models: [],
    } }));
    const bridge = { call, onEvent: () => () => {}, voice } as unknown as Pick<EngineBridge, 'call' | 'onEvent' | 'voice'>;
    render(<AiModels bridge={bridge} shown="voice" />);
    await settle();
    const section = within(screen.getByTestId('ai-panel')).getByTestId('ai-voice');
    expect(scrolled.mock.contexts).toContain(section);
  });
});

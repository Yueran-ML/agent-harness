// @vitest-environment jsdom
/**
 * The AI models panel of the Project Settings (spec of the photo tiers, §17.6): what it shows of the runtime and of each model,
 * the calls that it sends (the downloads, cancels, imports and licences of the shell; the device and the removal of the engine),
 * how it follows a download from the events of the shell, and that it asks again what is installed where the engine says that it
 * changed; and the window opening on the panel that it is given. None of these has been run yet.
 *
 * Bounds guessed: none (no count of this file is measured).
 */
import type { ComponentProps } from 'react';
import { act, cleanup, configure, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { EngineEvent, Project } from '../src/studio/engine';
import type { AiFile, AiModelEntry, AiModels as AiListed } from '../src/studio/photoEngine';
import { AiModels, modelDownloadOf, sizeText } from '../src/studio/settings/AiModels';
import { ProjectSettings } from '../src/studio/settings/ProjectSettings';
import { likeABrowser } from './mounted';

// The studio marks what its tests find with `data-test`, as the other tests read it.
configure({ testIdAttribute: 'data-test' });

beforeEach(() => { likeABrowser(); localStorage.clear(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); });
const settle = () => act(async () => { for (let turn = 0; turn < 6; turn++) await Promise.resolve(); });

type PanelBridge = ComponentProps<typeof AiModels>['bridge'];
type DownloadAnswer = Awaited<ReturnType<NonNullable<EngineBridge['downloadModel']>>>;

const MIB = 1024 * 1024;
const MIRROR = 'https://github.com/Yueran-ML/agent-harness/releases/download/ai-models-1/';

/** A file of an entry as `ai.models` answers it: 4 MB, pinned, from the mirror, not there unless the test says. */
function fileOf(entry: string, name: string, given: Partial<AiFile> = {}): AiFile {
  const place = `C:\\Users\\me\\AppData\\Local\\Columbina\\models\\${entry}\\1\\${name}`;
  return {
    name, size: 4 * MIB, sha256: 'a'.repeat(64), urls: [`${MIRROR}${entry}-1-${name}`], path: place, part: `${place}.part`, state: 'missing',
    ...given,
  };
}

/** A model that nothing is of yet, of these files. */
function modelOf(id: string, title: string, files: AiFile[], given: Partial<AiModelEntry> = {}): AiModelEntry {
  return {
    id, version: '1', title, purpose: [], licence: 'Apache-2.0', source: `https://huggingface.co/columbina/${id}`, memory: 100 * MIB, files,
    state: 'missing', loaded: false, ...given,
  };
}

const birefnet = modelOf('birefnet_lite', 'BiRefNet lite', [
  fileOf('birefnet_lite', 'birefnet_lite.onnx', { size: 224 * MIB }), fileOf('birefnet_lite', 'LICENSE', { size: 1024, role: 'licence' }),
], { purpose: ['subject'], licence: 'MIT', source: 'https://huggingface.co/onnx-community/BiRefNet_lite-ONNX' });
const migan = modelOf('migan', 'MI-GAN', [
  fileOf('migan', 'migan_pipeline_v2.onnx', { state: 'installed' }), fileOf('migan', 'LICENSE', { role: 'licence', state: 'installed' }),
], { purpose: ['remove'], licence: 'MIT', notice: 'Its training data, Places2, may be used for research only.', state: 'installed', loaded: true });

/** What `ai.models` answers: the runtime of the processor that is shipped, the runtime of DirectML, and two models. */
function listing(given: Partial<AiListed> = {}): AiListed {
  return {
    runtime: {
      available: true, device: 'cpu', wanted: 'cpu', loaded: null, cpu: { path: 'C:\\Columbina\\resources\\engine\\onnxruntime\\onnxruntime.dll', version: '1.32.0' },
      gpu: { installed: false, version: null }, memory: { models: 0 },
    },
    runtimes: [{
      id: 'onnxruntime-directml', version: '1.24.4', title: 'ONNX Runtime with DirectML', licence: 'MIT (ONNX Runtime); Microsoft DirectML redistributable licence',
      files: [fileOf('onnxruntime-directml', 'DirectML.dll'), fileOf('onnxruntime-directml', 'LICENSE.txt', { role: 'licence' })], state: 'missing',
    }],
    models: [birefnet, migan],
    ...given,
  };
}

/** The panel over a shell whose engine lists `listed`, and the calls of the shell, each answering as it went well. */
function panelWith(listed: AiListed, downloaded: DownloadAnswer = { ok: true, result: { state: 'installed' } }) {
  const listeners = new Set<(event: EngineEvent) => void>();
  const call = vi.fn(async (method: string, params?: Record<string, unknown>) => {
    if (method === 'ai.models') return { ok: true, result: listed };
    if (method === 'ai.configure') return { ok: true, result: { device: params?.device, restart: true } };
    if (method === 'ai.remove') return { ok: true, result: { state: 'missing' } };
    return { ok: true, result: {} };
  });
  const downloadModel = vi.fn(async (_model: string) => downloaded);
  const cancelModelDownload = vi.fn(async (_model: string) => true);
  const importModel = vi.fn(async (_model: string): Promise<DownloadAnswer> => ({ ok: true, result: { state: 'imported' } }));
  const openModelLicence = vi.fn(async (_model: string) => true);
  const onEvent = (listener: (event: EngineEvent) => void) => {
    listeners.add(listener);
    return () => { listeners.delete(listener); };
  };
  const bridge = { call, onEvent, downloadModel, cancelModelDownload, importModel, openModelLicence } as unknown as PanelBridge;
  render(<AiModels bridge={bridge} />);
  // What the shell tells among the events of the engine.
  const tell = (event: unknown) => act(async () => { for (const listener of listeners) listener(event as EngineEvent); });
  const asked = () => call.mock.calls.filter(([method]) => method === 'ai.models').length;
  return { call, tell, asked, downloadModel, cancelModelDownload, importModel, openModelLicence };
}

const rowOf = (id: string) => screen.getByTestId(`ai-model-${id}`);
/** A download of BiRefNet as the shell tells it. */
const told = (given: Record<string, unknown>) => ({
  kind: 'model-download', session: 1, model: 'birefnet_lite', file: 'birefnet_lite.onnx', received: 0, total: 224 * MIB, state: 'running', ...given,
});

describe('the AI models panel', () => {
  it('shows where the models run, the device wanted, the memory, and each model with its licence, notice, size, source and state', async () => {
    const shown = listing();
    panelWith({ ...shown, runtime: { ...shown.runtime, loaded: { version: '1.32.0', device: 'cpu' }, memory: { models: 200 * MIB, card: { used: 512 * MIB, budget: 4096 * MIB } } } });
    await settle();
    expect(screen.getByTestId('ai-runs-on').textContent).toContain('Processor (CPU)');
    expect(screen.getByTestId('ai-runtime-version').textContent).toBe('1.32.0');
    expect(screen.getByTestId('ai-runtime-loaded').textContent).toContain('1.32.0');
    expect(screen.getByTestId('ai-memory').textContent).toContain('200.0 MB');
    expect(screen.getByTestId('ai-card').textContent).toContain('512.0 MB / 4.00 GB');
    expect((screen.getByTestId('ai-device') as HTMLSelectElement).value).toBe('cpu');
    // A model that is not there: its state, what it is used for, its licence, its size of all its files, its source.
    const missing = rowOf('birefnet_lite');
    expect(within(missing).getByTestId('ai-title').textContent).toBe('BiRefNet lite');
    expect(within(missing).getByTestId('ai-state').textContent).toBe('Not installed');
    expect(within(missing).getByTestId('ai-purpose').textContent).toContain('Select Subject');
    expect(within(missing).getByTestId('ai-licence').textContent).toContain('MIT');
    expect(within(missing).getByTestId('ai-size').textContent).toContain('224.0 MB');
    expect(within(missing).getByTestId('ai-source').textContent).toContain('https://huggingface.co/onnx-community/BiRefNet_lite-ONNX');
    expect(within(missing).getByTestId('ai-missing')).toBeTruthy();
    expect(within(missing).getByTestId('ai-download')).toBeTruthy();
    expect(within(missing).queryByTestId('ai-remove')).toBeNull();
    expect(within(missing).queryByTestId('ai-open-licence')).toBeNull();
    // A model that is installed and loaded: its notice, and nothing to download.
    const installed = rowOf('migan');
    expect(within(installed).getByTestId('ai-state').textContent).toBe('Installed');
    expect(within(installed).getByTestId('ai-loaded')).toBeTruthy();
    expect(within(installed).getByTestId('ai-notice').textContent).toContain('Places2');
    expect(within(installed).queryByTestId('ai-download')).toBeNull();
    expect(within(installed).getByTestId('ai-remove')).toBeTruthy();
    expect(within(installed).getByTestId('ai-open-licence')).toBeTruthy();
    // The runtime of the graphics card, which is downloaded as a model is.
    const runtime = screen.getByTestId('ai-runtime-onnxruntime-directml');
    expect(within(runtime).getByTestId('ai-title').textContent).toBe('ONNX Runtime with DirectML');
    expect(within(runtime).getByTestId('ai-download')).toBeTruthy();
  });

  it('says why models cannot run, and that the runtime of the graphics card is missing where the graphics card is wanted', async () => {
    const shown = listing();
    // The engine names the problem, and says it in words of its own beside it.
    const runtime = {
      ...shown.runtime, available: false, device: null, wanted: 'gpu', cpu: null, problem: 'no_runtime',
      detail: 'C:\\Columbina\\resources\\engine\\onnxruntime\\onnxruntime.dll is not there',
    } as AiListed['runtime'];
    panelWith({ ...shown, runtime });
    await settle();
    expect(screen.getByTestId('ai-device-now').textContent).toBe('Cannot run models');
    expect(screen.getByTestId('ai-runtime-problem').textContent).toContain('The runtime for the processor is not in this installation of Columbina.');
    expect(screen.getByTestId('ai-runtime-detail').textContent).toContain('onnxruntime.dll is not there');
    expect(screen.getByTestId('ai-cannot-run').textContent).toBe('The engine cannot run models now.');
    expect(screen.getByTestId('ai-gpu-missing').textContent)
      .toBe('The runtime for the graphics card is not installed: download it to run models on the graphics card.');
    expect((screen.getByTestId('ai-device') as HTMLSelectElement).value).toBe('gpu');
  });

  it('shows a problem of the runtime that it has no words for as the engine tells it', async () => {
    const shown = listing();
    panelWith({ ...shown, runtime: { ...shown.runtime, problem: 'a problem of tomorrow' } });
    await settle();
    // The row holds its name (Problem) beside what it says.
    expect(screen.getByTestId('ai-runtime-problem').textContent).toContain('a problem of tomorrow');
    expect(screen.queryByTestId('ai-runtime-detail')).toBeNull();
  });

  it('downloads a model, follows how far it has come from the events of the shell, and asks again what is installed once it is done', async () => {
    const { tell, asked, downloadModel } = panelWith(listing());
    await settle();
    fireEvent.click(within(rowOf('birefnet_lite')).getByTestId('ai-download'));
    await settle();
    expect(downloadModel).toHaveBeenCalledWith('birefnet_lite');
    await tell(told({ received: 56 * MIB }));
    const row = rowOf('birefnet_lite');
    expect(within(row).getByTestId('ai-state').textContent).toBe('Downloading');
    expect(within(row).getByTestId('ai-progress-file').textContent).toBe('birefnet_lite.onnx');
    expect(within(row).getByTestId('ai-progress-bytes').textContent).toBe('56.0 MB / 224.0 MB');
    expect((within(row).getByTestId('ai-download') as HTMLButtonElement).disabled).toBe(true);
    expect((within(row).getByTestId('ai-import') as HTMLButtonElement).disabled).toBe(true);
    expect(within(row).getByTestId('ai-cancel')).toBeTruthy();
    // The download of another model goes on beside it, and is no part of it.
    await tell(told({ model: 'migan', file: 'LICENSE', received: 10, total: 20 }));
    expect(within(rowOf('birefnet_lite')).getByTestId('ai-progress-bytes').textContent).toBe('56.0 MB / 224.0 MB');
    const before = asked();
    await tell(told({ file: 'LICENSE', received: 1024, total: 1024, state: 'done' }));
    await settle();
    expect(within(rowOf('birefnet_lite')).getByTestId('ai-download-done').textContent).toBe('Downloaded');
    expect(within(rowOf('birefnet_lite')).queryByTestId('ai-cancel')).toBeNull();
    expect(asked()).toBeGreaterThan(before);
  });

  it('cancels a download that runs, and says that it was cancelled', async () => {
    const { tell, cancelModelDownload } = panelWith(listing());
    await settle();
    fireEvent.click(within(rowOf('birefnet_lite')).getByTestId('ai-download'));
    await tell(told({ received: MIB }));
    fireEvent.click(within(rowOf('birefnet_lite')).getByTestId('ai-cancel'));
    expect(cancelModelDownload).toHaveBeenCalledWith('birefnet_lite');
    await tell(told({ received: MIB, state: 'cancelled' }));
    expect(within(rowOf('birefnet_lite')).getByTestId('ai-download-cancelled').textContent).toBe('The download was cancelled.');
  });

  it('says why a download failed, by the reason that the shell gives, also where it refused before anything began', async () => {
    const { tell } = panelWith(listing(), {
      ok: false, error: { code: null, message: 'There is no folder of AI on this computer.', data: { reason: 'folder' } },
    });
    await settle();
    fireEvent.click(within(rowOf('birefnet_lite')).getByTestId('ai-download'));
    await settle();
    const failure = () => within(rowOf('birefnet_lite')).getByTestId('ai-download-failed').textContent;
    expect(failure()).toBe('There is no folder for AI on this computer.');
    await tell(told({ state: 'failed', reason: 'sha256' }));
    expect(failure()).toBe('A downloaded file is not the one that was published, so it was deleted.');
    await tell(told({ state: 'failed', reason: 'host' }));
    expect(failure()).toBe('It names a place to download from that is not allowed.');
    await tell(told({ state: 'failed', reason: 'network' }));
    expect(failure()).toBe('The file could not be downloaded: check the connection to the network.');
    // A reason that the panel does not know is a failure all the same.
    await tell(told({ state: 'failed', reason: 'a reason of tomorrow' }));
    expect(failure()).toBe('The download failed.');
  });

  it('removes a model through the engine, imports its files through the shell, and opens its licence', async () => {
    const { call, importModel, openModelLicence } = panelWith(listing());
    await settle();
    fireEvent.click(within(rowOf('migan')).getByTestId('ai-remove'));
    await settle();
    expect(call).toHaveBeenCalledWith('ai.remove', { model: 'migan' });
    fireEvent.click(within(rowOf('birefnet_lite')).getByTestId('ai-import'));
    await settle();
    expect(importModel).toHaveBeenCalledWith('birefnet_lite');
    fireEvent.click(within(rowOf('migan')).getByTestId('ai-open-licence'));
    await settle();
    expect(openModelLicence).toHaveBeenCalledWith('migan');
    expect(screen.queryByTestId('ai-problem')).toBeNull();
    // A licence that cannot be opened is said so.
    openModelLicence.mockResolvedValueOnce(false);
    fireEvent.click(within(rowOf('migan')).getByTestId('ai-open-licence'));
    await settle();
    expect(screen.getByTestId('ai-problem').textContent).toBe('The licence could not be opened.');
    // What the engine refuses of an import is said by its reason.
    importModel.mockResolvedValueOnce({
      ok: false, error: { code: -32602, message: 'pose.onnx is named as none of the files of birefnet_lite', data: { reason: 'file_name' } },
    });
    fireEvent.click(within(rowOf('birefnet_lite')).getByTestId('ai-import'));
    await settle();
    expect(screen.getByTestId('ai-problem').textContent).toBe('The file is named as none of the files of this model.');
  });

  it('says what a model in place lacks of its licence, and offers a download only of what is published', async () => {
    const lacking = modelOf('face_mesh', 'Face Mesh V2', [
      fileOf('face_mesh', 'face_landmarks_detector.onnx', { state: 'installed' }), fileOf('face_mesh', 'LICENSE', { role: 'licence' }),
    ], { state: 'installed' });
    const imported = modelOf('modnet', 'MODNet', [
      fileOf('modnet', 'modnet.onnx', { size: null, sha256: null, state: 'imported' }),
      fileOf('modnet', 'LICENSE', { size: null, sha256: null, role: 'licence', state: 'unpinned' }),
    ], { state: 'imported' });
    const unpublished = modelOf('pose_full', 'BlazePose GHUM 3D (full)', [
      fileOf('pose_full', 'pose_detector.onnx', { size: null, sha256: null, state: 'unpinned' }),
    ], { state: 'unpinned' });
    panelWith(listing({ models: [lacking, imported, unpublished] }));
    await settle();
    // Pinned: its licence files are downloaded.
    expect(within(rowOf('face_mesh')).getByTestId('ai-licence-missing').textContent)
      .toBe('Its licence files are not with it: download them, or import them.');
    expect(within(rowOf('face_mesh')).getByTestId('ai-download')).toBeTruthy();
    // Imported by hand where nothing is pinned: it is told, and only an import is offered.
    expect(within(rowOf('modnet')).getByTestId('ai-state').textContent).toBe('Imported');
    expect(within(rowOf('modnet')).getByTestId('ai-licence-missing')).toBeTruthy();
    expect(within(rowOf('modnet')).queryByTestId('ai-download')).toBeNull();
    expect(within(rowOf('modnet')).getByTestId('ai-import')).toBeTruthy();
    expect(within(rowOf('modnet')).getByTestId('ai-size').textContent).toContain('Not known');
    // Nothing of it published yet.
    expect(within(rowOf('pose_full')).getByTestId('ai-state').textContent).toBe('Not published yet');
    expect(within(rowOf('pose_full')).getByTestId('ai-unpinned').textContent)
      .toBe('Its files are not published yet, so it cannot be downloaded: import its files instead.');
    expect(within(rowOf('pose_full')).queryByTestId('ai-download')).toBeNull();
    expect(within(rowOf('pose_full')).getByTestId('ai-import')).toBeTruthy();
  });

  it('sets the device wanted, and says that it takes the next start of the engine', async () => {
    const { call } = panelWith(listing());
    await settle();
    fireEvent.change(screen.getByTestId('ai-device'), { target: { value: 'gpu' } });
    await settle();
    expect(call).toHaveBeenCalledWith('ai.configure', { device: 'gpu' });
    expect(screen.getByTestId('ai-restart').textContent).toBe('The device takes effect the next time the engine starts.');
  });

  it('asks again what is installed where the engine says that it changed, and for no other event', async () => {
    const { tell, asked } = panelWith(listing());
    await settle();
    const before = asked();
    await tell({ kind: 'notification', session: 1, method: 'ai.changed', params: {} });
    await settle();
    expect(asked()).toBe(before + 1);
    await tell({ kind: 'notification', session: 1, method: 'photo.job.progress', params: {} });
    await tell({ kind: 'model-download', session: 1, model: 'birefnet_lite', state: 'paused' });
    await tell(told({ received: 1 }));
    await settle();
    expect(asked()).toBe(before + 1);
  });

  it('reads a download that the shell tells of, and nothing else; and says a count of bytes', () => {
    expect(modelDownloadOf({ kind: 'model-download', session: 2, model: 'migan', file: 'LICENSE', received: 10, total: 20, state: 'running' }))
      .toEqual({ model: 'migan', file: 'LICENSE', received: 10, total: 20, state: 'running' });
    expect(modelDownloadOf({ kind: 'model-download', session: null, model: 'migan', file: null, received: -1, total: 'many', state: 'failed', reason: 'sha256' }))
      .toEqual({ model: 'migan', file: null, received: 0, total: null, state: 'failed', reason: 'sha256' });
    for (const other of [null, 'model-download', { kind: 'opened' }, { kind: 'model-download', model: 3, state: 'done' }, { kind: 'model-download', model: 'migan', state: 'paused' }]) {
      expect(modelDownloadOf(other)).toBeNull();
    }
    expect(sizeText(0)).toBe('0 KB');
    expect(sizeText(512 * 1024)).toBe('512 KB');
    expect(sizeText(224 * MIB)).toBe('224.0 MB');
    expect(sizeText(3 * 1024 * MIB)).toBe('3.00 GB');
  });
});

describe('the Project Settings window', () => {
  const project: Project = { schema: 6, next_id: 10, bins: [], groups: [], media: [], timelines: [] };
  const call = vi.fn(async (method: string, _params?: Record<string, unknown>) => {
    if (method === 'ai.models') return { ok: true, result: listing() };
    if (method === 'luts.list') return { ok: true, result: { roots: [], luts: [], truncated: false } };
    return { ok: true, result: {} };
  });
  const bridge = { call, onEvent: () => () => {} } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;

  it('opens on the panel that it is given, the AI models among them, and on Color Management where none is', async () => {
    const opened = render(<ProjectSettings bridge={bridge} project={project} onClose={() => {}} initialPanel="ai" />);
    await settle();
    expect(screen.getByTestId('ai-panel')).toBeTruthy();
    expect(screen.getByTestId('settings-panel-ai').getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByTestId('settings-panel-ai').textContent).toBe('AI models');
    expect(screen.queryByTestId('color-management')).toBeNull();
    expect(call.mock.calls.some(([method]) => method === 'ai.models')).toBe(true);
    opened.unmount();
    render(<ProjectSettings bridge={bridge} project={project} onClose={() => {}} />);
    await settle();
    expect(screen.getByTestId('color-management')).toBeTruthy();
    expect(screen.queryByTestId('ai-panel')).toBeNull();
    expect(screen.getByTestId('settings-panel-color').getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(screen.getByTestId('settings-panel-ai'));
    await settle();
    expect(screen.getByTestId('ai-panel')).toBeTruthy();
    // A shell without the calls of the downloads, as a browser, offers none of them.
    expect(within(rowOf('birefnet_lite')).queryByTestId('ai-download')).toBeNull();
    expect(within(rowOf('birefnet_lite')).queryByTestId('ai-import')).toBeNull();
  });
});

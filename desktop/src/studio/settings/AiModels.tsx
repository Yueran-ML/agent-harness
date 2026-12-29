import { pageState, usePageState } from '../pageState';
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { Download, FileText, FolderInput, RotateCw, Trash2, X } from 'lucide-react';
import { useWords } from '../../app/locale';
import { onMac } from '../../app/system';
import type { EngineBridge, ModelDownloadEvent } from '../../bridge';
import type { Messages } from '../../messages/en';
import type { PhotoAiLabel, PhotoAiSentence } from '../../messages/photoAi';
import { callEngine, EngineError } from '../engine';
import { refusalOf } from '../inspector/refusal';
import type { AiDevice, AiFile, AiModelEntry, AiModels as AiListed, AiModelState, AiRuntimeEntry, AiRuntimeState } from '../photoEngine';
import { VoiceSettings } from './VoiceSettings';

type Bridge = Pick<EngineBridge, 'call' | 'onEvent' | 'downloadModel' | 'activeDownloads' | 'cancelModelDownload' | 'importModel' | 'openModelLicence' | 'voice'>;

/** A download as the panel follows it: what the shell said of it last, or what the panel asked. */
const noDownload = {};
export function useModelDownloads(bridge: Pick<EngineBridge, 'downloadModel'>) {
  return usePageState<Record<string, ModelDownload>>(pageState({ call: bridge.downloadModel ?? noDownload }, 0, 'ai-downloads'), 'downloads', {});
}

export type ModelDownload = Omit<ModelDownloadEvent, 'kind' | 'session'>;

/** A model or a runtime as the panel shows it: what a runtime has, and what a model has besides. */
type Entry = AiRuntimeEntry & Partial<Pick<AiModelEntry, 'notice' | 'source' | 'purpose' | 'loaded' | 'devices' | 'by_device'>>;

/** Notices are informational. The original notice and the model licence stay intact. */
function modelNote(words: Messages, id: string): string | null {
  const notes = words.hint.studio.photoAi;
  const credits = words.hint.app.credits;
  switch (id) {
    case 'migan': return credits['MI-GAN was trained on the Places2 dataset, which its makers offer for non-commercial research and education only.'];
    case 'modnet': return notes['Xenova exported the portrait matting model MODNet to ONNX (huggingface.co/Xenova/modnet).'];
    case 'silero_vad': return notes['Silero VAD v5.1.2 by the Silero Team.'];
    case 'vittrack': return notes['VitTrack of OpenCV Zoo.'];
    // There is no separate notice in the registry for these downloads.
    case 'efficientsam_ti': return credits['Selects an object that is clicked, and the sky.'];
    case 'birefnet_lite': return credits['Selects the subject of a photo.'];
    default: return null;
  }
}

/** The labels of the panel (`label.studio.photoAi`). */
type PanelLabels = Messages['label']['studio']['photoAi'];
/** The label of a job that a model is used for: of a job on photos (`label.studio.photoJobs`), or of a video job (`label.studio.videoAi`). */
type PhotoJobLabel = keyof Messages['label']['studio']['photoJobs'];
type VideoJobLabel = keyof Messages['label']['studio']['videoAi'];
type JobLabel = { table: 'photoJobs'; label: PhotoJobLabel } | { table: 'videoAi'; label: VideoJobLabel };
const ofPhotos = (label: PhotoJobLabel): JobLabel => ({ table: 'photoJobs', label });
const ofVideo = (label: VideoJobLabel): JobLabel => ({ table: 'videoAi', label });

/** The states of a file that is in place and checked, and of one of which something lies on the disk. */
const PRESENT: ReadonlySet<string> = new Set(['installed', 'imported']);
const ON_DISK: ReadonlySet<string> = new Set(['installed', 'imported', 'corrupt', 'partial']);

/** How a model or a runtime stands, as the panel says it. */
const STATES: Readonly<Record<AiModelState, PhotoAiLabel>> = {
  missing: 'Not installed', installed: 'Installed', imported: 'Imported', corrupt: 'Damaged', unpinned: 'Not published yet',
  partial: 'Partly downloaded',
};

/** Why a download did not end well, by the reason that the shell gives; any other is said as a failure. */
const REASONS: Readonly<Record<string, PhotoAiSentence>> = {
  cancelled: 'The download was canceled.',
  sha256: 'A downloaded file is not the one that was published, so it was deleted.',
  size: 'A downloaded file is not of the size that was published, so it was deleted.',
  http: 'The server did not give the file.',
  network: 'The file could not be downloaded: check the connection to the network.',
  disk: 'The file could not be written to the disk.',
  host: 'It names a place to download from that is not allowed.',
  path: 'It would be written outside the folder of AI, which is not allowed.',
  running: 'It is being downloaded already.',
  missing: 'The engine does not know this model.',
  folder: 'There is no folder for AI on this computer.',
  unpinned: 'Its files are not published yet, so it cannot be downloaded: import its files instead.',
  disk_space: 'There is not enough room on the disk for its files.',
};

/** Why the engine did not take in or remove a file, by its reason (PROTOCOL.md, "Inference"); any other is said as the engine says it. */
const REFUSALS: Readonly<Record<string, PhotoAiSentence>> = {
  file_name: 'The file is named as none of the files of this model.',
  sha256: 'The file is not the one that was published, so it was not taken in.',
  loaded: 'It is loaded in the engine: it can be changed after the engine starts again.',
  ai_folder: 'A file of the folder of AI could not be read or written.',
  not_a_file: 'What was chosen is not a file.',
};

/** Why models do not run as wanted, by the problem that the engine tells of its runtime; any other is shown as it is told. */
const PROBLEMS: Readonly<Record<string, PhotoAiSentence>> = {
  no_runtime: 'The runtime for the processor is not in this installation of Clavilux.',
  old_runtime: 'The CPU runtime is out of date. Reinstall Clavilux to update it.',
  runtime_failed: 'The runtime could not be loaded.',
  gpu_missing: 'The graphics card is wanted, but its runtime is not installed: models run on the processor.',
  model_gpu_failed: 'A model could not use the graphics card. It runs on the processor.',
  gpu_failed: 'The runtime for the graphics card failed: models run on the processor.',
  restart: 'Restart Clavilux to switch to the selected device.',
  vram: 'The memory of the graphics card is full: some models run on the processor.',
};

/**
 * What a model is used for (its `purpose`, the kinds of the jobs that run it), by the names of those jobs: the jobs on photos, and
 * every kind of the video jobs (video spec §7.2) with the tracker of IntelliTrack, each written `video:<kind>`. The video kind
 * `people` is the analysis of the people of clips, never Select People.
 */
const PURPOSES: Readonly<Record<string, JobLabel>> = {
  subject: ofPhotos('Select Subject'), people: ofPhotos('Select People'), object: ofPhotos('Select Object'), sky: ofPhotos('Select Sky'),
  remove: ofPhotos('Remove'), upscale: ofPhotos('Super Resolution'), analyze: ofPhotos('Detect faces'),
  beauty: ofPhotos('One-click beauty'), skin: ofPhotos('Skin smoothing'), blemishes: ofPhotos('Find blemishes'),
  'video:transcribe': ofVideo('Transcribe'), 'video:speakers': ofVideo('Speaker Detection'),
  'video:subtitles': ofVideo('Create Subtitles from Audio'), 'video:intelliscript': ofVideo('IntelliScript'),
  'video:remove_silence': ofVideo('Remove Silence'), 'video:checkerboard': ofVideo('AI Checkerboard to New Tracks'),
  'video:scene_cuts': ofVideo('Scene Cut Analysis'), 'video:detect_cuts': ofVideo('Detect Scene Cuts'),
  'video:people': ofVideo('Analyze clips for people'), 'video:classify_sound': ofVideo('Audio Classification'),
  'video:beats': ofVideo('Detect Music Beats'), 'video:reframe': ofVideo('Smart Reframe'),
  'video:smart_switch': ofVideo('Multicam SmartSwitch'), 'video:speed_warp': ofVideo('Speed Warp'),
  'video:smooth_cut': ofVideo('Smooth Cut'), 'video:super_scale': ofVideo('Super Scale'), 'video:ultra_nr': ofVideo('UltraNR'),
  'video:magic_mask': ofVideo('Magic Mask'), 'video:parts': ofVideo('Person Parts'), 'video:depth': ofVideo('Depth Map'),
  'video:normals': ofVideo('Relight'), 'video:object_removal': ofVideo('Object Removal'),
  'video:face_track': ofVideo('Face Refinement'), 'video:stems': ofVideo('AI Audio Separation'),
  'video:leveler': ofVideo('Dialogue Leveler'), 'video:audio_assistant': ofVideo('AI Audio Assistant'),
  'video:music_edit': ofVideo('AI Music Editor'), 'video:audio_pan': ofVideo('Audio Panning to Video'),
  'video:intellitrack': ofVideo('IntelliTrack'),
};

/** The words of a job that a model is used for. */
function purposeText(words: Messages, purpose: JobLabel): string {
  return purpose.table === 'photoJobs' ? words.label.studio.photoJobs[purpose.label] : words.label.studio.videoAi[purpose.label];
}

/** The name of a device, as the panel says it. */
function deviceName(labels: PanelLabels, of: AiDevice): string {
  return of === 'gpu' ? labels['Graphics card (GPU)'] : labels['Processor (CPU)'];
}

/** How a model or a runtime stands, as the panel says it: by its words, else as the engine tells it. */
function stateName(labels: PanelLabels, state: AiModelState): string {
  return Object.hasOwn(STATES, state) ? labels[STATES[state]] : state;
}

/** The device that the models are judged, sized and downloaded for: that of the runtime available (video spec §8.1). */
export function deviceInForce(runtime: AiRuntimeState): AiDevice {
  return runtime.loaded?.device ?? runtime.device ?? runtime.wanted;
}

/**
 * The files of an entry that a device takes, as the shell downloads them (`models.cjs`) and the engine judges the entry for that
 * device (video spec §8.1): each file of that device or of none. The files that go with one (`with`) are among them where they are
 * of that device or of none, and are not where they are of the other.
 */
export function filesOfDevice<T extends Pick<AiFile, 'device'>>(files: readonly T[], device: AiDevice): T[] {
  return files.filter(file => !file.device || file.device === device);
}

const DOWNLOAD_STATES: readonly ModelDownload['state'][] = ['running', 'done', 'failed', 'cancelled'];

/** A download that the shell tells of among the events of the engine (`model-download`), or null for any other event. */
export function modelDownloadOf(event: unknown): ModelDownload | null {
  if (event === null || typeof event !== 'object') return null;
  const told = event as Record<string, unknown>;
  if (told.kind !== 'model-download' || typeof told.model !== 'string') return null;
  const state = DOWNLOAD_STATES.find(each => each === told.state);
  if (state === undefined) return null;
  const count = (value: unknown): number | null => (typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : null);
  return {
    ...(count(told.totalOfModel) !== null && count(told.doneOfModel) !== null
      ? { totalOfModel: Number(told.totalOfModel), doneOfModel: Number(told.doneOfModel) } : {}),
    ...(count(told.need) !== null && count(told.free) !== null ? { need: Number(told.need), free: Number(told.free) } : {}),
    model: told.model, state, file: typeof told.file === 'string' ? told.file : null, received: count(told.received) ?? 0,
    total: count(told.total), ...(typeof told.reason === 'string' ? { reason: told.reason } : {}),
  };
}

/**
 * A count of bytes as the panel says it: in KB, MB or GB of 1024 on Windows, as File Explorer counts them, and of 1000 on a Mac,
 * as the Finder counts them, so that a file is as large here as the system says it is. A file of 224 × 1024 × 1024 bytes is
 * 224.0 MB on Windows and 234.9 MB on a Mac.
 */
export function sizeText(bytes: number): string {
  const kilobyte = onMac() ? 1000 : 1024;
  const megabyte = kilobyte * kilobyte;
  const gigabyte = megabyte * kilobyte;
  if (bytes >= gigabyte) return `${(bytes / gigabyte).toFixed(2)} GB`;
  if (bytes >= megabyte) return `${(bytes / megabyte).toFixed(1)} MB`;
  return `${Math.round(bytes / kilobyte)} KB`;
}

/** The bytes of all the files of an entry, where the registry pins the size of each; null where it does not. */
export function sizeOfFiles(files: readonly { size: number | null }[]): number | null {
  let bytes = 0;
  for (const file of files) {
    if (typeof file.size !== 'number') return null;
    bytes += file.size;
  }
  return bytes;
}

/** Whether a model or a runtime is in place without the licence files that go with it (as an import by hand leaves it). */
export function licenceMissing(entry: Entry): boolean {
  if (!PRESENT.has(entry.state)) return false;
  if ('licence_missing' in entry && entry.licence_missing === true) return true;
  return entry.files.some(file => file.role === 'licence' && !PRESENT.has(file.state));
}

/** The downloads that the panel follows, but that of one entry. */
function without(downloads: Record<string, ModelDownload>, id: string): Record<string, ModelDownload> {
  const rest = { ...downloads };
  delete rest[id];
  return rest;
}

/** The reason that the shell or the engine gave for a failure, where it gave one. */
function reasonOf(data: unknown): string | null {
  const reason = data !== null && typeof data === 'object' ? (data as { reason?: unknown }).reason : undefined;
  return typeof reason === 'string' ? reason : null;
}

/** What the panel can ask the shell: a page in a browser downloads, imports and opens nothing. */
interface Actions {
  start: (id: string) => void;
  cancel: (id: string) => void;
  remove: (id: string) => void;
  importFiles: (id: string) => void;
  openLicence: (id: string) => void;
  can: { download: boolean; cancel: boolean; import: boolean; licence: boolean };
}

/**
 * The AI models panel of the Project Settings (spec of the photo tiers, §17.6, §12; spec of video AI, §8.5, §17.3): where the
 * models run (the runtime of the processor that the application brings, or that of DirectML for the graphics card, which is
 * downloaded on Windows; on macOS the runtime of the processor runs the graphics card too, with CoreML, and none is listed to
 * download), the device wanted, the memory that the models loaded take, and each model of photos and of video with its licence,
 * its notice, its size, its source and how it stands for the device in force. A model, or the runtime of the graphics card, is
 * downloaded with its licence files (the files of the device in force alone), its download cancelled, removed, its files imported
 * from the dialog of the system, and its licence opened; how a download goes is heard among the events of the engine, and what is
 * installed is asked again where the engine says that it changed (`ai.changed`).
 *
 * Unlike the colour settings it does not wait for Save: every button acts at once, and what it sets is this computer's. Opened for
 * a model (`shown`: a job failed without it), the panel is scrolled to that model once the list is there; opened for `voice`, to the
 * Voice section (`VoiceSettings`), which the shell's voice of Breeze TTS 2 has below the models.
 */
export function AiModels({ bridge, shown }: { bridge: Bridge; shown?: string }) {
  const words = useWords();
  const labels = words.label.studio.photoAi;
  const said = words.hint.studio.photoAi;
  const [listed, setListed] = useState<AiListed | null>(null);
  const [asking, setAsking] = useState(true);
  const [problem, setProblem] = useState<string | null>(null);
  const [downloads, setDownloads] = useModelDownloads(bridge);
  const [importing, setImporting] = usePageState<{ model: string; done: number; total: number } | null>(
    pageState({ call: bridge.importModel ?? noDownload }, 0, 'ai-import'), 'progress', null);
  useEffect(() => bridge.onEvent(event => {
    if (event.kind !== 'notification' || event.method !== 'ai.import.progress') return;
    const progress = event.params as { model: string; done: number; total: number };
    if (typeof progress?.model === 'string') setImporting(old => old?.model === progress.model ? progress : old);
  }), [bridge, setImporting]);
  const [restart, setRestart] = useState(false);
  const refusals = Object.fromEntries(Object.entries(REFUSALS).map(([reason, sentence]) => [reason, said[sentence]]));
  const [entryProblems, setEntryProblems] = useState<Record<string, string>>({});
  const entryProblem = (id: string, text = '') => setEntryProblems(all => ({ ...all, [id]: text }));
  const entryError = (id: string) => (error: unknown) => entryProblem(id, refusalOf(error, words.hint.studio, refusals).text);
  const refused = (error: unknown) => setProblem(refusalOf(error, words.hint.studio, refusals).text);

  const refresh = useCallback(() => {
    setAsking(true);
    callEngine(bridge, 'ai.models').then((answer) => {
      setProblem(null);
      setListed(answer);
      setAsking(false);
    }, (error: unknown) => {
      setAsking(false);
      setProblem(refusalOf(error, words.hint.studio).text);
    });
  }, [bridge, words]);
  useEffect(refresh, [refresh]);
  const box = useRef<HTMLElement>(null);
  const brought = useRef<string | null>(null);
  useEffect(() => {
    if (shown === undefined || listed === null || brought.current === shown) return;
    const entry = [...(box.current?.querySelectorAll<HTMLElement>('section[data-test]') ?? [])]
      .find(each => each.dataset.test === `ai-model-${shown}` || each.dataset.test === `ai-runtime-${shown}`
        || (shown === 'voice' && each.dataset.test === 'ai-voice'));
    if (entry === undefined) return;
    brought.current = shown;
    entry.scrollIntoView?.({ block: 'center' });
  }, [shown, listed]);

  useEffect(() => {
    if (!bridge.activeDownloads) return;
    let active = true;
    const changed = new Set<string>();
    const off = bridge.onEvent(event => {
      const download = modelDownloadOf(event);
      if (download) changed.add(download.model);
    });
    void bridge.activeDownloads().then(items => {
      if (!active) return;
      setDownloads(current => {
        const next = { ...current };
        for (const [id, value] of Object.entries(next)) {
          if (!changed.has(id) && value.state === 'running') delete next[id];
        }
        for (const item of items) if (!changed.has(item.model)) next[item.model] = item;
        return next;
      });
    }).catch(() => {}).finally(off);
    return () => { active = false; off(); };
  }, [bridge]);
  // How a download goes, of whichever project is open, and what the engine says changed of what is installed.
  useEffect(() => bridge.onEvent((event) => {
    if (event.kind === 'notification' && event.method === 'ai.changed') {
      refresh();
      return;
    }
    const told = modelDownloadOf(event);
    if (told === null) return;
    setDownloads(was => ({ ...was, [told.model]: told }));
    if (told.state !== 'running') { refresh(); window.dispatchEvent(new Event('studio-models-updated')); }
  }), [bridge, refresh]);

  // The files of the device in force are downloaded, as the state shown is of that device.
  const device = listed === null ? null : deviceInForce(listed.runtime);
  const start = (id: string) => {
    if (bridge.downloadModel === undefined || device === null) return;
    setProblem(null);
    entryProblem(id);
    setDownloads(was => ({ ...was, [id]: { model: id, file: null, received: 0, total: null, state: 'running' } }));
    bridge.downloadModel(id, { device }).then((answer) => {
      // What the shell refused before it told anything of the download, or how the download ended where nothing was heard of it.
      if (!answer.ok) {
        const reason = reasonOf(answer.error.data);
        setDownloads(was => ({
          ...was,
          [id]: { ...was[id], model: id, file: was[id]?.file ?? null, received: was[id]?.received ?? 0, total: was[id]?.total ?? null,
            state: reason === 'cancelled' ? 'cancelled' : 'failed', ...(reason === null ? {} : { reason }) },
        }));
      }
      refresh();
    }, (error: unknown) => {
      setDownloads(was => without(was, id));
      entryError(id)(error);
    });
  };
  const cancel = (id: string) => { void bridge.cancelModelDownload?.(id).catch(() => {}); };
  const remove = (id: string) => {
    if (!window.confirm(labels.Remove + ' · ' + id + '?')) return;
    setProblem(null);
    entryProblem(id);
    setDownloads(was => without(was, id));
    callEngine(bridge, 'ai.remove', { model: id }).then(refresh, entryError(id));
  };
  const importFiles = (id: string) => {
    if (bridge.importModel === undefined || importing) return;
    setImporting({ model: id, done: 0, total: 0 });
    setProblem(null);
    entryProblem(id);
    bridge.importModel(id).then((answer) => {
      if (!answer.ok) entryError(id)(new EngineError(answer.error));
      else window.dispatchEvent(new Event('studio-models-updated'));
      refresh();
    }, entryError(id)).finally(() => setImporting(null));
  };
  const openLicence = (id: string) => {
    if (bridge.openModelLicence === undefined) return;
    setProblem(null);
    entryProblem(id);
    const failed = () => entryProblem(id, said['The license could not be opened.']);
    bridge.openModelLicence(id).then((opened) => { if (!opened) failed(); }, failed);
  };
  const setDevice = (device: AiDevice) => {
    setProblem(null);
    callEngine(bridge, 'ai.configure', { device }).then((answer) => {
      setRestart(answer.restart);
      refresh();
    }, refused);
  };
  const actions: Actions = {
    start, cancel, remove, importFiles, openLicence,
    can: {
      download: typeof bridge.downloadModel === 'function', cancel: typeof bridge.cancelModelDownload === 'function',
      import: !importing && typeof bridge.importModel === 'function', licence: typeof bridge.openModelLicence === 'function',
    },
  };

  return <section ref={box} aria-label={labels['AI models']} data-test="ai-panel">
    {problem && <p className="project-settings-problem" role="alert" data-test="ai-problem">{problem}</p>}
    {importing && <div className="project-setting" role="status">
      <span>{importing.model}</span>
      <progress aria-label={importing.model} max={importing.total || 1} value={importing.total > 0 ? importing.done : undefined} />
      {importing.total > 0 && <button type="button" className="btn" onClick={() => {
        void callEngine(bridge, 'ai.import.cancel', {}).catch(entryError(importing.model));
      }}>{words.label.cancel}</button>}
    </div>}
    <h3 className="overline">{labels.Runtime}</h3>
    {listed === null
      ? <p className="caption" data-test="ai-unknown" data-asking={asking ? '' : undefined}>{labels['Not known']}</p>
      : <RuntimeState runtime={listed.runtime} restart={restart} onDevice={setDevice} downloadable={actions.can.download && listed.runtimes.some(item => item.state !== 'unpinned' && item.files.length > 0
        && item.files.every(file => !!file.sha256 && !!file.urls?.length))} />}
    {listed !== null && listed.runtimes.length > 0 && <>
      <h3 className="overline">{labels['Runtime for the graphics card']}</h3>
      {listed.runtimes.map(entry => <EntryRow key={entry.id} entry={entry} kind="runtime" device={deviceInForce(listed.runtime)}
        problem={entryProblems[entry.id]} download={downloads[entry.id] ?? null} actions={actions} />)}
    </>}
    <h3 className="overline">{labels['AI models']}</h3>
    {listed !== null && listed.models.map(entry => <EntryRow key={entry.id} entry={entry} kind="model" device={deviceInForce(listed.runtime)}
      problem={entryProblems[entry.id]} download={downloads[entry.id] ?? null} actions={actions} />)}
    <p className="caption">{said['Clavilux downloads models to the AI folder on this computer and verifies each file.']}</p>
    <div className="project-settings-actions">
      <button type="button" className="btn" onClick={refresh} disabled={asking} data-test="ai-refresh">
        <RotateCw size={13} aria-hidden="true" />{labels.Refresh}</button>
    </div>
    <VoiceSettings voice={bridge.voice} />
  </section>;
}

/** A line of facts: its name, and what it is. */
function Fact({ label, test, children }: { label: string; test: string; children: ReactNode }) {
  return <div className="project-setting" data-test={test}>
    <dt className="setting-name">{label}</dt>
    <dd className="project-setting-value">{children}</dd>
  </div>;
}

/**
 * Where the models run: the device that they run on now and the version of its runtime, or why they cannot run, and under it the
 * graphics adapter that the card's models use; what is loaded; the memory that the models loaded take, of it what those on the
 * graphics card take, and of the card what this process uses of it (on macOS of the unified memory, which the card shares with
 * the processor); and the device wanted, which takes the next start of the
 * engine where another runtime is loaded already. That the runtime of the graphics card is to be downloaded is said only where
 * the engine lists one (`downloadable`): on macOS the runtime of the processor runs the card, and its lack is the problem told.
 */
function RuntimeState({ runtime, restart, onDevice, downloadable }: {
  runtime: AiRuntimeState; restart: boolean; onDevice: (device: AiDevice) => void; downloadable: boolean;
}) {
  const words = useWords();
  const labels = words.label.studio.photoAi;
  const said = words.hint.studio.photoAi;
  const device = (of: AiDevice) => deviceName(labels, of);
  const version = runtime.loaded?.version ?? (runtime.device === 'gpu' ? runtime.gpu.version : runtime.cpu?.version) ?? null;
  const card = runtime.memory.card;
  const adapter = typeof runtime.adapter === 'string' && runtime.adapter !== '' ? runtime.adapter : null;
  const onCard = runtime.memory.gpu_models ?? 0;
  // The engine tells a problem by its name, and says it in words of its own beside it (`detail`).
  const problem = runtime.problem === undefined || runtime.problem === '' ? null
    : Object.hasOwn(PROBLEMS, runtime.problem) ? said[PROBLEMS[runtime.problem]] : runtime.problem;
  const detail = 'detail' in runtime && typeof runtime.detail === 'string' && runtime.detail !== '' ? runtime.detail : null;
  return <>
    <dl className="project-settings-used" data-test="ai-runtime">
      <Fact label={labels['Runs on']} test="ai-runs-on">
        <span data-test="ai-device-now">{runtime.available && runtime.device !== null ? device(runtime.device) : labels['Cannot run models']}</span>
        {runtime.available && version !== null && <span className="caption" lang="en" data-test="ai-runtime-version">{version}</span>}
      </Fact>
      {adapter !== null && <Fact label={labels['Graphics adapter']} test="ai-adapter"><span lang="en">{adapter}</span></Fact>}
      {problem !== null && <Fact label={labels.Problem} test="ai-runtime-problem">
        <span lang={problem === runtime.problem ? 'en' : undefined}>{problem}</span>
        {runtime.problem === 'runtime_failed' && window.clavilux?.platform === 'win32' &&
          <span className="caption">{words.hint.vcRuntime}</span>}
        {detail !== null && <span className="caption" lang="en" data-test="ai-runtime-detail">{detail}</span>}
      </Fact>}
      <Fact label={labels.Loaded} test="ai-runtime-loaded">
        {runtime.loaded === null ? labels['Not loaded yet'] : <>{device(runtime.loaded.device)} <span lang="en">{runtime.loaded.version}</span></>}
      </Fact>
      <Fact label={labels['Models in memory']} test="ai-memory">{sizeText(runtime.memory.models)}</Fact>
      {onCard > 0 && <Fact label={labels['Models on the graphics card']} test="ai-gpu-models">{sizeText(onCard)}</Fact>}
      {card !== undefined && <Fact label={labels[onMac() ? 'Unified memory' : 'Memory of the graphics card']} test="ai-card">
        {`${sizeText(card.used)} / ${sizeText(card.budget)}`}</Fact>}
    </dl>
    {!runtime.available && <p className="caption" data-test="ai-cannot-run">{said['The engine cannot run models now.']}</p>}
    {runtime.available && runtime.loaded === null && <p className="caption" data-test="ai-not-loaded">
      {said['No runtime is loaded yet: one is loaded when a model first runs.']}</p>}
    <div className="project-setting" data-test="setting-ai-device">
      <label className="setting-name" htmlFor="ai-device">{labels.Device}</label>
      <div className="project-setting-value">
        <select id="ai-device" className="field" value={runtime.wanted} data-test="ai-device"
          onChange={(event) => {
            const next: AiDevice = event.target.value === 'gpu' ? 'gpu' : 'cpu';
            if (next !== runtime.wanted) onDevice(next);
          }}>
          <option value="cpu">{labels['Processor (CPU)']}</option>
          <option value="gpu">{labels['Graphics card (GPU)']}</option>
        </select>
      </div>
    </div>
    {restart && <p className="caption" role="status" data-test="ai-restart">{said['The device takes effect the next time the engine starts.']}</p>}
    {runtime.wanted === 'gpu' && !runtime.gpu.installed && downloadable && <p className="caption" data-test="ai-gpu-missing">
      {said['The graphics runtime requires manual import of its files and licenses.']}</p>}
  </>;
}

/**
 * A model or a runtime: its title and how it stands for the device in force (with the other device's state beside it, where its
 * files name devices), its version, what it is used for, whether it runs on the processor only, its licence and notice, the size
 * of the files of the device in force and its source; what is missing of it; how its download goes; and what can be done with it.
 */
function EntryRow({ entry, kind, device, download, actions, problem }: {
  problem: string | undefined;
  entry: Entry; kind: 'model' | 'runtime'; device: AiDevice; download: ModelDownload | null; actions: Actions;
}) {
  const words = useWords();
  const labels = words.label.studio.photoAi;
  const said = words.hint.studio.photoAi;
  const running = download?.state === 'running';
  const present = PRESENT.has(entry.state);
  // What a download fetches: the files of the device in force and of none, so that a file of the other device that is not
  // published yet does not stop it.
  const fetched = filesOfDevice(entry.files, device);
  const pinned = entry.state !== 'unpinned' && fetched.length > 0 && fetched.every(file => !!file.sha256 && !!file.urls?.length);
  const lacking = licenceMissing(entry);
  const onDisk = entry.files.some(file => ON_DISK.has(file.state));
  const licence = entry.files.some(file => file.role === 'licence' && PRESENT.has(file.state));
  const size = sizeOfFiles(fetched);
  const notice = kind === 'model' ? modelNote(words, entry.id) : null;
  const state = stateName(labels, entry.state);
  const other: AiDevice = device === 'gpu' ? 'cpu' : 'gpu';
  const besides = entry.by_device?.[other];
  const purposes = [...new Set((entry.purpose ?? []).filter(purpose => Object.hasOwn(PURPOSES, purpose))
    .map(purpose => purposeText(words, PURPOSES[purpose])))];
  return <section aria-label={entry.title} data-test={`ai-${kind}-${entry.id}`} data-state={entry.state}>
    <div className="project-setting">
      <strong className="setting-name" lang="en" data-test="ai-title">{entry.title}</strong>
      <div className="project-setting-value">
        <span data-test="ai-state">{running ? labels.Downloading : state}</span>
        {besides !== undefined && <span className="caption" data-test="ai-state-other" data-device={other}>
          {`${deviceName(labels, other)} · ${stateName(labels, besides)}`}</span>}
        {entry.loaded === true && <span className="caption" data-test="ai-loaded">{labels.Loaded}</span>}
      </div>
    </div>
    <dl className="project-settings-used">
      <Fact label={labels.Version} test="ai-version"><span lang="en">{entry.version}</span></Fact>
      {purposes.length > 0 && <Fact label={labels['Used for']} test="ai-purpose">{purposes.map(each => <span key={each}>{each}</span>)}</Fact>}
      {entry.devices === 'cpu' && <Fact label={labels['Runs on']} test="ai-model-device">{labels['Processor only']}</Fact>}
      <Fact label={labels.License} test="ai-licence"><span lang="en">{entry.licence}</span></Fact>
      {(notice || entry.notice) && <Fact label={labels.Notice} test="ai-notice">
        {notice && <p>{notice}</p>}
        {!notice && entry.notice?.includes('Places2') && <p>{said['Places2 images are restricted to non-commercial research and education.']}</p>}
        {entry.notice?.includes('SA-1B') && <p>{said['SA-1B training data is licensed for research only.']}</p>}
        {entry.notice && notice !== entry.notice && <span lang="en">{entry.notice}</span>}
      </Fact>}
      <Fact label={labels.Size} test="ai-size">{size === null ? labels['Not known'] : sizeText(size)}</Fact>
      {entry.source !== undefined && entry.source !== '' && <Fact label={labels.Source} test="ai-source">
        <span lang="en" style={{ overflowWrap: 'anywhere' }}>{entry.source}</span>
      </Fact>}
    </dl>
    {!present && fetched.length > 0 && <ul className="caption" data-test="ai-required-files">
      {fetched.map(file => <li key={file.name} lang="en">{file.name}</li>)}
    </ul>}
    {!present && !running && (!pinned
      ? <p className="caption" data-test="ai-unpinned">{said['Its files are not published yet, so it cannot be downloaded: import its files instead.']}</p>
      : kind === 'model' && <p className="caption" data-test="ai-missing">{said['This model is not installed: download it, or import its files.']}</p>)}
    {lacking && <p className="caption" data-test="ai-licence-missing">{said['Its license files are not with it: download them, or import them.']}</p>}
    {problem && <p className="project-settings-problem" role="alert" data-test="ai-problem">{problem}</p>}
    {download !== null && <DownloadLine download={download} />}
    <div className="project-settings-actions">
      {actions.can.download && pinned && (!present || lacking) && <button type="button" className="btn btn-main" disabled={running}
        onClick={() => actions.start(entry.id)} data-test="ai-download"><Download size={13} aria-hidden="true" />{labels.Download}</button>}
      {actions.can.cancel && running && <button type="button" className="btn" onClick={() => actions.cancel(entry.id)} data-test="ai-cancel">
        <X size={13} aria-hidden="true" />{words.label.studio.discardDownload}</button>}
      {onDisk && <button type="button" className="btn" disabled={running} onClick={() => actions.remove(entry.id)} data-test="ai-remove">
        <Trash2 size={13} aria-hidden="true" />{kind === 'model' ? labels['Remove model'] : labels.Remove}</button>}
      {actions.can.import && <button type="button" className="btn btn-quiet" disabled={running} onClick={() => actions.importFiles(entry.id)}
        data-test="ai-import"><FolderInput size={13} aria-hidden="true" />{labels.Import}</button>}
      {actions.can.licence && licence && <button type="button" className="btn btn-quiet" onClick={() => actions.openLicence(entry.id)}
        data-test="ai-open-licence"><FileText size={13} aria-hidden="true" />{labels.License}</button>}
    </div>
  </section>;
}

/** How a download goes: the file that is being fetched with its bytes, or how it ended. */
function DownloadLine({ download }: { download: ModelDownload }) {
  const words = useWords();
  const labels = words.label.studio.photoAi;
  const said = words.hint.studio.photoAi;
  if (download.state === 'running') {
    const total = download.totalOfModel ?? download.total;
    const received = download.doneOfModel ?? download.received;
    return <div className="project-setting" role="status" data-test="ai-progress">
      <span className="caption" lang="en" data-test="ai-progress-file">{download.file ?? ''}</span>
      {total === null || total === 0 ? <progress aria-label={labels.Downloading} />
        : <progress max={total} value={Math.min(received, total)} aria-label={labels.Downloading} />}
      <span className="caption" data-test="ai-progress-bytes">
        {total === null ? sizeText(received) : `${sizeText(received)} / ${sizeText(total)}`}
      </span>
    </div>;
  }
  if (download.state === 'done') return <p className="caption" role="status" data-test="ai-download-done">{labels.Downloaded}</p>;
  if (download.state === 'cancelled') return <p className="caption" role="status" data-test="ai-download-cancelled">{said['The download was canceled.']}</p>;
  const sentence = download.reason !== undefined && Object.hasOwn(REASONS, download.reason) ? REASONS[download.reason] : 'The download failed.';
  return <p className="project-settings-problem" role="alert" data-test="ai-download-failed" data-reason={download.reason}>{said[sentence]}
    {download.need !== undefined && download.free !== undefined && <span> {words.label.studio.modelDiskHint.replace('{need}', sizeText(download.need)).replace('{free}', sizeText(download.free))}</span>}</p>;
}

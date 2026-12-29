import { pageState, usePageState } from '../pageState';
import { useCallback, useEffect, useId, useState, type ReactNode } from 'react';
import { Download, FileText, RotateCw, Square, Trash2, X } from 'lucide-react';
import { useWords } from '../../app/locale';
import { onMac } from '../../app/system';
import type { VoiceBridge } from '../../bridge';
import type { Messages } from '../../messages/en';
import { filled, type VoiceLabel, type VoiceSentence } from '../../messages/voice';
import {
  VOICE_LICENCE_URL, voiceEventOf, voiceStatusOf, type VoiceError, type VoicePlatform, type VoiceProgress, type VoiceSettingsChange,
  type VoiceStatus, type VoiceStep,
} from '../voiceModel';

type VoiceLabels = Messages['label']['studio']['voice'];
type VoiceHints = Messages['hint']['studio']['voice'];

/** The words of each step that a job says that it is at. */
export const STEP_LABELS: Readonly<Record<VoiceStep, VoiceLabel>> = {
  check: 'Checking the system', uv: 'Downloading uv', code: 'Downloading the code', python: 'Installing Python',
  packages: 'Installing packages', weights: 'Downloading the model', launcher: 'Setting up the launcher', start: 'Starting the server',
  say: 'Speaking',
};

/** Why a command was refused, by the code of the program or of the shell, where it is said in words of the page's own. */
const ERRORS: Readonly<Record<string, VoiceSentence>> = {
  licence: 'Accept the license first.',
  clone_unconfirmed: "Confirm that this is your own voice, or that you have the speaker's permission.",
  voice_busy: 'Wait for voice jobs to finish or cancel them before unloading.',
  running: 'This is running already.',
  timeout: 'It did not finish in time.',
};

/** The problems that stop an install before it begins: without WSL or a distribution of it nothing can be installed. */
const BLOCKING: ReadonlySet<string> = new Set(['no_wsl', 'no_distro', 'missing_distro', 'unsupported']);

/**
 * The sentence of a problem that the program tells by its code (`status`, or the error of a command), which says what to do: on
 * WSL and on Linux alike, but for a graphics card that cannot be seen; null for a code that the page has no words of.
 */
export function problemSentence(code: string, platform: VoicePlatform): VoiceSentence | null {
  switch (code) {
    case 'no_wsl': return 'WSL is not installed. Open PowerShell as administrator, run wsl --install, restart the computer, then come back here.';
    case 'port_busy': return 'The server port is busy. Choose a different port.';
    case 'probe': return 'Could not check the voice environment. Check WSL or the configured server.';
    case 'missing_distro': return 'The selected WSL distribution is unavailable. Choose another distribution.';
    case 'no_distro': return 'WSL has no Linux distribution yet. Run wsl --install -d Ubuntu in PowerShell, create its user, then come back here.';
    case 'no_gpu': return platform === 'linux'
      ? 'No NVIDIA graphics card was found. Install the NVIDIA driver and check that nvidia-smi works.'
      : 'No NVIDIA graphics card can be seen from WSL. Install the current NVIDIA driver, which supports WSL, and check that nvidia-smi works inside WSL.';
    case 'no_curl': return 'The Linux distribution lacks curl or tar. Install them there (on Ubuntu: sudo apt install curl tar), then refresh.';
    case 'gpu_memory': return 'Less than 8 GB of graphics memory is free right now. Close games or other models that use the graphics card, then try again.';
    case 'not_installed': return 'Breeze TTS 2 is not installed yet.';
    case 'unsupported': return 'Voice generation is not available on this system.';
    default: return null;
  }
}

/** What an error of the voice says: the page's sentence of its code where it has one, else the program's own message. */
export function voiceFailure(error: unknown, hints: VoiceHints): string {
  const message = error instanceof Error ? error.message : String(error);
  if (/address of a server/i.test(message)) return hints['Enter an HTTP or HTTPS server address.'];
  if (/voice is named by/i.test(message)) return hints['Use a valid file name of 1 to 64 characters.'];
  return /ipc|clavilux:voice-|remote method/i.test(message) ? hints['Check the voice settings and try again.'] : message;
}

export function errorText(error: VoiceError, hints: VoiceHints, platform: VoicePlatform = 'wsl'): string {
  const sentence = Object.hasOwn(ERRORS, error.code) ? ERRORS[error.code] : problemSentence(error.code, platform);
  return sentence === null ? error.message : hints[sentence];
}

/** A count of bytes, in GB or MB of 1024 on Windows and of 1000 on a Mac, as the AI models panel says the sizes of models. */
export function bytesText(bytes: number): string {
  const kilobyte = onMac() ? 1000 : 1024;
  const megabyte = kilobyte * kilobyte;
  const gigabyte = megabyte * kilobyte;
  return bytes >= gigabyte ? `${(bytes / gigabyte).toFixed(2)} GB` : `${(bytes / megabyte).toFixed(1)} MB`;
}

/** How far a job has come, in words: its step, and the bytes of a download or the sentence and the seconds of speech made. */
export function progressText(progress: VoiceProgress, labels: VoiceLabels): string {
  const parts: string[] = [labels[STEP_LABELS[progress.step]]];
  if (progress.done !== undefined && progress.total !== undefined && progress.total > 0) {
    parts.push(`${bytesText(progress.done)} / ${bytesText(progress.total)}`);
  } else if (progress.done !== undefined && progress.step !== 'say') {
    parts.push(bytesText(progress.done));
  }
  if (progress.sentence !== undefined && progress.sentences !== undefined) {
    parts.push(filled(labels['Sentence {i} of {n}'], { i: progress.sentence, n: progress.sentences }));
  }
  if (progress.seconds !== undefined) parts.push(filled(labels['{s} s of speech'], { s: progress.seconds.toFixed(1) }));
  return parts.join(' · ');
}

/** How far a job has come, with a bar where it says how much of how much is done; before it says anything, the step it begins with. */
export function VoiceProgressLine({ progress, test, first = 'check' }: { progress: VoiceProgress | null; test: string; first?: VoiceStep }) {
  const words = useWords();
  const labels = words.label.studio.voice;
  const bar = progress !== null && progress.step === 'say' && progress.sentence !== undefined && progress.sentences !== undefined && progress.sentences > 0
    ? { value: Math.min(progress.sentence, progress.sentences), max: progress.sentences }
    : progress?.done !== undefined && progress.total !== undefined && progress.total > 0
      ? { value: Math.min(progress.done, progress.total), max: progress.total } : null;
  return <div className="project-setting" role="status" data-test={test} data-step={progress?.step}>
    {bar === null ? <progress aria-label={labels[STEP_LABELS[progress?.step ?? first]]} />
      : <progress max={bar.max} value={bar.value} aria-label={labels[STEP_LABELS[progress?.step ?? first]]} />}
    <span className="caption" data-test={`${test}-text`}>{progress === null ? labels[STEP_LABELS[first]] : progressText(progress, labels)}</span>
    {progress?.message !== undefined && progress.message !== '' && <span className="caption" lang="en" data-test={`${test}-message`}>{progress.message}</span>}
  </div>;
}

/** A line of facts: its name, and what it is. */
function Fact({ label, test, children }: { label: string; test: string; children: ReactNode }) {
  return <div className="project-setting" data-test={test}>
    <dt className="setting-name">{label}</dt>
    <dd className="project-setting-value">{children}</dd>
  </div>;
}

/** An install as the section follows it: not asked, running with how far it has come, or how it ended. */
export type Install = { state: 'idle' } | { state: 'running'; progress: VoiceProgress | null } | { state: 'done' } | { state: 'cancelled' }
  | { state: 'failed'; error: VoiceError };

/**
 * The Voice section of the AI models panel: Breeze TTS 2, which the program installs into WSL (or onto Linux) at the user's word and
 * runs while it is used. It says where it would run, the distribution of WSL (to choose where there are several), the graphics card
 * and its free memory, whether it is installed and whether its server runs, and each problem with what to do about it. The licence
 * of the weights is shown with its address, and accepted before Install, which shows its step and its bytes with Cancel (a run again
 * goes on where it stopped). Uninstall asks first, saying what it deletes. The minutes after which an idle server stops, and the
 * address of a server that the user runs instead: with one, nothing is installed, started or stopped, and the status is of that
 * server. Systems without local support can still connect to an external server.
 */
export function VoiceSettings({ voice }: { voice: VoiceBridge | undefined }) {
  return voice ? <VoicePanel voice={voice} /> : null;
}

function VoicePanel({ voice }: { voice: VoiceBridge }) {
  const words = useWords();
  const labels = words.label.studio.voice;
  const said = words.hint.studio.voice;
  const id = useId();
  const [status, setStatus] = useState<VoiceStatus | null>(null);
  const [asking, setAsking] = useState(true);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [install, setInstall] = usePageState<Install>(pageState({ call: voice.install }, 0, 'voice-install'), 'state', { state: 'idle' });
  const [confirming, setConfirming] = useState(false);
  const [own, setOwn] = useState(false);
  const [port, setPort] = useState<string | null>(null);
  const [address, setAddress] = useState('');
  const [idle, setIdle] = useState('');
  const platform = status?.platform ?? 'wsl';
  const failed = useCallback((error: VoiceError) => setProblem(errorText(error, words.hint.studio.voice, platform)), [words, platform]);
  const thrown = useCallback((error: unknown) => setProblem(voiceFailure(error, words.hint.studio.voice)), [words]);

  /** Take a status that the program answered, and what the settings show of it. */
  const took = useCallback((value: unknown) => {
    const read = voiceStatusOf(value);
    if (read === null) return;
    setStatus(read);
    setOwn(read.external);
    setAddress(read.external ? read.url : '');
    setIdle(String(read.idle_minutes));
  }, []);
  const refresh = useCallback(() => {
    setProblem(null);
    setAsking(true);
    voice.status().then((answer) => {
      setAsking(false);
      if (answer.ok) took(answer.result);
      else failed(answer.error);
    }, (error: unknown) => {
      setAsking(false);
      thrown(error);
    });
  }, [voice, took, failed, thrown]);
  useEffect(refresh, [refresh]);

  // An install that runs already, which the section was closed over or another asked for, and how each goes and ends: once one has
  // ended, what is installed is asked again.
  useEffect(() => {
    let current = true;
    voice.jobs().then((jobs) => {
      const running = jobs.find(each => each.job === 'install');
      if (current && running !== undefined) setInstall({ state: 'running', progress: running.progress });
    }, () => {});
    const stop = voice.onEvent((told) => {
      const event = voiceEventOf(told);
      if (event === null || event.job !== 'install') return;
      if (event.state === 'running') setInstall({ state: 'running', progress: event.progress });
      else if (event.state === 'done') setInstall({ state: 'done' });
      else if (event.state === 'cancelled') setInstall({ state: 'cancelled' });
      else if (event.state === 'failed') setInstall({ state: 'failed', error: event.error });
      if (event.state !== 'running') refresh();
    });
    return () => {
      current = false;
      stop();
    };
  }, [voice, refresh]);

  const change = (changes: VoiceSettingsChange) => {
    setProblem(null);
    setBusy(true);
    voice.settings(changes).then((answer) => {
      setBusy(false);
      if (answer.ok) took(answer.result);
      else failed(answer.error);
    }, (error: unknown) => {
      setBusy(false);
      thrown(error);
    });
  };
  const start = () => {
    setProblem(null);
    setInstall({ state: 'running', progress: null });
    voice.install().then((answer) => {
      if (answer.ok) setInstall({ state: 'done' });
      else if (answer.error.code === 'cancelled') setInstall({ state: 'cancelled' });
      else setInstall({ state: 'failed', error: answer.error });
      refresh();
    }, (error: unknown) => {
      setInstall({ state: 'idle' });
      thrown(error);
    });
  };
  const cancel = () => { void voice.cancel('install').catch(() => {}); };
  const stopServer = () => {
    setProblem(null);
    setBusy(true);
    voice.stop().then((answer) => {
      setBusy(false);
      if (!answer.ok) failed(answer.error);
      refresh();
    }, (error: unknown) => {
      setBusy(false);
      thrown(error);
    });
  };
  const uninstall = () => {
    setProblem(null);
    setBusy(true);
    voice.uninstall().then((answer) => {
      setBusy(false);
      setConfirming(false);
      if (answer.ok) setInstall({ state: 'idle' });
      else failed(answer.error);
      refresh();
    }, (error: unknown) => {
      setBusy(false);
      setConfirming(false);
      thrown(error);
    });
  };
  const keepIdle = () => {
    const minutes = Number(idle);
    if (status === null || !Number.isInteger(minutes) || minutes < 1 || minutes > 60) {
      if (status !== null) setIdle(String(status.idle_minutes));
      return;
    }
    if (minutes !== status.idle_minutes) change({ idle_minutes: minutes });
  };
  const keepOwn = (on: boolean) => {
    setOwn(on);
    // Turned off, the user's own server is forgotten; turned on, it is kept once an address is saved.
    if (!on && status?.external === true) change({ url: '' });
  };

  const title = labels['Voice (Breeze TTS 2)'];
  const head = <>
    <h3 className="overline">{title}</h3>
    {problem && <p className="project-settings-problem" role="alert" data-test="voice-problem">{problem}</p>}
  </>;
  if (status === null) {
    return <section aria-label={title} data-test="ai-voice" data-state="unknown">
      {head}
      <p className="caption" data-test="voice-unknown" data-asking={asking ? '' : undefined}>{asking ? labels['Checking the system'] : words.label.studio.photoAi['Not known']}</p>
      <div className="project-settings-actions">
        <button type="button" className="btn" onClick={refresh} disabled={asking} data-test="voice-refresh"><RotateCw size={13} aria-hidden="true" />{labels.Refresh}</button>
      </div>
    </section>;
  }
  const unsupported = status.platform === 'unsupported';

  const external = status.external;
  const running = install.state === 'running';
  const accepted = status.licence_accepted;
  const selectDistro = (status.distros?.length ?? 0) > 1 || status.problems.some(each => each.code === 'missing_distro')
    || (!!status.distro && !!status.distros && !status.distros.includes(status.distro));
  const blocked = status.problems.some(each => BLOCKING.has(each.code));
  const shownProblems = status.problems.filter(each => each.code !== 'not_installed' && !(unsupported && each.code === 'unsupported'));
  const state = external ? 'external' : unsupported ? 'unsupported' : running ? 'installing' : status.installed ? 'installed' : accepted === undefined ? 'licence' : 'not-installed';
  return <section aria-label={title} data-test="ai-voice" data-state={state}>
    {head}
    {!unsupported && <p className="caption">{said['Breeze TTS 2 makes speech in Chinese and English on an NVIDIA graphics card with at least 8 GB of free memory, in WSL or on Linux. None of it comes with Clavilux: installing downloads about 7 GB of model files and 3 to 4 GB of packages from their publishers.']}</p>}
    <dl className="project-settings-used" data-test="voice-facts">
      {!unsupported && <Fact label={labels.Platform} test="voice-platform">{status.platform === 'wsl' ? labels['WSL on this computer'] : labels['Linux on this computer']}</Fact>}
      {status.gpu !== undefined && <Fact label={labels['Graphics card']} test="voice-gpu">
        <span lang="en">{status.gpu.name}</span>
        <span className="caption" data-test="voice-gpu-memory">{filled(labels['{free} free of {total}'], {
          free: bytesText(status.gpu.free_mib * 1024 * 1024), total: bytesText(status.gpu.total_mib * 1024 * 1024),
        })}</span>
      </Fact>}
      {!external && !unsupported && <Fact label={labels.Model} test="voice-installed">
        <span data-test="voice-installed-state">{status.installed ? labels.Installed : labels['Not installed']}</span>
        {status.installed && status.install !== undefined && status.install.weights !== ''
          && <span className="caption" lang="en" data-test="voice-revision">{status.install.weights.slice(0, 12)}</span>}
      </Fact>}
      <Fact label={labels.Server} test="voice-server">
        {external ? <><span>{labels['Your own server']}</span><span className="caption" lang="en" style={{ overflowWrap: 'anywhere' }}>{status.url}</span></>
          : <span data-test="voice-running">{status.running ? labels.Running : labels.Stopped}</span>}
      </Fact>
    </dl>
    {!external && !unsupported && <div className="project-setting">
        <label className="setting-name" htmlFor={id + '-port'}>{labels.Port}</label>
        <div className="project-setting-value">
          <input className="field" type="number" id={id + '-port'} min={1024} max={65535} step={1}
            value={port ?? String(status.port)} disabled={busy || running || status.running}
            onChange={event => setPort(event.target.value)}
            onKeyDown={event => {
              if (event.nativeEvent.isComposing || event.keyCode === 229) return;
              if (event.key === 'Escape') { event.stopPropagation(); setPort(null); }
              else if (event.key === 'Enter') { event.preventDefault(); event.currentTarget.blur(); }
            }}
            onBlur={() => {
              if (port === null) return;
              const next = Number(port);
              if (!Number.isInteger(next) || next < 1024 || next > 65535) { setProblem(labels.Port + ' 1024–65535'); return; }
              setPort(null);
              if (status.port !== next) change({ port: next });
            }} />
          <span className="caption">1024–65535</span>
        </div>
      </div>}
      {!external && status.platform === 'wsl' && selectDistro
      && <div className="project-setting" data-test="voice-distro-row">
        <label className="setting-name" htmlFor={`${id}-distro`}>{labels['WSL distribution']}</label>
        <div className="project-setting-value">
          <select id={`${id}-distro`} className="field" value={status.distro ?? ''} disabled={busy || running} data-test="voice-distro"
            onChange={(event) => { if (event.target.value !== status.distro) change({ distro: event.target.value || null }); }}>
            <option value="">{labels['Default distribution']}</option>
              {status.distro && !status.distros?.includes(status.distro) && <option disabled value={status.distro}>{status.distro}</option>}
            {status.distros?.map(each => <option key={each} value={each}>{each}</option>)}
          </select>
        </div>
      </div>}
    {!external && status.platform === 'wsl' && !selectDistro && status.distro !== undefined
      && <dl className="project-settings-used"><Fact label={labels['WSL distribution']} test="voice-distro-name"><span lang="en">{status.distro}</span></Fact></dl>}
    {shownProblems.length > 0 && <div className="project-setting" data-test="voice-problems">
      <span className="setting-name">{labels.Problem}</span>
      <div className="project-setting-value">
        {shownProblems.map((each) => {
          const sentence = problemSentence(each.code, status.platform);
          return <p key={each.code} className="caption" data-test="voice-problem-row" data-code={each.code}
            lang={sentence === null ? 'en' : undefined}>{sentence === null ? each.message : said[sentence]}</p>;
        })}
      </div>
    </div>}

    {!external && unsupported && <p className="caption" data-test="voice-unsupported">{said['To generate speech on this system, connect to your own server.']}</p>}
    {!external && !unsupported && <>
      <div className="project-setting" data-test="voice-licence">
        <span className="setting-name">{labels.License}</span>
        <div className="project-setting-value">
          <span lang="en">BreezeBlue Research and Non-Commercial License</span>
          <span className="caption" lang="en" style={{ overflowWrap: 'anywhere' }} data-test="voice-licence-url">{VOICE_LICENCE_URL}</span>
        </div>
      </div>
      <p className="caption">{said['The model is published under the BreezeBlue Research and Non-Commercial License: the model and the speech that it makes may be used for research and non-commercial purposes only.']}</p>
      {accepted === undefined
        ? <p className="caption" data-test="voice-licence-ask">{said['Read the license and accept it before installing.']}</p>
        : <p className="caption" data-test="voice-licence-accepted">{filled(labels['Accepted on {date}'], { date: Number.isNaN(Date.parse(accepted)) ? accepted : new Intl.DateTimeFormat(document.documentElement.lang || navigator.language, { dateStyle: 'medium' }).format(new Date(accepted)) })}</p>}
      <div className="project-settings-actions">
        <button type="button" className="btn btn-quiet" onClick={() => { void voice.openLicence().catch(thrown); }} data-test="voice-read-licence">
          <FileText size={13} aria-hidden="true" />{labels['Read the license']}</button>
        {accepted === undefined && <button type="button" className="btn" disabled={busy} onClick={() => change({ licence_accepted: true })}
          data-test="voice-accept">{labels['I accept the license']}</button>}
      </div>

      {running && <VoiceProgressLine progress={install.progress} test="voice-progress" />}
      {install.state === 'cancelled' && <p className="caption" role="status" data-test="voice-install-cancelled">
        {said['Installing was canceled. Install again to continue where it left off.']}</p>}
      {install.state === 'failed' && <p className="project-settings-problem" role="alert" data-test="voice-install-failed" data-code={install.error.code}>
        {errorText(install.error, said, status.platform)}</p>}
      {install.state === 'done' && status.installed && <p className="caption" role="status" data-test="voice-install-done">{said['Breeze TTS 2 is installed.']}</p>}
      {!status.installed && !running && <p className="caption">{said['Installing can take a long time. If it stops or is cancelled, Install again continues where it left off.']}</p>}
      <div className="project-settings-actions">
        {!status.installed && !running && <button type="button" className="btn btn-main" disabled={accepted === undefined || blocked || busy}
          onClick={start} data-test="voice-install"><Download size={13} aria-hidden="true" />{labels.Install}</button>}
        {running && <button type="button" className="btn" onClick={cancel} data-test="voice-cancel"><X size={13} aria-hidden="true" />{words.label.cancel}</button>}
        {status.installed && status.running && <button type="button" className="btn" disabled={busy} onClick={stopServer} data-test="voice-stop">
          <Square size={13} aria-hidden="true" />{labels['Stop server']}</button>}
        {status.installed && !running && !confirming && <button type="button" className="btn" disabled={busy} onClick={() => setConfirming(true)}
          data-test="voice-uninstall"><Trash2 size={13} aria-hidden="true" />{labels.Uninstall}</button>}
      </div>
      {confirming && <div className="project-setting" role="group" data-test="voice-uninstall-confirm">
        <p>{said[status.platform === 'wsl'
          ? 'Uninstall Breeze TTS 2? This deletes about 7 GB of downloaded files inside WSL. Saved voices are kept.'
          : 'Uninstall Breeze TTS 2? This deletes about 7 GB of downloaded files. Saved voices are kept.']}</p>
        <div className="project-settings-actions">
          <button type="button" className="btn" onClick={() => setConfirming(false)} data-first data-test="voice-uninstall-no">{words.label.cancel}</button>
          <button type="button" className="btn btn-main" disabled={busy} onClick={uninstall} data-test="voice-uninstall-yes">{labels.Uninstall}</button>
        </div>
      </div>}

      <div className="project-setting" data-test="voice-idle-row">
        <label className="setting-name" htmlFor={`${id}-idle`}>{labels['Stop when idle for (minutes)']}</label>
        <div className="project-setting-value">
          <input id={`${id}-idle`} className="field" type="number" min={1} max={60} step={1} value={idle} disabled={busy} data-test="voice-idle"
            onChange={(event) => setIdle(event.target.value)} onBlur={keepIdle}
            onKeyDown={(event) => { if (event.key === 'Enter' && !event.nativeEvent.isComposing && event.keyCode !== 229) keepIdle(); }} />
        </div>
        <p className="caption project-setting-hint">{said['The server stops by itself after this many minutes without a request, to free the memory of the graphics card.']}</p>
      </div>
    </>}

    <div className="project-setting" data-test="voice-own-row">
      <label className="setting-name">
        <input type="checkbox" checked={own} disabled={busy || running} onChange={(event) => keepOwn(event.target.checked)} data-test="voice-own" />
        {' '}{labels['Use my own server address']}
      </label>
      {own && <div className="project-setting-value">
        <input className="field" type="url" aria-label={labels['Server address']} placeholder="http://127.0.0.1:7860" value={address}
          disabled={busy} onChange={(event) => setAddress(event.target.value)} data-test="voice-url" />
        <button type="button" className="btn" disabled={busy || address.trim() === '' || (external && address.trim() === status.url)}
          onClick={() => {
            if (!/^https?:\/\//i.test(address.trim())) {
              setProblem(words.hint.studio.voice['Enter an HTTP or HTTPS server address.']);
              return;
            }
            change({ url: address.trim() });
          }} data-test="voice-url-save">{labels.Save}</button>
      </div>}
      <p className="caption project-setting-hint">{said['With your own address set, Clavilux uses the server that you run there, and installs, starts or stops nothing.']}</p>
    </div>
    <div className="project-settings-actions">
      <button type="button" className="btn" onClick={refresh} disabled={asking} data-test="voice-refresh"><RotateCw size={13} aria-hidden="true" />{labels.Refresh}</button>
    </div>
  </section>;
}

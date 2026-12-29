import { useCallback, useEffect, useState } from 'react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import type { CacheText } from '../../messages/cache';
import {
  callEngine, writtenCacheSettings, type BackgroundWhy, type CacheClean, type CacheFormat, type CacheMode, type CacheSettings,
  type CacheStatus, type Project,
} from '../engine';
import { refusalText } from '../inspector/refusal';
import type { VideoCacheState } from '../videoAiEngine';
import '../inspector/ai/picture.css';
import {
  GIB, LEAST_PROJECT_GIB, MOST_FREE_GIB, storeCacheMachine, storedCacheMachine, tellMachine, type CacheMachine,
} from './cacheMachine';

type Bridge = Pick<EngineBridge, 'call'>;

const MODES: readonly { value: CacheMode; label: CacheText }[] = [
  { value: 'off', label: 'Off' }, { value: 'smart', label: 'Smart' }, { value: 'user', label: 'User' },
];
const FORMATS: readonly { value: CacheFormat; label: CacheText }[] = [
  { value: 'lossless', label: 'Lossless (half float)' },
];
const WHY: Record<BackgroundWhy, CacheText> = {
  not_told: 'No word from the studio window', stale: 'No word from the studio window', behind: 'Background caching is on hold because the studio window is in the background',
  away: 'Background caching is on hold after 3 minutes of inactivity', busy: 'Background caching is on hold while you use the app', paused: 'Paused',
};
const USED: readonly { key: keyof CacheStatus['used']; label: CacheText }[] = [
  { key: 'render', label: 'Cached frames' }, { key: 'proxies', label: 'Proxies' }, { key: 'thumbnails', label: 'Thumbnails' },
  { key: 'waveforms', label: 'Waveforms' }, { key: 'other', label: 'Other files' },
];
const CLEANS: readonly { what: CacheClean; label: CacheText }[] = [
  { what: 'render', label: 'Delete render cache' }, { what: 'render_unused', label: 'Delete unused render cache' },
  { what: 'proxies_unused', label: 'Delete unused proxies' }, { what: 'analysis', label: 'Delete thumbnails and waveforms' },
];

/** A count of bytes in GB of 1024³, as the room is set. */
export function gigabytes(bytes: number): string {
  return `${(bytes / GIB).toFixed(bytes < 10 * GIB ? 2 : 1)} GB`;
}

/** The settings of the render cache of a project as they are read, the defaults filled in. */
export function cacheSettingsOf(project: Project | null): Required<CacheSettings> {
  const set = project?.cache ?? {};
  return {
    mode: set.mode ?? 'smart', format: set.format ?? 'lossless', user_transitions: set.user_transitions ?? false,
    user_composites: set.user_composites ?? false, user_fusion_effects: set.user_fusion_effects ?? true,
  };
}

/**
 * The Render Cache panel of the Project Settings window: what the project caches (its mode, its
 * format, and what User mode caches of itself; Reference Manual 20, pp. 144–145, 200–205), what
 * this computer keeps to (the pause of work done unasked, the room of a project, what is kept free
 * on its disk), what the caches of the project hold, and the deleting of them.
 *
 * Unlike the colour settings it does not wait for Save: a setting of the project is one
 * `set_cache_settings`, sent as it is changed (one undo takes it back), and the rest are of this
 * computer or are actions.
 */
export function CachePanel({ bridge, project }: { bridge: Bridge; project: Project | null }) {
  const words = useWords();
  const said = words.label.studio.cache;
  const [status, setStatus] = useState<CacheStatus | null>(null);
  const [machine, setMachine] = useState<CacheMachine>(storedCacheMachine);
  const [problem, setProblem] = useState<string | null>(null);
  const settings = cacheSettingsOf(project);

  const refresh = useCallback(() => {
    void callEngine(bridge, 'cache.status').then(setStatus, () => setStatus(null));
  }, [bridge]);
  useEffect(() => {
    refresh();
    const timer = setInterval(refresh, 5000);
    return () => clearInterval(timer);
  }, [refresh]);

  const setProject = (patch: Partial<CacheSettings>) => {
    const next = writtenCacheSettings({ ...settings, ...patch }) ?? {};
    setProblem(null);
    callEngine(bridge, 'transaction.apply', { ops: [{ op: 'set_cache_settings', settings: next }] })
      .catch((error: unknown) => setProblem(refusalText(error, words.hint.studio)));
  };
  const setOfMachine = (patch: Partial<CacheMachine>) => {
    const next = { ...machine, ...patch };
    setMachine(next);
    storeCacheMachine(next);
    setProblem(null);
    tellMachine(bridge, next).then(setStatus, (error: unknown) => setProblem(refusalText(error, words.hint.studio)));
  };
  const [cleaning, setCleaning] = useState(false);
  const [freed, setFreed] = useState<{ files: number; bytes: number } | null>(null);
  const clean = (what: CacheClean) => {
    const action = CLEANS.find(item => item.what === what);
    const size = what === 'render' && status ? '\n' + words.label.studio.cacheVolume + ' · ' + gigabytes(status.used.render) : '';
    if (cleaning || !action || !window.confirm(said[action.label] + '?' + size)) return;
    setCleaning(true);
    setFreed(null);
    setProblem(null);
    callEngine(bridge, 'cache.clean', { what }).then(after => {
      setFreed({ files: after.deleted, bytes: after.bytes ?? Math.max(0, (status?.counted ?? 0) - after.counted) });
      setStatus(after);
    }, (error: unknown) => setProblem(refusalText(error, words.hint.studio))).finally(() => setCleaning(false));
  };
  const background = status?.background ?? null;

  return <section aria-label={said['Render Cache']} data-test="cache-panel">
    {problem && <p className="project-settings-problem" role="alert" data-test="cache-problem">{problem}</p>}
    <h3 className="overline">{said['Render Cache']}</h3>
    <div className="project-setting" data-test="setting-cache-mode">
      <label className="setting-name" htmlFor="cache-mode">{said['Render cache mode']}</label>
      <div className="project-setting-value">
        <select id="cache-mode" className="field" value={settings.mode} disabled={project === null}
          onChange={event => setProject({ mode: event.target.value as CacheMode })} data-test="cache-mode">
          {MODES.map(each => <option key={each.value} value={each.value}>{said[each.label]}</option>)}
        </select>
      </div>
    </div>
    <div className="project-setting" data-test="setting-cache-format">
      <label className="setting-name" htmlFor="cache-format">{said['Render cache format']}</label>
      <div className="project-setting-value">
        <select id="cache-format" className="field" value={settings.format} disabled={project === null}
          onChange={event => setProject({ format: event.target.value as CacheFormat })} data-test="cache-format">
          {FORMATS.map(each => <option key={each.value} value={each.value}>{said[each.label]}</option>)}
        </select>
      </div>
    </div>
    <Check label={said['Automatically cache transitions in User mode']} checked={settings.user_transitions} disabled={project === null}
      onChange={on => setProject({ user_transitions: on })} test="cache-user-transitions" />
    <Check label={said['Automatically cache composites in User mode']} checked={settings.user_composites} disabled={project === null}
      onChange={on => setProject({ user_composites: on })} test="cache-user-composites" />
    <Check label={said['Automatically cache Fusion effects in User mode']} checked={settings.user_fusion_effects} disabled={project === null}
      onChange={on => setProject({ user_fusion_effects: on })} test="cache-user-fusion" />

    <h3 className="overline">{said['This computer']}</h3>
    <Check label={said['Pause background caching']} checked={machine.paused} onChange={on => setOfMachine({ paused: on })}
      test="cache-pause" />
    <p className="caption" data-test="cache-background">
      {background === null ? said['Not known'] : background.allowed ? said['Background caching is allowed now']
        : said[WHY[background.why ?? 'not_told']]}
      {' · '}{said['Background work starts 5 seconds after you stop and stops when you are away 3 minutes']}
    </p>
    <Gib id="cache-room" label={said['Cache size limit for this project']} value={machine.projectGib} least={LEAST_PROJECT_GIB} most={1_000_000}
      onCommit={value => setOfMachine({ projectGib: value })} test="cache-room" />
    <Gib id="cache-free" label={said['Always keep free on disk']} value={machine.freeGib} least={0} most={MOST_FREE_GIB}
      onCommit={value => setOfMachine({ freeGib: value })} test="cache-free" />

    <dl className="project-settings-used" data-test="cache-used">
      {USED.map(each => <div key={each.key} className="project-setting" data-test={`cache-used-${each.key}`}>
        <dt className="setting-name">{said[each.label]}</dt>
        <dd className="project-setting-value">{status === null ? said['Not known'] : gigabytes(status.used[each.key])}</dd>
      </div>)}
      <div className="project-setting" data-test="cache-counted">
        <dt className="setting-name">{said['Used toward the limit']}</dt>
        <dd className="project-setting-value">{status === null ? said['Not known'] : `${gigabytes(status.counted)} / ${gigabytes(status.project_bytes)}`}</dd>
      </div>
      <div className="project-setting" data-test="cache-volume">
        <dt className="setting-name">{said['Free disk space']}</dt>
        <dd className="project-setting-value">{status?.volume_free == null ? said['Not known'] : gigabytes(status.volume_free)}</dd>
      </div>
    </dl>
    {status?.full && <p className="caption" role="status" data-tone="bad" data-test="cache-full">{said['The cache is full']}</p>}
    <div className="project-settings-actions">
      {CLEANS.map(each => <button key={each.what} type="button" disabled={cleaning} className="btn" onClick={() => clean(each.what)}
        data-test={`cache-clean-${each.what}`}>{said[each.label]}</button>)}
      <button type="button" className="btn" onClick={refresh} data-test="cache-refresh">{said.Refresh}</button>
    </div>
    {cleaning && <progress />}
    {freed !== null && <p role="status">{words.hint.studio.pictureAi['Deleted {size}.'].replace('{size}', freed.bytes.toLocaleString() + ' B')} · {words.label.studio.cacheCounts} {freed.files}</p>}
    <AiCache bridge={bridge} told={status} />
  </section>;
}

/**
 * The cache of AI of the project (spec of the video AI round, §6, §17.1): what models made for it, which the derived cache keeps
 * apart from the render cache under its own room (`video.cache`: its bytes of its room), asked again whenever the panel's figures
 * are (`told`); and Delete AI Cache, which asks first, then deletes every series of it (`video.cache.clear`) and says how much went.
 * What it made is made again when it is needed. An engine of before the video AI round says nothing of it: its figures are not known.
 */
function AiCache({ bridge, told }: { bridge: Bridge; told: CacheStatus | null }) {
  const words = useWords();
  const labels = words.label.studio.pictureAi;
  const said = words.hint.studio.pictureAi;
  const [cache, setCache] = useState<VideoCacheState | null>(null);
  const [skipped, setSkipped] = useState(0);
  const [clearing, setClearing] = useState(false);
  const [asking, setAsking] = useState(false);
  const [deleted, setDeleted] = useState<number | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [again, setAgain] = useState(0);
  useEffect(() => {
    let live = true;
    callEngine(bridge, 'video.cache').then((answer) => { if (live) setCache(answer); }, () => { if (live) setCache(null); });
    return () => { live = false; };
  }, [bridge, told, again]);
  const clear = () => {
    setClearing(true);
    setSkipped(0);
    setAsking(false);
    setProblem(null);
    callEngine(bridge, 'video.cache.clear', {}).then((answer) => {
      setSkipped(answer.skipped ?? 0);
      setDeleted(typeof answer?.bytes === 'number' ? answer.bytes : 0);
      setAgain(count => count + 1);
    }, (error: unknown) => setProblem(refusalText(error, words.hint.studio))).finally(() => setClearing(false));
  };
  return <div className="picture-ai-cache" data-test="ai-cache">
    <h3 className="overline">{labels['AI Cache']}</h3>
    <p className="caption project-setting-hint">
      {said['What models made for this project: frames of Speed Warp and UltraNR, masks, depth and analyses. It is made again when it is needed.']}
    </p>
    <dl className="project-settings-used">
      <div className="project-setting" data-test="ai-cache-used">
        <dt className="setting-name">{labels['AI cache files']}</dt>
        <dd className="project-setting-value">{cache === null ? labels['Not known'] : `${gigabytes(cache.bytes)} / ${gigabytes(cache.room)}`}</dd>
      </div>
    </dl>
    {problem !== null && <p className="project-settings-problem" role="alert" data-test="ai-cache-problem">{problem}</p>}
    {clearing && <progress />}
    {skipped > 0 && <p role="status">{words.label.studio.skippedWriting} · {skipped}</p>}
    {deleted !== null && <p className="caption" role="status" data-test="ai-cache-deleted">{said['Deleted {size}.'].replace('{size}', gigabytes(deleted))}</p>}
    {asking ? <div className="picture-ai-cache-ask" role="group" data-test="ai-cache-ask">
      <p>{said['Delete what models made for this project? It is made again when it is needed, which can take a long time.']}</p>
      <button type="button" className="btn btn-bad" onClick={clear} data-test="ai-cache-confirm">{labels['Delete AI Cache']}</button>
      <button type="button" className="btn btn-quiet" onClick={() => setAsking(false)} data-test="ai-cache-keep">{words.label.cancel}</button>
    </div> : <div className="project-settings-actions">
      <button type="button" className="btn" disabled={clearing || cache === null || cache.bytes === 0} onClick={() => { setDeleted(null); setAsking(true); }}
        data-test="ai-cache-delete">{labels['Delete AI Cache']}</button>
    </div>}
  </div>;
}

function Check({ label, checked, onChange, test, disabled }: {
  label: string; checked: boolean; onChange: (on: boolean) => void; test: string; disabled?: boolean;
}) {
  return <label className="project-setting project-check" data-test={`setting-${test}`}>
    <input type="checkbox" checked={checked} disabled={disabled} onChange={event => onChange(event.target.checked)} data-test={test} />
    <span>{label}</span>
  </label>;
}

/** A number of GB, sent when it is left or Enter is pressed; Escape puts it back. */
function Gib({ id, label, value, least, most, onCommit, test }: {
  id: string; label: string; value: number; least: number; most: number; onCommit: (value: number) => void; test: string;
}) {
  const [typed, setTyped] = useState<string | null>(null);
  const commit = () => {
    if (typed === null) return;
    const number = Math.max(least, Math.min(most, Number(typed)));
    setTyped(null);
    if (typed.trim() !== '' && Number.isFinite(number) && number >= least && number <= most && number !== value) onCommit(number);
  };
  return <div className="project-setting" data-test={`setting-${test}`}>
    <label className="setting-name" htmlFor={id}>{label}</label>
    <div className="project-setting-value">
      <input id={id} className="field project-nits" type="number" min={least} max={most} value={typed ?? String(value)}
        onChange={event => setTyped(event.target.value)} onBlur={commit}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === 'Enter') { event.preventDefault(); commit(); }
          else if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); setTyped(null); }
        }} data-test={test} />
      {typed !== null && (!typed.trim() || Number(typed) < least || Number(typed) > most) &&
        <span role="alert" className="caption">{least} – {most}</span>}
      <span className="caption">GB</span>
    </div>
  </div>;
}

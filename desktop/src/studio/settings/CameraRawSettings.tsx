import { useContext, useEffect, useRef, useState } from 'react';
import { RotateCw } from 'lucide-react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import { refusalText } from '../inspector/refusal';
import { callEngine, type CameraRaw, type PluginListed, type PluginSetting, type PluginsListed } from '../engine';
import { RawField, type RawFieldEvents } from '../color/CameraRawPalette';
import { rawControls, rawGroups, withValue } from '../color/cameraRaw';
import { RawStatusContext, rawSourceName } from '../media/rawStatus';
import '../color/cameraRaw.css';

/**
 * The Camera Raw panel of the Project Settings (Reference Manual 20, p. 166; plan of phase 6, R7):
 * the defaults that the project sets for each source of camera raw, made of the settings that its
 * plugin describes, as the palette's are; whether the engine writes sidecars beside the files;
 * whether it reads ProRes RAW, which it decodes through FFmpeg's decoder (`rawProRes.ts`); and the
 * plugins installed, as `plugins.list` lists them, with Rescan, which reads their folder again and
 * asks the engine again which media can be read (`raw.status`).
 *
 * The defaults and the switch are edits of the window's draft, sent when Save is clicked: the
 * defaults as `set_raw_default` in the one transaction of Save, the switch as a preference of this
 * computer. A plugin that was not started yet has said nothing of its settings: Load plugin
 * settings starts those that can be used (`plugins.list` with `start`), which may take a while.
 */
export function CameraRawSettings({ bridge, defaults, onDefault, sidecars, onSidecars, proresRaw, onProResRaw }: {
  bridge: Pick<EngineBridge, 'call'>;
  /** What the project sets for each source, as the draft has it. */
  defaults: Readonly<Record<string, CameraRaw>>;
  onDefault: (source: string, raw: CameraRaw | null) => void;
  sidecars: boolean;
  onSidecars: (on: boolean) => void;
  /** Whether ProRes RAW is read, as the draft has it; the switch is shown where it is given. */
  proresRaw?: boolean;
  onProResRaw?: (on: boolean) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.cameraRaw;
  const said = words.hint.studio.cameraRaw;
  const { refresh } = useContext(RawStatusContext);
  const [listed, setListed] = useState<PluginsListed | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const live = useRef(true);
  useEffect(() => () => { live.current = false; }, []);

  const list = async (params: { rescan?: boolean; start?: boolean }) => {
    setBusy(true);
    setProblem(null);
    try {
      const answer = await callEngine(bridge, 'plugins.list', params);
      if (!live.current) return;
      setListed(answer);
      // Media whose plugin was installed, or is gone, is marked as it is now.
      if (params.rescan === true) refresh();
    } catch (error) {
      if (live.current) setProblem(refusalText(error, words.hint.studio));
    } finally {
      if (live.current) setBusy(false);
    }
  };
  useEffect(() => { void list({}); }, [bridge]);

  const plugins: readonly PluginListed[] = listed?.plugins ?? [];
  const unstarted = plugins.some(plugin => plugin.said === undefined && plugin.state !== 'unusable');

  return <div className="camera-raw-settings" data-test="settings-camera-raw">
    <section aria-label={labels.sidecars}>
      <h3 className="overline">{labels.title}</h3>
      <label className="project-setting project-check" data-test="setting-raw-sidecars">
        <input type="checkbox" checked={sidecars} onChange={event => onSidecars(event.target.checked)} data-test="raw-sidecars" />
        <span>{labels.sidecars}</span>
      </label>
      <p className="caption project-setting-hint">{said.sidecars}</p>
      {proresRaw !== undefined && onProResRaw !== undefined && <>
        <label className="project-setting project-check" data-test="setting-raw-prores">
          <input type="checkbox" checked={proresRaw} onChange={event => onProResRaw(event.target.checked)} data-test="raw-prores" />
          <span>{labels.proresRaw}</span>
        </label>
        <p className="caption project-setting-hint">{said.proresRaw}</p>
      </>}
    </section>

    <section aria-label={labels.plugins}>
      <h3 className="overline">{labels.plugins}</h3>
      <div className="color-palette-head">
        <button type="button" className="btn" disabled={busy} onClick={() => void list({ rescan: true })} data-test="plugins-rescan">
          <RotateCw size={12} /> {labels.rescan}
        </button>
        {unstarted && <button type="button" className="btn" disabled={busy} onClick={() => void list({ start: true })} data-test="plugins-start">
          {labels.start}
        </button>}
      </div>
      {problem && <p className="project-settings-problem" role="alert" data-test="plugins-problem">{problem}</p>}
      {listed?.folder && <p className="caption"><code>{listed.folder}</code>
        {window.clavilux?.engine?.openPluginFolder && <button className="btn btn-quiet" type="button"
          onClick={() => void window.clavilux?.engine?.openPluginFolder?.().then(ok => {
            if (!ok) setProblem(words.hint.requestFailed);
          }).catch(() => setProblem(words.hint.requestFailed))}>{words.label.studio.render.reveal}</button>}
      </p>}
      {listed?.known?.map(entry => <p className="caption" key={entry.plugin + entry.extension}>
        {entry.format} (.{entry.extension}) · {entry.name} · {entry.installed ? labels.states.installed : said.noPlugins}
        {!entry.installed && entry.extension.toLowerCase() === 'braw' && ' · ' + words.hint.studio.rawConvert}
      </p>)}
      {listed !== null && plugins.length === 0 && <p className="caption" data-test="plugins-none">{said.noPlugins}</p>}
      {plugins.length > 0 && <table className="camera-raw-plugins" data-test="plugins-list">
        <thead><tr>
          <th>{labels.columns.id}</th><th>{labels.columns.name}</th><th>{labels.columns.version}</th>
          <th>{labels.columns.state}</th><th>{labels.columns.problem}</th>
        </tr></thead>
        <tbody>{plugins.map(plugin => <tr key={plugin.id} data-test={`plugin-${plugin.id}`}>
          <td>{plugin.id}</td><td>{plugin.name}</td><td>{plugin.version}</td>
          <td data-state={plugin.state}>{labels.states[plugin.state] ?? plugin.state}</td>
          <td>{plugin.problem ?? ''}</td>
        </tr>)}</tbody>
      </table>}
    </section>

    <section aria-label={labels.defaults}>
      <h3 className="overline">{labels.defaults}</h3>
      {(listed?.builtin ?? []).map(source => <PluginDefaults key={source.id} id={source.id} name={rawSourceName(words, source)}
        specs={source.settings} raw={defaults[source.id] ?? null} onChange={raw => onDefault(source.id, raw)} />)}
      {plugins.filter(plugin => plugin.state !== 'unusable').map(plugin => <PluginDefaults key={plugin.id} id={plugin.id} name={plugin.name}
        specs={plugin.said?.settings} raw={defaults[plugin.id] ?? null} onChange={raw => onDefault(plugin.id, raw)} />)}
    </section>
  </div>;
}

/**
 * The defaults of the project for the files that one source reads (a plugin, or ProRes RAW, which the engine reads itself): a
 * control of each setting that it describes (`specs`; none of a plugin that has not said them yet).
 */
function PluginDefaults({ id: source, name, specs, raw, onChange }: {
  id: string; name: string; specs: PluginSetting[] | undefined; raw: CameraRaw | null; onChange: (raw: CameraRaw | null) => void;
}) {
  const words = useWords();
  const said = words.hint.studio.cameraRaw;
  const controls = specs === undefined ? [] : rawControls(specs, null);
  const set = (id: string, value: number | boolean | string) => onChange(withValue(raw, id, value));
  const events: RawFieldEvents = { begin: () => {}, move: set, end: () => {}, set };
  return <div className="camera-raw" data-test={`raw-defaults-${source}`}>
    <h4 className="overline">{name}</h4>
    {specs === undefined && <p className="caption">{said.notStarted}</p>}
    {specs !== undefined && controls.length === 0 && <p className="caption">{said.noSettings}</p>}
    {rawGroups(controls).map(({ group, controls: inGroup }) => <div key={group} className="camera-raw-group">
      {group !== '' && <span className="caption">{group}</span>}
      {inGroup.map(control => {
        const { id } = control.spec;
        const has = raw !== null && Object.hasOwn(raw, id);
        const enabled = Object.entries(control.spec.when ?? {}).every(([depends, allowed]) => {
          const current = raw?.[depends] ?? specs?.find(option => option.id === depends)?.default;
          return current !== undefined && allowed.includes(current);
        });
        return <RawField key={id} control={control} value={has ? raw[id] : control.spec.default} from={has ? 'project' : 'file'} disabled={!enabled}
          events={events} onReset={has ? () => onChange(withValue(raw, id, undefined)) : null} />;
      })}
    </div>)}
  </div>;
}

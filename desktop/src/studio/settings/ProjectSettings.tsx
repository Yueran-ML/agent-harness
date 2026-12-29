import { useContext, useEffect, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from 'react';
import { FolderOpen, RotateCw } from 'lucide-react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { EngineBridge } from '../../bridge';
import { callEngine, keptColor, type CameraRaw, type ColorSettings, type LutLibrary, type LutPair, type Op, type Project, type SatRolloff } from '../engine';
import { refusalText } from '../inspector/refusal';
import { lutBroken, lutDimension, namedLuts } from '../color/luts';
import { useLutLibrary } from '../color/useLuts';
import { hdrOffEverywhere, useViewerHdr } from '../viewerDisplay';
import { onMac, shortcutOf } from '../../app/system';
import { useRawSidecars } from '../rawSidecars';
import { useRawProRes } from '../rawProRes';
import { CameraRawSettings } from './CameraRawSettings';
import { RawStatusContext } from '../media/rawStatus';
import {
  ACES_VERSIONS, acesVersionPatch, BYPASS, colorFieldsShown, DAVINCI, draftChanges, drafted, DRTS, GAMUT_NAMES, GAMUTS, gammasOf, LOG,
  LUMINANCE_NAMES, LUMINANCES, NODE_LUT_NAMES, ODTS, PRESET_NAMES, PRESETS, presetPatch, PROCESSING_NAMES, processingPatch, RESIZES,
  SCIENCE_NAMES, SCIENCES, separateGamma, SPACES, SPLIT_GAMUTS, splitSpace, joinSpace, withEdit, withGamut, type ColorField,
} from './colorSettings';
import { CachePanel } from './CachePanel';
import { AiModels } from './AiModels';
import { MasterPanel } from './MasterPanel';
import { SubtitlesPanel } from './SubtitlesPanel';
import { useShellWords } from '../ai/shellWords';
import './settings.css';

/**
 * The panels of the window, in the order of its sidebar: Master Settings first and Subtitles and Transcription after Camera Raw and
 * the Render Cache, as Resolve orders them (Reference Manual 20, p. 137; spec of the video AI round, §17.1), and the AI models last
 * (spec of the photo tiers, §17.6).
 */
export const SETTINGS_PANELS = ['master', 'color', 'general', 'raw', 'cache', 'subtitles', 'ai'] as const;
export type Panel = typeof SETTINGS_PANELS[number];
/** Whether a name is that of a panel of the window. */
export function isSettingsPanel(name: string): name is Panel {
  return (SETTINGS_PANELS as readonly string[]).includes(name);
}
type Patch = Record<string, unknown>;
type Bridge = Pick<EngineBridge, 'call' | 'onEvent'>
  & Partial<Pick<EngineBridge, 'openLutFolder' | 'downloadModel' | 'cancelModelDownload' | 'importModel' | 'openModelLicence' | 'chooseTextFile' | 'saveTextFile' | 'voice'>>;

/**
 * What the window has changed and not saved: edits of the project's `color`, Display HDR On Viewers If Available (null: not
 * changed), the defaults of camera raw by source, each whole (null: none), whether sidecars are written and whether ProRes RAW is
 * read (null: not changed).
 */
interface Draft { color: Patch; hdr: boolean | null; raw: Record<string, CameraRaw | null>; sidecars: boolean | null; proresRaw: boolean | null }
const UNCHANGED: Draft = { color: {}, hdr: null, raw: {}, sidecars: null, proresRaw: null };

/** The defaults of camera raw of the project, with what the draft changed of them. */
function draftedDefaults(project: Project | null, raw: Draft['raw']): Record<string, CameraRaw> {
  const defaults: Record<string, CameraRaw> = { ...(project?.raw ?? {}) };
  for (const [source, settings] of Object.entries(raw)) {
    if (settings === null) delete defaults[source];
    else defaults[source] = settings;
  }
  return defaults;
}

/**
 * The Project Settings window (Reference Manual 20, pp. 19–20, 138–139): its panels in a sidebar at
 * the left, of which the studio has Color Management (pp. 149–153, 224–252) and the Color group of
 * General Options (p. 156). It opens from the gear at the lower right of every page.
 *
 * As in Resolve, a change is made when Save is clicked (p. 139): until then the window edits a
 * draft, shown over the project as it is now (`drafted`). Save sends what differs from the project
 * then as one `set_color_settings`, one transaction that one undo takes back, and closes the
 * window; Alt+click Save keeps it open, as Option-click does in Resolve. Cancel, the cross and
 * Escape close it and forget the draft. What the engine refuses is said at the top, and the window
 * stays open with the draft. The manual does not say what an open window does when the project
 * changes elsewhere (another client, an undo): the settings not edited here show the new values,
 * the edits stay, and a line says so.
 *
 * Display HDR On Viewers If Available is a setting of this window in Resolve (p. 244) and waits for
 * Save like the others; here it is kept on this computer (`viewerDisplay.ts`), and set when Save is
 * clicked and the rest was accepted.
 *
 * The Camera Raw panel (p. 166, `CameraRawSettings`) edits the defaults that the project sets for each
 * source of camera raw, sent with Save in the same transaction as `set_raw_default`, and whether the
 * engine writes sidecars, a preference of this computer like the one above (`rawSidecars.ts`); it
 * lists the plugins installed, with Rescan.
 *
 * The AI models panel (`AiModels`) is this computer's, as the Render Cache panel's settings of the computer are: it acts at once.
 * The window opens on Color Management unless it is asked to open on another panel (`initialPanel`): the Photo page opens it on
 * the AI models where a model that it needs is missing.
 *
 * The panels of the AI features of video, Master Settings and Subtitles and Transcription (spec of the video AI round, §17.1), are
 * their own: they are given the session and the revision of the copy, send their changes themselves, and say a problem at the top.
 */
export function ProjectSettings({ bridge, project, onClose, initialPanel, initialModel, session = 0, revision = 0 }: {
  bridge: Bridge;
  project: Project | null;
  onClose: () => void;
  /** The panel that the window opens on: Color Management where none is named. */
  initialPanel?: Panel;
  /** The model that the AI models panel is shown at, where a job that failed without it opened the window. */
  initialModel?: string;
  /** The session of the engine and the revision of the copy, which the panels of the AI features send their changes in. */
  session?: number;
  revision?: number;
}) {
  const words = useWords();
  const shell = useShellWords();
  const labels = words.label.studio.settings;
  const said = words.hint.studio;
  const [panel, setPanel] = useState<Panel>(initialPanel ?? 'color');
  const [problem, setProblem] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft>(UNCHANGED);
  const [elsewhere, setElsewhere] = useState(false);
  const saving = useRef(false);
  const viewer = useViewerHdr(bridge);
  const rawSidecars = useRawSidecars(bridge);
  const rawProRes = useRawProRes(bridge);
  const { refresh: refreshRaw } = useContext(RawStatusContext);
  const current = project === null ? null : keptColor(project);
  const settings = current === null ? null : drafted(current, draft.color);
  const hdr = draft.hdr ?? viewer.hdr;

  // The project changed while there are edits not saved, and not by Save: what was not edited shows the new values.
  const color = project?.color;
  const seen = useRef(color);
  useEffect(() => {
    if (seen.current === color) return;
    seen.current = color;
    if (!saving.current && Object.keys(draft.color).length > 0) setElsewhere(true);
  }, [color, draft.color]);

  const edit = (patch: Patch) => setDraft(was => ({ ...was, color: withEdit(was.color, patch) }));
  const setHdr = (on: boolean) => setDraft(was => ({ ...was, hdr: on }));
  const setRawDefault = (source: string, raw: CameraRaw | null) => setDraft(was => ({ ...was, raw: { ...was.raw, [source]: raw } }));
  const setSidecars = (on: boolean) => setDraft(was => ({ ...was, sidecars: on }));
  const setProResRaw = (on: boolean) => setDraft(was => ({ ...was, proresRaw: on }));

  const save = async (keepOpen: boolean) => {
    if (current === null) return;
    if (saving.current) { setProblem(said.edit.pending); return; }
    const patch = draftChanges(current, draft.color);
    saving.current = true;
    setProblem(null);
    try {
      // The colour and the defaults of camera raw, in one transaction that one undo takes back.
      const ops: Op[] = [
        ...(patch === null ? [] : [{ op: 'set_color_settings' as const, settings: patch }]),
        ...Object.entries(draft.raw).map(([source, raw]): Op => ({ op: 'set_raw_default', source, raw })),
      ];
      if (ops.length > 0) await callEngine(bridge, 'transaction.apply', { ops });
    } catch (error) {
      setProblem(refusalText(error, said));
      return;
    } finally {
      saving.current = false;
    }
    if (draft.hdr !== null && draft.hdr !== viewer.hdr) viewer.set(draft.hdr);
    if (draft.sidecars !== null && draft.sidecars !== rawSidecars.on) rawSidecars.set(draft.sidecars);
    // Media of ProRes RAW is marked as it can be read now, once the engine has the switch.
    if (draft.proresRaw !== null && draft.proresRaw !== rawProRes.on) void rawProRes.set(draft.proresRaw).then(refreshRaw);
    setDraft(UNCHANGED);
    setElsewhere(false);
    if (!keepOpen) onClose();
  };

  const openFolder = async (folder: string) => {
    let opened = false;
    try {
      opened = await bridge.openLutFolder!(folder);
    } catch {
      opened = false;
    }
    if (!opened) setProblem(said.settings.folderFailed);
  };

  // What Save does, with the key that keeps the window open as the system writes it: Alt, or ⌥ on a Mac, whose Option key is Alt.
  const applied = said.settings.applied(shortcutOf('Alt'));
  const immediate = panel === 'master' || panel === 'cache' || panel === 'ai' || panel === 'subtitles';
  const closeOnly = immediate && draft === UNCHANGED;
  return <Sheet title={labels.title} wide onClose={onClose} foot={<>
    {problem && <p className="project-settings-problem" role="alert" data-test="settings-problem">{problem}</p>}
    <button type="button" className="btn" onClick={onClose} data-first data-test="settings-cancel">{closeOnly ? words.label.close : words.label.cancel}</button>
    {!closeOnly && <button type="button" className="btn btn-main" disabled={settings === null} title={applied}
      onClick={(event: ReactMouseEvent) => void save(event.altKey)} data-test="settings-save">{labels.save}</button>}
  </>}>
    <div className="project-settings" data-test="project-settings" onKeyDown={event => {
      if (!immediate || !session || event.nativeEvent.isComposing || event.defaultPrevented ||
          !(event.ctrlKey || event.metaKey) || event.altKey || event.key.toLowerCase() !== 'z' ||
          (event.target as Element).closest('textarea, input:not([type=checkbox]):not([type=range]), [contenteditable=true]')) return;
      event.preventDefault();
      event.stopPropagation();
      void callEngine(bridge, event.shiftKey ? 'history.redo' : 'history.undo', undefined, { expectedSession: session })
        .catch(error => setProblem(words.hint.requestFailed + ' ' + String(error)));
    }}>
      <nav className="project-settings-panels" aria-label={labels.panels}>
        {SETTINGS_PANELS.map(each => <button key={each} type="button" aria-pressed={panel === each} onClick={() => { setProblem(null); setPanel(each); }}
          data-test={`settings-panel-${each}`}>
          {each === 'master' ? shell.labels['Master Settings'] : each === 'color' ? labels.colorManagement : each === 'general' ? labels.generalOptions
            : each === 'raw' ? words.label.studio.cameraRaw.title : each === 'cache' ? words.label.studio.cache['Render Cache']
              : each === 'subtitles' ? shell.labels['Subtitles and Transcription'] : words.label.studio.photoAi['AI models']}
        </button>)}
      </nav>
      <div className="project-settings-panel">
        {immediate && <p className="caption" role="note">{words.label.studio.immediatePanel}</p>}
        {elsewhere && <p className="caption" role="status" data-test="settings-elsewhere">{said.settings.changedElsewhere}</p>}
        {panel === 'cache' ? <CachePanel bridge={bridge} project={project} />
          : panel === 'ai' ? <AiModels bridge={bridge} shown={initialModel} />
          : settings === null || project === null ? <p className="caption">{said.settings.noProject}</p>
          : panel === 'master' ? <MasterPanel bridge={bridge} session={session} revision={revision} project={project} onProblem={setProblem} />
          : panel === 'subtitles' ? <SubtitlesPanel bridge={bridge} session={session} revision={revision} project={project} onProblem={setProblem} />
          : panel === 'raw'
          ? <CameraRawSettings bridge={bridge} defaults={draftedDefaults(project, draft.raw)} onDefault={setRawDefault}
            sidecars={draft.sidecars ?? rawSidecars.on} onSidecars={setSidecars}
            proresRaw={draft.proresRaw ?? rawProRes.on} onProResRaw={setProResRaw} />
          : panel === 'color'
          ? <ColorManagement bridge={bridge} settings={settings} send={edit} hdr={hdr} setHdr={setHdr}
            openFolder={bridge.openLutFolder ? (folder => void openFolder(folder)) : null} />
          : <section aria-label={labels.color}>
            <h3 className="overline">{labels.color}</h3>
            <Check label={labels.sCurve} checked={settings.s_curve_contrast} onChange={on => edit({ s_curve_contrast: on })} test="s_curve_contrast" />
          </section>}
        {/* The panels of the AI features, the render cache and the AI models act at once, as they send their changes themselves:
            Save is not what applies them. */}
        {panel !== 'master' && panel !== 'subtitles' && panel !== 'cache' && panel !== 'ai'
          && <p className="caption" data-test="settings-applied">{applied}</p>}
      </div>
    </div>
  </Sheet>;
}

/** A row of the panel: its name, and what sets it. */
function Row({ label, hint, htmlFor, children, test }: { label: string; hint?: string; htmlFor?: string; children: ReactNode; test: string }) {
  return <div className="project-setting" title={hint} data-test={`setting-${test}`}>
    {htmlFor ? <label className="setting-name" htmlFor={htmlFor}>{label}</label> : <span className="setting-name">{label}</span>}
    <div className="project-setting-value">{children}</div>
  </div>;
}

function Check({ label, checked, onChange, test, notYet }: {
  label: string; checked: boolean; onChange: (on: boolean) => void; test: string;
  /** Said where the setting is kept but changes nothing yet: it is shown, greyed, and cannot be changed. */
  notYet?: string;
}) {
  return <label className="project-setting project-check" data-test={`setting-${test}`} data-not-yet={notYet ? '' : undefined} title={notYet}>
    <input type="checkbox" checked={checked} disabled={notYet !== undefined} onChange={event => onChange(event.target.checked)} data-test={`color-${test}`} />
    <span>{label}</span>
    {notYet && <span className="caption project-not-yet" data-test={`not-yet-${test}`}>{notYet}</span>}
  </label>;
}

function Choice<T extends string>({ id, label, value, options, onChange, test, aria, disabled }: {
  id: string; label?: string; value: T; options: readonly { value: T; label: string }[]; onChange: (value: T) => void; test: string; aria?: string;
  disabled?: boolean;
}) {
  return <select id={id} className="field" aria-label={aria ?? label} value={value} disabled={disabled}
    onChange={(event) => { if (event.target.value !== value) onChange(event.target.value as T); }} data-test={`color-${test}`}>
    {options.map(each => <option key={each.value} value={each.value}>{each.label}</option>)}
  </select>;
}

/** A number of nits, sent when it is left or Enter is pressed, held to 1 to 10,000 as the field says; Escape puts it back. */
function Nits({ id, label, value, onCommit, test }: { id: string; label: string; value: number; onCommit: (value: number) => void; test: string }) {
  const [typed, setTyped] = useState<string | null>(null);
  const commit = () => {
    if (typed === null) return;
    const number = Math.min(10000, Math.max(1, Number(typed)));
    setTyped(null);
    if (typed.trim() !== '' && Number.isFinite(number) && number !== value) onCommit(number);
  };
  return <input id={id} className="field project-nits" type="number" aria-label={label} title="1–10000" aria-invalid={typed !== null && !(Number(typed) >= 1 && Number(typed) <= 10000)} value={typed ?? String(value)} min={1} max={10000}
    onChange={event => setTyped(event.target.value)} onBlur={commit}
    onKeyDown={(event) => {
      if (event.nativeEvent.isComposing || event.keyCode === 229) return;
      if (event.key === 'Enter') { event.preventDefault(); commit(); }
      else if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); setTyped(null); }
    }} data-test={`color-${test}`} />;
}

/**
 * A space of the catalogue, by one menu, or by a gamut and a gamma where Use Separate Color Space
 * and Gamma is on (p. 234): a gamut chosen keeps the gamma where it has that one.
 */
function SpacePicker({ id, label, gammaLabel, value, bypass, split, onChange, test }: {
  id: string; label: string; gammaLabel: string; value: string; bypass: boolean; split: boolean; onChange: (space: string) => void; test: string;
}) {
  const labels = useWords().label.studio.settings;
  const bypassed = value === BYPASS;
  if (!split) {
    const options = [...(bypass ? [{ value: BYPASS, label: labels.bypass }] : []), ...SPACES.map(space => ({ value: space, label: space }))];
    return <Choice id={id} label={label} value={value} options={options} onChange={onChange} test={test} />;
  }
  const { gamut, gamma } = bypassed ? { gamut: BYPASS, gamma: '' } : splitSpace(value);
  const gamuts = [...(bypass ? [{ value: BYPASS, label: labels.bypass }] : []), ...SPLIT_GAMUTS.map(each => ({ value: each, label: each }))];
  return <>
    <Choice id={id} label={label} value={gamut} options={gamuts} onChange={next => onChange(next === BYPASS ? BYPASS : withGamut(value, next))} test={test} />
    <select className="field" aria-label={gammaLabel} value={gamma} disabled={bypassed} data-test={`color-${test}-gamma`}
      onChange={(event) => { const next = joinSpace(gamut, event.target.value); if (next !== null && next !== value) onChange(next); }}>
      {bypassed ? <option value="">{labels.bypass}</option> : gammasOf(gamut).map(each => <option key={each} value={each}>{each}</option>)}
    </select>
  </>;
}

/**
 * The two menus of a stage of LUTs, its 1D and its 3D (pp. 151–152): no LUT, or one of the library
 * of that kind, by the name a node gives it. One that the engine could not parse is shown, and
 * cannot be chosen.
 */
function LutPairPicker({ field, label, value, library, send }: {
  field: 'input_lut' | 'output_lut' | 'viewer_lut'; label: string; value: LutPair; library: LutLibrary | null; send: (patch: Patch) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.settings;
  const broken = words.label.studio.colorPage.lutPanel.broken;
  const named = library === null ? [] : namedLuts(library).sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }));
  const menu = (kind: '1d' | '3d') => {
    const chosen = value[kind];
    const luts = named.filter(lut => lutDimension(lut) === kind);
    const options = [{ value: '', label: labels.noLut, disabled: false }, ...luts.map(lut => ({
      value: lut.name, label: `${lut.name.replace(/\.cube$/i, '')}${lutBroken(lut) ? ` (${broken})` : ''}`, disabled: lutBroken(lut),
    }))];
    if (chosen !== null && library === null) options.push({ value: chosen, label: chosen, disabled: false });
    else if (chosen !== null && !luts.some(lut => lut.name === chosen)) options.push({ value: chosen, label: `${chosen} (${labels.missing})`, disabled: false });
    return <select id={`${field}-${kind}`} className="field" aria-label={`${label}: ${kind === '1d' ? labels.lut1d : labels.lut3d}`} value={chosen ?? ''}
      onChange={(event) => { const name = event.target.value; if (name !== (chosen ?? '')) send({ [field]: { [kind]: name === '' ? null : name } }); }}
      data-test={`color-${field}-${kind}`}>
      {options.map(each => <option key={each.value} value={each.value} disabled={each.disabled}>{each.label}</option>)}
    </select>;
  };
  return <Row label={label} test={field}>{menu('1d')}{menu('3d')}</Row>;
}

/**
 * The Color Management panel (the interaction reference, §7.1, §5.3): Color Space & Transforms,
 * each setting shown where it applies (`colorFieldsShown`), and the Lookup Tables. Display HDR On
 * Viewers If Available is among them, as in Resolve, but is a preference of this computer. What it
 * sets goes to the draft of the window (`send`, `setHdr`), which Save applies.
 */
function ColorManagement({ bridge, settings, send, hdr, setHdr, openFolder }: {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>; settings: ColorSettings; send: (patch: Patch) => void;
  /** Display HDR On Viewers If Available, as the draft has it. */
  hdr: boolean; setHdr: (on: boolean) => void;
  /** Open LUT Folder (p. 3409), where the shell can open a folder. */
  openFolder: ((folder: string) => void) | null;
}) {
  const words = useWords();
  const labels = words.label.studio.settings;
  const said = words.hint.studio.settings;
  const { library, refresh, loading, error: libraryError } = useLutLibrary(bridge);
  const viewer = useViewerHdr(bridge);
  const shown = new Set<ColorField>(colorFieldsShown(settings));
  const split = separateGamma(settings);
  const set = (patch: Patch) => send(patch);
  const regrade = <p className="caption project-setting-hint">{said.regrade}</p>;
  const rolloff = (field: 'input_sat_rolloff' | 'output_sat_rolloff') => {
    const value: SatRolloff = settings[field];
    return <>
      <Row hint={words.label.studio.rolloffHint} label={labels.rolloffStart} htmlFor={`${field}-start`} test={`${field}-start`}>
        <Nits id={`${field}-start`} label={labels.rolloffStart} value={value.start} onCommit={start => set({ [field]: { start } })} test={`${field}-start`} />
        <span className="caption">{labels.nits}</span>
      </Row>
      <Row label={labels.rolloffLimit} htmlFor={`${field}-limit`} test={`${field}-limit`}>
        <Nits id={`${field}-limit`} label={labels.rolloffLimit} value={value.limit} onCommit={limit => set({ [field]: { limit } })} test={`${field}-limit`} />
        <span className="caption">{labels.nits}</span>
      </Row>
    </>;
  };
  const drt = (field: 'input_drt' | 'output_drt', label: string) => <Row hint={words.label.studio.drtHint} label={label} htmlFor={field} test={field}>
    <Choice id={field} label={label} value={settings[field]} test={field} onChange={value => set({ [field]: value })}
      options={DRTS.map(each => ({ value: each, label: each === 'davinci' ? DAVINCI : labels.drts[each] }))} />
  </Row>;

  return <div className="project-color" data-test="color-management">
    <section aria-label={labels.spaces}>
      <h3 className="overline">{labels.spaces}</h3>
      <Row label={labels.science} htmlFor="science" test="science">
        <Choice id="science" label={labels.science} value={settings.science} test="science" onChange={science => set({ science })}
          options={SCIENCES.map(each => ({ value: each, label: SCIENCE_NAMES[each] }))} />
        <p className="caption project-setting-hint">{words.label.studio.scienceHint}</p>
      </Row>
      {shown.has('automatic') && <Check label={labels.automatic} checked={settings.automatic} onChange={automatic => set({ automatic })} test="automatic" />}
      {shown.has('processing_mode') && <Row label={labels.processingMode} htmlFor="processing_mode" test="processing_mode">
        <Choice id="processing_mode" label={labels.processingMode} value={settings.processing_mode} test="processing_mode" onChange={mode => set(processingPatch(mode))}
          options={(['sdr', 'hdr'] as const).map(each => ({ value: each, label: PROCESSING_NAMES[each] }))} />
      </Row>}
      {shown.has('preset') && <Row label={labels.preset} htmlFor="preset" test="preset">
        <Choice id="preset" label={labels.preset} value={settings.preset} test="preset" onChange={preset => set(presetPatch(preset))}
          options={PRESETS.map(each => ({ value: each, label: each === 'custom' ? labels.custom : PRESET_NAMES[each] }))} />
        {regrade}
      </Row>}
      {shown.has('output') && <Row label={labels.output} htmlFor="output" test="output">
        <SpacePicker id="output" label={labels.output} gammaLabel={labels.outputGamma} value={settings.output} bypass split={split} test="output"
          onChange={output => set({ output })} />
      </Row>}
      {shown.has('separate_gamma') && <Check label={labels.separateGamma} checked={settings.separate_gamma} onChange={on => set({ separate_gamma: on })} test="separate_gamma" />}
      {shown.has('input') && <Row label={labels.input} htmlFor="input" test="input">
        <SpacePicker id="input" label={labels.input} gammaLabel={labels.inputGamma} value={settings.input} bypass split={split} test="input"
          onChange={input => set({ input })} />
      </Row>}
      {shown.has('timeline') && <Row label={labels.timeline} htmlFor="timeline" test="timeline">
        <SpacePicker id="timeline" label={labels.timeline} gammaLabel={labels.timelineGamma} value={settings.timeline} bypass={false} split={split} test="timeline"
          onChange={timeline => set({ timeline })} />
        {regrade}
      </Row>}
      {shown.has('working_luminance') && <Row label={labels.workingLuminance} htmlFor="working_luminance" test="working_luminance">
        <Choice id="working_luminance" label={labels.workingLuminance} value={settings.working_luminance} test="working_luminance"
          onChange={value => set({ working_luminance: value })}
          options={LUMINANCES.map(each => ({ value: each, label: each === 'custom' ? labels.custom : LUMINANCE_NAMES[each] }))} />
        {shown.has('custom_luminance') && <>
          <Nits id="custom_luminance" label={`${labels.workingLuminance} (${labels.nits})`} value={settings.custom_luminance}
            onCommit={value => set({ custom_luminance: value })} test="custom_luminance" />
          <span className="caption">{labels.nits}</span>
        </>}
      </Row>}
      {shown.has('hdr_203_nits') && <Check label={labels.hdr203} checked={settings.hdr_203_nits} onChange={on => set({ hdr_203_nits: on })} test="hdr_203_nits" />}
      {shown.has('limit_gamut') && <Row label={labels.limitGamut} htmlFor="limit_gamut" test="limit_gamut">
        <Choice id="limit_gamut" label={labels.limitGamut} value={settings.limit_gamut ?? ''} test="limit_gamut"
          onChange={value => set({ limit_gamut: value === '' ? null : value })}
          options={[{ value: '', label: labels.none }, ...GAMUTS.map(each => ({ value: each, label: GAMUT_NAMES[each] }))]} />
      </Row>}
      {shown.has('input_drt') && drt('input_drt', labels.inputDrt)}
      {shown.has('input_sat_rolloff') && rolloff('input_sat_rolloff')}
      {shown.has('output_drt') && drt('output_drt', labels.outputDrt)}
      {shown.has('output_sat_rolloff') && rolloff('output_sat_rolloff')}
      {shown.has('inverse_drt') && <Check label={labels.inverseDrt} checked={settings.inverse_drt} onChange={on => set({ inverse_drt: on })} test="inverse_drt" />}
      {shown.has('white_point_adaptation') && <Check label={labels.whitePoint} checked={settings.white_point_adaptation}
        onChange={on => set({ white_point_adaptation: on })} test="white_point_adaptation" />}
      {/* Kept with the project as Resolve has them, but not done by the engine yet: shown greyed, and said so (wave E). */}
      {shown.has('color_space_aware_tools') && <Check label={labels.aware} checked={settings.color_space_aware_tools}
        onChange={on => set({ color_space_aware_tools: on })} test="color_space_aware_tools" notYet={said.notYet} />}
      {shown.has('resize_in') && <Row label={labels.resizeIn} htmlFor="resize_in" test="resize_in">
        <Choice id="resize_in" label={labels.resizeIn} value={settings.resize_in} test="resize_in" onChange={value => set({ resize_in: value })}
          options={RESIZES.map(each => ({ value: each, label: each === 'log' ? LOG : labels.resizes[each] }))} disabled />
        <span className="caption project-not-yet" data-test="not-yet-resize_in">{said.notYet}</span>
      </Row>}
      {shown.has('graphics_white') && <Row label={labels.graphicsWhite} htmlFor="graphics_white" test="graphics_white">
        <Nits id="graphics_white" label={labels.graphicsWhite} value={settings.graphics_white} onCommit={value => set({ graphics_white: value })} test="graphics_white" />
        <span className="caption">{labels.nits}</span>
      </Row>}
      {shown.has('aces_version') && <Row label={labels.acesVersion} htmlFor="aces_version" test="aces_version">
        <Choice id="aces_version" label={labels.acesVersion} value={settings.aces_version} test="aces_version"
          onChange={version => set(acesVersionPatch(version, settings.odt))} options={ACES_VERSIONS.map(each => ({ value: each, label: `ACES ${each}` }))} />
      </Row>}
      {shown.has('idt') && <Row label={labels.idt} htmlFor="idt" test="idt">
        <Choice id="idt" label={labels.idt} value={settings.idt} test="idt" onChange={idt => set({ idt })} options={SPACES.map(each => ({ value: each, label: each }))} />
      </Row>}
      {shown.has('odt') && <Row label={labels.odt} htmlFor="odt" test="odt">
        <Choice id="odt" label={labels.odt} value={settings.odt} test="odt" onChange={odt => set({ odt })}
          options={ODTS[settings.aces_version].map(each => ({ value: each, label: each }))} />
      </Row>}
      {shown.has('gamut_compress') && <Check label={labels.gamutCompress} checked={settings.gamut_compress} onChange={on => set({ gamut_compress: on })} test="gamut_compress" />}
      {shown.has('node_luts_in') && <Row label={labels.nodeLuts} htmlFor="node_luts_in" test="node_luts_in">
        <Choice id="node_luts_in" label={labels.nodeLuts} value={settings.node_luts_in} test="node_luts_in" onChange={value => set({ node_luts_in: value })}
          options={(['timeline', 'ap0_linear'] as const).map(each => ({ value: each, label: NODE_LUT_NAMES[each] }))} disabled />
        <span className="caption project-not-yet" data-test="not-yet-node_luts_in">{said.notYet}</span>
      </Row>}
      <Check label={labels.displayHdr} checked={hdr} onChange={setHdr} test="display_hdr" />
      <p className="caption project-setting-hint">{onMac() ? said.displayHdrMac : said.displayHdr}{hdr && hdrOffEverywhere(viewer.shows) ? ` ${onMac() ? said.hdrOffMac : said.hdrOff}` : ''}</p>
    </section>
    <section aria-label={labels.lookupTables}>
      <h3 className="overline">{labels.lookupTables}</h3>
      {libraryError && <p role="alert" className="project-settings-problem">{libraryError}</p>}
      <LutPairPicker field="input_lut" label={labels.inputLut} value={settings.input_lut} library={library} send={send} />
      <LutPairPicker field="output_lut" label={labels.outputLut} value={settings.output_lut} library={library} send={send} />
      <LutPairPicker field="viewer_lut" label={labels.viewerLut} value={settings.viewer_lut} library={library} send={send} />
      <Row label={labels.interpolation} htmlFor="lut_interpolation" test="lut_interpolation">
        <Choice id="lut_interpolation" label={labels.interpolation} value={settings.lut_interpolation} test="lut_interpolation"
          onChange={value => set({ lut_interpolation: value })}
          options={[{ value: 'trilinear', label: labels.trilinear }, { value: 'tetrahedral', label: labels.tetrahedral }]} />
      </Row>
      <div className="project-setting">
        <button type="button" className="btn btn-quiet" onClick={refresh} disabled={loading} data-test="update-lists">
          <RotateCw size={13} aria-hidden="true" />{labels.updateLists}</button>
      </div>
      {library !== null && library.roots.length > 0 && <div className="caption project-lut-folders" data-test="lut-roots">
        <p>{said.lutFolders}</p>
        <ol>{library.roots.map(root => <li key={root.path} data-exists={root.exists} data-test="lut-root">
          <span lang="en">{root.path}</span>
          {openFolder && <button type="button" className="btn btn-quiet" disabled={!root.exists} title={root.exists ? root.path : said.folderAbsent}
            onClick={() => openFolder(root.path)} data-test="open-lut-folder"><FolderOpen size={13} aria-hidden="true" />{labels.openLutFolder}</button>}
        </li>)}</ol>
      </div>}
    </section>
  </div>;
}

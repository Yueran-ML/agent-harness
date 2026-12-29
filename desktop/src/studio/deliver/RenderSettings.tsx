import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import type { AudioStandard, Timeline } from '../engine';
import type { DeliverFolder, RenderJob, RenderPreset, RenderPresetGroup, RenderPresetWarning, UnusableRenderPreset } from '../render/queue';
import { RENDER_PRESET_GROUPS } from '../render/queue';
import { Line, Row, Tick, useDeliverText } from './fields';
import { CLIP_PATTERN_VARIABLES, fileVariablesOf, rendersClips, type DeliverForm, type FormProblem } from './form';
import type { NamePreview } from './useNamePreview';
import { AdvancedPanel, AudioPanel, BurnPanel, HdrPanel, SubtitlePanel, VideoPanel } from './panels';

const GROUP_WORDS = {
  bilibili: 'Bilibili presets', douyin: 'Douyin and TikTok presets', youtube: 'YouTube presets', master: 'Masters', audio: 'Audio only', user: 'My presets',
} as const satisfies Record<RenderPresetGroup, string>;
const PROBLEM_WORDS = {
  file: 'Name the file, without a folder',
  braces: 'A brace in the name is not of a variable',
  variable: 'The name holds a variable that the queue does not fill',
  clip_variables: 'Write the variables of each clip in the file name or in the clip file names, not in both',
  watermark: 'Choose the picture of the watermark',
  timecode: 'The start timecode is not a timecode at the frame rate of the video',
  channels: 'This audio codec has two channels at the most: render one bus, or one track per channel',
  light: 'Give the light as whole nits: MaxFALL no more than MaxCLL',
  targets: 'Give one or two displays of more than 100 and no more than 10000 nits',
  no_subtitle_way: 'Choose how the subtitle tracks are written',
} as const satisfies Record<FormProblem, string>;
const TABS = ['video', 'audio', 'file', 'burn', 'hdr', 'advanced'] as const;
type Tab = (typeof TABS)[number];
const TAB_WORDS = { video: 'Video', audio: 'Audio', file: 'Subtitles', burn: 'Burn-in', hdr: 'HDR settings', advanced: 'Advanced' } as const;

/** What the preset row does to the library of presets; each answers what the engine said where it refused, or null. */
export interface PresetActions {
  /** Keep the form as a new preset of the user's, or with `preset` as that one, replaced. */
  save: (name: string, quickExport: boolean, preset?: string) => Promise<string | null>;
  rename: (preset: string, name: string) => Promise<string | null>;
  remove: (preset: string) => Promise<string | null>;
  importFile: () => Promise<string | null>;
  exportFile: (presets: string[]) => Promise<string | null>;
}

/**
 * The row of presets, as the one at the top of DaVinci Resolve's Render Settings (Reference Manual 20, pp. 4034–4044): the
 * presets of the studio in their groups and the user's, of which one is chosen and fills the form; and what is done with the
 * library: the form saved as a new preset, the user's preset chosen updated, renamed and deleted (asked first), a file of
 * presets imported, and the preset chosen exported. Several presets are checked to add a job of each at once.
 */
function PresetRow({ presets, unusable, chosen, onChoose, actions, several, onSeveral, busy }: {
  presets: readonly RenderPreset[]; unusable: readonly UnusableRenderPreset[]; chosen: string | null; onChoose: (preset: string | null) => void; actions: PresetActions;
  /** The presets checked to add a job of each; null while that list is put away. */
  several: readonly string[] | null; onSeveral: (presets: string[] | null) => void; busy: boolean;
}) {
  const t = useDeliverText();
  const words = useWords();
  const current = presets.find(preset => preset.id === chosen) ?? null;
  const localized = (preset: RenderPreset) => {
    if (!preset.builtin || t('ProRes Master') === 'ProRes Master') return preset;
    const key = preset.id.slice('builtin:'.length);
    switch (key) {
      case 'prores_master': return { ...preset, name: t('ProRes Master'), note: t('ProRes master settings') };
      case 'h264_master': return { ...preset, name: t('H.264 Master'), note: t('H.264 master settings') };
      case 'h265_master': return { ...preset, name: t('H.265 Master'), note: t('H.265 master settings') };
      case 'audio_only': return { ...preset, name: t('Audio Only'), note: t('WAV master settings') };
      case 'douyin_vertical': return { ...preset, name: t('Douyin / TikTok Vertical'), note: t('Portrait upload settings') };
      default:
        if (key.startsWith('youtube_')) return { ...preset, note: t(key.endsWith('_av1') ? 'YouTube AV1 upload settings' : 'YouTube upload settings') };
        if (key.startsWith('bilibili_')) return { ...preset, note: t('Bilibili upload settings') };
        return preset;
    }
  };
  const own = current !== null && !current.builtin;
  const [naming, setNaming] = useState<'save' | 'rename' | null>(null);
  const [name, setName] = useState('');
  const [quick, setQuick] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => { if (naming !== null) field.current?.focus(); }, [naming]);
  useEffect(() => { setRemoving(false); setNaming(null); }, [chosen]);
  const done = (failed: string | null) => { setProblem(failed); if (failed === null) { setNaming(null); setRemoving(false); } };
  const submit = async () => {
    const named = name.trim();
    if (named === '') return;
    done(naming === 'rename' && current !== null ? await actions.rename(current.id, named) : await actions.save(named, quick));
  };
  const key = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === 'Enter') { event.preventDefault(); void submit(); }
    else if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); setNaming(null); }
  };
  return <div className="deliver-block" data-test="deliver-presets">
    <Row label={t('Preset')} htmlFor="deliver-preset">
      <select id="deliver-preset" className="field" value={current?.id ?? ''} disabled={busy} onChange={event => onChoose(event.target.value === '' ? null : event.target.value)} data-test="deliver-preset">
        <option value="">{t('Custom')}</option>
        {RENDER_PRESET_GROUPS.map((group) => {
          const of = presets.filter(preset => preset.group === group);
          return of.length === 0 ? null : <optgroup key={group} label={t(GROUP_WORDS[group])}>
            {of.map(preset => <option key={preset.id} value={preset.id}>{localized(preset).name}</option>)}
          </optgroup>;
        })}
      </select>
    </Row>
    {current?.note && <p className="caption deliver-note" data-test="deliver-preset-note">{localized(current).note}</p>}
    {current !== null && current.builtin && current.official === false && <p className="caption deliver-note">{t('Its numbers are not published by the platform: they are what the studio recommends')}</p>}
    <div className="deliver-actions" role="group" aria-label={t('Presets')}>
      <button type="button" className="btn btn-quiet" onClick={() => { setName(current !== null && !current.builtin ? `${current.name} 2` : current?.name ?? ''); setQuick(false); setNaming('save'); setProblem(null); }}
        data-test="deliver-preset-save">{t('Save as new preset')}</button>
      {own && <>
        <button type="button" className="btn btn-quiet" onClick={() => void actions.save(current.name, current.quick_export, current.id).then(done)} data-test="deliver-preset-update">{t('Update preset')}</button>
        <button type="button" className="btn btn-quiet" onClick={() => { setName(current.name); setNaming('rename'); setProblem(null); }} data-test="deliver-preset-rename">{t('Rename preset')}</button>
        {removing
          ? <>
            <button type="button" className="btn btn-quiet deliver-danger" onClick={() => void actions.remove(current.id).then(done)} data-test="deliver-preset-remove-yes">{t('Delete it for good')}</button>
            <button type="button" className="btn btn-quiet" onClick={() => setRemoving(false)}>{words.label.cancel}</button>
          </>
          : <button type="button" className="btn btn-quiet" onClick={() => setRemoving(true)} data-test="deliver-preset-remove">{t('Delete preset')}</button>}
      </>}
      <button type="button" className="btn btn-quiet" onClick={() => void actions.importFile().then(setProblem)} data-test="deliver-preset-import">{t('Import presets')}</button>
      {current !== null && <button type="button" className="btn btn-quiet" onClick={() => void actions.exportFile([current.id]).then(setProblem)} data-test="deliver-preset-export">{t('Export preset')}</button>}
    </div>
    {naming !== null && <div className="deliver-naming" data-test="deliver-preset-naming">
      <input ref={field} className="field" aria-label={t('Preset name')} placeholder={t('Preset name')} value={name} maxLength={100} autoComplete="off" spellCheck={false}
        onChange={event => setName(event.target.value)} onKeyDown={key} data-test="deliver-preset-name" />
      {naming === 'save' && <Tick label={t('Offer it in Quick Export')} checked={quick} onChange={setQuick} test="deliver-preset-quick" />}
      <button type="button" className="btn btn-main" disabled={name.trim() === ''} onClick={() => void submit()} data-test="deliver-preset-name-done">{naming === 'save' ? t('Save') : t('Rename')}</button>
      <button type="button" className="btn" onClick={() => setNaming(null)}>{words.label.cancel}</button>
    </div>}
    {problem !== null && <p className="deliver-problem" role="alert" data-test="deliver-preset-problem">{problem}</p>}
    {unusable.length > 0 && <details className="deliver-unusable">
      <summary className="caption">{t('Files of the library that are no presets')}</summary>
      <ul>{unusable.map(each => <li key={each.file} className="caption" title={each.message}>{each.file}</li>)}</ul>
    </details>}
    <Tick label={t('Add several presets at once')} checked={several !== null} onChange={on => onSeveral(on ? (current ? [current.id] : []) : null)} test="deliver-several" />
    {several !== null && <fieldset className="deliver-group deliver-several" data-test="deliver-several-list">
      <legend className="deliver-label">{t('A job is added for each preset checked')}</legend>
      {presets.map(preset => <Tick key={preset.id} label={localized(preset).name} checked={several.includes(preset.id)}
        onChange={on => onSeveral(on ? [...several.filter(each => each !== preset.id), preset.id] : several.filter(each => each !== preset.id))} />)}
    </fieldset>}
  </div>;
}

/**
 * The Render Settings of the Deliver page (DaVinci Resolve's, Reference Manual 20, pp. 4028–4060): the row of presets, the name
 * of the job and of its file with its variables, where it is rendered into (a folder chosen in the dialog of the system: the
 * page names none), one film or each clip as a file of its own, and the panels of the picture, the sound, the subtitles, what
 * is burned in, HDR and the timecode. At its foot, Add to Render Queue; or, while a job of the queue is being changed, Update Job.
 *
 * Under the name of the file is what the engine makes of it (`render.queue.name`, asked by the shell, which alone names the
 * folder): the name with its variables filled, how many files a job of clips writes, a warning where a file of that name is
 * there (beside it, whether the job may replace it) or another job of the queue writes it, and what the engine says where it
 * refuses the name. Until the engine has answered, and where it is not asked, the name is shown as it is written.
 */
export function RenderSettings({
  timeline, form, update, presets, unusable, preset, onPreset, presetActions, warnings, folder, onBrowse, jobName, onJobName, editing, problems, startTimecode,
  pq, platform, standards, standardError = false, busy, several, onSeveral, onChooseWatermark, onAdd, onUpdate, onCancelEdit, named, bridge, frame, session, revision,
}: {
  /** What the engine makes of the name of the file; null where it is not asked. */
  named: NamePreview | null;
  /** For the panel of HDR Vivid: what it asks the engine through, the frame that the playhead of the monitor is at, and the session and the revision of the project. */
  bridge: Pick<EngineBridge, 'call'>; frame: number; session: number; revision: number;
  timeline: Timeline | null;
  form: DeliverForm; update: (make: (old: DeliverForm) => DeliverForm) => void;
  presets: readonly RenderPreset[]; unusable: readonly UnusableRenderPreset[];
  /** The preset that fills the form; null for none (Custom). */
  preset: string | null; onPreset: (preset: string | null) => void; presetActions: PresetActions;
  /** What the engine said of the preset applied to this timeline: its picture is cropped, or enlarged. */
  warnings: readonly RenderPresetWarning[];
  /** The folder that the jobs render into, as the shell named it; null until one is chosen. */
  folder: DeliverFolder | null; onBrowse: () => void;
  /** The name of the job, to read; empty for the name of its timeline. */
  jobName: string; onJobName: (name: string) => void;
  /** The job of the queue that the form was loaded from, and changes; null where a new job is made. */
  editing: RenderJob | null;
  problems: readonly FormProblem[];
  /** The timecode that the timeline starts at, as text, and whether what is typed for the file is none. */
  startTimecode: { placeholder: string; invalid: boolean };
  /** Whether the output of the project is of PQ. */
  pq: boolean;
  /** The system, as Node names it: its encoders are offered. */
  platform: string;
  standards: readonly AudioStandard[];
  standardError?: boolean;
  busy: boolean;
  several: readonly string[] | null; onSeveral: (presets: string[] | null) => void;
  onChooseWatermark: () => void;
  onAdd: () => void; onUpdate: () => void; onCancelEdit: () => void;
}) {
  const t = useDeliverText();
  const words = useWords();
  const [tab, setTab] = useState<Tab>('video');
  const [handleDraft, setHandleDraft] = useState<string | null>(null);
  useEffect(() => setHandleDraft(null), [form.handles, form.mode]);
  const tabs = useRef<HTMLDivElement>(null);
  const set = (change: Partial<DeliverForm>) => update(old => ({ ...old, ...change }));
  const videoTracks = timeline?.tracks.filter(track => track.kind === 'video') ?? [];
  // The tabs of the panels, as a keyboard knows them: one takes the Tab key, the arrows go from one to the other.
  const tabKey = (event: KeyboardEvent) => {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    event.preventDefault(); event.stopPropagation();
    const next = TABS[(TABS.indexOf(tab) + (event.key === 'ArrowRight' ? 1 : TABS.length - 1)) % TABS.length];
    setTab(next);
    tabs.current?.querySelector<HTMLElement>(`[data-tab="${next}"]`)?.focus();
  };
  const panel = { form, update, timeline };
  const clips = rendersClips(form);
  const answer = named?.answer ?? null;
  const blocked = timeline === null || problems.length > 0 || busy || named?.refused != null;
  const sizeWarnings: RenderPresetWarning[] = [];
  if (timeline && form.video && form.size) {
    const size = form.size;
    const x = size.width / timeline.width;
    const y = size.height / timeline.height;
    if (size.scaling === 'fit' && x !== y) sizeWarnings.push({ warning: 'bars', timeline, size, message: '' });
    if (size.scaling === 'fill' && x !== y) sizeWarnings.push({ warning: 'crop', timeline, size, message: '' });
    if ((size.scaling === 'fit' ? Math.min(x, y) : Math.max(x, y)) > 1) sizeWarnings.push({ warning: 'enlarged', timeline, size, message: '' });
  }
  const gib = (bytes: number) => (bytes / 1073741824).toFixed(2) + ' GiB';
  const count = several?.length ?? 0;
  return <section className="deliver-settings" aria-label={t('Render settings')} data-test="deliver-settings">
    <header className="pool-head"><h2 className="overline">{t('Render settings')}</h2></header>
    <div className="deliver-scroll">
      <PresetRow presets={presets} unusable={unusable} chosen={preset} onChoose={onPreset} actions={presetActions} several={several} onSeveral={onSeveral} busy={busy} />
      {(warnings.length ? warnings : sizeWarnings).map(warning => <p key={warning.warning} className="deliver-warning" role="note" data-test={`deliver-warning-${warning.warning}`}>
        {warning.warning === 'crop' ? t('The preset fills another shape than the timeline has: the middle of the picture is kept, and the rest is cropped away')
          : warning.warning === 'bars' ? words.hint.studio.edit.bars_warning : t('The picture of the timeline is made larger than it is')}
        <span className="caption mono"> {warning.timeline.width} × {warning.timeline.height} → {warning.size.width} × {warning.size.height}</span>
      </p>)}
      <div className="deliver-block" data-test="deliver-file">
        <Line label={t('Job name')} value={jobName} placeholder={timeline?.name} longest={200} onChange={onJobName} test="deliver-job-name" />
        <Line label={t('File name')} value={form.file} mono longest={200}
          invalid={named?.refused != null || problems.some(problem => problem === 'file' || problem === 'braces' || problem === 'variable' || problem === 'clip_variables')}
          onChange={file => set({ file })} test="deliver-file-name">
          <select className="field deliver-variable" aria-label={t('Insert a variable')} value="" data-test="deliver-variable"
            onChange={(event) => { if (event.target.value) set({ file: `${form.file}{${event.target.value}}` }); }}>
            <option value="">{t('Insert a variable')}</option>
            {fileVariablesOf(form).map(each => <option key={each} value={each}>{`{${each}}`}</option>)}
          </select>
        </Line>
        <p className="caption deliver-preview" data-test="deliver-preview" data-pending={named?.pending || undefined} aria-live="polite">
          {answer === null
            // As it is written: the engine has not said yet what it makes of it, or is not asked.
            ? <span className="mono" data-test="deliver-preview-pattern">{form.file.trim()}.{form.extension}</span>
            : <>
              <span className="mono" data-test="deliver-preview-name">{clips ? answer.files[0] ?? answer.name ?? '' : answer.name ?? answer.files[0] ?? ''}</span>
              {clips && <span data-test="deliver-preview-count"> · {answer.files.length} {answer.files.length === 1 ? t('file') : t('files')}</span>}
            </>}
        </p>
        {answer && !answer.placed && <p className="caption">{t('Choose a folder to check for existing files')}</p>}
        {!!answer?.missing_fonts?.length && <p className="caption" data-tone="warn" role="status">
          {words.hint.studio.edit.font_fallback} {answer.missing_fonts.join(' · ')}
        </p>}
        {answer?.estimated_bytes !== undefined && <p className="caption">
          {t('Estimated size')} {gib(answer.estimated_bytes)}
          {answer.available_bytes !== undefined && <> · {t('Available space')} {gib(answer.available_bytes)}</>}
        </p>}
        {answer !== null && answer.exists.length > 0 && <p className="deliver-warning" role="note" data-test="deliver-preview-exists">
          {t('A file of this name is there already')}
          <span className="caption mono"> {answer.exists.slice(0, 3).join(', ')}{answer.exists.length > 3 ? ', …' : ''}</span>
          <span className="caption"> · {form.replace ? t('The job replaces it when it renders') : t('The job is not added unless it may replace it')}</span>
        </p>}
        <Tick label={t('Replace a file that is there')} checked={form.replace} onChange={replace => set({ replace })} test="deliver-replace" />
        {answer !== null && answer.duplicate !== null && <p className="deliver-warning" role="note" data-test="deliver-preview-duplicate">
          {t('Another job of the queue writes this file')}
          <span className="caption"> · {named?.duplicateName ?? answer.duplicate}</span>
        </p>}
        <Row label={t('Location')}>
          <span className="deliver-folder mono" title={folder?.path} data-test="deliver-folder">{folder?.path ?? t('Asked for when the job is added')}</span>
          <button type="button" className="btn btn-quiet" onClick={onBrowse} data-test="deliver-browse">{t('Browse')}</button>
        </Row>
      </div>
      <fieldset className="deliver-group" data-test="deliver-mode">
        <legend className="deliver-label">{t('Render')}</legend>
        <label className="deliver-tick"><input type="radio" name="deliver-mode" checked={form.mode === 'single'} onChange={() => set({ mode: 'single' })} data-test="deliver-mode-single" /><span>{t('Single clip')}</span></label>
        <label className="deliver-tick" data-disabled={!form.video || undefined}><input type="radio" name="deliver-mode" checked={form.mode === 'clips'} disabled={!form.video}
          onChange={() => set({ mode: 'clips' })} data-test="deliver-mode-clips" /><span>{t('Individual clips')}</span></label>
        {form.mode === 'clips' && form.video && <>
          <p className="caption">{t('Each clip of the range is a file of its own, whole, without subtitles')}</p>
          {videoTracks.map(track => <Tick key={track.id} label={track.name} checked={form.clipTracks.includes(track.id)}
            onChange={on => set({ clipTracks: on ? videoTracks.filter(each => each.id === track.id || form.clipTracks.includes(each.id)).map(each => each.id) : form.clipTracks.filter(each => each !== track.id) })} />)}
          {form.clipTracks.length === 0 && <p className="caption">{t('With none checked, the clips of the lowest video track are rendered')}</p>}
          <Line label={t('Clip file names')} value={form.clipName} mono longest={200} invalid={problems.includes('clip_variables')} onChange={clipName => set({ clipName })} test="deliver-clip-name">
            <select className="field deliver-variable" aria-label={t('Insert a variable')} value="" data-test="deliver-clip-variable"
              onChange={(event) => { if (event.target.value) set({ clipName: `${form.clipName}{${event.target.value}}` }); }}>
              <option value="">{t('Insert a variable')}</option>
              {CLIP_PATTERN_VARIABLES.map(each => <option key={each} value={each}>{`{${each}}`}</option>)}
            </select>
          </Line>
          <p className="caption">{t('The variables of each clip may be written in the file name instead')}</p>
          <Row label={t('Handles')} htmlFor="deliver-handles">
            <input id="deliver-handles" className="field deliver-number" type="number" min={0} max={1000} value={handleDraft ?? form.handles}
              onChange={event => setHandleDraft(event.target.value)}
              onKeyDown={event => {
                if (event.nativeEvent.isComposing || event.keyCode === 229) return;
                if (event.key === 'Enter') { event.preventDefault(); event.currentTarget.blur(); }
                if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); setHandleDraft(null); }
              }}
              onBlur={() => {
                if (handleDraft?.trim() && Number.isFinite(Number(handleDraft))) set({ handles: Math.max(0, Math.min(1000, Math.round(Number(handleDraft)))) });
                setHandleDraft(null);
              }} data-test="deliver-handles" />
            <span className="caption deliver-unit">{t('frames')}</span>
          </Row>
        </>}
      </fieldset>
      <div ref={tabs} className="inspector-tabs deliver-tabs" role="tablist" aria-label={t('Render settings')} onKeyDown={tabKey}>
        {TABS.map(each => <button key={each} type="button" role="tab" aria-selected={each === tab} tabIndex={each === tab ? 0 : -1} data-tab={each}
          onClick={() => setTab(each)} data-test={`deliver-tab-${each}`}>{t(TAB_WORDS[each])}</button>)}
      </div>
      {tab === 'video' && <VideoPanel {...panel} platform={platform} />}
      {tab === 'audio' && <AudioPanel {...panel} standards={standards} standardError={standardError} />}
      {tab === 'file' && <SubtitlePanel {...panel} />}
      {tab === 'burn' && <BurnPanel {...panel} onChooseWatermark={onChooseWatermark} />}
      {tab === 'hdr' && <HdrPanel {...panel} pq={pq} bridge={bridge} frame={frame} session={session} revision={revision} />}
      {tab === 'advanced' && <AdvancedPanel {...panel} placeholder={startTimecode.placeholder} invalid={startTimecode.invalid} />}
    </div>
    <footer className="deliver-foot">
      {named?.refused != null && <p className="deliver-problem" role="alert" data-test="deliver-preview-refused">{named.refused}</p>}
      {answer?.estimated_bytes !== undefined && answer.available_bytes !== undefined && answer.estimated_bytes > answer.available_bytes &&
        <p role="alert" className="deliver-warning">{t('There may not be enough disk space')}</p>}
      {problems.length > 0 && <ul className="deliver-problems" role="alert" data-test="deliver-problems">
        {problems.map(problem => <li key={problem} data-problem={problem}>{t(PROBLEM_WORDS[problem])}</li>)}
      </ul>}
      {editing !== null ? <>
        <span className="caption deliver-editing" title={editing.name}>{t('Changing the job')} {editing.name}</span>
        <button type="button" className="btn" onClick={onCancelEdit} data-test="deliver-edit-cancel">{words.label.cancel}</button>
        <button type="button" className="btn" disabled={blocked} onClick={onAdd} data-test="deliver-add-new">{t('Add as new job')}</button>
        <button type="button" className="btn btn-main" disabled={blocked} onClick={onUpdate} data-test="deliver-update">{t('Update job')}</button>
      </> : <button type="button" className="btn btn-main" disabled={blocked || (several !== null && count === 0)} onClick={onAdd} data-test="deliver-add">
        {several !== null ? `${t('Add to Render Queue')} (${count})` : t('Add to Render Queue')}
      </button>}
    </footer>
  </section>;
}

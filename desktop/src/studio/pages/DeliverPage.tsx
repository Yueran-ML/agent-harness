import { pageState, usePageState } from '../pageState';
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import { keyOf } from '../../app/keys';
import { useWords } from '../../app/locale';
import { onMac } from '../../app/system';
import type { EngineBridge } from '../../bridge';
import { callEngine, EngineError, type AudioStandard, type ColorSettings, type Media, type Timeline as TimelineModel, type Track } from '../engine';
import { editingAllowed, inStudio, useStudioKeys } from '../keys';
import { MonitorPane } from '../MonitorPane';
import { shownSubtitleTracks } from '../render/RenderDialog';
import { utcOffset, type DeliverFolder, type QueueJobAsked, type QueueNameAsked, type RenderJob, type RenderPresetWarning } from '../render/queue';
import { parseTimecode, startTimecode, timecodeText } from '../timecode';
import { duration } from '../timeline/geometry';
import { Timeline, type TimelineHandle } from '../timeline/Timeline';
import type { MonitorControls } from '../useMonitor';
import type { ViewerNotice } from '../Viewer';
import { useDeliverText } from '../deliver/fields';
import { firstForm, folderOf, formOf, optionsOf, presetSettingsOf, problemsOf, type DeliverForm, type FormSettings } from '../deliver/form';
import { heldRange, RangeBar, withIn, withOut, type RenderRange } from '../deliver/RangeBar';
import { refusalWords, RenderQueue } from '../deliver/RenderQueue';
import { RenderSettings, type PresetActions } from '../deliver/RenderSettings';
import { deliverOf } from '../deliver/store';
import { useNamePreview } from '../deliver/useNamePreview';
import { useTimelineLoad } from './useTimelineLoad';
import '../deliver/deliver.css';

/** Whether the output of a project is of PQ: only such a film takes anything of HDR (PROTOCOL.md, "The HDR of an export"). */
export function outputIsPq(color: Pick<ColorSettings, 'output'> | undefined): boolean {
  return /ST2084/.test(color?.output ?? '');
}

/** The name of a file for several presets at once: with the name of the preset, unless it has it or a counter, so that no two jobs write one file. */
export function fileForSeveral(file: string): string {
  return /\{\s*(preset|counter)\s*\}/i.test(file) ? file : `${file}_{preset}`;
}

type Bridge = Pick<EngineBridge, 'call' | 'onEvent' | 'viewRect' | 'viewShow' | 'chooseWatermark' | 'chooseDeliverFolder' | 'addToQueue' | 'changeQueueJob'
  | 'nameQueueJob' | 'revealQueueJob' | 'importRenderPresets' | 'exportRenderPresets'>;

/**
 * The Deliver page, as DaVinci Resolve's (Reference Manual 20, pp. 4024–4063): the Render Settings at the left, the viewer of
 * the timeline in the middle, the Render Queue at the right, and beneath them the timeline with its render range. Ctrl+M shows
 * it (the studio takes that key).
 *
 * The settings are a form of the page (`deliver/form.ts`), which a preset fills and a job of the queue is loaded into. Add to
 * Render Queue hands the shell what an export of the window may ask, the name of its file and its extension; the shell puts it
 * into the folder that the user chose in its dialog, and the engine keeps it (`render.queue.add`). The page names no folder
 * and no file. The queue is the engine's, kept beside the project: it is followed by what the engine tells of it
 * (`deliver/store.ts`), also while another page shows.
 *
 * As the settings change, the shell is asked what the job would write were it added now (`nameQueueJob`, the engine's
 * `render.queue.name`): the Render Settings show the name with its variables filled, and what is in its way. The HDR section
 * holds the panel of HDR Vivid, which measures the frame that the playhead of the monitor of this page is at.
 *
 * The timeline is the one of every page, showing only (`readOnly`): a press on it moves the playhead, and the switch in the
 * header of each subtitle track says whether the track goes out. The render range is the entire timeline or from an In to an
 * Out point (I and O at the playhead, Alt+X for the entire timeline again), typed as timecode of the timeline or dragged.
 */
export function DeliverPage({ bridge, native, session, revision, language, media, timelines, selected, onSelect, timelineMonitor, color, noticeOf, onRetry, onProblem }: {
  bridge: Bridge; native: boolean; session: number; revision: number; language: string;
  media: readonly Media[]; timelines: readonly TimelineModel[];
  /** The timeline that the page shows, renders and the timeline monitor plays. */
  selected: TimelineModel | null; onSelect: (timeline: string) => void;
  timelineMonitor: MonitorControls;
  /** The colour management of the project: whether its output is of PQ says whether anything of HDR is asked. */
  color: ColorSettings | undefined;
  noticeOf: (monitor: 'timeline') => ViewerNotice | null; onRetry: () => void; onProblem: (said: string, failure: unknown) => void;
}) {
  const words = useWords();
  const t = useDeliverText();
  const store = deliverOf(bridge);
  const snapshot = useSyncExternalStore(store.subscribe, store.getSnapshot, store.getSnapshot);
  useEffect(() => { void store.refresh(session); }, [store, session]);
  const now = useRef({ onProblem, words, selected });
  now.current = { onProblem, words, selected };
  const playing = useTimelineLoad(bridge, selected, timelineMonitor, session, failure => now.current.onProblem(now.current.words.hint.studio.failed, failure));
  const state = selected && playing === selected.id && timelineMonitor.state?.monitor === 'timeline' ? timelineMonitor.state : null;
  const frame = state === null ? 0 : timelineMonitor.frame ?? 0;
  useStudioKeys(timelineMonitor.loaded, timelineMonitor.context, timelineMonitor.run);

  const keptPage = pageState(bridge, session, 'deliver-settings', selected?.id);
  const [form, setForm] = usePageState<DeliverForm>(keptPage, 'form', () => ({ ...firstForm(), subtitleTracks: shownSubtitleTracks(selected) }));

  const [preset, setPreset] = usePageState<string | null>(keptPage, 'preset', null);
  // The name of the preset that the form was filled by, which a job made of it says to read.
  const [presetName, setPresetName] = usePageState<string | null>(keptPage, 'presetName', null);
  const [warnings, setWarnings] = usePageState<RenderPresetWarning[]>(keptPage, 'warnings', []);
  const [folder, setFolder] = usePageState<DeliverFolder | null>(keptPage, 'folder', null);
  const [jobName, setJobName] = usePageState(keptPage, 'jobName', '');
  // The job of the queue that is being changed, and whether another folder was chosen for it meanwhile.
  const [editing, setEditing] = usePageState<RenderJob | null>(keptPage, 'editing', null);
  const [browsed, setBrowsed] = usePageState(keptPage, 'browsed', false);
  const [several, setSeveral] = usePageState<string[] | null>(keptPage, 'several', null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [standardError, setStandardError] = useState(false);
  const [standards, setStandards] = useState<AudioStandard[]>([]);
  const [whole, setWhole] = usePageState(keptPage, 'whole', true);
  const [range, setRange] = usePageState<RenderRange | null>(keptPage, 'range', null);
  const timeline = useRef<TimelineHandle>(null);
  const live = useRef(true);
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);

  const frames = useMemo(() => (selected ? duration(selected) : 0), [selected]);
  const held = heldRange(range, frames);
  const pq = outputIsPq(color);
  const rate = form.rate ?? selected?.rate ?? null;
  const typedStart = form.startTimecode.trim();
  const parsedStart = rate === null || typedStart === '' ? null : parseTimecode(typedStart, rate);
  // A number that drop-frame timecode passes over is none, and neither is a `;` at a rate that drops no frames: what is typed is what would be written.
  const startOk = typedStart === '' || (rate !== null && parsedStart !== null && timecodeText(parsedStart, rate) === typedStart);
  const problems = useMemo(() => problemsOf(form, startOk), [form, startOk]);

  // Another engine has another queue, other folders and other loudness standards; the form stays.
  useEffect(() => {
    setProblem(null); setStandards([]); setStandardError(false);
    let gone = false;
    callEngine(bridge, 'audio.standards', {}, { expectedSession: session }).then((result) => { if (!gone) setStandards(Array.isArray(result?.standards) ? result.standards : []); }, () => { if (!gone) setStandardError(true); });
    return () => { gone = true; };
  }, [bridge, session]);
  // A preset response belongs only to the timeline that requested it.
  const applied = useRef(0);
  const update = useCallback((make: (old: DeliverForm) => DeliverForm) => {
    applied.current++;
    setPreset(null);
    setPresetName(null);
    setWarnings([]);
    setForm(make);
  }, [setForm, setPreset, setPresetName, setWarnings]);
  const apply = useCallback(async (id: string | null, to: TimelineModel | null) => {
    const asked = ++applied.current;
    if (id === null) { setPreset(null); setPresetName(null); setWarnings([]); return; }
    setPreset(id);
    const listed = store.getSnapshot().presets.find(each => each.id === id);
    if (to === null) {
      // With no timeline to apply it to, the preset fills the form with what it holds.
      if (listed) { setForm(old => formOf(listed.settings, listed.extension, old, false)); setPresetName(listed.name); }
      setWarnings([]);
      return;
    }
    try {
      const made = await callEngine(bridge, 'render.presets.apply', { preset: id, timeline: to.id }, { expectedSession: session });
      if (!live.current || asked !== applied.current) return;
      setForm(old => formOf(made.settings, made.extension, old, false));
      setPresetName(made.preset);
      setWarnings(made.warnings);
      setProblem(null);
    } catch (failure) {
      if (live.current && asked === applied.current) { setPreset(null); setPresetName(null); setWarnings([]); setProblem(refusalWords(failure, t)); }
    }
  }, [bridge, session, store]);
  /** Load a job into the Render Settings: its settings whole, its name, the name of its preset and its range. */
  const load = useCallback((job: RenderJob) => {
    const settings = job.settings as FormSettings;
    setForm(old => formOf(settings, '', old, true));
    setJobName(job.name);
    setPreset(null); setPresetName(job.preset ?? null); setWarnings([]); setSeveral(null);
    if (settings.range) { setWhole(false); setRange({ in: settings.range.from, out: settings.range.to }); } else { setWhole(true); setRange(null); }
    setBrowsed(false);
    setEditing(job);
  }, []);
  // The job that is loaded once its timeline is the one shown.
  const pending = useRef<RenderJob | null>(null);
  useEffect(() => {
    const job = pending.current;
    pending.current = null;
    if (job !== null && (job.settings as FormSettings).timeline === now.current.selected?.id) { load(job); return; }
    applied.current++;
  }, [selected?.id, session, apply, load]);

  const said = (answer: { ok: false; error: { code: number | null; message: string; data: unknown } }) => refusalWords(answer.error, t);
  // What the job of the form would write, were it added now: asked of the shell while the page finds nothing wrong with the form
  // and one job is made of it. Its folder is the one that Add or Update would take; the name of the job is no part of what is asked.
  const nameAsked = useMemo<QueueNameAsked | null>(() => {
    if (selected === null || problems.length > 0 || several !== null) return null;
    return {
      folder: editing !== null && !browsed ? null : folder?.folder ?? null,
      job: {
        options: optionsOf(form, selected, whole ? null : { from: held.in, to: held.out }, pq), file: form.file.trim(), extension: form.extension,
        ...(form.replace ? { replace: true } : {}), ...(presetName === null ? {} : { preset: presetName }),
      },
      utc_offset: utcOffset(),
      ...(editing === null ? {} : { editing: editing.id }),
    };
  }, [selected, problems, several, editing, browsed, folder, form, whole, held.in, held.out, pq, presetName]);
  const sayRefusal = useCallback((failure: unknown) => refusalWords(failure, t), [words]);
  // The answer may change with the queue (another job that writes the file) and with the project (the name of the timeline).
  const naming = useNamePreview(bridge, nameAsked, `${snapshot.queue?.serial ?? 0} ${revision}`, sayRefusal);
  const duplicate = naming.answer?.duplicate ?? null;
  const named = nameAsked === null ? null : { ...naming, duplicateName: duplicate === null ? null : snapshot.queue?.jobs.find(job => job.id === duplicate)?.name ?? null };
  const noShell = t('This is done in the application, not in a preview');
  const presetActions: PresetActions = useMemo(() => ({
    save: async (name, quickExport, replaced) => {
      const kept = replaced === undefined ? undefined : store.getSnapshot().presets.find(each => each.id === replaced);
      try {
        const saved = await callEngine(bridge, 'render.presets.save', {
          name, extension: form.extension, settings: presetSettingsOf(form), quick_export: quickExport,
          ...(kept?.note ? { note: kept.note } : {}), ...(replaced === undefined ? {} : { preset: replaced }),
        }, { expectedSession: session });
        if (live.current) { setPreset(saved.id); setPresetName(saved.name); setWarnings([]); }
        return null;
      } catch (failure) { return refusalWords(failure, t); }
    },
    rename: async (id, name) => {
      try {
        const renamed = await callEngine(bridge, 'render.presets.rename', { preset: id, name }, { expectedSession: session });
        if (live.current) setPresetName(renamed.name);
        return null;
      } catch (failure) { return refusalWords(failure, t); }
    },
    remove: async (id) => {
      try {
        await callEngine(bridge, 'render.presets.remove', { preset: id }, { expectedSession: session });
        if (live.current) { setPreset(null); setPresetName(null); setWarnings([]); }
        return null;
      } catch (failure) { return refusalWords(failure, t); }
    },
    importFile: async () => {
      if (!bridge.importRenderPresets) return noShell;
      try { const answer = await bridge.importRenderPresets({ language }); return answer.ok ? null : said(answer); } catch (failure) { return refusalWords(failure, t); }
    },
    exportFile: async (presets) => {
      if (!bridge.exportRenderPresets) return noShell;
      const named = store.getSnapshot().presets.find(each => each.id === presets[0])?.name;
      try { const answer = await bridge.exportRenderPresets({ language, presets, name: named }); return answer.ok ? null : said(answer); } catch (failure) { return refusalWords(failure, t); }
    },
  }), [bridge, session, store, form, language]);

  const browse = async () => {
    if (!bridge.chooseDeliverFolder) { setProblem(noShell); return; }
    try {
      const answer = await bridge.chooseDeliverFolder({ language });
      if (!live.current) return;
      if (!answer.ok) setProblem(said(answer));
      else if (answer.result !== null) { setFolder(answer.result); setBrowsed(true); }
    } catch (failure) { if (live.current) setProblem(refusalWords(failure, t)); }
  };
  const chooseWatermark = async () => {
    if (!bridge.chooseWatermark) { setProblem(noShell); return; }
    try {
      const answer = await bridge.chooseWatermark({ language });
      if (!live.current) return;
      if (!answer.ok) setProblem(said(answer));
      else if (answer.result !== null) { const image = answer.result; update(old => ({ ...old, watermark: { ...old.watermark, kind: 'image', image } })); }
    } catch (failure) { if (live.current) setProblem(refusalWords(failure, t)); }
  };

  /** The job that a form asks for of the timeline shown: its export, the name of its file, and what is said of it. */
  const jobOf = (of: DeliverForm, made: string | null, file = of.file): QueueJobAsked => ({
    options: optionsOf(of, selected!, whole ? null : { from: held.in, to: held.out }, pq),
    file: file.trim(), extension: of.extension,
    ...(of.replace ? { replace: true } : {}),
    ...(jobName.trim() === '' ? {} : { name: jobName.trim() }),
    ...(made === null ? {} : { preset: made }),
  });
  const add = async () => {
    if (selected === null || problems.length > 0 || busy) return;
    if (!bridge.addToQueue) { setProblem(noShell); return; }
    setBusy(true); setProblem(null);
    try {
      let jobs: QueueJobAsked[];
      if (several === null) jobs = [jobOf(form, presetName)];
      else {
        // A job of each preset checked: the preset applied to the timeline fills a copy of the form, and names its file.
        jobs = [];
        for (const id of several) {
          const made = await callEngine(bridge, 'render.presets.apply', { preset: id, timeline: selected.id }, { expectedSession: session });
          const filled = formOf(made.settings, made.extension, form, false);
          // Explicit preset choices win. Optional settings left out of a preset come from the form.
          if (!made.settings.bitrate) filled.bitrate = form.bitrate;
          if (!made.settings.audio?.normalize) filled.normalize = form.normalize;
          if (!made.settings.burn_in?.data) filled.data = form.data;
          if (!made.settings.burn_in?.watermark) filled.watermark = form.watermark;
          if (!made.settings.keyframe_interval) filled.keyframes = form.keyframes;
          if (made.settings.b_frames === undefined) filled.bFrames = form.bFrames;
          jobs.push(jobOf(filled, made.preset, fileForSeveral(form.file)));
        }
      }
      // A new job made of one that is being changed goes where the shell asks, unless a folder was chosen meanwhile: the folder
      // that is shown is that of the job, which the page cannot name.
      let into = editing !== null && !browsed ? null : folder?.folder ?? null;
      if (into === null && bridge.chooseDeliverFolder) {
        const choice = await bridge.chooseDeliverFolder({ language });
        if (!live.current || now.current.selected?.id !== selected.id) return;
        if (!choice.ok) { setProblem(said(choice)); return; }
        if (choice.result === null) return;
        setFolder(choice.result);
        setBrowsed(true);
        into = choice.result.folder;
      }
      const answer = await bridge.addToQueue({ language, folder: into, utc_offset: utcOffset(), jobs });
      if (!live.current) return;
      if (!answer.ok) setProblem(said(answer));
      else if (answer.result !== null) { setFolder(answer.result.folder); setEditing(null); setBrowsed(false); }
    } catch (failure) {
      if (live.current) setProblem(refusalWords(failure, t));
    } finally { if (live.current) setBusy(false); }
  };
  const updateJob = async () => {
    if (editing === null || selected === null || problems.length > 0 || busy) return;
    if (!bridge.changeQueueJob) { setProblem(noShell); return; }
    setBusy(true); setProblem(null);
    try {
      const { name, preset: made, ...change } = jobOf(form, presetName);
      // The job stays in its folder unless another was chosen while it was changed.
      const answer = await bridge.changeQueueJob({ job: editing.id, folder: browsed ? folder?.folder ?? null : null, change, ...(name === undefined ? {} : { name }), ...(made === undefined ? {} : { preset: made }) });
      if (!live.current) return;
      if (!answer.ok) setProblem(said(answer));
      else { setEditing(null); setBrowsed(false); }
    } catch (failure) {
      if (live.current) setProblem(refusalWords(failure, t));
    } finally { if (live.current) setBusy(false); }
  };
  /** Change a job that waits: it is loaded into the Render Settings, once its timeline is the one shown where it is of another. */
  const edit = (job: RenderJob) => {
    const wanted = (job.settings as FormSettings).timeline;
    if (typeof wanted === 'string' && wanted !== selected?.id && timelines.some(each => each.id === wanted)) { pending.current = job; onSelect(wanted); }
    else load(job);
  };

  const ask = (method: 'render.queue.start' | 'render.queue.stop' | 'render.queue.retry' | 'render.queue.remove' | 'render.queue.clear' | 'render.queue.reorder', params: Record<string, unknown>) => {
    setProblem(null);
    const call = (options: Record<string, unknown>) => callEngine(bridge, method, options, { expectedSession: session });
    void call(params).catch(async (failure: unknown) => {
      if (!live.current) return;
      const detail = failure instanceof EngineError ? failure.data as { reason?: string; path?: string } | undefined : undefined;
      if (method === 'render.queue.retry' && (detail?.reason === 'exists' || detail?.reason === 'part_exists')) {
        if (!window.confirm(words.hint.work.replaceExports + '\n' + (detail.path ?? ''))) return;
        try { await call({ ...params, replace: true }); return; }
        catch (problem) { failure = problem; }
      }
      if (live.current) setProblem(refusalWords(failure, t));
    });
  };
  const reveal = async (job: RenderJob) => {
    const shown = bridge.revealQueueJob ? await bridge.revealQueueJob(job.id).catch(() => false) : false;
    if (!shown && live.current) setProblem(bridge.revealQueueJob ? t('The file is not there') : noShell);
  };

  // The keys of the page: I and O set the In and the Out point at the playhead, Alt+X renders the entire timeline again; the timeline zooms
  // (Ctrl+= and Ctrl+-) and fits by its own, wherever in the page the keyboard is.
  const keys = useRef({ frame, frames, held });
  keys.current = { frame, frames, held };
  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return;
      if (event.defaultPrevented || !inStudio(event.target)) return;
      const key = keyOf(event);
      if (!editingAllowed(event.target, key) || key.repeat) return;
      const { frame: at, frames: all, held: kept } = keys.current;
      // With Option a Mac types another sign for a letter (⌥X types ≈), so there a letter held with Option is known by where it lies.
      const placed = onMac() && key.alt ? /^Key([A-Z])$/.exec(event.code)?.[1] : undefined;
      const letter = placed?.toLowerCase() ?? event.key.toLowerCase();
      const plain = !key.ctrl && !key.meta;
      if (plain && all > 0 && !key.alt && !key.shift && (letter === 'i' || letter === 'o')) {
        event.preventDefault();
        setWhole(false);
        setRange(letter === 'i' ? withIn(kept, at, all) : withOut(kept, at, all));
      } else if (plain && key.alt && !key.shift && letter === 'x') {
        event.preventDefault();
        setWhole(true); setRange(null);
      } else if (!(event.target instanceof Element && event.target.closest('.timeline')) && timeline.current?.keyDown(key)) event.preventDefault();
    };
    window.addEventListener('keydown', down);
    return () => window.removeEventListener('keydown', down);
  }, []);

  // The switch of a subtitle track in its header: whether the track goes out. Made anew only as the tracks checked change.
  const out = form.subtitleTracks;
  const clips = form.mode === 'clips' && form.video;
  const headerDetail = useCallback((track: Track): ReactNode => (track.kind !== 'subtitle' ? null
    : <label className="deliver-track-out" title={t('Render this subtitle track')}>
      <input type="checkbox" aria-label={`${t('Render this subtitle track')}: ${track.name}`} checked={out.includes(track.id)} disabled={clips}
        onChange={event => update(old => ({ ...old, subtitleTracks: event.target.checked ? [...old.subtitleTracks.filter(each => each !== track.id), track.id] : old.subtitleTracks.filter(each => each !== track.id) }))}
        data-test="deliver-track-out" />
    </label>), [out, clips]);
  const shown = useMemo(() => (whole || frames === 0 ? null : { from: held.in, to: held.out }), [whole, frames, held.in, held.out]);
  const jobFolder = editing !== null && !browsed && typeof (editing.settings as FormSettings).path === 'string' ? folderOf((editing.settings as FormSettings).path!) : null;

  return <div className="studio-body deliver-page" data-test="deliver-page">
    <div className="deliver-bar">
      <select className="field edit-timelines" aria-label={words.label.studio.timeline.title} value={selected?.id ?? ''} disabled={timelines.length === 0}
        onChange={(event) => { if (event.target.value) { onSelect(event.target.value); event.currentTarget.blur(); } }} data-test="timeline-picker">
        {timelines.length === 0 && <option value="">{words.label.studio.editPage.noTimeline}</option>}
        {timelines.map(each => <option key={each.id} value={each.id}>{each.name}</option>)}
      </select>
      {selected === null && <span className="caption" data-test="deliver-no-timeline">{words.hint.studio.render.noTimeline}</span>}
      {snapshot.problem !== null && <span className="caption" role="alert" lang="en" data-test="deliver-store-problem">{snapshot.problem}</span>}
    </div>
    <RenderSettings timeline={selected} form={form} update={update} presets={snapshot.presets} unusable={snapshot.unusable} preset={preset}
      onPreset={id => void apply(id, selected)} presetActions={presetActions} warnings={warnings}
      folder={jobFolder !== null ? { folder: '', path: jobFolder } : folder} onBrowse={() => void browse()} jobName={jobName} onJobName={setJobName} editing={editing}
      problems={problems} startTimecode={{ placeholder: selected ? timecodeText({ ...startTimecode(selected), frame: startTimecode(selected).frame + (whole ? 0 : held.in) }, selected.rate) : '', invalid: !startOk }}
      pq={pq} platform={window.clavilux?.platform ?? 'win32'} standards={standards} standardError={standardError} busy={busy} several={editing === null ? several : null} onSeveral={setSeveral}
      onChooseWatermark={() => void chooseWatermark()} onAdd={() => void add()} onUpdate={() => void updateJob()} onCancelEdit={() => { setEditing(null); setBrowsed(false); }}
      named={named} bridge={bridge} frame={frame} session={session} revision={revision} />
    <div className="deliver-viewer">
      <MonitorPane controls={timelineMonitor} bridge={bridge} native={native} active notice={noticeOf('timeline')} onRetry={onRetry} name={selected?.name}
        hint={words.hint.studio.timeline.empty} />
    </div>
    <RenderQueue queue={snapshot.queue} reload={snapshot.problem ? () => void store.refresh(session) : undefined} progress={snapshot.progress} following={snapshot.following} onFollow={jobs => store.follow(jobs)} editing={editing?.id ?? null} problem={problem} onDismiss={() => setProblem(null)}
      onStart={jobs => ask('render.queue.start', jobs ? { jobs } : {})} onStop={() => { store.follow([]); ask('render.queue.stop', {}); }} onRetry={jobs => ask('render.queue.retry', { jobs })}
      onRemove={jobs => ask('render.queue.remove', { jobs })} onClear={which => ask('render.queue.clear', { which })} onReorder={jobs => ask('render.queue.reorder', { jobs })}
      onEdit={edit} onReveal={job => void reveal(job)} />
    <div className="deliver-timeline">
      {selected !== null && <RangeBar timeline={selected} frames={frames} frame={frame} whole={whole} range={held} onWhole={setWhole} onRange={setRange} onSeek={timelineMonitor.seek} />}
      <Timeline ref={timeline} timeline={selected} media={media} bridge={bridge} session={session} revision={revision} frame={frame} playing={state?.playing ?? false}
        onSeek={timelineMonitor.seek} readOnly detail={shown} headerDetail={headerDetail} />
    </div>
  </div>;
}

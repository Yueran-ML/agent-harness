import { pageState, usePageState } from '../pageState';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { Bookmark, Brain, PanelLeft, Plus, SlidersHorizontal, Sparkles, Trash2, Upload } from 'lucide-react';
import { keyOf } from '../../app/keys';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import { callEngine, type Media, type Monitor, type Timeline as TimelineModel } from '../engine';
import { editingAllowed, inStudio, useStudioKeys } from '../keys';
import { MonitorPane } from '../MonitorPane';
import { BypassButton, useBypassColor } from '../BypassColor';
import { Timeline, type TimelineHandle } from '../timeline/Timeline';
import { useAudioScrubbing } from '../timeline/scrub';
import { useKeyTracks } from '../timeline/useKeyTracks';
import { useRetimeControls } from '../timeline/useRetimeControls';
import type { MonitorControls } from '../useMonitor';
import type { ViewerNotice } from '../Viewer';
import { RenameTimeline } from './RenameTimeline';
import { NewTimeline } from './NewTimeline';
import { useTimelineLoad } from './useTimelineLoad';
import { Inspector } from '../inspector/Inspector';
import { ClipCurves } from '../keyframes/ClipCurves';
import { TransformControlsButton, useTransformControls } from '../motionPath/TransformControls';
import { useMotionPath } from '../motionPath/useMotionPath';
import { useReframeBox } from '../inspector/ai/reframeBox';
import { SpeedDialog } from '../inspector/SpeedDialog';
import { useNormalizeAudio } from '../inspector/NormalizeDialog';
import { useClipAttributes } from '../inspector/ClipAttributes';
import { useChannelSourceMenu, type AudioClipContext } from '../inspector/ChannelSourceMenu';
import { CoveringMenu } from '../color/CoveringMenu';
import { Library } from '../effects/Library';
import type { Marks } from '../timeline/snap';
import { EditMixer } from '../audio/EditMixer';
import { useFairlightText } from '../fairlight/words';
import { MarkerList } from '../markers/MarkerList';
import { useMarkerText } from '../timeline/markerWords';
import { ExchangeButton } from '../exchange/ExchangeDialogs';
import { MulticamClipActions } from '../timeline/multicamClip';
import { useMulticamActions } from '../timeline/useMulticamActions';
import { MulticamControls, MulticamModeButton } from '../multicam/MulticamControls';
import { useMulticamViewer } from '../multicam/useMulticamViewer';
import { useAiContext } from '../ai/context';
import { clipSoundAiItems, multicamAiItems, timelineAiItems, trackAiItems } from '../ai/menus';
import '../ai/ai.css';

/**
 * How wide the Edit page has to be for the two monitors side by side. Narrower (a small window, or
 * the conversation beside the studio), it has one, switched between the source and the timeline,
 * as DaVinci Resolve's single viewer mode.
 */
export const TWO_MONITORS_PX = 1280;

/**
 * The Edit page, laid out as DaVinci Resolve's: the media pool at the top left (it can be put away),
 * the source monitor beside the timeline monitor at the top, the inspector at the top right (it can
 * be put away), and the timeline beneath.
 *
 * The effects library shares the place of the pool (both may be open, one above the other), as the
 * Effects button beside the Media Pool button in DaVinci Resolve. The inspector sets what is chosen
 * on the timeline; R, or its button, opens the dialog of speed.
 *
 * Each monitor has its transport and its view of its own. The keys of the transport, and the marks
 * of I and O, go to the monitor that was pressed last, as they go to the viewer clicked last in
 * DaVinci Resolve; the timeline, pressed, makes the timeline monitor that one. The keys of editing
 * (F9 to F12 and the others) place what the source monitor has, between its marks, at the playhead
 * of the timeline monitor or at the marks of the timeline. Where the page is narrow, one monitor is
 * shown, and the one it is switched to is the one the keys go to; the other keeps its place.
 *
 * The Curve Editor opens beneath the timeline, from its button in the tool bar of the timeline or
 * from the Video tab of the inspector, on the one clip of picture that is chosen (Reference Manual
 * 20, pp. 1116–1119; DaVinci Resolve docks it as a panel of its own, p. 1111).
 *
 * A clip of picture whose transform or crop has keys shows them on the timeline, and its Keyframe
 * button opens its keyframe track beneath it (pp. 1108–1111). Which tracks are open is the page's to
 * keep (`useKeyTracks`), not the project's: several may be, and another timeline begins with none.
 *
 * Ctrl+R, or Retime Controls of a clip's right-click menu, shows the Retime Controls on the clips
 * chosen: the speed of each segment, its pop-up menu, and the handles of the speed points
 * (pp. 1070–1077). Which clips show them is the page's to keep too (`useRetimeControls`).
 *
 * Transform controls, in the title bar of the timeline viewer, turns the on-screen Transform controls
 * of that viewer on and off (pp. 1106–1108): with them on, the one clip of picture that is chosen
 * shows its motion path on the picture where its position has keys, and the points of its keys are
 * dragged there (`useMotionPath`). Off at first, and the page's to remember, not the project's.
 *
 * Quick Export, at the right of the bar beside the inspector, opens the export of the timeline
 * shown, with its In and Out points.
 *
 * The timeline has markers, of its own and of its clips (`useMarkers`; Reference Manual 20, pp. 866–871): M puts
 * one at the playhead, on the selected clips that the playhead is on or else on the timeline, and opens the one that
 * is there; Shift+M opens the marker at the playhead, Alt+M takes it away, and Shift+Up and Shift+Down go to the
 * marker before and after. Ctrl+M, which in DaVinci Resolve adds a marker and opens its dialog at once (p. 869),
 * is left unbound, for the Deliver page: M pressed twice does the same. The list of markers, opened by its button
 * in the bar, is beside the pool and the effects, as they are.
 */
export function EditPage({
  bridge, native, session, revision, pool, media, timelines, selected, onSelect, source, sourceMedia, timelineMonitor,
  focus, onFocus, noticeOf, onRetry, onProblem, onExport, onChosenClips, onOpenFusion,
}: {
  bridge: Pick<EngineBridge, 'call' | 'onEvent' | 'viewRect' | 'viewShow'>;
  native: boolean;
  session: number;
  revision: number;
  /** The media pool, as the Media page has it. */
  pool: ReactNode;
  media: readonly Media[];
  timelines: readonly TimelineModel[];
  /** The timeline that the page shows and the timeline monitor plays. */
  selected: TimelineModel | null;
  onSelect: (timeline: string) => void;
  source: MonitorControls;
  /** The media that the source monitor has loaded. */
  sourceMedia: Media | null;
  timelineMonitor: MonitorControls;
  focus: Monitor;
  onFocus: (monitor: Monitor) => void;
  noticeOf: (monitor: Monitor) => ViewerNotice | null;
  onRetry: () => void;
  onProblem: (said: string, failure: unknown) => void;
  /** Open the export of the timeline shown, with its In and Out points. */
  onExport?: (marks: Marks | null) => void;
  /** Told the selected clips on the timeline whenever they change: the Fusion page opens on the one clip of picture among them. */
  onChosenClips?: (clips: readonly string[]) => void;
  /** Go to the Fusion page, which opens on the one clip of picture chosen: Open in Fusion, in the Effects tab of the inspector. */
  onOpenFusion?: (clip: string) => void;
}) {
  const words = useWords();
  const audioText = useFairlightText();
  const labels = words.label.studio;
  const page = useRef<HTMLDivElement>(null);
  const monitors = useRef<HTMLDivElement>(null);
  const timeline = useRef<TimelineHandle>(null);
  const keptPage = pageState(bridge, session, 'edit-panels', selected?.id);
  const [poolOpen, setPoolOpen] = usePageState(keptPage, 'poolOpen', true);
  const [effectsOpen, setEffectsOpen] = usePageState(keptPage, 'effectsOpen', false);
  // The list of markers, beside the pool and the effects.
  const [markersOpen, setMarkersOpen] = usePageState(keptPage, 'markersOpen', false);
  const markerText = useMarkerText();
  const [chosenTransition, setChosenTransition] = useState<string | null>(null);
  const [speedClips, setSpeedClips] = useState<string[] | null>(null);
  const [inspectorOpen, setInspectorOpen] = usePageState(keptPage, 'inspectorOpen', false);
  const [mixerOpen, setMixerOpen] = usePageState(keptPage, 'mixerOpen', false);
  const [curvesOpen, setCurvesOpen] = usePageState(keptPage, 'curvesOpen', false);
  // The tool bar of the timeline is drawn again only when what it is given changes: these stay the same calls.
  const toggleCurves = useCallback(() => setCurvesOpen(open => !open), []);
  const openCurves = useCallback(() => setCurvesOpen(true), []);
  const closeCurves = useCallback(() => setCurvesOpen(false), []);
  const keyTracks = useKeyTracks(selected, session);
  const retimeControls = useRetimeControls(selected, session);
  const [stripSelection, setStripSelection] = useState<string[]>([]);
  useEffect(() => setStripSelection([]), [session, selected?.id]);
  const [narrow, setNarrow] = useState(false);
  const [creating, setCreating] = useState(false);
  const [chosenClips, setChosenClips] = useState<string[]>([]);
  const [audioContext, setAudioContext] = useState<AudioClipContext | null>(null);
  const normalize = useNormalizeAudio({ bridge, session, media, revision, timeline: selected, selection: chosenClips, commands: () => timeline.current });
  const attributes = useClipAttributes({ bridge, session, revision, timeline: selected, selection: chosenClips });
  const channelSources = useChannelSourceMenu({ bridge, session, revision, timeline: selected, media });
  useEffect(() => { setAudioContext(null); setSpeedClips(null); }, [session, selected?.id]);
  // Timeline > AI Tools (spec of the video AI round, §17.5), on the timeline shown and the selected clips on it, and the Track Category
  // of the header of a audio track; neither where the studio has no AI context.
  const ai = useAiContext();
  const aiLabels = labels.videoAi;
  const [aiMenu, setAiMenu] = useState<{ x: number; y: number } | null>(null);
  const selectedId = selected?.id ?? null;
  const trackItems = useCallback((track: string) => (ai === null || selectedId === null ? [] : trackAiItems(ai, selectedId, track, aiLabels)),
    [ai, selectedId, aiLabels]);
  const [chosenCue, setChosenCue] = useState<string | null>(null);
  // A subtitle added or double-clicked is to be written in: the inspector opens on it, as DaVinci Resolve's does.
  const onCue = useCallback((cue: string | null, open: boolean) => { setChosenCue(cue); if (cue !== null && open) setInspectorOpen(true); }, []);
  const now = useRef({ onProblem, words, onExport, selected, onChosenClips });
  now.current = { onProblem, words, onExport, selected, onChosenClips };
  useEffect(() => { now.current.onChosenClips?.(chosenClips); }, [chosenClips]);
  const exportNow = useCallback(() => {
    const { onExport: open, selected: shown } = now.current;
    if (open && shown !== null) open(timeline.current?.marks() ?? null);
  }, []);

  // How wide the page is, whenever it may have changed. A page that is not laid out (0 wide) keeps how it was.
  useLayoutEffect(() => {
    const element = page.current;
    if (!element) return undefined;
    const measure = () => {
      const width = element.getBoundingClientRect().width;
      if (width > 0) setNarrow(width < TWO_MONITORS_PX);
    };
    measure();
    const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null;
    observer?.observe(element);
    window.addEventListener('resize', measure);
    return () => { observer?.disconnect(); window.removeEventListener('resize', measure); };
  }, []);

  // The timeline monitor plays the timeline shown: loaded once as it is chosen, not again at each edit of it.
  const playing = useTimelineLoad(bridge, selected, timelineMonitor, session, failure => now.current.onProblem(now.current.words.hint.studio.failed, failure));

  // The Multicam Viewer (pp. 896–898): a mode of the source viewer, which shows the angles of the multicam clip under the playhead
  // of the timeline monitor, and whose transport is then the timeline monitor's.
  const multicamTimeline = timelineMonitor.state?.monitor === 'timeline' && selected !== null && playing === selected.id ? timelineMonitor.state : null;
  const multicam = useMulticamViewer({ bridge, session, timeline: multicamTimeline === null ? null : selected, state: multicamTimeline,
    frame: multicamTimeline === null ? 0 : timelineMonitor.frame ?? 0, onFailure: failure => now.current.onProblem(now.current.words.hint.studio.failed, failure) });
  useEffect(() => {
    const showLoadedSource = () => multicam.setOn(false);
    window.addEventListener('studio-open-source', showLoadedSource);
    return () => window.removeEventListener('studio-open-source', showLoadedSource);
  }, [multicam.setOn]);
  const multicamControls = useMemo((): MonitorControls => ({ ...timelineMonitor, monitor: 'source' }), [timelineMonitor]);
  // Open in Timeline and Match Frame of a clip of the timeline, in its right-click menu and by F; the keys of Multicam Cut and
  // Multicam Switch change what the Multicam Viewer is set to change.
  const angleActions = useMulticamActions({ bridge, timelines, media, onSelect, onFocus, which: multicam.which,
    onFailure: failure => now.current.onProblem(now.current.words.hint.studio.failed, failure) });

  // The keys of the transport go to the monitor that has the focus; those of editing to the timeline.
  const focused = focus === 'source' && !multicam.on ? source : timelineMonitor;
  useStudioKeys(focused.loaded, focused.context, focused.run);
  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !inStudio(event.target)) return;
      const key = keyOf(event);
      // The timeline takes its keys itself where it has the keyboard; a list of the pool, those it uses.
      if (event.target instanceof Element && event.target.closest('.timeline')) return;
      if (!editingAllowed(event.target, key)) return;
      if (timeline.current?.keyDown(key)) event.preventDefault();
    };
    window.addEventListener('keydown', down);
    return () => window.removeEventListener('keydown', down);
  }, [exportNow]);

  const sourceState = source.state?.monitor === 'source' ? source.state : null;
  const sourceFrame = sourceState !== null && sourceMedia !== null && sourceState.media === sourceMedia.id ? source.frame ?? 0 : null;
  const sourceContext = useMemo(() => (sourceMedia === null || sourceFrame === null ? null : { media: sourceMedia, frame: sourceFrame, rate: source.rate }),
    [sourceMedia, sourceFrame, source.rate]);
  const timelineState = timelineMonitor.state?.monitor === 'timeline' && selected !== null && playing === selected.id ? timelineMonitor.state : null;
  // Bypass Color is the timeline monitor's, kept from page to page: shown and turned here too (pp. 550, 672).
  const bypassLoaded = timelineState !== null && timelineMonitor.loaded;
  const bypassColor = useBypassColor({ bridge, session, loaded: bypassLoaded, state: timelineState?.monitor === 'timeline' ? timelineState : null,
    onFailure: failure => now.current.onProblem(now.current.words.hint.studio.failed, failure) });
  // Timeline › Audio Scrubbing, Shift+S (p. 731; T18).
  useAudioScrubbing({ bridge, session, loaded: bypassLoaded, state: timelineState?.monitor === 'timeline' ? timelineState : null,
    onFailure: failure => now.current.onProblem(now.current.words.hint.studio.failed, failure) });

  // The motion path of the clip chosen, on the picture of the timeline viewer while it is shown (pp. 1106–1108).
  const transformControls = useTransformControls();
  const motionPath = useMotionPath({
    bridge, session, revision, native, loaded: bypassLoaded && !(narrow && focus !== 'timeline'), on: transformControls.on, timeline: selected, media,
    clips: chosenClips, frame: timelineState === null ? 0 : timelineMonitor.frame ?? 0, playing: timelineState?.playing ?? false, onFocus, viewer: monitors,
  });
  // The Reference Point box of Smart Reframe (spec of the video AI round, §17.6), on the picture of the timeline viewer while the
  // Inspector's Smart Reframe shows it: drawn by the engine and dragged there in shares of the clip's upright picture, as the motion
  // path is drawn, and never over it.
  useReframeBox({
    bridge, session, native, loaded: bypassLoaded && !(narrow && focus !== 'timeline'), covered: motionPath.shown, timeline: selected, media,
    frame: timelineState === null ? 0 : timelineMonitor.frame ?? 0, playing: timelineState?.playing ?? false, onFocus,
  });

  const create = useCallback(async (made: TimelineModel): Promise<string | null> => {
    try {
      const applied = await callEngine(bridge, 'transaction.apply', { ops: [{ op: 'add_timeline', timeline: made }] });
      const added = applied.names[made.id] ?? applied.done.find(op => op.op === 'add_timeline')?.timeline.id;
      if (added) onSelect(added);
      onFocus('timeline');
      setCreating(false);
      return null;
    } catch (failure) {
      return failure instanceof Error ? failure.message : String(failure);
    }
  }, [bridge, onSelect, onFocus]);

  const monitorWords = labels.monitor;
  const switcher = narrow ? <div className="monitor-switch" role="group" aria-label={monitorWords.choose}>
    {(['source', 'timeline'] as const).map(each => <button key={each} type="button" aria-pressed={focus === each} onClick={() => onFocus(each)}
      data-test={`show-${each}`}>{monitorWords[each]}</button>)}
  </div> : undefined;
  const pane = (controls: MonitorControls, name: string | undefined, hint: string) => <MonitorPane controls={controls} sourceMedia={sourceMedia} bridge={bridge} native={native}
    active notice={noticeOf(controls.monitor)} onRetry={onRetry} hidden={narrow && focus !== controls.monitor} focused={focus === controls.monitor}
    onFocus={onFocus} name={name} hint={hint} switcher={switcher}
    tools={controls.monitor === 'timeline' ? <>
      <TransformControlsButton className="monitor-osc" on={transformControls.on} disabled={!bypassLoaded} label={labels.motionPath.controls}
        onToggle={transformControls.toggle} />
      <BypassButton className="monitor-bypass" bypass={bypassColor.bypass} disabled={!bypassLoaded}
        label={labels.colorPage.bypass} onToggle={bypassColor.toggleBypass} />
    </> : <MulticamModeButton viewer={multicam} disabled={!bypassLoaded && !multicam.on} />}
    footer={controls.monitor === 'timeline' && motionPath.notice
      ? <p className="caption monitor-colour" role="alert" data-test="motion-path-notice">{motionPath.notice}</p>
      : controls.monitor === 'source' && multicam.on ? <MulticamControls viewer={multicam} /> : undefined} />;

  return <div ref={page} className="studio-body edit-page" data-narrow={narrow || undefined} data-pool={poolOpen || undefined} data-inspector={inspectorOpen || undefined}
    data-test="edit-page">
    <div className="edit-bar">
      <button type="button" className="icon-btn" aria-label={labels.pool} title={labels.pool} aria-pressed={poolOpen} onClick={() => setPoolOpen(open => !open)}
        data-test="toggle-pool"><PanelLeft size={15} /></button>
      <button type="button" className="icon-btn" aria-label={words.label.studio.effects.title} title={words.label.studio.effects.title} aria-pressed={effectsOpen}
        onClick={() => setEffectsOpen(open => !open)} data-test="toggle-effects"><Sparkles size={15} /></button>
      <button type="button" className="icon-btn" aria-label={markerText('Marker list')} title={markerText('Marker list')} aria-pressed={markersOpen}
        onClick={() => setMarkersOpen(open => !open)} data-test="toggle-markers"><Bookmark size={15} /></button>
      <select className="field edit-timelines" aria-label={labels.timeline.title} value={selected?.id ?? ''} disabled={timelines.length === 0}
        onChange={event => {
          if (!event.target.value) return;
          onSelect(event.target.value); onFocus('timeline');
          // The list keeps the keyboard no longer: the keys of the transport and of editing go to the timeline.
          event.currentTarget.blur();
          page.current?.querySelector<HTMLElement>('.timeline')?.focus();
        }} data-test="timeline-picker">
        {timelines.length === 0 && <option value="">{labels.editPage.noTimeline}</option>}
        {timelines.map(each => <option key={each.id} value={each.id}>{each.multicam ? labels.multicamTimeline + ' · ' : ''}{each.name}</option>)}
      </select>
      {selected && playing !== selected.id && <button type="button" className="btn btn-quiet" onClick={() => {
          void callEngine(bridge, 'transport.load', { monitor: 'timeline', timeline: selected.id }, { expectedSession: session })
            .catch(failure => now.current.onProblem(now.current.words.hint.studio.failed, failure));
        }}>{words.label.studio.reloadMonitor}</button>}
        <button type="button" className="btn btn-quiet" onClick={() => setCreating(true)} data-test="new-timeline">
        <Plus size={14} aria-hidden="true" />{labels.editPage.newTimeline}
      </button>
      {selected && <RenameTimeline key={selected.id} timeline={selected} bridge={bridge} session={session} revision={revision} />}
      {selected && <button type="button" className="icon-btn" aria-label={labels.media.removeTimeline} title={labels.media.removeTimeline}
        onClick={() => {
          if (!window.confirm(selected.name + '\n' + labels.media.confirmTimeline)) return;
          void callEngine(bridge, 'transaction.apply', { revision, ops: [{ op: 'remove_timeline', id: selected.id }] }, { expectedSession: session })
            .catch(error => onProblem(words.hint.studio.failed, error));
        }}><Trash2 size={14} /></button>}
      <ExchangeButton />
      {ai !== null && <button type="button" className="btn btn-quiet ai-menu-button" aria-haspopup="menu" aria-expanded={aiMenu !== null}
        disabled={selected === null} title={selected ? undefined : words.label.studio.editPage.newTimeline} onClick={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          setAiMenu(open => (open ? null : { x: box.left, y: box.bottom }));
        }} data-test="timeline-ai-tools"><Brain size={14} aria-hidden="true" />{aiLabels['AI Tools']}</button>}
      <span className="edit-bar-gap" />
      {normalize.menu}
      <button type="button" className="btn btn-quiet" aria-pressed={mixerOpen} onClick={() => setMixerOpen(open => !open)}>{audioText('Mixer')}</button>
      {onExport && <button type="button" className="icon-btn" aria-label={labels.render.quickExport} title={selected ? words.label.studio.render.quickExport : words.label.studio.editPage.newTimeline}
        disabled={selected === null} onClick={exportNow} data-test="quick-export"><Upload size={15} /></button>}
      <button type="button" className="icon-btn" aria-label={labels.editPage.inspector} title={labels.editPage.inspector} aria-pressed={inspectorOpen}
        onClick={() => setInspectorOpen(open => !open)} data-test="toggle-inspector"><SlidersHorizontal size={15} /></button>
    </div>
    {(poolOpen || effectsOpen || markersOpen) && <div className="edit-left">
      {poolOpen && pool}
      {effectsOpen && <Library session={session} onApply={effect => timeline.current?.applyEffect(effect)} />}
      {markersOpen && <MarkerList bridge={bridge} session={session} revision={revision} timeline={selected} media={media} onSeek={timelineMonitor.seek} />}
    </div>}
    <div ref={monitors} className="edit-monitors" data-motion-path={motionPath.shown || undefined}>
      {multicam.on ? pane(multicamControls, selected?.name, words.hint.studio.timeline.empty) : pane(source, sourceMedia?.name, words.hint.studio.loadSource)}
      {pane(timelineMonitor, selected?.name, words.hint.studio.timeline.empty)}
    </div>
    {inspectorOpen && <aside className="edit-inspector" aria-label={labels.editPage.inspector} data-test="inspector-slot">
      <h2 className="overline">{labels.editPage.inspector}</h2>
      <Inspector bridge={bridge} session={session} revision={revision} timeline={selected} media={media} clips={chosenClips} transition={chosenTransition}
        cue={chosenCue} onSpeed={setSpeedClips} frame={timelineState === null ? 0 : timelineMonitor.frame ?? 0} onSeek={timelineMonitor.seek}
        onCurves={openCurves} onFusion={onOpenFusion} />
    </aside>}
    <div className="edit-timeline" onPointerDownCapture={() => onFocus('timeline')} onFocusCapture={() => onFocus('timeline')}>
      <div className="edit-audio-bottom">
      <MulticamClipActions.Provider value={angleActions}><Timeline waitingForMonitor={!!selected && playing !== null && playing !== selected.id} onNewTimeline={() => setCreating(true)}
        ref={timeline}
        timeline={selected}
        media={media}
        bridge={bridge}
        session={session}
        revision={revision}
        frame={timelineState === null ? 0 : timelineMonitor.frame ?? 0}
        playing={timelineState?.playing ?? false}
        onSeek={timelineMonitor.seek}
        source={multicam.on ? null : sourceContext}
        focus={multicam.on ? 'timeline' : focus}
        onSelection={setChosenClips}
        onCopyClips={attributes.copy}
        onClipContext={(id, x, y, channel) => { if (selected?.tracks.some(track => track.kind === 'audio' && track.clips.some(clip => clip.id === id))) setAudioContext({ clip: id, x, y, ...channel }); }}
        onTrackSelect={id => setStripSelection([`track:${id}`])}
        selectedTracks={stripSelection.filter(key => key.startsWith('track:')).map(key => key.slice(6))}
        onTransition={setChosenTransition}
        onCue={onCue}
        onSpeed={setSpeedClips}
        curvesOpen={curvesOpen}
        onCurves={toggleCurves}
        keyTracks={keyTracks}
        retimeControls={retimeControls}
        trackMenuItems={ai === null ? undefined : trackItems}
      /></MulticamClipActions.Provider>
      {mixerOpen && selected && <EditMixer key={`${session}/${selected.id}`} bridge={bridge} session={session} revision={revision} timeline={selected}
        frame={timelineState === null ? 0 : timelineMonitor.frame ?? 0} selected={stripSelection} onSelect={setStripSelection} />}
      </div>
      {curvesOpen && <ClipCurves bridge={bridge} session={session} revision={revision} timeline={selected} media={media} clips={chosenClips}
        frame={timelineState === null ? 0 : timelineMonitor.frame ?? 0} onSeek={timelineMonitor.seek} onClose={closeCurves} />}
    </div>
    {speedClips !== null && selected !== null && <SpeedDialog clips={speedClips} timeline={selected} bridge={bridge} session={session} revision={revision}
      onClose={() => setSpeedClips(null)} />}
    {audioContext && <CoveringMenu menu={{ ...audioContext, label: audioText('Audio clip'), items: [
      ...(audioContext.sourcesOnly ? [] : [...(timeline.current?.clipboardItems(audioContext.clip) ?? []), ...attributes.items(audioContext.clip), normalize.item(audioContext.clip)]),
      ...(audioContext.sourcesOnly ? [] : timeline.current?.multicamItems?.(audioContext.clip) ?? []),
      ...(audioContext.sourcesOnly || ai === null || selected === null ? [] : multicamAiItems(ai, selected.id, audioContext.clip, aiLabels)),
      ...(audioContext.sourcesOnly || ai === null || selected === null ? [] : clipSoundAiItems(ai, selected.id, audioContext.clip, aiLabels)),
      ...channelSources.items(audioContext),
    ] }} onClose={() => setAudioContext(null)} />}
    {aiMenu !== null && ai !== null && selected !== null && <CoveringMenu menu={{ ...aiMenu, label: aiLabels['AI Tools'],
      items: timelineAiItems(ai, selected.id, chosenClips, aiLabels, timeline.current?.marks() ?? null) }} onClose={() => setAiMenu(null)} />}
    {channelSources.problem && <div role="alert">{channelSources.problem}<button type="button" onClick={channelSources.clear}>{audioText('Close')}</button></div>}
    {motionPath.menu}
    {normalize.dialog}
    {attributes.dialog}
    {creating && <NewTimeline media={media} names={timelines.map(each => each.name)} onCreate={create} onClose={() => setCreating(false)} />}
  </div>;
}

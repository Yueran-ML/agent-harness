import { pageState, usePageState } from '../pageState';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { Brain, Clapperboard, PanelLeft, PanelRight, Upload } from 'lucide-react';
import { keyOf } from '../../app/keys';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import { RenameTimeline } from './RenameTimeline';
import { NewTimeline } from './NewTimeline';
import { callEngine, type Bin, type Media, type Monitor, type Timeline as TimelineModel } from '../engine';
import { editingAllowed, inStudio, useStudioKeys } from '../keys';
import { MonitorPane } from '../MonitorPane';
import { BypassButton, useBypassColor } from '../BypassColor';
import { EditButtons } from '../cut/EditButtons';
import { SourceTape, tapeMedia, tapeOf, tapeStep, useTapeGo } from '../cut/SourceTape';
import { SyncBin } from '../cut/SyncBin';
import { nearestCut, type EditAction } from '../timeline/editKeys';
import { Timeline, type TimelineHandle, type TimelineView } from '../timeline/Timeline';
import { useAudioScrubbing } from '../timeline/scrub';
import type { MonitorControls } from '../useMonitor';
import type { ViewerNotice } from '../Viewer';
import { useTimelineLoad } from './useTimelineLoad';
import type { Marks } from '../timeline/snap';
import { Inspector } from '../inspector/Inspector';
import { SpeedDialog } from '../inspector/SpeedDialog';
import { MulticamClipActions } from '../timeline/multicamClip';
import { useMulticamActions } from '../timeline/useMulticamActions';
import { useMulticamText } from '../media/MakeMulticam';
import { MulticamControls } from '../multicam/MulticamControls';
import { useMulticamViewer } from '../multicam/useMulticamViewer';
import { CoveringMenu } from '../color/CoveringMenu';
import { useAiContext } from '../ai/context';
import { timelineAiItems } from '../ai/menus';
import '../ai/ai.css';

const NO_BINS: readonly Bin[] = [];
/** Narrower than this, the Cut page has its buttons without their names, and its pool narrower. */
export const CUT_NARROW_PX = 1100;
/** How high a track is in the upper timeline of the Cut page, which shows the whole of it. */
const OVERVIEW_TRACK_PX = 26;

/**
 * What the one viewer of the Cut page shows: the source clip, the source tape of the bin, the timeline, or the angles of the
 * multicam clip under the playhead of the timeline (the Multicam Viewer, pp. 896–898).
 */
export type ViewerMode = 'source' | 'tape' | 'timeline' | 'multicam';

/**
 * The Cut page, laid out as DaVinci Resolve's: the media pool in its thumbnail view at the top left,
 * one viewer at the top right, which shows the source clip, the source tape (the media of the bin
 * shown in the pool, end to end) or the timeline, the buttons of its edits beneath it, and two
 * timelines at the foot. The upper timeline shows all of it, the lower the part around the playhead;
 * both are views of the same timeline with the same playhead, and clips are moved and trimmed in
 * either. Track 1 (the first video track) is magnetic, as on DaVinci Resolve's Cut page
 * (Reference Manual 20, pp. 509, 584–590): a dragged edge of its clips ripples, a clip moved or
 * deleted leaves no gap, and one dropped on an edit point goes in there; on the tracks above, an
 * edge only resizes its clip and a move only moves it. The seam between two clips rolls.
 *
 * The edits put what the viewer has as its source (its marks, its medium of the tape) on the
 * timeline: Smart Insert at the edit point nearest the playhead, which the lower timeline marks.
 * They leave the viewer as it was, so that the source tape is gone through edit after edit.
 * Quick Export, at the right of the bar, opens the export of the timeline (Ctrl+M is DaVinci
 * Resolve's key of markers, Reference Manual 20, p. 869, and is left unbound).
 *
 * The Sync Bin (pp. 572–575), turned on beside the pool's button, shows in place of the pool the
 * media in sync by source timecode with the clip under the playhead; one clicked is loaded into the
 * viewer at its frame in sync, and Source Overwrite puts it over that clip in sync.
 */
export function CutPage({
  bridge, native, session, revision, pool, media, bins = NO_BINS, bin, timelines, selected, onSelect, source, sourceMedia, timelineMonitor,
  focus, onFocus, noticeOf, onRetry, onProblem, onExport, onTape, onChosenClips,
}: {
  bridge: Pick<EngineBridge, 'call' | 'onEvent' | 'viewRect' | 'viewShow'>;
  native: boolean;
  session: number;
  revision: number;
  /** The media pool, in its thumbnail view. */
  pool: ReactNode;
  media: readonly Media[];
  /** The bins of the pool, and the one that it shows, whose media and those of its bins are the source tape (null for the master bin). */
  bins?: readonly Bin[];
  bin: string | null;
  timelines: readonly TimelineModel[];
  selected: TimelineModel | null;
  onSelect: (timeline: string) => void;
  source: MonitorControls;
  sourceMedia: Media | null;
  timelineMonitor: MonitorControls;
  /** The monitor that the viewer shows: the source monitor shows the source clip and the tape. */
  focus: Monitor;
  onFocus: (monitor: Monitor) => void;
  noticeOf: (monitor: Monitor) => ViewerNotice | null;
  onRetry: () => void;
  onProblem: (said: string, failure: unknown) => void;
  /** Open the export of the timeline, with the In and Out points of the lower timeline. */
  onExport?: (marks: Marks | null) => void;
  /** Told whether the viewer shows the source tape: the medium under its playhead is then chosen in the pool (Reference Manual 20, p. 546). */
  onTape?: (shown: boolean) => void;
  /** Told the selected clips on the timeline whenever they change: the Fusion page opens on the one clip of picture among them. */
  onChosenClips?: (clips: readonly string[]) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.cutPage;
  const page = useRef<HTMLDivElement>(null);
  const detail = useRef<TimelineHandle>(null);
  const keptPage = pageState(bridge, session, 'cut-panels', selected?.id);
  const [poolOpen, setPoolOpen] = usePageState(keptPage, 'poolOpen', true);
  const [syncBinOpen, setSyncBinOpen] = usePageState(keptPage, 'syncBinOpen', false);
  const [inspectorOpen, setInspectorOpen] = usePageState(keptPage, 'inspectorOpen', false);
  const [chosenClips, setChosenClips] = useState<string[]>([]);
  const [chosenTransition, setChosenTransition] = useState<string | null>(null);
  const [chosenCue, setChosenCue] = useState<string | null>(null);
  const [speedClips, setSpeedClips] = useState<string[] | null>(null);
  // The AI items of Timeline Actions (spec of the video AI round, §17.5), on the timeline and the selected clips on it; none where the
  // studio has no AI context.
  const ai = useAiContext();
  const aiLabels = words.label.studio.videoAi;
  const [aiMenu, setAiMenu] = useState<{ x: number; y: number } | null>(null);
  useEffect(() => { setSpeedClips(null); }, [session, selected?.id]);
  const [narrow, setNarrow] = useState(false);
  // Whether the source monitor shows the tape, kept while the viewer shows the timeline, to go back to.
  const [tape, setTape] = useState(false);
  const [view, setView] = useState<TimelineView | null>(null);
  const [creating, setCreating] = useState(false);
  const create = useCallback(async (made: TimelineModel): Promise<string | null> => {
    try {
      const applied = await callEngine(bridge, 'transaction.apply', { ops: [{ op: 'add_timeline', timeline: made }] }, { expectedSession: session });
      const added = applied.names[made.id] ?? applied.done.find(op => op.op === 'add_timeline')?.timeline.id;
      if (added) onSelect(added);
      onFocus('timeline');
      setCreating(false);
      return null;
    } catch (failure) {
      return failure instanceof Error ? failure.message : String(failure);
    }
  }, [bridge, session, onSelect, onFocus]);
  const [multicamOn, setMulticamOn] = useState(false);
  // The Multicam Viewer stays while the timeline beneath is worked on, which takes the focus.
  const mode: ViewerMode = multicamOn ? 'multicam' : focus === 'timeline' ? 'timeline' : tape ? 'tape' : 'source';
  const now = useRef({ onProblem, words, onExport, selected, onChosenClips });
  now.current = { onProblem, words, onExport, selected, onChosenClips };
  useEffect(() => { now.current.onChosenClips?.(chosenClips); }, [chosenClips]);
  // The marks are those of the lower timeline, which takes the keys.
  const exportNow = useCallback(() => {
    const { onExport: open, selected: shown } = now.current;
    if (open && shown !== null) open(detail.current?.marks() ?? null);
  }, []);
  const failed = useCallback((failure: unknown) => now.current.onProblem(now.current.words.hint.studio.failed, failure), []);

  useLayoutEffect(() => {
    const element = page.current;
    if (!element) return undefined;
    const measure = () => {
      const width = element.getBoundingClientRect().width;
      if (width > 0) setNarrow(width < CUT_NARROW_PX);
    };
    measure();
    const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null;
    observer?.observe(element);
    window.addEventListener('resize', measure);
    return () => { observer?.disconnect(); window.removeEventListener('resize', measure); };
  }, []);

  const playing = useTimelineLoad(bridge, selected, timelineMonitor, session, failed);
  const timelineState = timelineMonitor.state?.monitor === 'timeline' && selected !== null && playing === selected.id ? timelineMonitor.state : null;
  // Bypass Color is the timeline monitor's, kept from page to page: shown and turned here too (pp. 550, 672).
  const bypassLoaded = timelineState !== null && timelineMonitor.loaded;
  const bypassColor = useBypassColor({ bridge, session, loaded: bypassLoaded, state: timelineState?.monitor === 'timeline' ? timelineState : null,
    onFailure: failed });
  // Timeline › Audio Scrubbing, Shift+S (p. 731; T18).
  useAudioScrubbing({ bridge, session, loaded: bypassLoaded, state: timelineState?.monitor === 'timeline' ? timelineState : null,
    onFailure: failed });
  // The frame that the timeline monitor shows, which the edits and the indicator of Smart Insert take.
  const frame = timelineState === null ? 0 : timelineMonitor.frame ?? 0;
  const sourceState = source.state?.monitor === 'source' ? source.state : null;
  const sourceFrame = sourceState !== null && sourceMedia !== null && sourceState.media === sourceMedia.id ? source.frame ?? 0 : null;
  const sourceContext = useMemo(() => (sourceMedia === null || sourceFrame === null ? null : { media: sourceMedia, frame: sourceFrame, rate: source.rate }),
    [sourceMedia, sourceFrame, source.rate]);

  // The source tape: the media of the bin shown in the pool and of the bins in it, in its order.
  const binMedia = useMemo(() => tapeMedia(media, bins, bin), [media, bins, bin]);
  useEffect(() => { onTape?.(mode === 'tape'); }, [mode, onTape]);
  useEffect(() => () => onTape?.(false), [onTape]);
  const reel = useMemo(() => tapeOf(binMedia, timelines), [binMedia, timelines]);
  const go = useTapeGo(bridge, sourceState?.media ?? null, failed, session);
  // The Multicam Viewer: shown in the place of the source viewer, its transport the timeline monitor's.
  const multicam = useMulticamViewer({ bridge, session, timeline: timelineState === null ? null : selected,
    state: timelineState?.monitor === 'timeline' ? timelineState : null, frame, onFailure: failed });
  const { setOn: showMulticam } = multicam;
  // Open in Timeline and Match Frame of a clip of the timeline, in its right-click menu and by F, as on the Edit page; the keys of
  // Multicam Cut and Multicam Switch change what the Multicam Viewer is set to change.
  const angleActions = useMulticamActions({ bridge, timelines, media, onSelect, onFocus, onFailure: failed, which: multicam.which });
  useEffect(() => { showMulticam(mode === 'multicam'); }, [mode, showMulticam]);
  const multicamControls = useMemo((): MonitorControls => ({ ...timelineMonitor, monitor: 'source' }), [timelineMonitor]);
  const sayMulticam = useMulticamText();
  const choose = (next: ViewerMode) => {
    setMulticamOn(next === 'multicam');
    if (next === 'timeline') { onFocus('timeline'); return; }
    if (next === 'multicam') { onFocus('source'); return; }
    setTape(next === 'tape'); onFocus('source');
    // The tape begins at the first medium of the bin where the viewer has none of its media.
    if (next === 'tape' && !reel.segments.some(each => each.media.id === sourceState?.media) && reel.segments.length > 0) go(reel.segments[0].media.id, 0, false);
  };
  const perform = useCallback((action: EditAction) => { detail.current?.perform(action); }, []);
  // A medium of the Sync Bin, loaded into the viewer at its frame in sync with the playhead.
  const loadSynced = useCallback((id: string, at: number) => { setTape(false); onFocus('source'); go(id, at, false); }, [onFocus, go]);

  // The keys of the transport go to what the viewer shows; those of editing to the lower timeline.
  const focused = focus === 'source' && mode !== 'multicam' ? source : timelineMonitor;
  useStudioKeys(focused.loaded, focused.context, focused.run);
  const keys = useRef({ mode, reel, loaded: sourceState?.media ?? null, go });
  keys.current = { mode, reel, loaded: sourceState?.media ?? null, go };
  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !inStudio(event.target)) return;
      const key = keyOf(event);
      if (event.target instanceof Element && event.target.closest('.timeline')) return;
      if (!editingAllowed(event.target, key)) return;
      // On the source tape the arrows up and down go to the medium before or after, as they go from edit to edit on a timeline.
      const { mode: shown, reel: strip, loaded, go: to } = keys.current;
      if (shown === 'tape' && !key.ctrl && !key.alt && !key.shift && !key.meta && (key.key === 'ArrowUp' || key.key === 'ArrowDown')) {
        event.preventDefault();
        const next = tapeStep(strip, loaded, key.key === 'ArrowUp' ? -1 : 1);
        if (next !== null && !key.repeat) to(next, 0, false);
        return;
      }
      if (detail.current?.keyDown(key)) event.preventDefault();
    };
    window.addEventListener('keydown', down);
    return () => window.removeEventListener('keydown', down);
  }, [exportNow]);

  const switcher = <div className="monitor-switch" role="group" aria-label={labels.viewerMode}>
    {(['source', 'tape', 'timeline'] as const).map(each => <button key={each} type="button" aria-pressed={mode === each} onClick={() => choose(each)}
      data-test={`viewer-${each}`}>{labels[each]}</button>)}
    <button type="button" aria-pressed={mode === 'multicam'} disabled={timelineState === null && mode !== 'multicam'} onClick={() => choose('multicam')}
      title={timelineState === null && mode !== 'multicam' ? words.label.studio.openTimelineHint : sayMulticam('Show the angles of the multicam clip under the playhead')} data-test="viewer-multicam">{sayMulticam('Multicam')}</button>
  </div>;
  const pane = (controls: MonitorControls, name: string | undefined, hint: string) => <MonitorPane controls={controls} sourceMedia={sourceMedia} bridge={bridge} native={native}
    active notice={noticeOf(controls.monitor)} onRetry={onRetry} focused={focus === controls.monitor}
    hidden={(mode === 'multicam' ? controls.monitor !== 'source' : focus !== controls.monitor) || speedClips !== null}
    onFocus={onFocus} name={name} hint={hint} switcher={switcher}
    tools={controls.monitor === 'timeline' ? <BypassButton className="monitor-bypass" bypass={bypassColor.bypass} disabled={!bypassLoaded}
      label={words.label.studio.colorPage.bypass} onToggle={bypassColor.toggleBypass} /> : undefined}
    footer={controls.monitor === 'source' && mode === 'multicam' ? <MulticamControls viewer={multicam} /> : undefined} />;
  const shown = view && view.scale > 0 ? { from: Math.max(0, view.left / view.scale), to: (view.left + view.width) / view.scale } : null;
  const indicator = selected !== null ? nearestCut(selected, frame) : null;
  const common = {
    timeline: selected, media, bridge, session, revision, frame, playing: timelineState?.playing ?? false, onSeek: timelineMonitor.seek,
    source: sourceContext, focus, cut: true,
    onSelection: setChosenClips, onTransition: setChosenTransition, onCue: setChosenCue, onSpeed: setSpeedClips,
  };

  return <div ref={page} className="studio-body cut-page" data-narrow={narrow || undefined} data-pool={poolOpen || undefined} data-inspector={inspectorOpen || undefined} data-mode={mode} data-test="cut-page">
    <div className="cut-bar">
      <button type="button" className="icon-btn" aria-label={words.label.studio.pool} title={words.label.studio.pool} aria-pressed={poolOpen}
        onClick={() => setPoolOpen(open => !open)} data-test="toggle-pool"><PanelLeft size={15} /></button>
      <button type="button" className="icon-btn" aria-label={labels.syncBin} title={words.hint.studio.cutPage.syncBin}
        aria-pressed={syncBinOpen} onClick={() => { setSyncBinOpen(open => !open); setPoolOpen(true); }} data-test="toggle-sync-bin">
        <Clapperboard size={15} />
      </button>
      <select className="field edit-timelines" aria-label={words.label.studio.timeline.title} value={selected?.id ?? ''} disabled={timelines.length === 0}
        onChange={event => { if (event.target.value) { onSelect(event.target.value); onFocus('timeline'); event.currentTarget.blur(); } }} data-test="timeline-picker">
        {timelines.length === 0 && <option value="">{words.label.studio.editPage.noTimeline}</option>}
        {timelines.map(each => <option key={each.id} value={each.id}>{each.name}</option>)}
      </select>
      {selected && playing !== selected.id && <button type="button" className="btn btn-quiet" onClick={() => {
          void callEngine(bridge, 'transport.load', { monitor: 'timeline', timeline: selected.id }, { expectedSession: session })
            .catch(failure => now.current.onProblem(now.current.words.hint.studio.failed, failure));
        }}>{words.label.studio.reloadMonitor}</button>}
        <button type="button" className="btn btn-quiet" onClick={() => setCreating(true)} data-test="new-timeline">{words.label.studio.editPage.newTimeline}</button>
      {selected && <RenameTimeline key={selected.id} timeline={selected} bridge={bridge} session={session} revision={revision} />}
      {selected && <button type="button" className="btn btn-quiet" onClick={() => {
        if (window.confirm(selected.name + '\n' + words.label.studio.media.confirmTimeline)) void callEngine(bridge, 'transaction.apply', {
          revision, ops: [{ op: 'remove_timeline', id: selected.id }],
        }, { expectedSession: session }).catch(failed);
      }}>{words.label.studio.media.removeTimeline}</button>}
      {creating && <NewTimeline media={media} names={timelines.map(each => each.name)} onCreate={create} onClose={() => setCreating(false)} />}
      {ai !== null && <button type="button" className="btn btn-quiet ai-menu-button" aria-haspopup="menu" aria-expanded={aiMenu !== null}
        disabled={selected === null} title={selected ? undefined : words.label.studio.editPage.newTimeline} onClick={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          setAiMenu(open => (open ? null : { x: box.left, y: box.bottom }));
        }} data-test="timeline-ai-tools"><Brain size={14} aria-hidden="true" />{aiLabels['AI Tools']}</button>}
      <span className="edit-bar-gap" />
      <button type="button" className="icon-btn" aria-label={words.label.studio.editPage.inspector} aria-pressed={inspectorOpen}
        onClick={() => setInspectorOpen(open => !open)} data-test="toggle-inspector"><PanelRight size={15} /></button>
      {onExport && <button type="button" className="icon-btn" aria-label={words.label.studio.render.quickExport}
        title={selected ? words.label.studio.render.quickExport : words.label.studio.editPage.newTimeline} disabled={selected === null} onClick={exportNow} data-test="quick-export">
        <Upload size={15} />
      </button>}
    </div>
    {poolOpen && <div className="cut-left">{syncBinOpen
      ? <SyncBin key={selected?.id ?? session} onBack={() => setSyncBinOpen(false)} bridge={bridge} session={session} revision={revision} timeline={selected?.id ?? null} frame={frame} media={media}
        loaded={sourceState?.media ?? null} onLoad={loadSynced} onFailure={failed} />
      : pool}</div>}
    <div className="cut-viewer">
      {mode === 'multicam' ? pane(multicamControls, selected?.name, words.hint.studio.timeline.empty) : pane(source, sourceMedia?.name, words.hint.studio.loadSource)}
      {pane(timelineMonitor, selected?.name, words.hint.studio.timeline.empty)}
      {mode === 'tape' && <SourceTape tape={reel} loaded={sourceState?.media ?? null} frame={sourceState === null ? null : source.frame} onGo={go} />}
      <EditButtons onAction={perform} timeline={selected !== null} source={sourceContext !== null} />
    </div>
    <div className="cut-timelines" onPointerDownCapture={() => onFocus('timeline')} onFocusCapture={() => onFocus('timeline')}>
      <MulticamClipActions.Provider value={angleActions}>
      <Timeline {...common} waitingForMonitor={!!selected && playing !== null && playing !== selected.id} overview trackHeight={OVERVIEW_TRACK_PX} detail={shown} label={labels.overview} />
      <Timeline {...common} waitingForMonitor={!!selected && playing !== null && playing !== selected.id} onNewTimeline={() => setCreating(true)} ref={detail} center indicator={indicator} onView={setView} label={labels.detail} />
      </MulticamClipActions.Provider>
    </div>
    {inspectorOpen && <aside className="edit-inspector cut-inspector" aria-label={words.label.studio.editPage.inspector}>
      <h2 className="overline">{words.label.studio.editPage.inspector}</h2>
      <Inspector bridge={bridge} session={session} revision={revision} timeline={selected} media={media} clips={chosenClips}
        transition={chosenTransition} cue={chosenCue} onSpeed={setSpeedClips} frame={frame} onSeek={timelineMonitor.seek} />
    </aside>}
    {speedClips !== null && selected && <SpeedDialog key={JSON.stringify([session, selected.id, speedClips])} clips={speedClips} timeline={selected}
      bridge={bridge} session={session} revision={revision} onClose={() => setSpeedClips(null)} />}
    {aiMenu !== null && ai !== null && selected !== null && <CoveringMenu menu={{ ...aiMenu, label: aiLabels['AI Tools'],
      items: timelineAiItems(ai, selected.id, chosenClips, aiLabels, detail.current?.marks() ?? null) }} onClose={() => setAiMenu(null)} />}
  </div>;
}

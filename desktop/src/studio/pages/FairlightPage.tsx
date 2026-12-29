import { AutomationToolbar } from '../fairlight/AutomationToolbar';
import { AutomationTouchProvider } from '../fairlight/AutomationTouch';
import { ownerKey, type AutomationTarget } from '../fairlight/automation';
import { useFailureText, useFairlightText } from '../fairlight/words';
import { useCallback, useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import type { EngineBridge } from '../../bridge';
import { keyOf } from '../../app/keys';
import { Sheet } from '../../app/Sheet';
import { onMac } from '../../app/system';
import { Separator } from '../fairlight/Separator';
import { CoveringMenu } from '../color/CoveringMenu';
import { callEngine, type Media, type Op, type Timeline as TimelineModel } from '../engine';
import { TrackGroups, TrackGroupsProvider } from '../fairlight/TrackGroups';
import { editingAllowed, inStudio, useStudioKeys } from '../keys';
import { MonitorPane } from '../MonitorPane';
import { clipName } from '../timecode';
import { clipOf } from '../timeline/markers';
import type { MonitorControls } from '../useMonitor';
import { parameterLabel } from '../fairlight/parameterLabel';
import { Viewer, type ViewerNotice } from '../Viewer';
import { useTimelineLoad } from './useTimelineLoad';
import type { TimelineHandle } from '../timeline/Timeline';
import { useAudioScrubbing } from '../timeline/scrub';
import { SpeedDialog } from '../inspector/SpeedDialog';
import { useNormalizeAudio } from '../inspector/NormalizeDialog';
import { useClipAttributes } from '../inspector/ClipAttributes';
import { useChannelSourceMenu, type AudioClipContext } from '../inspector/ChannelSourceMenu';
import { Toolbar } from '../fairlight/Toolbar';
import { Monitoring, STANDARDS, reading, standardLabel } from '../fairlight/Monitoring';
import { FairlightTimeline, queuedEdit } from '../fairlight/FairlightTimeline';
import { useCommit } from '../inspector/useCommit';
import type { Change as FairlightChange } from '../timeline/commands';
import { IndexTracks } from '../fairlight/IndexTracks';
import { Inspector } from '../fairlight/Inspector';
import { EffectsLibrary, AUDIO_EFFECT_DRAG, AUDIO_EFFECTS } from '../fairlight/EffectsLibrary';
import { LevelMatcher, type CapturedProfile, type LevelMatcherHandle } from '../fairlight/LevelMatcher';
import { useAudioReadings } from '../fairlight/audioReadings';
import { useFairlightView } from '../fairlight/viewState';
import { FairlightTransport } from '../fairlight/FairlightTransport';
import type { Marks } from '../timeline/snap';
import { Mixer } from '../fairlight/Mixer';
import { analysisStandardId } from '../audio/mixerModel';
import { mixerOrder, moveMixerItems, useMixerLayout } from '../audio/mixerLayout';
import { Brain, Ellipsis } from 'lucide-react';
import { useWords } from '../../app/locale';
import { useAiContext } from '../ai/context';
import { aiToolsMenu, fairlightAiItems } from '../ai/menus';
import { useShellWords } from '../ai/shellWords';
import { PanTracker } from '../fairlight/ai/PanTracker';
import '../fairlight/fairlight.css';
import '../ai/ai.css';

interface Props {
  bridge: Pick<EngineBridge, 'call' | 'onEvent' | 'viewRect' | 'viewShow'>; native: boolean; session: number; revision: number;
  pool: ReactNode; media: readonly Media[]; timelines: readonly TimelineModel[]; selected: TimelineModel | null;
  onSelect: (id: string) => void; timelineMonitor: MonitorControls; noticeOf: (monitor: 'timeline') => ViewerNotice | null;
  onRetry: () => void; onProblem: (said: string, failure: unknown) => void;
  /** T21 supplies Mixer/ChannelStrip; T22 supplies Groups/routing; T23 supplies automation. */
  mixer?: ReactNode; groups?: ReactNode;
}
/** A new session/timeline owns new async jobs and selection, while its view state survives page switches. */
export function FairlightPage(props: Props) { return <FairlightProfiles key={props.session} {...props} />; }
function FairlightProfiles(props: Props) {
  const [profile, setProfile] = useState<CapturedProfile | null>(null);
  return <FairlightSession key={props.selected?.id ?? ''} {...props} profile={profile} onCapture={setProfile} />;
}
interface ProfileProps { profile: CapturedProfile | null; onCapture: (value: CapturedProfile) => void }
function FairlightSession({ bridge, native, session, revision, pool, media, timelines, selected, onSelect, timelineMonitor, noticeOf, onRetry, onProblem, mixer, groups, profile, onCapture }: Props & ProfileProps) {
  const t = useFairlightText(), failure = useFailureText();
  const [view, update, reset] = useFairlightView(bridge, session, selected?.id ?? '');
  const [mixerLayout, setMixerLayout] = useMixerLayout(bridge, session, selected?.id ?? '');
  const timeline = useRef<TimelineHandle>(null);
  const matcher = useRef<LevelMatcherHandle>(null);
  const [matching, setMatching] = useState(false);
  const [clips, setClips] = useState<string[]>([]); const [track, setTrack] = useState<string | null>(null);
  const [transition, setTransition] = useState<string | null>(null);
  // The In and Out of the timeline, which Range In and Range Out set and show.
  const [marks, setMarks] = useState<Marks>({ in: null, out: null });
  const normalize = useNormalizeAudio({ bridge, session, media, revision, timeline: selected, selection: clips, commands: () => timeline.current });
  const attributes = useClipAttributes({ bridge, session, revision, timeline: selected, selection: clips });
  const channelSources = useChannelSourceMenu({ bridge, session, revision, timeline: selected, media });
  const [stripSelection, setStripSelection] = useState<string[]>([]);
  const chooseStrips = (keys: string[]) => { timeline.current?.clearTransition(); setStripSelection(keys); setTrack(keys.find(key => key.startsWith('track:'))?.slice(6) ?? null); };
  const chooseTrack = (id: string) => chooseStrips([`track:${id}`]);
  const [speed, setSpeed] = useState<string[] | null>(null);
  const [cinema, setCinema] = useState(false);
  useEffect(() => {
    if (!cinema) return;
    const leave = (event: KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return;
      if (event.key !== 'Escape' || document.querySelector('dialog[open]')) return;
      event.preventDefault();
      event.stopPropagation();
      setCinema(false);
    };
    window.addEventListener('keydown', leave, true);
    return () => window.removeEventListener('keydown', leave, true);
  }, [cinema]);
  const [context, setContext] = useState<AudioClipContext | null>(null);
  const [analysisClips, setAnalysisClips] = useState<string[] | null>(null);
  const [analysisStandard, setAnalysisStandard] = useState('ebu_r128');
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => bridge.onEvent?.(event => {
    if (event.kind !== 'notification' || event.session !== session || event.method !== 'automation.written') return;
    const pass = event.params as import('../engine').AutomationWritten;
    if (!selected || pass.timeline !== selected.id || !pass.failed?.length) return;
    const failures = pass.failed.map(item => {
      const owner = 'track' in item ? selected.tracks.find(x => x.id === item.track) : 'bus' in item
        ? selected.buses?.find(x => x.id === item.bus) : 'vca' in item ? selected.vcas?.find(x => x.id === item.vca) : null;
      const path = owner && item.path ? parameterLabel(selected, item as import('../engine').LanesOf, item.path, t) : item.path;
      return [owner?.name, path, item.reason].filter(Boolean).join(' · ');
    });
    setProblem(t('Automation could not be written') + ' · ' + failures.join(', '));
  }), [bridge, session, selected, t]);
  const now = useRef({ revision, selected, onProblem }); now.current = { revision, selected, onProblem };
  const { commit, refusal } = useCommit({ bridge, revision, session, timeline: selected });
  useEffect(() => { if (refusal) setProblem(refusal.text); }, [refusal]);
  const edit = useCallback((ops: Op[] | Record<string, unknown>[]) => {
    if (!ops.length || !selected) return;
    return commit(queuedEdit(selected, ops as FairlightChange[]));
  }, [commit, selected]);
  const playing = useTimelineLoad(bridge, selected, timelineMonitor, session, failure => now.current.onProblem(t('Could not load the Fairlight timeline.'), failure));
  const state = selected && playing === selected.id && timelineMonitor.state?.monitor === 'timeline' ? timelineMonitor.state : null;
  const audio = useAudioReadings(bridge, session, selected?.id ?? null, view.meters || view.mixer);
  useStudioKeys(timelineMonitor.loaded, timelineMonitor.context, timelineMonitor.run);
  useAudioScrubbing({ bridge, session, loaded: Boolean(state && timelineMonitor.loaded), state, onFailure: failure => now.current.onProblem(t('Could not change audio scrubbing.'), failure) });
  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return;
      if (event.defaultPrevented || !inStudio(event.target)) return;
      const key = keyOf(event); if (!editingAllowed(event.target, key)) return;
      if (event.key === 'F4' && view.automation && selected) { event.preventDefault();
        const keys=stripSelection.filter(k=>k.startsWith('track:'));const targets=keys.length?keys:selected.tracks.filter(t=>t.kind==='audio').map(t=>`track:${t.id}`);
        update({lanePaths:{...view.lanePaths,...Object.fromEntries(targets.map(key=>[key,view.lanePaths[key]?'':view.lastLanePaths[key]??'fader_db']))}});
      }
      else if (event.key === 'Escape') { setCinema(false); setContext(null); }
      // P or Ctrl+F; on a Mac ⌘F, or the Control key with F, but not ⌃⌘F, which is the window's own full screen there.
      else if ((!key.ctrl && !key.alt && !key.shift && !key.meta && event.key.toLowerCase() === 'p') || ((onMac() ? key.ctrl !== key.meta : key.ctrl && !key.meta) && !key.alt && !key.shift && event.key.toLowerCase() === 'f')) { event.preventDefault(); setCinema(old => !old); }
      else if (!(event.target instanceof Element && event.target.closest('.timeline')) && timeline.current?.keyDown(key)) event.preventDefault();
    };
    window.addEventListener('keydown', down); return () => window.removeEventListener('keydown', down);
  }, [view, update, selected, stripSelection]);
  const playbackQueue = useRef(Promise.resolve());
  useEffect(() => {
    if (!selected || playing !== selected.id) return;
    let live = true;
    playbackQueue.current = playbackQueue.current.then(async()=>{try { await callEngine(bridge,'automation.playback',{timeline:selected.id,on:view.automation},{expectedSession:session}); } catch(e){if(live){setProblem(failure(e));update({automation:state?.automation_playback??true});}}});
    return ()=>{live=false;};
  },[bridge,session,selected?.id,playing,view.automation]);
  useEffect(()=>()=>{
    if (!selected) return;
    playbackQueue.current=playbackQueue.current.then(async()=>{
      try { await callEngine(bridge,'automation.record',{timeline:selected.id,on:false},{expectedSession:session}); await callEngine(bridge,'automation.playback',{timeline:selected.id,on:true},{expectedSession:session}); } catch { /* A replaced engine session or unloaded timeline already resets recording and playback. */ }
    });
  },[bridge,session,selected?.id]);
  const showAutomation=(target:AutomationTarget)=>{const key=ownerKey(target.of);update({automation:true,lanePaths:{...view.lanePaths,[key]:target.path},lastLanePaths:{...view.lastLanePaths,[key]:target.path}});};
  /**
   * Track Waveform Zoom of a clip's right-click menu (Reference Manual 20, p. 3671): the waveform of
   * its track, or of the selected tracks where its track is one, made higher, lower or as it was.
   */
  const trackWaveformMenu = (clip: string) => {
    const owner = selected?.tracks.find(each => each.kind !== 'subtitle' && each.clips.some(item => item.id === clip))?.id;
    const chosen = stripSelection.filter(key => key.startsWith('track:')).map(key => key.slice(6));
    const targets = owner === undefined ? [] : chosen.includes(owner) ? chosen : [owner];
    const zoom = (factor: number | null) => update(old => ({ trackWaveform: { ...old.trackWaveform, ...Object.fromEntries(targets.map(id =>
      [id, factor === null ? 1 : Math.max(1, Math.min(16, (old.trackWaveform[id] ?? 1) * factor))])) } }));
    return { id: 'track-waveform-zoom', label: t('Track Waveform Zoom'), disabled: !targets.length, items: [
      { id: 'waveform-increase', label: t('Zoom Increase Height'), run: () => zoom(1.25) },
      { id: 'waveform-decrease', label: t('Zoom Decrease Height'), run: () => zoom(0.8) },
      { id: 'waveform-reset', label: t('Reset'), run: () => zoom(null) },
    ] };
  };
  const soundClips = clips.filter(id => selected?.tracks.some(track => track.kind === 'audio' && track.clips.some(clip => clip.id === id)));
  // The AI tools of the page (spec of the video AI round, §17.5 and §14.7): IntelliCut and the AI items of the timeline, in the footer
  // and in a clip's right click; and the Tracker Controls of Audio Panning to Video along the lower edge of the viewer, shown by Show
  // Tracker Controls of the viewer's tools menu, on the audio track chosen. None where the studio has no AI context.
  const ai = useAiContext();
  const words = useWords();
  const aiLabels = words.label.studio.videoAi;
  const viewerOptions = words.label.studio.colorPage.viewerOptions;
  const shellWords = useShellWords();
  const [trackerShown, setTrackerShown] = useState(false);
  const [viewerMenu, setViewerMenu] = useState<{ x: number; y: number } | null>(null);
  const [aiMenu, setAiMenu] = useState<{ x: number; y: number } | null>(null);
  const panTrack = track !== null && selected?.tracks.some(each => each.id === track && each.kind === 'audio') ? track : null;
  const viewerTools = ai === null || !selected ? undefined : <div className="fairlight-viewer-ai" data-test="fairlight-viewer-ai">
    {trackerShown && <PanTracker ctx={ai} timeline={selected.id} track={panTrack} frame={state ? timelineMonitor.frame ?? 0 : 0}
      range={marks.in !== null && marks.out !== null ? [marks.in, marks.out] : null} />}
    <button type="button" className="icon-btn fairlight-viewer-tools" aria-label={viewerOptions} title={viewerOptions} aria-haspopup="menu"
      aria-expanded={viewerMenu !== null} onClick={(event) => {
        const box = event.currentTarget.getBoundingClientRect();
        setViewerMenu(open => (open ? null : { x: box.left, y: box.bottom }));
      }} data-test="fairlight-viewer-tools"><Ellipsis size={14} /></button>
  </div>;
  const viewer = <MonitorPane bridge={bridge} native={native} active={cinema || (view.viewer && view.meters)} controls={timelineMonitor} notice={noticeOf('timeline')} onRetry={onRetry}
    footer={viewerTools} />;
  const showLeft = view.pool || view.index || view.effects || view.groups;
  // A clip of the analysis is named as the timeline shows it, not by its id.
  const nameOfClip = (id: string) => {
    const found = selected ? clipOf(selected, id) : null;
    return (found && clipName(found.clip, media)) ?? t('Audio clip');
  };
  const unavailable = noticeOf('timeline');
  const content = <div className="studio-body fairlight-page" data-test="fairlight-page" style={{ '--fairlight-left': `${showLeft ? view.leftWidth : 0}px`, '--fairlight-right': `${view.inspector ? view.rightWidth : 0}px` } as CSSProperties}>
    <Toolbar view={view} update={update} reset={reset} timelines={timelines} selected={selected?.id ?? null} onSelect={onSelect} />
    {selected && <AutomationToolbar bridge={bridge} session={session} timeline={selected} view={view} update={update} recording={state?.recording??false} selected={stripSelection} frame={state?timelineMonitor.frame??0:0} onEdit={ops=>void edit(ops as Record<string,unknown>[])} onFailure={e=>setProblem(failure(e))} onToggle={()=>update({automation:!view.automation})} marks={()=>timeline.current?.marks()??{in:null,out:null}}/>}
    {(problem || audio.problem) && <p role="alert">{problem ?? audio.problem}<button type="button" onClick={() => { if (problem) setProblem(null); else audio.dismiss(); }}>{t('Dismiss')}</button></p>}
    {view.meters && selected && <div className="fairlight-monitoring-wrap" style={{ height: view.monitoringHeight }}>
      <Monitoring timeline={selected} meters={audio.readings} layout={mixerLayout} view={view.monitoring} onView={monitoring=>update({monitoring})} onAction={action => void audio.action(action)} onResetPeaks={() => void audio.resetPeaks()}
        onPatch={patch => void edit([{ op: 'set_timeline_audio', timeline: selected.id, patch }])} viewer={view.viewer && !cinema ? viewer : undefined} />
      <Separator label={t('Monitoring height')} value={view.monitoringHeight} min={150} max={500} onChange={monitoringHeight => update({ monitoringHeight })} />
    </div>}
    <main className="fairlight-workspace">
      {showLeft && <aside className="fairlight-left">{view.pool && pool}{view.effects && <EffectsLibrary />}
        {view.index && selected && <IndexTracks automation={view.automation} timeline={selected} hidden={view.hidden} onHidden={hidden => update({ hidden })} onSelect={chooseTrack} layout={mixerLayout} onReorder={(keys, before) => setMixerLayout({ order: moveMixerItems(mixerOrder(selected, mixerLayout), keys, before) })}
          selection={stripSelection.filter(key => key.startsWith('track:')).map(key => key.slice(6))} onSelection={ids => chooseStrips(ids.map(id => `track:${id}`))} onEdit={ops => void edit(ops as Record<string, unknown>[])} />}
        {view.groups && (groups ?? <TrackGroups />)}
      </aside>}
      {showLeft && <Separator label={t('Left panel width')} vertical value={view.leftWidth} min={220} max={700} onChange={leftWidth => update({ leftWidth })} />}
      <div className="fairlight-center" onDragOverCapture={event => {
        if (!event.dataTransfer.types.includes(AUDIO_EFFECT_DRAG) || !(event.target instanceof Element) || event.target.closest('.audio-mixer')) return;
        const id = event.target.closest<HTMLElement>('[data-track]')?.dataset.track;
        const track = selected?.tracks.find(each => each.id === id);
        const allowed = track?.kind === 'audio' && !track.locked && (!!event.target.closest('[data-clip]') || (track.strip?.inserts.length ?? 0) < 6);
        event.preventDefault(); event.stopPropagation();
        event.dataTransfer.dropEffect = allowed ? 'copy' : 'none';
        if (!allowed) setProblem(words.label.studio.audioDropBlocked);
      }}
        onDropCapture={event => {
          const effect = event.dataTransfer.getData(AUDIO_EFFECT_DRAG); if (!AUDIO_EFFECTS.some(([id]) => id === effect) || !selected) return;
          const target = event.target instanceof Element ? event.target : null;
          if (target?.closest('.audio-mixer')) return;
          event.preventDefault(); event.stopPropagation();
          const trackId = target?.closest<HTMLElement>('[data-track]')?.dataset.track; const targetTrack = selected.tracks.find(each => each.id === trackId);
          if (targetTrack?.kind !== 'audio' || targetTrack.locked) { setProblem(words.label.studio.audioDropBlocked); return; }
          const clip = target?.closest<HTMLElement>('[data-clip]')?.dataset.clip;
          const targets = clip ? (clips.includes(clip) ? clips : [clip]).filter(id => selected.tracks.some(track => track.kind === 'audio' && !track.locked && track.clips.some(c => c.id === id))).map(clip => ({ clip })) : [{ track: trackId }];
          if (!clip && (targetTrack.strip?.inserts.length ?? 0) >= 6) { setProblem(words.label.studio.audioDropBlocked); return; }
          void edit(targets.map(of => ({ op: 'add_insert', timeline: selected.id, of, insert: { on: true, effect: { kind: effect } } })));
        }}>
        {selected && <FairlightTransport bridge={bridge} session={session} monitor={timelineMonitor} marks={marks}
          onMark={edge => { timeline.current?.perform({ kind: 'mark', edge }); }} onFailure={error => setProblem(failure(error))} />}
        {!selected && (unavailable && unavailable.kind !== 'browser'
          ? <Viewer bridge={bridge} native={false} active={false} notice={unavailable} onRetry={onRetry} monitor="timeline" />
          : <p role="status">{t('Create a timeline on the Edit page to start working with audio.')}</p>)}
        {selected && <FairlightTimeline submit={commit} ref={timeline} onMarks={setMarks} timeline={selected} bridge={bridge} session={session} revision={revision} media={media}
          frame={state ? timelineMonitor.frame ?? 0 : 0} playing={state?.playing ?? false} onSeek={timelineMonitor.seek}
          onSelection={setClips} onTransition={setTransition} onTrackSelect={chooseTrack} onTracksSelect={ids => chooseStrips(ids.map(id => `track:${id}`))} meters={audio.readings} selectedTracks={stripSelection.filter(key => key.startsWith('track:')).map(key => key.slice(6))} onSpeed={setSpeed} view={view} update={update}
          onCopyClips={attributes.copy} onClipContext={(id, x, y, channel) => { if (selected?.tracks.some(track => track.kind === 'audio' && track.clips.some(clip => clip.id === id))) setContext({ clip: id, x, y, ...channel }); }} />}
        {view.mixer && selected && <><Separator label={t('Mixer height')} direction={-1} value={view.mixerHeight} min={180} max={500} onChange={mixerHeight => update({ mixerHeight })} />
          <section className="fairlight-mixer-slot" aria-label={t('Mixer')} style={{ height: view.mixerHeight }}>{mixer ?? (selected && <Mixer bridge={bridge} session={session} revision={revision}
            timeline={selected} frame={state ? timelineMonitor.frame ?? 0 : 0} meters={audio.readings} selected={stripSelection} onSelect={chooseStrips} />)}</section></>}
      </div>
      {view.inspector && selected && <><Separator label={t('Inspector width')} vertical direction={-1} value={view.rightWidth} min={240} max={600} onChange={rightWidth => update({ rightWidth })} />
        <Inspector bridge={bridge} session={session} revision={revision} timeline={selected} media={media} clips={clips} track={track} transition={transition} onEdit={ops => void edit(ops as Record<string, unknown>[])}
          frame={state ? timelineMonitor.frame ?? 0 : 0} onSeek={timelineMonitor.seek} onSpeed={setSpeed} /></>}
    </main>
    <footer className="fairlight-footer"><button type="button" aria-pressed={view.viewer} disabled={!view.meters} title={!view.meters ? words.label.studio.openMetersHint : undefined} onClick={() => update({ viewer: !view.viewer })}>{t('Viewer')}</button>
      {normalize.menu}
      <button type="button" onClick={() => setCinema(old => !old)}>{t('Cinema viewer')}</button>
      {ai !== null && selected && <button type="button" className="ai-menu-button" aria-haspopup="menu" aria-expanded={aiMenu !== null} onClick={(event) => {
        const box = event.currentTarget.getBoundingClientRect();
        setAiMenu(open => (open ? null : { x: box.left, y: box.top }));
      }} data-test="fairlight-ai-tools"><Brain size={13} aria-hidden="true" />{aiLabels['AI Tools']}</button>}
      {selected && <LevelMatcher ref={matcher} key={`${session}/${selected.id}`} bridge={bridge} session={session} timeline={selected} media={media} revision={revision} clips={soundClips} profile={profile} onCapture={onCapture} onPending={setMatching} />}
    </footer>
    {context && <CoveringMenu onClose={() => setContext(null)} menu={{ ...context, label: t('Audio clip'), items: [...(context.sourcesOnly ? [] : [
      ...(timeline.current?.clipboardItems(context.clip) ?? []), ...attributes.items(context.clip),
      normalize.item(context.clip),
      { id: 'analyze-audio', label: t('Analyze Audio Level'), run: () => setAnalysisClips(soundClips.includes(context.clip) ? soundClips : [context.clip]) },
      { id: 'capture-level', label: t('Capture Level Profile'), disabled: matching, run: () => matcher.current?.capture(context.clip) },
      { id: 'apply-level', label: t('Apply Level Profile'), disabled: !profile || matching,
        run: () => matcher.current?.apply(soundClips.includes(context.clip) ? soundClips : [context.clip]) },
      trackWaveformMenu(context.clip),
      ...(ai === null || !selected ? [] : aiToolsMenu(fairlightAiItems(ai, selected.id, soundClips.includes(context.clip) ? soundClips : [context.clip], aiLabels, marks),
        aiLabels)),
    ]), ...channelSources.items(context), ...(context.sourcesOnly ? [] : [{ id: 'close', label: t('Close') }]),
    ] }} />}
    {aiMenu !== null && ai !== null && selected && <CoveringMenu onClose={() => setAiMenu(null)} menu={{ ...aiMenu, label: aiLabels['AI Tools'],
      items: fairlightAiItems(ai, selected.id, soundClips, aiLabels, marks, track) }} />}
    {viewerMenu !== null && <CoveringMenu onClose={() => setViewerMenu(null)} menu={{ ...viewerMenu, label: viewerOptions, items: [
      { id: 'show-tracker-controls', label: shellWords.labels['Show Tracker Controls'], checked: trackerShown, run: () => setTrackerShown(on => !on) },
    ] }} />}
    {channelSources.problem && <div role="alert">{channelSources.problem}<button type="button" onClick={channelSources.clear}>{t('Close')}</button></div>}
    {normalize.dialog}
    {attributes.dialog}
    {analysisClips && <Sheet title={t('Analyze Audio Level')} onClose={() => { audio.cancel(); setAnalysisClips(null); }}>
      <div className="fairlight-analysis"><select aria-label={t('Analysis standard')} value={analysisStandard} onChange={event => setAnalysisStandard(event.target.value)}>{STANDARDS.map(([id, label]) => <option key={id} value={id}>{standardLabel(label, t)}</option>)}</select>
      <button type="button" disabled={audio.pending} onClick={() => void audio.analyze(analysisClips, analysisStandardId(analysisStandard))}>{t('Analyze')}</button>
      {audio.pending && <button type="button" onClick={audio.cancel}>{t('Cancel analysis')}</button>}
      <button type="button" data-first onClick={() => { audio.cancel(); setAnalysisClips(null); }}>{t('Close analysis')}</button>
      {audio.problem && <p role="alert">{audio.problem}</p>}
      {audio.analysis?.state === 'running' && <p role="status">{audio.analysis.done.toFixed(1)} / {audio.analysis.total.toFixed(1)} s</p>}
      {audio.analysis?.state === 'failed' && <p role="alert">{audio.analysis.message}</p>}
      {audio.analysis?.state === 'cancelled' && <p role="status">{t('Canceled')}</p>}
      {audio.analysis?.state === 'done' && audio.analysis.method === 'audio.analyze' && <table><caption>{t('Target')}: {reading(audio.analysis.level, 'LUFS')}</caption><tbody>{audio.analysis.results.map((result, index) => <tr key={index} data-verdict={result.verdict ?? undefined}>
        <th>{'clip' in result.target ? nameOfClip(result.target.clip) : ''}</th><td>I {reading(result.integrated, 'LUFS')}</td><td>LRA {reading(result.range, 'LU')}</td><td>TP {reading(result.true_peak, 'dBTP')}</td>
      </tr>)}</tbody></table>}
      </div>
    </Sheet>}
    {cinema && createPortal(<div className="fairlight-cinema" data-studio-portal="">{viewer}<button type="button" onClick={() => setCinema(false)}>{t('Exit cinema')}</button></div>, document.body)}
    {speed && selected && <SpeedDialog bridge={bridge} session={session} revision={revision} timeline={selected} clips={speed} onClose={() => setSpeed(null)} />}
  </div>;
  return selected ? <TrackGroupsProvider bridge={bridge} session={session} revision={revision} timeline={selected} selected={stripSelection.filter(key=>key.startsWith('track:')).map(key=>key.slice(6))} select={ids=>chooseStrips(ids.map(id=>`track:${id}`))}><AutomationTouchProvider bridge={bridge} session={session} revision={revision} timeline={selected} enabled={view.automation} recording={state?.recording??false} playing={state?.playing??false} read={state?.all_read??false} show={showAutomation} onFailure={e=>setProblem(failure(e))}>{content}</AutomationTouchProvider></TrackGroupsProvider> : content;
}

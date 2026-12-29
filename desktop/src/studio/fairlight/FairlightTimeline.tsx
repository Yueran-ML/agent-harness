import { AudioProblem } from '../fairlight/AudioProblem';
import { keyOf, type Key } from '../../app/keys';
import { editingAllowed } from '../keys';
import { onMac, shortcutOf } from '../../app/system';
import { contextClick } from '../clicks';
import { stepFactor, wheelSteps, wheelTurn } from '../wheel';
import { useFairlightText } from './words';
import { useTrackGroups } from './TrackGroups';
import { useCallback, useEffect, useMemo, useRef, useImperativeHandle, type ComponentProps, type SetStateAction } from 'react';
import { duration, HEADER_WIDTH, RULER_HEIGHT } from '../timeline/geometry';
import { Timeline, type TimelineHandle, type TimelineViewport, type TimelineScrolling } from '../timeline/Timeline';
import type { TrackClipDrawing } from '../timeline/TrackRow';
import type { Track } from '../engine';
import { Thumbnail, Thumbnails } from '../media/Thumbnails';
import { ChannelLanes } from './ChannelLanes';
import { AutomationLane } from './AutomationLanes';
import { useCommit, type Build, type Commit } from '../inspector/useCommit';
import type { Timeline as Model } from '../engine';
import type { Change } from '../timeline/commands';
import type { FairlightView, FairlightViewUpdate } from './viewState';
import type { MeterSource } from './audioReadings';
import { nextClipEdge, nextFade, smartZoom, JUMP_TARGETS } from './navigation';
import type { JumpTarget } from './viewState';
import { FAIRLIGHT_TRACK_HEIGHT, HeaderDetail, headerMenuItems, useTrackChoice } from './trackHeaders';
import { useWords } from '../../app/locale';
import { useAiContext } from '../ai/context';
import { trackAiItems } from '../ai/menus';
type LaneGeometry = { scale: number; from: number; to: number; height: number; snapping: boolean };
export function queuedEdit(before: Model, changes: Change[]): Build {
  if (changes.length !== 1) return () => changes;
  const move = changes[0];
  if (!('op' in move) || move.op !== 'move_track') return () => changes;
  const start = before.tracks.findIndex(track => track.id === move.id);
  const by = move.index - start;
  return timeline => {
    const current = timeline.tracks.findIndex(track => track.id === move.id);
    if (start < 0 || current < 0) return null;
    const index = Math.max(0, Math.min(timeline.tracks.length - 1, current + by));
    return current === index ? null : [{ ...move, index }];
  };
}

export function FairlightTimeline({ view, update, meters, onTracksSelect, submit, ...props }: ComponentProps<typeof Timeline> & {
  submit?: Commit;
  view: FairlightView; update: FairlightViewUpdate;
  /** The page's meter readings, which each track header's meter reads for itself. */
  meters?: MeterSource;
  /** The tracks chosen by Ctrl+click, Shift+click, a sweep of the headers or Ctrl+Alt+Up/Down. */
  onTracksSelect?: (ids: string[]) => void;
}) {
  const t = useFairlightText(), groups = useTrackGroups();
  const local = useCommit({ bridge: props.bridge, session: props.session, revision: props.revision, timeline: props.timeline });
  const commit = submit ?? local.commit;
  // The Track Category of a audio track, in its header's menu beside the page's items (spec of the video AI round, §17.1).
  const ai = useAiContext(), aiLabels = useWords().label.studio.videoAi;
  const updateViewport = useCallback((change: SetStateAction<TimelineViewport>) => update(old => ({
    timelineViewport: typeof change === 'function' ? change(old.timelineViewport) : change,
  })), [update]);
  const activeRange=view.automation&&props.timeline?.audio?.record?.active_range;
  const problem = local.refusal?.text;
  const commands=useRef(new Map<string,(key:Key)=>boolean>()),active=useRef<string|null>(null);
  const register = useCallback((key: string, command: (key: Key) => boolean) => {
    commands.current.set(key, command);
    return () => { if (commands.current.get(key) === command) commands.current.delete(key); };
  }, []);
  const automationKey=(key:Key)=>{
    if(!view.automation)return false;
    const chosen = active.current && view.lanePaths[active.current] ? active.current : null;
    return chosen?commands.current.get(chosen)?.(key)??false:false;
  };
  const choice = useTrackChoice({ selected: props.selectedTracks ?? [], onTracks: onTracksSelect, onTrack: props.onTrackSelect });
  const headerDetail = useCallback((track: Track) => <HeaderDetail track={track} meters={meters} />, [meters]);
  const lockedHeights = useMemo(() => Object.keys(view.heightLocks), [view.heightLocks]);
  const section = useRef<HTMLElement>(null);
  // What the wheel has turned that is no step of the height of the waveforms yet, on macOS (`wheelSteps`).
  const waveformRest = useRef(0);
  const plain = (key: Key) => !key.ctrl && !key.alt && !key.shift && !key.meta;
  const ctrlAlt = (key: Key) => (key.ctrl || key.meta) && key.alt && !key.shift;
  /**
   * The keys of the Fairlight timeline itself (Reference Manual 20, pp. 3671, 3677, 3748): Up and
   * Down to a fade where Jump to is Fade, Ctrl+Alt+Left/Right to a clip's In or Out on the tracks
   * chosen, Ctrl+Alt+Up/Down to move the choice of tracks, and Ctrl+Alt+E for Smart Zoom.
   */
  const viewKey = (key: Key) => {
    const timeline = props.timeline;
    if (!timeline || !section.current || key.composing) return false;
    const chosen = props.selectedTracks ?? [];
    if (view.jumpTo === 'fade' && plain(key) && (key.key === 'ArrowUp' || key.key === 'ArrowDown')) {
      const to = nextFade(timeline, props.frame, key.key === 'ArrowUp' ? -1 : 1);
      if (to !== null) props.onSeek(to, false);
      return true;
    }
    if (!ctrlAlt(key) || key.repeat && !key.key.startsWith('Arrow')) return false;
    if (key.key === 'ArrowLeft' || key.key === 'ArrowRight') {
      const to = nextClipEdge(timeline, chosen, props.frame, key.key === 'ArrowLeft' ? -1 : 1);
      if (to !== null) props.onSeek(to, false);
      return chosen.length > 0;
    }
    if (key.key === 'ArrowUp' || key.key === 'ArrowDown') return choice.move(section.current, key.key === 'ArrowUp' ? -1 : 1);
    // With Option a Mac types another sign for a letter, or begins an accent (⌥E is the acute accent, and ⌥⌘E is told as ´ or
    // as a dead key), so there a letter held with Option is known by where it lies, as the keys of the Edit page are (`editKey`).
    // Elsewhere a key is known by what it types.
    const placed = onMac() && key.alt ? /^Key([A-Z])$/.exec(key.code ?? '')?.[1]?.toLowerCase() : undefined;
    if ((placed ?? key.key.toLowerCase()) === 'e') {
      if (view.smartZoom) {
        const back = view.smartZoom;
        update(old => ({ smartZoom: null, timelineViewport: { ...old.timelineViewport, ...back } }));
        return true;
      }
      const scroller = section.current.querySelector<HTMLElement>('.timeline-scroll');
      const order = [...section.current.querySelectorAll<HTMLElement>('.timeline-track[data-track]')].map(row => row.dataset.track!);
      const zoomed = smartZoom(view.timelineViewport, order, chosen, lockedHeights, (scroller?.clientHeight ?? 0) - RULER_HEIGHT, FAIRLIGHT_TRACK_HEIGHT);
      if (!zoomed) return true;
      update(old => ({
        smartZoom: { heights: old.timelineViewport.heights, top: old.timelineViewport.top },
        timelineViewport: { ...old.timelineViewport, ...zoomed },
      }));
      return true;
    }
    return false;
  };
  const pageKey = (key: Key) => automationKey(key) || viewKey(key);
  // The tracks as shown, and the one that vertical zoom keeps in place: the top chosen, else the first.
  const shownOrder = () => [...(section.current?.querySelectorAll<HTMLElement>('.timeline-track[data-track]') ?? [])].map(row => row.dataset.track!);
  const anchorOf = (order: readonly string[]) => order.find(id => (props.selectedTracks ?? []).includes(id)) ?? order[0];
  /**
   * The vertical zoom slider (Reference Manual 20, pp. 3676, 3749): every track not locked takes the
   * height, and the top chosen track (else the first) keeps its middle where it was in the view.
   */
  const sizeAll = (height: number) => {
    const order = shownOrder(), anchor = anchorOf(order);
    if (anchor === undefined) return;
    update(old => {
      const viewport = old.timelineViewport;
      const heightOf = (heights: Record<string, number>, id: string) => heights[id] ?? FAIRLIGHT_TRACK_HEIGHT;
      const middleOf = (heights: Record<string, number>) =>
        order.slice(0, order.indexOf(anchor)).reduce((sum, id) => sum + heightOf(heights, id), 0) + heightOf(heights, anchor) / 2;
      const heights = { ...viewport.heights, ...Object.fromEntries(order.filter(id => !lockedHeights.includes(id)).map(id => [id, height])) };
      const top = Math.max(0, Math.round(middleOf(heights) - (middleOf(viewport.heights) - viewport.top)));
      return { timelineViewport: { ...viewport, heights, top } };
    });
  };
  // The slider shows the height of the track that it sizes and keeps in place: not one locked.
  const anchorHeight = (() => {
    const sized = (id: string) => !view.hidden.includes(id) && !lockedHeights.includes(id);
    const anchor = props.selectedTracks?.find(id => sized(id) && props.timeline?.tracks.some(track => track.id === id))
      ?? props.timeline?.tracks.find(track => track.kind === 'audio' && sized(track.id))?.id;
    return anchor === undefined ? FAIRLIGHT_TRACK_HEIGHT : view.timelineViewport.heights[anchor] ?? FAIRLIGHT_TRACK_HEIGHT;
  })();
  // Where the playhead is against the view: off it, an orange mark on the scroll bar shows where;
  // with No Scrolling, playing brings it back into the view (p. 3670).
  const viewWidth = Math.max(0, (section.current?.querySelector<HTMLElement>('.timeline-scroll')?.clientWidth ?? 0) - HEADER_WIDTH);
  const playheadX = props.frame * view.timelineViewport.scale;
  const outOfView = viewWidth > 0 && (playheadX < view.timelineViewport.left || playheadX > view.timelineViewport.left + viewWidth);
  const contentWidth = props.timeline ? Math.max(viewWidth, duration(props.timeline) * view.timelineViewport.scale + viewWidth / 2) : 0;
  const wasPlaying = useRef(props.playing);
  useEffect(() => {
    const started = props.playing && !wasPlaying.current;
    wasPlaying.current = props.playing;
    if (!started || view.scrolling !== 'none' || !outOfView) return;
    updateViewport(old => ({ ...old, left: Math.max(0, Math.round(playheadX - viewWidth * 0.1)) }));
  }, [props.playing]);
  const handle = useRef<TimelineHandle>(null);
  useImperativeHandle(props.ref, () => ({ applyEffect: effect => handle.current?.applyEffect(effect), keyDown: key => pageKey(key) || (handle.current?.keyDown(key) ?? false), perform: action => handle.current?.perform(action) ?? false,
    canPerform: action => handle.current?.canPerform(action) ?? false, clearTransition: () => handle.current?.clearTransition(), marks: () => handle.current?.marks() ?? {in:null,out:null}, clipboardItems: clip => handle.current?.clipboardItems(clip) ?? [] }));
  const edit = (ops: Change[]) => { if (props.timeline) void commit(queuedEdit(props.timeline, ops)); };
  /**
   * Razor (Reference Manual 20, p. 3675): a command, not a tool, that cuts every unlocked track that
   * a clip crosses at the playhead, whatever is chosen, in one step to undo.
   */
  const razor = () => {
    const timeline = props.timeline, at = props.frame;
    if (!timeline) return;
    void commit(current => {
      const tracks = current.tracks.filter(track => track.kind !== 'subtitle' && !track.locked
        && track.clips.some(clip => clip.start < at && at < clip.start + clip.length)).map(track => track.id);
      return tracks.length ? [{ edit: 'blade', timeline: current.id, at, tracks, linked: false }] : null;
    });
  };
  const choose = (key:string,path:string) => update({lanePaths:{...view.lanePaths,[key]:path},lastLanePaths:path?{...view.lastLanePaths,[key]:path}:view.lastLanePaths});
  const toggle = () => {
    const keys=props.selectedTracks?.length?props.selectedTracks:props.timeline?.tracks.filter(t=>t.kind==='audio').map(t=>t.id)??[];
    update({lanePaths:{...view.lanePaths,...Object.fromEntries(keys.map(id=>{const key=`track:${id}`;return [key,view.lanePaths[key]?'':view.lastLanePaths[key]??'fader_db'];}))}});
  };
  // The lanes are made again for a change of view, edit or geometry, never for the playhead:
  // what they call back is read through `latest`, and they read the playhead from AudioPlayhead.
  const latest = useRef({ choose, edit, onTrackSelect: props.onTrackSelect, selectedTracks: props.selectedTracks });
  latest.current = { choose, edit, onTrackSelect: props.onTrackSelect, selectedTracks: props.selectedTracks };
  // What Alt+click on a lane's Arm arms too: the selected tracks, read when it is clicked.
  const selection = useCallback(() => (latest.current.selectedTracks ?? []).map(id => `track:${id}`), []);
  const marks = useCallback(() => handle.current?.marks() ?? { in: null, out: null }, []);
  const { bridge, session, revision, timeline } = props;
  const { automation, lanePaths, pencil, hidden: hiddenOwners } = view;
  const trackDecoration = useCallback((track: Track, g: LaneGeometry) => automation && track.kind === 'audio' && timeline
  ? <AutomationLane
    register={register} selection={selection}
    onActive={() => { active.current = `track:${track.id}`; latest.current.onTrackSelect?.(track.id); }}
    {...g} bridge={bridge} session={session} revision={revision}
    timeline={timeline} of={{ track: track.id }} lanes={track.lanes}
    locked={track.locked} arm={track.automation_arm} name={track.name} marks={marks}
    path={lanePaths[`track:${track.id}`] ?? ''} pencil={pencil}
    onPath={path => latest.current.choose(`track:${track.id}`, path)}
    onEdit={ops => latest.current.edit(ops)} /> : null,
  [automation, timeline, bridge, session, revision, lanePaths, pencil, register, marks, selection]);
  const afterTracks = useCallback((g: Omit<LaneGeometry, 'height'>) => automation && timeline
    ? timeline.buses?.filter(bus => !hiddenOwners.includes(`bus:${bus.id}`)).map(bus =>
      <div key={bus.id} className="timeline-track automation-bus" style={{ height: 128 }}><span>{bus.name}</span>
        <AutomationLane
        register={register} selection={selection} onActive={() => { active.current = `bus:${bus.id}`; }} {...g}
        height={128} bridge={bridge} session={session} revision={revision}
        timeline={timeline} of={{ bus: bus.id }} lanes={bus.lanes} arm={bus.automation_arm}
        name={bus.name} marks={marks}
        path={lanePaths[`bus:${bus.id}`] ?? ''} pencil={pencil}
        onPath={path => latest.current.choose(`bus:${bus.id}`, path)} onEdit={ops => latest.current.edit(ops)} /></div>)
    : null, [automation, timeline, bridge, session, revision, lanePaths, pencil, hiddenOwners, register, marks, selection]);
  const thumbnails = useMemo(() => new Thumbnails(props.bridge), [props.bridge, props.session]);
  const hidden = useMemo(() => [...view.hidden, ...(props.timeline?.tracks.filter(track => track.kind === 'subtitle' || (!view.video && track.kind === 'video')).map(track => track.id) ?? [])], [props.timeline, view.hidden, view.video]);
  const draw = useCallback((clip: TrackClipDrawing) => clip.track.kind === 'audio'
    ? <ChannelLanes {...clip} gain={view.waveform * (view.trackWaveform[clip.track.id] ?? 1)} />
    : clip.media && <Thumbnail media={clip.media} cache={thumbnails} />, [view.waveform, view.trackWaveform, thumbnails]);
  const showingAutomation = automation && Object.values(lanePaths).some(Boolean);
  return <section ref={section} className="fairlight-timeline" data-view={showingAutomation ? 'automation' : 'clips'}
    data-full-waveforms={view.fullWaveforms || undefined} data-waveform-borders={view.waveformBorders || undefined}
    // A click with Control on macOS is the right click: it opens the menu of the track, as the right click does, and toggles no
    // track in the choice.
    onPointerDownCapture={event => {
      if (!(event.target instanceof Element && event.target.closest('.automation-decoration'))) active.current = null;
      if (!contextClick(event)) choice.pointerDown(event);
    }} onPointerOverCapture={choice.pointerOver} onPointerUpCapture={choice.pointerUp}
    onKeyDownCapture={event=>{
    if(event.target instanceof Element && event.target.closest('.automation-decoration'))return;
    const key=keyOf(event);if(editingAllowed(event.target,key)&&pageKey(key)){event.preventDefault();event.stopPropagation();}
  }} onWheelCapture={event => {
    // Ctrl+Alt with the wheel makes the waveforms taller or shorter, ⌥⌘ on a Mac: by a step for each event, and on macOS for each
    // detent that a swipe adds up to (`wheelSteps`).
    if ((event.ctrlKey || (event.metaKey && onMac())) && event.altKey) {
      event.preventDefault(); event.stopPropagation();
      const steps = wheelSteps(wheelTurn(event), event.deltaMode, waveformRest);
      if (steps !== 0) update({ waveform: Math.max(1, Math.min(16, view.waveform * stepFactor(steps, 1.25, .8))) });
    }
  }}>
    <div className="fairlight-timeline-options"><label><input type="checkbox" checked={view.video} onChange={event => update({ video: event.target.checked })} />{t('Video tracks')}</label>
      <label><input type="checkbox" checked={view.gainLine} onChange={event => update({ gainLine: event.target.checked })} />{t('Show Clip Gain Line')}</label>
      <label><input type="checkbox" checked={view.fullWaveforms} onChange={event => update({ fullWaveforms: event.target.checked })} />{t('Full Waveforms')}</label>
      <label><input type="checkbox" checked={view.waveformBorders} onChange={event => update({ waveformBorders: event.target.checked })} />{t('Waveform Borders')}</label>
      <label>{t('Jump to')}<select aria-label={t('Jump to')} title={t('Jump to')} value={view.jumpTo} onChange={event => update({ jumpTo: event.target.value as JumpTarget })}>
        {JUMP_TARGETS.map(target => <option key={target} value={target}>{t(target === 'clip' ? 'Clip' : 'Fade')}</option>)}
      </select></label>
      <label>{t('Waveform height')}<input aria-label={t('Waveform height')} title={t('Waveform height')} type="range" min={1} max={16} step={.25} value={view.waveform} onChange={event => update({ waveform: Number(event.target.value) })} /></label>
      <button type="button" onClick={() => update({ waveform: 1 })}>{t('Reset waveform height')}</button>
      <label>{t('Track heights')}<input aria-label={t('Track heights')} title={t('Track heights')} type="range" min={24} max={240} step={4} value={anchorHeight}
        onChange={event => sizeAll(Number(event.target.value))} /></label>
      <label>{t('Timeline Scrolling')}<select aria-label={t('Timeline Scrolling')} title={t('Timeline Scrolling')} value={view.scrolling} onChange={event => update({ scrolling: event.target.value as TimelineScrolling })}>
        <option value="fixed">{t('Fixed Playhead')}</option><option value="page">{t('Page Scrolling')}</option><option value="none">{t('No Scrolling')}</option>
      </select></label>
      <button type="button" title={`${t('Razor')} (${shortcutOf('Ctrl+B')})`} disabled={!props.timeline} onClick={razor}>{t('Razor')}</button>
      <button type="button" aria-pressed={showingAutomation} disabled={!view.automation} onClick={toggle}>{t('Automation view (F4)')}</button>
    </div>
    {problem&&<AudioProblem message={problem} />}
    {outOfView && contentWidth > 0 && <span className="fairlight-playhead-tick" role="img" aria-label={t('Playhead out of view')}
      style={{ left: `calc(${HEADER_WIDTH}px + (100% - ${HEADER_WIDTH}px) * ${Math.min(1, playheadX / contentWidth)})` }} />}
    <Timeline {...props} ref={handle} onTrackSelect={choice.trackSelect} trackMenuItems={id => [
      ...(props.timeline ? headerMenuItems({ id, timeline: props.timeline, selected: props.selectedTracks ?? [], view, update, onEdit: edit, t }) : []),
      ...(groups && props.timeline?.tracks.some(track => track.id === id && track.kind === 'audio')
        ? [{ id: 'create-group', label: t('Create Group'), run: () => groups.open(undefined, groups.selected.includes(id) ? [...groups.selected] : [id]) }] : []),
      ...(ai !== null && props.timeline ? trackAiItems(ai, props.timeline.id, id, aiLabels) : []),
    ]} viewport={{ value: view.timelineViewport, update: updateViewport }} scrolling={view.scrolling}
      headerDetail={headerDetail} renameOnClick lockedHeights={lockedHeights} groupResize
      automationRange={activeRange&&activeRange.on&&props.timeline?{from:activeRange.start.ticks/activeRange.start.scale*props.timeline.rate.num/props.timeline.rate.den,to:activeRange.end.ticks/activeRange.end.scale*props.timeline.rate.num/props.timeline.rate.den}:null}
      gainLineDisabled={id => Boolean(view.automation && view.lanePaths[`track:${id}`])}
      trackDecoration={trackDecoration} afterTracks={afterTracks}
      hiddenTracks={hidden} drawClip={draw} gainLine={view.gainLine} trackHeight={FAIRLIGHT_TRACK_HEIGHT}
      audioOnlyDrop={!view.video} label={t('Fairlight timeline')} />
  </section>;
}

import { Film, LayoutGrid, List, MonitorPlay, Music, SlidersHorizontal, Smartphone, TriangleAlert, Tv, User } from 'lucide-react';
import { useEffect, useState, type FormEvent } from 'react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { EngineBridge } from '../../bridge';
import { callEngine, type RenderCodec, type RenderOptions, type RenderQuality, type SubtitleTrack, type Timeline } from '../engine';
import { clockOf, outFrame, timecode } from '../timecode';
import { duration } from '../timeline/geometry';
import type { Marks } from '../timeline/snap';
import { presetFacts, quickOptions, quickPresets } from './quickExport';
import type { RenderPreset, RenderPresetApplied, RenderPresetGroup } from './queue';
import type { RenderRefusal, RenderStart } from './renders';

/**
 * The codecs, by the names that every editor knows them by in every language. ProRes is named
 * with its encoder in the words of the language (`label.studio.render.prores`): it is written by
 * FFmpeg's encoder, not by Apple's.
 */
export const CODECS: readonly { id: RenderCodec; name: string }[] = [
  { id: 'h264', name: 'H.264' },
  { id: 'hevc', name: 'HEVC (H.265)' },
  { id: 'prores', name: 'ProRes' },
];
const QUALITIES = ['high', 'medium', 'small'] as const;
/** The codecs that a preset may write, and the codecs of its sound, by the names that every editor knows them by. */
const PRESET_CODECS: Record<RenderCodec, string> = { h264: 'H.264', hevc: 'HEVC (H.265)', prores: 'ProRes', av1: 'AV1', dnxhr: 'DNxHR' };
const SOUND_CODECS: Record<string, string> = { aac: 'AAC', flac: 'FLAC', mp3: 'MP3', opus: 'Opus' };
/** The platforms of the presets of the studio, by their own names in every language, and the icon of each group of presets. */
const PLATFORMS: Partial<Record<RenderPresetGroup, string>> = { bilibili: 'Bilibili', douyin: 'Douyin / TikTok', youtube: 'YouTube' };
const PRESET_ICONS: Record<RenderPresetGroup, typeof Film> = { bilibili: Tv, douyin: Smartphone, youtube: MonitorPlay, master: Film, audio: Music, user: User };

/** The subtitle tracks of a timeline, in its order: each can be saved as an SRT, shown or hidden. */
export function subtitleTracksOf(timeline: Timeline | null): SubtitleTrack[] {
  return timeline?.tracks.filter((track): track is SubtitleTrack => track.kind === 'subtitle') ?? [];
}
/** The subtitle tracks checked at first: the one shown in the viewer, as a timeline shows one at a time. */
export function shownSubtitleTracks(timeline: Timeline | null): string[] {
  return subtitleTracksOf(timeline).filter(track => track.enabled).map(track => track.id);
}

/**
 * The frames between the In and Out points of the timeline, the Out frame among them, as the engine
 * takes a range: half open (`to` is the frame after the Out, as the Out mark is kept), not empty,
 * and inside the timeline. An In alone goes to the end, an Out alone from the start.
 * Null where there are no marks, or none that leave anything to export.
 */
export function markedRange(marks: Marks | null, frames: number): { from: number; to: number } | null {
  if (marks === null || (marks.in === null && marks.out === null)) return null;
  const from = Math.max(0, marks.in ?? 0);
  const to = Math.min(frames, marks.out ?? frames);
  return to > from ? { from, to } : null;
}

/**
 * The export of a timeline, as DaVinci Resolve's Quick Export with the settings of its render page
 * that phase 1 has: the timeline, the whole of it or between its In and Out points, the codec, the
 * quality, and which of its subtitle tracks are saved beside the video as SRT: a checkbox for each,
 * shown in the viewer or not, as the Deliver page of DaVinci Resolve has them (Reference Manual 20,
 * p. 1102); the one shown is checked at first. The file is chosen in Save As, which
 * the shell opens: the page names no path. It lies over the page, so the views of both monitors are
 * hidden while it is open.
 *
 * At its top is the row of presets of Quick Export (Reference Manual 20, p. 650–652), where the
 * engine lists some (`render.presets.list`): Custom, which is the codec and the quality below, as
 * the dialog always had them, and the presets marked for Quick Export, of the studio's and of the
 * user's, as icons or as a list. A preset chosen is applied to the timeline by the engine
 * (`render.presets.apply`): the dialog says its size, its codec, its rate of bits or its quality
 * and its sound, and what the engine warns of (a vertical preset cuts a landscape timeline to its
 * middle), and exports with its settings, through Save As and `render.start` as it does with
 * Custom, not through the queue. Without a preset chosen it is as it always was.
 *
 * Args:
 *   timelines: The timelines of the project.
 *   chosen: The timeline that the page shows, chosen at first.
 *   marks: The In and Out points of that timeline, where the page has some.
 *   running: Whether an export of the window is going on: there is one at a time.
 *   bridge: What the presets are asked of; without it there is no row of presets.
 *   onStart: Ask for the export; it answers what came of it.
 */
export function RenderDialog({ timelines, chosen, marks, running, bridge, onStart, onClose }: {
  timelines: readonly Timeline[];
  chosen: string | null;
  marks: Marks | null;
  running: boolean;
  bridge?: Pick<EngineBridge, 'call'>;
  onStart: (options: RenderOptions & { name: string }) => Promise<RenderStart>;
  onClose: () => void;
}) {
  const words = useWords();
  const labels = words.label.studio.render;
  const hints = words.hint.studio.render;
  const [timelineId, setTimelineId] = useState(() => chosen ?? timelines[0]?.id ?? '');
  const timeline = timelines.find(each => each.id === timelineId) ?? null;
  // The marks are those of the timeline that the page shows, and of no other.
  const range = timeline !== null && timeline.id === chosen ? markedRange(marks, duration(timeline)) : null;
  const [part, setPart] = useState<'whole' | 'marked'>(() => (range !== null ? 'marked' : 'whole'));
  const [codec, setCodec] = useState<RenderCodec>('h264');
  const [quality, setQuality] = useState<RenderQuality>('high');
  // The subtitle tracks checked, for the timeline chosen: another timeline starts from its shown one.
  const [subtitles, setSubtitles] = useState<{ timeline: string; tracks: string[] }>(() => ({ timeline: timelineId, tracks: shownSubtitleTracks(timeline) }));
  const tracks = subtitleTracksOf(timeline);
  const checked = subtitles.timeline === timelineId ? subtitles.tracks : shownSubtitleTracks(timeline);
  const check = (id: string, on: boolean) => setSubtitles({ timeline: timelineId, tracks: on ? [...checked.filter(each => each !== id), id] : checked.filter(each => each !== id) });
  const [burn, setBurn] = useState<boolean | null>(null);
  const [pending, setPending] = useState(false);
  const [refused, setRefused] = useState<{ reason: RenderRefusal; detail: string } | null>(null);
  const marked = part === 'marked' && range !== null;
  const empty = timeline === null || duration(timeline) === 0;

  // The presets of Quick Export, as the engine lists them; none where it lists none, or cannot be asked.
  const [presets, setPresets] = useState<RenderPreset[]>([]);
  const [view, setView] = useState<'icons' | 'list'>('icons');
  // The preset chosen (null: Custom), and what the engine made of it for a timeline, or why it would not.
  const [picked, setPicked] = useState<string | null>(null);
  const [applied, setApplied] = useState<{ preset: string; timeline: string; settings: RenderPresetApplied } | null>(null);
  const [unfit, setUnfit] = useState<{ preset: string; timeline: string; detail: string } | null>(null);
  useEffect(() => {
    if (bridge === undefined) return undefined;
    let live = true;
    callEngine(bridge, 'render.presets.list', {}).then((listed) => {
      // An engine that lists none leaves the dialog as it is.
      const found = quickPresets(listed);
      if (live && found.length > 0) setPresets(found);
    }).catch(() => {});
    return () => { live = false; };
  }, [bridge]);
  useEffect(() => {
    if (bridge === undefined || picked === null || timelineId === '') return undefined;
    let live = true;
    callEngine(bridge, 'render.presets.apply', { preset: picked, timeline: timelineId }).then((settings) => {
      if (live) setApplied({ preset: picked, timeline: timelineId, settings });
    }).catch((failure: unknown) => {
      if (live) setUnfit({ preset: picked, timeline: timelineId, detail: failure instanceof Error ? failure.message : String(failure) });
    });
    return () => { live = false; };
  }, [bridge, picked, timelineId]);
  // What was applied is of the preset and the timeline that are chosen now, and of no other.
  const current = picked !== null && applied?.preset === picked && applied.timeline === timelineId ? applied.settings : null;
  const problem = picked !== null && current === null && unfit?.preset === picked && unfit.timeline === timelineId ? unfit.detail : null;
  const preset = presets.find(each => each.id === picked) ?? null;
  const canBurn = checked.length === 1 && current?.settings.video !== null && !current?.settings.alpha;
  const burning = canBurn && (burn ?? current?.settings.subtitle_formats?.includes('burned') ?? false);
  const facts = current === null ? null : presetFacts(current.settings);
  const groupOf = (group: RenderPresetGroup) => PLATFORMS[group] ?? (group === 'master' ? labels.presetMaster : group === 'audio' ? labels.presetAudio : labels.presetMine);

  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    if (timeline === null || empty || running || pending || (picked !== null && current === null)) return;
    setPending(true);
    setRefused(null);
    // In the order of the tracks of the timeline, as the engine writes them.
    const subtitle_tracks = tracks.filter(track => checked.includes(track.id)).map(track => track.id);
    const options: RenderOptions & { name: string } = current !== null
      ? quickOptions(current, { name: timeline.name, subtitle_tracks, range: marked ? range : null })
      : { timeline: timeline.id, name: timeline.name, codec, quality, subtitle_tracks, ...(marked ? { range } : {}) };
    const formats: NonNullable<RenderOptions['subtitle_formats']> = options.subtitle_formats?.filter(format => format !== 'burned') ?? ['srt' as const];
    if (burning) formats.push('burned');
    if (options.subtitle_formats || burning) options.subtitle_formats = formats.length ? formats : ['srt'];
    const started = await onStart(options);
    setPending(false);
    if (started.kind === 'started') onClose();
    else if (started.kind === 'refused') setRefused({ reason: started.reason, detail: started.detail });
  };

  return <Sheet title={labels.title} onClose={onClose} foot={<>
    <button type="button" className="btn" onClick={onClose}>{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={empty || running || pending || (picked !== null && current === null)} onClick={() => void submit()} data-test="export-to">{labels.exportTo}</button>
  </>}>
    <form className="render-dialog" onSubmit={event => void submit(event)}>
      {presets.length > 0 && <div className="render-presets" data-test="render-presets">
        <div className="render-presets-head">
          <span className="setting-name" id="render-presets-name">{labels.presets}</span>
          <button type="button" className="icon-btn" aria-pressed={view === 'list'} aria-label={labels.listView} title={labels.listView}
            onClick={() => setView(view === 'list' ? 'icons' : 'list')} data-test="render-preset-view">
            {view === 'list' ? <LayoutGrid size={14} aria-hidden /> : <List size={14} aria-hidden />}
          </button>
        </div>
        <div className="render-preset-row" role="radiogroup" aria-labelledby="render-presets-name" data-view={view}>
          <button type="button" role="radio" aria-checked={picked === null} className="render-preset" onClick={() => { setPicked(null); setRefused(null); }} data-test="render-preset-custom">
            <SlidersHorizontal size={18} aria-hidden /><span className="render-preset-name">{labels.custom}</span>
          </button>
          {presets.map((each) => {
            const Icon = PRESET_ICONS[each.group];
            return <button key={each.id} type="button" role="radio" aria-checked={picked === each.id} className="render-preset" title={view === 'list' ? undefined : groupOf(each.group)}
              onClick={() => { setPicked(each.id); setRefused(null); }} data-test={`render-preset-${each.id}`}>
              <Icon size={18} aria-hidden /><span className="render-preset-name">{each.name}</span>
              {view === 'list' && <span className="caption">{groupOf(each.group)}</span>}
            </button>;
          })}
        </div>
      </div>}

      <label className="setting-name" htmlFor="render-timeline">{labels.timeline}</label>
      <select id="render-timeline" className="field" value={timelineId} data-first disabled={timelines.length === 0}
        onChange={event => { setTimelineId(event.target.value); setRefused(null); }} data-test="render-timeline">
        {timelines.map(each => <option key={each.id} value={each.id}>{each.name}</option>)}
      </select>
      {empty && <p className="caption" data-test="render-empty">{timeline ? words.label.studio.studioEmptyExport : hints.noTimeline}</p>}

      <fieldset className="render-choice">
        <legend className="setting-name">{labels.range}</legend>
        <label><input type="radio" name="render-range" checked={!marked} onChange={() => setPart('whole')} data-test="range-whole" />{labels.whole}</label>
        <label><input type="radio" name="render-range" checked={marked} disabled={range === null} onChange={() => setPart('marked')} data-test="range-marked" />
          {labels.marked}
          {range !== null && timeline !== null && <span className="mono caption" data-test="range-marks">{timecode(range.from, clockOf(timeline))} – {timecode(outFrame(range.to), clockOf(timeline))}</span>}
        </label>
        {range === null && <p className="caption" data-test="range-hint">{hints.marks}</p>}
      </fieldset>

      {picked === null && <>
        <fieldset className="render-choice">
          <legend className="setting-name">{labels.codec}</legend>
          {CODECS.map(each => <label key={each.id}>
            <input type="radio" name="render-codec" checked={codec === each.id} onChange={() => setCodec(each.id)} data-test={`codec-${each.id}`} />{each.id === 'prores' ? labels.prores : each.name}
          </label>)}
          <p className="caption">{hints.codec}</p>
        </fieldset>

        <label className="setting-name" htmlFor="render-quality">{labels.quality}</label>
        <select id="render-quality" className="field" value={quality} onChange={event => setQuality(event.target.value as RenderQuality)} data-test="render-quality">
          {QUALITIES.map(each => <option key={each} value={each}>{labels[each === 'small' ? 'low' : each]}</option>)}
        </select>
      </>}

      {picked !== null && <div className="render-preset-summary" data-test="render-preset-summary">
        {facts !== null && <dl>
          <dt>{labels.presetSize}</dt>
          <dd data-test="render-preset-size">{facts.size === null ? labels.timelineSize : `${facts.size.width} × ${facts.size.height}`}</dd>
          <dt>{labels.codec}</dt>
          <dd data-test="render-preset-codec">{facts.codec === null ? labels.soundOnly : facts.codec === 'prores' ? labels.prores : PRESET_CODECS[facts.codec]}</dd>
          {facts.codec !== null && <>
            <dt>{facts.megabits === null ? labels.quality : labels.presetRate}</dt>
            <dd data-test="render-preset-rate">{facts.megabits !== null ? `${facts.megabits} Mb/s` : facts.quality === null ? '' : labels[facts.quality === 'small' ? 'low' : facts.quality]}</dd>
          </>}
          <dt>{labels.presetSound}</dt>
          <dd data-test="render-preset-sound">
            {facts.sound.codec === null ? labels.defaultSound : facts.sound.codec === 'pcm_s24le' ? labels.pcm24 : facts.sound.codec === 'pcm_f32le' ? labels.pcmFloat
              : SOUND_CODECS[facts.sound.codec] ?? facts.sound.codec}
            {facts.sound.kilobits !== null && ` · ${facts.sound.kilobits} kb/s`}
          </dd>
        </dl>}
        {current === null && problem === null && <p className="caption" role="status" data-test="render-preset-applying">{hints.presetApplying}</p>}
        {current !== null && preset?.official === false && <p className="caption" data-test="render-preset-unofficial">{hints.presetUnofficial}</p>}
        {current?.warnings.map(warning => <p key={warning.warning} className="render-preset-warning" role="note" data-test={`render-preset-warning-${warning.warning}`}>
          <TriangleAlert size={14} aria-hidden />
          <span>{warning.warning === 'crop' ? hints.presetCrop : warning.warning === 'bars' ? words.hint.studio.edit.bars_warning : hints.presetEnlarged}
            <span className="mono caption"> {warning.timeline.width} × {warning.timeline.height} → {warning.size.width} × {warning.size.height}</span></span>
        </p>)}
        {problem !== null && <p className="render-problem" role="alert" data-test="render-preset-refused">
          {hints.presetRefused}
          <span className="caption" lang="en" title={problem}>{problem}</span>
        </p>}
      </div>}

      {tracks.length > 0 && <fieldset className="render-choice" data-test="render-subtitles">
        <legend className="setting-name">{labels.subtitles}</legend>
        {tracks.map(track => <label key={track.id} className="render-check">
          <input type="checkbox" checked={checked.includes(track.id)} onChange={event => check(track.id, event.target.checked)} data-test={`render-subtitle-${track.id}`} />
          {track.name}{track.language && <span className="caption"> · {track.language}</span>}
        </label>)}
        <label className="render-check">
          <input type="checkbox" disabled={!canBurn} checked={burning} onChange={event => setBurn(event.target.checked)} data-test="render-burn-subtitles" />
          {labels.burnSubtitles}
        </label>
        <p className="caption">{hints.subtitles}</p>
      </fieldset>}

      {running && <p className="caption" role="status" data-test="render-running">{hints.running}</p>}
      {refused && <p className="render-problem" role="alert" data-test="render-refused">
        {hints.refused[refused.reason]}
        {refused.detail && <span className="caption" lang="en" title={refused.detail}>{refused.detail}</span>}
      </p>}
    </form>
  </Sheet>;
}

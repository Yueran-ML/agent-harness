import { memo, useContext, type ReactNode } from 'react';
import { useWords } from '../../app/locale';
import type { Clip, Media, Rate, Retime } from '../engine';
import { hasKeys } from '../inspector/clipKeys';
import { RawMark, RawStatusContext, rawProblem } from '../media/rawStatus';
import { percentOf } from '../retime';
import { timecode } from '../timecode';
import { TimelineClock } from './clock';
import { ClipKeyMarks } from './ClipKeyMarks';
import type { ClipDetail } from './clipDetail';
import { spanStyle } from './geometry';
import { NestedTimelines, nestedName, type TimelineNames } from './nested';
import { clipAngle } from './multicamClip';
import { AngleName, MulticamBadge } from './MulticamMark';
import { OpenRetimeControls } from './useRetimeControls';
import { NestedSound } from './NestedSound';
import { Waveform } from './Waveform';
import { binsOf, type Waveforms } from './waveforms';
import { useAiShell } from '../ai/context';
import { hasBeats, mayShowAiBands } from '../ai/drawn';
import { AiBands } from './ai/AiBands';
import { BeatLines } from './ai/BeatLines';

const NO_NAMES: TimelineNames = new Map();

/** A speed in hundredths of the speed of the source as a clip says it: to a tenth, with a minus where it plays backward. */
const said = (percent: number) => `${percent < 0 ? '−' : ''}${Number(Math.abs(percent).toFixed(1))}`;

/** The speeds of a clip with speed points in a few signs: the slowest and the fastest of its segments, in percent; a freeze is 0, and backward is below it. */
function speedRange(retime: Retime): string {
  const percents = retime.points.map(point => percentOf(point.speed));
  const low = Math.min(...percents);
  const high = Math.max(...percents);
  return low === high ? `${said(low)}%` : `${said(low)}–${said(high)}%`;
}

/**
 * The speeds of a clip with speed points, said at its lower right while its Retime Controls are
 * shut. Open, the bar says the speed of every segment, and the badge would lie on the speed of
 * the last one: it is not shown then.
 */
function RetimedSpeeds({ clip, retime }: { clip: string; retime: Retime }) {
  const open = useContext(OpenRetimeControls);
  return open?.has(clip) ? null : <span className="timeline-clip-speed" data-retimed="">{speedRange(retime)}</span>;
}

/**
 * What a clip is called on the timeline: its own name where it has one; else that of its media, of
 * the other timeline that it is cut from (`timelines`, which only such a clip needs), or what it
 * is (`solid` is the word for a solid colour).
 */
import { OfflineMark } from '../media/Relink';

export const shownName = (clip: Clip, media: Media | undefined, solid: string, timelines: TimelineNames = NO_NAMES): string =>
  clip.name ?? (clip.source.kind === 'media' ? media?.name ?? clip.source.media
    : clip.source.kind === 'nested' ? nestedName(clip.source, timelines)
      : clip.source.kind === 'title' ? clip.source.text : solid);

/** The kind that a clip is drawn as, which names its colours: that of its track for a clip of media, else what it is. */
export const shownKind = (clip: Clip, track: 'video' | 'audio'): string => (clip.source.kind === 'media' ? track : clip.source.kind);

/**
 * A clip on its lane, placed by the style sheet from its frames (see `spanStyle`). `scale`, the
 * pixels of a frame, is needed only by the waveform of a clip of sound; a clip of video is not
 * given it, nor drawn again at a zoom.
 *
 * A clip of picture whose transform or crop has keys shows them (`ClipKeyMarks`) where the page
 * shows keys on its timeline. A clip without keys pays ten looks at its own settings for that as
 * it is drawn, and nothing else: no component, nothing read from the page.
 *
 * A clip with speed points says so where a clip of another speed says its speed: the slowest and
 * the fastest of its segments (`RetimedSpeeds`, which only such a clip mounts, and which says
 * nothing while the Retime Controls of the clip are open). The controls are not here: the timeline
 * lays them over the clips that they are open on (`RetimeBars`), so a clip without speed points
 * has no part of them, and mounts nothing for them.
 *
 * What of it is drawn is said by `detail`, from the pixels it is wide (see `clipDetail`): a narrow
 * clip is its block, which says its name as its label, and mounts no name, badge, waveform, mark
 * of its keys, nor what the page draws inside it (`children`). Its lane gives the gain line and the
 * fades (`overlay`) only to a clip wide enough for them. A clip told no detail draws everything.
 */
export const ClipView = memo(function ClipView({ clip, kind, media, rate, scale = 0, from, to, waves, selected = false, detail = 3, children, overlay }: {
  clip: Clip; kind: 'video' | 'audio'; media: Media | undefined; rate: Rate; scale?: number; from: number; to: number; waves: Waveforms;
  selected?: boolean;
  /** What of the clip is drawn, by its width on the screen (see `clipDetail`): everything where it is not said. */
  detail?: ClipDetail;
  /** Page-specific drawing inside the same editable clip (Fairlight channel lanes, T19 overlays). */
  children?: ReactNode;
  overlay?: ReactNode;
}) {
  const words = useWords().label.studio.timeline;
  // Where it lies is said by the clock of its timeline, from the timecode that the timeline starts at.
  const clock = useContext(TimelineClock) ?? rate;
  // Its own name where it has one; else that of its media or of the timeline that it is cut from, or what it is.
  const timelines = useContext(NestedTimelines);
  const name = shownName(clip, media, words.color, timelines);
  // A clip of a multicam clip has a badge before its name, with it, and the name of its angle where it is wide enough for everything.
  const angle = clipAngle(clip, timelines);
  const disabled = clip.source.kind === 'nested' && timelines.get(clip.source.timeline)?.disabled?.has(clip.source.track);
  const disabledText = useWords().label.studio.angleTrackOff;
  const angleLabel = angle && (disabled ? angle.name + ' · ' + disabledText : angle.name);
  const changedSpeed = clip.reverse || clip.speed.num !== clip.speed.den;
  const type = shownKind(clip, kind);
  // Media of camera raw that cannot be read now (its plugin is not installed, or failed) is marked as it is in the pool.
  const unread = rawProblem(useContext(RawStatusContext).states, clip.source.kind === 'media' ? clip.source.media : null);
  // A clip too narrow for its name to show says it as its label, so that it is called by it all the same.
  const named = detail >= 2;
  // What the AI features draw in a clip wide enough for everything (spec of the video AI round, §17.1): the beats of the media of a
  // clip of sound that has some, and the bands of what models may make of a clip of picture (`mayShowAiBands`). They read the engine
  // of the session alone, so that the clip is not drawn again for them; an ordinary clip mounts nothing for them, nor one without it.
  const ai = useAiShell();
  const drawn = ai === null || detail < 3 || media === undefined || clip.source.kind !== 'media' ? null : kind === 'audio'
    ? hasBeats(media) ? <BeatLines clip={clip} media={media} pixelsPerFrame={scale} rate={rate} bridge={ai.bridge} session={ai.session} /> : null
    : mayShowAiBands(clip) ? <AiBands clip={clip} media={media} pixelsPerFrame={scale} rate={rate} bridge={ai.bridge} session={ai.session} /> : null;
  return <div className="timeline-clip" data-clip={clip.id} data-kind={type} data-enabled={clip.enabled} data-raw={unread?.state} role="option" aria-selected={selected}
    aria-label={named ? undefined : name} style={spanStyle(clip.start, clip.length)}
    title={`${name}${angle ? ` · ${angleLabel}` : ''} · ${timecode(clip.start, clock)} – ${timecode(clip.start + clip.length, clock)}`}>
    {named && <span className="timeline-clip-name">{angle && <MulticamBadge />}{name}</span>}
    {(detail >= 3 || disabled) && angleLabel && <AngleName name={angleLabel} />}
    {named && (clip.retime ? <RetimedSpeeds clip={clip.id} retime={clip.retime} />
      : changedSpeed && <span className="timeline-clip-speed">{clip.reverse ? '−' : ''}{Number((clip.speed.num / clip.speed.den).toFixed(3))}×</span>)}
    {detail >= 1 && (children ?? (kind === 'audio' && clip.source.kind === 'nested'
      ? <NestedSound clip={clip} rate={rate} from={from} to={to} waves={waves} scale={scale} />
      : kind === 'audio' && media?.facts.audio && clip.source.kind === 'media' && <Waveform cache={waves} media={clip.source.media} clip={clip} rate={rate} scale={scale}
      from={Math.max(from, clip.start)} to={Math.min(to, clip.start + clip.length)} length={binsOf(media)} />))}
    {named && media && <OfflineMark id={media.id} timeline />}
    {named && unread && <RawMark media={unread.id} className="timeline-clip-raw" />}
    {drawn}
    {overlay}
    {/* The keys of its transform and crop: nothing is mounted for a clip that has none, or that is too narrow to show them. */}
    {named && kind === 'video' && hasKeys(clip) && <ClipKeyMarks clip={clip} media={media} rate={rate} />}
  </div>;
});

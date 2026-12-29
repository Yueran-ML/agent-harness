import { useContext, useEffect, useMemo, useRef, useState } from 'react';
import { Gauge, X } from 'lucide-react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import type { Clip, ClipTrack, Media, Timeline } from '../engine';
import { NestedTimelines, nestedPlace } from '../timeline/nested';
import { clipLocations } from '../timeline/selection';
import { ClipAudio } from './ClipAudio';
import { ClipEffects } from './ClipEffects';
import { ClipColor, ClipTitle, isColor, isTitle } from './ClipTitle';
import { ClipVideo } from './ClipVideo';
import { CuePanel, cueOf } from './CuePanel';
import { FieldsLocked, TextField } from './fields';
import { TimelineSettings } from './TimelineSettings';
import { TransitionPanel } from './TransitionPanel';
import { useCommit } from './useCommit';
import { refusalOf } from './refusal';
import { AudioConfig } from './AudioConfig';
import { InsertSlots } from '../fairlight/InsertSlots';
import { useFairlightText } from '../fairlight/words';
import { useMarkerText } from '../timeline/markerWords';
import { ownName } from '../timeline/RenameClip';
import { ClipMulticam } from './ClipMulticam';
import { useAiContext, type AiClipProps } from '../ai/context';
import { SmartReframe } from './ai/SmartReframe';
import { MotionSection } from './ai/MotionSection';
import { SuperScaleSection } from './ai/SuperScaleSection';
import { ClipSoundAi } from './ai/ClipSoundAi';
import { MusicEditorSection } from './ai/MusicEditorSection';

type Tab = 'source' | 'video' | 'audio' | 'file' | 'effects';

/**
 * The inspector of the Edit page, as DaVinci Resolve's: what is chosen on the timeline, set here.
 *
 * A subtitle chosen shows its text and its timing; a transition chosen shows its own panel. Clips chosen show tabs: Video for those on video tracks,
 * Audio for those on audio tracks, and Title (or Generator) where every clip on a video track is a
 * title (or a solid colour). Several clips show only what they all have; a field where they differ
 * shows a dash, and a change sets them all, in one transaction. Nothing chosen shows the settings of
 * the timeline. Each change is one transaction, worked out from the timeline as the engine has it,
 * with its revision; what the engine refuses is said in a sentence at the top.
 *
 * Where the page has a Curve Editor (`onCurves`), the Video tab has a button that opens it.
 *
 * The Edit and the Cut page both show it, so both have Stabilization in the Video tab (Reference Manual 20, pp. 633–634 and
 * 1064–1065), whose Stabilize button asks the engine with `bridge`.
 *
 * The Effects tab, as DaVinci Resolve's beside Video, Audio and File, has the effects of the one clip of picture chosen, which are
 * nodes of its composition (`ClipEffects`), and the effects of the clips of sound chosen (`InsertSlots`). Where the page can open
 * the Fusion page (`onFusion`), it has a button that opens that clip there.
 *
 * Above the tabs is the name of the selected clips: a name of a clip's own, in this timeline only, or without one the
 * name of its media (Reference Manual 20, p. 879). Written anew it names the selected clips; left empty, or written as
 * the media is named, the clip has no name of its own again.
 */
export function Inspector({ bridge, session, revision, timeline, media, clips: ids, transition: transitionId, cue: cueId = null, onSpeed, frame = 0, onSeek = () => {}, onCurves, onFusion }: {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>; session: number; revision: number; timeline: Timeline | null; media: readonly Media[];
  clips: readonly string[]; transition: string | null; cue?: string | null; onSpeed: (clips: string[]) => void;
  frame?: number; onSeek?: (frame: number, scrubbing: boolean) => void;
  /** Open the Curve Editor of the page. */
  onCurves?: () => void;
  /** Open the Fusion page on the one clip of picture chosen. */
  onFusion?: (clip: string) => void;
}) {
  const words = useWords();
  const t = useFairlightText();
  const mt = useMarkerText();
  const labels = words.label.studio.inspector;
  const { commit, refusal, setRefusal } = useCommit({ bridge, revision, session, timeline });
  // Clips on locked tracks cannot be changed here (Reference Manual 20, p. 762): where some chosen
  // are on tracks that are not locked, the fields show and set those; where all are locked, the
  // fields show them, off, and say why.
  const chosen = useMemo(() => {
    if (!timeline) return { video: [] as Clip[], audio: [] as Clip[], all: [] as Clip[], locked: false };
    const locations = clipLocations(timeline);
    const found = ids.map(id => locations.get(id)).filter(located => located !== undefined);
    const open = found.filter(({ track }) => !track.locked);
    const all = open.length > 0 ? open : found;
    return {
      video: all.filter(({ track }) => track.kind === 'video').map(({ clip }) => clip),
      audio: all.filter(({ track }) => track.kind === 'audio').map(({ clip }) => clip),
      all: all.map(({ clip }) => clip),
      locked: open.length === 0 && found.length > 0,
    };
  }, [timeline, ids]);
  const found = useMemo(() => {
    if (!timeline || transitionId === null) return null;
    for (const track of timeline.tracks) {
      if (track.kind === 'subtitle') continue;
      const transition = track.transitions.find(item => item.id === transitionId);
      if (transition) return { transition, track: track as ClipTrack };
    }
    return null;
  }, [timeline, transitionId]);
  const cue = useMemo(() => (timeline && cueId !== null ? cueOf(timeline, cueId) : null), [timeline, cueId]);
  const titles = chosen.video.length > 0 && chosen.video.every(isTitle) ? chosen.video.filter(isTitle) : [];
  const colors = chosen.video.length > 0 && chosen.video.every(isColor) ? chosen.video.filter(isColor) : [];
  const tabs: Tab[] = [
    ...(titles.length > 0 || colors.length > 0 ? ['source' as const] : []),
    ...(chosen.video.length > 0 ? ['video' as const] : []),
    ...(chosen.audio.length > 0 ? ['audio' as const] : []),
    // The effects of clips of picture and of sound alike, after Audio and before File, as in DaVinci Resolve.
    ...(chosen.video.length > 0 || chosen.audio.length > 0 ? ['effects' as const] : []),
    ...(chosen.audio.some(clip => clip.source.kind === 'media') ? ['file' as const] : []),
  ];
  const [tab, setTab] = useState<Tab>('video');
  const shown = tabs.includes(tab) ? tab : tabs[0];
  // A new choice of clips starts at the first tab that it has.
  const audioDrafts = useRef(new Map<string, import('./AudioConfig').AudioDraft>());
  const subject = JSON.stringify([session, timeline?.id, chosen.all.map(item => item.id), transitionId, cueId]);
  useEffect(() => setRefusal(null), [subject]);
  useEffect(() => { audioDrafts.current.clear(); }, [session]);
  const tabKey = tabs.join(' ');
  const firstTab = tabs[0] ?? 'video';
  useEffect(() => { setTab(firstTab); }, [tabKey, firstTab]);
  const mediaClips = chosen.all.filter(clip => clip.source.kind === 'media');
  // The names of the other timelines and of their tracks, for a clip that is cut from one.
  const nested = useContext(NestedTimelines);
  /** What a clip is shown by without a name of its own: the name of its media, the timeline and the track that it is cut from ("Timeline · Track"), or what it is. */
  const mediaName = (clip: Clip) => clip.source.kind === 'media' ? media.find(item => item.id === (clip.source as { media: string }).media)?.name ?? clip.source.media
    : clip.source.kind === 'nested' ? nestedPlace(clip.source, nested)
      : clip.source.kind === 'title' ? clip.source.text : words.label.studio.timeline.color;
  const name = (clip: Clip) => clip.name ?? mediaName(clip);
  const commonName = chosen.all.length > 0 && chosen.all.every(clip => name(clip) === name(chosen.all[0])) ? name(chosen.all[0]) : null;
  /** Name the selected clips: each that is not named so already, in one transaction; nothing written takes the names of their own away. */
  const rename = (text: string) => void commit(now => {
    const locations = clipLocations(now);
    const ops = chosen.all.flatMap(({ id }) => {
      const clip = locations.get(id)?.clip;
      if (!clip) return [];
      const own = ownName(text, mediaName(clip));
      return own === (clip.name ?? null) ? [] : [{ op: 'set_clip' as const, timeline: now.id, id, name: own }];
    });
    return ops.length > 0 ? ops : null;
  });
  const tabName: Record<Tab, string> = { source: titles.length > 0 ? labels.title : labels.generator, video: labels.video, audio: labels.audio, file: t('File'), effects:t('Effects') };
  // The sections of the AI features of one clip chosen (spec of the video AI round, §17.1): Motion Estimation, Super Scale and Smart
  // Reframe in the Video tab after Retime and Scaling, the sound by models and the Music Editor of a clip of music in the Audio tab.
  // Each change of theirs is one transaction of the inspector, and what is refused is said at its top. None without an AI context.
  const ai = useAiContext();
  const aiClip = (clip: Clip | undefined): AiClipProps | null => (ai === null || !timeline || clip === undefined ? null : {
    bridge: ai.bridge, session, revision, project: ai.project, timeline, clip,
    onApply: ops => commit(() => ops), onProblem: said => setRefusal({ reason: null, text: said, longest: null }),
  });
  const oneVideo = chosen.video.length === 1 ? aiClip(chosen.video[0]) : null;
  const oneAudio = chosen.audio.length === 1 ? aiClip(chosen.audio[0]) : null;
  /** Whether a clip of sound is of music: its media's sound is, or its track's Track Category is. */
  const ofMusic = (clip: Clip) => {
    const of = clip.source.kind === 'media' ? (clip.source as { media: string }).media : null;
    return media.find(item => item.id === of)?.ai?.sound?.category === 'music'
      || (timeline !== null && clipLocations(timeline).get(clip.id)?.track.category === 'music');
  };

  let body;
  if (!timeline) body = <p className="caption">{words.hint.studio.timeline.empty}</p>;
  else if (cue) {
    body = <>
      <p className="inspector-what">{labels.subtitle}</p>
      <CuePanel key={cue.id} cue={cue} commit={commit} timeline={timeline} />
    </>;
  } else if (found) {
    body = <>
      <p className="inspector-what">{labels.transition} · {words.label.studio.timeline[found.transition.kind]}</p>
      <TransitionPanel transition={found.transition} track={found.track} timeline={timeline} commit={commit} />
    </>;
  } else if (chosen.all.length > 0) {
    body = <>
      <div className="inspector-what">
        <span className="inspector-name">{chosen.all.length === 1 ? name(chosen.all[0]) : null}</span>
        <span className="caption">{words.label.studio.media.selected(chosen.all.length)}</span>
        {mediaClips.length > 0 && <button type="button" className="icon-btn" aria-label={labels.changeSpeed} title={`${labels.changeSpeed} (R)`}
          disabled={chosen.locked} onClick={() => onSpeed(chosen.all.map(clip => clip.id))} data-test="open-speed"><Gauge size={14} /></button>}
      </div>
      {chosen.locked && <p className="caption" data-test="inspector-locked">{words.hint.studio.inspector.locked}</p>}
      <TextField key={chosen.all.map(clip => clip.id).join(' ')} name="clip_name" label={mt('Clip name')} value={commonName} allowEmpty disabled={chosen.locked} onCommit={rename} />
      {/* The multicam clip that the selected clips are cut from, and the angles of their picture and sound: nothing for other clips. */}
      <ClipMulticam clips={[...chosen.video.map(clip => ({ clip, kind: 'video' as const })), ...chosen.audio.map(clip => ({ clip, kind: 'audio' as const }))]}
        timeline={timeline} commit={commit} locked={chosen.locked} />
      {tabs.length > 1 && <div className="inspector-tabs" role="tablist" aria-label={words.label.studio.editPage.inspector}>
        {tabs.map(each => <button key={each} type="button" role="tab" aria-selected={each === shown} onClick={() => setTab(each)}>{tabName[each]}</button>)}
      </div>}
      <FieldsLocked.Provider value={chosen.locked}>
        {shown === 'effects' && chosen.video.length > 0 && <ClipEffects key={JSON.stringify([session, timeline.id, chosen.video.map(clip => clip.id)])}
          clips={chosen.video} timeline={timeline} media={media} commit={commit} bridge={bridge} session={session} revision={revision} frame={frame}
          onSeek={onSeek} onFusion={onFusion} />}
        {(shown === 'audio' || shown === 'effects') && chosen.audio.some(clip => clip.source.kind === 'nested') &&
          <p role="note" className="caption">{words.label.studio.nestedSoundTools}</p>}
        {shown === 'effects' && chosen.audio.filter(clip => clip.source.kind !== 'nested').map(clip => <section key={clip.id} aria-label={name(clip)}><strong>{name(clip)}</strong><InsertSlots bridge={bridge} session={session} revision={revision} timeline={timeline} target={{clip:clip.id}} seconds={frame * timeline.rate.den / timeline.rate.num} inline /></section>)}
        {shown === 'file' && <AudioConfig drafts={audioDrafts.current} key={JSON.stringify([session, timeline.id, chosen.audio.map(clip => clip.id)])}
          clips={chosen.audio.filter(clip => clip.source.kind === 'media')} timeline={timeline} media={media} commit={commit} bridge={bridge} session={session} />}
        {shown === 'source' && titles.length > 0 && <ClipTitle clips={titles} timeline={timeline} commit={commit} media={media} frame={frame} onSeek={onSeek} />}
        {shown === 'source' && colors.length > 0 && <ClipColor clips={colors} commit={commit} />}
        {shown === 'video' && <ClipVideo clips={chosen.video} timeline={timeline} commit={commit} media={media} frame={frame} onSeek={onSeek} onCurves={onCurves}
          engine={{ bridge, session, revision }} />}
        {shown === 'video' && oneVideo !== null && <>
          <MotionSection {...oneVideo} />
          <SuperScaleSection {...oneVideo} />
          <SmartReframe {...oneVideo} />
        </>}
        {shown === 'audio' && <ClipAudio key={JSON.stringify([session, timeline.id, chosen.audio.map(clip => clip.id)])} clips={chosen.audio} timeline={timeline} commit={commit}
          bridge={bridge} session={session} revision={revision} media={media} frame={frame} onSeek={onSeek} onFailure={error => setRefusal(refusalOf(error, words.hint.studio))} />}
        {shown === 'audio' && oneAudio !== null && <>
          <ClipSoundAi {...oneAudio} />
          {ofMusic(oneAudio.clip) && <MusicEditorSection {...oneAudio} />}
        </>}
      </FieldsLocked.Provider>
    </>;
  } else {
    body = <>
      <p className="caption">{words.hint.studio.inspectorEmpty}</p>
      <h3 className="inspector-section">{labels.settings}</h3>
      <TimelineSettings timeline={timeline} commit={commit} />
    </>;
  }
  return <div className="inspector" data-test="inspector">
    {refusal && <div className="inspector-problem" style={{ position: 'sticky', top: 0, zIndex: 3, background: 'var(--ink-1)' }} role="alert" >
      <p>{refusal.text}{refusal.longest !== null && <span> {words.hint.studio.inspector.longest(refusal.longest)}</span>}</p>
      {refusal.longest !== null && refusal.onLongest && <button type="button" className="btn btn-quiet" data-test="use-longest" disabled={!found || found.track.locked}
        onClick={() => { const { onLongest, longest } = refusal; setRefusal(null); onLongest?.(longest!); }}>{labels.useLongest(refusal.longest)}</button>}
      <button type="button" className="icon-btn" aria-label={words.label.close} onClick={() => setRefusal(null)}><X size={14} /></button>
    </div>}
    {body}
  </div>;
}

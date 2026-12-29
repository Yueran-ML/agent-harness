import { useId, useState } from 'react';
import { useWords } from '../../../app/locale';
import { Sheet } from '../../../app/Sheet';
import type { SoundAiLabel } from '../../../messages/soundAi';
import { VIDEO_AI_TRACK_CATEGORIES } from '../../../messages/videoAi';
import type { AiWindowProps } from '../../ai/context';
import type { ClipTrack, Timeline } from '../../engine';
import type { DeliveryStandard, VideoJobResult } from '../../videoAiEngine';
import { useFairlightText } from '../words';
import { JobState, MissingModels, missingFor, undoLast, useModelsListed, useSoundJob } from './soundJobs';
import '../../settings/settings.css';

/** What the windows of the AI tools give the dialog of the AI Audio Assistant: the timeline it mixes, and the selected clips on it. */
export type AudioAssistantDialogProps = AiWindowProps & { timeline: string; clips?: string[] };

/** The standards that the AI Audio Assistant mixes to, in the order of its menu (spec §15.6). */
export const DELIVERY_STANDARDS: readonly DeliveryStandard[] = ['ebu_r128', 'atsc_a85', 'streaming'];

/** The name of each standard, with the integrated loudness that it asks of the main bus (EBU R128 −23, ATSC A/85 −24, streaming −14 LUFS). */
export const STANDARD_NAMES = {
  ebu_r128: 'EBU R128 (−23 LUFS)', atsc_a85: 'ATSC A/85 (−24 LUFS)', streaming: 'Streaming (−14 LUFS)',
} as const satisfies Record<DeliveryStandard, SoundAiLabel>;

/** The loudness of the meter above which a timeline is taken to be made for streaming (between EBU R128's −23 and streaming's −14 LUFS). */
const STREAMING_ABOVE = -19;

/** The tracks of sound of a timeline, in its order. */
export function soundTracksOf(timeline: Timeline): ClipTrack[] {
  return timeline.tracks.filter((track): track is ClipTrack => track.kind === 'audio');
}

/**
 * The standard that the Audio Assistant offers first on a timeline: that of its loudness meter where it is EBU R128 or ATSC A/85,
 * streaming where the meter is set to a loudness above −19 LUFS (YouTube, Spotify and the like), else EBU R128.
 */
export function standardOf(timeline: Timeline | undefined): DeliveryStandard {
  const loudness = timeline?.audio?.loudness;
  if (loudness === undefined) return 'ebu_r128';
  if (loudness.standard === 'atsc_a85' || loudness.standard === 'ebu_r128') return loudness.standard;
  return loudness.target > STREAMING_ABOVE ? 'streaming' : 'ebu_r128';
}

/** What the mix turned on for a audio track: its Dialogue Leveler, Voice Isolation, a De-Esser, or the Ducker of a track of music. */
export type MixItem = 'leveler' | 'voice_isolation' | 'de_esser' | 'ducker';

/**
 * The items that the mix turned on for a audio track, in that order, as the result of the job `audio_assistant` tells them
 * (`tracks: [{track, category, leveler?, voice_isolation?, de_esser?, ducker?: [tracks]}]`, PROTOCOL.md, "Audio Assistant and Music
 * Editor"); none of a track that it does not name, or of a result that tells no tracks.
 */
export function mixedItems(result: VideoJobResult | undefined, track: string): MixItem[] {
  const tracks: unknown = result?.tracks;
  if (!Array.isArray(tracks)) return [];
  const told: unknown = tracks.find(each => each !== null && typeof each === 'object' && (each as { track?: unknown }).track === track);
  if (told === undefined || told === null || typeof told !== 'object') return [];
  const { leveler, voice_isolation: voice, de_esser: deEsser, ducker } = told as Record<string, unknown>;
  return [
    ...(leveler === true ? ['leveler' as const] : []),
    ...(voice === true ? ['voice_isolation' as const] : []),
    ...(deEsser === true ? ['de_esser' as const] : []),
    ...(Array.isArray(ducker) && ducker.length > 0 ? ['ducker' as const] : []),
  ];
}

/** A standard chosen in the menu, as one of the three; none for a value that is not one. */
function standardIn(value: string): DeliveryStandard | undefined {
  return DELIVERY_STANDARDS.find(each => each === value);
}

/**
 * The dialog of the AI Audio Assistant (Timeline > AI Tools > Audio Assistant; Reference Manual 20, pp. 983, 3889–3890; spec of the
 * video AI round, §15.6, §17.6), in the windows of the AI tools by the name `audio_assistant`. The Delivery Standard is chosen from
 * its menu (EBU R128, ATSC A/85 or streaming, the timeline's own loudness standard first) and Auto Mix asks the job `audio_assistant`
 * of the timeline, which sorts its tracks of sound into categories, colours them, levels the dialogue, isolates its voice and takes
 * the sibilance out where they need it, ducks the music under the dialogue, and sets the main bus to the loudness of the standard
 * with a limiter: one step. The dialog then shows the progress of the mix with Cancel (p. 3890: "the progress of the mixing process
 * with an option to cancel it"); a mix of the timeline that was asked before it opened, by the agent or by the dialog closed since,
 * is followed the same way. Once the mix is done it says so, lists each audio track with the category that it now has, says how a
 * track in the wrong category is put right, and offers Undo Mix, which takes the mix back in one step while nothing changed since
 * (p. 3890: "make further adjustments or completely undo it"). A mix that failed says why, with Download where a model is missing;
 * the models that the mix runs and that are not installed are said above the controls (spec §17.2).
 */
export function AudioAssistantDialog({ ctx, onClose, timeline }: AudioAssistantDialogProps) {
  const words = useWords();
  const labels = words.label.studio.soundAi;
  const hints = words.hint.studio.soundAi;
  const ai = words.label.studio.videoAi;
  const t = useFairlightText();
  const id = useId();
  const shown = ctx.project.timelines.find(each => each.id === timeline);
  const tracks = shown === undefined ? [] : soundTracksOf(shown);
  const hasSound = tracks.some(track => track.clips.length > 0);
  const [standard, setStandard] = useState<DeliveryStandard>(() => standardOf(shown));
  const [undone, setUndone] = useState(false);
  const [rejected, setRejected] = useState<number | null>(null);
  const mix = useSoundJob(ctx, 'audio_assistant', { timeline }, { adopt: true, onEnded: () => setUndone(false) });
  const listed = useModelsListed(ctx.bridge, ctx.session, true);
  const missing = missingFor(listed, 'audio_assistant');
  const openModels = (id?: string) => ctx.openSettings('ai', id);
  // The mix as it ended, once it has.
  const last = mix.running ? null : mix.job;
  const done = last !== null && last.outcome === 'done' && !undone;
  // Only the engine can distinguish background updates from a newer undo step.
  const undoable = last !== null && last.outcome === 'done' && !undone && last.revision !== undefined && last.revision !== rejected && ctx.revision >= last.revision;

  const autoMix = () => {
    if (!hasSound || mix.running) return;
    setUndone(false);
    void mix.ask({ kind: 'audio_assistant', timeline, standard });
  };
  const undo = async () => {
    if (!undoable || last?.revision === undefined) return;
    const revision = await undoLast(ctx.bridge, ctx.session, last.revision, words.hint.studio.videoAi, problem => ctx.onProblem(problem));
    if (revision === 'stale') {
      setRejected(last.revision);
      ctx.onProblem(hints['The project changed after the mix, so Undo Mix would take back another change.']);
    } else if (revision !== null) setUndone(true);
  };
  /** The name of what the mix turned on: the items of the sound by models in their words, the De-Esser and the Ducker in Fairlight's. */
  const itemName = (item: MixItem): string => {
    if (item === 'leveler') return labels['Dialogue Leveler'];
    if (item === 'voice_isolation') return labels['Voice Isolation'];
    return t(item === 'de_esser' ? 'De-Esser' : 'Ducker');
  };
  /** A audio track as the end of the mix lists it: its name, the category that it now has, and what the mix turned on for it. */
  const trackLine = (track: ClipTrack): string => [
    track.name, ai[VIDEO_AI_TRACK_CATEGORIES[track.category ?? 'none']], ...mixedItems(last?.result, track.id).map(itemName),
  ].join(' · ');

  const foot = <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="audio-assistant-close">{words.label.close}</button>
    {done && <button type="button" className="btn" disabled={!undoable} onClick={() => { void undo(); }}
      title={undoable ? undefined : hints['The project changed after the mix, so Undo Mix would take back another change.']}
      data-test="audio-assistant-undo">{labels['Undo Mix']}</button>}
    {!mix.running && <button type="button" className="btn btn-main" disabled={!hasSound} onClick={autoMix}
      data-test="audio-assistant-mix">{labels['Auto Mix']}</button>}
  </>;

  return <Sheet title={ai['AI Audio Assistant']} onClose={onClose} foot={foot}>
    <div className="project-settings-panel" data-test="audio-assistant-dialog" data-timeline={timeline}>
      {!hasSound && <p className="project-settings-problem" role="alert" data-test="audio-assistant-no-sound">
        {hints['This timeline has no sound to mix.']}
      </p>}
      {mix.running ? <>
        <p data-test="audio-assistant-progress">{labels['Mix Progress']}</p>
        <JobState job={mix.job} running test="audio-assistant-job" onCancel={mix.cancel} onDownload={openModels} />
      </> : <>
        <MissingModels missing={missing} test="audio-assistant-models" onDownload={openModels} />
        <div className="project-setting" data-test="audio-assistant-standard-row">
          <label className="setting-name" htmlFor={`${id}-standard`}>{labels['Delivery Standard']}</label>
          <div className="project-setting-value">
            <select id={`${id}-standard`} className="field" value={standard} data-test="audio-assistant-standard"
              onChange={event => setStandard(standardIn(event.target.value) ?? standard)}>
              {DELIVERY_STANDARDS.map(each => <option key={each} value={each}>{labels[STANDARD_NAMES[each]]}</option>)}
            </select>
          </div>
          <p className="caption project-setting-hint">
            {hints['The Audio Assistant sorts the tracks into dialogue, music and effects, evens out the dialogue, ducks the music under it and sets the main bus to the loudness of the standard.']}
          </p>
        </div>
        <JobState job={last} running={false} test="audio-assistant-job" onDownload={openModels} />
        {done && <div className="project-setting-hint" role="status" data-test="audio-assistant-done">
          <p>{hints['The mix is done. Play it back and change what you like, or undo it in one step.']}</p>
          <ul className="caption" data-test="audio-assistant-tracks">
            {tracks.map(track => <li key={track.id} data-track={track.id} data-category={track.category ?? 'none'}>{trackLine(track)}</li>)}
          </ul>
          <p className="caption">{hints['If a track is in the wrong category, set its Track Category in the menu of its header and mix again.']}</p>
        </div>}
        {undone && <p className="project-setting-hint" role="status" data-test="audio-assistant-undone">{hints['The mix is undone.']}</p>}
      </>}
    </div>
  </Sheet>;
}

/**
 * The sound by models of a clip, in the inspector's Audio tab (Reference Manual 20, pp. 974–979; spec of the video AI round, §3.10,
 * §15.3, §17.6): Voice Isolation, the Dialogue Leveler, the Dialogue Separator and the Music Remixer of the one clip of sound chosen,
 * each a section with its switch and its controls, as the Track FX of its strip has them (`fairlight/ai/TrackAiFx.tsx`). An item that
 * the clip sets is its own, over its track's (`sound_ai::in_force`): a clip that sets none shows its track's, and a change makes them
 * its own (`set_clip_ai {sound}`, one step, a slider dragged in a wire gesture); Use Track Settings takes its own away again. While
 * the stems or the envelope of its media are made, the section of what makes them says that it is analysing; the clip plays its sound
 * as it is meanwhile.
 *
 * Only a clip cut from media has a section of its own: what a clip cut from another timeline plays is the sound of that timeline's
 * clips, each by its own sound by models over the track it is mixed through (spec §15.1, `sound::plan`).
 */
import type { AiClipProps } from '../../ai/context';
import {
  SOUND_AI_ITEMS, SoundAiSection, forcedOf, setsNothing, useSoundModels, useSoundShell, type SoundAiOwner, type SoundAiPlace,
} from '../../fairlight/ai/TrackAiFx';
import { clipLocations } from '../../timeline/selection';

/** The sound by models of the one clip of sound chosen, in the inspector's Audio tab, over those of its track. */
export function ClipSoundAi({ bridge, session, revision, timeline, clip, onApply, onProblem }: AiClipProps) {
  const shell = useSoundShell();
  const located = clipLocations(timeline).get(clip.id);
  const track = located !== undefined && located.track.kind === 'audio' ? located.track : null;
  const owner: SoundAiOwner = { kind: 'clip', timeline: timeline.id, clip, track };
  const ofMedia = clip.source.kind === 'media' && track !== null;
  // What is installed of the models is read once there is an item in force, whose section then says which are missing (spec §17.2).
  const models = useSoundModels(bridge, session, ofMedia && !setsNothing(forcedOf(owner)));
  const place: SoundAiPlace = {
    owner, bridge, session, revision, locked: track?.locked === true, onApply, onProblem, jobs: shell.jobs, models, onDownload: shell.onDownload,
  };
  return <section className="inspector-ai inspector-sound-ai" data-test="clip-sound-ai" data-clip={clip.id}>
    {ofMedia && SOUND_AI_ITEMS.map(item => <SoundAiSection key={item} item={item} place={place} />)}
  </section>;
}

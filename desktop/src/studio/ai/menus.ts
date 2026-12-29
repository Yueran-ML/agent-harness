/**
 * The items of the menus of AI Tools (spec of the video AI round, §17.1 and §17.5): of the media pool's right click, of the Edit page's
 * Timeline > AI Tools and the Cut page's Timeline Actions, of the Fairlight page's IntelliCut and AI tools, of a clip of a multicam
 * clip, and the Track Category of an audio track's header. Each item calls its action (`actions/*.ts`), which asks the job or opens the
 * window that it names; an item that has nothing to work on is off. The labels are the words of video AI (`label.studio.videoAi`) that
 * the page gives, in English where none are given.
 */
import { VIDEO_AI_TRACK_CATEGORIES, videoAiLabelsEn } from '../../messages/videoAi';
import type { MenuItem } from '../color/ColorMenu';
import type { ClipTrack, Media, Project, Timeline } from '../engine';
import { clipLocations } from '../timeline/selection';
import type { Marks } from '../timeline/snap';
import type { AiContext } from './context';
import type { VideoAiLabels } from './reasons';
import { detectBeats, smartSwitch } from './actions/editTools';
import { analyzePeople, classifySound, clearClassification, openPeople } from './actions/people';
import { detectSceneCuts, openSceneDetector } from './actions/scenes';
import { audioAssistant, dialogueMatcher, setTrackCategory, voiceover } from './actions/sound';
import {
  checkerboard, clearTranscription, createSubtitles, detectSpeakers, importSubtitles, intelliScript, openTranscript, removeSilence, transcribe,
  transcribeMissing,
} from './actions/speech';

/** A Track Category of a audio track, or none. */
type Category = 'dialogue' | 'music' | 'effects' | 'other' | null;
/** The categories in the order of the header's menu, None last. */
const CATEGORIES: readonly Category[] = ['dialogue', 'music', 'effects', 'other', null];

/** Whether media has sound, which transcription, classification and beats read. */
const hasSound = (media: Media) => Boolean(media.facts.audio);
/** Whether media has moving pictures, which faces and scene cuts are found in. */
const hasPictures = (media: Media) => Boolean(media.facts.video) && media.facts.video?.still !== true;
/** Whether media has a transcript. */
const transcribed = (media: Media) => media.ai?.transcript !== undefined;
/** Whether the sound of media has a class. */
const classified = (media: Media) => media.ai?.sound !== undefined;
/** The ids of media. */
const idsOf = (media: readonly Media[]) => media.map(each => each.id);

/** The media of the project among those named, in the order of the project, each once. */
export function chosenMedia(project: Project, ids: readonly string[]): Media[] {
  const named = new Set(ids);
  return project.media.filter(each => named.has(each.id));
}

/** A timeline of the project, by its id. */
function timelineOf(project: Project, id: string): Timeline | undefined {
  return project.timelines.find(each => each.id === id);
}

/** The selected clips on a timeline that lie on tracks of sound, in the order chosen. */
export function soundClipsOf(timeline: Timeline, selection: readonly string[]): string[] {
  const locations = clipLocations(timeline);
  return selection.filter(id => locations.get(id)?.track.kind === 'audio');
}

/** The media that clips of a timeline are cut from (all of its clips where none is named), each once, in the order of the project. */
import { sourceMediaIds } from '../timeline/NestedSound';
function mediaOfClips(project: Project, timeline: Timeline, clips: readonly string[] | null): Media[] {
  const locations = clipLocations(timeline);
  const used = new Set<string>();
  for (const [id, { clip }] of locations) {
    if (clips === null || clips.includes(id)) for (const media of sourceMediaIds(project, clip, timeline.rate)) used.add(media);
  }
  return project.media.filter(each => used.has(each.id));
}

/**
 * The items of the AI Tools submenu of the media pool's right click, on the selected media (Reference Manual 20, pp. 413–415, 848): Audio
 * Transcription (Transcribe, Clear Transcription, Open Transcription, Speaker Detection), Analyze clips for people, Audio
 * Classification (Analyze, Clear Classification), Detect Music Beats, Create New Timeline Using IntelliScript, Scene Cut Detector and
 * People. None where the project has none of the media.
 */
export function poolAiItems(ctx: AiContext, chosen: readonly string[], labels: VideoAiLabels = videoAiLabelsEn): MenuItem[] {
  const media = chosenMedia(ctx.project, chosen);
  if (media.length === 0) return [];
  const all = idsOf(media);
  const sound = idsOf(media.filter(hasSound));
  const spoken = idsOf(media.filter(transcribed));
  const pictures = idsOf(media.filter(hasPictures));
  const first: string | undefined = pictures[0];
  return [
    { id: 'ai-transcription', label: labels['Audio Transcription'], items: [
      { id: 'ai-transcribe', label: labels.Transcribe, disabled: sound.length === 0, run: () => transcribe(ctx, sound) },
      { id: 'ai-clear-transcription', label: labels['Clear Transcription'], disabled: spoken.length === 0, run: () => clearTranscription(ctx, all) },
      { id: 'ai-open-transcription', label: labels['Open Transcription'], disabled: sound.length === 0, run: () => openTranscript(ctx, { media: sound }) },
      { id: 'ai-speaker-detection', label: labels['Speaker Detection'], disabled: spoken.length === 0, run: () => detectSpeakers(ctx, spoken) },
    ] },
    { id: 'ai-people', label: labels['Analyze clips for people'], disabled: pictures.length === 0, run: () => analyzePeople(ctx, pictures) },
    { id: 'ai-classification', label: labels['Audio Classification'], items: [
      { id: 'ai-classify', label: labels.Analyze, disabled: sound.length === 0, run: () => classifySound(ctx, sound) },
      { id: 'ai-clear-classification', label: labels['Clear Classification'], disabled: !media.some(classified), run: () => clearClassification(ctx, all) },
    ] },
    { id: 'ai-beats', label: labels['Detect Music Beats'], disabled: sound.length === 0, run: () => detectBeats(ctx, sound) },
    { id: 'ai-intelliscript', label: labels['Create New Timeline Using IntelliScript'], disabled: sound.length === 0, run: () => intelliScript(ctx, sound) },
    { id: 'ai-scene-detector', label: labels['Scene Cut Detector'], disabled: first === undefined, run: () => { if (first !== undefined) openSceneDetector(ctx, first); } },
    { id: 'ai-people-window', label: labels.People, run: () => openPeople(ctx) },
  ];
}

/**
 * The items of the Edit page's Timeline > AI Tools, and of the Cut page's Timeline Actions, on a timeline and the selected clips on it:
 * Audio Transcription (Transcribe the media of the selected clips, else of the timeline; Transcribe Missing Clips; Open Transcription of
 * the timeline; Speaker Detection), Create Subtitles from Audio, Import Subtitles, Detect Scene Cuts, Remove Silence and AI
 * Checkerboard to New Tracks of the clips of sound chosen, Detect Music Beats of their media, and Multicam SmartSwitch where the one
 * clip chosen is of a multicam clip. None where the project has no such timeline. The page's In and Out points (`marks`), where it
 * gives them, are what Create Subtitles from Audio and the Checkerboard work on from In to Out.
 */
export function timelineAiItems(
  ctx: AiContext, timeline: string, selection: readonly string[], labels: VideoAiLabels = videoAiLabelsEn, marks: Marks | null = null,
): MenuItem[] {
  const shown = timelineOf(ctx.project, timeline);
  if (shown === undefined) return [];
  const media = mediaOfClips(ctx.project, shown, selection.length > 0 ? selection : null);
  const sound = idsOf(media.filter(hasSound));
  const spoken = idsOf(mediaOfClips(ctx.project, shown, null).filter(transcribed));
  const soundClips = soundClipsOf(shown, selection);
  const soundOfClips = idsOf(mediaOfClips(ctx.project, shown, soundClips).filter(hasSound));
  return [
    { id: 'ai-transcription', label: labels['Audio Transcription'], items: [
      { id: 'ai-transcribe', label: labels.Transcribe, disabled: sound.length === 0, run: () => transcribe(ctx, sound) },
      { id: 'ai-transcribe-missing', label: labels['Transcribe Missing Clips'], run: () => transcribeMissing(ctx, timeline) },
      { id: 'ai-open-transcription', label: labels['Open Transcription'], run: () => openTranscript(ctx, { timeline }) },
      { id: 'ai-speaker-detection', label: labels['Speaker Detection'], disabled: spoken.length === 0, run: () => detectSpeakers(ctx, spoken) },
    ] },
    { id: 'ai-subtitles', label: labels['Create Subtitles from Audio'], run: () => createSubtitles(ctx, timeline, marks) },
    { id: 'ai-import-subtitles', label: labels['Import Subtitles'], run: () => importSubtitles(ctx, timeline) },
    { id: 'ai-detect-cuts', label: labels['Detect Scene Cuts'], run: () => detectSceneCuts(ctx, timeline, marks) },
    { id: 'ai-remove-silence', label: labels['Remove Silence'], disabled: soundClips.length === 0, run: () => removeSilence(ctx, timeline, soundClips) },
    { id: 'ai-checkerboard', label: labels['AI Checkerboard to New Tracks'], disabled: soundClips.length === 0, run: () => checkerboard(ctx, timeline, soundClips, marks) },
    { id: 'ai-beats', label: labels['Detect Music Beats'], disabled: soundOfClips.length === 0, run: () => detectBeats(ctx, soundOfClips) },
    ...(selection.length === 1 ? multicamAiItems(ctx, timeline, selection[0], labels) : []),
  ];
}

/**
 * The items of the Fairlight page's IntelliCut and AI tools, on a timeline and the selected clips on it (Reference Manual 20, pp.
 * 3791–3793): IntelliCut (Remove Silence, AI Checkerboard to New Tracks) of the clips of sound chosen, the AI Audio Assistant of the
 * timeline, the Dialogue Matcher of the clips of sound chosen, Detect Music Beats of their media, and Voiceover, which speaks a text
 * with Breeze TTS 2 and places it on the audio track chosen (`track`, else that of the first clip of sound chosen) or a new one.
 * None where the project has no such timeline. The page's In and Out points (`marks`), where it gives them, are what the Checkerboard
 * works on from In to Out.
 */
export function fairlightAiItems(
  ctx: AiContext, timeline: string, selection: readonly string[], labels: VideoAiLabels = videoAiLabelsEn, marks: Marks | null = null,
  track: string | null = null,
): MenuItem[] {
  const shown = timelineOf(ctx.project, timeline);
  if (shown === undefined) return [];
  const soundClips = soundClipsOf(shown, selection);
  const sound = idsOf(mediaOfClips(ctx.project, shown, soundClips).filter(hasSound));
  const onTrack = track ?? (soundClips.length > 0 ? clipLocations(shown).get(soundClips[0])?.track.id ?? null : null);
  return [
    { id: 'ai-intellicut', label: labels.IntelliCut, items: [
      { id: 'ai-remove-silence', label: labels['Remove Silence'], disabled: soundClips.length === 0, run: () => removeSilence(ctx, timeline, soundClips) },
      { id: 'ai-checkerboard', label: labels['AI Checkerboard to New Tracks'], disabled: soundClips.length === 0, run: () => checkerboard(ctx, timeline, soundClips, marks) },
    ] },
    { id: 'ai-audio-assistant', label: labels['AI Audio Assistant'], run: () => audioAssistant(ctx, timeline) },
    { id: 'ai-dialogue-matcher', label: labels['Dialogue Matcher'], run: () => dialogueMatcher(ctx, timeline, soundClips) },
    { id: 'ai-beats', label: labels['Detect Music Beats'], disabled: sound.length === 0, run: () => detectBeats(ctx, sound) },
    { id: 'ai-voiceover', label: labels['Voiceover…'], run: () => voiceover(ctx, timeline, onTrack) },
  ];
}

/**
 * The item that a clip of a multicam clip adds to its right click: Multicam SmartSwitch (spec §13.7), off on a locked track. None for a
 * clip that is not cut from a multicam clip of the project.
 */
export function multicamAiItems(ctx: AiContext, timeline: string, clip: string, labels: VideoAiLabels = videoAiLabelsEn): MenuItem[] {
  const shown = timelineOf(ctx.project, timeline);
  const found = shown === undefined ? undefined : clipLocations(shown).get(clip);
  if (found === undefined) return [];
  const source = found.clip.source;
  if (source.kind !== 'nested' || timelineOf(ctx.project, source.timeline)?.multicam === undefined) return [];
  return [{ id: 'ai-smart-switch', label: labels['Multicam SmartSwitch'], disabled: found.track.locked, run: () => smartSwitch(ctx, timeline, clip) }];
}

export function clipSoundAiItems(ctx: AiContext, timeline: string, clip: string, labels: VideoAiLabels = videoAiLabelsEn): MenuItem[] {
  const shown = timelineOf(ctx.project, timeline);
  if (shown === undefined) return [];
  const found = clipLocations(shown).get(clip);
  if (found === undefined || found.track.kind !== 'audio') return [];
  const media = idsOf(mediaOfClips(ctx.project, shown, [clip]).filter(hasSound));
  return [{ id: 'ai-beats', label: labels['Detect Music Beats'], disabled: media.length === 0, run: () => detectBeats(ctx, media) }];
}

/** The audio track of a timeline, by its id. */
function soundTrackOf(timeline: Timeline, id: string): ClipTrack | undefined {
  const track = timeline.tracks.find(each => each.id === id);
  return track?.kind === 'audio' ? track : undefined;
}

/**
 * The Track Category items of the header of a audio track (spec §15.6 and §17.6): Dialogue, Music, Effects, Other and None, the
 * one in force checked; choosing another sets it, as one step. None for a track that is not of sound.
 */
export function trackAiItems(ctx: AiContext, timeline: string, track: string, labels: VideoAiLabels = videoAiLabelsEn): MenuItem[] {
  const shown = timelineOf(ctx.project, timeline);
  const found = shown === undefined ? undefined : soundTrackOf(shown, track);
  if (found === undefined) return [];
  const current: Category = found.category ?? null;
  return [{ id: 'ai-track-category', label: labels['Track Category'], items: CATEGORIES.map(category => ({
    id: `ai-track-category-${category ?? 'none'}`, label: labels[VIDEO_AI_TRACK_CATEGORIES[category ?? 'none']], checked: category === current,
    run: () => { if (category !== current) setTrackCategory(ctx, timeline, track, category); },
  })) }];
}

/** A submenu of AI Tools holding items, for a menu that has others (none where there are no items). */
export function aiToolsMenu(items: MenuItem[], labels: VideoAiLabels = videoAiLabelsEn): MenuItem[] {
  return items.length === 0 ? [] : [{ id: 'ai-tools', label: labels['AI Tools'], items }];
}

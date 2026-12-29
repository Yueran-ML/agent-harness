/**
 * What the desktop calls and hears of the AI features of video (the video AI round, spec of 2026-11-28 §7 and §19; PROTOCOL.md,
 * "Video AI"): the params and results of each method, the params of the two notifications of video jobs, and the jobs that may be
 * asked (`VideoJobAsk`), each with the fields of its kind. `PageMethods` and `EngineNotifications` of `engine.ts` name them.
 *
 * Media, timelines, clips, tracks, transitions and jobs are named by their ids, never by a file: a text file that a window reads or
 * writes (a script, subtitles, cuts) goes through the bridge (`chooseTextFile`, `saveTextFile`), and the engine is given its text.
 * Frames are frames of the timeline unless said: `frames` of a job of media are source frames, `[first, last]` inclusive.
 */
import type { Applied, Target } from './engine';
import type { DialogueLeveler, Transcript, TranscriptChange } from './videoAiModel';

// --- Video jobs (spec §7).

/** The kinds of video jobs, in the order of the engine's `KINDS` (spec §7.7). */
export const VIDEO_JOB_KINDS = [
  'transcribe', 'speakers', 'subtitles', 'intelliscript', 'remove_silence', 'checkerboard', 'scene_cuts', 'detect_cuts', 'people',
  'classify_sound', 'beats', 'reframe', 'smart_switch', 'speed_warp', 'smooth_cut', 'super_scale', 'ultra_nr', 'magic_mask', 'parts',
  'depth', 'normals', 'object_removal', 'face_track', 'stems', 'leveler', 'audio_assistant', 'music_edit', 'audio_pan',
] as const;
/** A kind of video job. */
export type VideoJobKind = typeof VIDEO_JOB_KINDS[number];
/** Where a job runs: the lane of the graphics card, or of the processor (spec §7.3). */
export type VideoJobLane = 'gpu' | 'cpu';
/** How a job that has not ended stands: waiting in its lane, or running. */
export type VideoJobState = 'queued' | 'running';
/** How a job ended. */
export type VideoJobOutcome = 'done' | 'cancelled' | 'failed';
/** Who asked a job: the page, the agent, or the command line; an engine's own job has none. */
export type VideoJobAsker = 'desktop' | 'agent' | 'cli';
/**
 * What a job is of: media, a timeline or one of its clips, tracks, transitions or nodes; empty for a project-wide job.
 */
export type VideoJobSubject =
  | Record<string, never>
  | { node: string }
  | { media: string }
  | { media: string[] }
  | { timeline: string }
  | { timeline: string; track: string }
  | { timeline: string; transition: string }
  | { timeline: string; clip: string }
  | { timeline: string; clip: string; node: string };
/** Source frames of media, `[first, last]` inclusive. */
export type FrameRange = [first: number, last: number];
/** Runs of the items that a job has made (source frames, or blocks of sound), each `[first, last]` inclusive. */
export type ItemRuns = [first: number, last: number][];
/** A rectangle in shares of the upright picture (x right, y down, 0..1): its left, top, width and height. */
export type ShareRect = [x: number, y: number, width: number, height: number];
/** A point in shares of the upright picture. */
export type SharePoint = [x: number, y: number];
/** A node that a job works on (spec §7.2): a corrector of a grade, or a node of a clip's composition. */
export type VideoJobTarget = { grade: Target; node: string } | { fusion: { timeline: string; clip: string; node: string } };
/** Which way a tracking job goes from its frame: either way, both, a frame forward or back, or the frame alone (spec §14.1). */
export type TrackDirection = 'forward' | 'reverse' | 'both' | 'one_forward' | 'one_reverse' | 'frame';
/** How scene cuts are found: by TransNetV2 where it is installed, or by the difference of colour between frames. */
export type SceneMethod = 'model' | 'classic';
/** The settings of Multicam SmartSwitch (spec §13.7). */
export interface SmartSwitchSettings {
  min_edit_s: number;
  delay_s: number;
  auto_wide: boolean;
  /** The angles that are wide, by their places from 0. */
  wide: number[];
  wide_frequency: 'low' | 'medium' | 'high';
  wide_at_ends: boolean;
  wide_in_silence: boolean;
  switch: 'video' | 'both';
  fast: boolean;
}
/** The standards that the AI Audio Assistant mixes to (spec §15.6). */
export type DeliveryStandard = 'ebu_r128' | 'atsc_a85' | 'streaming';

/** A job that may be asked (`video.job`), by its kind, with the fields of its kind (spec §7.2). */
export type VideoJobAsk =
  /** `language`: a short tag; `""` or none, the project's, else Auto. `speakers`: none, as the project's Speaker Detection. */
  | { kind: 'transcribe'; media: string; language?: string; speakers?: boolean; again?: boolean }
  /** Every transcribed media where `media` is left out; `reset` takes every speaker away. */
  | { kind: 'speakers'; media?: string[]; count?: number; reset?: boolean }
  /** `track`: the subtitle track replaced; none, the highest, or a new one. */
  | {
    kind: 'subtitles'; timeline: string; from?: number; to?: number; track?: string; language?: string; max_line?: number; lines?: number;
    gap_frames?: number;
  }
  | { kind: 'intelliscript'; media: string[]; script: string; name?: string }
  /** The selected clips, or the clips of `tracks` within `from`..`to`. */
  | {
    kind: 'remove_silence'; timeline: string; clips?: string[]; tracks?: string[]; from?: number; to?: number; by: 'level' | 'speech';
    threshold_db?: number; pre_head_ms?: number; post_tail_ms?: number; minimum_ms?: number; fades?: boolean; ripple?: boolean;
  }
  /** Clips of sound, or a range of the clips of a track. */
  | ({ kind: 'checkerboard'; timeline: string; speaker_label?: string } & ({ clips: string[] } | { track: string; from: number; to: number }))
  | { kind: 'scene_cuts'; media: string; frames?: FrameRange; method?: SceneMethod }
  | { kind: 'detect_cuts'; timeline: string; tracks?: string[]; from?: number; to?: number; threshold?: number; method?: SceneMethod }
  | { kind: 'people'; media: string[] }
  | { kind: 'classify_sound'; media: string[] }
  | { kind: 'beats'; media: string }
  /** Auto, or the box drawn at a source frame. */
  | { kind: 'reframe'; timeline: string; clips: string[]; object: { auto: Record<string, never> } | { box: ShareRect; frame: number } }
  | { kind: 'smart_switch'; timeline: string; clip: string; settings: SmartSwitchSettings }
  | { kind: 'speed_warp'; timeline: string; clip: string; frames?: FrameRange }
  | { kind: 'smooth_cut'; timeline: string; transition: string }
  | { kind: 'super_scale'; media: string }
  | { kind: 'ultra_nr'; timeline: string; clip: string; frames?: FrameRange }
  /** `frame`: the source frame to start at. */
  | { kind: 'magic_mask'; target: VideoJobTarget; direction: TrackDirection; frame: number }
  | { kind: 'parts'; target: VideoJobTarget; frames?: FrameRange }
  | { kind: 'depth'; target: VideoJobTarget; frames?: FrameRange }
  | { kind: 'normals'; target: VideoJobTarget; frames?: FrameRange }
  | { kind: 'object_removal'; target: VideoJobTarget }
  | { kind: 'face_track'; target: VideoJobTarget; direction: TrackDirection; frame: number }
  /** `rate` 48000; `layout`: the channels of the clip's layout, as the mixer's reader reads them (spec §15.1). */
  | { kind: 'stems'; media: string; process: 'voice' | 'separate' | 'remix'; strong?: boolean; rate: number; layout: number }
  | { kind: 'leveler'; media: string; settings: DialogueLeveler; rate: number }
  | { kind: 'audio_assistant'; timeline: string; standard: DeliveryStandard }
  /** `length`: the length wanted, in frames. */
  | { kind: 'music_edit'; timeline: string; clip: string; length: number }
  /** `point`: shares of the timeline's picture at `from`; `axis` is L–R only (spec §14.7). */
  | { kind: 'audio_pan'; timeline: string; track: string; from: number; to: number; axis: 'x'; point: SharePoint };
/** The fields of the job of a kind. */
export type VideoJobOf<K extends VideoJobKind> = Extract<VideoJobAsk, { kind: K }>;

/** What `video.job` is asked: the job, and the revision that it was asked at (refused as stale at another). */
export interface VideoJobParams { job: VideoJobAsk; revision?: number }
/** What `video.job` answers: the job's id (`vj` and a number), which its notifications name; that of the same job waiting or running. */
export interface VideoJobAsked { job: string }
/** What `video.job.cancel` is asked: the job stopped, which then ends as cancelled. */
export interface VideoJobCancelParams { job: string }
/** A job that waits or runs, as `video.jobs` tells it: `own` where it is the engine's own (spec §7.6). */
export interface VideoJobListed {
  job: string;
  kind: string;
  subject: VideoJobSubject;
  lane: VideoJobLane;
  state: VideoJobState;
  stage: string;
  share: number;
  own: boolean;
  asker?: VideoJobAsker;
}
/** What `video.jobs` answers: every job of the project that waits or runs, whoever asked it. */
export interface VideoJobsListed { jobs: VideoJobListed[] }
/**
 * The notification `video.job.progress`, told to every connection: the stage (`queued` first), how far it has come (0..1), the runs
 * of the items made where the kind makes a series, the kind's estimate of the seconds left, and whether it is the engine's own.
 */
export interface VideoJobProgress {
  job: string;
  kind: string;
  subject: VideoJobSubject;
  stage: string;
  share: number;
  done?: ItemRuns;
  eta?: number;
  own?: true;
}
/**
 * What a job made, or why it failed, as `video.job.finished` tells it (`result`), by its kind (spec §7.2): of `transcribe` the
 * transcript's digest, its language, its count of words and its engine; of `subtitles` and `subtitles.import` the track and its
 * cues; of `intelliscript` the timeline made; of `remove_silence` the frames taken out; of `super_scale` the file made; of a kind
 * that makes a series the runs held (`done`); of `music_edit` its options; and of a failure for a missing model (reason `model`)
 * the model, and the others that would do (`or`).
 */
export interface VideoJobResult {
  free?: number;
  keep_free?: number;
  room?: number;
  method?: SceneMethod;
  flow_failures?: number;
  flow_error?: string;
  short_by_db?: number;
  skipped?: string[];
  unread?: string[];
  laid?: number;
  sentences?: number;
  missing?: string[];
  transcript?: string;
  language?: string;
  words?: number;
  engine?: string;
  speakers?: unknown;
  track?: string;
  cues?: number;
  timeline?: string;
  removed?: number;
  tracks?: unknown;
  done?: ItemRuns;
  cuts?: unknown;
  people?: unknown;
  /** The category found of each media, by its id. */
  classes?: Record<string, string>;
  bpm?: number;
  meter?: number;
  beats?: unknown;
  clips?: unknown;
  path?: string;
  unfilled?: unknown;
  options?: { length: number; jumps?: number; ending?: boolean; changes: unknown[] }[];
  revision?: number;
  made?: boolean;
  standard?: DeliveryStandard;
  target?: number;
  bus?: unknown;
  reason?: string;
  points?: number;
  lost?: number | ItemRuns;
  inpainted?: boolean;
  model?: string | null;
  models?: string[];
  or?: string[];
}
/** The notification `video.job.finished`, told to every connection: how it ended, the revision of its commit, why it failed, and what it made. */
export interface VideoJobFinished {
  job: string;
  kind: string;
  subject: VideoJobSubject;
  outcome: VideoJobOutcome;
  revision?: number;
  reason?: string;
  message?: string;
  result?: VideoJobResult;
  own?: true;
}

// --- The cache of AI (spec §6).

/** What `video.cache` answers: the bytes that the derived cache of AI holds, its room, and its bytes and series by kind. */
export interface VideoCacheState { bytes: number; room: number; kinds: { kind: string; bytes: number; series: number }[] }
/** What `video.cache.clear` is asked: the series of a kind (every kind where none), of one media where given. */
export interface VideoCacheClearParams { kind?: string; media?: string }
/** What `video.cache.clear` answers: the bytes deleted. */
export interface VideoCacheCleared { bytes: number; skipped?: number }
/** What `video.series` is asked: a job as `video.job` would be asked it, which is not run. */
export interface VideoSeriesParams { job: VideoJobAsk }
/** What `video.series` answers: the runs held of each series that such a job makes, by its media (none for a kind that makes none). */
export interface VideoSeries { series: { media: string; done: ItemRuns }[] }

// --- Transcripts (spec §12.1–§12.4).

/** What `media.transcript` is asked. */
export interface MediaTranscriptParams { media: string }
/** What `media.transcript` answers: the transcript of the media, or none; its digest; and `stale` where it is of another file. */
export interface MediaTranscript { media: string; transcript: Transcript | null; digest?: string; stale?: true }
/** What `transcript.edit` is asked: changes of the transcript of a media, as one step. */
export interface TranscriptEditParams { media: string; changes: TranscriptChange[]; revision?: number }
/** What `transcript.edit` and `transcript.import` answer: the revision of the step, and the digest of the transcript as it now is. */
export interface TranscriptWritten { revision: number; digest: string }
/** The formats of a transcript or of subtitles written as text. */
export type TextFormat = 'text' | 'srt' | 'vtt';
/**
 * What `transcript.export` is asked: the transcript of a media, or of a timeline (of its tracks given), as text (each sentence with
 * its timecode and speaker where asked) or as subtitles broken by `max_line`, `lines` and `gap_frames`; deleted words left out
 * unless `deleted`.
 */
export type TranscriptExportParams = ({ media: string } | { timeline: string; tracks?: string[] }) & {
  format?: TextFormat; speakers?: boolean; speaker_label?: string; timecodes?: boolean; deleted?: boolean; max_line?: number; lines?: number; gap_frames?: number;
};
/** What `transcript.export` and `subtitles.export` answer: the text written, which the page saves through the bridge. */
export interface TextWritten { text: string; pending?: string[]; stale?: string[] }
/** What `transcript.import` is asked: the text of an SRT or WebVTT file made the media's transcript, as one step. */
export interface TranscriptImportParams { media: string; text: string; name?: string; revision?: number }
/** What `timeline.transcript` is asked: the words that the timeline plays, of its tracks given (every audio track on), within frames. */
export interface TimelineTranscriptParams { timeline: string; tracks?: string[]; from?: number; to?: number }
/** A word that a timeline plays: of which clip, track and media, which word of its media's transcript, and its frames of the timeline. */
export interface TimelineWord {
  clip: string;
  track: string;
  media: string;
  word: number;
  from: number;
  to: number;
  text: string;
  joined?: boolean;
  silence?: boolean;
  deleted?: boolean;
  speaker?: string;
}
/** What `timeline.transcript` answers: the words in the order of the timeline, and the clips whose media has no transcript yet. */
export interface TimelineTranscript { revision: number; words: TimelineWord[]; pending: string[] }
/** What `timeline.text_edit` is asked: the words of clips (indices into each clip's media transcript) cut out of the timeline. */
export interface TimelineTextEditParams {
  timeline: string;
  words: { clip: string; first: number; last: number }[];
  action: 'delete';
  tracks?: string[];
  revision?: number;
}
/** What `timeline.text_edit` answers: the revision of its one step, and the frames taken out. */
export interface TimelineTextEdited { revision: number; removed: number }

// --- Subtitles (spec §12.5).

/** What `subtitles.import` is asked: the text of an SRT or WebVTT file, put on a new subtitle track or in place of `track`. */
export interface SubtitlesImportParams { timeline: string; text: string; name?: string; track?: string; revision?: number }
/** What `subtitles.import` answers: the revision of its one step, the track, and the count of cues put on it. */
export interface SubtitlesImported { revision: number; track: string; cues: number }
/** What `subtitles.export` is asked: a subtitle track written as SRT or WebVTT. */
export interface SubtitlesExportParams { timeline: string; track: string; format: 'srt' | 'vtt' }

// --- Scene cuts (spec §13.1).

/** What `scene.probabilities` is asked: the probabilities of a cut of media's source frames, from `from` to `to`. */
export interface SceneProbabilitiesParams { media: string; from?: number; to?: number }
/** What `scene.probabilities` answers: how they were found, from which frame, as base64 of `f32` LE, and the runs held. */
export interface SceneProbabilities { media: string; method: SceneMethod; from: number; values: string; done: ItemRuns }
/** What `scene.add_to_pool` is asked: a media of each shot between the cuts given (source frames), into a bin. */
export interface SceneAddToPoolParams { subclip?: { from: number; name: string }; media: string; cuts: number[]; bin?: string; revision?: number }
/** What `scene.add_to_pool` answers: the revision of its one step, and the media added. */
export interface SceneAdded { revision: number; added: string[] }

// --- People (spec §13.2).

/** A person of the project as `people.list` tells it: the media it is seen in, its count of tracks of faces, and a face to show. */
export interface PersonListed {
  id: string;
  name: string;
  role: string;
  media: string[];
  tracks: number;
  sample?: { media: string; frame: number; rect: ShareRect };
  faces: FaceListed[];
}
/** What `people.list` answers: the people, and the tracks of faces given to nobody (Other People). */
export interface FaceListed { media: string; track: number; frame: number; rect: ShareRect; manual: boolean }
export interface PeopleListed { people: PersonListed[]; unassigned: number; others: FaceListed[] }
/** What `people.face` is asked: a square crop of a face of media at a source frame, `size` pixels (96, at most 256). */
export interface PeopleFaceParams { media: string; frame: number; rect: ShareRect; size?: number }
/** What `people.face` answers: the crop as a PNG (base64), and its size. */
export interface PeopleFace { png: string; width: number; height: number }
/** Who tracks of faces are given to: a person, nobody (Untag), or a new person of that name (New Person). */
export type PersonAssigned = string | null | { new: { name: string } };
/** What `people.assign` is asked: the tracks of faces of a media (their numbers) given to a person, as one step. */
export interface PeopleAssignParams { media: string; tracks: number[]; person: PersonAssigned; revision?: number }
/** What `people.assign` answers: the revision of its one step, and the person (a new one's id). */
export interface PeopleAssigned { revision: number; person: string | null }
/** What `people.reset` is asked (Reset Face Database). */
export interface PeopleResetParams { revision?: number }

// --- Smart bins and beats (spec §13.3, §13.5).

/** What `smart_bins.members` answers: the media of every smart bin, and the automatic collections with their names and media. */
export interface SmartBinsMembers { bins: { id: string; media: string[] }[]; auto: { id: string; name: string; media: string[] }[] }
/** What `media.beats` is asked. */
export interface MediaBeatsParams { media: string }
/** What `media.beats` answers: the beats in media time, which of them are downbeats, the tempo and the beats of a bar (0 where not told). */
export interface MediaBeats { beats_us: number[]; downbeats: number[]; bpm: number; meter: number }

// --- UltraNR, faces and the Dialogue Matcher (spec §10.5, §16.2, §15.5).

/** A rectangle in pixels of the original's picture: its left, top, width and height. */
export type PixelRect = [x: number, y: number, width: number, height: number];
/** What `video.nr_analyze` is asked: noise at a timeline frame, in a patch given in shares of the upright picture or in its flattest block. */
export interface NrAnalyzeParams { timeline: string; clip: string; frame: number; patch?: ShareRect }
/** What `video.nr_analyze` answers: thresholds of luma and chroma (0..100), and the patch in shares of the upright picture. */
export interface NrAnalyzed { luma: number; chroma: number; patch: ShareRect }
/** What `face.detect` is asked: the faces of a clip at a frame. */
export interface FaceDetectParams { timeline: string; clip: string; frame: number }
/** What `face.detect` answers: each face's box in shares of the upright picture, and its score. */
export interface FacesDetected { faces: { rect: ShareRect; score: number }[] }
/** The profile of a dialogue that the Dialogue Matcher captures: its loudness, its third-octave spectrum (31 bands, dB) and its RT60. */
export interface DialogueProfile { loudness: number; spectrum: number[]; rt60: number | null; model: string }
/** What `sound.dialogue_profile` is asked: the profile of a clip. */
export interface DialogueProfileParams { timeline: string; clip: string }
/** What `sound.dialogue_profile` answers. */
export interface DialogueProfiled { profile: DialogueProfile }
/** What `sound.match_dialogue` is asked: clips matched to a profile, as one step. */
export interface MatchDialogueParams { timeline: string; clips: string[]; profile: DialogueProfile; revision?: number }
/** What `sound.match_dialogue` answers: as `transaction.apply`. */
export type DialogueMatched = Applied & { skipped?: string[] };

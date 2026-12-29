import { useContext, useEffect, useId, useRef, useState, type KeyboardEvent } from 'react';
import { useWords } from '../../../app/locale';
import type { SoundAiSentence } from '../../../messages/soundAi';
import { useAiContext, type AiClipProps } from '../../ai/context';
import type { VideoJob } from '../../ai/useVideoJobs';
import type { Clip, Media, Project } from '../../engine';
import {
  JobState, MissingModels, isStale, missingFor, refusalText, sendAt, undoLast, useModelsListed, useSoundJob,
} from '../../fairlight/ai/soundJobs';
import type { Change } from '../../timeline/commands';
import { clipLocations } from '../../timeline/selection';
import { clockOf, durationCode, enteredDuration } from '../../timecode';
import type { VideoJobResult } from '../../videoAiEngine';
import { FieldsLocked } from '../fields';

// --- The versions of the music (spec §15.7).

/** The most versions offered (p. 978: "four versions of potential edits you can use appear … numbered 1-4"). */
export const MOST_VERSIONS = 4;
/** How long a clip's length must stay still after a trim, with Live Trim on, before its music is worked out again for it. */
export const LIVE_TRIM_MS = 400;
/** How many times in a row versions refused as stale are worked out again before the section gives up. */
const MOST_REWORKS = 2;

/**
 * A version of the music that the Music Editor worked out: its number (1 to 4), its length in frames, the edits that make it, and
 * whether it keeps the original's ending (p. 977: Resolve "will attempt to use the ending or fade of the original composition").
 */
export interface MusicVersion { number: number; length: number; changes: Change[]; ending: boolean }
/** The versions worked out for a length, with the revision of the project that their edits were worked out on. */
export interface MusicVersions { revision: number; length: number; versions: MusicVersion[] }
/** The version applied: its number, and the revision of the step that applied it (null where its edits were none, and no step was made). */
export interface AppliedVersion { number: number; revision: number | null }

/** Whether something is an edit or an operation as a transaction takes it: an object with its `op` or its `edit`. */
function isChange(value: unknown): value is Change {
  if (value === null || typeof value !== 'object') return false;
  const { op, edit } = value as { op?: unknown; edit?: unknown };
  return typeof op === 'string' || typeof edit === 'string';
}

/**
 * The versions that a `music_edit` job gives (`result.options`, spec §7.2 and §15.7), the first four, each numbered by its place:
 * those that keep the original's ending come first, then those that cut it (`ending: false`), as the job orders them. An option
 * whose length is not a number of frames or whose changes are not edits is left out, and the others keep their numbers.
 */
export function versionsOf(result: VideoJobResult | undefined): MusicVersion[] {
  const options = result?.options;
  const listed: readonly unknown[] = Array.isArray(options) ? options : [];
  return listed.slice(0, MOST_VERSIONS).flatMap((option, place) => {
    if (option === null || typeof option !== 'object') return [];
    const { length, changes } = option as { length?: unknown; changes?: unknown };
    if (typeof length !== 'number' || !Number.isInteger(length) || length <= 0 || !Array.isArray(changes) || !changes.every(isChange)) return [];
    return [{ number: place + 1, length, changes: [...changes], ending: !cutsEnding(option) }];
  });
}

/**
 * The revision that the versions of a `music_edit` job that ended are applied at (PROTOCOL.md, "Audio Assistant and Music Editor"):
 * that of the job's commit (`video.job.finished`) where the job found and committed the beats of the media (`result.made`), which
 * changes no clip and no id; else that of the snapshot that it worked the versions out on (`result.revision`); else, of a result that
 * tells neither, the revision that it was asked at. A project at another refuses the edits whole (`stale`), so that edits worked out
 * on one snapshot never land on another.
 */
export function workedAt(job: Pick<VideoJob, 'revision' | 'result'>, asked: number): number {
  const told = (job.result ?? {}) as { revision?: unknown; made?: unknown };
  if (told.made === true && typeof job.revision === 'number') return job.revision;
  return typeof told.revision === 'number' && Number.isInteger(told.revision) ? told.revision : asked;
}

/** Whether a version of a job's result cuts the original's ending (`ending: false`): those that keep it come first (spec §15.7). */
function cutsEnding(option: unknown): boolean {
  return option !== null && typeof option === 'object' && (option as { ending?: unknown }).ending === false;
}

/** The media that a clip is cut from, or none for a clip of another kind. */
export function mediaOf(project: Project, clip: Clip): Media | null {
  const source = clip.source;
  if (source.kind !== 'media') return null;
  const id = source.media;
  return project.media.find(each => each.id === id) ?? null;
}

// --- What the section keeps of each clip while the studio runs.

/** What the Music Editor of a clip keeps while its section is not shown (another tab, another clip chosen): kept per bridge, as the dialogs keep theirs. */
interface MusicKept {
  liveTrim: boolean;
  number: number | null;
  versions: MusicVersions | null;
  applied: AppliedVersion | null;
  /** The revisions that the section's own steps (and the undos of them) made, which are no trims. */
  own: number[];
}
const kept = new WeakMap<object, Map<string, MusicKept>>();
function keptOf(bridge: object, key: string): MusicKept | undefined {
  return kept.get(bridge)?.get(key);
}
function keep(bridge: object, key: string, value: MusicKept): void {
  let clips = kept.get(bridge);
  if (clips === undefined) {
    clips = new Map();
    kept.set(bridge, clips);
  }
  clips.set(key, value);
}

/** A request for versions that waits for the copy: for the beats of the media to be in it, or for a revision after one that was refused. */
interface Pending { length: number; then: number | null; beats: boolean; after: number | null }

/**
 * The AI Music Editor of a clip of music, in the inspector's Audio tab (Reference Manual 20, pp. 977–978; spec of the video AI round,
 * §15.7, §17.6), mounted on the one clip of sound chosen whose media's sound is music or whose track's Track Category is: anew for
 * each clip, so that one clip's versions are never another's.
 */
export function MusicEditorSection(props: AiClipProps) {
  return <MusicEditor key={`${props.session}/${props.timeline.id}/${props.clip.id}`} {...props} />;
}

/**
 * The Music Editor of one clip. Target Length is typed as timecode (the clip's length at first); Adjust finds the beats of the music
 * first where its media has none (the job `beats`, a step of its own), then asks the job `music_edit` for that length at the revision
 * of the copy that holds them, and applies the first of the versions that it works out, by `transaction.apply` at the revision that
 * they were worked out at (one step; a project that changed meanwhile refuses them, and they are worked out again). The four versions
 * then stand numbered 1 to 4, the one applied pressed: choosing another takes the one applied back (`history.undo`, only while its
 * step is still the latest) and applies the other, worked out again on the project as it was. With Live Trim on, a trim of the clip
 * asks again for its new length once the trim has stopped moving and applies the version of the same number (p. 978: "use the Trim
 * tools to resize the clip and dynamically retime the music"); the section's own steps are no trims. While a job runs, its progress
 * is shown with Cancel; one that failed says why. Where the media has no beats and the model that finds them is not installed, the
 * section says that they are found from the sound alone, with Download. Nothing changes on a locked track.
 */
function MusicEditor({ bridge, session, revision, project, timeline, clip, onProblem }: AiClipProps) {
  const words = useWords();
  const labels = words.label.studio.soundAi;
  const hints = words.hint.studio.soundAi;
  const ai = words.label.studio.videoAi;
  const ctx = useAiContext();
  const id = useId();
  const key = `${session}/${timeline.id}/${clip.id}`;
  const [stored] = useState(() => keptOf(bridge, key));
  const locked = useContext(FieldsLocked) || clipLocations(timeline).get(clip.id)?.track.locked === true;
  const media = mediaOf(project, clip);
  const clock = clockOf(timeline);
  const [target, setTarget] = useState(clip.length);
  const manual = useRef(false);
  useEffect(() => { if (!manual.current) setTarget(clip.length); }, [clip.length]);
  const [draft, setDraft] = useState<string | null>(null);
  const [liveTrim, setLiveTrim] = useState(stored?.liveTrim ?? false);
  const [versions, setVersions] = useState<MusicVersions | null>(stored?.versions ?? null);
  const [applied, setApplied] = useState<AppliedVersion | null>(stored?.applied ?? null);
  const [number, setNumber] = useState<number | null>(stored?.number ?? null);
  const [note, setNote] = useState<SoundAiSentence | null>(null);
  const [pending, setPending] = useState<Pending | null>(null);
  const [sending, setSending] = useState(false);
  // What the versions of the job asked last are asked for: the revision and the length, and the version to apply when they come.
  const asked = useRef<{ revision: number; length: number; then: number | null } | null>(null);
  const own = useRef(new Set<number>(stored?.own ?? []));
  // The clip's length as it was last seen, not by a trim: what a trim with Live Trim on is told from.
  const seen = useRef(clip.length);
  const reworks = useRef(0);
  const handlers = useRef({
    beatsEnded: (_job: VideoJob) => {}, musicEnded: (_job: VideoJob) => {}, trimmed: (_length: number) => {},
    askVersions: (_length: number, _at: number, _then: number | null) => {},
  });
  const listed = useModelsListed(bridge, session, media !== null && media.ai?.beats === undefined);
  const beats = useSoundJob(ctx, 'beats', { media: media?.id ?? '' }, { onEnded: job => handlers.current.beatsEnded(job) });
  const music = useSoundJob(ctx, 'music_edit', { timeline: timeline.id, clip: clip.id }, { onEnded: job => handlers.current.musicEnded(job) });
  const now = useRef({ revision, clip, media, applied, number });
  now.current = { revision, clip, media, applied, number };
  const busy = beats.running || music.running || sending || pending !== null;

  /** Ask for the versions of a length at a revision; `then` is the number of the version applied when they come. */
  const askVersions = (length: number, at: number, then: number | null) => {
    asked.current = { revision: at, length, then };
    void music.ask({ kind: 'music_edit', timeline: timeline.id, clip: clip.id, length }, at);
  };

  /** Work the versions of a length out anew, the beats of the media found first where it has none; `then` as above. */
  const adjust = (length: number, then: number | null) => {
    const at = now.current;
    if (ctx === null || at.media === null || locked) return;
    setNote(null);
    setVersions(null);
    setApplied(null);
    if (at.media.ai?.beats === undefined) {
      setPending({ length, then, beats: true, after: null });
      // A job of beats that the engine refused (which the studio says) leaves nothing to wait for.
      void beats.ask({ kind: 'beats', media: at.media.id }).then((named) => {
        if (named === null) setPending(old => (old !== null && old.beats ? null : old));
      });
      return;
    }
    askVersions(length, at.revision, then);
  };

  /** Work the versions out again after the revision `stale` was refused: at once where the copy has moved on, else once it does. */
  const rework = (length: number, then: number, stale: number) => {
    setVersions(null);
    setApplied(null);
    setNote('The project changed, so the versions are worked out again.');
    if (now.current.revision !== stale) askVersions(length, now.current.revision, then);
    else setPending({ length, then, beats: false, after: stale });
  };

  /** Apply a version by its edits, as one step at the revision that they were worked out at. */
  const applyVersion = async (worked: MusicVersions, version: MusicVersion) => {
    if (version.changes.length === 0) {
      setApplied({ number: version.number, revision: null });
      return;
    }
    setSending(true);
    const sent = await sendAt(bridge, session, worked.revision, version.changes);
    // The step's revision is the section's own before Live Trim may look at the clip again: its new length is no trim.
    if (sent.ok) own.current.add(sent.applied.revision);
    setSending(false);
    if (sent.ok) {
      reworks.current = 0;
      if (now.current.revision === sent.applied.revision) seen.current = now.current.clip.length;
      setApplied({ number: version.number, revision: sent.applied.revision });
      return;
    }
    if (isStale(sent.failure) && reworks.current < MOST_REWORKS) {
      reworks.current += 1;
      rework(worked.length, version.number, worked.revision);
      return;
    }
    onProblem(refusalText(sent.failure, words.hint.studio.videoAi));
  };

  /** Put the version `wanted` in the place of the one applied: the step of that one taken back, then the versions worked out again. */
  const replace = async (length: number, wanted: number, revision: number) => {
    setSending(true);
    const undone = await undoLast(bridge, session, revision, words.hint.studio.videoAi, onProblem);
    setSending(false);
    if (undone === 'stale') {
      setNote('The project changed after this version was applied, so another version cannot take its place.');
      return;
    }
    if (undone === null) return;
    own.current.add(undone);
    setApplied(null);
    setVersions(null);
    askVersions(length, undone, wanted);
  };

  /** Choose the version of a number among those worked out (the first where there is none of that number). */
  const choose = (worked: MusicVersions, wanted: number) => {
    const version = worked.versions.find(each => each.number === wanted) ?? worked.versions[0];
    if (version === undefined || locked) return;
    setNumber(version.number);
    const was = now.current.applied;
    if (was !== null && was.revision !== null) {
      if (was.number === version.number) return;
      // Only the latest step is taken back: the one applied must still be it.
      // The engine validates the last undoable revision. An intervening
      // background analysis may advance the project without adding an undo step.
      void replace(worked.length, version.number, was.revision);
      return;
    }
    void applyVersion(worked, version);
  };

  const beatsEnded = (job: VideoJob) => {
    // The versions wait for the beats in the copy; beats that could not be found end the wait, and the job says why.
    if (job.outcome !== 'done') setPending(old => (old !== null && old.beats ? null : old));
  };

  const musicEnded = (job: VideoJob) => {
    const wanted = asked.current;
    if (job.outcome !== 'done' || wanted === null) return;
    const worked: MusicVersions = { revision: workedAt(job, wanted.revision), length: wanted.length, versions: versionsOf(job.result) };
    setVersions(worked);
    if (worked.versions.length === 0) {
      setNote('No version of this music comes within half a beat of that length.');
      return;
    }
    if (wanted.then !== null) choose(worked, wanted.then);
  };

  /** A trim with Live Trim on: the music worked out again for the clip's new length, and the version of the same number applied. */
  const trimmed = (length: number) => {
    if (music.running) music.cancel();
    manual.current = false;
    setTarget(length);
    setDraft(null);
    adjust(length, now.current.number ?? 1);
  };

  handlers.current = { beatsEnded, musicEnded, trimmed, askVersions };

  // Versions asked while the copy lacks what they need: once it holds the beats of the media, or has moved past a revision refused.
  const hasBeats = media?.ai?.beats !== undefined;
  useEffect(() => {
    if (pending === null) return;
    if (pending.beats && !hasBeats) return;
    if (pending.after !== null && revision === pending.after) return;
    setPending(null);
    handlers.current.askVersions(pending.length, revision, pending.then);
  }, [pending, hasBeats, revision]);

  // Live Trim: a change of the clip's length that is no step of the section's own is a trim, worked out once it stops moving.
  useEffect(() => {
    if (!liveTrim || clip.length === seen.current) {
      seen.current = clip.length;
      return undefined;
    }
    if (sending || own.current.has(revision)) {
      seen.current = clip.length;
      return undefined;
    }
    const length = clip.length;
    const timer = setTimeout(() => {
      seen.current = length;
      handlers.current.trimmed(length);
    }, LIVE_TRIM_MS);
    return () => clearTimeout(timer);
  }, [liveTrim, clip.length, revision, sending]);

  // What the section keeps of the clip, for when it is shown again.
  useEffect(() => {
    keep(bridge, key, { liveTrim, number, versions, applied, own: [...own.current] });
  }, [bridge, key, liveTrim, number, versions, applied]);

  if (ctx === null) return null;
  const title = <h3 className="inspector-section">{ai['AI Music Editor']}</h3>;
  if (media === null) {
    return <section className="inspector-ai music-editor" data-clip={clip.id} data-test="music-editor-section">
      {title}
      <p className="caption inspector-note" data-test="music-editor-not-media">{hints['Only a clip cut from media has a Music Editor.']}</p>
    </section>;
  }

  /** The length typed, read as timecode: its frames, or null (and why) where it is no length. */
  const typed = (): number | null => {
    if (draft === null) return target;
    const frames = enteredDuration(draft, clock);
    if (frames === null || frames <= 0) {
      setNote('Type the length as timecode.');
      return null;
    }
    manual.current = frames !== clip.length;
    setTarget(frames);
    setDraft(null);
    setNote(null);
    return frames;
  };
  const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === 'Enter') typed();
    else if (event.key === 'Escape') setDraft(null);
  };
  const press = () => {
    if (busy) return;
    const length = typed();
    if (length !== null) adjust(length, 1);
  };
  const missing = hasBeats ? [] : missingFor(listed, 'music_edit');
  const openModels = (id?: string) => ctx.openSettings('ai', id);
  const pressed = applied?.number ?? null;
  /** What a version is said to be: its number, its length as timecode, and that it cuts the original's ending where it does. */
  const versionTitle = (version: MusicVersion) => [
    labels['Version {n}'].replace('{n}', String(version.number)), durationCode(version.length, clock), ...(version.ending ? [] : [labels['Cuts the Ending']]),
  ].join(' · ');

  return <section className="inspector-ai music-editor" data-clip={clip.id} data-media={media.id} data-test="music-editor-section">
    {title}
    <p className="caption inspector-note">
      {hints['The Music Editor works with music that has a beat, such as pop or dance, and not with free-form or ambient music.']}
    </p>
    <MissingModels missing={missing} test="music-editor-models" onDownload={openModels}
      sentence={hints['The model that finds beats is not installed, so the beats are found from the sound alone and the bars are guessed.']} />
    <div className="inspector-row" data-field="music-editor-length">
      <label className="inspector-label" htmlFor={`${id}-length`}>{labels['Target Length']}</label>
      <span className="inspector-value">
        <input id={`${id}-length`} className="field mono inspector-text" value={draft ?? durationCode(target, clock)} disabled={locked}
          spellCheck={false} autoComplete="off" onChange={event => setDraft(event.target.value)} onBlur={() => { typed(); }} onKeyDown={onKey}
          data-test="music-editor-length" />
      </span>
    </div>
    <div className="inspector-row inspector-flag" data-field="music-editor-live-trim">
      <label className="inspector-label" htmlFor={`${id}-live`}>{labels['Live Trim']}</label>
      <span className="inspector-value">
        <input id={`${id}-live`} type="checkbox" checked={liveTrim} disabled={locked} onChange={event => setLiveTrim(event.target.checked)}
          data-test="music-editor-live-trim" />
      </span>
    </div>
    {liveTrim && <p className="caption inspector-note">{hints['Live Trim updates the music for the new length while this section is open.']}</p>}
    <div className="inspector-actions">
      <button type="button" className="btn" disabled={locked || busy} onClick={press} data-test="music-editor-adjust">{labels.Adjust}</button>
    </div>
    {!hasBeats && pending?.beats === true && <p className="caption inspector-note" data-test="music-editor-beats-first">
      {hints['The beats of the music are found first, as a step of their own.']}
    </p>}
    <JobState job={beats.job} running={beats.running} test="music-editor-beats" onCancel={beats.cancel} onDownload={openModels} />
    <JobState job={music.job} running={music.running} test="music-editor-job" onCancel={music.cancel} onDownload={openModels} />
    {versions !== null && versions.versions.length > 0 && <div className="inspector-row" data-field="music-editor-versions">
      <span className="inspector-label">{labels.Versions}</span>
      <span className="inspector-value">
        <span className="inspector-segments" role="group" aria-label={labels.Versions}>
          {versions.versions.map(version => <button key={version.number} type="button" className="btn btn-quiet" aria-pressed={pressed === version.number}
            disabled={locked || busy} title={versionTitle(version)} onClick={() => choose(versions, version.number)} data-version={version.number}
            data-length={version.length} data-ending={version.ending} data-test="music-editor-version">{version.number}</button>)}
        </span>
      </span>
    </div>}
    {applied !== null && applied.revision !== null && <p className="caption inspector-note">{hints['Choosing another version takes this one back first.']}</p>}
    {note !== null && <p className="caption inspector-note" role="status" data-test="music-editor-note">{hints[note]}</p>}
  </section>;
}

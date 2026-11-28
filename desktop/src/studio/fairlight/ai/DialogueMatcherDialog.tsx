import { useId, useState } from 'react';
import { Download } from 'lucide-react';
import { useWords } from '../../../app/locale';
import { Sheet } from '../../../app/Sheet';
import type { SoundAiLabel, SoundAiSentence } from '../../../messages/soundAi';
import type { AiWindowProps } from '../../ai/context';
import { reasonOf } from '../../ai/reasons';
import { defaultEq } from '../../audio/processorModel';
import {
  callEngine, type AudioParam, type Clip, type ClipTrack, type EqKind, type Equalizer, type Media, type Op, type Timeline,
} from '../../engine';
import { clipName } from '../../timecode';
import { clipLocations } from '../../timeline/selection';
import type { DialogueProfile } from '../../videoAiEngine';
import type { SoundAi } from '../../videoAiModel';
import { cleanSound, clipSoundOp, sameSettings, setsNothing } from './TrackAiFx';
import { MissingModels, missingFor, refusalText, sendAt, useModelsListed } from './soundJobs';
import '../../settings/settings.css';

/** What the windows of the AI tools give the dialog of the Dialogue Matcher: the timeline, and the clips of sound chosen on it. */
export type DialogueMatcherDialogProps = AiWindowProps & { timeline: string; clips?: string[] };

// --- What the dialog keeps while the studio runs.

/** A dialogue profile captured, with what it was captured from: the timeline and the clip, and their names as they were then. */
export interface CapturedProfile { timeline: string; clip: string; label: string; profile: DialogueProfile }

/** What a clip had of what applying a profile sets, as it was before: its volume, its equaliser and its own sound by models. */
export interface ClipBefore { gain_db: AudioParam; eq: Equalizer | null; sound: SoundAi | null }

/**
 * What the Dialogue Matcher keeps for a session of the engine while the studio runs, as Resolve keeps a profile captured until
 * another is (pp. 982–983: captured from one clip, applied later to others): the profile captured last, and each clip of a timeline
 * as it was before a profile was first applied to it, by `timeline/clip`, which Remove puts back.
 */
export interface MatcherStore { session: number; captured: CapturedProfile | null; before: Map<string, ClipBefore> }

/** The store of each engine's bridge: another session of the engine begins with an empty one. */
const stores = new WeakMap<object, MatcherStore>();

/** What the Dialogue Matcher keeps for the session of an engine's bridge. */
export function matcherStore(bridge: object, session: number): MatcherStore {
  const kept = stores.get(bridge);
  if (kept !== undefined && kept.session === session) return kept;
  const made: MatcherStore = { session, captured: null, before: new Map() };
  stores.set(bridge, made);
  return made;
}

/** The key of a clip of a timeline among what the store keeps of clips before. */
const beforeKey = (timeline: string, clip: string) => `${timeline}/${clip}`;

// --- What is worked out without the page.

/**
 * Whether something is a dialogue profile as `sound.dialogue_profile` answers one (PROTOCOL.md, "Dialogue Leveler and Dialogue
 * Matcher"): its loudness, its spectrum in dB, its RT60 (`null` where the room's ring could not be timed, which the engine takes
 * back as it gave it) and its model.
 */
export function isProfile(value: unknown): value is DialogueProfile {
  if (value === null || typeof value !== 'object') return false;
  const { loudness, spectrum, rt60, model } = value as Record<string, unknown>;
  return typeof loudness === 'number' && Number.isFinite(loudness) && (rt60 === null || (typeof rt60 === 'number' && Number.isFinite(rt60)))
    && Array.isArray(spectrum) && spectrum.length > 0 && spectrum.every(band => typeof band === 'number' && Number.isFinite(band))
    && typeof model === 'string';
}

/** How long the room of a profile rings, as the dialog shows it: in seconds, or a dash where it could not be timed. */
export function reverbText(profile: DialogueProfile): string {
  const rt60: unknown = profile.rt60;
  return typeof rt60 === 'number' && Number.isFinite(rt60) ? `${rt60.toFixed(2)} s` : '—';
}

/** A clip of sound chosen for the Dialogue Matcher, with its track. */
export interface ChosenClip { clip: Clip; track: ClipTrack }

/** The clips of sound of a timeline among those chosen, in the order chosen, each once; none of a timeline that the project lacks. */
export function chosenClips(timeline: Timeline | undefined, chosen: readonly string[]): ChosenClip[] {
  if (timeline === undefined) return [];
  const locations = clipLocations(timeline);
  return [...new Set(chosen)].flatMap((id) => {
    const located = locations.get(id);
    return located !== undefined && located.track.kind === 'audio' ? [{ clip: located.clip, track: located.track }] : [];
  });
}

/** What a clip chosen is called in the dialog: the name that it shows, then its track's. */
export function clipLabel(chosen: ChosenClip, media: readonly Media[]): string {
  return `${clipName(chosen.clip, media) ?? chosen.clip.id} · ${chosen.track.name}`;
}

/** What a profile is said to be captured from: the timeline's name and the clip's, as they are when it is captured. */
export function profileLabel(timeline: Timeline, clip: Clip, media: readonly Media[]): string {
  return `${timeline.name} / ${clipName(clip, media) ?? clip.id}`;
}

/** The sound by models that a clip sets of its own, none where it sets nothing. */
function ownSound(clip: Clip): SoundAi | null {
  const sound = clip.ai?.sound;
  return sound === undefined || setsNothing(sound) ? null : cleanSound(sound);
}

/** What a clip has now of what applying a profile sets: its volume, its equaliser and its own sound by models, copied. */
export function beforeOf(clip: Clip): ClipBefore {
  return { gain_db: structuredClone(clip.gain_db), eq: clip.eq === undefined ? null : structuredClone(clip.eq), sound: ownSound(clip) };
}

/**
 * What Remove leaves a clip of which nothing was kept (matched before the project was opened): its volume at 0 dB where it is one
 * number (keys of volume are the user's, and kept), and its equaliser as it is but off; its sound by models as it is.
 */
export function neutralOf(clip: Clip): ClipBefore {
  return { gain_db: typeof clip.gain_db === 'number' ? 0 : clip.gain_db, eq: clip.eq === undefined ? null : { ...clip.eq, on: false }, sound: ownSound(clip) };
}

/** The kinds of the four bands of an equaliser that the Dialogue Matcher fits (PROTOCOL.md): a low shelf, two peaks, a high shelf. */
const FITTED: readonly EqKind[] = ['low_shelf', 'bell', 'bell', 'high_shelf'];

/**
 * Whether a clip looks matched to a profile: its equaliser is on, of the four bands that the Dialogue Matcher fits, each band on, as
 * no equaliser of a new clip is (its outer bands are a high pass and a low pass, off). Remove takes nothing off a clip of which
 * nothing was kept unless it looks matched, so that an equaliser set by hand is left as it is.
 */
export function looksMatched(clip: Clip): boolean {
  const eq = clip.eq;
  return eq !== undefined && eq.on && eq.bands.length === FITTED.length && eq.bands.every((band, at) => band.on && band.kind === FITTED[at]);
}

/**
 * The operations that take an applied profile off a clip (Remove Applied Profile, p. 983): of a clip that was kept as it was before,
 * its volume, its equaliser and its own sound by models put back (`set_clip {gain_db, eq}`, `set_clip_ai {sound}`); of another that
 * looks matched, its volume back at 0 dB and its equaliser off (`neutralOf`); of one that does not, none. Only what differs from now
 * is sent: nothing where nothing does. A clip that had no equaliser of its own before is given the one of a new clip, off.
 */
export function restoreOps(timeline: string, clip: Clip, before: ClipBefore | undefined): Op[] {
  if (before === undefined && !looksMatched(clip)) return [];
  const target = before ?? neutralOf(clip);
  const fields: { gain_db?: AudioParam; eq?: Equalizer } = {};
  if (!sameSettings(clip.gain_db, target.gain_db)) fields.gain_db = target.gain_db;
  const eq = target.eq ?? (clip.eq === undefined ? null : defaultEq(true));
  if (eq !== null && !sameSettings(clip.eq ?? null, eq)) fields.eq = eq;
  const ops: Op[] = fields.gain_db === undefined && fields.eq === undefined ? [] : [{ op: 'set_clip', timeline, id: clip.id, ...fields }];
  if (before !== undefined && !sameSettings(ownSound(clip), before.sound)) ops.push(clipSoundOp(timeline, clip.id, before.sound ?? {}));
  return ops;
}

/**
 * The operations of Remove on the clips given (of a timeline): each clip's own (`restoreOps`), by what was kept of it before, in
 * the order given; none of a clip on a locked track, which is not changed.
 */
export function removeOps(timeline: string, clips: readonly ChosenClip[], kept: (clip: string) => ClipBefore | undefined): Op[] {
  return clips.filter(each => !each.track.locked).flatMap(each => restoreOps(timeline, each.clip, kept(each.clip.id)));
}

/** The clips that a profile is applied to or taken off: those ticked, in the order chosen, but those on locked tracks. */
export function targetsOf(clips: readonly ChosenClip[], ticked: ReadonlySet<string>): ChosenClip[] {
  return clips.filter(each => ticked.has(each.clip.id) && !each.track.locked);
}

/**
 * The clips ticked when the dialog opens: every clip chosen that is not on a locked track but the one that the profile was captured
 * from, or, before one is captured, the reference clip, whose profile is captured first.
 */
export function firstTicked(clips: readonly ChosenClip[], timeline: string, captured: CapturedProfile | null, reference: string | null): Set<string> {
  const source = captured === null ? reference : captured.timeline === timeline ? captured.clip : null;
  return new Set(clips.filter(each => !each.track.locked && each.clip.id !== source).map(each => each.clip.id));
}

/** The reference clip when the dialog opens: the one that the profile was captured from where it is chosen, else the first chosen. */
export function firstReference(clips: readonly ChosenClip[], timeline: string, captured: CapturedProfile | null): string | null {
  const source = captured !== null && captured.timeline === timeline ? clips.find(each => each.clip.id === captured.clip) : undefined;
  return (source ?? clips[0])?.clip.id ?? null;
}

/** What the dialog is doing while the engine answers, by the label that it shows. */
type Busy = 'capture' | 'apply' | 'remove';
const BUSY = { capture: 'Capturing', apply: 'Applying', remove: 'Removing' } as const satisfies Record<Busy, SoundAiLabel>;

/** A row of the profile captured: its name and its value. */
function ProfileRow({ label, value, test }: { label: string; value: string; test: string }) {
  return <div className="project-setting">
    <span className="setting-name">{label}</span>
    <span className="project-setting-value" data-test={test}>{value}</span>
  </div>;
}

/**
 * The dialog of the Dialogue Matcher (Clip > AI Tools > Dialogue Matcher; Reference Manual 20, pp. 982–983; spec of the video AI
 * round, §15.5, §17.6), in the windows of the AI tools by the name `dialogue_matcher`, on the clips of sound chosen on a timeline.
 * Capture Dialogue Profile measures the dialogue of the reference clip (`sound.dialogue_profile`: its loudness, its long-term
 * spectrum and how long its room rings), which the dialog keeps for the session, as one profile is captured from a clip and applied
 * to others later; Apply Dialogue Profile matches the clips ticked to it (`sound.match_dialogue`, one step at the revision of the
 * copy: each clip's volume and equaliser, and the ambience of its Dialogue Separator where the reference is drier); Remove Applied
 * Profile puts back what a clip had before (one step), as it was kept when the profile was applied, or, of a clip matched before the
 * project was opened (its equaliser of the Matcher's shape, `looksMatched`), its volume at 0 dB and its equaliser off. Clips on
 * locked tracks are not changed. What the engine refuses is
 * said in the dialog, with Download where a model is missing; the model that finds speech, which both methods run where a clip's
 * media has no series of its speech yet, is said above the controls where it is not installed (spec §17.2).
 */
export function DialogueMatcherDialog({ ctx, onClose, timeline, clips = [] }: DialogueMatcherDialogProps) {
  const words = useWords();
  const labels = words.label.studio.soundAi;
  const hints = words.hint.studio.soundAi;
  const id = useId();
  const store = matcherStore(ctx.bridge, ctx.session);
  const shown = ctx.project.timelines.find(each => each.id === timeline);
  const chosen = chosenClips(shown, clips);
  const [captured, setCaptured] = useState<CapturedProfile | null>(store.captured);
  const [reference, setReference] = useState<string | null>(() => firstReference(chosen, timeline, store.captured));
  const [ticked, setTicked] = useState<ReadonlySet<string>>(() => firstTicked(chosen, timeline, store.captured, firstReference(chosen, timeline, store.captured)));
  const [busy, setBusy] = useState<Busy | null>(null);
  const [said, setSaid] = useState<SoundAiSentence | null>(null);
  const [problem, setProblem] = useState<{ text: string; model: boolean } | null>(null);
  const targets = targetsOf(chosen, ticked);
  const removable = removeOps(timeline, targets, clip => store.before.get(beforeKey(timeline, clip)));
  const openModels = () => ctx.openSettings('ai');
  // Both methods find the speech of a clip as the job `leveler` does, by Silero where its media's series of speech is not whole.
  const listed = useModelsListed(ctx.bridge, ctx.session, true);
  const missing = missingFor(listed, 'leveler');

  /** Begin a call of the engine: what was said before is let go. */
  const begin = (what: Busy) => { setBusy(what); setSaid(null); setProblem(null); };
  const refused = (failure: unknown) => {
    setProblem({ text: refusalText(failure, words.hint.studio.videoAi), model: reasonOf(failure) === 'model' });
  };

  const capture = async () => {
    const picked = chosen.find(each => each.clip.id === reference);
    if (picked === undefined || shown === undefined || busy !== null) return;
    begin('capture');
    try {
      const answer = await callEngine(ctx.bridge, 'sound.dialogue_profile', { timeline, clip: picked.clip.id }, { expectedSession: ctx.session });
      const profile: unknown = answer?.profile;
      if (!isProfile(profile)) {
        setProblem({ text: words.hint.studio.videoAi['It failed.'], model: false });
        return;
      }
      const kept: CapturedProfile = { timeline, clip: picked.clip.id, label: profileLabel(shown, picked.clip, ctx.project.media), profile };
      matcherStore(ctx.bridge, ctx.session).captured = kept;
      setCaptured(kept);
      setSaid('The profile is captured.');
    } catch (failure) {
      refused(failure);
    } finally {
      setBusy(null);
    }
  };

  const apply = async () => {
    if (captured === null || targets.length === 0 || busy !== null) return;
    // What each clip has now is kept before the engine changes it, at the revision that the profile is applied at.
    const before = targets.map(each => [each.clip.id, beforeOf(each.clip)] as const);
    begin('apply');
    try {
      await callEngine(ctx.bridge, 'sound.match_dialogue', {
        timeline, clips: targets.map(each => each.clip.id), profile: captured.profile, revision: ctx.revision,
      }, { expectedSession: ctx.session });
      const kept = matcherStore(ctx.bridge, ctx.session);
      // A clip matched again keeps what it had before the first profile, which Remove puts back.
      for (const [clip, was] of before) if (!kept.before.has(beforeKey(timeline, clip))) kept.before.set(beforeKey(timeline, clip), was);
      setSaid('The profile is applied.');
    } catch (failure) {
      refused(failure);
    } finally {
      setBusy(null);
    }
  };

  const remove = async () => {
    if (removable.length === 0 || busy !== null) return;
    const cleared = targets.map(each => each.clip.id);
    begin('remove');
    const sent = await sendAt(ctx.bridge, ctx.session, ctx.revision, removable);
    setBusy(null);
    if (!sent.ok) {
      refused(sent.failure);
      return;
    }
    const kept = matcherStore(ctx.bridge, ctx.session);
    for (const clip of cleared) kept.before.delete(beforeKey(timeline, clip));
    setSaid('The applied profile is removed.');
  };

  const tick = (clip: string, on: boolean) => setTicked((old) => {
    const next = new Set(old);
    if (on) next.add(clip); else next.delete(clip);
    return next;
  });

  const foot = <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="dialogue-matcher-close">{words.label.close}</button>
    <button type="button" className="btn" disabled={busy !== null || removable.length === 0} onClick={() => { void remove(); }}
      title={removable.length === 0 ? hints['There is nothing to remove from the clips chosen.'] : undefined}
      data-test="dialogue-matcher-remove">{labels['Remove Applied Profile']}</button>
    <button type="button" className="btn btn-main" disabled={busy !== null || captured === null || targets.length === 0}
      onClick={() => { void apply(); }} data-test="dialogue-matcher-apply">{labels['Apply Dialogue Profile']}</button>
  </>;

  return <Sheet title={words.label.studio.videoAi['Dialogue Matcher']} onClose={onClose} foot={foot}>
    <div className="project-settings-panel" data-test="dialogue-matcher-dialog" data-timeline={timeline}
      data-clips={chosen.map(each => each.clip.id).join(' ')}>
      <MissingModels missing={missing} test="dialogue-matcher-models" onDownload={openModels} />
      <section data-test="dialogue-matcher-profile">
        <p className="setting-name">{labels['Dialogue Profile']}</p>
        {captured === null ? <p className="caption" data-test="dialogue-matcher-no-profile">{hints['No dialogue profile is captured yet.']}</p> : <>
          <ProfileRow label={labels['Reference Clip']} value={captured.label} test="dialogue-matcher-source" />
          <ProfileRow label={labels.Loudness} value={`${captured.profile.loudness.toFixed(1)} LUFS`} test="dialogue-matcher-loudness" />
          <ProfileRow label={labels['Reverb Time']} value={reverbText(captured.profile)} test="dialogue-matcher-rt60" />
        </>}
      </section>
      {chosen.length === 0 ? <p className="project-settings-problem" role="alert" data-test="dialogue-matcher-no-clips">
        {hints['Choose one or more clips of sound on the timeline.']}
      </p> : <>
        <div className="project-setting" data-test="dialogue-matcher-reference-row">
          <label className="setting-name" htmlFor={`${id}-reference`}>{labels['Reference Clip']}</label>
          <div className="project-setting-value">
            <select id={`${id}-reference`} className="field" value={reference ?? ''} disabled={busy !== null}
              onChange={event => setReference(event.target.value)} data-test="dialogue-matcher-reference">
              {chosen.map(each => <option key={each.clip.id} value={each.clip.id}>{clipLabel(each, ctx.project.media)}</option>)}
            </select>
            <button type="button" className="btn" disabled={busy !== null || reference === null} onClick={() => { void capture(); }}
              data-test="dialogue-matcher-capture">{labels['Capture Dialogue Profile']}</button>
          </div>
          <p className="caption project-setting-hint">{hints['Choose the clip whose dialogue the others should sound like, and capture its profile.']}</p>
        </div>
        <div className="project-setting" data-test="dialogue-matcher-targets-row">
          <span className="setting-name">{labels['Clips to Match']}</span>
          <div className="project-setting-value" role="group" aria-label={labels['Clips to Match']}>
            {chosen.map(each => <label key={each.clip.id} className="project-check" data-clip={each.clip.id} data-locked={each.track.locked || undefined}>
              <input type="checkbox" checked={ticked.has(each.clip.id) && !each.track.locked} disabled={each.track.locked || busy !== null}
                onChange={event => tick(each.clip.id, event.target.checked)} data-test="dialogue-matcher-target" />
              <span>{clipLabel(each, ctx.project.media)}</span>
              {each.track.locked && <span className="caption" title={hints['A clip on a locked track is not changed.']}>{labels.Locked}</span>}
            </label>)}
          </div>
          <p className="caption project-setting-hint">
            {hints['Applying the profile sets the volume and the equaliser of each clip, and lowers the ambience of its Dialogue Separator where the reference is drier.']}
          </p>
          <p className="caption project-setting-hint">
            {`${hints['Remove puts back the volume, the equaliser and the sound by models that a clip had before its profile was applied.']} ${hints['Of a clip matched before the project was opened, Remove sets the volume to 0 dB and turns the equaliser off.']}`}
          </p>
        </div>
      </>}
      {busy !== null && <p className="caption" role="status" data-test="dialogue-matcher-busy">{labels[BUSY[busy]]}</p>}
      {said !== null && busy === null && <p className="project-setting-hint" role="status" data-test="dialogue-matcher-said">{hints[said]}</p>}
      {problem !== null && <div className="inspector-problem" role="alert" data-test="dialogue-matcher-problem">
        <p>{problem.text}</p>
        {problem.model && <button type="button" className="btn" onClick={openModels} data-test="dialogue-matcher-download">
          <Download size={13} aria-hidden="true" />{labels.Download}
        </button>}
      </div>}
    </div>
  </Sheet>;
}

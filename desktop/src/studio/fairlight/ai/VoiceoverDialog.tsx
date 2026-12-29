import { pageState, usePageState } from '../../pageState';
import { useCallback, useEffect, useId, useState, type ReactNode } from 'react';
import { Play, Save, Settings, X } from 'lucide-react';
import { useWords } from '../../../app/locale';
import { Sheet } from '../../../app/Sheet';
import type { VoiceBridge } from '../../../bridge';
import { filled } from '../../../messages/voice';
import type { AiWindowProps } from '../../ai/context';
import { EngineError, type ClipTrack, type Media, type Timeline } from '../../engine';
import { refusalText } from '../../inspector/refusal';
import { errorText, voiceFailure, VoiceProgressLine } from '../../settings/VoiceSettings';
import { transcriptOfMedia, transportState } from '../../transcript/rpc';
import type { Word } from '../../videoAiModel';
import {
  REFERENCE_SECONDS_MOST, referenceRangeOf, roundTenth, savedVoicesOf, voiceEventOf, voiceStatusOf, wordsSaid, type SavedVoice,
  type VoiceError, type VoiceProgress, type VoiceReference, type VoiceSayAsked, type VoiceStatus, type VoiceTake,
} from '../../voiceModel';
import '../../settings/settings.css';

/** What the windows of the AI tools give the Voiceover dialog: the timeline that a take is placed on, and the track chosen on it. */
export type VoiceoverDialogProps = AiWindowProps & { timeline: string; track?: string };

/** How the voice of a take is chosen: a voice saved before, a description of one, or a recording of a clip of the project. */
export type VoiceMode = 'saved' | 'design' | 'clone';

/** The track that a take is placed on where none of sound is chosen: a new one. */
const NEW_TRACK = '';
/** The largest seed that the program takes. */
const SEED_MOST = 2 ** 32 - 1;

/** The tracks of sound of a timeline, in its order. */
function soundTracksOf(timeline: Timeline | undefined): ClipTrack[] {
  return timeline === undefined ? [] : timeline.tracks.filter((track): track is ClipTrack => track.kind === 'audio');
}

/** The media of the pool that have sound, which a voice can be cloned from. */
export function clonableMedia(media: readonly Media[]): Media[] {
  return media.filter(each => each.facts.audio !== undefined && each.facts.audio !== null);
}

/** A seed as typed: none for an empty field (a random one), a whole number from 0 to 2³²−1, else null (no seed). */
export function seedOf(typed: string): number | undefined | null {
  if (typed.trim() === '') return undefined;
  const seed = Number(typed);
  return Number.isSafeInteger(seed) && seed >= 0 && seed <= SEED_MOST ? seed : null;
}

/**
 * The part of a clip that is asked to be cloned, as typed: its seconds from and to, which must lie in the clip, be in that order, and
 * be at most 15 seconds apart; null where they are not.
 */
export function rangeOf(from: string, to: string, media: Pick<Media, 'facts'> | undefined): { start: number; end: number } | null {
  if (media === undefined || from.trim() === '' || to.trim() === '') return null;
  const start = Number(from);
  const end = Number(to);
  const length = media.facts.duration.scale > 0 ? media.facts.duration.ticks / media.facts.duration.scale : 0;
  if (!Number.isFinite(start) || !Number.isFinite(end) || start < 0 || end <= start || end > length + 0.05) return null;
  return end - start <= REFERENCE_SECONDS_MOST + 1e-6 ? { start, end } : null;
}

/** A take as the dialog holds it: what the shell answered, and the address of its sound to play, once it is read. */
interface Made { take: VoiceTake; mode: VoiceMode; instruction?: string; seed?: number; reference?: VoiceReference }

/**
 * The Voiceover dialog of the Fairlight page (AI Tools > Voiceover…), in the windows of the AI tools by the name `voiceover`: a text
 * spoken by Breeze TTS 2, which runs in WSL or on Linux (its Voice section of the AI models settings installs it). The text may hold
 * sounds ([笑], (laugh)). Its voice is a saved one, one described in words, or one cloned from a part of a clip of the pool (at most
 * 15 seconds, its words filled in from the clip's transcription where there is one); a clone asks, at each take, that the user tick
 * that it is their own voice or one that they have the speaker's permission for, and the tick is cleared after each. A seed makes a
 * take again as it was; left empty, the page picks one at each take and shows it beside the take, so that a voice described is
 * saved with the seed it was heard with. Generate shows the sentences and seconds made, with Cancel; the take is played in the dialog, saved as a
 * voice, and placed at the playhead of the timeline on the audio track chosen or a new one, as one step (the shell takes its WAV,
 * which it wrote in the folder `Voiceover` beside the project, into the pool). Where Breeze is not installed, or cannot run on this
 * system, it says so, with a button to the Voice section of the settings; under it a line says that the speech is for
 * non-commercial use.
 */
export function VoiceoverDialog({ ctx, onClose, timeline, track }: VoiceoverDialogProps) {
  const words = useWords();
  const labels = words.label.studio.voice;
  const said = words.hint.studio.voice;
  const { voice } = ctx.bridge;
  const openSettings = () => {
    onClose();
    ctx.openSettings('ai', 'voice');
  };
  const title = labels.Voiceover;
  const settingsButton = <button type="button" className="btn" onClick={openSettings} data-test="voiceover-open-settings">
    <Settings size={13} aria-hidden="true" />{labels['Open voice settings']}</button>;
  const footnote = <p className="caption" data-test="voiceover-footnote">
    {said['Generated speech may be used for non-commercial purposes only (Breeze license).']}</p>;
  if (voice === undefined) {
    return <Sheet title={title} onClose={onClose} foot={<button type="button" className="btn" onClick={onClose} data-first>{words.label.close}</button>}>
      <div className="project-settings-panel" data-test="voiceover-dialog" data-state="unsupported">
        <p className="caption" data-test="voiceover-unavailable">{said['Voice generation is not available on this system.']}</p>
      </div>
    </Sheet>;
  }
  return <VoiceoverForm ctx={ctx} onClose={onClose} timeline={timeline} track={track} voice={voice}
    settingsButton={settingsButton} footnote={footnote} title={title} closeLabel={words.label.close} />;
}

function VoiceoverForm({ ctx, onClose, timeline, track, voice, settingsButton, footnote, title, closeLabel }: VoiceoverDialogProps & {
  voice: VoiceBridge; settingsButton: ReactNode; footnote: ReactNode; title: string; closeLabel: string;
}) {
  const words = useWords();
  const labels = words.label.studio.voice;
  const said = words.hint.studio.voice;
  const id = useId();
  const shown = ctx.project.timelines.find(each => each.id === timeline);
  const tracks = soundTracksOf(shown);
  const pool = clonableMedia(ctx.project.media);

  const [status, setStatus] = useState<VoiceStatus | null>(null);
  const [statusError, setStatusError] = useState<VoiceError | null>(null);
  const [voices, setVoices] = useState<SavedVoice[]>([]);
  const [voiceError, setVoiceError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const draft = pageState(ctx.bridge, ctx.session, 'voiceover');
  const [text, setText] = usePageState(draft, 'text', '');
  const [mode, setMode] = usePageState<VoiceMode>(draft, 'mode', 'design');
  const [chosenVoice, setChosenVoice] = usePageState(draft, 'chosenVoice', '');
  const [instruction, setInstruction] = usePageState(draft, 'instruction', '');
  const [media, setMedia] = usePageState(draft, 'media', '');
  const [from, setFrom] = usePageState(draft, 'from', '');
  const [to, setTo] = usePageState(draft, 'to', '');
  const [transcript, setTranscript] = usePageState(draft, 'transcript', '');
  const [heard, setHeard] = useState<readonly Word[] | null>(null);
  const [typed, setTyped] = usePageState(draft, 'typed', false);
  const [confirmed, setConfirmed] = useState(false);
  const [seed, setSeed] = usePageState(draft, 'seed', '');
  const [stopping, setStopping] = usePageState(draft, 'stopping', false);
  const [running, setRunning] = usePageState(draft, 'running', false);
  const [progress, setProgress] = usePageState<VoiceProgress | null>(draft, 'progress', null);
  const [takes, setTakes] = usePageState<Made[]>(draft, 'takes', []);
  const [made, setMade] = usePageState<Made | null>(draft, 'made', null);
  const [problem, setProblem] = usePageState<string | null>(draft, 'problem', null);
  const [note, setNote] = usePageState<string | null>(draft, 'note', null);
  const [saveName, setSaveName] = usePageState(draft, 'saveName', '');
  const [busy, setBusy] = usePageState(draft, 'busy', false);
  const [placeOn, setPlaceOn] = useState(() => (track !== undefined && tracks.some(each => each.id === track) ? track : NEW_TRACK));

  const platform = status?.platform ?? 'wsl';
  const failed = useCallback((error: VoiceError) => setProblem(errorText(error, said, platform)), [said, platform]);
  const thrown = useCallback((error: unknown) => setProblem(voiceFailure(error, said)), [said]);

  // Whether Breeze can speak, and the voices saved, asked once.
  useEffect(() => {
    let current = true;
    voice.status().then((answer) => {
      if (!current) return;
      if (answer.ok) { setStatusError(null); setStatus(voiceStatusOf(answer.result)); }
      else setStatusError(answer.error);
    }, (error: unknown) => {
      if (current) setStatusError({ code: 'program', message: error instanceof Error ? error.message : String(error) });
    });
    voice.voices().then((answer) => {
      if (!current) return;
      if (!answer.ok) { setVoiceError(errorText(answer.error, said, platform)); return; }
      setVoiceError(null);
      const listed = savedVoicesOf(answer.result);
      setVoices(listed);
      if (listed.length > 0 && !instruction && !text && !running && !made) {
        setMode(was => (was === 'design' ? 'saved' : was));
        setChosenVoice(was => (was === '' ? listed[0].name : was));
      }
    }, (error: unknown) => { if (current) setVoiceError(voiceFailure(error, said)); });
    return () => { current = false; };
  }, [voice, attempt]);

  // How far a take has come, as the shell tells it.
  useEffect(() => voice.onEvent((told) => {
    const event = voiceEventOf(told);
    if (event !== null && event.job === 'say' && event.state === 'running') setProgress(event.progress);
  }), [voice]);

  // The sound of the take, to play: read once it is made, and let go of when another is made or the dialog closes.
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    setUrl(null);
    if (!made) return;
    let live = true;
    let address: string | null = null;
    voice.take(made.take.take).then(bytes => {
      if (!live) return;
      if (!bytes) { setNote(said['The take could not be played.']); return; }
      address = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: 'audio/wav' }));
      setUrl(address);
    }).catch(() => { if (live) setNote(said['The take could not be played.']); });
    return () => { live = false; if (address !== null) URL.revokeObjectURL(address); };
  }, [voice, made, said]);

  // The clip chosen to clone from: its marked part (or its start) at most 15 seconds long, and its transcription, where it has one.
  const chosenMedia = pool.find(each => each.id === media);
  useEffect(() => {
    setHeard(null);
    if (chosenMedia === undefined) return;
    const range = referenceRangeOf(chosenMedia);
    if (!from) setFrom(String(roundTenth(range.start)));
    if (!to) setTo(String(roundTenth(range.end)));
    let current = true;
    transcriptOfMedia(ctx.bridge, ctx.session, chosenMedia.id).then((answer) => {
      if (current && answer.transcript !== null) setHeard(answer.transcript.words);
    }, () => {});
    return () => { current = false; };
    // The clip is followed by its id: a new copy of the project leaves it as it was.
  }, [media, ctx.bridge, ctx.session]);
  const range = rangeOf(from, to, chosenMedia);
  // What the transcription says in the part chosen, while the user has not typed the words themselves.
  const filledIn = heard !== null && !typed && range !== null ? wordsSaid(heard, range.start, range.end) : '';
  const spoken = typed ? transcript : filledIn !== '' ? filledIn : transcript;

  const saved = voices.find(each => each.name === chosenVoice);
  const cloning = mode === 'clone' || (mode === 'saved' && saved?.kind === 'recording');
  const seedValue = seedOf(seed);
  const reference: VoiceReference | undefined = mode === 'clone' && chosenMedia !== undefined && range !== null && spoken.trim() !== ''
    ? { media: chosenMedia.id, start: range.start, end: range.end, transcript: spoken.trim() } : undefined;
  const voiceReady = mode === 'saved' ? saved !== undefined : mode === 'design' ? instruction.trim() !== '' : reference !== undefined;
  const ready = status !== null && ((status.platform !== 'unsupported' && status.installed) || status.external);
  const hint = words.label.studio;
  const generationHint = !ready ? hint.studioVoiceReady : !text.trim() ? hint.studioVoiceText
    : !voiceReady ? hint.studioVoiceSource : seedValue === null ? hint.studioVoiceSeed : cloning && !confirmed ? hint.studioVoiceConfirm : undefined;
  const canGenerate = ready && !running && text.trim() !== '' && voiceReady && seedValue !== null && (!cloning || confirmed);

  const generate = () => {
    if (!canGenerate) return;
    // An empty seed is a random one, which the page picks so that the take can be made again and its voice saved as it sounds.
    const used = seedValue ?? (mode === 'saved' ? undefined : Math.floor(Math.random() * (SEED_MOST + 1)));
    const asked: VoiceSayAsked = {
      text: text.trim(),
      ...(mode === 'saved' && saved !== undefined ? { voice: saved.name } : {}),
      ...(mode === 'design' ? { instruction: instruction.trim() } : {}),
      ...(reference === undefined ? {} : { reference }),
      ...(used === undefined ? {} : { seed: used }),
      ...(cloning && confirmed ? { confirmed_clone: true } : {}),
    };
    // The tick is for this take alone.
    setConfirmed(false);
    setProblem(null);
    setNote(null);
    setProgress(null);
    setStopping(false);
    setRunning(true);
    voice.say(asked).then((answer) => {
      if (!answer.ok) {
        setRunning(false);
        if (answer.error.code === 'cancelled') setNote(said['Generating was canceled.']);
        else failed(answer.error);
        return;
      }
      const take = answer.result;
      setRunning(false);
      const result: Made = {
        take, mode, seed: used,
        ...(mode === 'design' ? { instruction: instruction.trim() } : {}),
        ...(reference === undefined ? {} : { reference }),
      };
      setMade(result);
      setTakes(old => [...old, result]);
    }, (error: unknown) => {
      setRunning(false);
      thrown(error);
    });
  };
  const cancel = () => {
    if (stopping) return;
    setStopping(true);
    const refused = () => { setStopping(false); setProblem(words.label.studio.cancelNotSent); };
    void voice.cancel('say').then(cancelled => { if (!cancelled) refused(); }, refused);
  };

  // A take of a description is saved with the description and its seed; one of a clip, with the part of the clip (ticked again).
  const canSave = made !== null && !busy && saveName.trim() !== '' && made.mode !== 'saved'
    && (made.mode === 'design' ? made.instruction !== undefined : made.reference !== undefined && confirmed);
  const saveVoice = () => {
    if (made === null || !canSave) return;
    const name = saveName.trim();
    if (name.length > 64 || /[\\/:*?"<>|]/.test(name) || /^\.+$/.test(name)) {
      setProblem(said['Use a valid file name of 1 to 64 characters.']);
      return;
    }
    const replace = voices.some(each => each.name === name);
    if (replace && !window.confirm(`${said['This will replace the saved voice and its recording.']}\n${name}`)) return;
    const asked = made.mode === 'design'
      ? { name, instruction: made.instruction ?? '', seed: made.seed }
      : { name, ...(made.reference === undefined ? {} : { reference: made.reference }), confirmed_clone: true };
    setConfirmed(false);
    setProblem(null);
    setBusy(true);
    voice.saveVoice(replace ? { ...asked, replace } : asked).then((answer) => {
      setBusy(false);
      if (!answer.ok) {
        failed(answer.error);
        return;
      }
      setNote(said['The voice is saved.']);
      setSaveName('');
      voice.voices().then((listed) => { if (listed.ok) setVoices(savedVoicesOf(listed.result)); }, () => {});
    }, (error: unknown) => {
      setBusy(false);
      thrown(error);
    });
  };

  const deleteSaved = async () => {
    if (!saved || busy || running || !window.confirm(said['Delete this voice and its recording.'] + '\n' + saved.name)) return;
    setBusy(true);
    setProblem(null);
    try {
      const answer = await voice.deleteVoice(saved.name);
      if (!answer.ok) { failed(answer.error); return; }
      const remaining = voices.filter(item => item.name !== saved.name);
      setVoices(remaining);
      setChosenVoice(remaining[0]?.name ?? '');
      if (!remaining.length) setMode('design');
      setConfirmed(false);
      setNote(said['The voice is deleted.']);
    } catch (error) { thrown(error); }
    finally { setBusy(false); }
  };

  const place = async () => {
    if (made === null || busy) return;
    if (placeOn !== NEW_TRACK && !window.confirm(words.hint.overwriteVoice)) return;
    setProblem(null);
    setBusy(true);
    try {
      // The playhead of the timeline monitor, where it shows this timeline; else its start.
      const state = await transportState(ctx.bridge, ctx.session, 'timeline').catch(() => null);
      const head = state !== null && state.monitor === 'timeline' && state.timeline === timeline ? state.frame : null;
      const at = head ?? 0;
      const answer = await voice.place({
        take: made.take.take, timeline, track: placeOn === NEW_TRACK ? null : placeOn, at, revision: ctx.revision, name: labels.Voiceover,
      });
      if (answer.ok) setNote(head == null ? words.label.studio.voiceAtStart : said['The voiceover is placed at the playhead.']);
      else setProblem(refusalText(new EngineError(answer.error), words.hint.studio));
    } catch (error) {
      thrown(error);
    } finally {
      setBusy(false);
    }
  };

  const foot = <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="voiceover-close">{closeLabel}</button>
    {running
      ? <button type="button" className="btn" disabled={stopping} onClick={cancel} data-test="voiceover-cancel"><X size={13} aria-hidden="true" />{stopping ? words.label.studio.cancelWaiting : words.label.cancel}</button>
      : <button type="button" className="btn btn-main" disabled={!canGenerate} title={generationHint} onClick={generate} data-test="voiceover-generate">
        <Play size={13} aria-hidden="true" />{labels.Generate}</button>}
  </>;

  const unavailable = status?.platform === 'unsupported' && !status.external;
  const notInstalled = status !== null && !unavailable && !status.installed && !status.external;
  const state = statusError !== null ? 'failed' : status === null ? 'unknown' : unavailable ? 'unsupported' : notInstalled ? 'not-installed' : 'ready';
  return <Sheet title={title} onClose={onClose} foot={foot} wide>
    {!running && generationHint && <p className="caption">{generationHint}</p>}
    <div className="project-settings-panel" data-test="voiceover-dialog" data-timeline={timeline} data-state={state}>
      {problem && <p className="project-settings-problem" role="alert" data-test="voiceover-problem">{problem}</p>}
      {voiceError !== null && <div role="alert">{voiceError} <button type="button" className="btn"
      onClick={() => setAttempt(value => value + 1)}>{words.label.studio.retry}</button></div>}
    {status === null && statusError === null && voiceError === null && <p role="status">{labels['Checking the system']}</p>}
    {statusError !== null && <div className="project-setting" data-test="voiceover-status-failed">
        <p className="project-settings-problem" role="alert">{errorText(statusError, said, platform)}</p>
        <div className="project-settings-actions">{settingsButton}</div>
      </div>}
      {unavailable && <div className="project-setting" data-test="voiceover-unavailable">
        <p className="caption">{said['Voice generation is not available on this system.']}</p>
        <div className="project-settings-actions">{settingsButton}</div>
      </div>}
      {notInstalled && <div className="project-setting" data-test="voiceover-not-installed">
        <p className="project-settings-problem">{said['Breeze TTS 2 is not installed. Install it in the Voice section of the settings.']}</p>
        <div className="project-settings-actions">{settingsButton}</div>
      </div>}

      <fieldset disabled={unavailable} style={{ border: 0, padding: 0, minWidth: 0 }}>
      <div className="project-setting" data-test="voiceover-text-row">
        <label className="setting-name" htmlFor={`${id}-text`}>{labels.Text}</label>
        <div className="project-setting-value">
          <textarea id={`${id}-text`} className="field" rows={5} maxLength={10000} value={text} disabled={running}
            onChange={event => setText(event.target.value)} data-test="voiceover-text" style={{ width: '100%', resize: 'vertical' }} />
        </div>
        <p className="caption project-setting-hint">{said['Add sounds in the text: [笑] [咳嗽] [清嗓子] [叹气] in Chinese, (laugh) (cough) (clears throat) (sigh) in English.']}</p>
      </div>

      <div className="project-setting" role="radiogroup" aria-label={labels.Voice} data-test="voiceover-mode">
        <span className="setting-name">{labels.Voice}</span>
        <div className="project-setting-value">
          {([['saved', labels['Saved voice']], ['design', labels['Describe a voice']], ['clone', labels['Clone from a clip']]] as const).map(([each, label]) =>
            <label key={each}>
              <input type="radio" name={`${id}-mode`} value={each} checked={mode === each} disabled={running || (each === 'saved' && voices.length === 0)}
                onChange={() => { setMode(each); setConfirmed(false); }} data-test={`voiceover-mode-${each}`} />
              {' '}{label}
            </label>)}
        </div>
      </div>
      {mode === 'saved' && <div className="project-setting" data-test="voiceover-voice-row">
        <label className="setting-name" htmlFor={`${id}-voice`}>{labels['Saved voice']}</label>
        <div className="project-setting-value">
          <select id={`${id}-voice`} className="field" value={chosenVoice} disabled={running || busy} data-test="voiceover-voice"
            onChange={(event) => { setChosenVoice(event.target.value); setConfirmed(false); }}>
            {voices.map(each => <option key={each.name} value={each.name} data-kind={each.kind}>{each.name}</option>)}
          </select>
          <button type="button" className="btn" data-test="voiceover-delete-voice" disabled={!saved || busy || running}
            onClick={() => void deleteSaved()}>{said['Delete this voice and its recording.']}</button>
        </div>
        {saved?.instruction !== undefined && <p className="caption project-setting-hint">{saved.instruction}</p>}
      </div>}
      {mode === 'design' && <div className="project-setting" data-test="voiceover-instruction-row">
        <label className="setting-name" htmlFor={`${id}-instruction`}>{labels['Voice description']}</label>
        <div className="project-setting-value">
          <textarea id={`${id}-instruction`} className="field" rows={2} maxLength={2000} value={instruction} disabled={running}
            onChange={event => setInstruction(event.target.value)} data-test="voiceover-instruction" style={{ width: '100%', resize: 'vertical' }} />
        </div>
        <p className="caption project-setting-hint">{said['Describe how the voice sounds: who speaks, their age, their tone and their pace.']}</p>
      </div>}
      {mode === 'clone' && <>
        <div className="project-setting" data-test="voiceover-media-row">
          <label className="setting-name" htmlFor={`${id}-media`}>{labels.Clip}</label>
          <div className="project-setting-value">
            <select id={`${id}-media`} className="field" value={media} disabled={running} data-test="voiceover-media"
              onChange={(event) => { setMedia(event.target.value); setTyped(false); setTranscript(''); setFrom(''); setTo(''); setConfirmed(false); }}>
              <option value="" />
              {pool.map(each => <option key={each.id} value={each.id}>{each.name}</option>)}
            </select>
          </div>
          <p className="caption project-setting-hint">{said['Use at most 15 seconds of the clip where one person speaks clearly, and type exactly what is said in it.']}</p>
        </div>
        {chosenMedia !== undefined && <>
          <div className="project-setting" data-test="voiceover-range-row">
            <label className="setting-name" htmlFor={`${id}-from`}>{labels['From (s)']}</label>
            <div className="project-setting-value">
              <input id={`${id}-from`} className="field" type="number" min={0} step={0.1} value={from} disabled={running}
                aria-invalid={range === null} onChange={event => setFrom(event.target.value)} data-test="voiceover-start" />
              <label htmlFor={`${id}-to`}>{labels['To (s)']}</label>
              <input id={`${id}-to`} className="field" type="number" min={0} step={0.1} value={to} disabled={running}
                aria-invalid={range === null} onChange={event => setTo(event.target.value)} data-test="voiceover-end" />
            </div>
          </div>
          <div className="project-setting" data-test="voiceover-transcript-row">
            <label className="setting-name" htmlFor={`${id}-transcript`}>{labels['What is said in it']}</label>
            <div className="project-setting-value">
              <textarea id={`${id}-transcript`} className="field" rows={2} value={spoken} disabled={running} data-test="voiceover-transcript"
                onChange={(event) => { setTranscript(event.target.value); setTyped(true); }} style={{ width: '100%', resize: 'vertical' }} />
            </div>
            {!typed && filledIn !== '' && <p className="caption project-setting-hint" data-test="voiceover-transcript-filled">
              {said['Filled in from the transcription of the clip: check that it matches what is said.']}</p>}
          </div>
        </>}
      </>}
      {cloning && <div className="project-setting" data-test="voiceover-confirm-row">
        <label className="setting-name">
          <input type="checkbox" checked={confirmed} disabled={running} onChange={event => setConfirmed(event.target.checked)} data-test="voiceover-confirm" />
          {' '}{labels["This is my own voice, or I have the speaker's permission"]}
        </label>
        <p className="caption project-setting-hint">{said['Tick this again for each take.']}</p>
      </div>}
      <div className="project-setting" data-test="voiceover-seed-row">
        <label className="setting-name" htmlFor={`${id}-seed`}>{labels.Seed}</label>
        <div className="project-setting-value">
          <input id={`${id}-seed`} className="field" type="number" min={0} max={SEED_MOST} step={1} value={seed} placeholder={labels.Random}
            disabled={running} aria-invalid={seedValue === null} onChange={event => setSeed(event.target.value)} data-test="voiceover-seed" />
        </div>
      </div>

      {running && <>
        <VoiceProgressLine progress={progress} test="voiceover-progress" first="say" />
        <p className="caption">{said['Speech takes about twice as long to make as it plays.']}</p>
      </>}
      </fieldset>
      {note !== null && <p className="caption" role="status" data-test="voiceover-note">{note}</p>}
      {made !== null && <div className="project-setting" data-test="voiceover-take" data-take={made.take.take}>
        {takes.length <= 1 ? <span className="setting-name" lang="en">{made.take.name}</span> :
          <select className="field" aria-label={title} value={made.take.take} disabled={running || busy} onChange={event => {
            const next = takes.find(item => item.take.take === event.target.value);
            if (next) { setMade(next); setConfirmed(false); }
          }}>{takes.map(item => <option key={item.take.take} value={item.take.take}>{item.take.name}</option>)}</select>}
        {url !== null && <audio controls src={url} data-test="voiceover-preview" onError={() => setNote(said['The take could not be played.'])} />}
        {made.take.seconds !== null && <span className="caption">{filled(labels['{s} s of speech'], { s: made.take.seconds.toFixed(1) })}</span>}
        {made.seed !== undefined && <span className="caption" data-test="voiceover-take-seed">{`${labels.Seed} ${made.seed}`}</span>}
      </div>}
      {made !== null && made.mode !== 'saved' && <div className="project-setting" data-test="voiceover-save-row">
        <label className="setting-name" htmlFor={`${id}-save`}>{labels['Voice name']}</label>
        <div className="project-setting-value">
          <input id={`${id}-save`} className="field" type="text" maxLength={64} value={saveName} disabled={busy}
            onChange={event => setSaveName(event.target.value)} data-test="voiceover-save-name" />
          <button type="button" className="btn" disabled={!canSave} onClick={saveVoice} data-test="voiceover-save">
            <Save size={13} aria-hidden="true" />{labels['Save as voice']}</button>
        </div>
      </div>}
      {made !== null && <div className="project-setting" data-test="voiceover-place-row">
        <label className="setting-name" htmlFor={`${id}-track`}>{labels.Track}</label>
        <div className="project-setting-value">
          <select id={`${id}-track`} className="field" value={placeOn} disabled={busy} data-test="voiceover-track"
            onChange={event => setPlaceOn(event.target.value)}>
            {tracks.map(each => <option key={each.id} value={each.id} disabled={each.locked}>{each.name}</option>)}
            <option value={NEW_TRACK}>{labels['New audio track']}</option>
          </select>
          <button type="button" className="btn btn-main" disabled={busy || shown === undefined} onClick={() => { void place(); }} data-test="voiceover-place">
            {labels['Place at playhead']}</button>
          {placeOn !== NEW_TRACK && <span className="caption" data-tone="warn">{words.hint.overwriteVoice}</span>}
        </div>
      </div>}
      {footnote}
    </div>
  </Sheet>;
}

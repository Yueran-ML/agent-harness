/**
 * What the Transcription window follows of the engine: the transcripts of its media (asked again when the digest that the project
 * names changes), the words of its timeline (asked again at each revision), where the two monitors' playheads are, the
 * transcriptions that run, and whether a model that transcribes is installed (read once, spec §17.2).
 */
import { useEffect, useMemo, useRef, useState } from 'react';
import type { EngineBridge } from '../../bridge';
import type { Media, TransportState } from '../engine';
import { transcriptDigest, type MediaTranscript, type TimelineTranscript } from './model';
import { aiModels, transcriptOfMedia, transcriptOfTimeline, transportState, videoJobs } from './rpc';

type Calling = Pick<EngineBridge, 'call'>;
type Following = Pick<EngineBridge, 'call' | 'onEvent'>;

/** What is known of something that the window asked the engine for. */
export type Loaded<T> = { state: 'loading' } | { state: 'loaded'; value: T } | { state: 'failed' };

/** What the transcript of media is asked again for: the digest that the project names for it, and the file that it is of. */
const keyOf = (media: Media): string => `${transcriptDigest(media) ?? ''}/${media.identity.digest}`;

/**
 * The transcripts of media (`media.transcript`), each asked again when the digest that the project names for it, or its file,
 * changes; media that the project names no transcript for is known to have none without asking. What was shown stays while the new
 * one is asked, so that an edit does not blank the window; an answer to an older asking is not kept.
 */
export function useMediaTranscripts(bridge: Calling, session: number, media: readonly Media[]): ReadonlyMap<string, Loaded<MediaTranscript>> {
  const [loaded, setLoaded] = useState<ReadonlyMap<string, Loaded<MediaTranscript>>>(() => new Map());
  const asked = useRef(new Map<string, string>());
  const alive = useRef(true);
  const now = useRef(media);
  now.current = media;
  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);
  useEffect(() => {
    asked.current = new Map();
    setLoaded(new Map());
  }, [bridge, session]);
  const signature = media.map(each => `${each.id}=${keyOf(each)}`).join('|');
  useEffect(() => {
    for (const each of now.current) {
      const key = keyOf(each);
      const id = each.id;
      if (asked.current.get(id) === key) continue;
      asked.current.set(id, key);
      const put = (value: Loaded<MediaTranscript>) => {
        if (!alive.current || asked.current.get(id) !== key) return;
        setLoaded(old => new Map(old).set(id, value));
      };
      if (transcriptDigest(each) === null) {
        put({ state: 'loaded', value: { media: id, transcript: null } });
        continue;
      }
      setLoaded(old => (old.get(id)?.state === 'loaded' ? old : new Map(old).set(id, { state: 'loading' })));
      transcriptOfMedia(bridge, session, id).then(value => put({ state: 'loaded', value }), () => put({ state: 'failed' }));
    }
  }, [bridge, session, signature]);
  return loaded;
}

/**
 * The words that a timeline plays (`timeline.transcript`), asked again at each revision of the project, as an edit of the timeline
 * or of a transcript changes them; what was shown stays while they are asked. Null where there is no timeline.
 */
export function useTimelineTranscript(bridge: Calling, session: number, timeline: string | null, revision: number): Loaded<TimelineTranscript> | null {
  const [loaded, setLoaded] = useState<{ timeline: string; loaded: Loaded<TimelineTranscript> } | null>(null);
  const asking = useRef(0);
  useEffect(() => {
    if (timeline === null) {
      setLoaded(null);
      return undefined;
    }
    asking.current += 1;
    const mine = asking.current;
    let gone = false;
    const put = (value: Loaded<TimelineTranscript>) => { if (!gone && asking.current === mine) setLoaded({ timeline, loaded: value }); };
    setLoaded(old => (old !== null && old.timeline === timeline && old.loaded.state === 'loaded' ? old : { timeline, loaded: { state: 'loading' } }));
    transcriptOfTimeline(bridge, session, timeline).then(value => put({ state: 'loaded', value }), () => put({ state: 'failed' }));
    return () => { gone = true; };
  }, [bridge, session, timeline, revision]);
  if (timeline === null) return null;
  return loaded !== null && loaded.timeline === timeline ? loaded.loaded : { state: 'loading' };
}

/** Where the playhead of each monitor is, and what it has loaded: media of the source monitor, the timeline of the timeline monitor. */
export interface Playheads {
  source: { media: string | null; frame: number | null } | null;
  timeline: { timeline: string | null; frame: number | null } | null;
}

/** The playheads, as `transport.state` answers at first and then tells (PROTOCOL.md, "The transport"). */
export function usePlayheads(bridge: Following, session: number): Playheads {
  const [heads, setHeads] = useState<Playheads>({ source: null, timeline: null });
  useEffect(() => {
    let gone = false;
    setHeads({ source: null, timeline: null });
    const told = (state: TransportState) => {
      if (gone) return;
      if (state.monitor === 'source') setHeads(old => ({ ...old, source: { media: state.media, frame: state.frame } }));
      else setHeads(old => ({ ...old, timeline: { timeline: state.timeline, frame: state.frame } }));
    };
    const off = bridge.onEvent((event) => {
      if (event.kind !== 'notification' || event.session !== session || event.method !== 'transport.state') return;
      const state = event.params as TransportState | null;
      if (state !== null && typeof state === 'object' && (state.monitor === 'source' || state.monitor === 'timeline')) told(state);
    });
    for (const monitor of ['source', 'timeline'] as const) {
      transportState(bridge, session, monitor).then((state) => { if (state.monitor === monitor) told(state); }, () => {});
    }
    return () => {
      gone = true;
      off();
    };
  }, [bridge, session]);
  return heads;
}

/** A transcription that waits or runs: its job, its media, and how far it has come (0..1). */
interface Transcribing { job: string; media: string; share: number }

/** A job of `video.jobs` or a notification of one, where it transcribes one media (§7.1: `subject` `{"media": "m1"}`). */
function transcribingOf(value: unknown): Transcribing | null {
  if (value === null || typeof value !== 'object') return null;
  const told = value as { job?: unknown; kind?: unknown; subject?: unknown; share?: unknown };
  if (typeof told.job !== 'string' || told.kind !== 'transcribe') return null;
  const subject = told.subject !== null && typeof told.subject === 'object' ? told.subject as { media?: unknown } : null;
  if (typeof subject?.media !== 'string') return null;
  const share = typeof told.share === 'number' && Number.isFinite(told.share) ? Math.min(1, Math.max(0, told.share)) : 0;
  return { job: told.job, media: subject.media, share };
}

/**
 * The media whose transcription waits or runs, with how far it has come: those of `video.jobs` at first, then as
 * `video.job.progress` and `video.job.finished` tell (told to every connection, so that a transcription that the agent asked is
 * shown too).
 */
export function useTranscribing(bridge: Following, session: number): ReadonlyMap<string, number> {
  const [jobs, setJobs] = useState<ReadonlyMap<string, Transcribing>>(() => new Map());
  useEffect(() => {
    let gone = false;
    setJobs(new Map());
    const off = bridge.onEvent((event) => {
      if (event.kind !== 'notification' || event.session !== session) return;
      if (event.method !== 'video.job.progress' && event.method !== 'video.job.finished') return;
      const told = transcribingOf(event.params);
      if (told === null) return;
      const ended = event.method === 'video.job.finished';
      setJobs((old) => {
        const next = new Map(old);
        if (ended) next.delete(told.job);
        else next.set(told.job, told);
        return next;
      });
    });
    videoJobs(bridge, session).then((answer) => {
      if (gone) return;
      const listed = answer !== null && typeof answer === 'object' ? (answer as { jobs?: unknown }).jobs : null;
      if (!Array.isArray(listed)) return;
      const found = listed.map(transcribingOf).filter((each): each is Transcribing => each !== null);
      // What was told meanwhile is newer than the list.
      setJobs((old) => {
        const next = new Map(found.map((each): [string, Transcribing] => [each.job, each]));
        for (const [job, each] of old) next.set(job, each);
        return next;
      });
    }, () => {});
    return () => {
      gone = true;
      off();
    };
  }, [bridge, session]);
  return useMemo(() => new Map([...jobs.values()].map((each): [string, number] => [each.media, each.share])), [jobs]);
}

/** The models that transcription needs (spec §8.2, §12.1): the VAD, and Qwen3-ASR with its aligner or Whisper. */
export const SPEECH_MODELS = { vad: 'silero_vad', asr: 'qwen3_asr_06b', aligner: 'qwen3_aligner_06b', whisper: 'whisper_large_v3_turbo' } as const;

/** Whether the models installed can transcribe. */
export function canTranscribe(models: readonly { id: string; state: string }[]): boolean {
  const there = (id: string) => models.some(each => each.id === id && (each.state === 'installed' || each.state === 'imported'));
  return there(SPEECH_MODELS.vad) && ((there(SPEECH_MODELS.asr) && there(SPEECH_MODELS.aligner)) || there(SPEECH_MODELS.whisper));
}

/** Whether a model that transcribes is installed, read once (`ai.models`); null until it is known, or where it could not be asked. */
export function useSpeechModels(bridge: Calling, session: number): boolean | null {
  const [can, setCan] = useState<boolean | null>(null);
  useEffect(() => {
    let gone = false;
    setCan(null);
    aiModels(bridge, session).then(
      (answer) => { if (!gone) setCan(canTranscribe(Array.isArray(answer?.models) ? answer.models : [])); },
      () => { if (!gone) setCan(null); },
    );
    return () => { gone = true; };
  }, [bridge, session]);
  return can;
}

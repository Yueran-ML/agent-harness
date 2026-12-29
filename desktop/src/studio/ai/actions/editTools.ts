/**
 * The actions of the edit tools of the AI tools (spec of the video AI round, §13.5–§13.7, §17.1 and §17.6): the Beat Detector,
 * Multicam SmartSwitch and Smart Reframe, with what their pages share: the jobs they ask, the settings of SmartSwitch held within
 * what the engine takes, the angles of a multicam clip, which models each needs, which of them `ai.models` says are there, and the
 * job that a section or a dialog asked, as the jobs of the project tell it.
 *
 * The menus call the three actions of the frame's signatures (`detectBeats`, `smartSwitch`, `smartReframe`); the Inspector's Smart
 * Reframe and the dialog of SmartSwitch ask their jobs through `useAskedJob`, so that they show their own.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import type { EngineBridge } from '../../../bridge';
import { callEngine, type MulticamAngle, type Project } from '../../engine';
import type { AiModels } from '../../photoEngine';
import { clipLocations } from '../../timeline/selection';
import type { SmartSwitchSettings, VideoJobAsk, VideoJobOf } from '../../videoAiEngine';
import type { AiContext } from '../context';
import type { VideoJob } from '../useVideoJobs';

// --- The Beat Detector (spec §13.5).

/** The jobs `beats` of media: one for each media named, each once, in the order named. */
export function beatsJobs(media: readonly string[]): VideoJobOf<'beats'>[] {
  return [...new Set(media)].filter(id => id !== '').map((id): VideoJobOf<'beats'> => ({ kind: 'beats', media: id }));
}

/** Detect Music Beats: the job `beats` of each media chosen. */
export function detectBeats(ctx: AiContext, media: string[]): void {
  for (const job of beatsJobs(media)) void ctx.jobs.ask(job);
}

// --- Smart Reframe (spec §13.6).

/** What Smart Reframe frames: the subject that it finds itself (Auto), or the box drawn at a source frame (Reference Point). */
export type ReframeObject = VideoJobOf<'reframe'>['object'];

/** The job `reframe` of clips of a timeline, each once, on what it frames; none for no clip. */
export function reframeJob(timeline: string, clips: readonly string[], object: ReframeObject): VideoJobOf<'reframe'> | null {
  const ids = [...new Set(clips)].filter(id => id !== '');
  return ids.length === 0 ? null : { kind: 'reframe', timeline, clips: ids, object };
}

/** Smart Reframe: the job `reframe` of the selected clips, its object of interest found by itself (Auto). */
export function smartReframe(ctx: AiContext, timeline: string, clips: string[]): void {
  const job = reframeJob(timeline, clips, { auto: {} });
  if (job !== null) void ctx.jobs.ask(job);
}

/**
 * The models that find the subject of Auto, of which one at the least must be there (spec §13.6; PROTOCOL.md, "Smart Reframe and
 * SmartSwitch"): D-FINE-N, else the people of the pose, else the salient part of the picture by BiRefNet_lite.
 */
export const REFRAME_FINDERS: readonly string[] = ['dfine_n', 'pose_full', 'birefnet_lite'];

// --- Multicam SmartSwitch (spec §13.7).

/** The settings that the dialog of SmartSwitch opens with: Resolve's defaults, no angle named wide. */
export const DEFAULT_SMART_SWITCH: Readonly<SmartSwitchSettings> = {
  min_edit_s: 2, delay_s: 0.5, auto_wide: true, wide: [], wide_frequency: 'medium', wide_at_ends: true, wide_in_silence: true,
  switch: 'video', fast: false,
};
/** The least and the most Minimum Edit Duration that the engine takes, in seconds. */
export const LEAST_EDIT_S = 0.1;
export const MOST_EDIT_S = 60;
/** The most Edit Change Delay that the engine takes, in seconds; the least is none. */
export const MOST_DELAY_S = 10;

/** A number held within `low` and `high`; what is no number is `fallback`. */
function within(value: number, low: number, high: number, fallback: number): number {
  return Number.isFinite(value) ? Math.min(high, Math.max(low, value)) : fallback;
}

/**
 * Settings of SmartSwitch as the engine takes them for a multicam clip of `angles` angles: the Minimum Edit Duration within 0.1 and
 * 60 s, the Edit Change Delay within 0 and 10 s (what is no number is the default), and the wide angles among the angles, each once,
 * in their order.
 */
export function heldSwitchSettings(settings: SmartSwitchSettings, angles: number): SmartSwitchSettings {
  const wide = [...new Set(settings.wide)].filter(angle => Number.isInteger(angle) && angle >= 0 && angle < angles).sort((a, b) => a - b);
  return {
    ...settings,
    min_edit_s: within(settings.min_edit_s, LEAST_EDIT_S, MOST_EDIT_S, DEFAULT_SMART_SWITCH.min_edit_s),
    delay_s: within(settings.delay_s, 0, MOST_DELAY_S, DEFAULT_SMART_SWITCH.delay_s),
    wide,
  };
}

/** The job `smart_switch` of a clip of a multicam clip of `angles` angles, its settings held within what the engine takes. */
export function smartSwitchJob(timeline: string, clip: string, settings: SmartSwitchSettings, angles: number): VideoJobOf<'smart_switch'> {
  return { kind: 'smart_switch', timeline, clip, settings: heldSwitchSettings(settings, angles) };
}

/** Multicam SmartSwitch: its dialog, on a clip of a multicam clip. */
export function smartSwitch(ctx: AiContext, timeline: string, clip: string): void {
  ctx.openWindow('smart_switch', { timeline, clip });
}

/** The angles of the multicam clip that a clip of a timeline is cut from, in their order; none for a clip of no multicam clip. */
export function multicamAngles(project: Project, timeline: string, clip: string): readonly MulticamAngle[] | null {
  const shown = project.timelines.find(each => each.id === timeline);
  const source = shown === undefined ? undefined : clipLocations(shown).get(clip)?.clip.source;
  if (source === undefined || source.kind !== 'nested') return null;
  return project.timelines.find(each => each.id === source.timeline)?.multicam?.angles ?? null;
}

/**
 * The models that SmartSwitch reads with (PROTOCOL.md, "Smart Reframe and SmartSwitch"): the speech of Silero VAD always, and the
 * faces of BlazeFace and the mouths of Face Mesh unless the analysis is of the sound alone.
 */
export function switchModels(fast: boolean): readonly string[] {
  return fast ? ['silero_vad'] : ['silero_vad', 'blazeface_full', 'face_mesh'];
}

// --- What the pages of the edit tools share.

/** How a model of `ai.models` stands where it can be used: installed by a download, or imported by hand. */
const PRESENT: ReadonlySet<string> = new Set(['installed', 'imported']);

/** The models that can be used, by their ids, as `ai.models` lists them. */
export function presentModels(listed: Partial<Pick<AiModels, 'models'>> | null | undefined): ReadonlySet<string> {
  const given = listed?.models;
  const models = Array.isArray(given) ? given : [];
  return new Set(models.filter(model => typeof model?.id === 'string' && PRESENT.has(model.state)).map(model => model.id));
}

/**
 * The models that can be used, as `ai.models` tells them (spec §17.2: read once for a window or a section, and again where the
 * engine says that what is installed changed, `ai.changed`); none while it is not known, or where it cannot be read.
 */
export function useInstalledModels(bridge: Pick<EngineBridge, 'call' | 'onEvent'>, session: number): ReadonlySet<string> | null {
  const [present, setPresent] = useState<{ session: number; models: ReadonlySet<string> } | null>(null);
  useEffect(() => {
    if (session <= 0) return undefined;
    let live = true;
    const read = () => {
      callEngine(bridge, 'ai.models', {}, { expectedSession: session }).then((listed) => {
        if (live) setPresent({ session, models: presentModels(listed) });
      }, () => { /* Without the list nothing is said of the models: the job says what is missing, if anything is. */ });
    };
    read();
    const unheard = bridge.onEvent((event) => {
      if (event.kind === 'notification' && event.session === session && event.method === 'ai.changed') read();
    });
    return () => { live = false; unheard(); };
  }, [bridge, session]);
  return present !== null && present.session === session ? present.models : null;
}

/** The job that a section or a dialog asked, as the jobs of the project tell it: null before one is asked, and once it is let go. */
export interface AskedJob {
  job: VideoJob | null;
  /** Whether it is being asked: the engine has not given it its id yet. */
  asking: boolean;
  /** Ask a job; the one asked before is let go of. A job that is refused is said by the studio, and none is kept. */
  ask(job: VideoJobAsk): void;
}

/** The job that a part of a page asks of the video jobs of the project (`AiContext.jobs`), followed by its id. */
export function useAskedJob(ctx: AiContext | null): AskedJob {
  const [asked, setAsked] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    return () => { live.current = false; };
  }, []);
  const jobs = ctx?.jobs ?? null;
  const ask = useCallback((job: VideoJobAsk) => {
    if (jobs === null) return;
    setAsking(true);
    setAsked(null);
    void jobs.ask(job).then((id) => {
      if (!live.current) return;
      setAsking(false);
      setAsked(id);
    });
  }, [jobs]);
  const job = asked === null || jobs === null ? null : jobs.jobs.find(each => each.job === asked) ?? null;
  return { job, asking, ask };
}

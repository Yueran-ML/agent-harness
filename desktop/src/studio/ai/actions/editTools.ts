/**
 * The actions of the edit tools of the AI tools (spec of the video AI round, §17.1 and §17.6): the Beat Detector, Multicam
 * SmartSwitch and Smart Reframe. The frame made them with these signatures (V1-12): each asks the job or opens the window that it
 * names (Smart Reframe with the object found by itself); V3-05 rewrites this file whole, keeping the signatures, which the menus call.
 */
import type { AiContext } from '../context';

/** Detect Music Beats: the job `beats` of each media chosen. */
export function detectBeats(ctx: AiContext, media: string[]): void {
  for (const id of media) void ctx.jobs.ask({ kind: 'beats', media: id });
}

/** Multicam SmartSwitch: its dialog, on a clip of a multicam clip. */
export function smartSwitch(ctx: AiContext, timeline: string, clip: string): void {
  ctx.openWindow('smart_switch', { timeline, clip });
}

/** Smart Reframe: the job `reframe` of the clips chosen, its object of interest found by itself (Auto). */
export function smartReframe(ctx: AiContext, timeline: string, clips: string[]): void {
  if (clips.length > 0) void ctx.jobs.ask({ kind: 'reframe', timeline, clips: [...clips], object: { auto: {} } });
}

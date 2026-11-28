/**
 * The actions of sound of the AI tools (spec of the video AI round, §17.1 and §17.6): the AI Audio Assistant, the Dialogue Matcher,
 * and the Track Category of a track of sound. The frame made them with these signatures (V1-12): each opens the window or sends the
 * one operation that it names; V3-11 rewrites this file whole, keeping the signatures, which the menus call.
 */
import { applyAi, type AiContext } from '../context';

/** AI Audio Assistant: its dialog, on a timeline. */
export function audioAssistant(ctx: AiContext, timeline: string): void {
  ctx.openWindow('audio_assistant', { timeline });
}

/** Dialogue Matcher: its dialog, on the clips chosen of a timeline. */
export function dialogueMatcher(ctx: AiContext, timeline: string, clips: string[]): void {
  ctx.openWindow('dialogue_matcher', { timeline, clips: [...clips] });
}

/** Track Category: the category of a track of sound set by hand, or taken away (`null`), as one step (`set_track_ai`). */
export function setTrackCategory(ctx: AiContext, timeline: string, track: string, category: 'dialogue' | 'music' | 'effects' | 'other' | null): void {
  void applyAi(ctx, [{ op: 'set_track_ai', timeline, track, category }]);
}

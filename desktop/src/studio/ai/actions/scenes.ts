/**
 * The actions of scene cuts of the AI tools (spec of the video AI round, §17.1 and §17.6): Detect Scene Cuts of a timeline, and the
 * Scene Detect window of the Media page. The frame made them with these signatures (V1-12): each opens the window that it names;
 * V3-03 rewrites this file whole, keeping the signatures, which the menus call.
 */
import type { AiContext } from '../context';

/** Detect Scene Cuts: its dialog (threshold, method), on a timeline. */
export function detectSceneCuts(ctx: AiContext, timeline: string): void {
  ctx.openWindow('detect_cuts', { timeline });
}

/** Scene Cut Detector: the Scene Detect window, on media. */
export function openSceneDetector(ctx: AiContext, media: string): void {
  ctx.openWindow('scene_detect', { media });
}

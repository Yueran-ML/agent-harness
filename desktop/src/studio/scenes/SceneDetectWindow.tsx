import type { AiWindowProps } from '../ai/context';

/** What the windows of the AI tools give the Scene Detect window: the media whose cuts it finds (a timeline is kept for the props' shape). */
export type SceneDetectWindowProps = AiWindowProps & { media?: string; timeline?: string };

/**
 * The Scene Detect window of the Media page (spec of the video AI round, §17.6; Reference Manual 20, pp. 459–464): a place kept for it
 * in the windows of the AI tools (`ai/windows.tsx`, by the name `scene_detect`), which its three viewers, the graph of probabilities
 * with its threshold, the cut list and Add Cuts to Media Pool take. V3-03 rewrites this file whole, keeping these props, which the
 * windows give it.
 */
export function SceneDetectWindow({ media }: SceneDetectWindowProps) {
  return <div className="ai-window" data-media={media} data-test="scene-detect-window" />;
}

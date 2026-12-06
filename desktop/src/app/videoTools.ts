/**
 * Whether the agent of a project may use the tools of video and photo, as the shell keeps it, and
 * whether the service of the project that runs was started so. The service reads it as it starts,
 * so what is chosen counts from its next start. A chat never has the tools.
 */
import { useCallback, useEffect, useState } from 'react';
import type { VideoTools } from '../bridge';

/** What the shell answers, as far as it says it. Null where it says nothing that can be read. */
export function videoToolsOf(answer: unknown): VideoTools | null {
  if (answer === null || typeof answer !== 'object') return null;
  const { on, now } = answer as Record<string, unknown>;
  if (typeof on !== 'boolean') return null;
  return { on, now: typeof now === 'boolean' ? now : null };
}

/** Whether what was chosen waits for the next start: the service of a project runs, and was started otherwise. */
export function videoToolsWaiting(tools: VideoTools | null): boolean {
  return tools !== null && tools.now !== null && tools.now !== tools.on;
}

/**
 * The choice as the shell keeps it, asked again whenever `started` changes (the greeting of each
 * service that starts), and a way to change it. Without the shell, as in a replay, there is none.
 */
export function useVideoTools(started: unknown): { tools: VideoTools | null; choose: (on: boolean) => Promise<VideoTools | null> } {
  const [tools, setTools] = useState<VideoTools | null>(null);
  useEffect(() => {
    const bridge = window.columbina;
    if (!bridge?.videoTools) return undefined;
    let gone = false;
    void bridge.videoTools().then((answer) => { if (!gone) setTools(videoToolsOf(answer)); }).catch(() => {});
    return () => { gone = true; };
  }, [started]);
  const choose = useCallback(async (on: boolean) => {
    const bridge = window.columbina;
    if (!bridge?.setVideoTools) return null;
    const told = videoToolsOf(await bridge.setVideoTools(on));
    if (told !== null) setTools(told);
    return told;
  }, []);
  return { tools, choose };
}

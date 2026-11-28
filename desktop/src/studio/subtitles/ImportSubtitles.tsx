import type { AiWindowProps } from '../ai/context';

/** What the windows of the AI tools give the dialog of Import Subtitles: the timeline it puts the subtitles on. */
export type ImportSubtitlesProps = AiWindowProps & { timeline: string };

/**
 * The dialog of Import Subtitles (spec of the video AI round, §17.6): a place kept for it in the windows of the AI tools
 * (`ai/windows.tsx`, by the name `import_subtitles`), which the file of SRT or WebVTT read through the bridge (`chooseTextFile`) and
 * the track it goes on take. V3-02 rewrites this file whole, keeping these props, which the windows give it.
 */
export function ImportSubtitles({ timeline }: ImportSubtitlesProps) {
  return <div className="ai-window" data-timeline={timeline} data-test="import-subtitles" />;
}

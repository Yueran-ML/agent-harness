import type { AiSettingsPanelProps } from '../ai/context';

/**
 * The Subtitles and Transcription panel of the Project Settings (spec of the video AI round, §17.6; Reference Manual 20, p. 161): a
 * place kept for it (`ProjectSettings.tsx`, panel `subtitles`), which the language, the line length, the lines, the gap and the other
 * settings of subtitles made from audio take. V3-02 rewrites this file whole, keeping these props, which the window gives it.
 */
export function SubtitlesPanel({ project }: AiSettingsPanelProps) {
  return <section className="project-ai-panel" data-set={project.ai?.subtitles === undefined ? undefined : ''} data-test="subtitles-panel" />;
}

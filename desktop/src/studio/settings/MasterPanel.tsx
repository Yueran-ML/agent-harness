import type { AiSettingsPanelProps } from '../ai/context';

/**
 * The Master Settings panel of the Project Settings, as the AI features of video fill it (spec of the video AI round, §17.6;
 * Reference Manual 20, pp. 141–148): a place kept for it (`ProjectSettings.tsx`, panel `master`), which Frame Interpolation, Output
 * Scaling's Super Scale, Speaker Detection and the Automatic Smart Bins take. V3-06 rewrites this file whole, keeping these props,
 * which the window gives it.
 */
export function MasterPanel({ project }: AiSettingsPanelProps) {
  return <section className="project-ai-panel" data-set={project.ai === undefined ? undefined : ''} data-test="master-panel" />;
}

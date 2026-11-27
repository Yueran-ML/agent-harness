import type { AnyToolOptions, ToolAction, ToolKind, ToolOptionsPatch } from '../../photoEngine';
import type { PhotoJobs } from '../jobs/useJobs';
import type { PhotoTool } from './usePhotoTool';

/** What the page gives the options bar. */
export interface ToolOptionsProps {
  /** The tool chosen and its options, or none. */
  tool: ToolKind | null;
  options: AnyToolOptions | null;
  /** Change some options of the tool chosen. */
  onOptions: (patch: ToolOptionsPatch) => void;
  /** Ask the tool bound to cancel, apply, forget its source or start again. */
  onAction: (action: ToolAction) => void;
  /** The tool of the page whole: its target, the AI selections that it binds, the selection and the layers made of it. */
  control: PhotoTool;
  /** The jobs of the page: Content-Aware Fill, Remove, the AI selections. */
  jobs: PhotoJobs;
}

/**
 * The options bar of the tool chosen, above the viewer while a photo is edited (spec of 2026-11-27 §17.1): a place kept for it,
 * which the options of each tool take (W3-11 rewrites this file whole, keeping these props, which the page passes).
 */
export function ToolOptions(props: ToolOptionsProps) {
  return <div className="photo-tool-options" data-tool={props.tool ?? undefined} data-test="photo-tool-options" />;
}

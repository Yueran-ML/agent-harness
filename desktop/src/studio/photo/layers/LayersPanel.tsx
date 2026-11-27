import type { EngineBridge } from '../../../bridge';
import type { Media, Op, Photo } from '../../engine';
import type { PhotoJobs } from '../jobs/useJobs';
import type { PhotoTool } from '../tools/usePhotoTool';

/** What the page gives the Layers panel. */
export interface LayersPanelProps {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  session: number;
  revision: number;
  /** The current photo, and what tells its look from another (`lookKey`). */
  photo: Photo | null;
  look: string | null;
  /** The still that its current version shows, whose size is its picture's. */
  media: Media | undefined;
  /** The layer chosen, which the page keeps (none: none is), and choosing another. */
  selected: string | null;
  onSelected: (layer: string | null) => void;
  /** Send operations as one transaction; the same, saying whether it was done. */
  onEdit: (ops: Op[]) => void;
  onApply: (ops: Op[]) => Promise<boolean>;
  /** Say that a change was refused. */
  onProblem: (failure: unknown) => void;
  /** The tool of the page (Paint Mask binds the brush on a mask), and its jobs (merge down, flatten). */
  tool: PhotoTool;
  jobs: PhotoJobs;
}

/**
 * The Layers panel of the Photo page, beside the albums and the presets (spec of 2026-11-27 §17.1 and §17.5): a place kept for it,
 * which the rows of the layers of the current version take (W2-08 rewrites this file whole, keeping these props, which the page
 * passes).
 */
export function LayersPanel(props: LayersPanelProps) {
  return <section className="photo-layers" data-photo={props.photo?.id} data-selected={props.selected ?? undefined} data-test="layers-panel" />;
}

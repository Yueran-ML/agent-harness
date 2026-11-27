import type { EngineBridge } from '../../../bridge';
import type { Op, Photo } from '../../engine';
import type { PhotoJobs } from '../jobs/useJobs';
import type { PhotoTool } from '../tools/usePhotoTool';

/** What the inspector gives the Beauty tab. */
export interface BeautyTabProps {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  session: number;
  revision: number;
  /** The current photo, and what tells its look from another (`lookKey`). */
  photo: Photo | null;
  look: string | null;
  /** Send operations as one transaction: whether it was done. */
  onApply: (ops: Op[]) => Promise<boolean>;
  /** Say that a change was refused. */
  onProblem: (failure: unknown) => void;
  /** The tool of the page (showing the mesh binds the faces tool, whose state names the face clicked), and its jobs. */
  tool: PhotoTool;
  jobs: PhotoJobs;
}

/**
 * The Beauty tab of the inspector of the Photo page (spec of 2026-11-27 §17.1 and §17.6): a place kept for it, which one-click
 * beauty, its items and the faces take (W3-12 rewrites this file whole, keeping these props, which the inspector passes).
 */
export function BeautyTab(props: BeautyTabProps) {
  return <div className="photo-beauty" data-photo={props.photo?.id} data-test="beauty-tab" />;
}

import type { EngineBridge } from '../../../bridge';
import type { Photo } from '../../engine';

/** What the inspector gives the Effects tab. */
export interface EffectsTabProps {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  session: number;
  revision: number;
  /** The current photo, and what tells its look from another (`lookKey`). */
  photo: Photo | null;
  look: string | null;
  /** The photos that its settings go to: those chosen, or the current one. */
  chosen: readonly Photo[];
  /** Say that a change was refused. */
  onProblem: (failure: unknown) => void;
}

/**
 * The Effects tab of the inspector of the Photo page (spec of 2026-11-27 §17.1 and §14.1): a place kept for it, which Lightroom's
 * Detail and Effects take, sharpening, noise reduction, post-crop vignetting and grain (W2-06 rewrites this file whole, keeping
 * these props, which the inspector passes).
 */
export function EffectsTab(props: EffectsTabProps) {
  return <div className="photo-effects" data-photo={props.photo?.id} data-test="effects-tab" />;
}

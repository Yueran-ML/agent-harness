import type { Op, Timeline, Transition } from '../../engine';
import type { AiBridge } from '../../ai/context';

/** What the transition's panel of the inspector gives the section of a Smooth Cut. */
export interface SmoothCutSectionProps {
  bridge: AiBridge;
  session: number;
  revision: number;
  /** The timeline as the copy has it, and the Smooth Cut chosen on it. */
  timeline: Timeline;
  transition: Transition;
  /** Send operations as one transaction: whether the engine took it. */
  onApply(ops: Op[]): Promise<boolean>;
  onProblem(problem: string): void;
}

/**
 * The section of a Smooth Cut in the transition's panel of the inspector (spec of the video AI round, §17.6 and §10.3): a place kept
 * for it under the kind, length and alignment of a transition of the kind `smooth_cut`, which its Mode and Speed Warp take. V3-06
 * rewrites this file whole, keeping these props, which the panel gives it.
 */
export function SmoothCutSection({ transition }: SmoothCutSectionProps) {
  return <section className="inspector-ai" data-transition={transition.id} data-test="smooth-cut-section" />;
}

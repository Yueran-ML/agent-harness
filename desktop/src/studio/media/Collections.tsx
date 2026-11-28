import type { Project } from '../engine';
import type { AiBridge } from '../ai/context';

/** What the media pool gives its Collections, below the bins. */
export interface CollectionsProps {
  bridge: AiBridge;
  session: number;
  revision: number;
  project: Project;
  /** The smart bin or automatic collection chosen (`smart_bins.members` names them), or null where the pool shows its bins. */
  chosen: string | null;
  /** Choose a collection with its media, which the pool then shows alone; or none (null, null), and the pool shows its bins again. */
  onChoose(id: string | null, members: ReadonlySet<string> | null): void;
  onProblem(problem: string): void;
}

/**
 * The Collections of the media pool (spec of the video AI round, §17.6; Reference Manual 20, pp. 415–416): a place kept for them
 * below the bins, which the smart bins with their rules and the automatic ones (people, sound categories, sound labels) take. While
 * one is chosen the pool shows only its members. V3-04 rewrites this file whole, keeping these props, which the pool gives it.
 */
export function Collections({ chosen }: CollectionsProps) {
  return <section className="pool-collections" data-chosen={chosen ?? undefined} data-test="collections" />;
}

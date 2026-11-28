import type { EngineBridge } from '../../../bridge';
import type { Clip, FusionNode, Media, Timeline } from '../../engine';
import type { Build } from '../../inspector/useCommit';

/** The kinds of nodes of a composition whose planes models make (spec of the video AI round, §3.11 and §14.5). */
export type AiNodeKind = 'magic_mask' | 'depth_map' | 'relight' | 'object_removal';
/** A node of one of those kinds. */
export type AiFusionNode = Extract<FusionNode, { kind: AiNodeKind }>;

/** What the Inspector of the Fusion page gives the settings of a node, as it gives them to the settings of the other kinds. */
export interface AiNodeInspectorProps {
  bridge: Pick<EngineBridge, 'call'>;
  session: number;
  revision: number;
  timeline: Timeline;
  /** The clip whose composition the node is of. */
  clip: Clip;
  media: readonly Media[];
  /** The node chosen, of one of the four kinds. */
  node: AiFusionNode;
  /** The playhead, in frames of the timeline. */
  frame: number;
  onSeek: (frame: number, scrubbing: boolean) => void;
  /** Whether its settings are shown and none is changed: the clip lies on a locked track, or a track of the clip goes on. */
  locked: boolean;
  /** One transaction of the Inspector, worked out from the timeline as the engine has it when it is sent; what is refused is said there. */
  commit: (made: Build) => Promise<boolean>;
}

/**
 * The settings of a node of a composition whose planes models make: Magic Mask, Depth Map, Relight and Object Removal (spec of the
 * video AI round, §17.6 and §14.5): a place kept for them in the Inspector of the Fusion page (`FusionInspector.tsx`), and in the
 * Effects tab of the Edit page's, which their settings and the sentence that a node's plane is of the clip's source take. V3-14
 * rewrites this file whole, keeping these props, which the Inspector gives it.
 */
export function AiNodeInspector({ node }: AiNodeInspectorProps) {
  return <div className="fusion-ai-node" data-node={node.id} data-kind={node.kind} data-test="ai-node-inspector" />;
}

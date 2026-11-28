import type { AiPaletteProps } from '../../ai/context';

/**
 * The Effects palette of the Color page (spec of the video AI round, §17.6): a place kept for it in the right group of the palettes
 * (`Palettes.tsx`, id `effects`), which the Effects Library of the four effects of nodes and the panel of the current node's effect
 * (Depth Map, Relight, Object Removal, Face Refinement) take. V3-10 rewrites this file whole, keeping these props, which the palettes
 * give it.
 */
export function EffectsPalette({ edit }: AiPaletteProps) {
  return <div className="color-ai-palette" data-enabled={edit.enabled || undefined} data-test="effects-palette" />;
}

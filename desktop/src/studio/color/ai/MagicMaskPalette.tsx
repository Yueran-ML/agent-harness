import type { AiPaletteProps } from '../../ai/context';

/**
 * The Magic Mask palette of the Color page (spec of the video AI round, §17.6 and §14.1): a place kept for it in the centre group of
 * the palettes, after Window (`Palettes.tsx`, id `magic_mask`), which its objects, the click and paint tools, the tracking buttons,
 * Faster and Better, Smart Refine, Matte Finesse and the parts of a person take. V3-08 rewrites this file whole, keeping these props,
 * which the palettes give it.
 */
export function MagicMaskPalette({ edit }: AiPaletteProps) {
  return <div className="color-ai-palette" data-enabled={edit.enabled || undefined} data-test="magic-mask-palette" />;
}

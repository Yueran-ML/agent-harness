import type { AiPaletteProps } from '../../ai/context';

/**
 * The Motion Effects palette of the Color page (spec of the video AI round, §17.6 and §10.5): a place kept for it in the left group of
 * the palettes (`Palettes.tsx`, id `motion_effects`), which Spatial NR's mode UltraNR, its Radius, thresholds and blend, Analyze and
 * Show Patch take. V3-06 rewrites this file whole, keeping these props, which the palettes give it.
 */
export function MotionEffectsPalette({ edit }: AiPaletteProps) {
  return <div className="color-ai-palette" data-enabled={edit.enabled || undefined} data-test="motion-effects-palette" />;
}

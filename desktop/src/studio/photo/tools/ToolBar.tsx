import type { ToolKind } from '../../photoEngine';

/** What the page gives the tool bar. */
export interface ToolBarProps {
  /** The tool chosen, or none. */
  tool: ToolKind | null;
  /** Choose a tool; none puts it away. */
  onTool: (tool: ToolKind | null) => void;
  /** Whether no tool can be bound now (no view, the photo not shown as it is). */
  disabled: boolean;
}

/**
 * The tool bar of the Photo page, at the left of the viewer while a photo is edited (spec of 2026-11-27 §17.1): a place kept for
 * it, which the buttons of every tool of §7.7 take (W3-11 rewrites this file whole, keeping these props, which the page passes).
 */
export function ToolBar(props: ToolBarProps) {
  return <div className="photo-tool-bar" data-tool={props.tool ?? undefined} data-disabled={props.disabled || undefined} data-test="photo-tool-bar" />;
}

import {
  Bandage, Blend, Brush, CircleDot, Eraser, Eye, Lasso, Move, PaintBucket, Replace, Scaling, Smile, Sparkles, SquareDashed, Stamp, WandSparkles,
  Waves, type LucideIcon,
} from 'lucide-react';
import { useWords } from '../../../app/locale';
import type { ToolKind } from '../../photoEngine';
import { TOOL_BAR, toolTitle } from './optionControls';
import { TOOL_NAMES } from './tools';
import './tools.css';

/** What the page gives the tool bar. */
export interface ToolBarProps {
  /** The tool chosen, or none. */
  tool: ToolKind | null;
  /** Choose a tool; none puts it away. */
  onTool: (tool: ToolKind | null) => void;
  /** Whether no tool can be bound now (no view, the photo not shown as it is). */
  disabled: boolean;
}

/** The icon of each tool of the bar, from the icons of the application. */
const ICONS: Readonly<Partial<Record<ToolKind, LucideIcon>>> = {
  move: Move, transform: Scaling, marquee: SquareDashed, lasso: Lasso, wand: WandSparkles, brush: Brush, eraser: Eraser, fill: PaintBucket,
  gradient: Blend, heal: Bandage, spot_heal: CircleDot, clone: Stamp, patch: Replace, red_eye: Eye, remove: Sparkles, liquify: Waves,
  blemish: Smile,
};

/**
 * The tool bar of the Photo page, at the left of the viewer while a photo is edited (spec of 2026-11-27 §17.1, §17.4): a button for
 * each tool of §7.7 in Photoshop's groups (moving, selecting, painting, retouching, warping and beauty), its tooltip naming it and
 * its key. The AI select tool and the faces tool are not among them: the AI selections of the options bar and the Beauty tab
 * bind them. A press chooses the tool (the page binds it on the photo shown), a press of the tool chosen puts it away; while no
 * tool can be bound, the buttons are off.
 */
export function ToolBar({ tool, onTool, disabled }: ToolBarProps) {
  const words = useWords();
  const labels = words.label.studio.photoTools;
  return <div className="photo-tool-bar tool-bar" role="group" aria-label={labels.Tools} data-tool={tool ?? undefined} data-disabled={disabled || undefined}
    data-test="photo-tool-bar">
    {TOOL_BAR.map((group, place) => <div key={group[0]} className="tool-bar-group" data-group={place}>
      {group.map((kind) => {
        const Icon = ICONS[kind] ?? Sparkles;
        const name = labels[TOOL_NAMES[kind]];
        const title = toolTitle(name, kind);
        return <button key={kind} type="button" className="icon-btn tool-bar-button" aria-pressed={tool === kind} aria-label={name} title={title}
          disabled={disabled} onClick={() => onTool(tool === kind ? null : kind)} data-tool={kind} data-test={`tool-${kind}`}>
          <Icon size={16} aria-hidden="true" />
        </button>;
      })}
    </div>)}
  </div>;
}

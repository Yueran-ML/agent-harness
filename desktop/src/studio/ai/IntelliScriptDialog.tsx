import type { AiWindowProps } from './context';

/**
 * What the windows of the AI tools give the dialog of Create New Timeline Using IntelliScript: the media whose takes the script is
 * matched in (spec of the video AI round, §17.1; `timeline`, `track` and `clips` as the dialogs of speech share them).
 */
export type IntelliScriptDialogProps = AiWindowProps & { media?: string[]; timeline?: string; track?: string; clips?: string[] };

/**
 * The dialog of Create New Timeline Using IntelliScript (spec of the video AI round, §17.6): a place kept for it in the windows of the
 * AI tools (`ai/windows.tsx`, by the name `intelliscript`), which the script chosen through the bridge (`chooseTextFile`) and the name
 * of the timeline take. V3-02 rewrites this file whole, keeping these props, which the windows give it.
 */
export function IntelliScriptDialog({ media }: IntelliScriptDialogProps) {
  return <div className="ai-window" data-media={media?.join(' ')} data-test="intelliscript-dialog" />;
}

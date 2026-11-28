/**
 * The words of the frame of the AI tools (`messages/aiShell.ts`), from the labels and hints of the catalogue in use.
 */
import { useWords } from '../../app/locale';
import type { Messages } from '../../messages/en';
import type { AiShellLabel, AiShellSentence } from '../../messages/aiShell';

/** The words of the frame of the AI tools in one language: its labels, and its sentences. */
export interface ShellWords { labels: Readonly<Record<AiShellLabel, string>>; hints: Readonly<Record<AiShellSentence, string>> }

/** The words of the frame of the AI tools in the language of a catalogue. */
export function shellWordsOf(words: Messages): ShellWords {
  return { labels: words.label.studio.aiShell, hints: words.hint.studio.aiShell };
}

/** The words of the frame of the AI tools in the language of the page. */
export function useShellWords(): ShellWords {
  return shellWordsOf(useWords());
}

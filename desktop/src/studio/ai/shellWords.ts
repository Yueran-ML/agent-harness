/**
 * The words of the frame of the AI tools that no table of the catalogues holds yet (`messages/aiShell.ts`), in the language of the
 * catalogue in use: Chinese with the Chinese catalogue, Japanese with the Japanese one, else English. Once the table is wired into the
 * catalogues under `label.studio.aiShell` and `hint.studio.aiShell`, this reads them from `useWords()` as every other word is read.
 */
import { useWords } from '../../app/locale';
import type { Messages } from '../../messages/en';
import { ja } from '../../messages/ja';
import { zhCN } from '../../messages/zh-CN';
import {
  aiShellHintsEn, aiShellHintsJa, aiShellHintsZh, aiShellLabelsEn, aiShellLabelsJa, aiShellLabelsZh, type AiShellLabel, type AiShellSentence,
} from '../../messages/aiShell';

/** The words of the frame of the AI tools in one language: its labels, and its sentences. */
export interface ShellWords { labels: Readonly<Record<AiShellLabel, string>>; hints: Readonly<Record<AiShellSentence, string>> }

const EN: ShellWords = { labels: aiShellLabelsEn, hints: aiShellHintsEn };
const ZH: ShellWords = { labels: aiShellLabelsZh, hints: aiShellHintsZh };
const JA: ShellWords = { labels: aiShellLabelsJa, hints: aiShellHintsJa };

/** The words of the frame of the AI tools in the language of a catalogue. */
export function shellWordsOf(words: Messages): ShellWords {
  return words === zhCN ? ZH : words === ja ? JA : EN;
}

/** The words of the frame of the AI tools in the language of the page. */
export function useShellWords(): ShellWords {
  return shellWordsOf(useWords());
}

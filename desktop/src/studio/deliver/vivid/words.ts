/**
 * The words of the panel of HDR Vivid, in the language in use. They are kept with the catalogues
 * of the interface (`messages/vivid.ts`), in English, Chinese and Japanese, each said by its
 * English: its labels under `label.studio.vivid`, its sentences under `hint.studio.vivid`.
 */
import { useCallback, useMemo } from 'react';
import { useWords } from '../../../app/locale';
import type { VividText } from '../../../messages/vivid';
import { refusalText } from '../../inspector/refusal';

export { vividEn, vividJa, vividZh, type VividText } from '../../../messages/vivid';

/** The words of the panel in the language in use: its labels and its sentences, as one. */
export function useVividText() {
  const words = useWords();
  const labels = words.label.studio.vivid, sentences = words.hint.studio.vivid;
  const text = useMemo<Record<VividText, string>>(() => ({ ...labels, ...sentences }), [labels, sentences]);
  return useCallback((key: VividText) => text[key], [text]);
}

/** A failure of the preview as it is shown: the sentence for the engine's refusal in the reader's language, never a bare `String(error)`. */
export function useVividFailure() {
  const words = useWords().hint.studio;
  return useCallback((error: unknown) => {
    console.warn('[hdr vivid]', error);
    return refusalText(error, words);
  }, [words]);
}

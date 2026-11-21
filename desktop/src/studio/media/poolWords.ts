import { useCallback } from 'react';
import { useWords } from '../../app/locale';
import type { PoolText } from '../../messages/pool';

/** Says a word of the search, the filters and the columns of the media pool by its English. */
export type SayPool = (key: PoolText) => string;

/** The words of the search, the filters and the columns of the media pool: the same function while the language is the same. */
export function usePoolText(): SayPool {
  const text = useWords().label.studio.mediaPool;
  return useCallback((key: PoolText) => text[key], [text]);
}

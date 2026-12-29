import { ChevronRight } from 'lucide-react';
import { useWords } from './locale';

/** What a program said, where a person may want to see it: under the words of the page, folded away. */
export function Details({ said }: { said: string }) {
  const words = useWords();
  if (said === '') return null;
  return <details className="aside">
    <summary><ChevronRight size={13} aria-hidden="true" />{words.label.details}</summary>
    <p className="tool-code mono">{said}</p>
  </details>;
}

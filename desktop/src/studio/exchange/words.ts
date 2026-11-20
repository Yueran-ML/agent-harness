import { useWords } from '../../app/locale';
import type { ExchangeText } from '../../messages/exchange';

/** The words of the exchange of a timeline with other editors, each said by its English. */
export function useExchangeText() {
  const text = useWords().label.studio.exchange;
  return (key: ExchangeText) => text[key];
}

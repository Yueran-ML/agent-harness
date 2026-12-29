import { useState } from 'react';
import { useFairlightText } from './words';

export function AudioProblem({ message, className }: { message?: string | null; className?: string }) {
  const t = useFairlightText();
  const [dismissed, setDismissed] = useState<string>();
  if (!message || dismissed === message) return null;
  return <span className={className} role="alert">{message}
    <button type="button" onClick={() => setDismissed(message)}>{t('Dismiss')}</button>
  </span>;
}

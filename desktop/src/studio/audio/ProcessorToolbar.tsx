import { useSyncExternalStore } from 'react';
import { useWords } from '../../app/locale';
import type { Dynamics, Equalizer } from '../engine';
import { useFairlightText } from '../fairlight/words';
import type { Modifiers } from './mixerModel';
import type { ProcessorModule } from './processorModel';
import type { AutomationTarget } from '../fairlight/automation';
import { useAutomationTouch } from '../fairlight/AutomationTouch';
import { useShowAutomation } from '../fairlight/ShowAutomationMenu';

// Only this module's settings; no strip identity, routing, inserts, fader or pan.
const clipboard: Partial<Record<ProcessorModule, Equalizer | Dynamics>> = {};
const listeners = new Set<() => void>();
function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}
export function copyProcessor(module: ProcessorModule, value: Equalizer | Dynamics) {
  const copied = structuredClone(value);
  if ('compressor' in copied) copied.compressor.sidechain = { on: false, listen: false, source: null };
  clipboard[module] = copied;
  for (const listener of listeners) listener();
}
export function pastedProcessor(module: ProcessorModule, value: Equalizer | Dynamics) {
  const saved = clipboard[module];
  return saved && (module !== 'eq' || (saved as Equalizer).bands.length === (value as Equalizer).bands.length) ? structuredClone(saved) : null;
}
export function ProcessorToolbar<T extends Equalizer | Dynamics>({ module, value, disabled, reset, commit, enable, paste = commit, enableTarget = null }: {
  module: ProcessorModule; value: T; disabled: boolean; reset: T; commit: (value: T, modifiers?: Modifiers) => void; enable: (on: boolean, modifiers?: Modifiers) => void;
  /** What Paste does: written as automation only under Write on Paste (`useProcessor().paste`). */
  paste?: (value: T, modifiers?: Modifiers) => void;
  /** The module's enable as a setting of a track or bus, whose automation its right-click shows. */
  enableTarget?: AutomationTarget | null;
}) {
  const t = useFairlightText(), automation = useAutomationTouch(), showMenu = useShowAutomation();
  const hints = useWords().hint.studio.edit;
  const copied = useSyncExternalStore(subscribe, () => clipboard[module]);
  const saved = pastedProcessor(module, value);
  const issue = !copied ? hints.fair_no_copy : !saved ? hints.fair_eq_bands : undefined;
  return <div className="processor-toolbar">
    {showMenu.menu}
    <label data-automation-state={enableTarget ? automation?.status(enableTarget) ?? undefined : undefined} onContextMenu={showMenu.open(enableTarget)}><input type="checkbox" checked={value.on} disabled={disabled} aria-label={t('Enable')} title={t('Enable')} onClick={event => { event.preventDefault(); enable(!value.on, event); }} readOnly />{t('Enable')}</label>
    <button type="button" disabled={disabled} onClick={event => commit(reset, event)}>{t('Reset')}</button>
    <button type="button" onClick={() => copyProcessor(module, value)}>{t('Copy')}</button>
    <button type="button" disabled={disabled || !saved} title={issue} onClick={event => {
      if (saved) paste(saved as T, event);
    }}>{t('Paste')}</button>
  </div>;
}

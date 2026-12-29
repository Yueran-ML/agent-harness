import { useWords } from '../app/locale';
import { Sheet } from '../app/Sheet';
import { shortcutOf } from '../app/system';
import { clipShortcuts } from './timeline/editKeys';

/** Keep menu labels and the reference on the same platform-specific key names. */
export function ShortcutHelp({ onClose }: { onClose: () => void }) {
  const s = useWords().label.studio;
  const groups: [string, [string, ...string[]][]][] = [
    [s.shortcutTransport, [
      [s.playKeys, 'Space'], [s.jklKeys, 'J', 'K', 'L'], [s.stepKeys, 'ArrowLeft', 'ArrowRight'], [s.edgeKeys, 'Home', 'End'],
      [s.historyKeys, 'Ctrl+Z', 'Ctrl+Shift+Z'],
    ]],
    [s.shortcutTimeline, [
      [s.toolKeys, 'A', 'T', 'B'], [s.markKeys, 'I', 'O', 'Alt+X'], [s.clipKeysHelp, 'D', 'N', 'Ctrl+Shift+L'],
      [s.clipboardKeys, clipShortcuts.cut, clipShortcuts.copy, clipShortcuts.paste], [s.keepGap, clipShortcuts.lift], [s.closeGap, clipShortcuts.ripple],
      [s.editPointKeys, 'ArrowUp', 'ArrowDown'], [s.selectKeys, 'Ctrl+ArrowLeft', 'Ctrl+ArrowRight', 'Ctrl+ArrowUp', 'Ctrl+ArrowDown'],
      [s.bladeKeys, 'Ctrl+B', 'Ctrl+\\'], [s.retimeKeys, 'R', 'Ctrl+R'], [s.transitionKeys, 'Ctrl+T', 'Shift+T'],
      [s.lockKeys, 'Alt+Shift+1–9', 'Alt+Shift+F1–F9'], [s.sourceKeys, 'F9', 'F10', 'F11', 'F12', 'Shift+F12'],
    ]],
    [s.shortcutGrade, [[s.highlightKeys, 'Shift+H', 'Alt+Shift+H']]],
    [s.shortcutPhotos, [[s.brushKeys, 'B', 'E', 'J', 'Shift+J'], [s.brushSizeKeys, '[', ']']]],
  ];
  return <Sheet title={s.studioShortcuts} onClose={onClose} wide>
    {groups.map(([title, rows]) => <section key={title} className="studio-key-group">
      <h3>{title}</h3>
      <dl>{rows.map(([label, ...keys]) => <div key={label}><dt>{label}</dt><dd>{keys.map(shortcutOf).join(' / ')}</dd></div>)}</dl>
    </section>)}
  </Sheet>;
}

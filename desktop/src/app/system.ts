/**
 * What the page has to know of the system that it is shown on.
 *
 * On macOS the buttons of the window stand at the left end of the bar, and a shortcut is written
 * with ⌘, the key that it is pressed with there in the place of Ctrl; but where ⌘ with the key is
 * the system's, as ⌘W and ⌘M are on macOS, whose menu closes and minimizes the window with them,
 * the key is pressed with the Control key itself. Elsewhere a shortcut is pressed with Ctrl, as it
 * is written there.
 */

/**
 * Whether the application can start with the system, in the tray, and whether it does; and, on
 * macOS, whether the system waits for the user to allow it in its settings before it opens it.
 */
export interface LoginItem {
  offered: boolean;
  on: boolean;
  approval: boolean;
}

/** What the shell says of the start with the system. Anything else offers none. */
export function loginItemOf(answer: unknown): LoginItem {
  const given = answer !== null && typeof answer === 'object' ? answer as Record<string, unknown> : {};
  const offered = given.offered === true;
  const approval = offered && given.approval === true;
  return { offered, on: offered && (given.on === true || approval), approval };
}

/**
 * Whether the page is shown in the application on macOS: the main window is told the system by its bridge (`columbina`), and the
 * floating window of the video scopes by its own (`columbinaScopes`). Where there is no page, as for a key worked out apart from
 * one, it is not.
 */
export function onMac(): boolean {
  return typeof window !== 'undefined' && (window.columbina?.platform ?? window.columbinaScopes?.platform) === 'darwin';
}

/**
 * Whether the editing studio can be opened here: on Windows and on macOS, whose packages bring its
 * engine. A page in a browser, with no shell, shows the studio of the replay.
 */
export function studioSupported(): boolean {
  const platform = window.columbina?.platform;
  return platform === undefined || platform === 'win32' || platform === 'darwin';
}

/** The key that is held for a shortcut, as the system names it. */
export function modifier(): string {
  return onMac() ? '⌘' : 'Ctrl';
}

/** A shortcut of a key with Ctrl, or with ⌘ on macOS, as the system writes it: Ctrl+B there, ⌘B here. */
export function shortcut(key: string): string {
  return shortcutOf(`Ctrl+${key}`);
}

/** The keys that are held for a shortcut, each with the sign that a Mac writes for it, in the order that it writes them in. */
const HELD: readonly (readonly [name: string, sign: string])[] = [['Control', '⌃'], ['Alt', '⌥'], ['Shift', '⇧'], ['Ctrl', '⌘']];

/** The keys of a shortcut as Windows writes it, the one pressed last: Ctrl+Alt+G is Ctrl, Alt and G. The key itself can be the plus: Ctrl++. */
const partsOf = (keys: string): string[] => (keys.endsWith('++') ? [...keys.slice(0, -2).split('+'), '+'] : keys.split('+'));

/**
 * The keys that a Mac writes by a sign, as its menus do. Its key marked delete is the one that Windows names Backspace (⌫), and
 * the key that deletes forward, fn with that key on many of its keyboards, is the one that Windows names Delete (⌦).
 */
const MAC_SIGNS: ReadonlyMap<string, string> = new Map([['Delete', '⌦'], ['Backspace', '⌫']]);

/**
 * A shortcut as the system writes it, given as Windows writes it: Ctrl+Alt+G there is ⌥⌘G on macOS, where ⌘ is held in the
 * place of Ctrl and the keys held are written before the key, with no plus, in the order of the Mac. `Control` is the Control
 * key itself, which a Mac holds for a key whose ⌘ is the system's (Control+W wipes, as ⌘W closes the window there): it is
 * written Ctrl elsewhere and ⌃ there. The keys held alone are written too: Ctrl+Shift there, ⇧⌘ here. On a Mac Delete and
 * Backspace are written by their signs, ⌦ and ⌫: the key that a Mac marks delete is Backspace. What follows the shortcut in a
 * tooltip, as the speed that Shift+J plays at, is written after it, apart from it.
 */
export function shortcutOf(keys: string): string {
  const parts = partsOf(keys);
  if (!onMac()) return parts.map(part => (part === 'Control' ? 'Ctrl' : part)).join('+');
  const held = HELD.filter(([name]) => parts.includes(name)).map(([, sign]) => sign).join('');
  return held + parts.filter(part => !HELD.some(([name]) => name === part)).map(part => MAC_SIGNS.get(part) ?? part).join('+');
}

/**
 * The key that is told of where Delete and Backspace both delete, as Windows names it: on a Mac the key that it marks delete,
 * Backspace (⌫), and elsewhere Delete. Where Delete alone deletes, as it deletes a node in the node editors, Delete is told.
 */
export function deletingKey(): 'Backspace' | 'Delete' {
  return onMac() ? 'Backspace' : 'Delete';
}

/**
 * The keys that a shortcut is written with by a sign, by the names that `aria-keyshortcuts` takes: the plus is Plus there, as
 * the plus joins the keys, and the others are named as the events of the keyboard name them.
 */
const ARIA_NAMES: Readonly<Record<string, string>> = { '+': 'Plus', '−': '-', '←': 'ArrowLeft', '→': 'ArrowRight', '↑': 'ArrowUp', '↓': 'ArrowDown' };

/**
 * A shortcut as `aria-keyshortcuts` names it, given as Windows writes it (`shortcutOf`): the keys joined by a plus, each by the
 * name that the events of the keyboard give it. Ctrl is Meta on macOS, where ⌘ is held in its place, and Control elsewhere;
 * `Control`, the Control key itself, is Control everywhere. Ctrl+Alt+G is Meta+Alt+G on macOS and Control+Alt+G elsewhere,
 * and Control+W is Control+W on both.
 */
export function ariaShortcutOf(keys: string): string {
  const mac = onMac();
  return partsOf(keys).map(part => (part === 'Ctrl' ? (mac ? 'Meta' : 'Control') : ARIA_NAMES[part] ?? part)).join('+');
}

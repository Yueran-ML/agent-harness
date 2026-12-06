/**
 * A click with Control on macOS. There Control with a click is the right click: Chromium tells the page of a press of the
 * left button with Control, then at once of a context menu, while the button is still down, and of no click after it. Such a
 * press opens a menu, and chooses, toggles and drags nothing. Elsewhere Ctrl with a click is a click.
 */
import { onMac } from '../app/system';

/**
 * Whether a press of the pointer, its release, or the menu that it opens comes of a click with Control on macOS, which is the
 * right click there whatever other keys are held with it: the left button is told, and Control is held as no key.
 */
export function contextClick(event: { button: number; ctrlKey: boolean }): boolean {
  return onMac() && event.button === 0 && event.ctrlKey;
}

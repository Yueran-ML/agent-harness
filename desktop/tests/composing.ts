/**
 * A key as Chromium gives it on a Mac while an input method puts characters together: the key keeps its own name, Enter or
 * Escape, and the event says isComposing with key code 229. Windows and Linux name such a key Process instead, which no field
 * of the page takes, so the fields that take Enter and Escape are tried with the keys of a Mac.
 */
export const composing = (key: string) => ({ key, isComposing: true, keyCode: 229 });

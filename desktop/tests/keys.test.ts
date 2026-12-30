// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { composerKey, isYes, keyOf, pickerKey, redoesByY, settled, SETTLE_MS, type ComposerState, type Key } from '../src/app/keys';
import { controlPasses, editingAllowed, typing, writing } from '../src/studio/keys';
import { ariaShortcutOf, deletingKey, modifier, shortcut, shortcutOf } from '../src/app/system';

const key = (name: string, given: Partial<Key> = {}): Key => ({
  key: name, shift: false, ctrl: false, alt: false, meta: false, repeat: false, composing: false, ...given,
});
const state = (given: Partial<ComposerState> = {}): ComposerState => ({
  listOpen: false, running: false, cancelling: false, armed: false, asking: false, ...given,
});
const modifiers: Partial<Key>[] = [{ shift: true }, { ctrl: true }, { alt: true }, { meta: true }];

describe('a key as the page is told of it', () => {
  const event = (given: object) => ({
    key: 'Enter', shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, repeat: false,
    isComposing: false, keyCode: 13, ...given,
  });

  it('is read with what was held down with it', () => {
    expect(keyOf(event({}))).toEqual(key('Enter'));
    expect(keyOf(event({ key: 'Tab', shiftKey: true }))).toEqual(key('Tab', { shift: true }));
    expect(keyOf(event({ ctrlKey: true, altKey: true, metaKey: true, repeat: true })))
      .toEqual(key('Enter', { ctrl: true, alt: true, meta: true, repeat: true }));
  });

  it('belongs to an input method while one puts characters together', () => {
    expect(keyOf(event({ isComposing: true })).composing).toBe(true);
  });

  it('belongs to an input method where it is told of as key 229 only', () => {
    // The key that ends a composition is told of this way by some input methods.
    expect(keyOf(event({ keyCode: 229 })).composing).toBe(true);
    expect(keyOf(event({ keyCode: 229, ctrlKey: true })).composing).toBe(true);
  });

  it('is read from an event of React by what the browser said', () => {
    const react = { ...event({ ctrlKey: true }), isComposing: undefined, nativeEvent: { isComposing: true } };
    expect(keyOf(react).composing).toBe(true);
    expect(keyOf({ ...react, nativeEvent: { isComposing: false } }).composing).toBe(false);
  });
});

describe('a key in the field', () => {
  it('does nothing of its own while an input method puts characters together', () => {
    for (const name of ['Enter', 'Escape', 'Tab', 'ArrowDown', 'ArrowUp']) {
      for (const at of [state(), state({ listOpen: true }), state({ running: true }), state({ running: true, armed: true })]) {
        expect(composerKey(key(name, { composing: true }), at)).toBeNull();
      }
    }
  });

  describe('with the list of commands open', () => {
    const open = state({ listOpen: true });

    it('moves through the list with the arrows', () => {
      expect(composerKey(key('ArrowDown'), open)).toBe('next');
      expect(composerKey(key('ArrowUp'), open)).toBe('previous');
      // Held down, an arrow goes on moving.
      expect(composerKey(key('ArrowDown', { repeat: true }), open)).toBe('next');
    });

    it('takes the chosen command with Enter or Tab, and sends nothing', () => {
      expect(composerKey(key('Enter'), open)).toBe('take');
      expect(composerKey(key('Tab'), open)).toBe('take');
    });

    it('closes the list with Esc and stops nothing, also while a turn runs', () => {
      expect(composerKey(key('Escape'), open)).toBe('closeList');
      expect(composerKey(key('Escape'), state({ listOpen: true, running: true }))).toBe('closeList');
      expect(composerKey(key('Escape'), state({ listOpen: true, running: true, armed: true }))).toBe('closeList');
    });

    it('leaves a key alone that is pressed with another one held down', () => {
      for (const held of modifiers) {
        // Shift+Tab goes back to what stands before the field. Ctrl+Enter is the answer to a question.
        expect(composerKey(key('Tab', held), open)).toBeNull();
        expect(composerKey(key('ArrowDown', held), open)).toBeNull();
        expect(composerKey(key('ArrowUp', held), open)).toBeNull();
        expect(composerKey(key('Escape', held), open)).toBeNull();
      }
      for (const held of [{ ctrl: true }, { alt: true }, { meta: true }]) {
        expect(composerKey(key('Enter', held), open)).toBeNull();
      }
      // Shift+Enter is a new line, with the list open as without it.
      expect(composerKey(key('Enter', { shift: true }), open)).toBeNull();
    });
  });

  describe('with the list closed', () => {
    it('sends with Enter and starts a new line with Shift+Enter', () => {
      expect(composerKey(key('Enter'), state())).toBe('send');
      expect(composerKey(key('Enter'), state({ running: true }))).toBe('send');
      expect(composerKey(key('Enter', { shift: true }), state())).toBeNull();
    });

    it('does not send with Enter and Alt held down', () => {
      expect(composerKey(key('Enter', { alt: true }), state())).toBeNull();
      expect(composerKey(key('Enter', { alt: true }), state({ running: true }))).toBeNull();
    });

    it('sends with Ctrl+Enter, and while a turn runs has what it sends read at once', () => {
      for (const held of [{ ctrl: true }, { meta: true }]) {
        expect(composerKey(key('Enter', held), state())).toBe('send');
        expect(composerKey(key('Enter', held), state({ running: true }))).toBe('sendNow');
        expect(composerKey(key('Enter', { ...held, shift: true }), state({ running: true }))).toBeNull();
        expect(composerKey(key('Enter', { ...held, repeat: true }), state({ running: true }))).toBeNull();
        expect(composerKey(key('Enter', { ...held, composing: true }), state({ running: true }))).toBeNull();
      }
    });

    it('leaves Ctrl+Enter to a question of the agent that waits', () => {
      expect(composerKey(key('Enter', { ctrl: true }), state({ running: true, asking: true }))).toBeNull();
      expect(composerKey(key('Enter', { ctrl: true }), state({ asking: true }))).toBeNull();
    });

    it('does not send again while Enter is held down', () => {
      expect(composerKey(key('Enter', { repeat: true }), state())).toBeNull();
    });

    it('leaves the arrows and Tab to the field', () => {
      for (const name of ['ArrowDown', 'ArrowUp', 'Tab', 'a', '/']) expect(composerKey(key(name), state())).toBeNull();
    });
  });

  describe('Esc while a turn runs', () => {
    const running = state({ running: true });

    it('is kept in mind the first time and stops the turn the second time', () => {
      expect(composerKey(key('Escape'), running)).toBe('arm');
      expect(composerKey(key('Escape'), { ...running, armed: true })).toBe('stop');
    });

    it('is one press however long it is held down', () => {
      expect(composerKey(key('Escape', { repeat: true }), running)).toBeNull();
      expect(composerKey(key('Escape', { repeat: true }), { ...running, armed: true })).toBeNull();
      // Nor does a key that is held down close the list and then go on to stop the turn.
      expect(composerKey(key('Escape', { repeat: true }), state({ listOpen: true, running: true }))).toBeNull();
    });

    it('stops nothing where nothing runs, or where the turn is being stopped already', () => {
      expect(composerKey(key('Escape'), state())).toBeNull();
      expect(composerKey(key('Escape'), state({ armed: true }))).toBeNull();
      expect(composerKey(key('Escape'), state({ running: true, cancelling: true }))).toBeNull();
      expect(composerKey(key('Escape'), state({ running: true, cancelling: true, armed: true }))).toBeNull();
    });

    it('is not meant where another key is held down with it', () => {
      for (const held of modifiers) {
        expect(composerKey(key('Escape', held), running)).toBeNull();
        expect(composerKey(key('Escape', held), { ...running, armed: true })).toBeNull();
      }
    });
  });
});

describe('a key in the filter of the models', () => {
  it('moves through the models with the arrows, also while it is held down', () => {
    expect(pickerKey(key('ArrowDown'))).toBe('next');
    expect(pickerKey(key('ArrowUp'))).toBe('previous');
    expect(pickerKey(key('ArrowDown', { repeat: true }))).toBe('next');
    expect(pickerKey(key('ArrowUp', { repeat: true }))).toBe('previous');
  });

  it('chooses with Enter and closes with Esc, once for each press', () => {
    expect(pickerKey(key('Enter'))).toBe('take');
    expect(pickerKey(key('Escape'))).toBe('close');
    expect(pickerKey(key('Enter', { repeat: true }))).toBeNull();
    expect(pickerKey(key('Escape', { repeat: true }))).toBeNull();
  });

  it('leaves every other key to the filter, and Tab to the browser', () => {
    for (const name of ['a', ' ', 'Tab', 'Home', 'End', 'ArrowLeft', 'ArrowRight', 'Backspace']) {
      expect(pickerKey(key(name)), name).toBeNull();
    }
  });

  it('does nothing of its own while an input method puts characters together, or with another key held down', () => {
    for (const name of ['Enter', 'Escape', 'ArrowDown', 'ArrowUp']) {
      expect(pickerKey(key(name, { composing: true })), name).toBeNull();
      for (const held of modifiers) expect(pickerKey(key(name, held)), `${name} ${JSON.stringify(held)}`).toBeNull();
    }
  });
});

describe('a yes by the keyboard', () => {
  it('is Ctrl+Enter, or the same with the key of a Mac', () => {
    expect(isYes(key('Enter', { ctrl: true }))).toBe(true);
    expect(isYes(key('Enter', { meta: true }))).toBe(true);
  });

  it('is never Enter alone', () => {
    expect(isYes(key('Enter'))).toBe(false);
  });

  it('is no other key, and not Enter with more held down', () => {
    expect(isYes(key(' ', { ctrl: true }))).toBe(false);
    expect(isYes(key('y', { ctrl: true }))).toBe(false);
    expect(isYes(key('Enter', { ctrl: true, shift: true }))).toBe(false);
    expect(isYes(key('Enter', { ctrl: true, alt: true }))).toBe(false);
    expect(isYes(key('Enter', { shift: true }))).toBe(false);
    expect(isYes(key('Enter', { alt: true }))).toBe(false);
  });

  it('is not a key that is held down', () => {
    // One yes is one press. A key held down from before the question is no yes to it.
    expect(isYes(key('Enter', { ctrl: true, repeat: true }))).toBe(false);
  });

  it('is not a key of an input method', () => {
    // Ctrl+Enter ends a composition in some input methods.
    expect(isYes(key('Enter', { ctrl: true, composing: true }))).toBe(false);
    expect(isYes(key('Enter', { meta: true, composing: true }))).toBe(false);
  });
});

describe('the first moment of a question', () => {
  it('lasts half a second, in which nothing answers it', () => {
    expect(SETTLE_MS).toBe(500);
    expect(settled(1000, 1000)).toBe(false);
    expect(settled(1000, 1499)).toBe(false);
    expect(settled(1000, 1500)).toBe(true);
    expect(settled(1000, 60_000)).toBe(true);
  });

  it('is not over where the clock went back', () => {
    expect(settled(1000, 900)).toBe(false);
  });
});

describe('the keys of the studio on a control that has the keyboard', () => {
  const input = (type: string, readOnly = false) => {
    const element = document.createElement('input');
    element.type = type;
    element.readOnly = readOnly;
    return element;
  };
  const undo = key('z', { ctrl: true });

  it('does not read a collapsed selection for Copy and leaves selected text to the browser', () => {
    const selection = window.getSelection()!;
    const read = vi.spyOn(selection, 'toString');
    const label = document.createElement('span');
    label.textContent = 'Clip name';
    document.body.append(label);
    try {
      selection.collapse(document.body, 0);
      expect(editingAllowed(document.body, key('c', { ctrl: true }))).toBe(true);
      expect(read).not.toHaveBeenCalled();

      selection.selectAllChildren(label);
      expect(editingAllowed(label, key('C', { meta: true }))).toBe(false);
      expect(editingAllowed(label, key('c', { ctrl: true }))).toBe(false);

      label.replaceChildren(document.createElement('img'));
      selection.selectAllChildren(label);
      expect(selection.isCollapsed).toBe(false);
      expect(editingAllowed(label, key('c', { ctrl: true }))).toBe(true);
    } finally {
      read.mockRestore();
      selection.removeAllRanges();
      label.remove();
    }
  });

  it('go on to the studio with Ctrl from a slider, a check box, a radio button and a field that is read only', () => {
    for (const control of [input('range'), input('checkbox'), input('radio'), input('text', true)]) {
      expect(controlPasses(control, undo)).toBe(true);
      expect(editingAllowed(control, undo)).toBe(true);
      expect(editingAllowed(control, key('Z', { ctrl: true, shift: true }))).toBe(true);
      expect(editingAllowed(control, key('z', { meta: true }))).toBe(true);
    }
  });

  it('keep each control’s own keys while allowing timeline shortcuts', () => {
    for (const control of [input('range'), input('checkbox'), input('radio')]) {
      for (const name of [' ', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown']) {
        expect(editingAllowed(control, key(name))).toBe(control.type === 'range' && name === ' ');
        expect(editingAllowed(control, key(name, { ctrl: true }))).toBe(false);
      }
      expect(editingAllowed(control, key('Delete'))).toBe(false);
      expect(editingAllowed(control, key('z'))).toBe(true);
    }
  });

  it('stay with a field that is read only for choosing and copying its text, and with every field written in', () => {
    const kept = input('text', true);
    expect(editingAllowed(kept, key('a', { ctrl: true }))).toBe(false);
    expect(editingAllowed(kept, key('c', { ctrl: true }))).toBe(false);
    expect(editingAllowed(document.createElement('select'), undo)).toBe(true);
    for (const field of [input('text'), document.createElement('textarea')]) {
      expect(controlPasses(field, undo)).toBe(false);
      expect(editingAllowed(field, undo)).toBe(false);
    }
    expect(editingAllowed(input('range'), { ...undo, composing: true })).toBe(false);
  });
});

describe('where the keyboard types text, which the keys of macOS edit', () => {
  /** A field of a type as the page writes it, or with no type written where it is null. */
  const field = (type: string | null, readOnly = false) => {
    const element = document.createElement('input');
    if (type !== null) element.setAttribute('type', type);
    element.readOnly = readOnly;
    return element;
  };
  const area = (readOnly: boolean) => Object.assign(document.createElement('textarea'), { readOnly });
  /** Text that can be edited, with a word and a check box within it. */
  const editable = (value: string) => {
    const text = document.createElement('div');
    text.setAttribute('contenteditable', value);
    return { text, word: text.appendChild(document.createElement('b')), box: text.appendChild(field('checkbox')) };
  };
  const textTypes = ['text', 'search', 'url', 'tel', 'email', 'password', 'number'];
  const otherTypes = ['color', 'date', 'datetime-local', 'month', 'week', 'time', 'file', 'button', 'submit', 'reset', 'image', 'hidden', 'checkbox',
    'radio', 'range'];

  it('is a field of each type that types text, and one with no type or a type that a browser does not know, which it takes for text', () => {
    for (const type of [...textTypes, 'SEARCH', null, '', 'unknown', 'datetime']) expect(typing(field(type)), String(type)).toBe(true);
  });

  it('is a text area, and text that can be edited with all that lies within it', () => {
    expect(typing(area(false))).toBe(true);
    for (const value of ['true', '']) {
      const { text, word, box } = editable(value);
      expect([typing(text), typing(word), typing(box)], value).toEqual([true, true, true]);
    }
  });

  it('is not a field of any other type, a list to choose from, a button, or a field or a text area that is read only', () => {
    for (const type of otherTypes) expect(typing(field(type)), type).toBe(false);
    for (const type of textTypes) expect(typing(field(type, true)), `${type} read only`).toBe(false);
    expect(typing(area(true))).toBe(false);
    for (const name of ['select', 'button', 'div']) expect(typing(document.createElement(name)), name).toBe(false);
    const { text, word, box } = editable('false');
    expect([typing(text), typing(word), typing(box)]).toEqual([false, false, false]);
    expect(typing(null)).toBe(false);
    expect(typing(document)).toBe(false);
  });

  it('is among what the studio writes into, which is every field, text area, list and text that can be edited, read only or not', () => {
    for (const type of [...textTypes, ...otherTypes]) {
      for (const readOnly of [false, true]) expect(writing(field(type, readOnly)), `${type} ${readOnly}`).toBe(true);
    }
    for (const element of [area(false), area(true), document.createElement('select'), editable('true').word]) expect(writing(element)).toBe(true);
    for (const element of [document.createElement('button'), editable('false').word, null, document]) expect(writing(element)).toBe(false);
  });
});

describe('Ctrl+Y in the studio', () => {
  afterEach(() => { vi.unstubAllGlobals(); });

  it('redoes on Windows and Linux, alone and by its letter only', () => {
    for (const platform of ['win32', 'linux']) {
      vi.stubGlobal('clavilux', { platform });
      expect(redoesByY(key('y', { ctrl: true }), 'y')).toBe(true);
      expect(redoesByY(key('z', { ctrl: true }), 'z')).toBe(false);
      for (const fields of [{ shift: true }, { alt: true }, { meta: true }, { composing: true }]) {
        expect(redoesByY(key('y', { ctrl: true, ...fields }), 'y')).toBe(false);
      }
      expect(redoesByY(key('y'), 'y')).toBe(false);
    }
  });

  it('does nothing on macOS, where only Cmd+Shift+Z redoes', () => {
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    expect(redoesByY(key('y', { ctrl: true }), 'y')).toBe(false);
  });
});

describe('a shortcut as the system writes it', () => {
  afterEach(() => { vi.unstubAllGlobals(); });

  it('is written as Windows writes it on Windows and Linux, with the Control key itself written Ctrl', () => {
    for (const platform of ['win32', 'linux']) {
      vi.stubGlobal('clavilux', { platform });
      expect(modifier()).toBe('Ctrl');
      expect(shortcut('B')).toBe('Ctrl+B');
      expect(shortcut('Shift+B')).toBe('Ctrl+Shift+B');
      expect(shortcutOf('Ctrl+Alt+G')).toBe('Ctrl+Alt+G');
      expect(shortcutOf('Control+W')).toBe('Ctrl+W');
      expect(shortcutOf('Ctrl++')).toBe('Ctrl++');
      expect(shortcutOf('Ctrl+Shift')).toBe('Ctrl+Shift');
      expect(shortcutOf('F2')).toBe('F2');
    }
  });

  it('is written with the signs of a Mac on macOS, ⌘ for Ctrl and ⌃ for the Control key, in the order of the Mac and with no plus', () => {
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    expect(modifier()).toBe('⌘');
    expect(shortcut('B')).toBe('⌘B');
    expect(shortcut('Shift+B')).toBe('⇧⌘B');
    expect(shortcutOf('Ctrl+Alt+G')).toBe('⌥⌘G');
    expect(shortcutOf('Ctrl+Shift+Alt+L')).toBe('⌥⇧⌘L');
    expect(shortcutOf('Control+W')).toBe('⌃W');
    expect(shortcutOf('Ctrl++')).toBe('⌘+');
    expect(shortcutOf('Ctrl+−')).toBe('⌘−');
    expect(shortcutOf('Ctrl+Shift')).toBe('⇧⌘');
    expect(shortcutOf('Alt')).toBe('⌥');
    expect(shortcutOf('F2')).toBe('F2');
  });

  it('is written with ⌦ for Delete and ⌫ for Backspace on macOS, where the key marked delete is Backspace', () => {
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    expect(shortcutOf('Delete')).toBe('⌦');
    expect(shortcutOf('Backspace')).toBe('⌫');
    expect(shortcutOf('Shift+Delete')).toBe('⇧⌦');
    expect(shortcutOf('Ctrl+Backspace')).toBe('⌘⌫');
    expect(shortcutOf('Alt+Backspace')).toBe('⌥⌫');
    expect(shortcutOf('Control+Delete')).toBe('⌃⌦');
    expect(shortcut('Shift+Delete')).toBe('⇧⌘⌦');
  });

  it('is written with Delete and Backspace by their names on Windows and Linux, and without the application', () => {
    for (const platform of ['win32', 'linux', undefined]) {
      vi.stubGlobal('clavilux', platform === undefined ? undefined : { platform });
      expect(shortcutOf('Delete'), platform).toBe('Delete');
      expect(shortcutOf('Backspace'), platform).toBe('Backspace');
      expect(shortcutOf('Shift+Delete'), platform).toBe('Shift+Delete');
      expect(shortcutOf('Ctrl+Backspace'), platform).toBe('Ctrl+Backspace');
      expect(shortcutOf('Alt+Backspace'), platform).toBe('Alt+Backspace');
      expect(shortcutOf('Control+Delete'), platform).toBe('Ctrl+Delete');
      expect(shortcut('Shift+Delete'), platform).toBe('Ctrl+Shift+Delete');
    }
  });

  it('is written ⌫ and named Backspace on macOS where Delete and Backspace both delete, and is Delete elsewhere', () => {
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    expect([deletingKey(), shortcutOf(deletingKey()), ariaShortcutOf(deletingKey())]).toEqual(['Backspace', '⌫', 'Backspace']);
    for (const platform of ['win32', 'linux', undefined]) {
      vi.stubGlobal('clavilux', platform === undefined ? undefined : { platform });
      expect([deletingKey(), shortcutOf(deletingKey()), ariaShortcutOf(deletingKey())], platform).toEqual(['Delete', 'Delete', 'Delete']);
    }
  });

  it('is written as the system writes it in the floating window of the video scopes, whose own bridge names the system', () => {
    vi.stubGlobal('claviluxScopes', { platform: 'darwin' });
    expect(shortcutOf('Ctrl+Shift+W')).toBe('⇧⌘W');
    vi.stubGlobal('claviluxScopes', { platform: 'win32' });
    expect(shortcutOf('Ctrl+Shift+W')).toBe('Ctrl+Shift+W');
  });
});

describe('a shortcut as a reader is told it', () => {
  afterEach(() => { vi.unstubAllGlobals(); });

  it('names Ctrl Control on Windows and Linux, joins the keys by a plus, and names the keys written by a sign', () => {
    for (const platform of ['win32', 'linux']) {
      vi.stubGlobal('clavilux', { platform });
      expect(ariaShortcutOf('Ctrl+Alt+G')).toBe('Control+Alt+G');
      expect(ariaShortcutOf('Control+W')).toBe('Control+W');
      expect(ariaShortcutOf('Ctrl+Shift+I')).toBe('Control+Shift+I');
      expect(ariaShortcutOf('Ctrl+[')).toBe('Control+[');
      expect(ariaShortcutOf('Ctrl++')).toBe('Control+Plus');
      expect(ariaShortcutOf('Ctrl+−')).toBe('Control+-');
      expect(ariaShortcutOf('Alt+←')).toBe('Alt+ArrowLeft');
      expect(ariaShortcutOf('Shift+Home')).toBe('Shift+Home');
      expect(ariaShortcutOf('Delete')).toBe('Delete');
    }
  });

  it('names Ctrl Meta on macOS, where ⌘ is held in its place, and the Control key itself Control', () => {
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    expect(ariaShortcutOf('Ctrl+Alt+G')).toBe('Meta+Alt+G');
    expect(ariaShortcutOf('Control+W')).toBe('Control+W');
    expect(ariaShortcutOf('Ctrl+Shift+I')).toBe('Meta+Shift+I');
    expect(ariaShortcutOf('Ctrl++')).toBe('Meta+Plus');
    expect(ariaShortcutOf('Alt+Shift+H')).toBe('Alt+Shift+H');
    expect(ariaShortcutOf('Alt+↑')).toBe('Alt+ArrowUp');
    expect(ariaShortcutOf('Shift+Space')).toBe('Shift+Space');
  });

  it('names Delete and Backspace as the events of the keyboard name them on every system, though a Mac writes them by signs', () => {
    for (const platform of ['darwin', 'win32', 'linux']) {
      vi.stubGlobal('clavilux', { platform });
      expect(ariaShortcutOf('Delete'), platform).toBe('Delete');
      expect(ariaShortcutOf('Backspace'), platform).toBe('Backspace');
      expect(ariaShortcutOf('Shift+Delete'), platform).toBe('Shift+Delete');
    }
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    expect(ariaShortcutOf('Ctrl+Backspace')).toBe('Meta+Backspace');
    vi.stubGlobal('clavilux', { platform: 'win32' });
    expect(ariaShortcutOf('Ctrl+Backspace')).toBe('Control+Backspace');
  });
});

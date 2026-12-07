// @vitest-environment jsdom
/**
 * A click with Control on a Mac on the words of the Transcription window (`src/studio/transcript/TranscriptText`), which says on
 * which word a press, a release and a right click were, the window doing the rest. On a Mac the left button pressed with Control is
 * the right one: the page is told of the press of the left button with Control, of the menu at once, and of the release, and of no
 * click. Such a press is no press of a word, which would choose it and move the playhead, as a press of the right button is not, and
 * the menu opens on the word. On Windows a press with Ctrl is a press of the word, as a press without it is.
 */
import { cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { en } from '../src/messages/en';
import { mediaRows, mediaWords } from '../src/studio/transcript/model';
import { TranscriptText } from '../src/studio/transcript/TranscriptText';
import { likeABrowser } from './mounted';

beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

/** "Hello world. Again", one sentence of the media m1, and what the window is told of the presses, releases and menus on it. */
function transcript() {
  const words = mediaWords('m1', { words: [
    { start_us: 0, end_us: 400_000, text: 'Hello' }, { start_us: 400_000, end_us: 800_000, text: 'world.' }, { start_us: 800_000, end_us: 1_200_000, text: 'Again' },
  ] });
  const told = { onPress: vi.fn(), onRelease: vi.fn(), onMenu: vi.fn() };
  render(<TranscriptText rows={mediaRows(words, [[0, 3]])} words={words} chosen={null} playhead={null} hits={[]} current={null} showSpeakers={false}
    speakerOf={() => ''} nameOf={() => ''} timecodeOf={() => '00:00:00:00'} pendingOf={() => ({ name: '', timecode: '', share: null })} empty=""
    text={{ labels: en.label.studio.transcript, hints: en.hint.studio.transcript, close: en.label.close, cancel: en.label.cancel }}
    onDrag={() => {}} onKey={() => {}} onRename={() => {}} {...told} />);
  return { ...told, word: (at: number) => document.querySelector(`[data-at="${at}"]`)! };
}

describe('the words of the Transcription window', () => {
  it('take a press with Control on a Mac as no press of the word, and open the menu on it', () => {
    vi.stubGlobal('columbina', { platform: 'darwin' });
    const { onPress, onRelease, onMenu, word } = transcript();
    fireEvent.mouseDown(word(1), { button: 0, buttons: 1, ctrlKey: true, detail: 1 });
    fireEvent.contextMenu(word(1), { button: 0, ctrlKey: true, clientX: 20, clientY: 30 });
    fireEvent.mouseUp(word(1), { button: 0, ctrlKey: true });
    expect(onPress).not.toHaveBeenCalled();
    expect(onRelease).not.toHaveBeenCalled();
    expect(onMenu.mock.calls).toEqual([[1, 20, 30]]);
    // A press of the left button alone is a press of the word.
    fireEvent.mouseDown(word(2), { button: 0, buttons: 1, detail: 1 });
    fireEvent.mouseUp(word(2), { button: 0 });
    expect(onPress.mock.calls).toEqual([[2, 1]]);
    expect(onRelease).toHaveBeenCalledTimes(1);
  });

  it('take a press with Ctrl on Windows as a press of the word, as a press without it', () => {
    vi.stubGlobal('columbina', { platform: 'win32' });
    const { onPress, onRelease, word } = transcript();
    fireEvent.mouseDown(word(1), { button: 0, buttons: 1, ctrlKey: true, detail: 1 });
    fireEvent.mouseUp(word(1), { button: 0, ctrlKey: true });
    expect(onPress.mock.calls).toEqual([[1, 1]]);
    expect(onRelease).toHaveBeenCalledTimes(1);
  });
});

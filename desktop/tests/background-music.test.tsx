// @vitest-environment jsdom
/** The music of the window: the files that the settings take for it, by their size. */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { MusicSettings, useBackgroundMusic } from '../src/BackgroundMusic';
import { likeABrowser } from './mounted';

/** The settings of the music, with the field that the dialog of the system gives a file to. */
function Music() {
  const music = useBackgroundMusic();
  return <>{music.fileInput}<MusicSettings music={music} /></>;
}

const settle = () => act(async () => { await new Promise(resolve => { setTimeout(resolve, 0); }); });

/** Choose a file of music of so many bytes, as the dialog of the system gives it. */
async function choose(bytes: number) {
  const file = new File(['music'], 'Moonlight.mp3', { type: 'audio/mpeg' });
  Object.defineProperty(file, 'size', { value: bytes });
  fireEvent.change(document.querySelector('.music-file-input')!, { target: { files: [file] } });
  await settle();
}

beforeEach(() => {
  likeABrowser();
  // The store of the browser cannot be opened here, so a file that is taken plays in this window alone.
  vi.stubGlobal('indexedDB', { open: () => { throw new Error('There is no store here.'); } });
  // The DOM of the tests plays nothing, and has no addresses for the files that would be played.
  vi.stubGlobal('URL', Object.assign(class extends URL {}, { createObjectURL: () => 'blob:music', revokeObjectURL: () => {} }));
  vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
  vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

// A MB is 1,000,000 bytes on macOS, as the Finder counts it, and 1,048,576 bytes elsewhere, as Windows counts it.
it.each([
  ['macOS', 'darwin', 100_000_000],
  ['Windows', 'win32', 104_857_600],
  ['Linux', 'linux', 104_857_600],
] as const)('takes a file of up to 100 MB on %s, and refuses one a byte larger', async (_system, platform, most) => {
  vi.stubGlobal('columbina', { platform, getLocalMusic: async () => null });
  render(<Music />);
  await settle();
  await choose(most + 1);
  expect(screen.getByRole('alert').textContent).toBe('Choose a file that is not empty and no larger than 100 MB.');
  await choose(most);
  expect(screen.queryByRole('alert')).toBeNull();
  expect(document.querySelector('.music-card strong')!.textContent).toBe('Moonlight');
});

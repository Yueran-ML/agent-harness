// @vitest-environment jsdom
/**
 * The buttons of the tree of albums of the Photo page that move the album chosen (Alt with an arrow), whose tooltips name
 * their keys as the system writes them.
 */
import { cleanup, render } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import type { PhotoAlbum } from '../src/studio/engine';
import { AlbumTree } from '../src/studio/photo/AlbumTree';

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const ALBUMS: PhotoAlbum[] = [{ id: 'a1', name: 'Trip', parent: null, photos: [] }, { id: 'a2', name: 'Family', parent: null, photos: [] }];
const mount = () => render(<AlbumTree albums={ALBUMS} selected="a2" session={1} onSelect={() => {}} onEdit={async () => null}
  onDropStills={() => {}} onDropPhotos={() => {}} />);
const titles = () => ['album-up', 'album-down', 'album-out', 'album-in'].map(id => document.querySelector<HTMLElement>(`[data-test="${id}"]`)!.title);

it('names the keys that move an album as Windows writes them on Windows and Linux', () => {
  for (const platform of ['win32', 'linux']) {
    vi.stubGlobal('columbina', { platform });
    mount();
    expect(titles()).toEqual(['Move up (Alt+↑)', 'Move down (Alt+↓)', 'Move out of the album (Alt+←)', 'Move into the album above (Alt+→)']);
    cleanup();
  }
});

it('names the keys that move an album with the signs of a Mac on macOS', () => {
  vi.stubGlobal('columbina', { platform: 'darwin' });
  mount();
  expect(titles()).toEqual(['Move up (⌥↑)', 'Move down (⌥↓)', 'Move out of the album (⌥←)', 'Move into the album above (⌥→)']);
});

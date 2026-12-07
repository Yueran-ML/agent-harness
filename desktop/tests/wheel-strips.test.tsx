// @vitest-environment jsdom
/**
 * The strips of photos that the wheel scrolls sideways: the strip of the Color page and the filmstrip of the Photo page. A turn
 * down goes right. On macOS a sideways swipe that scrolls right, and a turn of the wheel down with Shift, are told with `deltaX`
 * above zero, and go right as well, as everything that scrolls sideways goes there. Elsewhere a turn told sideways goes the other
 * way, as it did.
 */
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { PhotoStrip } from '../src/studio/color/PhotoStrip';
import { newPhoto, type Media, type Photo } from '../src/studio/engine';
import { Filmstrip } from '../src/studio/photo/Filmstrip';
import { PhotoThumbnails } from '../src/studio/photo/PhotoPicture';
import { likeABrowser } from './mounted';
import { media as film } from './timeline-fixture';

beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.restoreAllMocks(); });

const on = (platform: string) => vi.stubGlobal('columbina', { platform });
const photos: Photo[] = Array.from({ length: 50 }, (_, at) => ({ ...newPhoto(`m${at}`), id: `p${at}` }));
const stills: ReadonlyMap<string, Media> = new Map(photos.map(photo => [photo.media, { ...film, id: photo.media, name: `${photo.id}.jpg` }]));
/** Pictures that are asked for and never come. */
const pictures = () => new PhotoThumbnails({ call: vi.fn(() => new Promise<never>(() => {})) } as Pick<EngineBridge, 'call'>, 100, () => new Promise<string>(() => {}));

const strips = {
  'the strip of photos of the Color page': () => render(<PhotoStrip photos={photos} media={stills} thumbnails={pictures()} chosen={new Set()} current="p0" session={1}
    onPick={() => {}} hint="" />),
  'the filmstrip of the Photo page': () => render(<Filmstrip photos={photos} media={stills} thumbnails={pictures()} chosen={new Set()} current="p0" session={1}
    dragged={photo => [photo]} onPick={() => {}} onOpen={() => {}} />),
};

describe.each(Object.entries(strips))('the wheel over %s', (_, mount) => {
  /** The strip scrolled to 400 pixels from its start, and where a turn of the wheel takes it, with whether the page was kept from it. */
  const scrolled = (init: WheelEventInit) => {
    mount();
    const list = screen.getByRole('listbox');
    list.scrollLeft = 400;
    const passed = fireEvent.wheel(list, init);
    return { left: list.scrollLeft, kept: !passed };
  };

  it('goes right on macOS for a sideways swipe that scrolls right, and for a turn down with Shift, as for a turn down', () => {
    on('darwin');
    expect(scrolled({ deltaX: 40, deltaY: 0 })).toEqual({ left: 440, kept: true });
    cleanup();
    expect(scrolled({ deltaX: 40, deltaY: 0, shiftKey: true })).toEqual({ left: 440, kept: true });
    cleanup();
    expect(scrolled({ deltaX: -40, deltaY: 0 })).toEqual({ left: 360, kept: true });
    cleanup();
    expect(scrolled({ deltaY: 40 })).toEqual({ left: 440, kept: true });
  });

  it('goes the other way on Windows for a turn told sideways, as it did, and right for a turn down', () => {
    on('win32');
    expect(scrolled({ deltaX: 40, deltaY: 0 })).toEqual({ left: 360, kept: true });
    cleanup();
    expect(scrolled({ deltaY: 40, shiftKey: true })).toEqual({ left: 440, kept: true });
  });
});

// @vitest-environment jsdom
/**
 * The Raw tab of the Photo page (plan of phase 6, the Raw tab): how the current version of a photo develops the camera raw that it
 * starts from. Its controls are those of the Camera Raw palette, made of what the source of the file says (`raw.get` of its media);
 * each shows what the version sets, else the file's own value; a slider dragged is one step to undo of `set_photo_raw`; a reset takes
 * a setting away from the version; another version shows its own; a photo that is not camera raw says so and asks nothing. The
 * copy of the project applies `set_photo_raw` as the engine does. None of these has been run yet.
 */
import { act, cleanup, configure, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { applyOp, newLook, newPhoto, type Media, type Photo, type PluginSetting, type Project, type RawGot } from '../src/studio/engine';
import { RawTab } from '../src/studio/photo/RawTab';
import { isCameraRaw, photoPlaces, photoRawOf, photoRawOp, photoSettingOp, pictureOf, RAW_STILL_CODEC } from '../src/studio/photo/raw';
import { en } from '../src/messages/en';
import { media } from './timeline-fixture';
import { likeABrowser } from './mounted';

configure({ testIdAttribute: 'data-test' });

beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); });
const settle = () => act(async () => { for (let turn = 0; turn < 6; turn++) await Promise.resolve(); });

/** The settings of a raw photograph, as the engine says them (those of CinemaDNG and ProRes RAW). */
const specs: PluginSetting[] = [
  { id: 'white_balance', type: 'choice', label: 'White Balance', default: 'as_shot', options: [{ value: 'as_shot', label: 'As Shot' }, { value: 'custom', label: 'Custom' }] },
  { id: 'temperature', type: 'number', label: 'Color Temp', min: 2000, max: 25000, step: 50, unit: 'K', default: 5500, when: { white_balance: ['custom'] } },
  { id: 'tint', type: 'number', label: 'Tint', min: -150, max: 150, step: 1, default: 0, when: { white_balance: ['custom'] } },
  { id: 'exposure', type: 'number', label: 'Exposure', min: -5, max: 5, step: 0.1, unit: 'stops', default: 0 },
  { id: 'highlight_recovery', type: 'toggle', label: 'Highlight Recovery', default: false },
  { id: 'debayer', type: 'choice', label: 'Debayer', default: 'auto', options: [{ value: 'auto', label: 'Auto' }, { value: 'directional', label: 'Directional' }, { value: 'menon', label: 'Menon' }] },
];

const nef: Media = {
  ...media, id: 'm5', name: 'DSC_0001.NEF', path: 'C:/photos/DSC_0001.NEF', read_by: 'camera-raw',
  facts: { duration: { ticks: 1, scale: 25 }, video: { width: 6000, height: 4000, rate: { num: 25, den: 1 }, bits: 14, codec: RAW_STILL_CODEC, rotation: 0, still: true } },
};
const jpeg: Media = {
  ...media, id: 'm6', name: 'lake.jpg', path: 'C:/photos/lake.jpg',
  facts: { duration: { ticks: 1, scale: 25 }, video: { width: 6000, height: 4000, rate: { num: 25, den: 1 }, bits: 8, codec: 'mjpeg', rotation: 0, still: true } },
};

/** A photo of `of` with two versions, the first current; the first sets `raw` where it is given. */
function photoOf(of: string, raw?: Photo['versions'][number]['raw']): Photo {
  const photo = { ...newPhoto(of), id: 'p1' };
  const first = raw === undefined ? newLook('Version 1') : { ...newLook('Version 1'), raw };
  return { ...photo, versions: [first, newLook('Version 2')], version: 0 };
}

function got(): RawGot {
  return {
    media: 'm5', clip: null, raw: true, source: 'camera-raw', state: { id: 'm5', state: 'available', plugin: { id: 'camera-raw', name: 'Camera raw (LibRaw)' } },
    settings: { clip: null, media: null, project: null, in_force: {}, levels: {} },
    said: {
      format: 'camera_raw', frames: 1, specs,
      sizes: [{ tier: 'full', width: 6000, height: 4000 }, { tier: 'half', width: 3000, height: 2000 }],
      camera: { white_balance: 'as_shot', temperature: 5200, tint: 0, exposure: 0, highlight_recovery: false, debayer: 'auto' },
      sidecar: null, metadata: { make: 'Nikon' },
    },
  };
}

/** A bridge that answers `raw.get` and every transaction with the next revision; and what was asked of it. */
function bridgeOf(answer: RawGot) {
  let revision = 1;
  const call = vi.fn(async (method: string, _params?: Record<string, unknown>, _context?: unknown) => {
    if (method === 'raw.get') return { ok: true, result: answer };
    if (method === 'transaction.apply') return { ok: true, result: { revision: ++revision, done: [], next_id: 1 } };
    return { ok: true, result: {} };
  });
  const bridge = { call } as unknown as Pick<EngineBridge, 'call'>;
  const applied = () => call.mock.calls.filter(([method]) => method === 'transaction.apply')
    .map(([, params]) => params as unknown as { ops: unknown[]; gesture?: { id: string; end?: boolean } });
  return { bridge, call, applied };
}

function tab(bridge: Pick<EngineBridge, 'call'>, photo: Photo | null) {
  return render(<RawTab bridge={bridge} session={1} revision={1} photo={photo} media={new Map([['m5', nef], ['m6', jpeg]])} onProblem={() => {}} />);
}

describe('what the Raw tab makes of a photo', () => {
  it('tells camera raw by its codec or by the source that reads it', () => {
    expect(isCameraRaw(nef)).toBe(true);
    expect(isCameraRaw({ ...nef, read_by: undefined })).toBe(true);
    expect(isCameraRaw(jpeg)).toBe(false);
    expect(isCameraRaw(undefined)).toBe(false);
  });

  it('reads the settings of the current version alone, as a clip of its own, and the picture that it starts from', () => {
    const photo = photoOf('m5', { exposure: 1 });
    expect(photoRawOf(photo)).toEqual({ exposure: 1 });
    expect(photoPlaces(photo)).toEqual({ clip: { exposure: 1 }, media: null, project: null });
    expect(photoRawOf({ ...photo, version: 1 })).toBeNull();
    expect(photoRawOf(photoOf('m5', {}))).toBeNull();
    expect(pictureOf(photo)).toBe('m5');
    expect(pictureOf({ ...photo, versions: [{ ...photo.versions[0], media: 'm6' }, photo.versions[1]] })).toBe('m6');
  });

  it('sets the version whole, and settings of nothing are none', () => {
    expect(photoRawOp('p1', { exposure: 1 })).toEqual({ op: 'set_photo_raw', photo: 'p1', raw: { exposure: 1 } });
    expect(photoRawOp('p1', {})).toEqual({ op: 'set_photo_raw', photo: 'p1', raw: null });
    expect(photoSettingOp('p1', { exposure: 1 }, 'tint', 10)).toEqual({ op: 'set_photo_raw', photo: 'p1', raw: { exposure: 1, tint: 10 } });
    expect(photoSettingOp('p1', { exposure: 1 }, 'exposure', undefined)).toEqual({ op: 'set_photo_raw', photo: 'p1', raw: null });
  });

  it('is applied by the copy of the project as the engine applies it: on the current version, written only where something is set', () => {
    const project = { photos: [photoOf('m5')] } as unknown as Project;
    const set = applyOp(project, photoRawOp('p1', { exposure: 1 }));
    expect(set.photos![0].versions[0].raw).toEqual({ exposure: 1 });
    expect(set.photos![0].versions[1]).not.toHaveProperty('raw');
    const none = applyOp(set, photoRawOp('p1', null));
    expect(none.photos![0].versions[0]).not.toHaveProperty('raw');
  });
});

describe('the Raw tab', () => {
  it('shows the controls that the file has, each at the value of the version or else of the file', async () => {
    const { bridge, call } = bridgeOf(got());
    tab(bridge, photoOf('m5', { exposure: 1 }));
    await settle();
    expect(call.mock.calls.find(([method]) => method === 'raw.get')?.[1]).toEqual({ media: 'm5' });
    expect(screen.getByTestId('raw-tab')).toBeTruthy();
    expect((screen.getByTestId('raw-slider-exposure') as HTMLInputElement).value).toBe('1');
    expect((screen.getByTestId('raw-menu-white_balance') as HTMLSelectElement).value).toBe('as_shot');
    // The temperature is the file's, and cannot be moved while the white balance is as shot.
    expect((screen.getByTestId('raw-slider-temperature') as HTMLInputElement).value).toBe('5200');
    expect((screen.getByTestId('raw-slider-temperature') as HTMLInputElement).disabled).toBe(true);
    // Only what the version sets can be taken away; no level is shown, a photo has one place.
    expect(screen.getByTestId('raw-reset-exposure')).toBeTruthy();
    expect(screen.queryByTestId('raw-reset-tint')).toBeNull();
    expect(screen.queryByTestId('raw-level-exposure')).toBeNull();
  });

  it('makes one step to undo of a slider that is dragged', async () => {
    const { bridge, applied } = bridgeOf(got());
    tab(bridge, photoOf('m5'));
    await settle();
    const slider = screen.getByTestId('raw-slider-exposure');
    fireEvent.pointerDown(slider);
    fireEvent.change(slider, { target: { value: '0.5' } });
    fireEvent.change(slider, { target: { value: '1' } });
    fireEvent.pointerUp(slider);
    await settle();
    await settle();
    const sent = applied();
    expect(sent.length).toBeGreaterThan(0);
    expect(new Set(sent.map(each => each.gesture?.id)).size).toBe(1);
    expect(sent.at(-1)!.gesture?.end).toBe(true);
    expect(sent.at(-1)!.ops).toEqual([{ op: 'set_photo_raw', photo: 'p1', raw: { exposure: 1 } }]);
  });

  it('sets a custom white balance with a menu, keeping what else the version sets', async () => {
    const { bridge, applied } = bridgeOf(got());
    tab(bridge, photoOf('m5', { exposure: 1 }));
    await settle();
    fireEvent.change(screen.getByTestId('raw-menu-white_balance'), { target: { value: 'custom' } });
    await settle();
    expect(applied().at(-1)!.ops).toEqual([{ op: 'set_photo_raw', photo: 'p1', raw: { exposure: 1, white_balance: 'custom' } }]);
  });

  it('takes a setting away from the version, so that the file says it again', async () => {
    const { bridge, applied } = bridgeOf(got());
    tab(bridge, photoOf('m5', { exposure: 1, tint: 4 }));
    await settle();
    fireEvent.click(screen.getByTestId('raw-reset-exposure'));
    await settle();
    expect(applied().at(-1)!.ops).toEqual([{ op: 'set_photo_raw', photo: 'p1', raw: { tint: 4 } }]);
  });

  it('takes every setting away with Reset All', async () => {
    const { bridge, applied } = bridgeOf(got());
    tab(bridge, photoOf('m5', { exposure: 1, tint: 4 }));
    await settle();
    fireEvent.click(screen.getByTestId('raw-tab-reset-all'));
    await settle();
    expect(applied().at(-1)!.ops).toEqual([{ op: 'set_photo_raw', photo: 'p1', raw: null }]);
  });

  it('shows the settings of the version that is current', async () => {
    const { bridge } = bridgeOf(got());
    const photo = photoOf('m5', { exposure: 1 });
    const { rerender } = tab(bridge, photo);
    await settle();
    expect((screen.getByTestId('raw-slider-exposure') as HTMLInputElement).value).toBe('1');
    rerender(<RawTab bridge={bridge} session={1} revision={2} photo={{ ...photo, version: 1 }} media={new Map([['m5', nef]])} onProblem={() => {}} />);
    await settle();
    expect((screen.getByTestId('raw-slider-exposure') as HTMLInputElement).value).toBe('0');
    expect((screen.getByTestId('raw-tab-reset-all') as HTMLButtonElement).disabled).toBe(true);
  });

  it('says so of a photo that is not camera raw, and asks nothing of it', async () => {
    const { bridge, call } = bridgeOf(got());
    tab(bridge, photoOf('m6'));
    await settle();
    expect(screen.getByTestId('raw-tab-not-raw').textContent).toBe(en.hint.studio.cameraRaw.photoNotRaw);
    expect(screen.queryByRole('slider')).toBeNull();
    expect(call).not.toHaveBeenCalled();
  });

  it('says what it is waiting for, and that no photo is there', async () => {
    const { bridge } = bridgeOf({ ...got(), said: null });
    tab(bridge, photoOf('m5'));
    await settle();
    expect(screen.getByTestId('raw-tab-unavailable').textContent).toBe(en.hint.studio.cameraRaw.photoUnreadable);
    cleanup();
    tab(bridge, null);
    expect(screen.getByTestId('raw-tab-empty').textContent).toBe(en.hint.studio.photoPage.noPhoto);
  });
});

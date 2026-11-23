// @vitest-environment jsdom
/**
 * The Camera Raw palette of the Color page (plan of phase 6, R7, R15, R16): its controls are made of
 * what the plugin of the clip says it can set; a slider dragged is one step to undo; each value says
 * where it comes from, and a reset takes it away from there so that the place below shows; a clip
 * whose plugin cannot be used shows what the project keeps, which cannot be changed; Use Settings
 * gives the clip's settings to the clips chosen with it, as one transaction. None of these has been
 * run yet.
 */
import { act, cleanup, configure, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { Clip, Media, PluginSetting, RawGot, RawMediaState } from '../src/studio/engine';
import { CameraRawPalette } from '../src/studio/color/CameraRawPalette';
import { below, fromOf, placesOf, rawControls, resetOp, setOp, settableNow, settingsForClips, valueOf } from '../src/studio/color/cameraRaw';
import { RawStatusContext, type RawStanding } from '../src/studio/media/rawStatus';
import { clip, media, timeline } from './timeline-fixture';
import { likeABrowser } from './mounted';

// The studio marks what its tests find with `data-test`, as the other tests read it.
configure({ testIdAttribute: 'data-test' });

beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); });
const settle = () => act(async () => { for (let turn = 0; turn < 6; turn++) await Promise.resolve(); });

const plugin = { id: 'blackmagic-raw', name: 'Blackmagic RAW' };
const available: RawMediaState = { id: 'm1', state: 'available', plugin };
const needs: RawMediaState = {
  id: 'm1', state: 'needs_plugin', plugin, format: 'Blackmagic RAW',
  message: 'it is Blackmagic RAW, which the plugin Blackmagic RAW (blackmagic-raw) reads, and that plugin is not installed',
};
const standing = (...states: RawMediaState[]): RawStanding => ({ states: new Map(states.map(each => [each.id, each])), refresh: () => {} });

const specs: PluginSetting[] = [
  { id: 'exposure', type: 'number', label: 'Exposure', min: -5, max: 5, step: 0.1, unit: 'stops', group: 'Clip' },
  { id: 'iso', type: 'integer', label: 'ISO', min: 100, max: 3200, group: 'Clip' },
  { id: 'highlight_recovery', type: 'toggle', label: 'Highlight Recovery', group: 'Clip' },
  { id: 'gamma', type: 'choice', label: 'Gamma', group: 'Clip', options: [{ value: 'film', label: 'Blackmagic Design Film' }, { value: 'video', label: 'Video' }] },
  { id: 'contrast', type: 'number', label: 'Contrast', min: 0, max: 2, group: 'Custom Gamma', when: { gamma: ['film', 'custom'] } },
  // Of another format, of a later protocol, and a number without a range: no control.
  { id: 'hdrx', type: 'number', label: 'HDRx', min: 0, max: 1, formats: ['r3d'] },
  { id: 'curve', type: 'curve', label: 'Curve' },
  { id: 'loose', type: 'number', label: 'Loose' },
];

const braw: Media = { ...media, path: 'C:/media/A001_C003.braw', raw: { iso: 800 } };

function got(fields: Partial<RawGot> = {}): RawGot {
  return {
    media: 'm1', clip: 'c1', raw: true, source: 'blackmagic-raw', state: available,
    settings: { clip: null, media: { iso: 800 }, project: { exposure: 0.5 }, in_force: { iso: 800, exposure: 0.5 }, levels: { iso: 'media', exposure: 'project' } },
    said: {
      format: 'braw', frames: 1200, specs,
      sizes: [{ tier: 'full', width: 6144, height: 3456 }, { tier: 'half', width: 3072, height: 1728 }],
      camera: { iso: 400, gamma: 'film' }, sidecar: null, metadata: { camera_type: 'URSA' },
    },
    ...fields,
  };
}

/** A bridge that answers `raw.get` with `answer` and every transaction with the next revision; and what was asked of it. */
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

function palette(bridge: Pick<EngineBridge, 'call'>, states: RawStanding, current: Clip = clip('c1'), chosen: Clip[] = []) {
  return render(<RawStatusContext.Provider value={states}>
    <CameraRawPalette bridge={bridge} session={1} revision={1} timeline={timeline([current, ...chosen])} clip={current} chosen={chosen}
      media={new Map([['m1', braw]])} onFailure={() => {}} />
  </RawStatusContext.Provider>);
}

describe('the controls of camera raw', () => {
  it('are made of the settings that the plugin describes, each as its type says', () => {
    const controls = rawControls(specs, 'braw');
    expect(controls.map(control => [control.spec.id, control.kind])).toEqual([
      ['exposure', 'slider'], ['iso', 'slider'], ['highlight_recovery', 'check'], ['gamma', 'menu'], ['contrast', 'slider'],
    ]);
    const [exposure, iso] = controls;
    expect(exposure).toMatchObject({ min: -5, max: 5, step: 0.1 });
    // An integer without a step goes by ones; a number without one by a hundredth of its range.
    expect(iso).toMatchObject({ min: 100, max: 3200, step: 1 });
    expect(controls[4]).toMatchObject({ step: 0.02 });
    expect(controls[3]).toMatchObject({ options: [{ value: 'film', label: 'Blackmagic Design Film' }, { value: 'video', label: 'Video' }] });
  });

  it('take their values from the clip, its media and the project in that order, and else from the file', () => {
    const places = placesOf(clip('c1', 0, 100, { raw: { exposure: 1 } }), braw, { exposure: 0.5, iso: 200 });
    const said = got().said;
    expect(fromOf(places, 'exposure')).toBe('clip');
    expect(fromOf(places, 'iso')).toBe('media');
    expect(fromOf(places, 'gamma')).toBe('file');
    expect(valueOf(places, said, specs[0])).toBe(1);
    expect(valueOf(places, said, specs[1])).toBe(800);
    // The file's: what the camera wrote, where no sidecar says.
    expect(valueOf(places, said, specs[3])).toBe('film');
    // What is below each place.
    expect(below(places, 'clip', 'exposure')).toBe('project');
    expect(below(places, 'media', 'iso')).toBe('project');
    expect(below(places, 'project', 'iso')).toBe('file');
  });

  it('can be set only while the settings that they depend on allow it', () => {
    const said = got().said;
    expect(settableNow(specs[4], placesOf(clip('c1'), braw, null), said)).toBe(true);
    expect(settableNow(specs[4], placesOf(clip('c1', 0, 100, { raw: { gamma: 'video' } }), braw, null), said)).toBe(false);
  });

  it('set the place chosen whole, and a reset takes a setting away from where it is set', () => {
    const subject = { timeline: 't1', clip: 'c1', media: 'm1', source: 'blackmagic-raw' };
    const places = placesOf(clip('c1', 0, 100, { raw: { exposure: 1 } }), braw, { exposure: 0.5 });
    expect(setOp(subject, places, 'clip', 'iso', 1600)).toEqual({ op: 'set_clip_raw', timeline: 't1', clip: 'c1', raw: { exposure: 1, iso: 1600 } });
    expect(setOp(subject, places, 'media', 'iso', 1600)).toEqual({ op: 'set_media_raw', id: 'm1', raw: { iso: 1600 } });
    expect(setOp(subject, places, 'project', 'iso', 1600)).toEqual({ op: 'set_raw_default', source: 'blackmagic-raw', raw: { exposure: 0.5, iso: 1600 } });
    // Taking the last setting away from a place leaves it none.
    expect(resetOp(subject, places, 'clip', 'exposure')).toEqual({ op: 'set_clip_raw', timeline: 't1', clip: 'c1', raw: null });
    expect(resetOp(subject, places, 'file', 'gamma')).toBeNull();
    expect(settingsForClips('t1', { iso: 800 }, [clip('c2'), clip('c3')])).toEqual([
      { op: 'set_clip_raw', timeline: 't1', clip: 'c2', raw: { iso: 800 } },
      { op: 'set_clip_raw', timeline: 't1', clip: 'c3', raw: { iso: 800 } },
    ]);
  });
});

describe('the Camera Raw palette', () => {
  it('builds its controls from what the plugin says of the clip', async () => {
    const { bridge, call } = bridgeOf(got());
    palette(bridge, standing(available));
    await settle();
    expect(call).toHaveBeenCalledWith('raw.get', { clip: 'c1' }, { expectedSession: 1 });
    expect(screen.getByTestId('raw-slider-exposure')).toBeTruthy();
    expect(screen.getByTestId('raw-slider-iso')).toBeTruthy();
    expect(screen.getByTestId('raw-check-highlight_recovery')).toBeTruthy();
    expect(screen.getByTestId('raw-menu-gamma')).toBeTruthy();
    expect(screen.queryByTestId('raw-field-hdrx')).toBeNull();
    expect(screen.queryByTestId('raw-field-curve')).toBeNull();
    // The tiers that the plugin develops the clip at.
    expect(screen.getByTestId('raw-decode').textContent).toContain('6144×3456');
  });

  it('makes one step to undo of a slider that is dragged', async () => {
    const { bridge, applied } = bridgeOf(got());
    palette(bridge, standing(available));
    await settle();
    const slider = screen.getByTestId('raw-slider-exposure');
    fireEvent.pointerDown(slider);
    fireEvent.change(slider, { target: { value: '1' } });
    fireEvent.change(slider, { target: { value: '1.5' } });
    fireEvent.change(slider, { target: { value: '2' } });
    fireEvent.pointerUp(slider);
    await settle();
    await settle();
    const sent = applied();
    expect(sent.length).toBeGreaterThan(0);
    // One gesture: every transaction of it under one id, the last ending it with the last value.
    expect(new Set(sent.map(each => each.gesture?.id)).size).toBe(1);
    expect(sent[0].gesture?.id).toBeTruthy();
    expect(sent.at(-1)!.gesture?.end).toBe(true);
    expect(sent.at(-1)!.ops).toEqual([{ op: 'set_clip_raw', timeline: 't1', clip: 'c1', raw: { exposure: 2 } }]);
  });

  it('shows where each value comes from, and a reset goes to the place below', async () => {
    const { bridge, applied } = bridgeOf(got());
    palette(bridge, standing(available), clip('c1', 0, 100, { raw: { exposure: 1 } }));
    await settle();
    expect(screen.getByTestId('raw-level-exposure').getAttribute('data-level')).toBe('clip');
    expect(screen.getByTestId('raw-level-iso').getAttribute('data-level')).toBe('media');
    expect(screen.getByTestId('raw-level-gamma').getAttribute('data-level')).toBe('file');
    // Nothing to take away of a value of the file.
    expect(screen.queryByTestId('raw-reset-gamma')).toBeNull();

    fireEvent.click(screen.getByTestId('raw-reset-exposure'));
    await settle();
    expect(applied().at(-1)!.ops).toEqual([{ op: 'set_clip_raw', timeline: 't1', clip: 'c1', raw: null }]);
  });

  it('sets a value for all the clips of the media where that is chosen', async () => {
    const { bridge, applied } = bridgeOf(got());
    palette(bridge, standing(available));
    await settle();
    fireEvent.click(screen.getByTestId('raw-target-media'));
    fireEvent.click(screen.getByTestId('raw-check-highlight_recovery'));
    await settle();
    expect(applied().at(-1)!.ops).toEqual([{ op: 'set_media_raw', id: 'm1', raw: { iso: 800, highlight_recovery: true } }]);
  });

  it('sets a value as the default of the project for the source where that is chosen', async () => {
    const { bridge, applied } = bridgeOf(got());
    palette(bridge, standing(available));
    await settle();
    fireEvent.click(screen.getByTestId('raw-target-project'));
    fireEvent.change(screen.getByTestId('raw-menu-gamma'), { target: { value: 'video' } });
    await settle();
    expect(applied().at(-1)!.ops).toEqual([{ op: 'set_raw_default', source: 'blackmagic-raw', raw: { exposure: 0.5, gamma: 'video' } }]);
  });

  it('shows what the project keeps, which cannot be changed, of a clip whose plugin cannot be used', async () => {
    const { bridge, applied } = bridgeOf(got({ state: needs, said: null }));
    palette(bridge, standing(needs), clip('c1', 0, 100, { raw: { exposure: 1 } }));
    await settle();
    expect(screen.getByTestId('raw-unavailable')).toBeTruthy();
    expect(screen.getByTestId('raw-why').textContent).toContain('not installed');
    expect(screen.getByTestId('raw-stored-exposure').textContent).toContain('1');
    expect(screen.getByTestId('raw-stored-iso').textContent).toContain('800');
    expect(screen.queryByRole('slider')).toBeNull();
    expect(document.querySelectorAll('input, select').length).toBe(0);
    expect(applied()).toEqual([]);
  });

  it('says so of a clip that is not camera raw, and asks nothing of it', async () => {
    const { bridge, call } = bridgeOf(got());
    palette(bridge, standing());
    await settle();
    expect(screen.getByTestId('raw-not-raw')).toBeTruthy();
    expect(call).not.toHaveBeenCalled();
  });

  it('gives the settings of the clip to the clips chosen with it that the same plugin reads, as one transaction', async () => {
    const { bridge, applied } = bridgeOf(got());
    const other = clip('c2', 100);
    const elsewhere = clip('c3', 200, 100, { source: { kind: 'media', media: 'm9', in: { ticks: 0, scale: 25 } } });
    palette(bridge, standing(available), clip('c1', 0, 100, { raw: { exposure: 1 } }), [other, elsewhere]);
    await settle();
    fireEvent.click(screen.getByTestId('raw-use-settings'));
    await settle();
    const sent = applied();
    expect(sent).toHaveLength(1);
    expect(sent[0].ops).toEqual([{ op: 'set_clip_raw', timeline: 't1', clip: 'c2', raw: { exposure: 1, iso: 800 } }]);
  });
});

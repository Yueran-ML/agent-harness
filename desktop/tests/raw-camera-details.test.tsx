// @vitest-environment jsdom
/**
 * What the camera wrote of a medium of camera raw is shown in the details of the media pool (plan of
 * phase 6, R18), read-only, as its plugin says it; nothing of a medium whose plugin cannot be used.
 * None of these has been run yet.
 */
import { act, cleanup, configure, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { Media, RawGot, RawMediaState } from '../src/studio/engine';
import { RawCamera } from '../src/studio/media/RawCamera';
import { RawStatusContext } from '../src/studio/media/rawStatus';
import { media } from './timeline-fixture';
import { likeABrowser } from './mounted';

// The studio marks what its tests find with `data-test`, as the other tests read it.
configure({ testIdAttribute: 'data-test' });

beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); });
const settle = () => act(async () => { await Promise.resolve(); await Promise.resolve(); });

const plugin = { id: 'blackmagic-raw', name: 'Blackmagic RAW' };
const braw: Media = { ...media, id: 'm4', name: 'A001_C003.braw', path: 'C:/media/A001_C003.braw' };
const answer: RawGot = {
  media: 'm4', clip: null, raw: true, source: 'blackmagic-raw', state: { id: 'm4', state: 'available', plugin },
  settings: { clip: null, media: null, project: null, in_force: {}, levels: {} },
  said: {
    format: 'braw', frames: 1200, sizes: [{ tier: 'full', width: 6144, height: 3456 }],
    specs: [{ id: 'gamma', type: 'choice', label: 'Gamma', options: [{ value: 'film', label: 'Blackmagic Design Film' }] }],
    camera: { gamma: 'film', iso: 800 }, sidecar: null, metadata: { camera_type: 'Blackmagic Pocket Cinema Camera 6K' },
  },
};

function shown(state: RawMediaState, got: RawGot = answer) {
  const call = vi.fn(async (_method: string, _params?: Record<string, unknown>, _context?: unknown) => ({ ok: true, result: got }));
  const bridge = { call } as unknown as Pick<EngineBridge, 'call'>;
  render(<RawStatusContext.Provider value={{ states: new Map([[state.id, state]]), refresh: () => {} }}>
    <RawCamera media={braw} bridge={bridge} session={1} />
  </RawStatusContext.Provider>);
  return call;
}

describe('the camera metadata of a medium of camera raw', () => {
  it('is shown as its plugin says it, the settings by their names and choices by their labels', async () => {
    const call = shown({ id: 'm4', state: 'available', plugin });
    await settle();
    expect(call).toHaveBeenCalledWith('raw.get', { media: 'm4' }, { expectedSession: 1 });
    expect(screen.getByTestId('raw-camera-gamma').textContent).toBe('GammaBlackmagic Design Film');
    expect(screen.getByTestId('raw-camera-iso').textContent).toBe('iso800');
    expect(screen.getByTestId('raw-metadata-camera_type').textContent).toContain('Pocket Cinema Camera 6K');
    // Read-only: nothing to change it with.
    expect(document.querySelectorAll('input, select, button').length).toBe(0);
  });

  it('of a sequence of CinemaDNG tells the frames missing from it and the WAV that is its sound, in words', async () => {
    const said = {
      ...answer.said!, format: 'cinemadng',
      metadata: { decoder: 'LibRaw 0.22.3', missing_count: '3', missing_frames: '3, 7-8', sound_file: 'A001_C002.wav' },
    };
    shown({ id: 'm4', state: 'available', plugin }, { ...answer, source: 'cinema-dng', said });
    await settle();
    expect(screen.getByTestId('raw-missing-frames').textContent).toBe('Missing frames3 (3, 7-8)');
    expect(screen.getByTestId('raw-sound-file').textContent).toBe('Sound fileA001_C002.wav');
    // Told in words, and not again by the engine's own names.
    expect(screen.queryByTestId('raw-metadata-missing_count')).toBeNull();
    expect(screen.queryByTestId('raw-metadata-missing_frames')).toBeNull();
    expect(screen.queryByTestId('raw-metadata-sound_file')).toBeNull();
    expect(screen.getByTestId('raw-metadata-decoder').textContent).toContain('LibRaw');
  });

  it('is not shown, nor asked for, of a medium whose plugin cannot be used', async () => {
    const call = shown({ id: 'm4', state: 'needs_plugin', plugin, message: 'that plugin is not installed' });
    await settle();
    expect(call).not.toHaveBeenCalled();
    expect(screen.queryByTestId('raw-camera')).toBeNull();
  });
});

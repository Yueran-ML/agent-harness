// @vitest-environment jsdom
/**
 * The Camera Raw panel of the Project Settings (plan of phase 6, R7): it lists the plugins that the
 * engine found, Rescan reads their folder again and asks again which media can be read, the defaults
 * of the project for a source are made of the settings that its plugin describes and are sent with
 * Save, and the switch of the sidecars is a preference of this computer sent to the engine. None of
 * these has been run yet.
 */
import { act, cleanup, configure, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { PluginListed, PluginsListed, Project } from '../src/studio/engine';
import { RawStatusContext } from '../src/studio/media/rawStatus';
import { ProjectSettings } from '../src/studio/settings/ProjectSettings';
import { likeABrowser } from './mounted';

// The studio marks what its tests find with `data-test`, as the other tests read it.
configure({ testIdAttribute: 'data-test' });

beforeEach(() => { likeABrowser(); localStorage.clear(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); });
const settle = () => act(async () => { for (let turn = 0; turn < 6; turn++) await Promise.resolve(); });

const running: PluginListed = {
  id: 'blackmagic-raw', name: 'Blackmagic RAW', version: '1.0.0', vendor: 'Blackmagic Design', directory: 'C:/plugins/blackmagic-raw',
  formats: [{ id: 'braw', name: 'Blackmagic RAW', extensions: ['braw'] }], state: 'running', pids: [4312],
  said: {
    protocol: { major: 1, minor: 0 }, plugin: { id: 'blackmagic-raw', name: 'Blackmagic RAW', version: '1.0.0' },
    formats: [{ id: 'braw', name: 'Blackmagic RAW', extensions: ['braw'] }], requests: ['hello'], tiers: ['full'], pixel_formats: ['rgba16'],
    gpu: { decodes: false }, concurrency: { requests: 1, processes: 1 }, targets: [],
    settings: [{ id: 'highlight_recovery', type: 'toggle', label: 'Highlight Recovery', default: false }],
  },
};
const broken: PluginListed = {
  id: 'acme-raw', name: 'Acme RAW', version: '0.1', directory: 'C:/plugins/acme-raw', formats: [], state: 'unusable', pids: [],
  problem: 'its manifest is of format 2, and this engine reads format 1',
};
const listing = (plugins: PluginListed[], builtin?: PluginsListed['builtin']): PluginsListed => ({
  folder: 'C:/plugins', protocol: 1, plugins, known: [], ...(builtin === undefined ? {} : { builtin }),
});
const project: Project = { schema: 6, next_id: 10, bins: [], groups: [], media: [], timelines: [] };

function settingsWith(plugins: PluginListed[], builtin?: PluginsListed['builtin']) {
  const call = vi.fn(async (method: string, _params?: Record<string, unknown>) => {
    if (method === 'plugins.list') return { ok: true, result: listing(plugins, builtin) };
    if (method === 'luts.list') return { ok: true, result: { roots: [], luts: [], truncated: false } };
    if (method === 'transaction.apply') return { ok: true, result: { revision: 2, done: [], next_id: 10 } };
    return { ok: true, result: {} };
  });
  const bridge = { call, onEvent: () => () => {} } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;
  const refresh = vi.fn();
  const onClose = vi.fn();
  render(<RawStatusContext.Provider value={{ states: new Map(), refresh }}>
    <ProjectSettings bridge={bridge} project={project} onClose={onClose} />
  </RawStatusContext.Provider>);
  return { call, refresh, onClose };
}

describe('the Camera Raw panel of the Project Settings', () => {
  it('lists the plugins with their versions, states and problems, and Rescan asks again which media can be read', async () => {
    const { call, refresh } = settingsWith([running, broken]);
    fireEvent.click(screen.getByTestId('settings-panel-raw'));
    await settle();
    expect(call).toHaveBeenCalledWith('plugins.list', {});
    const row = screen.getByTestId('plugin-blackmagic-raw').textContent ?? '';
    expect(row).toContain('Blackmagic RAW');
    expect(row).toContain('1.0.0');
    expect(row).toContain('Running');
    expect(screen.getByTestId('plugin-acme-raw').textContent).toContain('its manifest is of format 2');
    expect(refresh).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId('plugins-rescan'));
    await settle();
    expect(call).toHaveBeenCalledWith('plugins.list', { rescan: true });
    expect(refresh).toHaveBeenCalledTimes(1);
  });

  it('says so where no plugin is installed', async () => {
    settingsWith([]);
    fireEvent.click(screen.getByTestId('settings-panel-raw'));
    await settle();
    expect(screen.getByTestId('plugins-none')).toBeTruthy();
  });

  it('sends the defaults of a source with Save, as one transaction, and the switch of the sidecars to the engine', async () => {
    const { call, onClose } = settingsWith([running]);
    fireEvent.click(screen.getByTestId('settings-panel-raw'));
    await settle();
    fireEvent.click(screen.getByTestId('raw-check-highlight_recovery'));
    fireEvent.click(screen.getByTestId('raw-sidecars'));
    // Nothing is sent before Save.
    expect(call.mock.calls.filter(([method]) => method === 'transaction.apply' || method === 'raw.configure')).toEqual([]);

    fireEvent.click(screen.getByTestId('settings-save'));
    await settle();
    expect(call).toHaveBeenCalledWith('transaction.apply', {
      ops: [{ op: 'set_raw_default', source: 'blackmagic-raw', raw: { highlight_recovery: true } }],
    });
    expect(call).toHaveBeenCalledWith('raw.configure', { sidecars: false });
    expect(localStorage.getItem('columbina-studio-raw-sidecars')).toBe('false');
    expect(onClose).toHaveBeenCalled();
  });

  it('sends the switch of ProRes RAW to the engine with Save, keeps it on this computer, and asks again which media can be read', async () => {
    const { call, refresh } = settingsWith([]);
    fireEvent.click(screen.getByTestId('settings-panel-raw'));
    await settle();
    const proRes = screen.getByTestId('raw-prores') as HTMLInputElement;
    expect(proRes.checked).toBe(true);
    fireEvent.click(proRes);
    expect(call.mock.calls.filter(([method, params]) => method === 'raw.configure' && params?.prores_raw === false)).toEqual([]);

    fireEvent.click(screen.getByTestId('settings-save'));
    await settle();
    expect(call).toHaveBeenCalledWith('raw.configure', { prores_raw: false });
    expect(localStorage.getItem('columbina-studio-raw-prores')).toBe('false');
    expect(refresh).toHaveBeenCalledTimes(1);
  });

  it('makes the defaults of ProRes RAW, which the engine reads itself, of the settings that it lists beside the plugins', async () => {
    const { call } = settingsWith([], [{
      id: 'prores-raw', name: 'ProRes RAW (FFmpeg decoder)', format: 'ProRes RAW', problem: null,
      settings: [{ id: 'highlight_recovery', type: 'toggle', label: 'Highlight Recovery', default: false }],
    }]);
    fireEvent.click(screen.getByTestId('settings-panel-raw'));
    await settle();
    expect(screen.getByTestId('raw-defaults-prores-raw').textContent).toContain('ProRes RAW (FFmpeg decoder)');
    fireEvent.click(screen.getByTestId('raw-check-highlight_recovery'));
    fireEvent.click(screen.getByTestId('settings-save'));
    await settle();
    expect(call).toHaveBeenCalledWith('transaction.apply', {
      ops: [{ op: 'set_raw_default', source: 'prores-raw', raw: { highlight_recovery: true } }],
    });
  });
});

// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { Studio } from '../src/studio/Studio';
import { defaultEq } from '../src/studio/audio/processorModel';
import { applyOp, ProjectCopy, type EngineEvent, type Equalizer, type Op, type Project } from '../src/studio/engine';
import { likeABrowser } from './mounted';
import { clip, media, timeline } from './timeline-fixture';

const settle = () => act(async () => { for (let i = 0; i < 12; i++) await Promise.resolve(); });
const one = (name: string) => document.querySelector<HTMLButtonElement>(`[data-test="${name}"]`)!;
beforeEach(() => {
  likeABrowser(); vi.useFakeTimers(); vi.stubGlobal('PointerEvent', MouseEvent);
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(956);
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function(this: HTMLElement) {
    const row = this.closest('.timeline-track');
    const index = [...document.querySelectorAll('.timeline-track')].indexOf(row!);
    const top = index < 0 ? 0 : 30 + index * 128;
    const left = this.hasAttribute('data-clip') ? 156 : 0;
    const width = this.hasAttribute('data-clip') ? 400 : 956;
    return { x: left, y: top, left, top, width, height: 128, bottom: top + 128, right: left + width, toJSON() {} };
  });
});
afterEach(() => { cleanup(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

it('restores only an actual match made through Fairlight and leaves matching manual EQ unchanged after reopening', async () => {
  const manual: Equalizer = { ...defaultEq(true), on: true,
    bands: defaultEq(true).bands.map((band, index) => ({ ...band, on: true,
      kind: (['low_shelf', 'bell', 'bell', 'high_shelf'] as const)[index], gain_db: index + 1 })) };
  let project: Project = { schema: 6, next_id: 20, groups: [], media: [media], bins: [], timelines: [{
    ...timeline(), tracks: ['a1', 'a2'].map((id, index) => ({
      id, name: `Audio ${index + 1}`, kind: 'audio' as const, enabled: true, locked: false, format: 'stereo' as const,
      clips: [clip(`c${index + 1}`, 0, 100, { gain_db: -6, eq: structuredClone(manual) })], transitions: [],
    })),
  }] };
  let session = 0; let revision = 0;
  const listeners = new Set<(event: EngineEvent) => void>();
  const changed = (ops: Op[]) => {
    project = ops.reduce(applyOp, project); revision++;
    const result = { revision, next_id: 20, names: {}, done: ops, by: 'desktop', made_by: 'desktop' };
    for (const listener of listeners) listener({ kind: 'notification', session, method: 'project.changed', params: result });
    return { ok: true, result };
  };
  const state = { monitor: 'timeline', timeline: 't1', frame: 0, shown: 0, last: 99, speed: 1,
    playing: false, proxies: true, exact: true, sound: 'off', source: null, late: 0 };
  const call = vi.fn(async (method: string, params?: Record<string, unknown>) => {
    if (method === 'project.get') return { ok: true, result: { project, revision, next_id: 20 } };
    if (method === 'transport.state' || method === 'transport.load') return { ok: true, result: state };
    if (method === 'video.jobs') return { ok: true, result: { jobs: [] } };
    if (method === 'ai.models') return { ok: true, result: { models: [] } };
    if (method === 'sound.dialogue_profile') return { ok: true, result: { profile: {
      loudness: -23, spectrum: [-40, -41], rt60: 0.4, model: 'dsp/1',
    } } };
    if (method === 'sound.match_dialogue') return changed([{ op: 'set_clip', timeline: 't1', id: 'c2', gain_db: 4.5,
      eq: { ...manual, bands: manual.bands.map(band => ({ ...band, gain_db: 2 })) } }]);
    if (method === 'transaction.apply') return changed(params!.ops as Op[]);
    return { ok: true, result: {} };
  });
  const bridge = {
    call, open: vi.fn(async () => {
      session++;
      const opened = { session, project: 'F:/film', owned: true, pid: 1, revision };
      for (const listener of listeners) listener({ kind: 'opened', ...opened });
      return opened;
    }),
    onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    viewRect: vi.fn(async () => {}), viewShow: vi.fn(async () => {}), close: vi.fn(async () => {}),
  } as unknown as EngineBridge;
  const mount = async () => {
    const copy = new ProjectCopy(bridge);
    const view = render(<Studio cwd="F:/film" engine={{ bridge, copy, native: false }} language="en" onClose={() => {}} />);
    await settle(); fireEvent.click(screen.getByRole('tab', { name: 'Fairlight' })); await settle();
    for (const [index, id] of ['c1', 'c2'].entries()) {
      const element = document.querySelector<HTMLElement>(`.fairlight-timeline [data-clip="${id}"]`)!;
      const pointer = { button: 0, clientX: 300, clientY: 80 + index * 128, pointerId: 1, ctrlKey: index > 0 };
      fireEvent.pointerDown(element, pointer); fireEvent.pointerUp(element, pointer);
    }
    fireEvent.click(one('fairlight-ai-tools'));
    fireEvent.click(within(screen.getByRole('menu', { name: 'AI Tools' })).getByRole('menuitem', { name: 'Dialogue Matcher' }));
    await settle();
    return () => { view.unmount(); copy.dispose(); };
  };
  const unmount = await mount();
  expect(one('dialogue-matcher-remove').disabled).toBe(true);
  fireEvent.click(one('dialogue-matcher-remove')); await settle();
  expect(call.mock.calls.filter(([method]) => method === 'transaction.apply')).toEqual([]);
  const target = () => {
    const track = project.timelines[0].tracks[1]; if (track.kind === 'subtitle') throw Error();
    return track.clips[0];
  };
  expect(target()).toMatchObject({ gain_db: -6, eq: manual });

  fireEvent.click(one('dialogue-matcher-capture')); await settle();
  fireEvent.click(one('dialogue-matcher-apply')); await settle();
  expect(call.mock.calls.find(([method]) => method === 'sound.match_dialogue')?.[1]).toMatchObject({ clips: ['c2'] });
  expect(target().gain_db).toBe(4.5);
  expect(one('dialogue-matcher-remove').disabled).toBe(false);
  fireEvent.click(one('dialogue-matcher-remove')); await settle();
  expect(target()).toMatchObject({ gain_db: -6, eq: manual });
  expect(one('dialogue-matcher-remove').disabled).toBe(true);

  fireEvent.click(one('dialogue-matcher-apply')); await settle();
  const beforeReopen = structuredClone(target());
  unmount();
  const close = await mount();
  expect(session).toBe(2);
  expect(one('dialogue-matcher-remove').disabled).toBe(true);
  const transactions = call.mock.calls.filter(([method]) => method === 'transaction.apply').length;
  fireEvent.click(one('dialogue-matcher-remove')); await settle();
  expect(target()).toEqual(beforeReopen);
  expect(call.mock.calls.filter(([method]) => method === 'transaction.apply')).toHaveLength(transactions);
  close();
});

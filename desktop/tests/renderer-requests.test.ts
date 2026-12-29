// @vitest-environment jsdom
import { expect, it, vi } from 'vitest';
import { applyWith } from '../src/studio/ai/context';
import { GradedThumbnails } from '../src/studio/color/gradedThumbnails';
import { Thumbnails } from '../src/studio/media/Thumbnails';
import { MetadataReader } from '../src/studio/photo/metadata';
import { Deliver } from '../src/studio/deliver/store';
import type { EngineEvent } from '../src/studio/engine';
import { expectRendererRequest } from './rendererRequests';

// session.rs deserializes this same file using the production request types.
it('sends the thumbnail, edit, metadata and delivery parameters accepted by the engine', async () => {
  const sent: { method: string; params?: Record<string, unknown> }[] = [];
  const bridge = { call: vi.fn(async (method: string, params?: Record<string, unknown>) => {
    sent.push({ method, params });
    return { ok: true as const, result: { png: '', revision: 4, done: [] } };
  }) };
  await new Thumbnails(bridge).at('m1', 42);
  await new GradedThumbnails(bridge).picture('t1', 'c2', 42, 'v1');
  const problem = vi.fn();
  expect(await applyWith(bridge, 1, 3, [{ op: 'set_media_ai', id: 'm1', transcript: null }], problem)).toBe(true);
  expect(problem).not.toHaveBeenCalled();
  await new MetadataReader(bridge).of('m1');
  let deliverEvent!: (event: EngineEvent) => void;
  const deliver = new Deliver({ ...bridge, onEvent(listener) { deliverEvent = listener; return () => {}; } });
  await deliver.refresh(1);
  const changed = (serial: number, running: boolean) => deliverEvent({
    kind: 'notification', session: 1, method: 'render.queue.changed',
    params: { serial, running, jobs: [{ id: 'job-2', status: 'queued' }] },
  } as EngineEvent);
  changed(1, true);
  deliver.follow(['job-2']);
  changed(2, false);
  expect(sent.map(request => request.method)).toEqual([
    'media.thumbnail', 'timeline.thumbnail', 'transaction.apply', 'media.metadata',
    'render.queue.list', 'render.presets.list', 'render.queue.start',
  ]);
  for (const { method, params } of sent) expectRendererRequest(method, params);
});

// @vitest-environment jsdom
/**
 * The jobs on photos (spec of 2026-11-27 §11 and §17.3): the words of their kinds, stages, outcomes and reasons
 * (`photo/jobs/reasons.ts`), the jobs that the page follows (`useJobs`) on a bridge of the test's, and the bar beneath the viewer
 * (`JobBar`): how far a job has come, its Cancel, how it ended, and a job that a tool started, from the state of the tool that names
 * it to its end.
 *
 * Every number checked is worked out exactly; none is a guessed bound.
 */
import { act, cleanup, fireEvent, render, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { photoToolsLabelsEn } from '../src/messages/photoTools';
import { zhCN } from '../src/messages/zh-CN';
import type { EngineBridge } from '../src/bridge';
import type { EngineEvent, PhotoLayer } from '../src/studio/engine';
import type { PhotoJobFinished } from '../src/studio/photoEngine';
import { JobBar } from '../src/studio/photo/jobs/JobBar';
import {
  jobKindLabel, jobStageLabel, OTHER_REASON, outcomeLabel, REASON_HINTS, reasonHint, type JobHint,
} from '../src/studio/photo/jobs/reasons';
import { MOST_ENDED, useJobs, type PhotoJob } from '../src/studio/photo/jobs/useJobs';
import { usePhotoTool } from '../src/studio/photo/tools/usePhotoTool';

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });

const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string, within: ParentNode = document) => {
  const found = [...within.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};

/** A bridge of the test's: it numbers the jobs asked for, binds a tool with the next number, and tells what the test tells. */
function fakeBridge() {
  const listeners = new Set<(event: EngineEvent) => void>();
  let jobs = 0;
  let bound = 0;
  const call = vi.fn(async (method: string, params?: Record<string, unknown>) => {
    if (method === 'photo.job') return { ok: true as const, result: { job: `pj${++jobs}` } };
    if (method === 'photo.tool') {
      const tool = params?.tool as { kind: string } | null;
      return { ok: true as const, result: tool === null ? { binding: null, kind: null } : { binding: ++bound, kind: tool.kind } };
    }
    return { ok: true as const, result: {} };
  });
  const bridge = { call, onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; } };
  const tell = (event: EngineEvent) => act(() => { for (const listener of [...listeners]) listener(event); });
  return { bridge, call, tell };
}
const calls = (call: ReturnType<typeof fakeBridge>['call'], method: string) => call.mock.calls.filter(([each]) => each === method).map(([, params]) => params);
const told = (method: string, params: Record<string, unknown>, session = 1): EngineEvent => ({ kind: 'notification', session, method, params });
const progress = (job: string, stage: string, share: number, kind = 'subject', session = 1) =>
  told('photo.job.progress', { job, photo: 'p1', kind, stage, share }, session);
const finished = (job: string, outcome: string, more: Record<string, unknown> = {}) =>
  told('photo.job.finished', { job, photo: 'p1', kind: 'subject', outcome, ...more });

describe('the words of the jobs', () => {
  it('name every kind, stage and outcome, and say every reason of §17.3 with its own sentence, in every language', () => {
    const kinds = ['merge', 'flatten', 'fill', 'subject', 'people', 'object', 'sky', 'remove', 'upscale', 'analyze', 'beauty', 'skin', 'blemishes', 'upright'];
    expect(kinds.map(jobKindLabel)).toEqual([
      'Merge down', 'Flatten', 'Content-Aware Fill', 'Select Subject', 'Select People', 'Select Object', 'Select Sky', 'Remove',
      'Super Resolution', 'Detect faces', 'One-click beauty', 'Skin smoothing', 'Find blemishes', 'Upright',
    ]);
    expect([jobKindLabel('another'), jobKindLabel(null)]).toEqual([null, null]);
    expect(['queued', 'reading', 'model', 'faces', 'people', 'parts', 'filling', 'writing'].map(jobStageLabel)).toEqual([
      'Queued', 'Reading the picture', 'Running the model', 'Faces', 'People', 'Parts', 'Filling', 'Writing',
    ]);
    expect([jobStageLabel('tiling'), jobStageLabel('constructor')]).toEqual([null, null]);
    expect([outcomeLabel('done'), outcomeLabel('cancelled'), outcomeLabel('failed')]).toEqual(['Done', 'Canceled', 'Failed']);
    const reasons = ['stale', 'model', 'cancelled', 'missing_pixels', 'pixels_format', 'pixels_size', 'layer_locked', 'layer_media', 'too_large',
      'not_yet', 'pointer', 'photo', 'licence_missing', 'red_eye', 'source', 'selection', 'empty', 'no_skin',
      'model_runtime', 'model_memory', 'model_invalid', 'model_io', 'model_run'];
    const said = reasons.map(reasonHint);
    expect(said.filter(each => each === OTHER_REASON)).toEqual([]);
    expect(new Set(said).size).toBe(reasons.length);
    expect(reasonHint('stale')).toBe('The photo changed while this ran, so nothing was applied.');
    expect([reasonHint('something else'), reasonHint(undefined), reasonHint(null), reasonHint('toString')]).toEqual(Array(4).fill(OTHER_REASON));
    for (const catalogue of [en, zhCN, ja]) {
      const hints = catalogue.hint.studio.photoJobs;
      for (const hint of [...Object.values(REASON_HINTS), OTHER_REASON] as JobHint[]) expect(hints[hint], hint).toBeTruthy();
      for (const label of [...kinds.map(jobKindLabel), 'Queued', 'Cancel', 'Done', 'Canceled', 'Failed'] as (keyof typeof catalogue.label.studio.photoJobs)[]) {
        expect(catalogue.label.studio.photoJobs[label], label).toBeTruthy();
      }
    }
  });
});

/** The jobs of the page on a bridge of the test's. */
function mountJobs() {
  const given = fakeBridge();
  const ended: PhotoJobFinished[] = [];
  const failures: unknown[] = [];
  const hook = renderHook(() => useJobs({
    bridge: given.bridge, session: 1, onFinished: finished => { ended.push(finished); }, onFailure: failure => { failures.push(failure); },
  }));
  return { ...given, hook, ended, failures };
}

describe('the jobs that the page follows', () => {
  it('ask for a job, follow its stage and how far it has come, and end it as the engine tells', async () => {
    const given = mountJobs();
    let job: string | null = null;
    await act(async () => { job = await given.hook.result.current.start('p1', { kind: 'subject', mode: 'add' }, { name: 'Selection' }); });
    expect(job).toBe('pj1');
    expect(calls(given.call, 'photo.job')).toEqual([{ photo: 'p1', job: { kind: 'subject', mode: 'add' }, name: 'Selection' }]);
    expect(given.hook.result.current.jobs).toEqual([{ job: 'pj1', photo: 'p1', kind: 'subject', stage: 'queued', share: 0, outcome: null, cancelling: false }]);
    given.tell(progress('pj1', 'model', 0.5));
    expect(given.hook.result.current.jobs[0]).toMatchObject({ stage: 'model', share: 0.5, outcome: null });
    // A share beyond the bounds is held within them.
    given.tell(progress('pj1', 'writing', 1.5));
    expect(given.hook.result.current.jobs[0].share).toBe(1);
    given.tell(finished('pj1', 'done', { revision: 9, result: { empty: false } }));
    expect(given.hook.result.current.jobs[0]).toMatchObject({ outcome: 'done', share: 1, revision: 9, result: { empty: false } });
    expect(given.ended).toEqual([{ job: 'pj1', photo: 'p1', kind: 'subject', outcome: 'done', revision: 9, result: { empty: false } }]);
    // News that comes after the end, out of its order, changes nothing.
    given.tell(progress('pj1', 'model', 0.2));
    expect(given.hook.result.current.jobs[0]).toMatchObject({ outcome: 'done', share: 1 });
  });

  it('show a job of this connection that the page did not ask for, one adopted before its first news, and cancel one', async () => {
    const given = mountJobs();
    given.tell(progress('pj5', 'queued', 0, 'remove'));
    act(() => { given.hook.result.current.adopt('pj6'); });
    expect(given.hook.result.current.jobs.map(each => [each.job, each.kind, each.stage])).toEqual([['pj5', 'remove', 'queued'], ['pj6', null, 'queued']]);
    // The engine of another session is not this page's.
    given.tell(progress('pj9', 'queued', 0, 'remove', 2));
    expect(given.hook.result.current.jobs).toHaveLength(2);
    act(() => { given.hook.result.current.cancel('pj5'); });
    await settle();
    expect(calls(given.call, 'photo.job.cancel')).toEqual([{ job: 'pj5' }]);
    expect(given.hook.result.current.jobs[0].cancelling).toBe(true);
    given.tell(finished('pj5', 'cancelled', { reason: 'cancelled' }));
    expect(given.hook.result.current.jobs[0]).toMatchObject({ outcome: 'cancelled', cancelling: false, reason: 'cancelled' });
  });

  it('keep the latest jobs that ended, and put one away where it has ended, never one that runs', () => {
    const given = mountJobs();
    for (const job of ['pj1', 'pj2', 'pj3', 'pj4']) given.tell(finished(job, 'failed', { reason: 'model', result: { model: 'migan' } }));
    given.tell(progress('pj5', 'model', 0.1));
    expect(given.hook.result.current.jobs.map(each => each.job)).toEqual(['pj2', 'pj3', 'pj4', 'pj5']);
    expect(given.hook.result.current.jobs.filter(each => each.outcome !== null)).toHaveLength(MOST_ENDED);
    act(() => { given.hook.result.current.dismiss('pj3'); });
    act(() => { given.hook.result.current.dismiss('pj5'); });
    expect(given.hook.result.current.jobs.map(each => each.job)).toEqual(['pj2', 'pj4', 'pj5']);
  });
});

describe('the bar of the jobs', () => {
  const running: PhotoJob = { job: 'pj1', photo: 'p1', kind: 'subject', stage: 'model', share: 0.42, outcome: null, cancelling: false };
  const failed: PhotoJob = {
    job: 'pj2', photo: 'p1', kind: 'remove', stage: 'queued', share: 0, outcome: 'failed', reason: 'model', message: 'no model migan', cancelling: false,
  };

  it('shows how far a job has come with its Cancel, and how one ended with why it failed, each put away by its button', () => {
    const onCancel = vi.fn((_job: string) => {});
    const onDismiss = vi.fn((_job: string) => {});
    render(<JobBar jobs={[running, failed]} bridge={fakeBridge().bridge} session={1} onCancel={onCancel} onDismiss={onDismiss} />);
    const [first, second] = marked('photo-job');
    const labels = en.label.studio.photoJobs;
    expect(one('photo-job-kind', first).textContent).toBe(labels['Select Subject']);
    expect(one('photo-job-stage', first).textContent).toBe(labels['Running the model']);
    expect((one('photo-job-progress', first) as HTMLProgressElement).value).toBe(0.42);
    expect(one('photo-job-share', first).textContent).toBe('42%');
    fireEvent.click(one('photo-job-cancel', first));
    expect(onCancel.mock.calls).toEqual([['pj1']]);
    expect(one('photo-job-kind', second).textContent).toBe(labels.Remove);
    expect(one('photo-job-outcome', second).textContent).toBe(labels.Failed);
    expect(one('photo-job-why', second).textContent).toBe(en.hint.studio.photoJobs['A model that this needs is not installed.']);
    expect(second.querySelector('[data-test="photo-job-cancel"]')).toBeNull();
    fireEvent.click(one('photo-job-dismiss', second));
    expect(onDismiss.mock.calls).toEqual([['pj2']]);
  });

  it('shows nothing where there is no job, and says each job in the language of the page', () => {
    render(<JobBar jobs={[]} bridge={fakeBridge().bridge} session={1} onCancel={() => {}} onDismiss={() => {}} />);
    expect(marked('photo-jobs')).toEqual([]);
    cleanup();
    for (const words of [zhCN, ja]) {
      render(<Words.Provider value={words}><JobBar jobs={[running, failed]} bridge={fakeBridge().bridge} session={1} onCancel={() => {}} onDismiss={() => {}} /></Words.Provider>);
      expect(marked('photo-job-kind').map(each => each.textContent)).toEqual([words.label.studio.photoJobs['Select Subject'], words.label.studio.photoJobs.Remove]);
      expect(one('photo-job-cancel').textContent).toBe(words.label.studio.photoJobs.Cancel);
      expect(one('photo-job-why').textContent).toBe(words.hint.studio.photoJobs['A model that this needs is not installed.']);
      cleanup();
    }
  });

  it('names the model that a job failed for, by the title the engine gives it, and opens the AI models at it', async () => {
    const call = vi.fn(async (method: string) => method === 'ai.models'
      ? { ok: true as const, result: { runtimes: [], models: [{ id: 'migan', title: 'MI-GAN inpainting' }] } }
      : { ok: true as const, result: {} });
    const onModels = vi.fn((_model: string) => {});
    const missing: PhotoJob = { ...failed, result: { model: 'migan' } };
    render(<JobBar jobs={[running, missing]} bridge={{ call }} session={1} onCancel={() => {}} onDismiss={() => {}} onModels={onModels} />);
    expect(one('photo-job-model').textContent).toBe('migan');
    await settle();
    expect(call.mock.calls.filter(([method]) => method === 'ai.models')).toHaveLength(1);
    expect(one('photo-job-model').textContent).toBe('MI-GAN inpainting');
    const button = one('photo-job-models');
    expect(button.textContent).toBe(en.label.studio.photoAi['AI models…']);
    fireEvent.click(button);
    expect(onModels.mock.calls).toEqual([['migan']]);
    cleanup();
    render(<JobBar jobs={[failed]} bridge={{ call }} session={1} onCancel={() => {}} onDismiss={() => {}} onModels={onModels} />);
    expect(marked('photo-job-model')).toEqual([]);
    expect(marked('photo-job-models')).toEqual([]);
  });
});

const NO_LAYERS: readonly PhotoLayer[] = [];

/** The jobs and the tool of a page, and the bar of its jobs, on a bridge of the test's. */
function Page({ bridge }: { bridge: Pick<EngineBridge, 'call' | 'onEvent'> }) {
  const jobs = useJobs({ bridge, session: 1, onFailure: () => {} });
  const tool = usePhotoTool({
    bridge, session: 1, photo: 'p1', enabled: true, layers: NO_LAYERS, layer: null, words: photoToolsLabelsEn, jobs,
    onApply: async () => true, onFailure: () => {},
  });
  return <>
    <button type="button" onClick={() => tool.pick('remove')} data-test="pick-remove" />
    <JobBar jobs={jobs.jobs} bridge={bridge} session={1} onCancel={jobs.cancel} onDismiss={jobs.dismiss} />
  </>;
}

describe('a job that a tool started', () => {
  it('is shown from the state of the tool that names it, followed as any job, cancelled, and ended', async () => {
    const given = fakeBridge();
    render(<Page bridge={given.bridge} />);
    fireEvent.click(one('pick-remove'));
    await settle();
    expect(calls(given.call, 'photo.tool')).toEqual([{ photo: 'p1', tool: { kind: 'remove', name: 'Retouch', options: { size: 40 } } }]);
    given.tell(told('photo.tool.state', { binding: 1, photo: 'p1', kind: 'remove', phase: 'done', job: 'pj3' }));
    expect(one('photo-job').dataset.job).toBe('pj3');
    expect(one('photo-job-stage').textContent).toBe(en.label.studio.photoJobs.Queued);
    given.tell(progress('pj3', 'model', 0.25, 'remove'));
    expect(one('photo-job-kind').textContent).toBe(en.label.studio.photoJobs.Remove);
    expect(one('photo-job-share').textContent).toBe('25%');
    fireEvent.click(one('photo-job-cancel'));
    await settle();
    expect(calls(given.call, 'photo.job.cancel')).toEqual([{ job: 'pj3' }]);
    expect((one('photo-job-cancel') as HTMLButtonElement).disabled).toBe(true);
    given.tell(finished('pj3', 'cancelled', { kind: 'remove', reason: 'cancelled' }));
    expect(one('photo-job').dataset.outcome).toBe('cancelled');
    expect(one('photo-job-outcome').textContent).toBe(en.label.studio.photoJobs.Canceled);
    expect(marked('photo-job-why')).toEqual([]);
  });
});

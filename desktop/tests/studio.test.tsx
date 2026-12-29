// @vitest-environment jsdom
/**
 * The studio: its media pool, its source monitor and its keys, with an engine that the test holds
 * in its hand; how the viewer tells the shell where it lies and whether the view shows; and the
 * timecode.
 */
import { useRef, useState } from 'react';
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { Words } from '../src/app/locale';
import { OVERLAY_MARGIN_PX, overlayOpen, useOverlay } from '../src/app/overlay';
import { EffortPicker } from '../src/app/EffortPicker';
import { Sheet } from '../src/app/Sheet';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { zhCN } from '../src/messages/zh-CN';
import { createMockEngine } from '../src/mock';
import { readFileSync } from 'node:fs';
import { blockOf } from './stylesheet';
import { CoveringMenu } from '../src/studio/color/CoveringMenu';
import {
  ProjectCopy, type EngineAnswer, type EngineEvent, type Media, type Project, type ProxyEvent, type SourceTransportState as TransportState,
} from '../src/studio/engine';
import { AWAIT_MS, commandOf, faster, Intent } from '../src/studio/keys';
import { Studio } from '../src/studio/Studio';
import { fileName, nominalFps, rateText, timecode } from '../src/studio/timecode';
import { SCRUB_EVERY_MS } from '../src/studio/Transport';
import { useViewerRect } from '../src/studio/useViewerRect';
import { likeABrowser } from './mounted';

/** Frames that the page asks to be measured at, run when the test says a frame is drawn. */
let frames: Map<number, FrameRequestCallback>;
let nextFrame = 0;
/** What the studio asks of the engine of itself, not for what a test does (the video jobs of the project among them, as it opens). */
const QUIET = new Set(['project.get', 'transport.state', 'view.display', 'raw.configure', 'app.presence', 'background.pause', 'cache.budget', 'cache.status', 'cache.bands',
  'video.jobs']);

const drawFrame = () => act(() => {
  const now = [...frames.values()];
  frames.clear();
  for (const callback of now) callback(0);
});

beforeEach(() => {
  likeABrowser();
  frames = new Map();
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { nextFrame += 1; frames.set(nextFrame, callback); return nextFrame; });
  vi.stubGlobal('cancelAnimationFrame', (id: number) => { frames.delete(id); });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  delete document.body.dataset.overlay;
});

const SCALE = 15360;
const mediaOf = (id: string, given: { path?: string; video?: Partial<NonNullable<Media['facts']['video']>> | null; seconds?: number } = {}): Media => ({
  id, name: given.path ? fileName(given.path) : `${id}.mp4`, bin: null, mark_in: null, mark_out: null,
  path: given.path ?? `C:\\media\\${id}.mp4`,
  identity: { size: 1000, modified_us: 1_790_000_000_000_000, digest: '0'.repeat(64) },
  facts: {
    duration: { ticks: (given.seconds ?? 10) * SCALE, scale: SCALE },
    video: given.video === null ? null : { width: 1920, height: 1080, rate: { num: 25, den: 1 }, codec: 'h264', bits: 8, rotation: 0, ...given.video },
    audio: { rate: 48000, channels: 2, codec: 'aac' },
  },
});
const projectOf = (...media: Media[]): Project => ({ schema: 6, groups: [], bins: [], next_id: 10, media, timelines: [] });
const stateOf = (given: Partial<TransportState> = {}): TransportState => ({
  monitor: 'source', media: 'm1', frame: 0, playing: false, speed: 1, exact: true, shown: 0, last: 249, sound: 'off', source: 'original', proxies: true, ...given,
});

/**
 * An engine as the shell reaches it, whose project the test sets, and which tells what the test
 * says. Every call is answered `{}`, but `project.get`, `transport.state` and what the test answers.
 */
function engineWith(project: Project, given: { state?: TransportState | null; open?: () => Promise<unknown> } = {}) {
  const listeners = new Set<(event: EngineEvent) => void>();
  let revision = 0;
  const session = 3;
  const answers = new Map<string, (params: Record<string, unknown> | undefined) => EngineAnswer>();
  const tell = (event: EngineEvent) => { for (const listener of [...listeners]) listener(event); };
  const bridge = {
    open: vi.fn(async (cwd: string) => {
      if (given.open) await given.open();
      const opened = { session, project: `${cwd}\\.clavilux\\studio`, owned: true, pid: 600, revision };
      tell({ kind: 'opened', ...opened });
      return opened;
    }),
    call: vi.fn(async (method: string, params?: Record<string, unknown>): Promise<EngineAnswer> => {
      const answer = answers.get(method);
      if (answer) return answer(params);
      if (method === 'project.get') return { ok: true, result: { revision, next_id: project.next_id, project: structuredClone(project) } };
      if (method === 'transport.state') return { ok: true, result: given.state ?? stateOf({ media: null, frame: null, shown: null, last: null, source: null }) };
      return { ok: true, result: {} };
    }),
    importFiles: vi.fn(async (): Promise<EngineAnswer<null>> => ({ ok: true, result: null })),
    viewRect: vi.fn(async () => {}),
    viewShow: vi.fn(async () => {}),
    close: vi.fn(async () => {}),
    onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  };
  return {
    bridge: bridge as unknown as EngineBridge & typeof bridge,
    answers,
    session,
    tell: (event: EngineEvent) => act(() => tell(event)),
    notify: (method: string, params: unknown) => act(() => tell({ kind: 'notification', session, method, params })),
    /**
     * What the engine is asked, without the project and the state that the copy fetches, and the
     * choice of HDR on the viewers that is sent at each connect (T18).
     */
    asked: () => bridge.call.mock.calls
      // What the studio tells or asks of the engine of itself as a project opens and while the user is there (the switch of the
      // sidecars, the user's presence, the room of the caches, the bands of the render cache, the video jobs) is not what a test asks for.
      .filter(([method, params]) => !QUIET.has(method) && !(method === 'audio.monitor' && Object.keys(params ?? {}).length === 0))
      .map(([method, params]) => (params === undefined ? [method] : [method, params])),
    setRevision(next: number) { revision = next; },
  };
}

const settle = async () => { await act(async () => { for (let at = 0; at < 10; at += 1) await new Promise(resolve => setTimeout(resolve, 0)); }); };

async function studio(engine: ReturnType<typeof engineWith>, native = true, words = undefined as undefined | typeof zhCN) {
  const onClose = vi.fn();
  const copy = new ProjectCopy(engine.bridge);
  const tree = <Studio cwd={'F:\\film'} engine={{ bridge: engine.bridge, copy, native }} language="en" onClose={onClose} />;
  const drawn = render(words ? <Words.Provider value={words}>{tree}</Words.Provider> : tree);
  await settle();
  return { onClose, copy, ...drawn };
}

const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => {
  const [found, ...more] = marked(name);
  if (!found || more.length > 0) throw new Error(`There is not exactly one "${name}" on the page.`);
  return found;
};
const item = (id: string) => document.querySelector<HTMLElement>(`[data-media="${id}"]`)!;
const names = () => marked('pool-name').map(name => name.textContent);
const press = (key: string, init: KeyboardEventInit = {}, target: Element = document.body) =>
  act(() => { fireEvent.keyDown(target, { key, ...init }); });
/** Press a key and let it go. */
const tap = (key: string) => act(() => { fireEvent.keyDown(document.body, { key }); fireEvent.keyUp(document.body, { key }); });

describe('the media pool', () => {
  it.each([undefined, zhCN, ja])('shows unrecovered edits and their backup in the chosen language', async (words) => {
    const engine = engineWith(projectOf());
    const { copy } = await studio(engine, true, words);
    const path = 'C:/film/project.journal.refused';
    engine.notify('engine.error', { kind: 'journal', reason: 'refused', path, message: 'Recovery failed.' });
    await act(async () => { await copy.refetch(); });
    expect(one('problem-said').textContent).toBe(words?.hint.studio.journalRefused ?? 'Some edits could not be restored when this project opened.');
    expect(one('problem-detail').textContent).toContain(path);
    fireEvent.click(one('problem-close'));
    expect(marked('studio-problem')).toEqual([]);
    engine.notify('engine.error', { kind: 'journal', reason: 'schema', path: path + '.schema', message: 'Another schema.' });
    expect(one('problem-said').textContent).toBe(words?.hint.studio.journalSchema ?? 'Some edits were saved by another journal version and could not be restored.');
    copy.dispose();
  });
  it('lists the media of the project with what each holds', async () => {
    const engine = engineWith(projectOf(
      mediaOf('m1', { path: 'C:\\media\\harbour.mp4', video: { width: 3840, height: 2160, rate: { num: 30000, den: 1001 }, bits: 10 }, seconds: 12 }),
      mediaOf('m2', { path: '/home/me/phone.mov', video: { width: 1920, height: 1080, rate: { num: 60000, den: 1001 }, rotation: 90 }, seconds: 3 }),
      mediaOf('m3', { path: 'C:\\media\\theme.wav', video: null, seconds: 63 }),
    ));
    await studio(engine);
    expect(engine.bridge.open).toHaveBeenCalledWith('F:\\film');
    expect(names()).toEqual(['harbour.mp4', 'phone.mov', 'theme.wav']);
    // The List view says what each holds in its columns.
    const cells = (id: string) => ['resolution', 'fps', 'duration', 'bits'].map(column => item(id).querySelector(`[data-column="${column}"]`)!.textContent);
    expect(cells('m1')).toEqual(['3840×2160', '29.97', '00:00:12:00', '10']);
    // Held upright: it is turned a quarter, and 59.94 is counted 60 frames to the second.
    expect(cells('m2')).toEqual(['1080×1920', '59.94', '00:00:03:00', '8']);
    // Sound alone is counted at 25 frames a second where the project has no timeline.
    expect(cells('m3')).toEqual(['', '', '00:01:03:00', '']);
    expect(['m1', 'm2', 'm3'].map(id => item(id).querySelector('[data-column="type"]')!.textContent)).toEqual(['Video + Audio', 'Video + Audio', 'Audio']);
  });

  it('follows the project as the engine tells of it, whoever changed it', async () => {
    const engine = engineWith(projectOf(mediaOf('m1')));
    await studio(engine);
    expect(names()).toEqual(['m1.mp4']);
    // The agent imports a file.
    engine.notify('project.changed', { revision: 1, by: 'agent', made_by: 'agent', next_id: 11, done: [{ op: 'add_media', media: mediaOf('m10'), index: 1 }] });
    expect(names()).toEqual(['m1.mp4', 'm10.mp4']);
    engine.notify('project.changed', { revision: 2, by: 'agent', made_by: 'agent', next_id: 11, done: [{ op: 'remove_media', id: 'm1' }] });
    expect(names()).toEqual(['m10.mp4']);
  });

  it('says that there is no media yet', async () => {
    await studio(engineWith(projectOf()));
    expect(one('pool-none').textContent).toBe('There is no media yet. Import some to begin.');
  });

  it('says how the proxy of each media stands, and makes a failed one again', async () => {
    const proxy = { path: 'C:\\film\\.clavilux\\studio\\cache\\proxies\\m4-000000000000.mov', width: 1920, height: 1080, codec: 'hevc', digest_of_source: '0'.repeat(64) };
    const engine = engineWith(projectOf(mediaOf('m1'), mediaOf('m2'), mediaOf('m3'), { ...mediaOf('m4'), proxy }, mediaOf('m5')));
    await studio(engine);
    const tell = (told: ProxyEvent) => engine.notify('media.proxy', told);
    tell({ media: 'm1', state: 'queued' });
    tell({ media: 'm2', state: 'running', progress: 0.426 });
    tell({ media: 'm3', state: 'failed', message: 'the encoder failed' });
    const said = (id: string) => item(id).querySelector('[data-test="pool-proxy"]')?.textContent ?? null;
    expect(said('m1')).toBe('Proxy queued');
    expect(said('m2')).toBe('Making proxy 43%');
    expect(said('m3')).toBe('Proxy failed · The proxy could not be made.Make again');
    // A proxy that the project has is ready, and media that needs none says nothing.
    expect(said('m4')).toBe('Proxy ready');
    expect(said('m5')).toBeNull();
    tell({ media: 'm2', state: 'done' });
    expect(said('m2')).toBe('Proxy ready');
    fireEvent.click(item('m3').querySelector('[data-test="make-again"]')!);
    await settle();
    expect(engine.asked()).toEqual([['media.make_proxy', { media: 'm3' }]]);
    tell({ media: 'm3', state: 'queued' });
    expect(said('m3')).toBe('Proxy queued');
  });

  it('asks, from the menu of the media chosen, for the proxies of those with moving pictures and no proxy', async () => {
    const proxy = { path: 'C:\\film\\.clavilux\\studio\\cache\\proxies\\m2-000000000000.mov', width: 1920, height: 1080, codec: 'hevc', digest_of_source: '0'.repeat(64) };
    const engine = engineWith(projectOf(
      mediaOf('m1'), { ...mediaOf('m2'), proxy }, mediaOf('m3', { video: null }), mediaOf('m4', { video: { still: true } }), mediaOf('m5'),
    ));
    await studio(engine);
    // The proxy of one waits; that of the other does too, and the page was told nothing of it.
    engine.notify('media.proxy', { media: 'm1', state: 'queued' });
    fireEvent.click(item('m1'));
    fireEvent.click(item('m5'), { shiftKey: true });
    fireEvent.contextMenu(item('m3'), { clientX: 40, clientY: 40 });
    expect(one('menu-make-proxy').getAttribute('aria-label')).toBe('Generate Proxy Media');
    fireEvent.click(one('menu-make-proxy'));
    await settle();
    // The menu lists the LUTs too, as it opens.
    const asked = () => engine.asked().filter(([method]) => method === 'media.make_proxy');
    expect(asked()).toEqual([['media.make_proxy', { media: 'm1' }], ['media.make_proxy', { media: 'm5' }]]);
    // The others have one, or no moving pictures: there is none to ask for.
    fireEvent.click(item('m2'));
    fireEvent.click(item('m4'), { shiftKey: true });
    fireEvent.contextMenu(item('m3'), { clientX: 40, clientY: 40 });
    expect((one('menu-make-proxy') as HTMLButtonElement).disabled).toBe(true);
    // One that is given its proxy while the menu is open is not asked for.
    fireEvent.click(item('m1'));
    fireEvent.click(item('m5'), { shiftKey: true });
    fireEvent.contextMenu(item('m3'), { clientX: 40, clientY: 40 });
    engine.notify('project.changed', { revision: 1, by: 'engine', made_by: 'engine', next_id: 10, done: [{ op: 'set_proxy', media: 'm1', proxy }] });
    fireEvent.click(one('menu-make-proxy'));
    await settle();
    expect(asked().slice(2)).toEqual([['media.make_proxy', { media: 'm5' }]]);
  });

  it('imports media through the dialog of the system, and says why it could not', async () => {
    const engine = engineWith(projectOf());
    await studio(engine);
    await act(async () => { fireEvent.click(one('import')); });
    expect(engine.bridge.importFiles).toHaveBeenCalledWith({ language: 'en' });
    expect(marked('studio-problem')).toEqual([]);
    engine.bridge.importFiles.mockResolvedValueOnce({ ok: false, error: { code: -32002, message: 'C:\\a.txt is not media', data: null } } as never);
    await act(async () => { fireEvent.click(one('import')); });
    // What the page says, and beneath it what the engine said, in its own words.
    expect(one('problem-said').textContent).toBe('The media could not be imported.');
    expect(one('problem-detail').textContent).toBe('C:\\a.txt is not media.');
    fireEvent.click(one('problem-close'));
    expect(marked('studio-problem')).toEqual([]);
  });

  it('says what failed in the language of the page, with what the engine said beneath', async () => {
    const engine = engineWith(projectOf(mediaOf('m1')));
    engine.answers.set('transport.load', () => ({ ok: false, error: { code: -32002, message: 'the first frame cannot be decoded', data: { reason: 'decode' } } }));
    await studio(engine, true, zhCN);
    fireEvent.doubleClick(item('m1'));
    await settle();
    expect(one('problem-said').textContent).toBe('这个素材打不开。 文件可能受损，或格式、编码不受支持。请尝试转码。');
    expect(one('problem-detail').textContent).toBe('The first frame cannot be decoded.');
    expect(one('problem-detail').lang).toBe('en');
  });

  it('keeps save failures visible until the engine confirms recovery', async () => {
    const engine = engineWith(projectOf(mediaOf('m1')));
    await studio(engine);
    engine.notify('engine.error', { message: 'the project could not be saved', kind: 'save' });
    expect(one('save-failure').textContent).toContain('the project could not be saved');
    expect(marked('problem-close')).toEqual([]);
    engine.notify('engine.error', { message: 'the disk is full', kind: 'save' });
    expect(one('save-failure').textContent).toContain('the disk is full');
    engine.notify('engine.saved', {});
    expect(marked('save-failure')).toEqual([]);
  });

  it.each([undefined, zhCN, ja])('says in the chosen language that a grade too long for the software adapter is not drawn', async (words) => {
    const engine = engineWith(projectOf(mediaOf('m1')));
    await studio(engine, true, words);
    const message = 'without a graphics card, a grade of more than 6 correctors is not drawn, and the grade of the clip, with those of its group, has 9: the software adapter would draw it wrong or end the engine. It is drawn on a graphics card, or with fewer correctors';
    engine.notify('engine.error', { message, kind: 'software_grade', drawn: 'picture', correctors: 9, most: 6 });
    expect(one('problem-said').textContent).toBe((words ?? en).hint.studio.softwareGrade(9, 6));
    expect(one('problem-said').textContent).toContain('9');
    expect(one('problem-said').textContent).toContain('6');
    expect(one('problem-detail').textContent).toBe(`W${message.slice(1)}.`);
    fireEvent.click(one('problem-close'));
    expect(marked('studio-problem')).toEqual([]);
    // Another error of the engine is said as one.
    engine.notify('engine.error', { message: 'the disk is full', kind: 'save' });
    expect(one('save-failure').textContent).toContain((words ?? en).hint.work.saveFailed);
  });

  it('shows media in the viewer at a double click, and at Enter; the arrows go through the list', async () => {
    const engine = engineWith(projectOf(mediaOf('m1'), mediaOf('m2'), mediaOf('m3')));
    await studio(engine);
    expect(one('pool-list').getAttribute('role')).toBe('listbox');
    expect(marked('pool-item').map(row => [row.getAttribute('role'), row.tabIndex])).toEqual([['option', 0], ['option', -1], ['option', -1]]);
    fireEvent.click(item('m2'));
    expect(engine.asked()).toEqual([]);
    expect(item('m2').getAttribute('aria-selected')).toBe('true');
    expect(item('m1').getAttribute('aria-selected')).toBe('false');
    fireEvent.doubleClick(item('m2'));
    item('m2').focus();
    fireEvent.keyDown(item('m2'), { key: 'ArrowUp' });
    expect(document.activeElement).toBe(item('m1'));
    expect(item('m1').getAttribute('aria-selected')).toBe('true');
    expect(item('m1').tabIndex).toBe(0);
    fireEvent.keyDown(item('m1'), { key: 'Enter' });
    fireEvent.keyDown(item('m1'), { key: 'ArrowDown' });
    fireEvent.keyDown(item('m2'), { key: 'ArrowDown' });
    fireEvent.keyDown(item('m3'), { key: 'ArrowDown' });
    expect(document.activeElement).toBe(item('m3'));
    await settle();
    // The arrows of the list are not steps of the transport.
    expect(engine.asked()).toEqual([['transport.load', { monitor: 'source', media: 'm2' }], ['transport.load', { monitor: 'source', media: 'm1' }]]);
    // The viewer follows what the transport tells.
    engine.notify('transport.state', stateOf({ media: 'm1' }));
    expect(one('loaded').textContent).toBe('m1.mp4');
    expect(item('m1').getAttribute('aria-current')).toBe('true');
  });

  it('says why media could not be loaded', async () => {
    const engine = engineWith(projectOf(mediaOf('m1')));
    engine.answers.set('transport.load', () => ({ ok: false, error: { code: -32002, message: 'the first frame cannot be decoded', data: { reason: 'decode' } } }));
    await studio(engine);
    fireEvent.doubleClick(item('m1'));
    await settle();
    expect(one('problem-said').textContent).toBe('This media could not be opened. The file may be damaged or use an unsupported format or codec. Try converting it.');
    expect(one('problem-detail').textContent).toBe('The first frame cannot be decoded.');
  });

  it('shows nothing of the project of another engine while that of the new one is fetched', async () => {
    const engine = engineWith(projectOf(mediaOf('m1')));
    await studio(engine);
    expect(names()).toEqual(['m1.mp4']);
    // The app went to another folder: the engine of its project is opened, and its project takes a while.
    engine.answers.set('project.get', () => new Promise<EngineAnswer>(() => {}) as unknown as EngineAnswer);
    engine.tell({ kind: 'opened', session: engine.session + 1, project: 'F:\\other\\.clavilux\\studio', owned: true, pid: 601, revision: 0 });
    expect(names()).toEqual([]);
    expect(marked('pool-none')).toEqual([]);
  });

  it('is beside the source monitor on the Media page, beside both monitors on the Edit page, and beside the one viewer of the Cut page', async () => {
    await studio(engineWith(projectOf(mediaOf('m1'))));
    expect(one('page-media').getAttribute('aria-selected')).toBe('true');
    expect(marked('pool')).toHaveLength(1);
    expect(marked('viewer')).toHaveLength(1);
    expect(marked('transport')).toHaveLength(1);
    fireEvent.click(one('page-edit'));
    // The Edit page has the same pool, and a timeline monitor beside the source monitor.
    expect(marked('pool')).toHaveLength(1);
    expect(marked('viewer')).toHaveLength(2);
    expect(marked('transport')).toHaveLength(2);
    fireEvent.click(one('page-cut'));
    // The Cut page has the same pool, and one viewer that shows the source or the timeline: both
    // monitors are there, and one of them is hidden.
    expect(marked('pool')).toHaveLength(1);
    expect(marked('viewer')).toHaveLength(2);
    expect(document.querySelectorAll('.cut-viewer > .monitor:not([hidden])')).toHaveLength(1);
    expect(marked('studio-pages')).toEqual([]);
    expect([...document.querySelectorAll('[role="tab"]')].map(tab => tab.textContent)).toEqual(['Media', 'Cut', 'Edit', 'Fusion', 'Color', 'Photo', 'Fairlight', 'Deliver']);
  });
});

describe('the keys of the studio', () => {
  /** A studio with media loaded, and the transport as a test says. */
  async function loaded(state: Partial<TransportState> = {}) {
    const engine = engineWith(projectOf(mediaOf('m1')), { state: stateOf(state) });
    const drawn = await studio(engine);
    return { engine, ...drawn };
  }
  const played = (engine: ReturnType<typeof engineWith>) => engine.asked().map(([method, params]) =>
    (method === 'transport.play' ? (params as { speed: number }).speed : method === 'transport.pause' ? 'K' : JSON.stringify(params)));

  it('play faster at each L, backward faster at each J, and stop at K', async () => {
    const { engine } = await loaded();
    for (const key of ['l', 'l', 'l', 'l', 'l', 'k', 'j', 'j', 'j', 'L', 'k']) tap(key);
    await settle();
    expect(played(engine)).toEqual([1, 2, 4, 8, 8, 'K', -1, -2, -4, 1, 'K']);
  });

  it('go on from what the transport tells: L while it plays at 2× asks for 4×', async () => {
    const { engine } = await loaded({ playing: true, speed: 2 });
    press('l');
    // A move of the playhead told before the command was done says nothing of it.
    engine.notify('transport.state', stateOf({ playing: true, speed: 2, frame: 40 }));
    press('l');
    // Done; then it stops at the end by itself.
    engine.notify('transport.state', stateOf({ playing: true, speed: 8 }));
    engine.notify('transport.state', stateOf({ playing: false, speed: 8, frame: 249 }));
    press('l');
    await settle();
    expect(played(engine)).toEqual([4, 8, 1]);
  });

  it('take what the transport tells once a command was not done for a while', () => {
    const intent = new Intent();
    intent.sent({ method: 'transport.play', params: { speed: 4 } }, 1000);
    intent.told({ playing: false, speed: 1 }, 1000 + AWAIT_MS - 1);
    expect([intent.playing, intent.speed]).toEqual([true, 4]);
    intent.told({ playing: false, speed: 1 }, 1000 + AWAIT_MS);
    expect([intent.playing, intent.speed]).toEqual([false, 1]);
    // A pause is done whatever the speed it played at.
    intent.sent({ method: 'transport.pause' }, 2000);
    intent.told({ playing: false, speed: 2 }, 2001);
    intent.told({ playing: true, speed: 2 }, 2002);
    expect([intent.playing, intent.speed]).toEqual([true, 2]);
  });

  it('are taken in the studio and on the page itself, and not by a button, a list or a part that scrolls elsewhere', async () => {
    const { engine } = await loaded();
    const outside = document.createElement('button');
    const scrolled = document.createElement('div');
    scrolled.tabIndex = 0;
    document.body.append(outside, scrolled);
    press(' ', {}, outside);
    press('ArrowDown', {}, scrolled);
    press('ArrowLeft', {}, scrolled);
    press('End', {}, scrolled);
    // An input method that puts characters together.
    press('l', { isComposing: true });
    press('k', { keyCode: 229 });
    await settle();
    expect(engine.asked()).toEqual([]);
    // A button of the studio, and the studio itself.
    press(' ', {}, one('step-forward'));
    press('ArrowRight', {}, one('studio'));
    await settle();
    expect(engine.asked()).toEqual([['transport.play', { monitor: 'source', speed: 1 }], ['transport.step', { monitor: 'source', frames: 1 }]]);
    outside.remove();
    scrolled.remove();
  });

  it('play and stop at Space, and are taken once while a key is held', async () => {
    const { engine } = await loaded();
    press(' ');
    press(' ', { repeat: true });
    engine.notify('transport.state', stateOf({ playing: true }));
    press(' ');
    await settle();
    expect(played(engine)).toEqual([1, 'K']);
  });

  it('step a frame with K held and J or L', async () => {
    const { engine } = await loaded();
    press('k');
    press('l');
    press('j');
    act(() => { fireEvent.keyUp(document.body, { key: 'k' }); });
    press('l');
    await settle();
    expect(engine.asked()).toEqual([
      ['transport.pause', { monitor: 'source' }], ['transport.step', { monitor: 'source', frames: 1 }], ['transport.step', { monitor: 'source', frames: -1 }], ['transport.play', { monitor: 'source', speed: 1 }],
    ]);
  });

  it('step a frame with the arrows, a second with Shift, and go to either end with Home and End', async () => {
    const { engine } = await loaded({ last: 249 });
    press('ArrowLeft');
    press('ArrowRight');
    press('ArrowRight', { repeat: true });
    press('ArrowRight', { shiftKey: true });
    press('ArrowLeft', { shiftKey: true });
    press('Home');
    press('End');
    await settle();
    expect(engine.asked()).toEqual([
      ['transport.step', { monitor: 'source', frames: -1 }], ['transport.step', { monitor: 'source', frames: 1 }], ['transport.step', { monitor: 'source', frames: 1 }],
      ['transport.step', { monitor: 'source', frames: 25 }], ['transport.step', { monitor: 'source', frames: -25 }],
      ['transport.seek', { monitor: 'source', frame: 0, scrubbing: false }], ['transport.seek', { monitor: 'source', frame: 249, scrubbing: false }],
    ]);
  });

  it('count a second in the frames of the media: 30 at 29.97', () => {
    const context = { playing: false, speed: 1, fps: nominalFps({ num: 30000, den: 1001 }), last: null };
    expect(commandOf({ key: 'ArrowRight', shiftKey: true }, context)).toEqual({ method: 'transport.step', params: { frames: 30 } });
    expect(commandOf({ key: 'End' }, context)).toBeNull();
    expect(faster({ playing: true, speed: -8 }, false)).toBe(-8);
    expect(faster({ playing: true, speed: 4 }, false)).toBe(-1);
  });

  it('are not taken while the keyboard writes into a field, with Ctrl or Alt, or while something lies over the page', async () => {
    const { engine } = await loaded();
    const field = document.createElement('input');
    const box = document.createElement('textarea');
    const editable = document.createElement('div');
    editable.setAttribute('contenteditable', 'true');
    document.body.append(field, box, editable);
    for (const target of [field, box, editable]) {
      press('l', {}, target);
      press(' ', {}, target);
      press('ArrowLeft', {}, target);
    }
    press('l', { ctrlKey: true });
    press('j', { altKey: true });
    press('k', { metaKey: true });
    // A sheet lies over the page.
    const { unmount } = render(<Sheet title="Settings" onClose={() => {}}><p>Words</p></Sheet>);
    press('l');
    press('ArrowRight');
    unmount();
    await settle();
    expect(engine.asked()).toEqual([]);
    press('l');
    await settle();
    expect(engine.asked()).toEqual([['transport.play', { monitor: 'source', speed: 1 }]]);
    field.remove();
    box.remove();
    editable.remove();
  });

  it('are not taken where nothing is loaded, or once the studio is left', async () => {
    const engine = engineWith(projectOf(mediaOf('m1')));
    const { unmount } = await studio(engine);
    press('l');
    press('ArrowRight');
    engine.notify('transport.state', stateOf());
    expect(engine.asked()).toEqual([]);
    unmount();
    press('l');
    await settle();
    expect(engine.asked()).toEqual([['transport.pause', { monitor: 'source' }], ['transport.pause', { monitor: 'timeline' }]]);
  });
});

describe('the transport', () => {
  it('shows the timecode of the playhead, and follows what the transport tells', async () => {
    const engine = engineWith(projectOf(mediaOf('m1', { video: { rate: { num: 30000, den: 1001 } } })), { state: stateOf({ frame: 0, last: 299 }) });
    await studio(engine);
    expect(one('timecode').textContent).toBe('00:00:00:00');
    engine.notify('transport.state', stateOf({ frame: 1829, shown: 1800, exact: false, last: 299 }));
    expect(one('timecode').textContent).toBe('00:01:00:29');
    expect(one('timecode').dataset.exact).toBe('no');
    expect(one('timecode').title).toBe('A frame near the playhead is shown until the frame itself is ready.');
    engine.notify('transport.state', stateOf({ frame: 1829, shown: 1829, exact: true, playing: true, speed: -4, sound: 'unavailable', source: 'proxy' }));
    expect(one('timecode').dataset.exact).toBeUndefined();
    expect(one('speed').textContent).toBe('−4×');
    expect(one('play').getAttribute('aria-label')).toBe('Pause');
    expect(one('source').textContent).toBe('Proxy');
    expect(one('sound').getAttribute('aria-label')).toBe('Sound unavailable');
    expect(one('sound').title).toBe('No sound device can be used, so the picture plays alone.');
  });

  it('sends what its buttons ask for', async () => {
    const engine = engineWith(projectOf(mediaOf('m1')), { state: stateOf({ proxies: true }) });
    await studio(engine);
    fireEvent.click(one('step-back'));
    fireEvent.click(one('play'));
    fireEvent.click(one('step-forward'));
    // Where the transport is narrow the button for proxies is its sign alone: its name stays with it.
    expect(one('use-proxies').getAttribute('aria-label')).toBe('Use proxies');
    expect(one('use-proxies').querySelector('.transport-proxies-words')?.textContent).toBe('Use proxies');
    fireEvent.click(one('use-proxies'));
    await settle();
    expect(engine.asked()).toEqual([
      ['transport.step', { monitor: 'source', frames: -1 }], ['transport.play', { monitor: 'source', speed: 1 }], ['transport.step', { monitor: 'source', frames: 1 }], ['transport.proxies', { monitor: 'source', on: false }],
    ]);
  });

  it('can do nothing where nothing is loaded', async () => {
    await studio(engineWith(projectOf(mediaOf('m1'))));
    expect((one('play') as HTMLButtonElement).disabled).toBe(true);
    expect(one('scrubber').getAttribute('aria-disabled')).toBe('true');
    expect(one('loaded').textContent).toBe('Nothing loaded');
    expect(one('load-hint').textContent).toBe('Double-click media on the Media page to see it here.');
  });

  it('sends a seek that scrubs at most every 1/30 s while the playhead is dragged, and one that does not as it is let go', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
    const engine = engineWith(projectOf(mediaOf('m1')), { state: stateOf({ last: 1000 }) });
    const copy = new ProjectCopy(engine.bridge);
    render(<Studio cwd={'F:\\film'} engine={{ bridge: engine.bridge, copy, native: true }} language="en" onClose={() => {}} />);
    await act(async () => { await vi.advanceTimersByTimeAsync(10); });
    const bar = one('scrubber');
    bar.getBoundingClientRect = () => ({ left: 100, right: 1100, top: 0, bottom: 18, width: 1000, height: 18, x: 100, y: 0, toJSON() {} }) as DOMRect;
    const seeks = () => engine.asked().filter(([method]) => method === 'transport.seek').map(([, params]) => params);
    act(() => { fireEvent.pointerDown(bar, { clientX: 200, button: 0, pointerId: 1 }); });
    expect(seeks()).toEqual([{ monitor: 'source', frame: 100, scrubbing: true }]);
    // Three moves within the next thirtieth of a second: only the last is sent, once it is over.
    for (const x of [210, 220, 250]) {
      act(() => { vi.advanceTimersByTime(5); fireEvent.pointerMove(bar, { clientX: x, pointerId: 1 }); });
    }
    expect(seeks()).toHaveLength(1);
    expect(one('timecode').textContent).toBe('00:00:06:00');
    act(() => { vi.advanceTimersByTime(Math.ceil(SCRUB_EVERY_MS)); });
    expect(seeks()).toEqual([{ monitor: 'source', frame: 100, scrubbing: true }, { monitor: 'source', frame: 150, scrubbing: true }]);
    // A move long after is sent at once.
    act(() => { vi.advanceTimersByTime(100); fireEvent.pointerMove(bar, { clientX: 400, pointerId: 1 }); });
    act(() => { vi.advanceTimersByTime(10); fireEvent.pointerMove(bar, { clientX: 1300, pointerId: 1 }); });
    expect(seeks()).toHaveLength(3);
    // Let go before the one that waits is sent: it is not sent, and the frame itself is.
    act(() => { fireEvent.pointerUp(bar, { clientX: 1300, pointerId: 1 }); });
    act(() => { vi.advanceTimersByTime(100); });
    expect(seeks()).toEqual([
      { monitor: 'source', frame: 100, scrubbing: true }, { monitor: 'source', frame: 150, scrubbing: true }, { monitor: 'source', frame: 300, scrubbing: true }, { monitor: 'source', frame: 1000, scrubbing: false },
    ]);
    // A move that is no drag sends nothing.
    act(() => { fireEvent.pointerMove(bar, { clientX: 300, pointerId: 1 }); });
    expect(seeks()).toHaveLength(4);
  });
});

describe('the viewer', () => {
  it('says why there is no picture, or what it waits for', async () => {
    let failing: Error | null = new Error("Error invoking remote method 'clavilux:engine-open': Error: There is no engine program. Build engine/ of the repository, or name the program with CLAVILUX_ENGINE by its whole path.");
    const engine = engineWith(projectOf(), { open: async () => { if (failing) throw failing; } });
    await studio(engine);
    expect(one('viewer-words').textContent).toBe('The engine of the studio is not installed.');
    expect(one('viewer-detail').textContent).toBe('There is no engine program. Build engine/ of the repository, or name the program with CLAVILUX_ENGINE by its whole path.');
    failing = new Error('The application is closing.');
    await act(async () => { fireEvent.click(one('retry')); });
    await settle();
    expect(one('viewer-words').textContent).toBe('The studio could not be opened.');
    failing = null;
    await act(async () => { fireEvent.click(one('retry')); });
    await settle();
    expect(engine.bridge.open).toHaveBeenCalledTimes(3);
    expect(marked('viewer-notice')).toEqual([]);

    engine.tell({ kind: 'taking-over', session: engine.session, pid: 77 });
    expect(one('viewer-words').textContent).toBe('The project is being taken over from the agent.');
    engine.tell({ kind: 'opened', session: engine.session, project: 'F:\\film\\.clavilux\\studio', owned: true, pid: 600, revision: 0 });
    expect(marked('viewer-notice')).toEqual([]);
    engine.tell({ kind: 'unsupported', monitor: 'source', session: engine.session, reason: 'unsupported', message: 'views are not made on this system' });
    expect(one('viewer-words').textContent).toBe('The preview cannot be shown on this system yet.');
    engine.tell({ kind: 'unsupported', monitor: 'source', session: engine.session, reason: 'headless', message: 'no such method' });
    expect(one('viewer-words').textContent).toBe('The project is open in an engine without a window, so the preview cannot be shown.');
    engine.tell({ kind: 'exited', session: engine.session, expected: false, code: 1, signal: null });
    expect(one('studio').querySelector('[role="alert"] strong')?.textContent).toBe('The studio engine stopped. Reopen and check your last changes. Unsaved edits may be lost and undo history will be cleared.');
    await act(async () => { fireEvent.click(one('retry')); });
    await settle();
    expect(engine.bridge.open).toHaveBeenCalledTimes(4);
    expect(marked('viewer-notice')).toEqual([]);
  });

  it('says while the project is opened', async () => {
    let open!: () => void;
    const engine = engineWith(projectOf(), { open: () => new Promise<void>((resolve) => { open = resolve; }) });
    await studio(engine);
    expect(one('viewer-words').textContent).toBe('The project is being opened in the studio.');
    await act(async () => { open(); });
    await settle();
    expect(marked('viewer-notice')).toEqual([]);
  });

  it('is a grey box in a browser, which says where the preview appears, in every language', async () => {
    const engine = engineWith(projectOf());
    await studio(engine, false);
    expect(one('viewer').dataset.browser).toBe('');
    expect(one('viewer-words').textContent).toBe('The viewers appear only in the desktop app.');
    // Nothing is told to a shell that is not there.
    expect(engine.bridge.viewRect).not.toHaveBeenCalled();
    expect(engine.bridge.viewShow).not.toHaveBeenCalled();
    cleanup();
    await studio(engineWith(projectOf()), false, zhCN);
    expect(one('viewer-words').textContent).toBe('检视器只在桌面应用里显示。');
    cleanup();
    await studio(engineWith(projectOf()), false, ja);
    expect(one('viewer-words').textContent).toBe('ビューアはデスクトップアプリでのみ表示されます。');
  });

  it('works with the engine of the replay', async () => {
    const bridge = createMockEngine();
    render(<Studio cwd={'F:\\work'} engine={{ bridge, copy: new ProjectCopy(bridge), native: false }} language="en" onClose={() => {}} />);
    await settle();
    expect(names()).toEqual(['harbour-4k.mp4', 'interview.mov', 'IMG_0412.MOV', 'theme.wav', 'IMG_2041.JPG', 'DSC_0718.png', 'harbour-pano.tif']);
    expect(one('loaded').textContent).toBe('harbour-4k.mp4');
    expect(one('timecode').textContent).toBe('00:00:01:07');
    press('l');
    press('l');
    await settle();
    expect(one('speed').textContent).toBe('2×');
    fireEvent.doubleClick(item('m4'));
    await settle();
    expect(one('loaded').textContent).toBe('theme.wav');
    expect(one('sound').dataset.sound).toBe('off');
  });
});

describe('where the viewer lies', () => {
  /** A viewer that lies where `box` says, told to a shell that the test holds. */
  function Viewer({ bridge, active, box }: { bridge: Pick<EngineBridge, 'viewRect' | 'viewShow' | 'onEvent'>; active: boolean; box: () => DOMRect }) {
    const element = useRef<HTMLDivElement>(null);
    useViewerRect(element, bridge, active);
    return <div ref={(node) => { element.current = node; if (node) node.getBoundingClientRect = box; }} />;
  }
  const at = (left: number, top: number, right: number, bottom: number) =>
    ({ left, top, right, bottom, width: right - left, height: bottom - top, x: left, y: top, toJSON() {} }) as DOMRect;
  function shell() {
    const listeners = new Set<(event: EngineEvent) => void>();
    return {
      viewRect: vi.fn(async () => {}),
      viewShow: vi.fn(async () => {}),
      onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
      tell: (event: EngineEvent) => act(() => { for (const listener of [...listeners]) listener(event); }),
    };
  }
  /** Something that lies over the page while it is open. */
  function Lying({ open }: { open: boolean }) {
    useOverlay(open);
    return null;
  }

  it('is told in pixels of the screen, at most once a frame and only when it changed', async () => {
    vi.stubGlobal('devicePixelRatio', 1.5);
    const bridge = shell();
    let box = at(264.4, 44.2, 900.6, 600.3);
    render(<Viewer bridge={bridge} active box={() => box} />);
    expect(bridge.viewRect).not.toHaveBeenCalled();
    drawFrame();
    // Left and top rounded, then right and bottom, and the size between them.
    expect(bridge.viewRect.mock.calls).toEqual([[{ x: 397, y: 66, width: 954, height: 834, scale: 1.5 }, 'source']]);
    // Asked many times in a frame: measured once. Nothing changed: nothing is told.
    for (let times = 0; times < 5; times += 1) act(() => { window.dispatchEvent(new Event('resize')); });
    expect(frames.size).toBe(1);
    drawFrame();
    expect(bridge.viewRect).toHaveBeenCalledTimes(1);
    box = at(0, 44, 640, 400);
    act(() => { window.dispatchEvent(new Event('resize')); window.dispatchEvent(new Event('resize')); });
    drawFrame();
    expect(bridge.viewRect.mock.calls.at(-1)).toEqual([{ x: 0, y: 66, width: 960, height: 534, scale: 1.5 }, 'source']);
    expect(bridge.viewRect).toHaveBeenCalledTimes(2);
  });

  it('is hidden while what clips it around cuts part of it off, as a page scrolled, and shown again once it is whole', async () => {
    vi.stubGlobal('devicePixelRatio', 1);
    const bridge = shell();
    let box = at(0, 0, 100, 100);
    render(<div style={{ overflowX: 'hidden', overflowY: 'auto' }} ref={(node) => { if (node) node.getBoundingClientRect = () => at(0, 0, 200, 200); }}>
      <Viewer bridge={bridge} active box={() => box} />
    </div>);
    drawFrame();
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
    // The page around it is scrolled: half of the viewer is out of sight.
    box = at(0, 150, 100, 250);
    act(() => { window.dispatchEvent(new Event('scroll')); });
    drawFrame();
    expect(bridge.viewRect.mock.calls.at(-1)).toEqual([{ x: 0, y: 150, width: 100, height: 100 }, 'source']);
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
    // Scrolled back so that all of it is seen.
    box = at(0, 100, 100, 200);
    act(() => { window.dispatchEvent(new Event('scroll')); });
    drawFrame();
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
  });

  it('is told again when the shell asks, and when the ratio of pixels changes', async () => {
    vi.stubGlobal('devicePixelRatio', 1);
    const queries: { media: string; listener: (() => void) | null }[] = [];
    vi.stubGlobal('matchMedia', (media: string) => {
      const query = { media, listener: null as (() => void) | null };
      queries.push(query);
      return { matches: true, media, addEventListener: (_: string, listener: () => void) => { query.listener = listener; }, removeEventListener: () => { query.listener = null; } };
    });
    const bridge = shell();
    render(<Viewer bridge={bridge} active box={() => at(10, 10, 110, 60)} />);
    drawFrame();
    expect(bridge.viewRect).toHaveBeenCalledTimes(1);
    // The page was zoomed: the shell says so. The same rectangle is told again.
    bridge.tell({ kind: 'measure', session: 3 });
    drawFrame();
    expect(bridge.viewRect.mock.calls).toEqual([[{ x: 10, y: 10, width: 100, height: 50 }, 'source'], [{ x: 10, y: 10, width: 100, height: 50 }, 'source']]);
    // The ratio changes, as the page hears it.
    expect(queries.at(-1)!.media).toBe('(resolution: 1dppx)');
    vi.stubGlobal('devicePixelRatio', 1.25);
    act(() => { queries.at(-1)!.listener!(); });
    drawFrame();
    expect(bridge.viewRect.mock.calls.at(-1)).toEqual([{ x: 13, y: 13, width: 125, height: 62, scale: 1.25 }, 'source']);
    expect(queries.at(-1)!.media).toBe('(resolution: 1.25dppx)');
  });

  it('is shown once it is told, hidden while something lies over the page, and hidden when it is no longer shown', async () => {
    const bridge = shell();
    function Page() {
      const [lying, setLying] = useState(false);
      const [active, setActive] = useState(true);
      return <>
        <Viewer bridge={bridge} active={active} box={() => at(0, 0, 100, 100)} />
        <Lying open={lying} />
        <button type="button" data-test="lie" onClick={() => setLying(open => !open)}>lie</button>
        <button type="button" data-test="leave" onClick={() => setActive(shown => !shown)}>leave</button>
      </>;
    }
    render(<Page />);
    // Hidden until the shell knows where it lies.
    expect(bridge.viewShow.mock.calls).toEqual([[false, 'source']]);
    drawFrame();
    expect(bridge.viewShow.mock.calls).toEqual([[false, 'source'], [true, 'source']]);
    expect(bridge.viewRect.mock.invocationCallOrder[0]).toBeLessThan(bridge.viewShow.mock.invocationCallOrder[1]);
    fireEvent.click(one('lie'));
    expect(document.body.dataset.overlay).toBe('1');
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
    fireEvent.click(one('lie'));
    expect(document.body.dataset.overlay).toBeUndefined();
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
    // The page is hidden, and shown again.
    const hidden = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
    act(() => { document.dispatchEvent(new Event('visibilitychange')); });
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
    hidden.mockReturnValue('visible');
    act(() => { document.dispatchEvent(new Event('visibilitychange')); });
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
    const shows = bridge.viewShow.mock.calls.length;
    // The studio is left.
    fireEvent.click(one('leave'));
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
    expect(bridge.viewShow.mock.calls.length).toBe(shows + 1);
    // Something that opens while it is not shown asks nothing of the shell.
    fireEvent.click(one('lie'));
    expect(bridge.viewShow.mock.calls.length).toBe(shows + 1);
    fireEvent.click(one('lie'));
    // Shown again: it is told where it lies before it is shown.
    fireEvent.click(one('leave'));
    drawFrame();
    expect(bridge.viewShow.mock.calls.slice(shows + 1)).toEqual([[false, 'source'], [true, 'source']]);
  });

  it('is hidden while a sheet, a picker or the list of commands is open', async () => {
    const bridge = shell();
    render(<Viewer bridge={bridge} active box={() => at(0, 0, 100, 100)} />);
    drawFrame();
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
    const { unmount } = render(<Sheet title="A question" onClose={() => {}}><p>Words</p></Sheet>);
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
    unmount();
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
    render(<EffortPicker effort="high" efforts={['low', 'high']} choice="free" placement="up" onChoose={() => {}} />);
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
    fireEvent.click(one('effort-button'));
    expect(marked('effort-panel')).toHaveLength(1);
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
    fireEvent.click(one('effort-button'));
    expect(marked('effort-panel')).toEqual([]);
    expect(bridge.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
  });

  it('stays shown under a menu that lies elsewhere on the page, and is hidden where the menu or a submenu of it reaches it', async () => {
    const bridge = shell();
    // The menus lie where the test says, by their names; one of which it says nothing lies nowhere, as all do in the DOM of the tests.
    let where: Record<string, DOMRect> = {};
    const asTheTestsHaveIt = Element.prototype.getBoundingClientRect;
    Element.prototype.getBoundingClientRect = function getBoundingClientRect(this: Element) {
      return where[this.getAttribute('aria-label') ?? ''] ?? at(0, 0, 0, 0);
    };
    try {
      // The timeline viewer of the Edit page, and the menu of a clip's retime bar on the timeline beneath it.
      render(<Viewer bridge={bridge} active box={() => at(785, 90, 1178, 372)} />);
      drawFrame();
      expect(bridge.viewShow.mock.calls).toEqual([[false, 'source'], [true, 'source']]);
      const items = [{ id: 'speed', label: 'Change Speed', items: [{ id: 'half', label: '50%' }] }, { id: 'reset', label: 'Reset Clip' }];
      const Menu = ({ label }: { label: string }) => <CoveringMenu menu={{ x: 353, y: 490, label, items }} onClose={() => {}} />;
      where = { Retime: at(353, 490, 461, 590), 'Change Speed': at(461, 300, 800, 420) };
      const menu = render(<Menu label="Retime" />);
      await settle();
      // The menu is open, and holds back the keys of the page; the picture stays, for the menu is 118 pixels under it.
      expect(overlayOpen()).toBe(true);
      expect(document.body.dataset.overlay).toBe('1');
      expect(bridge.viewShow).toHaveBeenCalledTimes(2);
      // Its submenu opens over the viewer's corner: the view is hidden.
      fireEvent.click(one('menu-speed'));
      await settle();
      expect(one('menu-half')).toBeDefined();
      expect(bridge.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
      // The submenu goes: the picture comes back while the menu is still open.
      fireEvent.keyDown(one('menu-half'), { key: 'ArrowLeft' });
      await settle();
      expect(marked('menu-half')).toEqual([]);
      expect(overlayOpen()).toBe(true);
      expect(bridge.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
      expect(bridge.viewShow).toHaveBeenCalledTimes(4);
      menu.unmount();
      expect(overlayOpen()).toBe(false);
      expect(bridge.viewShow).toHaveBeenCalledTimes(4);
      // A menu whose shadow would reach the viewer (within OVERLAY_MARGIN_PX of it) hides the view, and one that just clears it does not.
      where = { Near: at(900, 372 + OVERLAY_MARGIN_PX - 1, 1000, 500), Clear: at(900, 372 + OVERLAY_MARGIN_PX, 1000, 500) };
      const clear = render(<Menu label="Clear" />);
      expect(bridge.viewShow).toHaveBeenCalledTimes(4);
      clear.unmount();
      const near = render(<Menu label="Near" />);
      expect(bridge.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
      near.unmount();
      expect(bridge.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
      // A menu of which it cannot be told where it lies is taken to lie over the viewer, as every menu was.
      const nowhere = render(<Menu label="Nowhere" />);
      expect(bridge.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
      // A sheet over the whole page hides the view wherever a menu lies.
      nowhere.unmount();
      const elsewhere = render(<Menu label="Clear" />);
      expect(bridge.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
      const sheet = render(<Sheet title="A question" onClose={() => {}}><p>Words</p></Sheet>);
      expect(bridge.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
      sheet.unmount();
      expect(bridge.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
      elsewhere.unmount();
    } finally {
      Element.prototype.getBoundingClientRect = asTheTestsHaveIt;
    }
  });
});

describe('the timecode', () => {
  it('counts the frames of a second at 25, 29.97, 60 and 23.976', () => {
    expect(timecode(0, { num: 25, den: 1 })).toBe('00:00:00:00');
    expect(timecode(24, { num: 25, den: 1 })).toBe('00:00:00:24');
    expect(timecode(25, { num: 25, den: 1 })).toBe('00:00:01:00');
    expect(timecode(25 * 3661 + 7, { num: 25, den: 1 })).toBe('01:01:01:07');
    // 29.97 is counted without dropping frames: 30 to a second, from 0 to 29.
    expect(timecode(29, { num: 30000, den: 1001 })).toBe('00:00:00:29');
    expect(timecode(30, { num: 30000, den: 1001 })).toBe('00:00:01:00');
    expect(timecode(30 * 600 + 15, { num: 30000, den: 1001 })).toBe('00:10:00:15');
    expect(timecode(59, { num: 60, den: 1 })).toBe('00:00:00:59');
    expect(timecode(60 * 59 + 1, { num: 60, den: 1 })).toBe('00:00:59:01');
    expect(timecode(23, { num: 24000, den: 1001 })).toBe('00:00:00:23');
    expect(timecode(24 * 3600 * 10, { num: 24000, den: 1001 })).toBe('10:00:00:00');
    expect(timecode(-3, { num: 25, den: 1 })).toBe('00:00:00:00');
  });

  it('writes a rate as an editor does', () => {
    expect([[25, 1], [30000, 1001], [60000, 1001], [24000, 1001], [60, 1], [50, 1]].map(([num, den]) => rateText({ num, den })))
      .toEqual(['25', '29.97', '59.94', '23.976', '60', '50']);
    expect(nominalFps({ num: 30000, den: 1001 })).toBe(30);
    expect(nominalFps({ num: 0, den: 1 })).toBe(25);
  });
});

describe('the studio as a keyboard and a reader know it', () => {
  it('offers the list of tasks in its head where the shell gives a way to show it, and not otherwise', async () => {
    const engine = engineWith(projectOf());
    const copy = new ProjectCopy(engine.bridge);
    const onShowTasks = vi.fn();
    const { rerender } = render(<Studio cwd={'F:\\film'} engine={{ bridge: engine.bridge, copy, native: true }} language="en"
      onShowTasks={onShowTasks} onClose={() => {}} />);
    await settle();
    const shown = one('studio-show-tasks');
    expect(shown.closest('.studio-head')).not.toBeNull();
    expect(shown.getAttribute('aria-label')).toBe('Show the list of tasks');
    fireEvent.click(shown);
    expect(onShowTasks).toHaveBeenCalledOnce();
    rerender(<Studio cwd={'F:\\film'} engine={{ bridge: engine.bridge, copy, native: true }} language="en" onClose={() => {}} />);
    expect(marked('studio-show-tasks')).toEqual([]);
  });

  it('names each page by its tab, which a narrow studio shows by its icon, the tabs scrolling sideways clear of the gear', async () => {
    await studio(engineWith(projectOf(mediaOf('m1'))));
    const tabs = [...document.querySelectorAll<HTMLElement>('[role="tab"]')];
    expect(tabs.map(tab => [tab.getAttribute('aria-label'), tab.title])).toEqual(
      ['Media', 'Cut', 'Edit', 'Fusion', 'Color', 'Photo', 'Fairlight', 'Deliver'].map(name => [name, name]),
    );
    const css = readFileSync('src/studio/Studio.css', 'utf8');
    const pages = blockOf(css, '.studio-pages');
    expect(pages).toContain('justify-content: safe center;');
    expect(pages).toContain('overflow-x: auto;');
    // Settings and shortcuts: 60px, var(--s3) from the right edge.
    expect(pages).toContain('padding-inline: calc(var(--s3) + 60px + var(--s1));');
    expect(css).toMatch(/@container studio \(max-width: 760px\) \{\s*\.studio-pages \{[^}]*\}\s*\.studio-pages button \{[^}]*\}\s*\.studio-pages button span \{\s*display: none;\s*\}/);
    expect(blockOf(css, '.edit-bar')).toContain('flex-wrap: wrap;');
  });

  it('goes from page to page with the arrows, one tab taking the Tab key', async () => {
    const engine = engineWith(projectOf(mediaOf('m1')));
    await studio(engine);
    const tabs = () => [...document.querySelectorAll<HTMLElement>('[role="tab"]')].map(tab => [tab.textContent, tab.tabIndex]);
    expect(tabs()).toEqual([['Media', 0], ['Cut', -1], ['Edit', -1], ['Fusion', -1], ['Color', -1], ['Photo', -1], ['Fairlight', -1], ['Deliver', -1]]);
    one('page-media').focus();
    fireEvent.keyDown(one('page-media'), { key: 'ArrowRight' });
    expect(tabs()).toEqual([['Media', -1], ['Cut', 0], ['Edit', -1], ['Fusion', -1], ['Color', -1], ['Photo', -1], ['Fairlight', -1], ['Deliver', -1]]);
    expect(document.activeElement).toBe(one('page-cut'));
    expect(marked('cut-page')).toHaveLength(1);
    fireEvent.keyDown(one('page-cut'), { key: 'ArrowRight' });
    expect(tabs()).toEqual([['Media', -1], ['Cut', -1], ['Edit', 0], ['Fusion', -1], ['Color', -1], ['Photo', -1], ['Fairlight', -1], ['Deliver', -1]]);
    expect(document.activeElement).toBe(one('page-edit'));
    fireEvent.keyDown(one('page-edit'), { key: 'ArrowRight' });
    // The Fusion page lies between Edit and Color, as in DaVinci Resolve.
    expect(document.activeElement).toBe(one('page-fusion'));
    expect(marked('fusion-page')).toHaveLength(1);
    fireEvent.keyDown(one('page-fusion'), { key: 'ArrowRight' });
    expect(document.activeElement).toBe(one('page-color'));
    expect(marked('color-page')).toHaveLength(1);
    fireEvent.keyDown(one('page-color'), { key: 'ArrowRight' });
    // The Photo page lies after Color, as in DaVinci Resolve 21.
    expect(document.activeElement).toBe(one('page-photo'));
    expect(marked('photo-page')).toHaveLength(1);
    fireEvent.keyDown(one('page-photo'), { key: 'ArrowRight' });
    expect(document.activeElement).toBe(one('page-fairlight'));
    expect(marked('fairlight-page')).toHaveLength(1);
    fireEvent.keyDown(one('page-fairlight'), { key: 'ArrowRight' });
    // The Deliver page is the last, as in DaVinci Resolve.
    expect(document.activeElement).toBe(one('page-deliver'));
    expect(marked('deliver-page')).toHaveLength(1);
    fireEvent.keyDown(one('page-deliver'), { key: 'ArrowRight' });
    expect(document.activeElement).toBe(one('page-media'));
    fireEvent.keyDown(one('page-media'), { key: 'ArrowLeft' });
    expect(document.activeElement).toBe(one('page-deliver'));
    await settle();
    // The arrows of the tabs are not steps of the transport. (The pool of the Cut page, in its
    // thumbnail view, asks for pictures of its media, and the Color page for the LUTs of the library, the albums of the Gallery
    // and how the viewer is zoomed, which only reads it.)
    // The Deliver page reads the render queue, the render presets and the loudness standards, which only reads them.
    expect(engine.asked().filter(([method]) => !['media.thumbnail', 'luts.list', 'gallery.list', 'view.viewport', 'render.queue.list', 'render.presets.list', 'audio.standards']
      .includes(method as string))).toEqual([]);
  });

  it('shows the Deliver page at Ctrl+M, from any page of the studio', async () => {
    const engine = engineWith(projectOf(mediaOf('m1')));
    await studio(engine);
    expect(one('page-media').getAttribute('aria-selected')).toBe('true');
    // M alone, held down, or with other keys beside Ctrl, is not it.
    for (const held of [{}, { ctrlKey: true, shiftKey: true }, { ctrlKey: true, altKey: true }, { ctrlKey: true, repeat: true }]) fireEvent.keyDown(one('studio'), { key: 'm', ...held });
    expect(marked('deliver-page')).toHaveLength(0);
    fireEvent.keyDown(one('studio'), { key: 'm', ctrlKey: true });
    expect(one('page-deliver').getAttribute('aria-selected')).toBe('true');
    expect(marked('deliver-page')).toHaveLength(1);
    fireEvent.click(one('page-edit'));
    expect(marked('deliver-page')).toHaveLength(0);
    fireEvent.keyDown(document.body, { key: 'M', metaKey: true });
    expect(marked('deliver-page')).toHaveLength(1);
    await settle();
  });

  it('shows the Deliver page at Control+M on a Mac, and leaves ⌘M to the system, whose menu minimizes the window with it', async () => {
    vi.stubGlobal('clavilux', { platform: 'darwin' });
    const engine = engineWith(projectOf(mediaOf('m1')));
    await studio(engine);
    for (const held of [{ metaKey: true }, { ctrlKey: true, metaKey: true }]) {
      expect(fireEvent.keyDown(document.body, { key: 'm', ...held })).toBe(true);
    }
    expect(marked('deliver-page')).toHaveLength(0);
    expect(fireEvent.keyDown(document.body, { key: 'M', ctrlKey: true })).toBe(false);
    expect(marked('deliver-page')).toHaveLength(1);
    await settle();
  });

  it('shows the Deliver page on Windows at Ctrl+M, and at M with the Windows key too', async () => {
    vi.stubGlobal('clavilux', { platform: 'win32' });
    const engine = engineWith(projectOf(mediaOf('m1')));
    await studio(engine);
    expect(fireEvent.keyDown(document.body, { key: 'm', metaKey: true })).toBe(false);
    expect(marked('deliver-page')).toHaveLength(1);
    fireEvent.click(one('page-edit'));
    expect(marked('deliver-page')).toHaveLength(0);
    expect(fireEvent.keyDown(document.body, { key: 'M', ctrlKey: true })).toBe(false);
    expect(marked('deliver-page')).toHaveLength(1);
    await settle();
  });

  it('says where the playhead is in timecode, on a bar that the keyboard reaches', async () => {
    const engine = engineWith(projectOf(mediaOf('m1')), { state: stateOf({ frame: 60, last: 249 }) });
    await studio(engine);
    const bar = one('scrubber');
    expect(bar.tabIndex).toBe(0);
    expect(bar.getAttribute('aria-valuetext')).toBe('00:00:02:10');
    expect(bar.getAttribute('aria-valuenow')).toBe('60');
    expect(bar.getAttribute('aria-valuemax')).toBe('249');
    // Its arrows step the transport, as everywhere in the studio.
    press('ArrowRight', {}, bar);
    await settle();
    expect(engine.asked()).toEqual([['transport.step', { monitor: 'source', frames: 1 }]]);
  });

  it('offers a failed proxy to be made again under the list, for the media chosen', async () => {
    const engine = engineWith(projectOf(mediaOf('m1'), mediaOf('m2')));
    await studio(engine);
    engine.notify('media.proxy', { media: 'm2', state: 'failed', message: 'the encoder failed' });
    expect(marked('make-proxy-again')).toEqual([]);
    // The button in the row is for the mouse alone.
    expect((item('m2').querySelector('[data-test="make-again"]') as HTMLElement).tabIndex).toBe(-1);
    fireEvent.click(item('m2'));
    fireEvent.click(one('make-proxy-again'));
    await settle();
    expect(engine.asked()).toEqual([['media.make_proxy', { media: 'm2' }]]);
  });

  it('says why the sound is off: paused, or at another speed', async () => {
    const engine = engineWith(projectOf(mediaOf('m1')), { state: stateOf({ sound: 'off', playing: false }) });
    await studio(engine);
    expect(one('sound').title).toBe('No sound is played while paused.');
    engine.notify('transport.state', stateOf({ sound: 'off', playing: true, speed: 2 }));
    expect(one('sound').title).toBe('The sound plays at normal speed only.');
    expect(one('play').title).toBe('Pause (Space)');
    cleanup();
    await studio(engineWith(projectOf(mediaOf('m1')), { state: stateOf() }), true, zhCN);
    expect(one('play').title).toBe('播放 (空格)');
  });

  it('says how to install the engine in the language of the page, with what the shell said beneath', async () => {
    const engine = engineWith(projectOf(), { open: async () => { throw new Error('This package has no engine of its own. Download it again from the releases of Clavilux.'); } });
    await studio(engine, true, zhCN);
    expect(one('viewer-words').textContent).toBe('还没有安装工作室的引擎。');
    expect(one('viewer-install').textContent).toBe('重新下载 Clavilux 就会带上引擎。如果用的是源代码，请先构建引擎。');
    expect(one('viewer-detail').textContent).toBe('This package has no engine of its own. Download it again from the releases of Clavilux.');
    expect(one('viewer-detail').lang).toBe('en');
  });
});

describe('the playhead that is dragged', () => {
  async function dragged(last = 1000) {
    const engine = engineWith(projectOf(mediaOf('m1')), { state: stateOf({ frame: 0, last }) });
    await studio(engine);
    const bar = one('scrubber');
    bar.getBoundingClientRect = () => ({ left: 0, right: 1000, top: 0, bottom: 18, width: 1000, height: 18, x: 0, y: 0, toJSON() {} }) as DOMRect;
    const seeks = () => engine.asked().filter(([method]) => method === 'transport.seek').map(([, params]) => params);
    return { engine, bar, seeks };
  }

  it('stays where it was let go until the transport is there, without going back meanwhile', async () => {
    const { engine, bar } = await dragged();
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
    act(() => { fireEvent.pointerDown(bar, { clientX: 500, button: 0, pointerId: 1 }); });
    act(() => { fireEvent.pointerUp(bar, { clientX: 600, pointerId: 1 }); });
    expect(one('timecode').textContent).toBe('00:00:24:00');
    // What the transport tells of a seek before is not where the playhead was let go.
    engine.notify('transport.state', stateOf({ frame: 500, exact: false, last: 1000 }));
    expect(one('timecode').textContent).toBe('00:00:24:00');
    expect(one('scrubber').getAttribute('aria-valuenow')).toBe('600');
    engine.notify('transport.state', stateOf({ frame: 600, last: 1000 }));
    expect(one('timecode').textContent).toBe('00:00:24:00');
    engine.notify('transport.state', stateOf({ frame: 601, last: 1000 }));
    expect(one('timecode').textContent).toBe('00:00:24:01');
    // A transport that never tells is followed again after a while.
    act(() => { fireEvent.pointerDown(bar, { clientX: 100, button: 0, pointerId: 1 }); });
    act(() => { fireEvent.pointerUp(bar, { clientX: 100, pointerId: 1 }); });
    expect(one('timecode').textContent).toBe('00:00:04:00');
    act(() => { vi.advanceTimersByTime(1000); });
    expect(one('timecode').textContent).toBe('00:00:24:01');
  });

  it('sends nothing more once the media is unloaded, or the engine ends, while it is dragged', async () => {
    const { engine, bar, seeks } = await dragged();
    act(() => { fireEvent.pointerDown(bar, { clientX: 200, button: 0, pointerId: 1 }); });
    expect(seeks()).toHaveLength(1);
    engine.notify('transport.state', stateOf({ media: null, frame: null, shown: null, last: null, source: null }));
    act(() => { fireEvent.pointerMove(bar, { clientX: 300, pointerId: 1 }); fireEvent.pointerUp(bar, { clientX: 300, pointerId: 1 }); });
    await settle();
    expect(seeks()).toHaveLength(1);
    expect(one('scrubber').dataset.dragging).toBeUndefined();
  });
});

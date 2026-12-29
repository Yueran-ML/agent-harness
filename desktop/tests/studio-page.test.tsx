// @vitest-environment jsdom
/**
 * The studio as a part of the page: its way in among the tasks, the conversation that stays
 * beside it, and the view of the engine, which is hidden as the studio is left and while the
 * settings lie over it.
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import App, { conversationKey, STUDIO_CROWDED_PX, STUDIO_ROOMY_PX } from '../src/app/App';
import { openingStorageKey } from '../src/app/opening';
import type { EngineAnswer, EngineEvent, MigrationReport } from '../src/studio/engine';
import type { Updates } from '../src/useUpdates';
import type { Workspace } from '../src/useWorkspace';
import { gitHubWith, likeABrowser, log, reply, statusOf, user, workspaceWith } from './mounted';

const held = vi.hoisted(() => ({ workspace: null as unknown, github: null as unknown, updates: null as unknown }));
vi.mock('../src/useWorkspace', () => ({ useWorkspace: () => held.workspace }));
vi.mock('../src/useUpdates', () => ({ useUpdates: () => held.updates }));
vi.mock('../src/useGitHub', async original => ({ ...await original<object>(), useGitHub: () => held.github }));
vi.mock('../src/useAssistant', async () => {
  const { noAssistant } = await import('./assistantAside');
  return { useAssistant: () => noAssistant };
});
vi.mock('../src/BackgroundMusic', () => ({
  useBackgroundMusic: () => ({ hasTrack: false, muted: false, setMuted: () => {} }),
  MusicTitlebar: () => null,
  MusicSettings: () => null,
}));

let frames: FrameRequestCallback[] = [];
const drawFrame = () => act(() => { const now = frames; frames = []; for (const callback of now) callback(0); });

const film = {
  id: 'm1', name: 'film.mp4', bin: null, mark_in: null, mark_out: null, path: 'F:/work/film.mp4', identity: { size: 1, modified_us: 0, digest: '0'.repeat(64) },
  facts: { duration: { ticks: 10, scale: 1 }, video: { width: 1920, height: 1080, rate: { num: 25, den: 1 }, codec: 'h264', bits: 8, rotation: 0 }, audio: null },
};
/** What the page asked the transport, but for what it fetches by itself. */
// The choice of HDR on the viewers is sent at each connect (T18), as the project and the state are fetched.
/** What the studio asks of the engine of itself as a project opens and while the user is there, not for what a test does. */
const QUIET = new Set(['project.get', 'transport.state', 'view.display', 'raw.configure', 'app.presence', 'background.pause', 'cache.budget', 'cache.status', 'cache.bands',
  'video.jobs']);
const asked = () => engine.call.mock.calls.filter(([method, params]) => !(method === 'audio.monitor' && Object.keys(params ?? {}).length === 0)).map(([method]) => method).filter(method => !QUIET.has(method));

/** The engine of the studio, as the shell lets the page reach it. */
function shellEngine() {
  const listeners = new Set<(event: EngineEvent) => void>();
  return {
    open: vi.fn(async (cwd: string) => {
      const opened = { session: 1, project: `${cwd}\\.clavilux\\studio`, owned: true, pid: 600, revision: 0 };
      for (const listener of [...listeners]) listener({ kind: 'opened', ...opened });
      return opened;
    }),
    call: vi.fn(async (method: string, _params?: Record<string, unknown>): Promise<EngineAnswer> => (method === 'project.get'
      ? { ok: true, result: { revision: 0, next_id: 2, project: { schema: 6, groups: [], bins: [], next_id: 2, media: [film], timelines: [] } } }
      : method === 'transport.state'
        ? { ok: true, result: { monitor: 'source', media: 'm1', frame: 0, playing: false, speed: 1, exact: true, shown: 0, last: 249, sound: 'off', source: 'original', proxies: true } }
        : { ok: true, result: {} })),
    migrationDuck: vi.fn(async (asked: {session:number;timeline:string;accept:boolean}) => ({ok:true as const,result:{timeline:asked.timeline,duck_prompted:true}})),
    importFiles: vi.fn(async () => ({ ok: true, result: null })),
    viewRect: vi.fn(async () => {}),
    viewShow: vi.fn(async () => {}),
    close: vi.fn(async () => {}),
    onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    /** Tell the page something of the engine, as the shell does. */
    tell: (event: EngineEvent) => act(() => { for (const listener of [...listeners]) listener(event); }),
  };
}

let engine: ReturnType<typeof shellEngine>;
beforeEach(() => {
  likeABrowser();
  frames = [];
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { frames.push(callback); return frames.length; });
  vi.stubGlobal('cancelAnimationFrame', () => {});
  held.github = gitHubWith();
  held.updates = { about: null, found: null, asking: false, checkNow: vi.fn() } satisfies Updates;
  localStorage.clear();
  localStorage.setItem(openingStorageKey, 'seen');
  engine = shellEngine();
  vi.stubGlobal('clavilux', { notify: vi.fn(async () => {}), setTheme: vi.fn(async () => {}), engine });
  // A window with room for the conversation beside the studio.
  vi.stubGlobal('innerWidth', 1440);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
  delete document.documentElement.dataset.theme;
  delete document.documentElement.dataset.size;
});

const settle = async () => { await act(async () => { for (let at = 0; at < 10; at += 1) await new Promise(resolve => setTimeout(resolve, 0)); }); };
const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => {
  const [found, ...more] = marked(name);
  if (!found || more.length > 0) throw new Error(`There is not exactly one "${name}" on the page.`);
  return found;
};
const shell = () => document.querySelector<HTMLElement>('.shell')!;
const task = (given: Partial<Workspace> = {}) => workspaceWith({ events: log(user('Cut the film.'), reply('Gladly.')), ...given });

function page(workspace: Workspace) {
  held.workspace = workspace;
  const drawn = render(<App />);
  return { now(next: Workspace) { held.workspace = next; drawn.rerender(<App />); } };
}

describe('the studio in the page', () => {
  it('is opened among the tasks for the folder of the project, beside the conversation', async () => {
    page(task());
    expect(one('open-studio').textContent).toBe('Studio');
    expect(one('open-studio').getAttribute('aria-pressed')).toBe('false');
    fireEvent.click(one('open-studio'));
    await settle();
    expect(engine.open).toHaveBeenCalledWith('F:\\work');
    expect(marked('studio')).toHaveLength(1);
    expect(shell().dataset.studio).toBe('');
    expect(one('open-studio').getAttribute('aria-pressed')).toBe('true');
    // The conversation stays, and can be written to.
    expect(marked('composer')).toHaveLength(1);
    // The keyboard is the studio's, for its keys.
    expect(document.activeElement).toBe(one('studio'));
    drawFrame();
    expect(engine.viewRect).toHaveBeenCalledTimes(1);
    expect(engine.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
  });

  it('is greyed outside Windows and macOS, says why when chosen by mouse or keyboard, and opens nothing', async () => {
    const said = 'The editing studio runs only on Windows and macOS.';
    for (const platform of ['linux', 'freebsd']) {
      vi.stubGlobal('clavilux', { notify: vi.fn(async () => {}), setTheme: vi.fn(async () => {}), onFullScreen: () => () => {}, engine, platform });
      page(task());
      const way = one('open-studio');
      expect(way.textContent).toBe('Studio');
      expect(way.getAttribute('aria-disabled')).toBe('true');
      expect(way.getAttribute('aria-pressed')).toBeNull();
      expect(way.title).toBe(said);
      expect(marked('studio-not-here')).toEqual([]);
      fireEvent.click(way);
      await settle();
      expect(one('studio-not-here').textContent).toBe(said);
      expect(way.getAttribute('aria-describedby')).toBe('studio-not-here');
      expect(marked('studio')).toEqual([]);
      expect(shell().dataset.studio).toBeUndefined();
      expect(engine.open).not.toHaveBeenCalled();
      expect(engine.viewShow).not.toHaveBeenCalled();
      // The keyboard reaches it, and is told the same; leaving it puts the words away.
      fireEvent.blur(way);
      expect(marked('studio-not-here')).toEqual([]);
      way.focus();
      expect(document.activeElement).toBe(way);
      fireEvent.keyDown(way, { key: 'Enter' });
      fireEvent.click(way);
      expect(one('studio-not-here').textContent).toBe(said);
      expect(engine.open).not.toHaveBeenCalled();
      cleanup();
    }
    // On Windows and macOS the way in is the studio's.
    for (const platform of ['win32', 'darwin']) {
      vi.stubGlobal('clavilux', { notify: vi.fn(async () => {}), setTheme: vi.fn(async () => {}), onFullScreen: () => () => {}, engine, platform });
      page(task());
      expect(one('open-studio').getAttribute('aria-disabled')).toBeNull();
      expect(one('open-studio').title).toBe('');
      fireEvent.click(one('open-studio'));
      await settle();
      expect(engine.open).toHaveBeenLastCalledWith('F:\\work');
      expect(marked('studio')).toHaveLength(1);
      expect(marked('studio-not-here')).toEqual([]);
      cleanup();
    }
  });

  it('says outside Windows and macOS, in Chinese too, where the studio runs', async () => {
    vi.stubGlobal('clavilux', { notify: vi.fn(async () => {}), setTheme: vi.fn(async () => {}), onFullScreen: () => () => {}, engine, platform: 'linux' });
    localStorage.setItem('clavilux-language', 'zh');
    page(task());
    fireEvent.click(one('open-studio'));
    expect(one('studio-not-here').textContent).toBe('剪辑工作室只支持 Windows 和 macOS。');
  });

  it('hides the view while the settings lie over it, and as it is left, and keeps the engine open', async () => {
    page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    drawFrame();
    fireEvent.click(one('open-settings'));
    expect(engine.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
    fireEvent(document.querySelector('dialog')!, new Event('cancel'));
    expect(marked('studio')).toHaveLength(1);
    expect(engine.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
    fireEvent.click(one('close-studio'));
    expect(marked('studio')).toEqual([]);
    expect(shell().dataset.studio).toBeUndefined();
    expect(engine.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
    expect(engine.close).not.toHaveBeenCalled();
    // Opened again: the shell keeps the engine, and is told where the viewer lies before it shows.
    fireEvent.click(one('open-studio'));
    await settle();
    expect(engine.open).toHaveBeenCalledTimes(2);
    expect(engine.viewShow.mock.calls.at(-1)).toEqual([false, 'source']);
    drawFrame();
    expect(engine.viewShow.mock.calls.at(-1)).toEqual([true, 'source']);
  });

  it('hides both views of the Edit page while the settings lie over them, and as the studio is left', async () => {
    page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    fireEvent.click(one('page-edit'));
    await settle();
    drawFrame();
    const shown = () => Object.fromEntries((['source', 'timeline'] as const).map(monitor => [monitor, (engine.viewShow.mock.calls as unknown as [boolean, string][]).filter(([, which]) => which === monitor).at(-1)?.[0]]));
    expect(shown()).toEqual({ source: true, timeline: true });
    fireEvent.click(one('open-settings'));
    expect(shown()).toEqual({ source: false, timeline: false });
    fireEvent(document.querySelector('dialog')!, new Event('cancel'));
    expect(shown()).toEqual({ source: true, timeline: true });
    fireEvent.click(one('close-studio'));
    expect(shown()).toEqual({ source: false, timeline: false });
  });

  it('hides the view while the list of commands or a panel over the page is open', async () => {
    const hello = { protocol: 1, server: { name: 'clavilux', version: '0.1.0' }, cwd: 'F:\\work', commands: [{ name: 'compact', summary: '' }] };
    page(task({ hello }));
    fireEvent.click(one('open-studio'));
    await settle();
    drawFrame();
    const last = () => engine.viewShow.mock.calls.at(-1);
    fireEvent.change(one('composer'), { target: { value: '/' } });
    expect(marked('commands')).toHaveLength(1);
    expect(last()).toEqual([false, 'source']);
    fireEvent.change(one('composer'), { target: { value: '' } });
    expect(last()).toEqual([true, 'source']);
    // The panel beside the conversation lies over the page only in a narrow window.
    const closePanel = () => fireEvent.click(one('inspector').querySelector('[aria-label="Close"]')!);
    fireEvent.click(one('show-details'));
    expect(marked('inspector')).toHaveLength(1);
    expect(last()).toEqual([true, 'source']);
    closePanel();
    vi.stubGlobal('matchMedia', (media: string) => ({ matches: media === '(max-width: 1120px)', media, addEventListener() {}, removeEventListener() {} }));
    fireEvent.click(one('show-details'));
    expect(last()).toEqual([false, 'source']);
    closePanel();
    expect(marked('inspector')).toEqual([]);
    expect(last()).toEqual([true, 'source']);
  });

  it('is left, and its engine closed, as the app goes to another folder', async () => {
    const drawn = page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    const other = { protocol: 1, server: { name: 'clavilux', version: '0.1.0' }, cwd: 'F:\\other', commands: [] };
    // The service of the other folder starts: for a moment it has said nothing.
    drawn.now(task({ hello: null, folder: 'F:\\other', loading: true, connected: false }));
    drawn.now(task({ hello: other, folder: 'F:\\other' }));
    await settle();
    expect(marked('studio')).toEqual([]);
    expect(one('open-studio').getAttribute('aria-pressed')).toBe('false');
    expect(engine.close).toHaveBeenCalledOnce();
    // The studio of the other folder opens its project in an engine of its own.
    fireEvent.click(one('open-studio'));
    await settle();
    expect(engine.open.mock.calls.map(([cwd]) => cwd)).toEqual(['F:\\work', 'F:\\other']);
    drawn.now(task({ hello: other, folder: 'F:\\other' }));
    await settle();
    expect(engine.close).toHaveBeenCalledOnce();
  });

  it('stays while the service starts again in the same folder', async () => {
    const drawn = page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    // Another model of another service, or a restart: the service is started again.
    drawn.now(task({ hello: null, loading: true, connected: false }));
    expect(marked('studio')).toHaveLength(1);
    expect(one('open-studio').getAttribute('aria-pressed')).toBe('true');
    drawn.now(task());
    await settle();
    expect(marked('studio')).toHaveLength(1);
    expect(engine.open).toHaveBeenCalledOnce();
    expect(engine.close).not.toHaveBeenCalled();
  });

  it('is left in a chat, which offers none, and its engine is kept for the folder', async () => {
    const drawn = page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    drawn.now(task({ chat: true, hello: null }));
    expect(marked('studio')).toEqual([]);
    expect(marked('open-studio')).toEqual([]);
    drawn.now(task());
    await settle();
    expect(marked('studio')).toEqual([]);
    expect(engine.close).not.toHaveBeenCalled();
  });

  it('reveals pending consent without accepting a shortcut behind the collapsed conversation', async () => {
    const workspace = task({ status: statusOf({ status: 'running' }) });
    const view = page(workspace);
    fireEvent.click(one('open-studio'));
    await settle();
    fireEvent.click(one('toggle-conversation'));
    view.now({ ...workspace, approval: {
      requestId: 1, session_id: 's-1', call_id: 'c-1', tool: 'bash', target: 'npm test',
      summary: 'Run tests.', reason: 'Needs consent', standing: null,
    } });
    await act(async () => { await new Promise(resolve => setTimeout(resolve, 550)); });
    fireEvent.keyDown(document.body, { key: 'Enter', ctrlKey: true });
    expect(workspace.answer).not.toHaveBeenCalled();
    expect(shell().dataset.conversation).toBe('hidden');
    fireEvent.click(one('studio-awaiting-consent'));
    expect(shell().dataset.conversation).toBeUndefined();
    expect(one('consent-target').textContent).toBe('npm test');
  });

  it('puts the conversation away and brings it back, by its button and by Ctrl+Shift+B, and remembers it', async () => {
    page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    expect(shell().dataset.conversation).toBeUndefined();
    expect(one('toggle-conversation').getAttribute('aria-label')).toBe('Hide the conversation');
    expect(one('toggle-conversation').title).toBe('Hide the conversation (Ctrl+Shift+B)');
    fireEvent.click(one('toggle-conversation'));
    expect(shell().dataset.conversation).toBe('hidden');
    expect(localStorage.getItem(conversationKey)).toBe('hidden');
    expect(one('toggle-conversation').getAttribute('aria-label')).toBe('Show the conversation');
    expect(fireEvent.keyDown(document.body, { key: 'B', ctrlKey: true, shiftKey: true })).toBe(false);
    expect(shell().dataset.conversation).toBeUndefined();
    expect(localStorage.getItem(conversationKey)).toBe('shown');
    // Ctrl+B belongs to the editor in Studio.
    fireEvent.keyDown(document.body, { key: 'b', ctrlKey: true });
    expect(marked('sidebar')).toHaveLength(1);
    fireEvent.click(one('sidebar').querySelector('[aria-label="Hide the list of tasks"]')!);
    expect(marked('sidebar')).toEqual([]);
    expect(shell().dataset.conversation).toBeUndefined();
    fireEvent.click(one('show-tasks'));
    // Put away, the choice holds the next time the studio opens.
    fireEvent.click(one('toggle-conversation'));
    fireEvent.click(one('close-studio'));
    expect(shell().dataset.conversation).toBeUndefined();
    fireEvent.click(one('open-studio'));
    await settle();
    expect(shell().dataset.conversation).toBe('hidden');
  });

  it('leaves Control+Shift+B to the field of the conversation on macOS, where Control edits the text, and takes ⇧⌘B there', async () => {
    vi.stubGlobal('clavilux', { notify: vi.fn(async () => {}), setTheme: vi.fn(async () => {}), onFullScreen: () => () => {}, engine, platform: 'darwin' });
    page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    expect(fireEvent.keyDown(one('composer'), { key: 'B', ctrlKey: true, shiftKey: true })).toBe(true);
    expect(shell().dataset.conversation).toBeUndefined();
    expect(fireEvent.keyDown(one('composer'), { key: 'B', metaKey: true, shiftKey: true })).toBe(false);
    expect(shell().dataset.conversation).toBe('hidden');
    // In the studio, where nothing is written into, Control+Shift+B is the window's.
    expect(fireEvent.keyDown(one('studio'), { key: 'B', ctrlKey: true, shiftKey: true })).toBe(false);
    expect(shell().dataset.conversation).toBeUndefined();
  });

  it('takes Control+Shift+B on macOS in a check box, a slider, a list and a field of a colour, which type no text, as it takes Ctrl+Shift+B on Windows', async () => {
    vi.stubGlobal('clavilux', { notify: vi.fn(async () => {}), setTheme: vi.fn(async () => {}), onFullScreen: () => () => {}, engine, platform: 'darwin' });
    page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    const place = document.body.appendChild(document.createElement('div'));
    onTestFinished(() => { place.remove(); });
    const [box, slider, colour] = ['checkbox', 'range', 'color'].map(type => place.appendChild(Object.assign(document.createElement('input'), { type })));
    const list = place.appendChild(document.createElement('select'));
    // Each Control+Shift+B hides the conversation or shows it again.
    expect(fireEvent.keyDown(box, { key: 'B', ctrlKey: true, shiftKey: true })).toBe(false);
    expect(shell().dataset.conversation).toBe('hidden');
    expect(fireEvent.keyDown(slider, { key: 'B', ctrlKey: true, shiftKey: true })).toBe(false);
    expect(shell().dataset.conversation).toBeUndefined();
    expect(fireEvent.keyDown(list, { key: 'B', ctrlKey: true, shiftKey: true })).toBe(false);
    expect(shell().dataset.conversation).toBe('hidden');
    expect(fireEvent.keyDown(colour, { key: 'B', ctrlKey: true, shiftKey: true })).toBe(false);
    expect(shell().dataset.conversation).toBeUndefined();
  });

  it('takes Ctrl+Shift+B in the field of the conversation too on Windows', async () => {
    vi.stubGlobal('clavilux', { notify: vi.fn(async () => {}), setTheme: vi.fn(async () => {}), onFullScreen: () => () => {}, engine, platform: 'win32' });
    page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    expect(fireEvent.keyDown(one('composer'), { key: 'B', ctrlKey: true, shiftKey: true })).toBe(false);
    expect(shell().dataset.conversation).toBe('hidden');
  });

  it('lets the agent use the tools of video from the head of the conversation beside it, and starts the service again at rest', async () => {
    const videoTools = vi.fn(async () => ({ on: false, now: false }));
    const setVideoTools = vi.fn(async (on: boolean) => ({ on, now: false }));
    vi.stubGlobal('clavilux', { notify: vi.fn(async () => {}), setTheme: vi.fn(async () => {}), engine, videoTools, setVideoTools });
    const workspace = task();
    page(workspace);
    await settle();
    // Without the studio the head of the conversation has no such button.
    expect(marked('video-tools')).toEqual([]);
    fireEvent.click(one('open-studio'));
    await settle();
    expect(one('video-tools').getAttribute('aria-pressed')).toBe('false');
    expect(one('video-tools').getAttribute('aria-label')).toBe('Let the agent use the video tools');
    expect(one('video-tools').title).toBe('Let the agent use the video tools\nEnabling these tools can add about 50,000 tokens of tool definitions to the model context.');
    await act(async () => { fireEvent.click(one('video-tools')); });
    expect(setVideoTools.mock.calls).toEqual([[true]]);
    expect(workspace.reconnect).toHaveBeenCalledTimes(1);
    // Until the service has started again, the button says that the choice waits for that.
    expect(one('video-tools').getAttribute('aria-pressed')).toBe('false');
    expect(one('video-tools').querySelector('[role="status"]')?.textContent).toBe('!');
    expect(one('video-tools').title).toBe('Let the agent use the video tools\nEnabling these tools can add about 50,000 tokens of tool definitions to the model context.\nThe service of the project has them from its next start.');
  });

  it('cuts no turn off for the tools of video: the choice waits for the next start', async () => {
    const setVideoTools = vi.fn(async (on: boolean) => ({ on, now: false }));
    vi.stubGlobal('clavilux', { notify: vi.fn(async () => {}), setTheme: vi.fn(async () => {}), engine, videoTools: vi.fn(async () => ({ on: false, now: false })), setVideoTools });
    const workspace = task({ status: statusOf({ status: 'running' }) });
    page(workspace);
    fireEvent.click(one('open-studio'));
    await settle();
    await act(async () => { fireEvent.click(one('video-tools')); });
    expect((one('video-tools') as HTMLButtonElement).disabled).toBe(true);
    expect(setVideoTools.mock.calls).toEqual([]);
    expect(workspace.reconnect).not.toHaveBeenCalled();
    expect(marked('confirm-leave')).toEqual([]);
  });

  it('offers the list of tasks in the head of the studio where it and the conversation are both put away', async () => {
    page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    fireEvent.click(one('sidebar').querySelector('[aria-label="Hide the list of tasks"]')!);
    expect(marked('sidebar')).toEqual([]);
    // The conversation has the button while it is shown.
    expect(marked('studio-show-tasks')).toEqual([]);
    fireEvent.click(one('toggle-conversation'));
    expect(shell().dataset.conversation).toBe('hidden');
    fireEvent.click(one('studio-show-tasks'));
    expect(marked('sidebar')).toHaveLength(1);
    expect(marked('studio-show-tasks')).toEqual([]);
  });

  it('puts the conversation away as it opens in a narrow window, whatever was chosen', async () => {
    vi.stubGlobal('innerWidth', STUDIO_ROOMY_PX - 1);
    localStorage.setItem(conversationKey, 'shown');
    page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    expect(shell().dataset.conversation).toBe('hidden');
    // Ctrl+Shift+B does nothing where the studio is not shown.
    fireEvent.click(one('close-studio'));
    expect(fireEvent.keyDown(document.body, { key: 'B', ctrlKey: true, shiftKey: true })).toBe(true);
  });

  it('puts the list of tasks away where the conversation is shown beside the studio in a crowded window, and lets it come back', async () => {
    page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    expect(marked('sidebar')).toHaveLength(1);
    // Made narrower, the window has no room for all three.
    vi.stubGlobal('innerWidth', STUDIO_CROWDED_PX - 1);
    act(() => { window.dispatchEvent(new Event('resize')); });
    expect(marked('sidebar')).toEqual([]);
    expect(shell().dataset.sidebar).toBe('hidden');
    // Its button brings it back, and it stays until the window changes again.
    fireEvent.click(document.querySelector<HTMLElement>('.topbar [aria-label="Show the list of tasks"]')!);
    expect(marked('sidebar')).toHaveLength(1);
    // With the conversation put away there is room, and nothing is put away.
    fireEvent.click(one('toggle-conversation'));
    act(() => { window.dispatchEvent(new Event('resize')); });
    expect(marked('sidebar')).toHaveLength(1);
    // Shown again in the crowded window, the conversation takes the place of the tasks.
    fireEvent.click(one('toggle-conversation'));
    expect(marked('sidebar')).toEqual([]);
  });

  it('gives the field the keyboard again as the studio is left', async () => {
    page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    expect(document.activeElement).toBe(one('studio'));
    // Left from among the tasks, where the button keeps the keyboard otherwise.
    one('open-studio').focus();
    fireEvent.click(one('open-studio'));
    expect(document.activeElement).toBe(one('composer'));
  });

  it('takes its keys while the panel over the page in a narrow window is closed, and none while it is open', async () => {
    vi.stubGlobal('matchMedia', (media: string) => ({ matches: media === '(max-width: 1120px)', media, addEventListener() {}, removeEventListener() {} }));
    page(task());
    fireEvent.click(one('open-studio'));
    await settle();
    fireEvent.keyDown(document.body, { key: 'l' });
    await settle();
    expect(asked()).toEqual(['transport.play']);
    fireEvent.click(one('show-details'));
    expect(document.body.dataset.overlay).toBe('1');
    fireEvent.keyDown(document.body, { key: 'k' });
    fireEvent.click(one('inspector').querySelector('[aria-label="Close"]')!);
    expect(document.body.dataset.overlay).toBeUndefined();
    fireEvent.keyDown(document.body, { key: 'k' });
    await settle();
    expect(asked()).toEqual(['transport.play', 'transport.pause']);
  });

  it('leaves the keys of the conversation to it', async () => {
    page(task({ sessions: [{ id: 's-1', modified_ms: Date.now(), first_input: 'Cut the film.' }, { id: 's-2', modified_ms: Date.now(), first_input: 'Other.' }] }));
    fireEvent.click(one('open-studio'));
    await settle();
    const [, other] = marked('task');
    other.focus();
    fireEvent.keyDown(other, { key: ' ' });
    fireEvent.keyDown(one('show-details'), { key: 'End' });
    fireEvent.keyDown(one('composer'), { key: 'l' });
    await settle();
    expect(asked()).toEqual([]);
  });
});

describe('the old projects of the folder, as the studio opens', () => {
  const migrated = (migrations: MigrationReport[], error: string | null = null, session = 1): EngineEvent => ({ kind: 'migrated', session, migrations, error });
  const reports: MigrationReport[] = [
    { source: 'F:/work/film', timeline: 't3', dropped: ['speech ducking comes with Fairlight in phase 3'], warnings: [] },
    { source: 'F:/work/trip', timeline: 't4', dropped: [], warnings: ['migration committed; analysis/story: no transcript'] },
    { source: 'F:/work/talk', error: 'cannot migrate F:/work/talk: legacy source a1 changed since import' },
  ];
  async function opened() {
    page(task());
    fireEvent.click(one('open-studio'));
    await settle();
  }

  it('answers the per-timeline duck prompt through the current Studio session bridge',async()=>{
    await opened();engine.tell(migrated([{source:'F:/work/old',timeline:'t3',dropped:['duck: omitted'],existing:true,duck_pending:true}]));
    const prompt=document.querySelector('[data-duck-timeline="t3"]')!;
    fireEvent.click(prompt.querySelector('button')!);await settle();
    expect(engine.migrationDuck).toHaveBeenCalledWith({session:1,timeline:'t3',accept:true});
    expect(document.querySelector('[data-duck-timeline="t3"]')).toBeNull();
  });

  it('says once which became timelines and that their files are kept, and what each left out in its details', async () => {
    await opened();
    expect(marked('migration-banner')).toEqual([]);
    engine.tell(migrated(reports));
    expect(one('migration-done').textContent).toBe('2 old projects became timelines: film, trip. Their files are kept as they were.');
    expect(one('migration-failed').textContent).toBe('An old project could not be migrated. Its files are untouched.');
    expect(marked('migration-details')).toEqual([]);
    fireEvent.click(one('migration-toggle'));
    const details = one('migration-details');
    const film = details.querySelector<HTMLElement>('[data-source="F:/work/film"]')!;
    expect(film.textContent).toContain('film');
    expect(film.textContent).toContain('Left out');
    expect(film.textContent).toContain('speech ducking comes with Fairlight in phase 3');
    const trip = details.querySelector<HTMLElement>('[data-source="F:/work/trip"]')!;
    expect(trip.textContent).not.toContain('Left out');
    expect(trip.textContent).toContain('migration committed; analysis/story: no transcript');
    const talk = details.querySelector<HTMLElement>('[data-failed="true"]')!;
    expect(talk.textContent).toContain('Not migrated');
    expect(talk.textContent).toContain('Cannot migrate F:/work/talk: legacy source a1 changed since import.');
    expect(one('migration-toggle').getAttribute('aria-expanded')).toBe('true');
    // It lies over nothing: the view of the source monitor stays shown.
    expect(document.body.dataset.overlay).toBeUndefined();
    // Put away, it is not said again, also when the studio is left and opened again.
    fireEvent.click(one('migration-close'));
    expect(marked('migration-banner')).toEqual([]);
    fireEvent.click(one('close-studio'));
    fireEvent.click(one('open-studio'));
    await settle();
    expect(marked('migration-banner')).toEqual([]);
  });

  it('names a timeline as the project has it, and is kept while the studio is left before it is told', async () => {
    engine.call.mockImplementation(async (method: string): Promise<EngineAnswer> => (method === 'project.get'
      ? { ok: true, result: { revision: 1, next_id: 5, project: { schema: 6, groups: [], bins: [], next_id: 5, media: [film], timelines: [
        { id: 't3', name: 'Film (old)', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000, tracks: [],
          grade: { nodes: [], links: [{ from: 'source', to: 'output', kind: 'rgb', input: 0 }] } },
      ] } } }
      : { ok: true, result: {} }));
    await opened();
    fireEvent.click(one('close-studio'));
    engine.tell(migrated([reports[0]]));
    fireEvent.click(one('open-studio'));
    await settle();
    expect(one('migration-done').textContent).toBe('An old project became a timeline: Film (old). Its files are kept as they were.');
    expect(marked('migration-failed')).toEqual([]);
  });

  it('names three timelines in its sentence and counts the rest, and tells apart two reports of one folder', async () => {
    const failing = vi.spyOn(console, 'error');
    await opened();
    const many = ['a', 'b', 'c', 'd', 'e'].map(name => ({ source: `F:/work/${name}`, dropped: [], warnings: [] }));
    engine.tell(migrated([...many, { source: 'F:/work/x', error: 'first' }, { source: 'F:/work/x', error: 'again' }]));
    expect(one('migration-done').textContent).toBe('5 old projects became timelines: a, b, c, and 2 more. Their files are kept as they were.');
    fireEvent.click(one('migration-toggle'));
    expect(one('migration-details').querySelectorAll('li[data-source]')).toHaveLength(7);
    expect(failing.mock.calls.filter(([said]) => String(said).includes('same key'))).toEqual([]);
  });

  it('says nothing where there was nothing to say, or of an engine that was open before', async () => {
    await opened();
    engine.tell(migrated([]));
    expect(marked('migration-banner')).toEqual([]);
    engine.tell(migrated(reports, null, 0));
    expect(marked('migration-banner')).toEqual([]);
  });

  it('says where the old projects could not be looked at, and the studio works on', async () => {
    await opened();
    engine.tell(migrated([], 'another client is migrating this Studio project; try again later'));
    expect(one('migration-error').textContent).toBe('The old projects in this folder could not be looked at.');
    expect(one('migration-banner').textContent).toContain('Another client is migrating this Studio project; try again later.');
    expect(marked('migration-toggle')).toEqual([]);
    fireEvent.keyDown(document.body, { key: 'l' });
    await settle();
    expect(asked()).toEqual(['transport.play']);
  });

  it('is said in Chinese', async () => {
    localStorage.setItem('clavilux-language', 'zh');
    await opened();
    engine.tell(migrated(reports));
    expect(one('migration-done').textContent).toBe('已把 2 个旧工程转成时间线：film、trip。旧文件原样保留。');
    expect(one('migration-failed').textContent).toBe('有 1 个旧工程没能迁移，它们的文件没有改动。');
    expect(one('migration-toggle').textContent).toBe('详情');
  });
});

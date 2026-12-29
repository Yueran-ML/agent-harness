// @vitest-environment jsdom
/**
 * The page as a whole, with a workspace that the test holds in its hand: what one part of
 * the page does to another, and what the page asks of the workspace.
 *
 * The film of the opening and the music are parts of their own and are not drawn here.
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import App from '../src/app/App';
import { openingStorageKey } from '../src/app/opening';
import { LEAST_ROOM } from '../src/app/room';
import type { Listed } from '../src/key/form';
import type { SessionEvent } from '../src/protocol';
import { sizeStorageKey } from '../src/size';
import { projectEvents } from '../src/state';
import { themeStorageKey } from '../src/themes';
import type { Updates } from '../src/useUpdates';
import type { PendingApproval, Workspace } from '../src/useWorkspace';
import {
  begin, end, failed, gitHubWith, header, likeABrowser, log, reply, service, standing, statusOf, user, workspaceWith,
} from './mounted';

const held = vi.hoisted(() => ({
  workspace: null as unknown, github: null as unknown, updates: null as unknown,
  /** Whether the page last said that the application is to look for newer versions by itself. */
  checking: null as boolean | null,
}));
vi.mock('../src/useWorkspace', () => ({ useWorkspace: () => held.workspace }));
vi.mock('../src/useUpdates', () => ({
  useUpdates: (checking: boolean) => {
    held.checking = checking;
    return held.updates;
  },
}));
vi.mock('../src/useGitHub', async original => ({ ...await original<object>(), useGitHub: () => held.github }));
// The assistants in Feishu and in WeCom are tried in page-assistant.test.tsx.
vi.mock('../src/useAssistant', async () => {
  const { noAssistant } = await import('./assistantAside');
  return { useAssistant: () => noAssistant };
});
vi.mock('../src/BackgroundMusic', () => ({
  useBackgroundMusic: () => ({ hasTrack: false, muted: false, setMuted: () => {} }),
  MusicTitlebar: () => null,
  MusicSettings: () => null,
}));
vi.mock('../src/StartupVideo', async () => {
  const { createElement } = await import('react');
  return {
    // In the place of the film stands a button that ends it.
    StartupVideo: ({ onComplete }: { onComplete: () => void }) =>
      createElement('button', { type: 'button', 'data-test': 'opening', onClick: onComplete }, 'The opening'),
  };
});

/** What the page knows of newer versions of the application: nothing, unless a test says otherwise. */
const updatesWith = (given: Partial<Updates> = {}): Updates => ({ about: null, found: null, asking: false, checkNow: vi.fn(), ...given });

beforeEach(() => {
  likeABrowser();
  held.github = gitHubWith();
  held.updates = updatesWith();
  held.checking = null;
  localStorage.clear();
  // A start that has had its opening: the page is there at once.
  localStorage.setItem(openingStorageKey, 'seen');
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  localStorage.clear();
  delete document.documentElement.dataset.theme;
  delete document.documentElement.dataset.size;
});

/** Draw the page of a workspace. `now` shows the page what the workspace has become since. */
function page(workspace: Workspace) {
  held.workspace = workspace;
  const drawn = render(<App />);
  return {
    now(next: Workspace) {
      held.workspace = next;
      drawn.rerender(<App />);
    },
    unmount: drawn.unmount,
  };
}

const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => {
  const [found, ...more] = marked(name);
  if (!found || more.length > 0) throw new Error(`There is not exactly one "${name}" on the page.`);
  return found;
};
/** The button that says these words, and no other. */
const button = (says: string, within: ParentNode = document) => {
  const found = [...within.querySelectorAll('button')].filter(each => each.textContent === says);
  if (found.length !== 1) throw new Error(`There is not exactly one button that says "${says}".`);
  return found[0];
};
/** The sheet that is on top, or null where none is open. */
const sheet = () => [...document.querySelectorAll('dialog')].at(-1) ?? null;
const box = () => one('composer') as HTMLTextAreaElement;
const write = (text: string) => { fireEvent.change(box(), { target: { value: text } }); };
const enter = async () => { await act(async () => { fireEvent.keyDown(box(), { key: 'Enter' }); }); };
const hint = () => one('composer-hint').textContent;
/** Press a key with Ctrl held down, anywhere on the page. Whether the page took the key. */
const chord = (key: string, held: KeyboardEventInit = { ctrlKey: true }) => !fireEvent.keyDown(document.body, { key, ...held });
const called = (fn: unknown) => vi.mocked(fn as (...given: unknown[]) => unknown).mock.calls;

const keysIdle = 'Enter sends. Shift+Enter starts a new line. A slash opens the commands.';
const back = 'What you had sent was not read. It is back in the field.';
const tasks = [
  { id: 's-1', modified_ms: Date.now() - 60_000, first_input: 'Fix the parser.' },
  { id: 's-2', modified_ms: Date.now() - 3 * 3_600_000, first_input: 'Write the notes.' },
];
const able = {
  protocol: 1, server: { name: 'clavilux', version: '0.1.0' }, cwd: 'F:\\work',
  commands: [{ name: 'compact', summary: '' }, { name: 'model', summary: '' }, { name: 'permissions', summary: '' }],
};
/** What was said in the first task, and the same with a second turn under way. */
const said = log(begin(1), user('Fix the parser.'), reply('It is fixed.'), end(1));
const working = log(begin(1), user('Fix the parser.'), reply('It is fixed.'), end(1), begin(2), user('Now the tests.'));
const atWork = statusOf({ status: 'running' });
const entry = (words: string, source: string) => ({ source, message: { role: 'user', content: [{ type: 'text', text: words }] } });

/** The first task of a project with two, at rest unless a test says otherwise. */
const first = (given: Partial<Workspace> = {}) => workspaceWith({ sessions: tasks, events: said, hello: able, ...given });
/** The first task with its second turn under way. */
const firstAtWork = (given: Partial<Workspace> = {}) => first({ events: working, status: atWork, ...given });
/** A workspace once another task is shown in it. */
const inTask = (workspace: Workspace, id: string, events: SessionEvent[] = []): Workspace => ({
  ...workspace, sessionId: id, events, projection: projectEvents(events, false), openedAt: events.length,
  status: statusOf({ session_id: id }),
});
const asked = (given: Partial<PendingApproval> = {}): PendingApproval => ({
  requestId: 7, session_id: 's-1', call_id: 'c-1', tool: 'bash', summary: 'Run a command.',
  reason: 'The command is not among those that run without a question.',
  target: 'npm test', standing: null, ...given,
});

describe('what is written and not sent', () => {
  it('is kept with its task', () => {
    const task = first();
    const { now } = page(task);
    write('Now the tests.');
    fireEvent.click(marked('task')[1]);
    expect(called(task.openSession)).toEqual([['s-2']]);
    const other = inTask(task, 's-2');
    now(other);
    expect(box().value).toBe('');
    write('Shorter, please.');
    now(task);
    expect(box().value).toBe('Now the tests.');
    expect(hint()).toBe(keysIdle);
    now(other);
    expect(box().value).toBe('Shorter, please.');
  });

  it('is forgotten once it was taken, and stays where it was not', async () => {
    const task = first();
    task.send = vi.fn(async () => false);
    const { now } = page(task);
    write('Now the tests.');
    await enter();
    expect(called(task.send)).toEqual([['Now the tests.', false]]);
    expect(box().value).toBe('Now the tests.');
    const taking = { ...task, send: vi.fn(async () => true) };
    now(taking);
    await enter();
    expect(called(taking.send)).toEqual([['Now the tests.', false]]);
    expect(box().value).toBe('');
  });

  it('is read at once where it was sent with Ctrl+Enter while a turn runs', async () => {
    const task = firstAtWork({ send: vi.fn(async () => true) });
    page(task);
    write('Mind the build.');
    await act(async () => { fireEvent.keyDown(box(), { key: 'Enter', ctrlKey: true }); });
    expect(called(task.send)).toEqual([['Mind the build.', false, true]]);
    expect(box().value).toBe('');
  });

  it('is not sent while nothing can be sent', async () => {
    const task = first({ sending: true });
    page(task);
    write('Now the tests.');
    await enter();
    expect(task.send).not.toHaveBeenCalled();
  });

  it('stays as it is where more was written before the line was taken', async () => {
    let take = (_taken: boolean) => {};
    const task = first();
    task.send = vi.fn(() => new Promise<boolean>(resolve => { take = resolve; }));
    page(task);
    write('Now the tests.');
    await enter();
    write('Now the tests. And the notes.');
    await act(async () => { take(true); });
    expect(box().value).toBe('Now the tests. And the notes.');
  });

  it('is forgotten for the task that it was sent from, wherever the user is when it is taken', async () => {
    let take = (_taken: boolean) => {};
    const task = first();
    task.send = vi.fn(() => new Promise<boolean>(resolve => { take = resolve; }));
    const { now } = page(task);
    write('Now the tests.');
    await enter();
    const other = inTask(task, 's-2');
    now(other);
    write('Shorter, please.');
    await act(async () => { take(true); });
    // What is written for the task that is shown is none of this.
    expect(box().value).toBe('Shorter, please.');
    now(task);
    expect(box().value).toBe('');
  });
});

describe('leaving a task', () => {
  it('goes from the settings to the conversation of a run of a task at set times, in its project or in the folder of the task', async () => {
    const listed = {
      schedules: [
        { id: 't1', name: 'Here', cwd: 'F:\\work', every: 'day', at: '09:00', last: 5, last_end: 'completed', last_session: 's-run' },
        { id: 't2', name: 'There', cwd: 'G:\\other', every: 'day', at: '09:00', last: 5, last_end: 'completed', last_session: 's-far' },
      ],
    };
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), schedules: vi.fn(async () => listed) });
    const task = first();
    page(task);
    const openRun = async (at: number) => {
      fireEvent.click(one('status-may'));
      await act(async () => {});
      fireEvent.click(marked('schedule-open-run')[at]);
    };
    // The task runs in the folder of the project that is open: its conversation is opened there, and the settings are closed.
    await openRun(0);
    expect(sheet()).toBeNull();
    expect(called(task.openSession)).toEqual([['s-run']]);
    expect(task.openFolder).not.toHaveBeenCalled();
    // Another folder is opened as a project, at the conversation of the run.
    await openRun(1);
    expect(called(task.openFolder)).toEqual([['G:\\other', 's-far']]);
    expect(task.openSession).toHaveBeenCalledTimes(1);
  });

  it('asks first where a turn is under way, and keeps with the task what was sent and never read', () => {
    const waiting = {
      ...projectEvents(working, false),
      queues: { 'next-turn': [entry('Then the docs.', 'user'), entry('A reminder that a plugin put in.', 'plugin')], 'next-step': [entry('Mind the build.', 'steer')] },
    };
    const before = firstAtWork();
    const { now } = page(before);
    const task = { ...before, projection: waiting };
    now(task);
    write('A thought.');
    fireEvent.click(marked('task')[1]);
    // The turn would be stopped. A sheet asks, and begins at the answer that changes nothing.
    expect(task.openSession).not.toHaveBeenCalled();
    expect(sheet()?.getAttribute('aria-label')).toBe('Stop the turn that is under way?');
    expect(sheet()?.querySelector('.sheet-body')?.textContent).toBe('Clavilux is still at work on this task. Leaving it stops the turn.');
    expect(document.activeElement?.textContent).toBe('Stay here');
    fireEvent.click(button('Stay here'));
    expect(sheet()).toBeNull();
    expect(task.openSession).not.toHaveBeenCalled();

    fireEvent.click(marked('task')[1]);
    fireEvent.click(one('confirm-leave'));
    expect(called(task.openSession)).toEqual([['s-2']]);
    expect(sheet()).toBeNull();
    now(inTask(task, 's-2'));
    expect(box().value).toBe('');
    expect(hint()).toBe(keysIdle);
    // The service has stopped the turn of the first task and dropped what waited in it, and told of neither.
    now({ ...task, status: statusOf(), projection: projectEvents(working, false) });
    expect(box().value).toBe('Then the docs.\nMind the build.\nA thought.');
    expect(hint()).toBe(back);
    // It is still so after another look at another task.
    now(inTask(task, 's-2'));
    now({ ...task, status: statusOf(), projection: projectEvents(working, false) });
    expect(box().value).toBe('Then the docs.\nMind the build.\nA thought.');
    expect(hint()).toBe(back);
  });

  it('keeps nothing of what waits in a task at rest, which the service keeps itself', () => {
    const waiting = { ...projectEvents(said, false), queues: { 'next-turn': [entry('Then the docs.', 'user')], 'next-step': [] } };
    const task = first({ projection: waiting });
    const { now } = page(task);
    write('A thought.');
    fireEvent.click(marked('task')[1]);
    expect(called(task.openSession)).toEqual([['s-2']]);
    now(inTask(task, 's-2'));
    now(task);
    expect(box().value).toBe('A thought.');
    expect(hint()).toBe(keysIdle);
  });

  it('asks before a new task and delegates project switching to the workspace after a folder is picked', async () => {
    localStorage.setItem('clavilux-language', 'ja');
    const task = firstAtWork();
    task.pickFolder = vi.fn(async () => 'D:\\notes');
    page(task);
    fireEvent.click(one('new-task'));
    expect(task.openSession).not.toHaveBeenCalled();
    fireEvent.click(one('confirm-leave'));
    expect(called(task.openSession)).toEqual([[]]);

    await act(async () => { fireEvent.click(one('open-project')); });
    expect(marked('confirm-leave')).toHaveLength(0);
    // The folder is asked for in the language of the page, and the one that was chosen is opened.
    expect(called(task.pickFolder)).toEqual([['ja']]);
    expect(called(task.openFolder)).toEqual([['D:\\notes']]);
  });

  it('opens an earlier project from the first page, by where it is', async () => {
    const none = workspaceWith({
      hasProject: false, hello: null, sessionId: null, status: null, folder: null,
      recent: [{ name: 'work', path: 'F:\\work' }, { name: 'notes', path: 'D:\\notes' }],
    });
    none.pickRecent = vi.fn(async (kept: string) => kept);
    page(none);
    await act(async () => { fireEvent.click(one('recent-projects').querySelectorAll('button.task')[1]); });
    expect(called(none.pickRecent)).toEqual([['D:\\notes']]);
    expect(called(none.openFolder)).toEqual([['D:\\notes']]);
  });

  it('delegates opening chat to the workspace on both the first page and during a turn', async () => {
    const none = workspaceWith({ hasProject: false, hello: null, sessionId: null, status: null, folder: null });
    page(none);
    await act(async () => { fireEvent.click(one('open-chat-start')); });
    expect(called(none.openChat)).toEqual([[]]);
    cleanup();
    const task = firstAtWork();
    page(task);
    await act(async () => { fireEvent.click(one('open-chat')); });
    expect(marked('confirm-leave')).toHaveLength(0);
    expect(called(task.openChat)).toEqual([[]]);
  });

  it('opens no project where none was chosen', async () => {
    const task = first();
    page(task);
    await act(async () => { fireEvent.click(one('open-project')); });
    expect(task.pickFolder).toHaveBeenCalledTimes(1);
    expect(task.openFolder).not.toHaveBeenCalled();
  });

  it('restores an unsent new task across navigation and reopening the app', () => {
    const task = first();
    const { now } = page(task);
    now(inTask(task, 'new-a'));
    write('Unsent text.');
    now(task);
    expect(box().value).toBe('');
    now(inTask(task, 'new-b'));
    expect(box().value).toBe('Unsent text.');
    cleanup();
    page(inTask(task, 'new-c'));
    expect(box().value).toBe('Unsent text.');
    write('');
    cleanup();
    page(inTask(task, 'new-d'));
    expect(box().value).toBe('');
  });

  it('begins a new task, or goes to the field where the open task is a new one already', () => {
    const task = first();
    const { now } = page(task);
    fireEvent.click(one('new-task'));
    expect(called(task.openSession)).toEqual([[]]);
    now(inTask(task, 's-3'));
    box().blur();
    fireEvent.click(one('new-task'));
    expect(task.openSession).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(box());
  });
});

describe('a change of what a task may do', () => {
  it('waits for a yes where it widens what may be done, and is sent after it', async () => {
    const task = first();
    page(task);
    write('/permissions full-access');
    await enter();
    expect(task.send).not.toHaveBeenCalled();
    expect(sheet()?.getAttribute('aria-label')).toBe('Allow full access?');
    expect(sheet()?.querySelector('.sheet-body')?.textContent)
      .toBe('Full access allows commands, GitHub pushes, pull requests, comments, MCP calls and desktop control without routine approval. Explicit deny and ask rules still apply.F:\\work');
    expect(document.activeElement?.textContent).toBe('Cancel');
    expect(one('confirm-permission').textContent).toBe('Allow full access');
    expect(one('confirm-permission').className).toBe('btn btn-bad');
    fireEvent.click(button('Cancel'));
    expect(sheet()).toBeNull();
    // What was written is still there to be sent or changed.
    expect(box().value).toBe('/permissions full-access');

    await enter();
    await act(async () => { fireEvent.click(one('confirm-permission')); });
    expect(called(task.send)).toEqual([['/permissions full-access', false]]);
    expect(sheet()).toBeNull();
    expect(box().value).toBe('');
  });

  it('is sent at once where it narrows what may be done', async () => {
    const task = first();
    page(task);
    write('/permissions read-only');
    await enter();
    expect(called(task.send)).toEqual([['/permissions read-only', false]]);
    expect(sheet()).toBeNull();
  });

  it('asks in other words where files may be changed and commands are still asked about', async () => {
    const task = first({ status: statusOf({ sandbox: { mode: 'read-only', strength: 'none' } }) });
    page(task);
    write('/permissions workspace-write');
    await enter();
    expect(sheet()?.getAttribute('aria-label')).toBe('Let Clavilux change files?');
    expect(one('confirm-permission').textContent).toBe('Allow changes');
    expect(one('confirm-permission').className).toBe('btn btn-main');
    expect(sheet()?.querySelector('.sheet-body p')?.textContent)
      .toBe('Clavilux will be able to change the files of this project. It still asks before it runs a command.');
  });

  it('is sent quietly from the settings, after the same question', async () => {
    const task = first();
    page(task);
    fireEvent.click(one('status-may'));
    expect(sheet()?.getAttribute('aria-label')).toBe('Settings');
    await act(async () => { fireEvent.click(one('preset-read-only')); });
    // What is changed in the settings shows there. Its answer is not written into the conversation.
    expect(called(task.send)).toEqual([['/permissions read-only', true]]);
    await act(async () => { fireEvent.click(one('preset-full-access')); });
    expect(task.send).toHaveBeenCalledTimes(1);
    expect(sheet()?.getAttribute('aria-label')).toBe('Allow full access?');
    await act(async () => { fireEvent.click(one('confirm-permission')); });
    expect(called(task.send)).toEqual([['/permissions read-only', true], ['/permissions full-access', true]]);
    expect(sheet()?.getAttribute('aria-label')).toBe('Settings');
    // The field is no part of this: nothing was written in it, and nothing is taken out of it.
    expect(box().value).toBe('');
  });

  it('is not sent after a yes that comes too late, when the agent has gone to work', async () => {
    const task = first();
    const { now } = page(task);
    write('/permissions full-access');
    await enter();
    now({ ...task, status: atWork });
    await act(async () => { fireEvent.click(one('confirm-permission')); });
    expect(task.send).not.toHaveBeenCalled();
    expect(sheet()).toBeNull();
  });

  it('is asked about no longer once another task is shown', async () => {
    const task = first();
    const { now } = page(task);
    write('/permissions full-access');
    await enter();
    expect(sheet()).not.toBeNull();
    now(inTask(task, 's-2'));
    expect(sheet()).toBeNull();
  });
});

describe('the language of the page, as the shell is told of it', () => {
  it('is told when the page is drawn and whenever it changes', async () => {
    const setLanguage = vi.fn(async (_language: string) => {});
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), setLanguage });
    page(first());
    await act(async () => {});
    expect(setLanguage.mock.calls).toEqual([['en']]);
    chord(',');
    await act(async () => {
      fireEvent.change(sheet()!.querySelector('#setting-language')!, { target: { value: 'zh' } });
    });
    expect(setLanguage).toHaveBeenLastCalledWith('zh-CN');
  });

  it('is nothing to the page where the shell does not take it, or has no such call', async () => {
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), setLanguage: vi.fn(async () => { throw new Error('no'); }) });
    page(first());
    await act(async () => {});
    expect(marked('composer')).toHaveLength(1);
    cleanup();
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}) });
    const task = first();
    page(task);
    await act(async () => {});
    expect(task.fail).not.toHaveBeenCalled();
  });
});

describe('the language that the model reasons in, as the program is told of it', () => {
  const reasoningIn = () => sheet()!.querySelector<HTMLSelectElement>('#setting-reasoning-language')!;

  it('is told where the program was told another, and whenever the choice leads to another', async () => {
    const setReasoningLanguage = vi.fn(async (_language: string): Promise<unknown> => ({}));
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), setReasoningLanguage });
    const task = first();
    page(task);
    await act(async () => {});
    // An untouched preference preserves the service's existing choice.
    expect(setReasoningLanguage).not.toHaveBeenCalled();
    chord(',');
    expect([...reasoningIn().options].map(option => option.textContent))
      .toEqual(['Match interface', 'Chinese', 'English', 'Japanese', 'Not set']);
    await act(async () => { fireEvent.change(reasoningIn(), { target: { value: 'interface' } }); });
    expect(setReasoningLanguage).toHaveBeenLastCalledWith('en');
    // The interface speaks another language, and the model reasons in it.
    await act(async () => {
      fireEvent.change(sheet()!.querySelector('#setting-language')!, { target: { value: 'ja' } });
    });
    expect(setReasoningLanguage).toHaveBeenLastCalledWith('ja');
    await act(async () => { fireEvent.change(reasoningIn(), { target: { value: 'zh' } }); });
    expect(setReasoningLanguage.mock.calls).toEqual([['en'], ['ja'], ['zh']]);
    expect(task.fail).not.toHaveBeenCalled();
    // At the next start the program knows it already.
    cleanup();
    page(first());
    await act(async () => {});
    expect(setReasoningLanguage).toHaveBeenCalledTimes(3);
  });

  it('is told again at the next start where it could not be kept, and the page says why', async () => {
    localStorage.setItem('clavilux-reasoning-language', 'none');
    const setReasoningLanguage = vi.fn(async (_language: string): Promise<unknown> => {
      throw new Error('The language of reasoning cannot be kept.');
    });
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), setReasoningLanguage });
    const task = first();
    page(task);
    await act(async () => {});
    expect(called(task.fail)).toEqual([[new Error('The language of reasoning cannot be kept.')]]);
    cleanup();
    page(first());
    await act(async () => {});
    expect(setReasoningLanguage).toHaveBeenCalledTimes(2);
  });

  it('is skipped without a word where the shell has no program, and told at a later start', async () => {
    localStorage.setItem('clavilux-reasoning-language', 'none');
    const setReasoningLanguage = vi.fn(async (_language: string): Promise<unknown> => ({ skipped: true }));
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), setReasoningLanguage });
    const task = first();
    page(task);
    await act(async () => {});
    expect(setReasoningLanguage.mock.calls).toEqual([['none']]);
    expect(task.fail).not.toHaveBeenCalled();
    // Nothing was remembered as told: a shell that has a program by then is told.
    cleanup();
    setReasoningLanguage.mockImplementation(async () => ({ language: 'none' }));
    page(first());
    await act(async () => {});
    expect(setReasoningLanguage).toHaveBeenCalledTimes(2);
    cleanup();
    page(first());
    await act(async () => {});
    expect(setReasoningLanguage).toHaveBeenCalledTimes(2);
  });

  it('is nothing to a page without a program to tell', async () => {
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}) });
    const task = first();
    page(task);
    await act(async () => {});
    expect(task.fail).not.toHaveBeenCalled();
  });
});

describe('choosing another model', () => {
  const deepseek: Listed = { use: 'deepseek', services: [service('deepseek', 'DeepSeek', { key: 'stored' }), service('openai', 'OpenAI')] };
  /** A shell that lists two models for the service in use, and stores what it is given unless a test says otherwise. */
  const shell = (chooseModel = vi.fn(async (_asked: unknown): Promise<unknown> => ({ stored: { name: 'deepseek', model: 'deepseek-pro' } }))) => {
    const listModels = vi.fn(async (service: string) => ({
      models: service === 'ollama' ? ['qwen3:8b', 'llama3.2:3b']
        : service === 'anthropic' ? ['claude-opus-5-5', 'claude-haiku-5-5'] : ['deepseek-flash', 'deepseek-pro'],
    }));
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), listModels, chooseModel });
    return { listModels, chooseModel };
  };
  /** Open the list of models at the foot of the field, and choose the second one. */
  const choose = async () => {
    await act(async () => { fireEvent.click(one('model-button')); });
    await act(async () => { fireEvent.click([...document.querySelectorAll('[role="option"]')][1]); });
  };
  const notKept = 'The model is in use now, and could not be kept for the next start.';

  it('tells the service process at once, without a line in the conversation, and keeps the model for the next start', async () => {
    const { listModels, chooseModel } = shell();
    const task = first({ services: deepseek });
    page(task);
    await choose();
    expect(listModels.mock.calls).toEqual([['deepseek']]);
    expect(called(task.send)).toEqual([['/model deepseek-pro', true]]);
    expect(chooseModel.mock.calls).toEqual([[{ service: 'deepseek', model: 'deepseek-pro' }]]);
    // What is set up is read again, with the model that is kept now.
    expect(task.refreshServices).toHaveBeenCalledTimes(1);
    expect(task.fail).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(box());
    // Another service, and another model of it.
    cleanup();
    const local = first({
      services: { use: 'ollama', services: [service('ollama', 'Ollama', { key_env: null })] },
      status: statusOf({ model: { provider: 'ollama', model: 'qwen3:8b', context_window: null } }),
    });
    page(local);
    await choose();
    expect(listModels.mock.calls.at(-1)).toEqual(['ollama']);
    expect(called(local.send)).toEqual([['/model llama3.2:3b', true]]);
    expect(chooseModel.mock.calls.at(-1)).toEqual([{ service: 'ollama', model: 'llama3.2:3b' }]);
  });

  it('keeps nothing where another service was chosen and waits for the next start, or where the line was not taken', async () => {
    const { chooseModel } = shell();
    const waiting = first({ services: { ...deepseek, use: 'openai' } });
    page(waiting);
    await choose();
    expect(called(waiting.send)).toEqual([['/model deepseek-pro', true]]);
    cleanup();
    const refused = first({ services: deepseek, send: vi.fn(async () => false) });
    page(refused);
    await choose();
    expect(called(refused.send)).toEqual([['/model deepseek-pro', true]]);
    expect(chooseModel).not.toHaveBeenCalled();
  });

  it('says that the model is in use and not kept, where the setup program does not keep it', async () => {
    shell(vi.fn(async () => ({ error: 'what is stored cannot be read' })));
    const told = first({ services: deepseek });
    page(told);
    await choose();
    expect(called(told.fail)).toEqual([[`${notKept} What is stored cannot be read.`]]);
    expect(told.refreshServices).not.toHaveBeenCalled();
    cleanup();
    shell(vi.fn(async () => { throw new Error('The setup program did not end in time.'); }));
    const late = first({ services: deepseek });
    page(late);
    await choose();
    expect(called(late.fail)).toEqual([[`${notKept} The setup program did not end in time.`]]);
  });

  it('says in the settings that a model that is chosen there is not kept, until another is kept', async () => {
    const { chooseModel } = shell(vi.fn(async (): Promise<unknown> => ({ error: 'what is stored cannot be read' })));
    page(first({ services: deepseek }));
    chord(',');
    const settings = sheet()!;
    const chooseThere = async () => {
      await act(async () => { fireEvent.click(settings.querySelector('[data-test="model-button"]')!); });
      await act(async () => { fireEvent.click([...settings.querySelectorAll('[role="option"]')][1]); });
    };
    await chooseThere();
    const said = settings.querySelector('[data-test="model-not-kept"]')!;
    expect(said.getAttribute('role')).toBe('alert');
    expect(said.textContent).toBe(`${notKept} What is stored cannot be read.`);
    chooseModel.mockImplementation(async () => ({ stored: { name: 'deepseek', model: 'deepseek-pro' }, key_in: null }));
    await chooseThere();
    expect(settings.querySelectorAll('[data-test="model-not-kept"]')).toHaveLength(0);
  });

  const both: Listed = {
    use: 'deepseek',
    services: [service('deepseek', 'DeepSeek', { key: 'stored' }), service('anthropic', 'Anthropic (Claude)', { key: 'stored' })],
  };
  /** Open the list of models at the foot of the field, show those of Claude, and choose the second one. */
  const switchToClaude = async () => {
    await act(async () => { fireEvent.click(one('model-button')); });
    await act(async () => { fireEvent.click(marked('model-service-choice')[1]); });
    await act(async () => { fireEvent.click([...document.querySelectorAll('[role="option"]')][1]); });
  };

  it('switches to a model of another service: keeps it, which chooses the service, and starts again at the task', async () => {
    const { listModels, chooseModel } = shell(vi.fn(async (): Promise<unknown> => ({ stored: { name: 'anthropic', model: 'claude-haiku-5-5' } })));
    const task = first({ services: both });
    page(task);
    await switchToClaude();
    expect(listModels.mock.calls).toEqual([['deepseek'], ['anthropic']]);
    expect(chooseModel.mock.calls).toEqual([[{ service: 'anthropic', model: 'claude-haiku-5-5' }]]);
    // The service process is not told of a model that is not of its service: it is started again.
    expect(called(task.send)).toEqual([]);
    expect(task.refreshServices).toHaveBeenCalledTimes(1);
    expect(task.reconnect).toHaveBeenCalledTimes(1);
    expect(task.fail).not.toHaveBeenCalled();
  });

  it('says that the service was not changed, where the setup program does not keep the model', async () => {
    shell(vi.fn(async (): Promise<unknown> => ({ error: 'what is stored cannot be read' })));
    const told = first({ services: both });
    page(told);
    await switchToClaude();
    expect(called(told.fail)).toEqual([['The service was not changed. What is stored cannot be read.']]);
    expect(told.reconnect).not.toHaveBeenCalled();
    expect(told.refreshServices).not.toHaveBeenCalled();
    cleanup();
    shell(vi.fn(async () => { throw new Error('The setup program did not end in time.'); }));
    const late = first({ services: both });
    page(late);
    await switchToClaude();
    expect(called(late.fail)).toEqual([['The service was not changed. The setup program did not end in time.']]);
    expect(late.reconnect).not.toHaveBeenCalled();
  });

  it('switches to a model of another service from the settings as well, and says there when it could not', async () => {
    const { listModels, chooseModel } = shell(vi.fn(async (): Promise<unknown> => ({ error: 'what is stored cannot be read' })));
    const task = first({ services: both });
    page(task);
    chord(',');
    const settings = sheet()!;
    const switchThere = async () => {
      await act(async () => { fireEvent.click(settings.querySelector('[data-test="model-button"]')!); });
      await act(async () => { fireEvent.click(settings.querySelectorAll('[data-test="model-service-choice"]')[1]); });
      await act(async () => { fireEvent.click([...settings.querySelectorAll('[role="option"]')][1]); });
    };
    await switchThere();
    expect(settings.querySelector('[data-test="model-not-kept"]')!.textContent)
      .toBe('The service was not changed. What is stored cannot be read.');
    // The models of the other service are asked for again from there too.
    await act(async () => { fireEvent.click(settings.querySelector('[data-test="model-button"]')!); });
    await act(async () => { fireEvent.click(settings.querySelectorAll('[data-test="model-service-choice"]')[1]); });
    const asked = listModels.mock.calls.length;
    await act(async () => { fireEvent.click(settings.querySelector('[data-test="models-again"]')!); });
    expect(listModels.mock.calls.slice(asked)).toEqual([['anthropic']]);
    await act(async () => { fireEvent.click(settings.querySelector('[data-test="model-button"]')!); });
    chooseModel.mockImplementation(async () => ({ stored: { name: 'anthropic', model: 'claude-haiku-5-5' } }));
    await switchThere();
    expect(chooseModel.mock.calls.at(-1)).toEqual([{ service: 'anthropic', model: 'claude-haiku-5-5' }]);
    expect(task.reconnect).toHaveBeenCalledTimes(1);
    expect(settings.querySelectorAll('[data-test="model-not-kept"]')).toHaveLength(0);
  });

  it('leads from the foot of the field to the settings, at the model', async () => {
    const seen: Element[] = [];
    Element.prototype.scrollIntoView = function scrollIntoView(this: Element) { seen.push(this); };
    shell();
    page(first({ services: deepseek }));
    await act(async () => { fireEvent.click(one('model-button')); });
    fireEvent.click(one('model-settings'));
    expect(sheet()?.getAttribute('aria-label')).toBe('Settings');
    expect(seen.filter(each => each.tagName === 'SECTION').map(each => each.querySelector('h3')?.textContent)).toEqual(['Model']);
    expect(one('model-service').textContent).toBe('DeepSeek');
    // The settings have the list of their own, and the field's is closed.
    expect(marked('model-button')).toHaveLength(2);
    expect(marked('model-panel')).toEqual([]);
  });
});

describe('files that go with a message', () => {
  const kept = (...names: string[]) => names.map(name => `.clavilux/attachments/20261016-153012/${name}`);
  const notes = { id: 'attachment-1', name: 'notes.md', size: 1200 };
  const shot = { id: 'attachment-2', name: 'shot.png', size: 3_500_000 };
  /** A shell that holds what the dialog gives, and copies what it holds into the project. */
  const shell = (chosen: unknown = { attached: [notes, shot], refused: [] }) => {
    const bridge = {
      setTheme: vi.fn(async () => {}),
      chooseAttachments: vi.fn(async (_asked: unknown): Promise<unknown> => chosen),
      attachDropped: vi.fn(async (_files: File[]): Promise<unknown> => ({ attached: [notes], refused: [] })),
      forgetAttachments: vi.fn(async (_ids: string[]) => {}),
      keepAttachments: vi.fn(async (ids: string[]): Promise<unknown> => ({
        kept: kept(...ids.map(id => (id === shot.id ? shot.name : notes.name))),
      })),
    };
    vi.stubGlobal('clavilux', bridge);
    return bridge;
  };
  const attach = async () => { await act(async () => { fireEvent.click(one('attach')); }); };
  /** The files of the message, as their cards show them. */
  const files = () => marked('attachment').map(card => card.textContent);
  const notes_ = () => marked('attachments-notes').map(said => said.textContent);

  it('are chosen with the button at the foot of the field, shown by name and size, and sent with the message', async () => {
    const bridge = shell();
    const task = first();
    page(task);
    expect(one('attach').getAttribute('aria-label')).toBe('Attach files');
    await attach();
    expect(bridge.chooseAttachments).toHaveBeenCalledTimes(1);
    expect(files()).toEqual(['notes.md1 KB', 'shot.png3.3 MB']);
    expect(one('attachments').getAttribute('aria-label')).toBe('Files that go with the message');
    // Of a picture the model has the file, and not what it shows.
    expect(notes_()).toEqual(['The model looks at a picture with its tool read, where its service takes pictures.']);
    expect(document.activeElement).toBe(box());
    write('  Sum these up.  ');
    await enter();
    expect(bridge.keepAttachments.mock.calls).toEqual([[['attachment-1', 'attachment-2']]]);
    expect(called(task.send)).toEqual([[
      'Sum these up.\n\nAttached files:\n- .clavilux/attachments/20261016-153012/notes.md\n'
        + '- .clavilux/attachments/20261016-153012/shot.png',
      false,
    ]]);
    expect(bridge.forgetAttachments.mock.calls).toEqual([[['attachment-1', 'attachment-2']]]);
    expect(marked('attachments')).toEqual([]);
    expect(box().value).toBe('');
  });

  it('go alone where nothing is written, and not with a command, which leaves them for the next message', async () => {
    const bridge = shell({ attached: [notes], refused: [] });
    const task = first();
    page(task);
    await attach();
    // Nothing is written, and the files go all the same.
    expect((one('send') as HTMLButtonElement).disabled).toBe(false);
    // Past the name of the command its list is closed, and Enter sends.
    write('/compact ');
    expect(hint()).toBe('A command takes no files. They wait for the next message.');
    await enter();
    expect(called(task.send)).toEqual([['/compact ', false]]);
    expect(bridge.keepAttachments).not.toHaveBeenCalled();
    expect(files()).toEqual(['notes.md1 KB']);
    write('');
    await act(async () => { fireEvent.click(one('send')); });
    expect(called(task.send).at(-1)).toEqual(['Attached files:\n- .clavilux/attachments/20261016-153012/notes.md', false]);
    expect(files()).toEqual([]);
  });

  it('are kept with their task, as its draft is', async () => {
    shell({ attached: [notes], refused: [{ name: 'film.mp4', why: 'tooBig' }] });
    const task = first();
    const { now } = page(task);
    await attach();
    expect(notes_()).toEqual(['film.mp4 is larger than 25 MB.']);
    now(inTask(task, 's-2'));
    expect(marked('attachments')).toEqual([]);
    // What was said of the files that were not taken was said of that moment, and is gone.
    expect(marked('attachments-notes')).toEqual([]);
    now(task);
    expect(files()).toEqual(['notes.md1 KB']);
    expect(marked('attachments-notes')).toEqual([]);
  });

  it('say why a file was not taken, and take ten at most', async () => {
    const eleven = Array.from({ length: 11 }, (_unused, index) => ({ id: `attachment-${index + 1}`, name: `part-${index + 1}.md`, size: 10 }));
    const bridge = shell({ attached: eleven, refused: [{ name: 'film.mp4', why: 'tooBig' }, { name: 'photos', why: 'notAFile' }] });
    page(first());
    await attach();
    expect(files()).toHaveLength(10);
    expect(notes_()).toEqual([
      'film.mp4 is larger than 25 MB.photos is a folder, and only files can be attached.'
        + 'part-11.md was left out: ten files at most go with one message.',
    ]);
    expect(bridge.forgetAttachments.mock.calls).toEqual([[['attachment-11']]]);
    // A file that is taken out makes room, and the notes go.
    await act(async () => { fireEvent.click(marked('attachment-remove')[0]); });
    expect(files()).toHaveLength(9);
    expect(bridge.forgetAttachments.mock.calls.at(-1)).toEqual([['attachment-1']]);
    expect(marked('attachments-notes')).toEqual([]);
  });

  it('are taken out again with their buttons, which name them', async () => {
    const bridge = shell();
    page(first());
    await attach();
    const remove = marked('attachment-remove');
    expect(remove.map(button => button.getAttribute('aria-label'))).toEqual(['Remove notes.md', 'Remove shot.png']);
    // The keyboard was on the button, which goes with its file.
    remove[1].focus();
    await act(async () => { fireEvent.click(remove[1]); });
    expect(files()).toEqual(['notes.md1 KB']);
    expect(marked('attachments-notes')).toEqual([]);
    expect(bridge.forgetAttachments.mock.calls).toEqual([[['attachment-2']]]);
    expect(document.activeElement).toBe(box());
  });

  it('send nothing where the files cannot be kept in the project, and say why', async () => {
    const bridge = shell({ attached: [notes], refused: [] });
    bridge.keepAttachments.mockRejectedValueOnce(new Error('no project is open, so the files have nowhere to be kept'));
    const task = first();
    page(task);
    await attach();
    write('Sum it up.');
    await enter();
    expect(task.send).not.toHaveBeenCalled();
    expect(called(task.fail)).toEqual([[
      'The files could not be kept in the project, so the message was not sent. No project is open, so the files have nowhere to be kept.',
    ]]);
    expect(files()).toEqual(['notes.md1 KB']);
    expect(box().value).toBe('Sum it up.');
    // An answer that says no place for the file is as good as none.
    bridge.keepAttachments.mockResolvedValueOnce({ kept: [] });
    await enter();
    expect(called(task.fail).at(-1)).toEqual(['The files could not be kept in the project, so the message was not sent.']);
    expect(task.send).not.toHaveBeenCalled();
  });

  it('stay where the message did not go, to go with it again', async () => {
    const bridge = shell({ attached: [notes], refused: [] });
    const task = first({ send: vi.fn(async () => false) });
    page(task);
    await attach();
    write('Sum it up.');
    await enter();
    expect(called(task.send)).toHaveLength(1);
    expect(bridge.forgetAttachments).not.toHaveBeenCalled();
    expect(files()).toEqual(['notes.md1 KB']);
  });

  it('are dropped on the field, which says where they go while they are dragged over it', async () => {
    const bridge = shell();
    page(first());
    const form = box().closest('form')!;
    const file = new File(['# Notes'], 'notes.md');
    const dragged = { dataTransfer: { types: ['Files'], files: [file], dropEffect: 'none' } };
    expect(fireEvent.dragEnter(form, dragged)).toBe(false);
    expect(one('composer-drop').textContent).toBe('Let go of the files to attach them.');
    expect(fireEvent.dragOver(form, dragged)).toBe(false);
    expect(dragged.dataTransfer.dropEffect).toBe('copy');
    // Inside the field the drag goes from one part to another, and the field still has it.
    fireEvent.dragEnter(box(), dragged);
    fireEvent.dragLeave(form, dragged);
    expect(marked('composer-drop')).toHaveLength(1);
    fireEvent.dragLeave(box(), dragged);
    expect(marked('composer-drop')).toEqual([]);
    fireEvent.dragEnter(form, dragged);
    await act(async () => { expect(fireEvent.drop(form, dragged)).toBe(false); });
    expect(bridge.attachDropped.mock.calls).toEqual([[[file]]]);
    expect(marked('composer-drop')).toEqual([]);
    expect(files()).toEqual(['notes.md1 KB']);
    // What is dragged and is no file is left to the page.
    const words = { dataTransfer: { types: ['text/plain'], files: [], dropEffect: 'none' } };
    expect(fireEvent.dragEnter(form, words)).toBe(true);
    expect(fireEvent.drop(form, words)).toBe(true);
    expect(bridge.attachDropped).toHaveBeenCalledTimes(1);
  });

  it('are pasted as pictures, which the shell writes into files, and text is pasted as text', async () => {
    const bridge = { ...shell(), attachPasted: vi.fn(async (_pictures: unknown): Promise<unknown> => ({ attached: [shot], refused: [] })) };
    vi.stubGlobal('clavilux', bridge);
    page(first());
    const picture = new File([new Uint8Array([1, 2, 3])], 'image.png', { type: 'image/png' });
    const pasted = (files: File[], text = '') => ({ clipboardData: { files, getData: (kind: string) => (kind === 'text/plain' ? text : '') } });
    await act(async () => { expect(fireEvent.paste(box(), pasted([picture]))).toBe(false); });
    expect(bridge.attachPasted.mock.calls).toHaveLength(1);
    const [[pictures]] = bridge.attachPasted.mock.calls as unknown as [[{ type: string; bytes: ArrayBuffer }[]]];
    expect(pictures.map(each => [each.type, each.bytes.byteLength])).toEqual([['image/png', 3]]);
    expect(files()).toEqual(['shot.png3.3 MB']);
    // What comes with text is text, and a file that is no picture is left to the page.
    expect(fireEvent.paste(box(), pasted([picture], 'cells'))).toBe(true);
    expect(fireEvent.paste(box(), pasted([new File(['x'], 'notes.md', { type: 'text/markdown' })]))).toBe(true);
    expect(bridge.attachPasted).toHaveBeenCalledTimes(1);
  });

  it('go alone only when the field could send a message', async () => {
    shell({ attached: [notes], refused: [] });
    const task = first();
    const { now } = page(task);
    await attach();
    expect((one('send') as HTMLButtonElement).disabled).toBe(false);
    now({ ...task, sending: true });
    expect((one('send') as HTMLButtonElement).disabled).toBe(true);
    now({ ...task, connected: false });
    expect((one('send') as HTMLButtonElement).disabled).toBe(true);
    now(task);
    expect((one('send') as HTMLButtonElement).disabled).toBe(false);
  });

  it('go with no message in a replay, and with none while the field cannot be used', async () => {
    const bridge = shell();
    const { now } = page(first({ mode: 'mock' }));
    expect(marked('attach')).toEqual([]);
    const form = box().closest('form')!;
    expect(fireEvent.drop(form, { dataTransfer: { types: ['Files'], files: [new File(['x'], 'x.md')] } })).toBe(true);
    expect(bridge.attachDropped).not.toHaveBeenCalled();
    now(first({ connected: false }));
    expect((one('attach') as HTMLButtonElement).disabled).toBe(true);
    expect(fireEvent.dragEnter(form, { dataTransfer: { types: ['Files'], files: [] } })).toBe(true);
    expect(marked('composer-drop')).toEqual([]);
  });

  it('say what went wrong where the shell could not be asked', async () => {
    const bridge = shell();
    bridge.chooseAttachments.mockRejectedValueOnce(new Error('The dialog could not be opened.'));
    const task = first();
    page(task);
    await attach();
    expect(called(task.fail)).toEqual([[new Error('The dialog could not be opened.')]]);
    expect(marked('attachments')).toEqual([]);
    // A dialog that was closed with nothing chosen changes nothing, not even what was said before.
    bridge.chooseAttachments.mockResolvedValueOnce({ attached: [notes], refused: [{ name: 'film.mp4', why: 'tooBig' }] });
    await attach();
    bridge.chooseAttachments.mockResolvedValueOnce(null);
    await attach();
    expect(files()).toEqual(['notes.md1 KB']);
    expect(notes_()).toEqual(['film.mp4 is larger than 25 MB.']);
    // Files that are dropped and cannot be taken are told of the same way.
    bridge.attachDropped.mockRejectedValueOnce(new Error('Those are no files that were dropped.'));
    const form = box().closest('form')!;
    await act(async () => { fireEvent.drop(form, { dataTransfer: { types: ['Files'], files: [new File(['x'], 'x.md')] } }); });
    expect(called(task.fail).at(-1)).toEqual([new Error('Those are no files that were dropped.')]);
    expect(files()).toEqual(['notes.md1 KB']);
  });

  it('show a picture small, in its card and in the message that it went with, as the shell reads it', async () => {
    const bridge = {
      ...shell(),
      attachmentPicture: vi.fn(async (id: string) => (id === shot.id ? 'data:image/png;base64,AQID' : null)),
      keptPicture: vi.fn(async (where: string) => (where.endsWith('shot.png') ? 'data:image/png;base64,BAUG' : 'file:///C:/x.png')),
    };
    vi.stubGlobal('clavilux', bridge);
    const sent = log(begin(1), user(`Sum these up.\n\nAttached files:\n${kept('notes.md', 'shot.png', 'other.png').map(where => `- ${where}`).join('\n')}`), reply('Done.'), end(1));
    page(first({ events: sent }));
    await act(async () => {});
    // What the model was given stays as it was; only the pictures are shown beside it.
    expect(one('said').textContent).toContain('- .clavilux/attachments/20261016-153012/shot.png');
    expect(bridge.keptPicture.mock.calls.map(([where]) => where)).toEqual(kept('shot.png', 'other.png'));
    // An address of anything but a picture's own data is not shown.
    expect([...one('said-pictures').querySelectorAll('img')].map(picture => [picture.getAttribute('src'), picture.alt]))
      .toEqual([['data:image/png;base64,BAUG', 'shot.png']]);
    await attach();
    await act(async () => {});
    expect(bridge.attachmentPicture.mock.calls).toEqual([[shot.id]]);
    expect(marked('attachment').map(card => card.querySelector('img')?.getAttribute('src') ?? null)).toEqual([null, 'data:image/png;base64,AQID']);
    expect(files()).toEqual(['notes.md1 KB', 'shot.png3.3 MB']);
  });
});

describe('a link in the conversation', () => {
  const linked = log(
    begin(1), user('Where is it?'),
    reply('See [the documentation](https://example.com/docs) or [the notes](notes.md) or [write to us](mailto:someone@example.com).'), end(1),
  );
  const links = () => [...document.querySelectorAll<HTMLButtonElement>('button.link')];

  it('shows its address before anything opens, and opens only an address of the web', () => {
    const open = vi.fn();
    vi.stubGlobal('open', open);
    page(first({ events: linked }));
    fireEvent.click(links()[0]);
    expect(sheet()?.getAttribute('aria-label')).toBe('Open this link?');
    expect(sheet()?.querySelector('pre')?.textContent).toBe('https://example.com/docs');
    expect(document.activeElement?.textContent).toBe('Cancel');
    fireEvent.click(button('Cancel'));
    expect(sheet()).toBeNull();
    expect(open).not.toHaveBeenCalled();

    fireEvent.click(links()[0]);
    fireEvent.click(button('Open it'));
    expect(open.mock.calls).toEqual([['https://example.com/docs', '_blank', 'noopener,noreferrer']]);
    expect(sheet()).toBeNull();

    expect(links()).toHaveLength(1);
    expect(document.body.textContent).toContain('notes.md');
    expect(document.body.textContent).toContain('mailto:someone@example.com');
    expect(open).toHaveBeenCalledTimes(1);
  });

  it('is handed to the shell where there is one, which opens it in the browser of the system', () => {
    const open = vi.fn();
    const openExternal = vi.fn(async (_address: string) => {});
    vi.stubGlobal('open', open);
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), openExternal });
    page(first({ events: linked }));
    fireEvent.click(links()[0]);
    fireEvent.click(button('Open it'));
    expect(openExternal.mock.calls).toEqual([['https://example.com/docs']]);
    expect(open).not.toHaveBeenCalled();
  });
});

describe('the keys of the page', () => {
  it('show and hide the list of tasks, begin a task, open the settings and the commands', () => {
    const seen: Element[] = [];
    Element.prototype.scrollIntoView = function scrollIntoView(this: Element) { seen.push(this); };
    const task = first();
    page(task);
    expect(marked('sidebar')).toHaveLength(1);
    expect(chord('b')).toBe(true);
    expect(marked('sidebar')).toHaveLength(0);
    expect(document.querySelector('.shell')?.getAttribute('data-sidebar')).toBe('hidden');
    // A button stands in for the list, and brings it back.
    fireEvent.click(document.querySelector('[aria-label="Show the list of tasks"]')!);
    expect(marked('sidebar')).toHaveLength(1);
    // The key is the same with the lock of the capitals on.
    expect(chord('B')).toBe(true);
    expect(chord('b', { metaKey: true })).toBe(true);
    expect(marked('sidebar')).toHaveLength(1);

    expect(chord('k')).toBe(true);
    expect(box().value).toBe('/');
    expect(marked('commands')).toHaveLength(1);
    expect(document.activeElement).toBe(box());

    expect(chord('n')).toBe(true);
    expect(called(task.openSession)).toEqual([[]]);

    expect(chord(',')).toBe(true);
    expect(sheet()?.getAttribute('aria-label')).toBe('Settings');
    expect(seen.at(-1)?.querySelector('h3')?.textContent).toBe('Appearance');
    // With a sheet open the keys are the sheet's.
    expect(chord('b')).toBe(false);
    expect(marked('sidebar')).toHaveLength(1);
  });

  it('open the settings at their beginning from the list of tasks too', () => {
    const seen: Element[] = [];
    Element.prototype.scrollIntoView = function scrollIntoView(this: Element) { seen.push(this); };
    page(first());
    fireEvent.click(one('open-settings'));
    expect(seen.at(-1)?.querySelector('h3')?.textContent).toBe('Appearance');
    fireEvent.click(button('Done'));
    expect(sheet()).toBeNull();
  });

  it('are left alone with another key held down, held down themselves, or without Ctrl', () => {
    page(first());
    for (const held of [{}, { ctrlKey: true, shiftKey: true }, { ctrlKey: true, altKey: true }, { ctrlKey: true, repeat: true }]) {
      expect(chord('b', held)).toBe(false);
      expect(chord(',', held)).toBe(false);
    }
    expect(chord('x')).toBe(false);
    expect(marked('sidebar')).toHaveLength(1);
    expect(sheet()).toBeNull();
  });

  it('leave a key pressed with Control alone to the field on macOS, where Control edits the text, and are taken with ⌘ there', () => {
    vi.stubGlobal('clavilux', { platform: 'darwin', setTheme: vi.fn(async () => {}), onFullScreen: () => () => {} });
    const task = first({ hello: { ...able, features: ['workflows'] } });
    page(task);
    expect(document.activeElement).toBe(box());
    /** Press a key in the field. Whether the page left the key to the field, which does what it does with it. */
    const left = (key: string, held: KeyboardEventInit) => fireEvent.keyDown(box(), { key, ...held });
    // Control+B goes back a character there, Control+N goes down a line and Control+K deletes to the end of the paragraph.
    for (const key of ['b', 'n', 'k', 'j', ',']) expect(left(key, { ctrlKey: true }), key).toBe(true);
    expect(left('J', { ctrlKey: true, shiftKey: true })).toBe(true);
    expect(marked('sidebar')).toHaveLength(1);
    expect(task.openSession).not.toHaveBeenCalled();
    expect(marked('commands')).toHaveLength(0);
    expect(box().value).toBe('');
    expect(sheet()).toBeNull();
    expect(one('view-conversation').getAttribute('aria-pressed')).toBe('true');
    // With ⌘ the keys are the window's in the field too, with Control held as well or not.
    expect(left('b', { metaKey: true })).toBe(false);
    expect(marked('sidebar')).toHaveLength(0);
    expect(left('b', { ctrlKey: true, metaKey: true })).toBe(false);
    expect(marked('sidebar')).toHaveLength(1);
    expect(left('n', { metaKey: true })).toBe(false);
    expect(called(task.openSession)).toEqual([[]]);
    expect(left('k', { metaKey: true })).toBe(false);
    expect(marked('commands')).toHaveLength(1);
    // Where nothing is written into, Control alone is the window's.
    expect(chord('b')).toBe(true);
    expect(marked('sidebar')).toHaveLength(0);
  });

  it('are taken with Ctrl in the field too on Windows and Linux, and without the application', () => {
    for (const platform of ['win32', 'linux', undefined]) {
      cleanup();
      localStorage.removeItem('clavilux-sidebar');
      vi.stubGlobal('clavilux', platform ? { platform, setTheme: vi.fn(async () => {}), onFullScreen: () => () => {} } : undefined);
      const task = first();
      page(task);
      expect(document.activeElement, platform).toBe(box());
      expect(fireEvent.keyDown(box(), { key: 'b', ctrlKey: true }), platform).toBe(false);
      expect(marked('sidebar'), platform).toHaveLength(0);
      expect(fireEvent.keyDown(box(), { key: 'n', ctrlKey: true }), platform).toBe(false);
      expect(called(task.openSession), platform).toEqual([[]]);
      expect(fireEvent.keyDown(box(), { key: 'k', ctrlKey: true }), platform).toBe(false);
      expect(marked('commands'), platform).toHaveLength(1);
    }
  });

  /** The search of the list of tasks. */
  const search = () => document.querySelector<HTMLInputElement>('input[type="search"]')!;
  /**
   * Controls of every kind that the keyboard can be in, beside the page, by their names: those that type text, which are fields
   * of text of four types, a text area and a text that can be edited, and those that type none, which are a list to choose from,
   * fields of a colour and of a date, a check box, a slider, a radio button, and a field and a text area that are read only. They
   * are taken away as soon as the test is over, however it ends.
   */
  const controls = () => {
    const place = document.body.appendChild(document.createElement('div'));
    onTestFinished(() => { place.remove(); });
    const field = (type: string, readOnly = false) => Object.assign(place.appendChild(document.createElement('input')), { type, readOnly });
    const area = (readOnly: boolean) => Object.assign(place.appendChild(document.createElement('textarea')), { readOnly });
    const text = place.appendChild(document.createElement('div'));
    text.setAttribute('contenteditable', 'true');
    return {
      typing: { text: field('text'), search: field('search'), number: field('number'), password: field('password'), area: area(false), editable: text },
      notTyping: {
        list: place.appendChild(document.createElement('select')), colour: field('color'), date: field('date'), box: field('checkbox'),
        slider: field('range'), radio: field('radio'), readOnly: field('text', true), readOnlyArea: area(true),
      },
    };
  };
  /**
   * Press B with the keys held in each of the controls, one after another. What came of it in each, by its name: `taken` where the
   * page took the key and showed the list of tasks or hid it again, and `left` where the page left the key to the control and the
   * list as it was.
   */
  const pressB = (each: Record<string, HTMLElement>, held: KeyboardEventInit) => Object.fromEntries(Object.entries(each).map(([name, where]) => {
    const before = marked('sidebar').length;
    const left = fireEvent.keyDown(where, { key: 'b', ...held });
    const moved = marked('sidebar').length !== before;
    if (left && !moved) return [name, 'left'];
    if (!left && moved) return [name, 'taken'];
    return [name, `${left ? 'left' : 'taken'}, and the list ${moved ? 'moved' : 'stayed'}`];
  }));
  /** The same outcome for each of the controls. */
  const all = (each: object, outcome: string) => Object.fromEntries(Object.keys(each).map(name => [name, outcome]));

  it('leave a key pressed with Control alone on macOS where the keyboard types text, in the search of the tasks too, and are taken with ⌘ there', () => {
    vi.stubGlobal('clavilux', { platform: 'darwin', setTheme: vi.fn(async () => {}), onFullScreen: () => () => {} });
    const task = first({ hello: { ...able, features: ['workflows'] } });
    page(task);
    const { typing } = controls();
    // Control+B goes back a character in each, Control+N goes down a line and Control+K deletes to the end of the paragraph.
    expect(pressB(typing, { ctrlKey: true })).toEqual(all(typing, 'left'));
    for (const [name, where] of Object.entries({ ...typing, tasks: search() })) {
      for (const key of ['b', 'n', 'k', 'j', ',']) expect(fireEvent.keyDown(where, { key, ctrlKey: true }), `${name} ${key}`).toBe(true);
      expect(fireEvent.keyDown(where, { key: 'J', ctrlKey: true, shiftKey: true }), name).toBe(true);
    }
    expect(marked('sidebar')).toHaveLength(1);
    expect(task.openSession).not.toHaveBeenCalled();
    expect(marked('commands')).toHaveLength(0);
    expect(sheet()).toBeNull();
    expect(one('view-conversation').getAttribute('aria-pressed')).toBe('true');
    // With ⌘ the key is the window's there too, with Control held as well or not.
    expect(pressB(typing, { metaKey: true })).toEqual(all(typing, 'taken'));
    expect(pressB(typing, { ctrlKey: true, metaKey: true })).toEqual(all(typing, 'taken'));
    // So it is in the search of the tasks: the list of tasks is put away, and its search with it.
    expect(fireEvent.keyDown(search(), { key: 'b', metaKey: true })).toBe(false);
    expect(marked('sidebar')).toHaveLength(0);
  });

  it('are taken with Control on macOS where the keyboard types no text, as in a list or a field that is read only, as they are with Ctrl on Windows', () => {
    vi.stubGlobal('clavilux', { platform: 'darwin', setTheme: vi.fn(async () => {}), onFullScreen: () => () => {} });
    const task = first({ hello: { ...able, features: ['workflows'] } });
    page(task);
    const { notTyping } = controls();
    // There each Control+B hides the list of tasks or shows it again, and so does each ⌘B.
    expect(pressB(notTyping, { ctrlKey: true })).toEqual(all(notTyping, 'taken'));
    expect(pressB(notTyping, { metaKey: true })).toEqual(all(notTyping, 'taken'));
    expect(fireEvent.keyDown(notTyping.list, { key: 'n', ctrlKey: true })).toBe(false);
    expect(called(task.openSession)).toEqual([[]]);
    expect(fireEvent.keyDown(notTyping.colour, { key: 'k', ctrlKey: true })).toBe(false);
    expect(marked('commands')).toHaveLength(1);
    expect(fireEvent.keyDown(notTyping.box, { key: 'j', ctrlKey: true })).toBe(false);
    expect(one('view-trace').getAttribute('aria-pressed')).toBe('true');
    expect(fireEvent.keyDown(notTyping.readOnlyArea, { key: 'J', ctrlKey: true, shiftKey: true })).toBe(false);
    expect(one('view-workflows').getAttribute('aria-pressed')).toBe('true');
    expect(fireEvent.keyDown(notTyping.date, { key: ',', ctrlKey: true })).toBe(false);
    expect(sheet()?.getAttribute('aria-label')).toBe('Settings');
  });

  it('are taken with Ctrl in the search and in a control of any kind too on Windows and Linux, and without the application', () => {
    const { typing, notTyping } = controls();
    const every = { ...typing, ...notTyping };
    for (const platform of ['win32', 'linux', undefined]) {
      cleanup();
      localStorage.removeItem('clavilux-sidebar');
      vi.stubGlobal('clavilux', platform ? { platform, setTheme: vi.fn(async () => {}), onFullScreen: () => () => {} } : undefined);
      const task = first();
      page(task);
      expect(fireEvent.keyDown(search(), { key: 'n', ctrlKey: true }), platform).toBe(false);
      expect(called(task.openSession), platform).toEqual([[]]);
      expect(fireEvent.keyDown(search(), { key: 'k', ctrlKey: true }), platform).toBe(false);
      expect(marked('commands'), platform).toHaveLength(1);
      expect(fireEvent.keyDown(search(), { key: 'b', ctrlKey: true }), platform).toBe(false);
      expect(marked('sidebar'), platform).toHaveLength(0);
      // Each Ctrl+B shows the list of tasks or hides it again, whatever the control that the keyboard is in, and so does B with
      // the key of the system held.
      expect(pressB(every, { ctrlKey: true }), platform).toEqual(all(every, 'taken'));
      expect(pressB(every, { metaKey: true }), platform).toEqual(all(every, 'taken'));
    }
  });

  it('begin no task and open no commands where that cannot be done', () => {
    const task = first({ connected: false, closed: '' });
    page(task);
    expect(chord('n')).toBe(false);
    expect(chord('k')).toBe(false);
    expect(task.openSession).not.toHaveBeenCalled();
    expect(box().value).toBe('');
    cleanup();
    const opening = first({ loading: true });
    page(opening);
    expect(chord('n')).toBe(false);
    expect(opening.openSession).not.toHaveBeenCalled();
  });

  it('leave the keyboard where it is when the page changes', () => {
    const task = first();
    const { now } = page(task);
    expect(document.activeElement).toBe(box());
    one('open-settings').focus();
    now(inTask(task, 's-2'));
    expect(document.activeElement).toBe(one('open-settings'));
  });

  it('hide the list from its own button too', () => {
    page(first());
    fireEvent.click(document.querySelector('[aria-label="Hide the list of tasks"]')!);
    expect(marked('sidebar')).toHaveLength(0);
  });
});

describe('a question of the agent, on the page', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-10-12T12:00:00Z'));
  });
  const settle = () => act(() => { vi.advanceTimersByTime(500); });

  it('is answered through the workspace, and the field says after a no what can be done', () => {
    const task = firstAtWork({ approval: asked() });
    const { now } = page(task);
    settle();
    fireEvent.click(one('consent-reject'));
    expect(called(task.answer)).toEqual([[7, 'rejected', false]]);
    now({ ...task, approval: null });
    expect(hint()).toBe('It was not done. You can tell Clavilux how to go about it instead.');
    // Once something is written, the field says what its keys do again.
    write('Use the other script.');
    expect(hint()).toBe('What you send with Ctrl+Enter is read as soon as running commands finish, and with Enter at the next step. Esc, pressed twice, stops the turn.');
  });

  it('says nothing of a no once the turn is over', () => {
    const task = firstAtWork({ approval: asked() });
    const { now } = page(task);
    settle();
    fireEvent.click(one('consent-reject'));
    now({ ...task, approval: null, status: statusOf() });
    expect(hint()).toBe(keysIdle);
    // Nor in the turn after it.
    now({ ...task, approval: null });
    expect(hint()).toBe('What you send with Ctrl+Enter is read as soon as running commands finish, and with Enter at the next step. Esc, pressed twice, stops the turn.');
  });

  it('never approves a command while the composer holds a draft', () => {
    const task = firstAtWork({ approval: asked() });
    page(task);
    settle();
    write('Stop. I need to check this.');
    fireEvent.keyDown(box(), { key: 'Enter', ctrlKey: true });
    expect(task.answer).not.toHaveBeenCalled();
  });

  it('passes on a yes, with whether it holds for longer', () => {
    const task = firstAtWork({ approval: asked({ standing: 'this command, word for word' }) });
    const { now } = page(task);
    settle();
    fireEvent.click(one('consent-always'));
    expect(called(task.answer)).toEqual([[7, 'allowed-once', true]]);
    expect(hint()).toBe('Clavilux waits for your answer.');
    now({ ...task, approval: null });
    expect(hint()).toBe('What you send with Ctrl+Enter is read as soon as running commands finish, and with Enter at the next step. Esc, pressed twice, stops the turn.');
  });

  it('has a card of its own for every question, and stops the turn from the card', () => {
    const task = firstAtWork({ approval: asked() });
    const { now } = page(task);
    settle();
    fireEvent.click(one('consent-once'));
    expect(called(task.answer)).toEqual([[7, 'allowed-once', false]]);
    now({ ...task, approval: asked({ requestId: 8, target: 'npm run build' }) });
    expect(one('consent-target').textContent).toBe('npm run build');
    // The next question waits out a first moment of its own, and is not taken for answered.
    expect((one('consent-once') as HTMLButtonElement).disabled).toBe(true);
    settle();
    fireEvent.click(one('consent-once'));
    expect(called(task.answer)).toEqual([[7, 'allowed-once', false], [8, 'allowed-once', false]]);
    fireEvent.click(one('consent-stop'));
    expect(task.cancel).toHaveBeenCalledTimes(1);
  });

  it('gives the keyboard to the field when the question is gone', () => {
    const task = firstAtWork({ approval: asked() });
    const { now } = page(task);
    box().blur();
    now({ ...task, approval: null });
    expect(document.activeElement).toBe(box());
  });
});

describe('what was sent and dropped unread', () => {
  const droppedAt = (seq: number) => ({
    ...projectEvents(working, false),
    dropped: [{ seq, source: 'steer', text: 'Mind the build.' }, { seq: seq + 1, source: 'plugin', text: 'A reminder.' }],
  });

  it('comes back into the field, before what is written there, and the field says so', () => {
    const task = firstAtWork({ openedAt: working.length });
    const { now } = page(task);
    write('A thought.');
    box().blur();
    now({ ...task, status: statusOf(), projection: droppedAt(working.length) });
    // What a plugin put in is not the user's to send again.
    expect(box().value).toBe('Mind the build.\nA thought.');
    expect(hint()).toBe(back);
    expect(document.activeElement).toBe(box());
    // It comes back once.
    now({ ...task, status: statusOf(), projection: droppedAt(working.length) });
    expect(box().value).toBe('Mind the build.\nA thought.');
    write('Mind the build, then.');
    expect(hint()).toBe(keysIdle);
  });

  it('is left alone where the log tells of it from an earlier time', () => {
    const task = first({ events: working, projection: droppedAt(3), openedAt: working.length });
    page(task);
    expect(box().value).toBe('');
    expect(hint()).toBe(keysIdle);
  });
});

describe('a service process that cannot be used', () => {
  it('is said to have ended, with what it wrote last, and a new start has the keyboard', () => {
    const task = first({ connected: false, closed: 'It ended with the code 3.', lastWords: ['Traceback', 'ValueError: there is no such profile'] });
    const { now } = page(task);
    expect(one('closed-what').textContent).toBe('The service process has ended.');
    expect(one('last-words').textContent).toBe('Traceback\nValueError: there is no such profile');
    expect(one('banner-closed').querySelector('details p')?.textContent).toBe('It ended with the code 3.');
    expect(document.activeElement).toBe(one('restart'));
    fireEvent.click(one('restart'));
    expect(task.reconnect).toHaveBeenCalledTimes(1);
    // The log is the shell's to show.
    expect(marked('show-log')).toEqual([]);
    // What was said before is still to be read.
    expect(one('title').textContent).toBe('Fix the parser.');
    // While it starts again, it is not asked to start once more.
    now({ ...task, loading: true });
    expect((one('restart') as HTMLButtonElement).disabled).toBe(true);
  });

  it('is said not to have started where it never answered, and says no more than is known', () => {
    page(workspaceWith({ hello: null, sessionId: null, status: null, connected: false, closed: '', folder: 'F:\\work' }));
    expect(one('closed-what').textContent).toBe('The service process could not be started.');
    expect(marked('last-words')).toEqual([]);
    expect(one('banner-closed').querySelector('details')).toBeNull();
    // There is nothing to welcome anyone to, and no field to write in.
    expect(marked('start')).toEqual([]);
    expect(document.querySelector('.dock')?.hasAttribute('hidden')).toBe(true);
  });

  it('shows its log where the shell can show it', () => {
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), notify: vi.fn(async () => {}) });
    const task = first({ connected: false, closed: 'It ended with the code 3.' });
    page(task);
    fireEvent.click(one('show-log'));
    expect(task.showLog).toHaveBeenCalledTimes(1);
  });

  it('says of a task that has stopped that it takes nothing more', () => {
    const task = first({ status: statusOf({ status: 'stopped', detail: 'The log could not be written.' }) });
    const { now } = page(task);
    expect(one('banner-stopped').querySelector('p')?.textContent)
      .toBe('This task has stopped and takes nothing more. Start Clavilux again to go on with it.');
    expect(one('banner-stopped').querySelector('details p')?.textContent).toBe('The log could not be written.');
    expect(document.activeElement).toBe(one('restart'));
    fireEvent.click(one('restart'));
    expect(task.reconnect).toHaveBeenCalledTimes(1);
    expect(marked('banner-closed')).toEqual([]);
    now({ ...task, loading: true });
    expect((one('restart') as HTMLButtonElement).disabled).toBe(true);
    // Where the service process is gone as well, that is what is said.
    now({ ...task, connected: false, closed: 'It ended with the code 3.' });
    expect(marked('banner-stopped')).toEqual([]);
    expect(marked('banner-closed')).toHaveLength(1);
  });

  it('says of a request that failed what failed, until that is put away', () => {
    const task = first({ error: 'The service did not know the session.' });
    page(task);
    expect([...one('banner-error').querySelectorAll('p')].map(said => said.textContent))
      .toEqual(['That did not go through.', 'The service did not know the session.']);
    fireEvent.click(one('banner-error').querySelector('[aria-label="Close"]')!);
    expect(task.clearError).toHaveBeenCalledTimes(1);
  });

  it('says of what failed because the service is gone only that the service is gone', () => {
    page(first({ connected: false, closed: 'It ended with the code 3.', error: 'The service process has ended.' }));
    expect(marked('banner-error')).toEqual([]);
    expect(marked('banner-closed')).toHaveLength(1);
  });

  it('says that a start takes long, and lets it be given up then', () => {
    vi.useFakeTimers();
    const task = workspaceWith({ hello: null, sessionId: null, status: null, loading: true, folder: 'F:\\work' });
    page(task);
    expect(one('starting').querySelector('[role="status"]')?.textContent).toBe('Starting Clavilux in F:\\work.');
    expect(marked('cancel-start')).toEqual([]);
    act(() => { vi.advanceTimersByTime(2999); });
    expect(marked('still-starting')).toEqual([]);
    act(() => { vi.advanceTimersByTime(1); });
    expect(one('still-starting').textContent).toBe('It is still starting.');
    fireEvent.click(one('cancel-start'));
    expect(task.cancelStart).toHaveBeenCalledTimes(1);
    // The field is not there to be written in before there is a task.
    expect(document.querySelector('.dock')?.hasAttribute('hidden')).toBe(true);
  });

  it('counts the events of a long log as they are read, and shows the conversation when all are there', () => {
    const task = first({ loading: true, reading: { read: 200, of: 5000 } });
    const { now } = page(task);
    expect(one('starting').querySelector('[role="status"]')?.textContent).toBe('Read 200 of 5000 events.');
    expect(marked('turn')).toEqual([]);
    expect(document.querySelector('.dock')?.hasAttribute('hidden')).toBe(true);
    now({ ...task, loading: false, reading: null });
    expect(marked('starting')).toEqual([]);
    expect(marked('turn')).toHaveLength(1);
    expect(document.querySelector('.dock')?.hasAttribute('hidden')).toBe(false);
    expect(one('title').textContent).toBe('Fix the parser.');
  });
});

describe('telling of what waits while the window is in the background', () => {
  const finished = log(...working.map(event => [event.type, event.data] as [string, Record<string, unknown>]), reply('The tests pass.'), end(2));
  const broken = log(...working.map(event => [event.type, event.data] as [string, Record<string, unknown>]), end(2, 'cancelled'));
  const bridge = () => {
    const notify = vi.fn(async (_notice: { title: string; body: string }) => {});
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), notify });
    return notify;
  };

  it('tells of a question once, and of how a turn ended', () => {
    const notify = bridge();
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    const task = firstAtWork();
    const { now } = page(task);
    expect(notify).not.toHaveBeenCalled();
    const asking = { ...task, approval: asked() };
    now(asking);
    expect(notify.mock.calls).toEqual([[{ target: 'conversation', id: 's-1', title: 'Clavilux needs your consent', body: 'npm test' }]]);
    now({ ...asking });
    expect(notify).toHaveBeenCalledTimes(1);
    // A call that is about no one thing is told of as the service sums it up.
    now({ ...task, approval: asked({ requestId: 8, target: null }) });
    expect(notify.mock.calls[1]).toEqual([{ target: 'conversation', id: 's-1', title: 'Clavilux needs your consent', body: 'Run a command.' }]);
    now({ ...task, status: statusOf(), events: finished, projection: projectEvents(finished, false) });
    expect(notify.mock.calls.slice(2)).toEqual([[{ target: 'conversation', id: 's-1', title: 'Clavilux has finished', body: 'Fix the parser.' }]]);
  });

  it('says that the agent has stopped where the turn did not end well, and where the service process ended', () => {
    const notify = bridge();
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    const task = firstAtWork();
    const { now } = page(task);
    now({ ...task, status: statusOf(), events: broken, projection: projectEvents(broken, false) });
    expect(notify.mock.calls).toEqual([[{ target: 'conversation', id: 's-1', title: 'The task stopped', body: 'Fix the parser.' }]]);
    now({ ...task, status: statusOf(), events: broken, projection: projectEvents(broken, false), connected: false, closed: 'It ended with the code 3.' });
    expect(notify.mock.calls.slice(1)).toEqual([[{ title: 'The task stopped', body: 'The service process has ended.' }]]);
  });

  it('says of a service process that never answered that it could not be started', () => {
    const notify = bridge();
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    const starting = workspaceWith({ hello: null, sessionId: null, status: null, loading: true });
    const { now } = page(starting);
    now({ ...starting, loading: false, connected: false, closed: '' });
    expect(notify.mock.calls).toEqual([[{ title: 'The task stopped', body: 'The service process could not be started.' }]]);
  });

  it('tells of nothing while the window has the keyboard', () => {
    const notify = bridge();
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const task = firstAtWork();
    const { now } = page(task);
    now({ ...task, approval: asked() });
    now({ ...task, status: statusOf(), events: finished, projection: projectEvents(finished, false) });
    now({ ...task, status: statusOf(), connected: false, closed: '' });
    expect(notify).not.toHaveBeenCalled();
  });

  it('tells of nothing where the user chose not to be told', () => {
    const notify = bridge();
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    localStorage.setItem('clavilux-tell-me', 'false');
    const task = firstAtWork();
    const { now } = page(task);
    now({ ...task, approval: asked() });
    now({ ...task, status: statusOf(), events: finished, projection: projectEvents(finished, false) });
    now({ ...task, status: statusOf(), events: finished, projection: projectEvents(finished, false), connected: false, closed: '' });
    expect(notify).not.toHaveBeenCalled();
    // The settings show the choice, and take it back.
    chord(',');
    const tell = one('tell-me') as HTMLInputElement;
    expect(tell.checked).toBe(false);
    fireEvent.click(tell);
    expect(localStorage.getItem('clavilux-tell-me')).toBe('true');
  });

  it('tells of a task that ran at a set time, once', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    const notify = bridge();
    const task = first();
    const { now } = page(task);
    const done = { id: 't1', name: 'News', session_id: 's-9', end: 'completed', told: 1 };
    now({ ...task, scheduled: done });
    now({ ...task, scheduled: { ...done } });
    expect(notify.mock.calls).toEqual([[{ target: 'schedules', title: 'News', body: 'Completed' }]]);
  });
});

describe('what the user said, said anew', () => {
  it('is put into the field before what is written there, with a line that says what sending it does', () => {
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}) });
    const task = first();
    const { now } = page(task);
    write('Mind the build.');
    fireEvent.click(one('said-edit'));
    expect(box().value).toBe('Fix the parser.\nMind the build.');
    expect(document.activeElement).toBe(box());
    expect(hint()).toBe('What you said is in the field. Sent, it is a new message, and what came after it stays in the task.');
    // Nothing is sent or changed in the task by it.
    expect(task.send).not.toHaveBeenCalled();
    expect(task.prompt).not.toHaveBeenCalled();
    write('Fix the parser again.');
    expect(hint()).toBe(keysIdle);
    fireEvent.click(one('said-edit'));
    now(inTask(task, 's-2'));
    expect(hint()).toBe(keysIdle);
  });
});

describe('the tools of a task in the bar above it', () => {
  it('have the agent plan, and leave that again, without a line in the conversation', async () => {
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}) });
    const task = first();
    const { now } = page(task);
    expect(one('plan').getAttribute('aria-pressed')).toBe('false');
    await act(async () => { fireEvent.click(one('plan')); });
    expect(called(task.send)).toEqual([['/plan on', true]]);
    const planning = { ...task, status: statusOf({ plan: true }) };
    now(planning);
    expect(one('plan').getAttribute('aria-pressed')).toBe('true');
    await act(async () => { fireEvent.click(one('plan')); });
    await act(async () => { fireEvent.click(one('status-plan')); });
    expect(called(task.send).slice(1)).toEqual([['/plan off', true], ['/plan off', true]]);
  });

  it('write the conversation into a page, and wait while the agent is at work', async () => {
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}) });
    const task = first();
    const { now } = page(task);
    await act(async () => { fireEvent.click(one('export')); });
    expect(called(task.send)).toEqual([['/export']]);
    now(firstAtWork());
    expect((one('export') as HTMLButtonElement).disabled).toBe(true);
    expect((one('plan') as HTMLButtonElement).disabled).toBe(true);
  });

  it('offer no plan in a conversation of no project', () => {
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}) });
    page(first({ chat: true }));
    expect(marked('plan')).toEqual([]);
    expect(marked('export')).toHaveLength(1);
  });

  it('ask for a plan before the first message, though not in a conversation of no project', async () => {
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}) });
    const task = inTask(first(), 's-3');
    const { now } = page(task);
    expect(one('plan').getAttribute('aria-pressed')).toBe('false');
    await act(async () => { fireEvent.click(one('plan')); });
    expect(called(task.send)).toEqual([['/plan on', true]]);
    now({ ...task, status: statusOf({ session_id: 's-3', plan: true }) });
    expect(one('plan').getAttribute('aria-pressed')).toBe('true');
    now({ ...task, chat: true });
    expect(marked('plan')).toEqual([]);
  });
});

describe('what the page is called and what stands at its top', () => {
  it('names the window after the folder and the page after what the task began with', () => {
    page(first());
    expect(document.title).toBe('work · Clavilux');
    expect(document.querySelector('.titlebar-project')?.textContent).toBe('work');
    expect(document.querySelector('.titlebar-project')?.getAttribute('title')).toBe('F:\\work');
    expect(one('title').textContent).toBe('Fix the parser.');
    expect(document.querySelector('.window')?.hasAttribute('data-native')).toBe(false);
  });

  it('calls a chat a chat, in the bar of the window and in its name', () => {
    page(workspaceWith({ chat: true, hello: { ...workspaceWith().hello!, cwd: 'C:\\Users\\me\\Clavilux\\chat' } }));
    expect(document.title).toBe('Chat · Clavilux');
    expect(document.querySelector('.titlebar-project')?.textContent).toBe('Chat');
    expect(document.querySelector('.titlebar-project')?.getAttribute('title')).toBe('C:\\Users\\me\\Clavilux\\chat');
  });

  it('names the window by itself before there is a folder', () => {
    page(workspaceWith({ hasProject: false, hello: null, sessionId: null, status: null, folder: null }));
    expect(document.title).toBe('Clavilux');
    expect(one('title').textContent).toBe('');
    // Without a project there is no list of tasks and no field, and the settings have a button of their own.
    expect(marked('sidebar')).toEqual([]);
    expect(document.querySelector('.dock')?.hasAttribute('hidden')).toBe(true);
    expect(document.activeElement).toBe(one('open-project-start'));
    fireEvent.click(one('open-settings'));
    expect(sheet()?.getAttribute('aria-label')).toBe('Settings');
  });

  it('counts on its button the calls that changed a file', () => {
    const changed = log(
      begin(1), user('Fix the parser.'),
      ['tool/call', { call_id: 'c-1', name: 'edit', arguments: JSON.stringify({ path: 'parser.py', old: 'teh', new: 'the' }) }],
      ['tool/result', { message: { role: 'tool', call_id: 'c-1', content: [{ type: 'text', text: 'Edited parser.py.' }] }, error: null }],
      // A call that failed changed nothing, and is not counted.
      ['tool/call', { call_id: 'c-2', name: 'write', arguments: JSON.stringify({ path: 'notes.md', text: 'x' }) }],
      ['tool/result', { message: { role: 'tool', call_id: 'c-2', content: [{ type: 'text', text: 'Denied.' }] }, error: { code: 'DENIED', reason: 'Denied.' } }],
      reply('It is fixed.'), end(1),
    );
    page(first({ events: changed }));
    expect(one('show-changes').textContent).toBe('Changes1');
    fireEvent.click(one('show-changes'));
    expect(one('inspector').querySelectorAll('.steps > *')).toHaveLength(1);
  });

  it('opens the panel at what changed or at the details, and closes it from the panel', () => {
    page(first());
    expect(one('show-changes').textContent).toBe('Changes');
    // A click puts the keyboard on the button, as a browser does.
    one('show-changes').focus();
    fireEvent.click(one('show-changes'));
    expect(one('inspector').getAttribute('aria-label')).toBe('Changes');
    // The keyboard goes to the tab that it opens at.
    expect(document.activeElement?.id).toBe('inspector-tab-changes');
    // The panel has the two ways into it itself.
    expect(marked('show-changes')).toEqual([]);
    const close = document.querySelector<HTMLElement>('.inspector-head > [aria-label="Close"]')!;
    close.focus();
    fireEvent.click(close);
    expect(marked('inspector')).toEqual([]);
    // Closed, it gives the keyboard back to the button that opened it.
    expect(document.activeElement).toBe(one('show-changes'));
    one('show-details').focus();
    fireEvent.click(one('show-details'));
    expect(document.activeElement?.id).toBe('inspector-tab-details');
    act(() => { (document.activeElement as HTMLElement).blur(); });
    fireEvent.click(document.querySelector('.inspector-head > [aria-label="Close"]')!);
    expect(document.activeElement).toBe(one('show-details'));
    fireEvent.click(one('show-details'));
    expect(one('inspector').getAttribute('aria-label')).toBe('Details');
  });

  it('opens the details from how full the context is, and the settings from what the task may do', () => {
    const seen: Element[] = [];
    Element.prototype.scrollIntoView = function scrollIntoView(this: Element) { seen.push(this); };
    page(first({ projection: { ...projectEvents(said, false), lastInputTokens: 2000 } }));
    fireEvent.click(one('status-context'));
    expect(one('inspector').getAttribute('aria-label')).toBe('Details');
    fireEvent.click(one('status-may'));
    expect(sheet()?.getAttribute('aria-label')).toBe('Settings');
    expect(seen.map(part => part.querySelector('h3')?.textContent)).toEqual(['Permissions']);
  });

  it('shows the page of a new task for a task in which nothing was said, with the field in it', () => {
    const seen: Element[] = [];
    Element.prototype.scrollIntoView = function scrollIntoView(this: Element) { seen.push(this); };
    const skills = [{ name: 'review', description: 'Look a change over.', user_invocable: true, model_invocable: true }];
    const task = inTask(first({ skills }), 's-3');
    page(task);
    expect(one('title').textContent).toBe('');
    expect(marked('show-changes')).toEqual([]);
    // Only a plan can be asked for before anything is said.
    expect(marked('plan')).toHaveLength(1);
    expect(marked('export')).toEqual([]);
    expect(document.querySelector('.stage')?.hasAttribute('data-empty')).toBe(true);
    expect(one('start').querySelector('h2')?.textContent).toBe('What shall we work on?');
    // The tasks that were worked on last, and the skills that there are.
    expect([...one('recent').querySelectorAll('.task-name')].map(name => name.textContent)).toEqual(['Fix the parser.', 'Write the notes.']);
    fireEvent.click(one('recent').querySelectorAll('button')[1]);
    expect(called(task.openSession)).toEqual([['s-2']]);
    box().blur();
    fireEvent.click(one('skill'));
    expect(box().value).toBe('/skill review ');
    expect(document.activeElement).toBe(box());
    fireEvent.click(one('start-may'));
    expect(seen.map(part => part.querySelector('h3')?.textContent)).toEqual(['Permissions']);
  });
});

describe('a turn that failed for its key, on the page', () => {
  const noKey = log(
    begin(1), user('/what is the mean of 1, 2 and 3?'), header('deepseek'),
    failed('AUTH', 'there is no API key for deepseek', null), end(1, 'error', 'AUTH: there is no API key for deepseek'),
  );
  const withKey = { use: 'deepseek', services: [service('deepseek', 'DeepSeek', { key: 'stored' })] };

  it('is given to the agent again as it was said, whatever it begins with', async () => {
    const task = first({ events: noKey, services: withKey });
    page(task);
    await act(async () => { fireEvent.click(one('ending-again')); });
    expect(called(task.prompt)).toEqual([['/what is the mean of 1, 2 and 3?']]);
    expect(task.send).not.toHaveBeenCalled();
  });

  it('sums up earlier messages where the context was too long for the model', async () => {
    const tooLong = log(
      begin(1), user('Go on.'), header('deepseek'),
      failed('CONTEXT_WINDOW_EXCEEDED', 'the request is longer than the context of the model', 400),
      end(1, 'error', 'CONTEXT_WINDOW_EXCEEDED: the request is longer than the context of the model'),
    );
    const task = first({ events: tooLong });
    page(task);
    expect(one('ending-action').textContent).toBe('Sum up earlier messages');
    await act(async () => {
      fireEvent.click(one('ending-action'));
      // One press does it once.
      fireEvent.click(one('ending-action'));
    });
    expect(called(task.send)).toEqual([['/compact']]);
  });

  it('leads to the part of the settings where the key is set up', () => {
    const seen: Element[] = [];
    Element.prototype.scrollIntoView = function scrollIntoView(this: Element) { seen.push(this); };
    page(first({ events: noKey, services: withKey }));
    fireEvent.click(one('ending-action'));
    expect(sheet()?.getAttribute('aria-label')).toBe('Settings');
    expect(seen.map(part => part.querySelector('h3')?.textContent)).toEqual(['Model']);
  });

  it('is not given again while something is being sent', async () => {
    const task = first({ events: noKey, services: withKey, sending: true });
    page(task);
    await act(async () => { fireEvent.click(one('ending-again')); });
    expect(task.prompt).not.toHaveBeenCalled();
  });
});

describe('the opening', () => {
  it('is shown at the first start, with the page behind it out of reach, and not at the next', () => {
    localStorage.clear();
    const task = first();
    const { unmount } = page(task);
    expect(marked('opening')).toHaveLength(1);
    const shell = document.querySelector('.shell')!;
    expect([shell.hasAttribute('inert'), shell.getAttribute('aria-hidden')]).toEqual([true, 'true']);
    // No key of the page does anything behind it.
    expect(chord(',')).toBe(false);
    expect(sheet()).toBeNull();
    // That the opening was on the screen is kept from the first moment on.
    expect(localStorage.getItem(openingStorageKey)).toBe('seen');
    // A browser lets no keyboard into a part that is out of reach. The DOM of the tests does,
    // so the field is made to let go of it, as it would not have had it.
    box().blur();
    fireEvent.click(one('opening'));
    expect(marked('opening')).toEqual([]);
    expect([shell.hasAttribute('inert'), shell.getAttribute('aria-hidden')]).toEqual([false, null]);
    expect(document.activeElement).toBe(box());
    unmount();
    page(task);
    expect(marked('opening')).toEqual([]);
  });

  it('does not keep a question of the agent waiting behind it', () => {
    localStorage.clear();
    const task = firstAtWork();
    const { now } = page(task);
    expect(marked('opening')).toHaveLength(1);
    now({ ...task, approval: asked() });
    expect(marked('opening')).toEqual([]);
    expect(marked('consent')).toHaveLength(1);
  });

  it('is shown at every start where that was chosen, and at once where that is asked for', () => {
    page(first());
    chord(',');
    const every = one('play-opening') as HTMLInputElement;
    expect(every.checked).toBe(false);
    fireEvent.click(every);
    expect(localStorage.getItem(openingStorageKey)).toBe('always');
    fireEvent.click(button('Play the opening now'));
    // The settings make way for it.
    expect(sheet()).toBeNull();
    expect(marked('opening')).toHaveLength(1);
    cleanup();
    page(first());
    expect(marked('opening')).toHaveLength(1);
    fireEvent.click(one('opening'));
    chord(',');
    expect((one('play-opening') as HTMLInputElement).checked).toBe(true);
  });
});

describe('what the window looks like', () => {
  it('is chosen in the settings, shown at once and kept', () => {
    page(first());
    expect(document.documentElement.dataset.theme).toBe('moonveil');
    expect(document.documentElement.dataset.size).toBe('standard');
    chord(',');
    fireEvent.click(one('theme-moonwhite'));
    expect(document.documentElement.dataset.theme).toBe('moonwhite');
    expect(localStorage.getItem(themeStorageKey)).toBe('moonwhite');
    fireEvent.click(one('size-large'));
    expect(document.documentElement.dataset.size).toBe('large');
    expect(localStorage.getItem(sizeStorageKey)).toBe('large');
    cleanup();
    page(first());
    expect(document.documentElement.dataset.theme).toBe('moonwhite');
    expect(document.documentElement.dataset.size).toBe('large');
  });

  it('tells the shell of the theme, so that the frame of the window goes with it', () => {
    const setTheme = vi.fn(async (_theme: string) => {});
    vi.stubGlobal('clavilux', { setTheme });
    page(first());
    expect(setTheme.mock.calls).toEqual([['moonveil']]);
    expect(document.querySelector('.window')?.hasAttribute('data-native')).toBe(true);
    chord(',');
    fireEvent.click(one('theme-moonwhite'));
    expect(setTheme.mock.calls).toEqual([['moonveil'], ['moonwhite']]);
  });

  it('leaves room for the buttons of macOS at the left end of the bar, and takes it back in full screen', () => {
    let tell = (_full: boolean) => {};
    const stop = vi.fn();
    const onFullScreen = vi.fn((listener: (full: boolean) => void) => { tell = listener; return stop; });
    vi.stubGlobal('clavilux', { platform: 'darwin', setTheme: vi.fn(async () => {}), onFullScreen });
    const { unmount } = page(first());
    const frame = document.querySelector('.window')!;
    expect(frame.getAttribute('data-native')).toBe('darwin');
    expect(frame.hasAttribute('data-full-screen')).toBe(false);
    act(() => tell(true));
    expect(frame.hasAttribute('data-full-screen')).toBe(true);
    act(() => tell(false));
    expect(frame.hasAttribute('data-full-screen')).toBe(false);
    expect(onFullScreen).toHaveBeenCalledOnce();
    unmount();
    expect(stop).toHaveBeenCalledOnce();
  });

  it('names the system of the window, and hears of full screen on macOS only', () => {
    const onFullScreen = vi.fn(() => () => {});
    vi.stubGlobal('clavilux', { platform: 'win32', setTheme: vi.fn(async () => {}), onFullScreen });
    page(first());
    expect(document.querySelector('.window')?.getAttribute('data-native')).toBe('win32');
    expect(onFullScreen).not.toHaveBeenCalled();
  });

  it('writes the shortcut of the list of tasks with ⌘ on macOS, and with Ctrl elsewhere', () => {
    const titled = (label: string) => document.querySelector(`button[aria-label="${label}"]`)?.getAttribute('title');
    for (const [platform, written] of [['darwin', '⌘B'], ['win32', 'Ctrl+B'], [undefined, 'Ctrl+B']]) {
      cleanup();
      // Without a platform, the page is shown without the application, as in a browser.
      vi.stubGlobal('clavilux', platform ? { platform, setTheme: vi.fn(async () => {}), onFullScreen: () => () => {} } : undefined);
      page(first());
      expect(titled('Hide the list of tasks'), platform).toBe(`Hide the list of tasks (${written})`);
      chord('b');
      expect(titled('Show the list of tasks'), platform).toBe(`Show the list of tasks (${written})`);
      // The key is the same on every system: ⌘ is taken where Ctrl is.
      chord('b', { metaKey: true });
      expect(titled('Hide the list of tasks'), platform).toBe(`Hide the list of tasks (${written})`);
    }
  });

  it('counts as the language counts, and asks for the window of the key in the language of its words', async () => {
    localStorage.setItem('clavilux-language', 'zh');
    const task = first({
      projection: { ...projectEvents(said, false), lastInputTokens: 12_000 },
      services: { use: 'deepseek', services: [service('deepseek', 'DeepSeek')] },
    });
    page(task);
    fireEvent.click(one('status-context'));
    expect(one('inspector').textContent).toContain('1.2万');
    chord(',');
    await act(async () => { fireEvent.click(one('set-up-service')); });
    expect(called(task.setUpService)).toEqual([['deepseek', 'zh-CN']]);
  });

  it('speaks the language that was chosen, and says to the page which one it is', () => {
    page(first());
    expect(document.documentElement.lang).toBe('en');
    chord(',');
    fireEvent.change(one('language'), { target: { value: 'ja' } });
    expect(document.documentElement.lang).toBe('ja');
    expect(sheet()?.getAttribute('aria-label')).toBe('設定');
    expect(localStorage.getItem('clavilux-language')).toBe('ja');
    fireEvent.change(one('language'), { target: { value: 'zh' } });
    expect(document.documentElement.lang).toBe('zh-CN');
    // Going by the system again, nothing is kept: the next start asks the system anew.
    fireEvent.change(one('language'), { target: { value: 'system' } });
    expect(localStorage.getItem('clavilux-language')).toBeNull();
    expect(document.documentElement.lang).toBe('en');
  });
});

describe('the assistants in the settings', () => {
  it('are the one in Feishu and the one in WeCom, each under its own name and with its own words', () => {
    page(first());
    chord(',');
    expect(one('feishu').querySelector('h3')?.textContent).toBe('Assistant in Feishu');
    expect(one('feishu').textContent).toContain('The assistant in Feishu is set up here where the application runs the service itself');
    expect(one('wecom').querySelector('h3')?.textContent).toBe('Assistant in WeCom');
    expect(one('wecom').textContent).toContain('The assistant in WeCom is set up here where the application runs the service itself');
  });
});

describe('newer versions of the application', () => {
  const releaseOf = (version: string) => `https://github.com/Yueran-ML/agent-harness/releases/tag/desktop-v${version}`;
  const packaged = { version: '0.1.2', checks: true, licences: null, bundled: null };
  const newer = (version = '0.1.3') => ({ newer: { version, page: releaseOf(version) }, failure: null });
  /** A shell that opens pages, as the page asks it to. */
  const opening = () => {
    const openExternal = vi.fn(async (_address: string) => {});
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), openExternal });
    return openExternal;
  };
  /** What the settings say of the last question. */
  const state = () => one('update-state').textContent;
  const told = 'Clavilux 0.1.3 is out. Open the page to download it';

  it('are pointed to at the end of the bar of the window, and the button opens the page of the release', async () => {
    const openExternal = opening();
    held.updates = updatesWith({ about: packaged, found: newer() });
    page(first());
    const button_ = one('update-told');
    expect(button_.closest('.titlebar')?.lastElementChild).toBe(button_);
    expect(button_.textContent).toBe('Update 0.1.3');
    expect([button_.getAttribute('aria-label'), button_.getAttribute('title')]).toEqual([told, told]);
    await act(async () => { fireEvent.click(button_); });
    expect(openExternal.mock.calls).toEqual([[releaseOf('0.1.3')]]);
  });

  it('are pointed to only where one was found and not skipped', () => {
    held.updates = updatesWith({ about: packaged, found: { newer: null, failure: null } });
    const { now } = page(first());
    expect(marked('update-told')).toEqual([]);
    held.updates = updatesWith({ about: packaged, found: { newer: null, failure: 'network' } });
    now(first());
    expect(marked('update-told')).toEqual([]);
    held.updates = updatesWith({ about: packaged, found: newer('0.1.4') });
    now(first());
    expect(one('update-told').textContent).toBe('Update 0.1.4');
    cleanup();
    localStorage.setItem('clavilux-update-skipped', '0.1.4');
    const again = page(first());
    expect(marked('update-told')).toEqual([]);
    held.updates = updatesWith({ about: packaged, found: newer('0.1.5') });
    again.now(first());
    expect(one('update-told').textContent).toBe('Update 0.1.5');
  });

  it('are not pointed to over the opening', () => {
    localStorage.removeItem(openingStorageKey);
    held.updates = updatesWith({ about: packaged, found: newer() });
    page(first());
    expect(marked('opening')).toHaveLength(1);
    expect(marked('update-told')).toEqual([]);
    fireEvent.click(one('opening'));
    expect(one('update-told').textContent).toBe('Update 0.1.3');
  });

  it('are looked for by the application itself, unless the user says no in the settings', () => {
    held.updates = updatesWith({ about: packaged });
    page(first());
    expect(held.checking).toBe(true);
    chord(',');
    const checking = one('check-updates') as HTMLInputElement;
    expect(checking.checked).toBe(true);
    fireEvent.click(checking);
    expect([held.checking, checking.checked]).toEqual([false, false]);
    expect(localStorage.getItem('clavilux-check-updates')).toBe('false');
    // The next start goes by what was chosen.
    cleanup();
    page(first());
    expect(held.checking).toBe(false);
    chord(',');
    fireEvent.click(one('check-updates'));
    expect(held.checking).toBe(true);
    expect(localStorage.getItem('clavilux-check-updates')).toBe('true');
  });

  it('show in the settings the version that runs, and that one from source looks for none', () => {
    held.updates = updatesWith({ about: { version: '0.1.2', checks: false, licences: null, bundled: null } });
    page(first());
    chord(',');
    expect(one('desktop-version').textContent).toBe('Desktop application 0.1.2.');
    expect(one('updates').textContent).toContain('Run from source, the application does not look for newer versions.');
    expect([marked('check-updates'), marked('check-now'), marked('update-state')]).toEqual([[], [], []]);
  });

  it('show nothing in the settings where the shell said nothing of the application', () => {
    page(first());
    chord(',');
    expect(one('updates').textContent).toBe('Updates');
  });

  it('show in the settings what the last question found, and ask now where the user asks', async () => {
    const openExternal = opening();
    const asking = updatesWith({ about: packaged, asking: true, found: newer() });
    held.updates = asking;
    const { now } = page(first());
    chord(',');
    expect(state()).toBe('Asking GitHub for the newest version.');
    expect((one('check-now') as HTMLButtonElement).disabled).toBe(true);
    // While it asks, nothing of an earlier answer is offered.
    expect([marked('update-open'), marked('update-skip')]).toEqual([[], []]);
    const shown = (given: Partial<Updates>) => {
      held.updates = updatesWith({ about: packaged, ...given });
      now(first());
      return state();
    };
    expect(shown({ found: null })).toBe('');
    expect(shown({ found: { newer: null, failure: null } })).toBe('This is the newest version.');
    expect(shown({ found: { newer: null, failure: 'network' } })).toBe('GitHub could not be reached.');
    expect(shown({ found: { newer: null, failure: 'busy' } })).toBe('GitHub turned the question away for now. Try again in a while.');
    expect(shown({ found: { newer: null, failure: 'unreadable' } })).toBe('No list of releases came from GitHub.');
    // A failure with no version that was found is said once, in the line itself.
    expect([marked('update-open'), marked('update-skip'), marked('update-failed')]).toEqual([[], [], []]);
    expect(shown({ found: newer() })).toBe('Clavilux 0.1.3 is out.');
    expect(marked('update-failed')).toEqual([]);
    expect((one('check-now') as HTMLButtonElement).disabled).toBe(false);
    await act(async () => { fireEvent.click(one('update-open')); });
    expect(openExternal.mock.calls).toEqual([[releaseOf('0.1.3')]]);
    const shownUpdates = held.updates as Updates;
    fireEvent.click(one('check-now'));
    expect(shownUpdates.checkNow).toHaveBeenCalledTimes(1);
    expect(asking.checkNow).not.toHaveBeenCalled();
    expect(one('updates').textContent).toContain('The check asks GitHub for the list of releases of Clavilux, and sends nothing else.');
    expect(one('desktop-version').textContent).toBe('Desktop application 0.1.2.');
    expect(one('updates').textContent).not.toContain('Run from source');
  });

  it('stay offered when a later look fails, which the settings say beneath', () => {
    const failed = { newer: { version: '0.1.3', page: releaseOf('0.1.3') }, failure: 'busy' as const };
    held.updates = updatesWith({ about: packaged, found: failed });
    const { now } = page(first());
    expect(one('update-told').textContent).toBe('Update 0.1.3');
    chord(',');
    expect(state()).toBe('Clavilux 0.1.3 is out.');
    expect(one('update-failed').textContent).toBe('GitHub turned the question away for now. Try again in a while.');
    expect([marked('update-open'), marked('update-skip')].map(found => found.length)).toEqual([1, 1]);
    // While it asks again, what the last look said is put away.
    held.updates = updatesWith({ about: packaged, found: failed, asking: true });
    now(first());
    expect([marked('update-failed'), marked('update-open')]).toEqual([[], []]);
  });

  it('can be skipped one version at a time', () => {
    held.updates = updatesWith({ about: packaged, found: newer() });
    const { now } = page(first());
    chord(',');
    fireEvent.click(one('update-skip'));
    expect(localStorage.getItem('clavilux-update-skipped')).toBe('0.1.3');
    expect([marked('update-told'), marked('update-skip')]).toEqual([[], []]);
    // The page of the release is still offered in the settings.
    expect(marked('update-open')).toHaveLength(1);
    expect(state()).toBe('Clavilux 0.1.3 is out.');
    // A version after the one that was skipped is pointed to again.
    held.updates = updatesWith({ about: packaged, found: newer('0.1.4') });
    now(first());
    expect(one('update-told').textContent).toBe('Update 0.1.4');
    expect(marked('update-skip')).toHaveLength(1);
  });
});

describe('how hard the model thinks', () => {
  const levels = ['default', 'off', 'low', 'high', 'max', 'ultra'];
  /** A service process that takes the command, and its status with the level in use and those on offer. */
  const knowing = { ...able, commands: [...able.commands, { name: 'effort', summary: '' }] };
  const thinking = (effort = 'high', efforts = levels, given: Partial<ReturnType<typeof statusOf>> = {}) => statusOf({
    model: { provider: 'deepseek', model: 'deepseek-flash', context_window: null, effort, efforts }, ...given,
  });
  const task = (given: Partial<Workspace> = {}) => first({ hello: knowing, status: thinking(), ...given });
  /** A shell that keeps the level that it is given, unless a test says otherwise. */
  const shell = (chooseEffort = vi.fn(async (_asked: unknown): Promise<unknown> => ({ effort: { name: 'deepseek', effort: 'max' } }))) => {
    vi.stubGlobal('clavilux', { setTheme: vi.fn(async () => {}), chooseEffort });
    return chooseEffort;
  };
  const options = () => marked('effort-option');
  const shown = () => options().map(option => [
    option.querySelector('.effort-name')!.textContent, option.querySelector('.effort-note')!.textContent,
  ]);
  const open = async (within: ParentNode = document) => {
    await act(async () => { fireEvent.click(within.querySelector('[data-test="effort-button"]')!); });
  };
  const pick = async (level: string) => {
    await act(async () => { fireEvent.click(options().find(option => option.dataset.level === level)!); });
  };
  const notKept = 'The level of thinking is in use now, and could not be kept for the next start.';

  it('stands beside the model and offers the levels of the service, each with what it does', async () => {
    shell();
    page(task());
    const button_ = one('effort-button');
    expect(button_.textContent).toBe('Thinking: High');
    expect(one('model-button').closest('.model-picker')!.nextElementSibling).toBe(button_.closest('.model-picker'));
    // It opens above the field, where the list of commands would stand, and puts that away.
    write('/');
    expect(marked('commands')).toHaveLength(1);
    await open();
    expect(marked('commands')).toEqual([]);
    expect(one('effort-panel').dataset.placement).toBe('up');
    // It is no higher than the room that it has, which the DOM of the tests makes the least.
    expect(one('effort-panel').style.maxHeight).toBe(`${LEAST_ROOM}px`);
    expect(shown()).toEqual([
      ['Default', 'As the service decides.'],
      ['Off', 'No thinking: the fastest answers.'],
      ['Low', 'A little thinking.'],
      ['High', 'Thinks the task through.'],
      ['Max', 'The most thinking that the model does.'],
      ['Ultra', 'The most thinking, and subagents that share the work and review it. The slowest and most expensive, and only for this run.'],
    ]);
    // The level in use is marked, and the keyboard is in the list, on it.
    expect(options().filter(option => option.getAttribute('aria-current') === 'true').map(option => option.dataset.level)).toEqual(['high']);
    const list = document.activeElement as HTMLElement;
    expect(list.getAttribute('role')).toBe('listbox');
    expect(document.getElementById(list.getAttribute('aria-activedescendant')!)?.dataset.level).toBe('high');
  });

  it('tells the service process without a line in the conversation, and keeps the level for the next start', async () => {
    const chooseEffort = shell();
    const it_ = task();
    page(it_);
    await open();
    await pick('max');
    expect(called(it_.send)).toEqual([['/effort max', true]]);
    expect(chooseEffort.mock.calls).toEqual([[{ service: 'deepseek', effort: 'max' }]]);
    expect(it_.fail).not.toHaveBeenCalled();
    expect(marked('effort-panel')).toEqual([]);
    expect(document.activeElement).toBe(box());
    cleanup();
    // The level is kept for the service in use, whichever it is.
    page(task({ status: statusOf({ model: { provider: 'mine', model: 'mine-1', context_window: null, effort: 'high', efforts: levels } }) }));
    await open();
    await pick('off');
    expect(chooseEffort.mock.calls.at(-1)).toEqual([{ service: 'mine', effort: 'off' }]);
  });

  it('keeps ultra for this run alone, and nothing where the line was not taken or the level is the one in use', async () => {
    const chooseEffort = shell();
    const ultra = task();
    page(ultra);
    await open();
    await pick('ultra');
    expect(called(ultra.send)).toEqual([['/effort ultra', true]]);
    cleanup();
    const refused = task({ send: vi.fn(async () => false) });
    page(refused);
    await open();
    await pick('low');
    expect(called(refused.send)).toEqual([['/effort low', true]]);
    cleanup();
    const same = task();
    page(same);
    await open();
    await pick('high');
    expect(called(same.send)).toEqual([]);
    expect(chooseEffort).not.toHaveBeenCalled();
  });

  it('says that the level is in use and not kept, where the setup program does not keep it', async () => {
    shell(vi.fn(async () => ({ error: 'what is stored cannot be read' })));
    const told = task();
    page(told);
    await open();
    await pick('off');
    expect(called(told.fail)).toEqual([[`${notKept} What is stored cannot be read.`]]);
    cleanup();
    shell(vi.fn(async () => { throw new Error('That service is not among those that are set up.'); }));
    const late = task();
    page(late);
    await open();
    await pick('off');
    expect(called(late.fail)).toEqual([[`${notKept} That service is not among those that are set up.`]]);
  });

  it('is chosen with the keyboard, and Esc gives the keyboard back to the button', async () => {
    shell();
    const keyed = task({ status: thinking('default') });
    page(keyed);
    await open();
    const list = document.activeElement as HTMLElement;
    const at = () => document.getElementById(list.getAttribute('aria-activedescendant')!)?.dataset.level;
    fireEvent.keyDown(list, { key: 'ArrowUp' });
    expect(at()).toBe('ultra');
    fireEvent.keyDown(list, { key: 'ArrowDown' });
    fireEvent.keyDown(list, { key: 'ArrowDown' });
    expect(at()).toBe('off');
    await act(async () => { fireEvent.keyDown(list, { key: 'Enter' }); });
    expect(called(keyed.send)).toEqual([['/effort off', true]]);
    // Opened again, the keyboard is on the level in use: the service has not told of another yet.
    await open();
    const again = document.activeElement as HTMLElement;
    expect(document.getElementById(again.getAttribute('aria-activedescendant')!)?.dataset.level).toBe('default');
    fireEvent.keyDown(again, { key: 'Escape' });
    expect(marked('effort-panel')).toEqual([]);
    expect(document.activeElement).toBe(one('effort-button'));
  });

  it('opens below the field where it has too little room above and more below', async () => {
    shell();
    page(task());
    // A panel of 400 has 92 above its button, and more below it within the window.
    const putBack = standing(element => (element.dataset.test === 'effort-panel' ? [-300, 100]
      : element.classList.contains('effort-picker') ? [108, 240] : null));
    try {
      await open();
      expect(one('effort-panel').dataset.placement).toBe('down');
      expect(one('effort-panel').style.maxHeight).toBe(`${window.innerHeight - 240 - 8 - 8}px`);
    } finally {
      putBack();
    }
  });

  it('keeps the level that the keyboard is on in sight, once the panel has its height', async () => {
    // The level that was brought into sight, and how high the panel was at that moment.
    const seen: [string | undefined, string | undefined][] = [];
    Element.prototype.scrollIntoView = function scrollIntoView(this: Element) {
      seen.push([(this as HTMLElement).dataset.level, this.closest<HTMLElement>('[data-test="effort-panel"]')?.style.maxHeight]);
    };
    shell();
    page(task());
    await open();
    expect(seen.at(-1)).toEqual(['high', `${LEAST_ROOM}px`]);
    fireEvent.keyDown(document.activeElement!, { key: 'ArrowDown' });
    expect(seen.at(-1)).toEqual(['max', `${LEAST_ROOM}px`]);
  });

  it('can be looked at and not chosen while Clavilux is at work', async () => {
    shell();
    const busy = task({ status: thinking('high', levels, { status: 'running' }), events: working });
    page(busy);
    await open();
    expect(one('effort-panel').textContent).toContain('How hard the model thinks can be changed when Clavilux is at rest.');
    expect(options().every(option => option.getAttribute('aria-disabled') === 'true')).toBe(true);
    await pick('max');
    expect(called(busy.send)).toEqual([]);
    // A level that is out of reach does nothing: the panel stands, and the button says the level in use.
    expect(marked('effort-panel')).toHaveLength(1);
    expect(one('effort-button').textContent).toBe('Thinking: High');
  });

  it('can be used as the field can, at the foot of the field and in the settings', async () => {
    shell();
    const whenIdle = 'How hard the model thinks can be changed when Clavilux is at rest.';
    const choice = async (within: ParentNode) => {
      const opener = within.querySelector<HTMLButtonElement>('[data-test="effort-button"]')!;
      if (opener.disabled) return 'off';
      await open(within);
      const said = within.querySelector('[data-test="effort-panel"]')!.textContent!.includes(whenIdle) ? 'busy' : 'free';
      await open(within);
      return said;
    };
    for (const [given, expected] of [
      [{}, 'free'],
      [{ status: thinking('high', levels, { status: 'running' }), events: working }, 'busy'],
      [{ sending: true }, 'busy'],
      [{ loading: true }, 'off'],
      [{ connected: false }, 'off'],
      [{ status: thinking('high', levels, { status: 'stopped' }) }, 'off'],
    ] as [Partial<Workspace>, string][]) {
      page(task(given));
      expect(await choice(document.querySelector('.composer')!), JSON.stringify(given)).toBe(expected);
      chord(',');
      expect(await choice(sheet()!), `settings ${JSON.stringify(given)}`).toBe(expected);
      cleanup();
    }
    // Where there is no project, the field cannot be used.
    page(task({ hasProject: false }));
    expect(await choice(document.querySelector('.composer')!)).toBe('off');
  });

  it('offers the work of a team alone where the service is not told how much to think', async () => {
    shell();
    page(task({ status: thinking('default', ['default', 'ultra']) }));
    await open();
    expect(shown()).toEqual([
      ['Default', 'As the service decides.'],
      ['Ultra', 'Subagents that share the work and review it. The service is not asked to think harder. Only for this run.'],
    ]);
  });

  it('is offered by no program that does not know it, and not in a replay', () => {
    page(first({ status: thinking() }));
    expect(marked('effort-button')).toEqual([]);
    chord(',');
    expect(sheet()!.querySelectorAll('[data-test="effort-button"]')).toHaveLength(0);
    cleanup();
    page(task({ status: statusOf() }));
    expect(marked('effort-button')).toEqual([]);
    cleanup();
    page(task({ status: thinking('loud') }));
    expect(marked('effort-button')).toEqual([]);
    cleanup();
    page(task({ mode: 'mock' }));
    expect(marked('effort-button')).toEqual([]);
    chord(',');
    expect(sheet()!.querySelectorAll('[data-test="effort-button"]')).toHaveLength(0);
  });

  it('stands in the settings beside the model', async () => {
    shell();
    const set = task();
    page(set);
    chord(',');
    const settings = sheet()!;
    expect(settings.querySelectorAll('[data-test="effort-button"]')).toHaveLength(1);
    await open(settings);
    await pick('low');
    expect(called(set.send)).toEqual([['/effort low', true]]);
  });

  it('is closed by Esc from anywhere in its panel in the settings, and the settings stay open', async () => {
    shell();
    page(task());
    chord(',');
    await open(sheet()!);
    const panel = sheet()!.querySelector<HTMLElement>('[data-test="effort-panel"]')!;
    // The panel itself takes the keyboard where a click in it puts it there, and Esc from it closes the panel alone.
    expect(panel.tabIndex).toBe(-1);
    expect(fireEvent.keyDown(panel, { key: 'Escape' })).toBe(false);
    expect(sheet()!.querySelectorAll('[data-test="effort-panel"]')).toHaveLength(0);
    expect(sheet()?.getAttribute('aria-label')).toBe('Settings');
  });

  it('says in the settings that a level that is chosen there is not kept, until they are closed', async () => {
    const chooseEffort = shell(vi.fn(async () => ({ error: 'what is stored cannot be read' })));
    page(task());
    chord(',');
    await open(sheet()!);
    await pick('off');
    const said = sheet()!.querySelector('[data-test="model-not-kept"]')!;
    expect(said.getAttribute('role')).toBe('alert');
    expect(said.textContent).toBe(`${notKept} What is stored cannot be read.`);
    // A level that is kept after it says nothing more of the one before.
    chooseEffort.mockImplementation(async () => ({ effort: { name: 'deepseek', effort: 'max' } }));
    await open(sheet()!);
    await pick('max');
    expect(sheet()!.querySelectorAll('[data-test="model-not-kept"]')).toHaveLength(0);
    chooseEffort.mockImplementation(async () => ({ error: 'what is stored cannot be read' }));
    await open(sheet()!);
    await pick('low');
    expect(sheet()!.querySelectorAll('[data-test="model-not-kept"]')).toHaveLength(1);
    // Closed and opened again, the settings say nothing of it.
    fireEvent.click(button('Done', sheet()!));
    chord(',');
    expect(sheet()!.querySelectorAll('[data-test="model-not-kept"]')).toHaveLength(0);
  });
});

describe('the trace of the task that is open', () => {
  const view = () => (marked('trace').length > 0 ? 'trace' : marked('talk').length > 0 ? 'conversation' : 'neither');

  it('stands in the place of the conversation, from the title bar and with Ctrl+J', () => {
    page(first());
    expect(one('views').getAttribute('aria-label')).toBe('View of the task');
    expect(one('view-conversation').getAttribute('aria-pressed')).toBe('true');
    expect(one('view-trace').getAttribute('title')).toMatch(/^Trace \(.+J\)$/);
    expect(view()).toBe('conversation');
    fireEvent.click(one('view-trace'));
    expect(view()).toBe('trace');
    expect(one('view-trace').getAttribute('aria-pressed')).toBe('true');
    // The field stays where it is.
    expect(marked('composer')).toHaveLength(1);
    expect(chord('j')).toBe(true);
    expect(view()).toBe('conversation');
    chord('j');
    expect(view()).toBe('trace');
  });

  it('is remembered for each task, and a task that was not looked at shows its conversation', () => {
    const shown = page(first());
    fireEvent.click(one('view-trace'));
    shown.now(first({ sessionId: 's-2' }));
    expect(view()).toBe('conversation');
    shown.now(first({ sessionId: 's-1' }));
    expect(view()).toBe('trace');
  });

  it('is not offered where no task is open, or where the task has nothing in it yet', () => {
    page(first({ hasProject: false }));
    expect(marked('views')).toEqual([]);
    expect(chord('j')).toBe(false);
    cleanup();
    page(first({ events: [], hello: { ...able, features: ['workflows'] } }));
    expect(marked('view-conversation')).toEqual([]);
    expect(marked('view-trace')).toEqual([]);
    expect(marked('view-workflows')).toHaveLength(1);
    expect(chord('j')).toBe(false);
  });

  it('has no view of workflows where the service offers none, and no key that opens one', () => {
    page(first());
    expect(marked('view-trace')).toHaveLength(1);
    expect(marked('view-workflows')).toEqual([]);
    expect(chord('J', { ctrlKey: true, shiftKey: true })).toBe(false);
    expect(one('view-conversation').getAttribute('aria-pressed')).toBe('true');
    cleanup();
    page(first({ events: [] }));
    expect(marked('views')).toEqual([]);
  });

  it('counts what the agents of the runs wait for the user to allow', () => {
    const offering = { ...able, features: ['workflows'] };
    const asking = { ...asked({ run_id: 'wr-1' }), run_id: 'wr-1' };
    const shown = page(first({ hello: offering }));
    expect(marked('workflows-waiting')).toEqual([]);
    shown.now(first({ hello: offering, runQuestions: [asking, { ...asking, requestId: 8, call_id: 'c-2' }] }));
    expect(one('workflows-waiting').textContent).toBe('2');
    expect(one('workflows-waiting').title).toBe('Waiting for you 2');
  });
});

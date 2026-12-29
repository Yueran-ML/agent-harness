// @vitest-environment jsdom
/**
 * The tools of a task beside its conversation: what it cost and planning on the status line, what
 * the user says of a turn and going back, tasks at set times and the conversations of their runs,
 * worktrees, the groups of QQ, and pictures that are pasted.
 */
import { act, cleanup, fireEvent, render, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ClaviluxBridge } from '../src/bridge';
import App from '../src/app/App';
import { Conversation } from '../src/app/Conversation';
import { openingStorageKey } from '../src/app/opening';
import { QqGroups } from '../src/app/QqGroups';
import { Schedules } from '../src/app/Schedules';
import { spentOf, StatusLine } from '../src/app/StatusLine';
import { Worktrees } from '../src/app/Worktrees';
import { failureOf, formOf, groupsOf, sameFolder, schedulesOf, taskOf, whenOf, worktreesOf, type Schedule } from '../src/app/work';
import { RpcError } from '../src/transport';
import { en } from '../src/messages/en';
import { zhCN } from '../src/messages/zh-CN';
import { projectEvents } from '../src/state';
import type { Workspace } from '../src/useWorkspace';
import { begin, end, gitHubWith, likeABrowser, log, reply, statusOf, user, workspaceWith, type Written } from './mounted';

// The page as a whole, where a test draws it, shows the workspace that the test holds in its hand. The assistants, the music
// and the opening are parts of their own and are not drawn here.
const held = vi.hoisted(() => ({ workspace: null as unknown, github: null as unknown }));
vi.mock('../src/useWorkspace', () => ({ useWorkspace: () => held.workspace }));
vi.mock('../src/useUpdates', () => ({ useUpdates: () => ({ about: null, found: null, asking: false, checkNow: () => {} }) }));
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
vi.mock('../src/StartupVideo', () => ({ StartupVideo: () => null }));

beforeEach(likeABrowser);
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  delete window.clavilux;
});

const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => {
  const [found] = marked(name);
  if (!found) throw new Error(`Nothing is marked ${name}.`);
  return found;
};

/** A shell that answers what a test says, and nothing else. */
function shellWith(calls: Partial<ClaviluxBridge>): void {
  window.clavilux = { keepOpen: async () => {}, closeAfterRuns: async () => {}, ...calls } as ClaviluxBridge;
}

const kept = (turn: number): Written => ['checkpoint', { turn, commit: 'c0ffee' }];
const judged = (turn: number, right: boolean): Written => ['verdict', { turn, right }];

describe('what the shell answers', () => {
  it('is read as far as it says what a task, a worktree or a group is', () => {
    expect(schedulesOf({
      schedules: [
        { id: 't1', name: 'News', cwd: 'F:\\work', prompt: 'Sum up.', every: 'week', weekday: 'wed', at: '18:30', missed: 'skip', enabled: false, last: 5, last_end: 'completed', last_session: 's-9' },
        { id: 't2', name: 'Often', cwd: '/w', every: 'minutes', minutes: 10 },
        { id: 't3', name: 'Broken', cwd: '/w', every: 'fortnight' },
        'nothing',
      ],
    })).toEqual([
      { id: 't1', name: 'News', cwd: 'F:\\work', prompt: 'Sum up.', every: 'week', minutes: null, at: '18:30', weekday: 'wed', missed: 'skip', enabled: false, last: 5, lastEnd: 'completed', lastSession: 's-9' },
      { id: 't2', name: 'Often', cwd: '/w', prompt: '', every: 'minutes', minutes: 10, at: null, weekday: null, missed: 'run', enabled: true, last: null, lastEnd: null, lastSession: null },
    ]);
    expect(schedulesOf(null)).toEqual([]);
    expect(worktreesOf({ worktrees: [{ name: 'a', path: '/p/a', branch: 'clavilux/a' }, { name: 'b' }] }))
      .toEqual([{ name: 'a', path: '/p/a', branch: 'clavilux/a' }]);
    expect(groupsOf({ groups: [{ id: 'G1', name: null, memory: 4, most: 4000 }, { id: 'G2', name: 'Home' }, { name: 'x' }] }))
      .toEqual([{ id: 'G1', name: null, memory: 4, most: 4000 }, { id: 'G2', name: 'Home', memory: 0, most: 0 }]);
  });

  it('knows a folder however the shell writes it, on Windows whatever the case and the slashes', () => {
    expect(sameFolder('F:\\Work\\film\\', 'f:/work/film', 'win32')).toBe(true);
    expect(sameFolder('F:\\work', 'F:\\work\\film', 'win32')).toBe(false);
    expect(sameFolder('/home/me/Film/', '/home/me/Film', 'linux')).toBe(true);
    expect(sameFolder('/home/me/Film', '/home/me/film', 'linux')).toBe(false);
    // On Linux the two ways of writing an accent, as one letter or as an e followed by it, name two folders, as two cases of a letter do.
    expect(sameFolder('/home/me/Café', '/home/me/Café', 'linux')).toBe(false);
  });

  it('says what failed without the channel that it came through', () => {
    expect(failureOf(new Error("Error invoking remote method 'clavilux:worktrees': Error: git failed: no"))).toBe('git failed: no');
    expect(failureOf('plain')).toBe('plain');
  });
});

describe('when a task runs', () => {
  const task = (changes: Partial<Schedule>): Schedule => ({
    id: 't', name: 'n', cwd: '/w', prompt: 'p', every: 'day', minutes: null, at: '09:00', weekday: null,
    missed: 'run', enabled: true, last: null, lastEnd: null, lastSession: null, ...changes,
  });

  it('is said in the words of the page', () => {
    expect(whenOf(en, task({ every: 'minutes', minutes: 30, at: null }))).toBe('every 30 minutes');
    expect(whenOf(en, task({ every: 'hour', at: ':05' }))).toBe('every hour at minute 05');
    expect(whenOf(en, task({}))).toBe('every day at 09:00');
    expect(whenOf(en, task({ every: 'week', weekday: 'wed', at: '18:30' }))).toBe('every Wednesday at 18:30');
    expect(whenOf(zhCN, task({ every: 'week', weekday: 'sun', at: '08:00' }))).toBe('每周日 08:00');
  });

  it('is asked for only where the form holds the time that its kind needs', () => {
    const form = {
      name: ' News ', cwd: '/w', prompt: ' Sum up. ', every: 'day' as const, minutes: '30', time: '09:00', minute: '5',
      weekday: 'fri' as const, missed: 'skip' as const,
    };
    expect(taskOf(form)).toEqual({ name: 'News', cwd: '/w', prompt: 'Sum up.', every: 'day', at: '09:00', missed: 'skip' });
    expect(taskOf({ ...form, every: 'week' })).toMatchObject({ at: '09:00', weekday: 'fri' });
    expect(taskOf({ ...form, every: 'hour' })).toMatchObject({ at: ':05' });
    expect(taskOf({ ...form, every: 'minutes' })).toMatchObject({ minutes: 30 });
    expect(taskOf({ ...form, every: 'minutes', minutes: '4' })).toBeNull();
    expect(taskOf({ ...form, every: 'hour', minute: '60' })).toBeNull();
    expect(taskOf({ ...form, time: '24:00' })).toBeNull();
    expect(taskOf({ ...form, name: ' ' })).toBeNull();
    expect(taskOf({ ...form, cwd: '' })).toBeNull();
  });

  it('is put back into the form as it is, to be changed, and the form gives it back the same', () => {
    const kept = (changes: Partial<Schedule>) => {
      const one = task(changes);
      return taskOf({ ...formOf(one), cwd: one.cwd });
    };
    expect(formOf(task({ every: 'hour', at: ':05', missed: 'skip' }))).toMatchObject({ every: 'hour', minute: '5', time: '09:00', missed: 'skip' });
    expect(kept({ every: 'hour', at: ':05' })).toEqual({ name: 'n', cwd: '/w', prompt: 'p', every: 'hour', at: ':05', missed: 'run' });
    expect(kept({ every: 'minutes', minutes: 45, at: null })).toEqual({ name: 'n', cwd: '/w', prompt: 'p', every: 'minutes', minutes: 45, missed: 'run' });
    expect(kept({ every: 'week', weekday: 'sat', at: '18:30' })).toMatchObject({ every: 'week', weekday: 'sat', at: '18:30' });
    expect(kept({})).toMatchObject({ every: 'day', at: '09:00' });
  });
});

describe('the status line', () => {
  it('says what the task cost, in each currency, small amounts to two digits', () => {
    expect(spentOf({ USD: 0.012345 }, 'en')).toBe('$0.012');
    expect(spentOf({ USD: 1.5, CNY: 0.1 }, 'en')).toBe('$1.50 + CN¥0.1');
    expect(spentOf({ credits: 0.5 }, 'en')).toBe('0.5 credits');
    expect(spentOf({ USD: 0 }, 'en')).toBeNull();
    expect(spentOf(null, 'en')).toBeNull();
  });

  it('shows the cost, and plan mode, which a press leaves', () => {
    const onPlan = vi.fn();
    const workspace = workspaceWith({ status: statusOf({ spent: { USD: 0.25 }, plan: true }) });
    render(<StatusLine workspace={workspace} locale="en" onPermissions={vi.fn()} onDetails={vi.fn()} onPlan={onPlan} />);
    expect(one('status-money').textContent).toBe('~$0.25');
    expect(one('status-plan').textContent).toBe('Plan mode');
    fireEvent.click(one('status-plan'));
    expect(onPlan).toHaveBeenCalledTimes(1);
  });

  it('says that the models are not priced where nothing is counted, and marks the amount where some are not', () => {
    const shown = (status: Parameters<typeof statusOf>[0]) => render(
      <StatusLine workspace={workspaceWith({ status: statusOf(status) })} locale="en" onPermissions={vi.fn()} onDetails={vi.fn()} onPlan={vi.fn()} />,
    );
    shown({ spent: {}, unpriced: ['local/llama-3', 'my/model'] });
    expect(marked('status-money')).toEqual([]);
    expect(one('status-unpriced').textContent).toBe('Not priced');
    expect(one('status-unpriced').title).toBe('Clavilux knows no price for local/llama-3, my/model, so what their requests cost is not counted.');
    cleanup();
    shown({ spent: { USD: 0.25 }, unpriced: ['local/llama-3'] });
    expect(one('status-money').textContent).toBe('~$0.25');
    expect(one('status-unpriced-mark').getAttribute('aria-label')).toBe('Some models are not priced');
    expect(one('status-money').title).toContain('Clavilux knows no price for local/llama-3');
    expect(marked('status-unpriced')).toEqual([]);
    cleanup();
    // Every model priced, or no prices known at all: nothing is said of it.
    for (const unpriced of [[], null, undefined]) {
      shown({ spent: { USD: 0.25 }, unpriced });
      expect(marked('status-unpriced-mark')).toEqual([]);
      expect(one('status-money').title).toBe(en.hint.work.spent);
      cleanup();
    }
    shown({ spent: {}, unpriced: null });
    expect(marked('status-unpriced')).toEqual([]);
  });

  it('says neither where nothing was spent and the task does not plan', () => {
    render(<StatusLine workspace={workspaceWith({ status: statusOf({ spent: {} }) })} locale="en" onPermissions={vi.fn()} onDetails={vi.fn()} onPlan={vi.fn()} />);
    expect(marked('status-money')).toEqual([]);
    expect(marked('status-plan')).toEqual([]);
  });
});

describe('a turn that has ended', () => {
  const turns = log(begin(1), kept(1), user('Fix it.'), reply('Fixed.'), end(1), judged(1, false), judged(1, true), begin(2), user('More.'), reply('Done.'), end(2));

  it('is said to have done what was asked, or not, and the last word holds', () => {
    const workspace = workspaceWith({ events: turns });
    expect(projectEvents(turns).verdicts).toEqual({ 1: true });
    render(<Conversation workspace={workspace} onLink={() => {}} onAction={vi.fn()} />);
    const [first, second] = marked('turn-tools');
    expect(first.querySelector('[data-test="verdict-right"]')!.getAttribute('aria-pressed')).toBe('true');
    expect(second.querySelector('[data-test="verdict-right"]')!.getAttribute('aria-pressed')).toBe('false');
    fireEvent.click(second.querySelector('[data-test="verdict-wrong"]')!);
    expect(workspace.send).toHaveBeenCalledWith('/verdict wrong #2', true);
  });

  it('puts the files back as they were before it, once that is confirmed, where they were kept', async () => {
    const workspace = workspaceWith({ events: turns });
    expect(projectEvents(turns).kept).toEqual([1]);
    render(<Conversation workspace={workspace} onLink={() => {}} onAction={vi.fn()} />);
    // Only before the first turn were the files kept.
    expect(marked('rewind')).toHaveLength(1);
    await act(async () => { fireEvent.click(one('rewind')); });
    expect(workspace.rewindPreview).toHaveBeenCalledWith('s-1', 1);
    expect(one('rewind-ask').textContent).toContain('a.txt');
    expect(one('rewind-ask').textContent).toContain('before turn 1');
    expect(workspace.send).not.toHaveBeenCalled();
    fireEvent.click(one('rewind-yes'));
    expect(workspace.send).toHaveBeenCalledWith('/rewind 1 files');
    // Kept as it was, the turn offers it again.
    fireEvent.click(one('rewind'));
    fireEvent.click([...one('rewind-ask').querySelectorAll('button')].at(-1)!);
    expect(marked('rewind-ask')).toEqual([]);
    expect(workspace.send).toHaveBeenCalledTimes(1);
  });

  it('can be judged and gone back from only while the agent is at rest, and not in a chat', () => {
    render(<Conversation workspace={workspaceWith({ events: turns, chat: true, status: statusOf({ status: 'running' }) })} onLink={() => {}} onAction={vi.fn()} />);
    expect(marked('rewind')).toEqual([]);
    // What was said of the first turn still shows; the second has nothing to show.
    expect(marked('turn-tools')).toHaveLength(1);
    expect((one('verdict-right') as HTMLButtonElement).disabled).toBe(true);
  });
});

describe('the tasks that run at set times', () => {
  const listed = {
    schedules: [{ id: 't1', name: 'News', cwd: 'F:\\work', prompt: 'Sum up.', every: 'day', at: '09:00', enabled: true, last: Date.UTC(2026, 9, 26, 1), last_end: 'completed' }],
  };

  it('are listed, switched off and removed, and one is added in the folder of the project', async () => {
    const schedules = vi.fn(async (asked: Parameters<ClaviluxBridge['schedules']>[0]) => (asked.what === 'list' ? listed : {}));
    shellWith({ schedules });
    const workspace = workspaceWith();
    render(<Schedules workspace={workspace} language="en" />);
    await waitFor(() => expect(marked('schedule')).toHaveLength(1));
    expect(one('schedule').textContent).toContain('every day at 09:00');
    expect(one('schedule').textContent).toContain('completed');

    await act(async () => { fireEvent.click(one('schedule-on')); });
    expect(schedules).toHaveBeenCalledWith({ what: 'disable', id: 't1' });
    // A task is removed once it was asked whether to, and keeping it asks nothing of the program.
    fireEvent.click(one('schedule-remove'));
    expect(one('schedule-remove-ask').textContent).toContain('Remove the task News? It does not run again.');
    expect(document.activeElement).toBe(one('schedule-keep'));
    fireEvent.click(one('schedule-keep'));
    expect(marked('schedule-remove-ask')).toEqual([]);
    expect(schedules).not.toHaveBeenCalledWith({ what: 'remove', id: 't1' });
    fireEvent.click(one('schedule-remove'));
    await act(async () => { fireEvent.click(one('schedule-remove-sure')); });
    expect(schedules).toHaveBeenCalledWith({ what: 'remove', id: 't1' });
    expect(marked('schedule-remove-ask')).toEqual([]);

    expect(one('schedule-cwd').textContent).toBe('F:\\work');
    expect((one('schedule-add') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(one('schedule-name'), { target: { value: 'Weekly' } });
    fireEvent.change(one('schedule-prompt'), { target: { value: 'Look back.' } });
    fireEvent.change(one('schedule-every'), { target: { value: 'week' } });
    fireEvent.change(one('schedule-weekday'), { target: { value: 'fri' } });
    fireEvent.change(one('schedule-time'), { target: { value: '17:00' } });
    await act(async () => { fireEvent.click(one('schedule-add')); });
    expect(schedules).toHaveBeenCalledWith({
      what: 'add',
      task: { name: 'Weekly', cwd: 'F:\\work', prompt: 'Look back.', every: 'week', at: '17:00', weekday: 'fri', missed: 'run' },
    });
    expect((one('schedule-name') as HTMLInputElement).value).toBe('');
  });

  it('run in another folder that is chosen, and say what could not be done', async () => {
    const schedules = vi.fn(async (asked: Parameters<ClaviluxBridge['schedules']>[0]) => {
      if (asked.what === 'list') return { schedules: [] };
      throw new Error("Error invoking remote method 'clavilux:schedules': Error: the disk is full");
    });
    shellWith({ schedules });
    const workspace = workspaceWith({ chat: true, pickFolder: vi.fn(async () => 'G:\\elsewhere') });
    render(<Schedules workspace={workspace} language="en" />);
    await waitFor(() => expect(marked('schedules-none')).toHaveLength(1));
    expect(one('schedule-cwd').textContent).toBe('');
    await act(async () => { fireEvent.click(one('schedule-choose')); });
    expect(one('schedule-cwd').textContent).toBe('G:\\elsewhere');
    fireEvent.change(one('schedule-name'), { target: { value: 'N' } });
    fireEvent.change(one('schedule-prompt'), { target: { value: 'P' } });
    fireEvent.change(one('schedule-every'), { target: { value: 'minutes' } });
    fireEvent.change(one('schedule-minutes'), { target: { value: '15' } });
    await act(async () => { fireEvent.click(one('schedule-add')); });
    expect(one('schedules-failed').textContent).toBe('The tasks could not be changed. the disk is full');
  });

  it('are not offered where the program cannot be asked', async () => {
    const schedules = vi.fn(async () => { throw new Error('no program'); });
    shellWith({ schedules });
    render(<Schedules workspace={workspaceWith()} language="en" />);
    await act(async () => {});
    expect(marked('schedules')).toEqual([]);
  });

  it('are changed in the form that adds one, which holds the task as it is, and then adds again', async () => {
    const hourly = { schedules: [{ ...listed.schedules[0], every: 'hour', at: ':15', missed: 'skip' }] };
    const schedules = vi.fn(async (asked: Parameters<ClaviluxBridge['schedules']>[0]) => (asked.what === 'list' ? hourly : {}));
    shellWith({ schedules });
    render(<Schedules workspace={workspaceWith({ folder: 'F:\\home' })} language="en" />);
    await waitFor(() => expect(marked('schedule')).toHaveLength(1));
    expect(marked('schedule-editing')).toEqual([]);
    fireEvent.click(one('schedule-edit'));
    expect(one('schedule-editing').textContent).toBe('The form holds the task News. Saving it changes the task.');
    expect(one('schedule-edit').getAttribute('aria-pressed')).toBe('true');
    expect(document.activeElement).toBe(one('schedule-name'));
    expect((one('schedule-name') as HTMLInputElement).value).toBe('News');
    expect((one('schedule-prompt') as HTMLTextAreaElement).value).toBe('Sum up.');
    expect((one('schedule-every') as HTMLSelectElement).value).toBe('hour');
    expect((one('schedule-minute') as HTMLInputElement).value).toBe('15');
    expect((one('schedule-missed') as HTMLSelectElement).value).toBe('skip');
    expect(one('schedule-cwd').textContent).toBe('F:\\work');
    expect(one('schedule-add').textContent).toBe('Save the task');
    fireEvent.change(one('schedule-minute'), { target: { value: '45' } });
    await act(async () => { fireEvent.click(one('schedule-add')); });
    expect(schedules).toHaveBeenCalledWith({
      what: 'edit', id: 't1', task: { name: 'News', cwd: 'F:\\work', prompt: 'Sum up.', every: 'hour', at: ':45', missed: 'skip' },
    });
    // Saved, the form adds a task again, in the folder of the project.
    expect(marked('schedule-editing')).toEqual([]);
    expect(one('schedule-add').textContent).toBe('Add the task');
    expect((one('schedule-name') as HTMLInputElement).value).toBe('');
    expect(one('schedule-cwd').textContent).toBe('F:\\home');
    // A change that is given up changes nothing.
    fireEvent.click(one('schedule-edit'));
    fireEvent.click(one('schedule-edit-cancel'));
    expect(marked('schedule-editing')).toEqual([]);
    expect((one('schedule-name') as HTMLInputElement).value).toBe('');
    expect(schedules.mock.calls.filter(([asked]) => asked.what === 'edit')).toHaveLength(1);
  });

  it('run at once by the service of the project, and say why one did not', async () => {
    const schedules = vi.fn(async (asked: Parameters<ClaviluxBridge['schedules']>[0]) => (asked.what === 'list' ? listed : {}));
    shellWith({ schedules });
    const runSchedule = vi.fn<Workspace['runSchedule']>(async () => 's-run');
    render(<Schedules workspace={workspaceWith({ runSchedule })} language="en" />);
    await waitFor(() => expect(marked('schedule')).toHaveLength(1));
    expect(one('schedule-run').getAttribute('aria-label')).toBe('Run now');
    const lists = () => schedules.mock.calls.filter(([asked]) => asked.what === 'list').length;
    const before = lists();
    await act(async () => { fireEvent.click(one('schedule-run')); });
    expect(runSchedule.mock.calls).toEqual([['t1']]);
    // The list is asked again, and says that the task runs.
    expect(lists()).toBe(before + 1);
    expect(marked('schedule-not-run')).toEqual([]);
    for (const [problem, said] of [
      [new RpcError(1003, 'The task is running already.'), 'The task is running already.'],
      [new RpcError(-32602, 'There is no task t1.'), 'There is no such task any more.'],
      [new RpcError(-32601, 'No schedules here.'), 'The task could not be started. No schedules here.'],
    ] as const) {
      runSchedule.mockRejectedValueOnce(problem);
      await act(async () => { fireEvent.click(one('schedule-run')); });
      expect(one('schedule-not-run').textContent).toBe(said);
    }
  });

  it('are run at once by no chat, and not again while a run goes on', async () => {
    const running = { schedules: [{ ...listed.schedules[0], last_end: 'running', last_session: 's-7' }] };
    shellWith({ schedules: vi.fn(async () => running) });
    render(<Schedules workspace={workspaceWith()} language="en" />);
    await waitFor(() => expect(marked('schedule')).toHaveLength(1));
    expect((one('schedule-run') as HTMLButtonElement).disabled).toBe(true);
    expect(one('schedule-last').textContent).toContain('running');
    expect(marked('schedules-run-here')).toEqual([]);
    cleanup();
    render(<Schedules workspace={workspaceWith({ chat: true })} language="en" />);
    await waitFor(() => expect(marked('schedule')).toHaveLength(1));
    expect((one('schedule-run') as HTMLButtonElement).disabled).toBe(true);
    expect(one('schedules-run-here').textContent).toBe('A task is run at once from an open project.');
  });

  it('lead to the conversation of the last run of a task, where it began', async () => {
    const ran = { schedules: [{ ...listed.schedules[0], last_session: 's-9' }, { ...listed.schedules[0], id: 't2', last_session: null }] };
    shellWith({ schedules: vi.fn(async () => ran) });
    const onOpenRun = vi.fn();
    render(<Schedules workspace={workspaceWith()} language="en" onOpenRun={onOpenRun} />);
    await waitFor(() => expect(marked('schedule')).toHaveLength(2));
    expect(marked('schedule-open-run')).toHaveLength(1);
    expect(one('schedule-open-run').textContent).toBe('Open the task it ran');
    fireEvent.click(one('schedule-open-run'));
    expect(onOpenRun.mock.calls).toEqual([['s-9', 'F:\\work']]);
  });

  it('are listed again as a task that ran ends', async () => {
    const schedules = vi.fn(async () => listed);
    shellWith({ schedules });
    const { rerender } = render(<Schedules workspace={workspaceWith()} language="en" />);
    await waitFor(() => expect(marked('schedule')).toHaveLength(1));
    const before = schedules.mock.calls.length;
    rerender(<Schedules workspace={workspaceWith({ scheduled: { id: 't1', name: 'News', session_id: 's-9', end: 'completed', told: 5 } })} language="en" />);
    await act(async () => {});
    expect(schedules.mock.calls.length).toBe(before + 1);
  });
});

describe('the conversation of a run of a task at set times, opened from the settings', () => {
  /** A task that ran in a folder, as the program lists it, with the conversation of its run. */
  const ran = (cwd: string, session: string) => ({
    id: session, name: 'News', cwd, prompt: 'Sum up.', every: 'day', at: '09:00', enabled: true, last: 5, last_end: 'completed',
    last_session: session,
  });
  /** Draw the page of a workspace, after its opening was seen. */
  const page = (workspace: Workspace) => {
    localStorage.setItem(openingStorageKey, 'seen');
    held.workspace = workspace;
    held.github = gitHubWith();
    render(<App />);
  };
  /** Open the settings, where the tasks at set times are listed. */
  const openSettings = async () => {
    fireEvent.click(one('status-may'));
    await act(async () => {});
  };
  /** Open the conversation of the run of one of the tasks that the settings list. */
  const openRun = (at: number) => { fireEvent.click(marked('schedule-open-run')[at]); };
  /** Let the shell answer what the page asked of it. */
  const settle = () => act(() => new Promise<void>(resolve => { setTimeout(resolve, 0); }));

  afterEach(() => {
    localStorage.clear();
    delete document.documentElement.dataset.theme;
    delete document.documentElement.dataset.size;
  });

  it('is opened on macOS in the project that is open only where the shell says that the task runs in its folder', async () => {
    // A volume that tells the cases of the letters apart holds /Vol/Proj and /Vol/proj, two folders. The shell says so, as it
    // asks the disk, and the page cannot tell it by the names.
    const sameFolder = vi.fn(async (folder: string, cwd: string) => folder === cwd.replace(/\/$/, ''));
    shellWith({
      platform: 'darwin', setTheme: vi.fn(async () => {}), onFullScreen: () => () => {}, sameFolder,
      schedules: vi.fn(async () => ({ schedules: [ran('/Vol/Proj/', 's-here'), ran('/Vol/proj', 's-there')] })),
    });
    const workspace = workspaceWith({ folder: '/Vol/Proj' });
    page(workspace);
    await openSettings();
    openRun(1);
    // The settings are closed at once, and the page waits for the shell before it goes anywhere.
    expect(document.querySelector('dialog')).toBeNull();
    expect(workspace.openFolder).not.toHaveBeenCalled();
    await settle();
    expect(sameFolder.mock.calls).toEqual([['/Vol/Proj', '/Vol/proj']]);
    expect(vi.mocked(workspace.openFolder).mock.calls).toEqual([['/Vol/proj', 's-there']]);
    expect(workspace.openSession).not.toHaveBeenCalled();
    await openSettings();
    openRun(0);
    await settle();
    expect(vi.mocked(workspace.openSession).mock.calls).toEqual([['s-here']]);
    // Where the shell cannot say, the folder of the task is opened at the conversation of the run, which is there either way.
    sameFolder.mockRejectedValueOnce(new Error('The shell is gone.'));
    await openSettings();
    openRun(0);
    await settle();
    expect(vi.mocked(workspace.openFolder).mock.calls.at(-1)).toEqual(['/Vol/Proj/', 's-here']);
    expect(workspace.openSession).toHaveBeenCalledTimes(1);
  });

  it('is opened at once on Windows, where the page tells the folder of the project by its name and asks the shell nothing', async () => {
    const sameFolder = vi.fn(async () => false);
    shellWith({
      platform: 'win32', setTheme: vi.fn(async () => {}), sameFolder,
      schedules: vi.fn(async () => ({ schedules: [ran('f:/work/', 's-here'), ran('G:\\other', 's-there')] })),
    });
    const workspace = workspaceWith();
    page(workspace);
    // Nothing is waited for between the press and the conversation that it opens.
    await openSettings();
    openRun(0);
    expect(vi.mocked(workspace.openSession).mock.calls).toEqual([['s-here']]);
    await openSettings();
    openRun(1);
    expect(vi.mocked(workspace.openFolder).mock.calls).toEqual([['G:\\other', 's-there']]);
    expect(sameFolder).not.toHaveBeenCalled();
  });
});

describe('the worktrees of a project', () => {
  const found = { worktrees: [{ name: 'fix', path: 'F:\\work\\.clavilux\\worktrees\\fix', branch: 'clavilux/fix' }] };

  it('are made for a task, which is opened there, and merged after a yes', async () => {
    const worktrees = vi.fn(async (asked: Parameters<ClaviluxBridge['worktrees']>[0]) => (
      asked.what === 'add' ? { name: 'new-task', path: 'F:\\work\\.clavilux\\worktrees\\new-task' } : found));
    shellWith({ worktrees });
    const workspace = workspaceWith();
    render(<Worktrees workspace={workspace} />);
    await waitFor(() => expect(marked('worktree')).toHaveLength(1));
    expect(worktrees).toHaveBeenCalledWith({ what: 'list', cwd: 'F:\\work', name: undefined, force: false });

    fireEvent.change(one('worktree-name'), { target: { value: 'New task' } });
    await act(async () => { fireEvent.click(one('worktree-make')); });
    expect(worktrees).toHaveBeenCalledWith({ what: 'add', cwd: 'F:\\work', name: 'New task', force: false });
    expect(workspace.openFolder).toHaveBeenCalledWith('F:\\work\\.clavilux\\worktrees\\new-task');

    fireEvent.click(one('worktree-merge'));
    expect(one('worktree-ask').textContent).toContain('Merge the work of fix');
    await act(async () => { fireEvent.click(one('worktree-yes')); });
    expect(worktrees).toHaveBeenCalledWith({ what: 'merge', cwd: 'F:\\work', name: 'fix', force: false });
  });

  it('are removed with their work, but not the one that is open, and say what failed', async () => {
    const worktrees = vi.fn(async (asked: Parameters<ClaviluxBridge['worktrees']>[0]) => {
      if (asked.what === 'remove') throw new Error('git failed: it is locked');
      return { worktrees: [...found.worktrees, { name: 'open', path: 'f:/work/.clavilux/worktrees/open/', branch: 'clavilux/open' }] };
    });
    shellWith({ worktrees });
    render(<Worktrees workspace={workspaceWith({ folder: 'F:\\work\\.clavilux\\worktrees\\open' })} />);
    await waitFor(() => expect(marked('worktree')).toHaveLength(2));
    // The worktree that is open is shown as such, and cannot be ended from inside it.
    expect(marked('worktree-remove')).toHaveLength(1);
    fireEvent.click(one('worktree-remove'));
    await act(async () => { fireEvent.click(one('worktree-yes')); });
    expect(worktrees).toHaveBeenCalledWith({ what: 'remove', cwd: 'F:\\work\\.clavilux\\worktrees\\open', name: 'fix', force: true });
    expect(one('worktrees-failed').textContent).toBe('The worktree could not be changed. git failed: it is locked');
  });

  it('are nothing to a conversation of no project, or a project that is in no repository', async () => {
    const worktrees = vi.fn(async () => { throw new Error('not in git'); });
    shellWith({ worktrees });
    const { unmount } = render(<Worktrees workspace={workspaceWith({ chat: true })} />);
    expect(marked('worktrees')).toEqual([]);
    unmount();
    render(<Worktrees workspace={workspaceWith()} />);
    await act(async () => {});
    expect(marked('worktree')).toEqual([]);
    expect(marked('worktrees-failed')).toEqual([]);
  });
});

describe('the groups of the assistant in QQ', () => {
  it('are named, and their memories are read and forgotten after a yes', async () => {
    let groups = [{ id: 'G1', name: null, memory: 4, most: 4000 }];
    const qqGroups = vi.fn(async (asked: Parameters<ClaviluxBridge['qqGroups']>[0]) => {
      if (asked.what === 'memory') return { id: 'G1', memory: 'cat\n' };
      if (asked.what === 'forget') groups = [{ ...groups[0], memory: 0 }];
      if (asked.what === 'name') groups = [{ ...groups[0], name: asked.name! as unknown as null }];
      return { groups };
    });
    shellWith({ qqGroups });
    render(<QqGroups />);
    await waitFor(() => expect(marked('qq-group')).toHaveLength(1));
    expect(one('qq-group').textContent).toContain('Memory: 4 of 4000 characters');

    expect((one('qq-group-save') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(one('qq-group-name'), { target: { value: ' Home ' } });
    await act(async () => { fireEvent.click(one('qq-group-save')); });
    expect(qqGroups).toHaveBeenCalledWith({ what: 'name', id: 'G1', name: 'Home' });

    await act(async () => { fireEvent.click(one('qq-group-show')); });
    expect(one('qq-group-memory').textContent).toBe('cat\n');
    fireEvent.click(one('qq-group-forget'));
    await act(async () => { fireEvent.click(one('qq-group-forget-yes')); });
    expect(qqGroups).toHaveBeenCalledWith({ what: 'forget', id: 'G1' });
    expect(one('qq-group-memory').textContent).toBe('The memory is empty.');
    await act(async () => { fireEvent.click(one('qq-group-show')); });
    expect(marked('qq-group-memory')).toEqual([]);
  });

  it('say what failed, and are nothing where the program cannot be asked', async () => {
    const qqGroups = vi.fn(async (asked: Parameters<ClaviluxBridge['qqGroups']>[0]) => {
      if (asked.what === 'list') return { groups: [{ id: 'G1', name: 'Home', memory: 0, most: 4000 }] };
      throw new Error('no bot of QQ is set up');
    });
    shellWith({ qqGroups });
    const { unmount } = render(<QqGroups />);
    await waitFor(() => expect(marked('qq-group')).toHaveLength(1));
    await act(async () => { fireEvent.click(one('qq-group-show')); });
    expect(one('qq-groups-failed').textContent).toBe('The groups could not be changed. no bot of QQ is set up');
    unmount();

    shellWith({ qqGroups: vi.fn(async () => { throw new Error('no program'); }) });
    render(<QqGroups />);
    await act(async () => {});
    expect(marked('qq-groups')).toEqual([]);
  });
});

describe('the parts that need the shell', () => {
  it('are nothing in a replay', () => {
    const workspace: Workspace = workspaceWith();
    render(<><Schedules workspace={workspace} language="en" /><Worktrees workspace={workspace} /><QqGroups /></>);
    expect(marked('schedules')).toEqual([]);
    expect(marked('worktrees')).toEqual([]);
    expect(marked('qq-groups')).toEqual([]);
  });
});

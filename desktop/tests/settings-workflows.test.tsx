// @vitest-environment jsdom
/** The part of the settings for workflows, and the keyword in the composer where it is turned off. */
import { useState } from 'react';
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { WorkflowSettings, WorkflowSettingsKept, WorkflowSettingsRead } from '../src/bridge';
import { Composer } from '../src/app/Composer';
import { Words } from '../src/app/locale';
import { WorkflowSettingsPart } from '../src/app/Settings';
import { messagesFor } from '../src/i18n';
import type { Hello } from '../src/protocol';
import { likeABrowser, modelsWith, workspaceWith } from './mounted';

beforeEach(likeABrowser);
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  for (const left of document.querySelectorAll('textarea')) left.remove();
});

const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => {
  const [found, ...more] = marked(name);
  if (!found || more.length > 0) throw new Error(`There is not exactly one "${name}" on the page.`);
  return found;
};
const field = (name: string) => one(`workflow-${name}`) as HTMLInputElement | HTMLTextAreaElement;
const write = (name: string, text: string) => { fireEvent.change(field(name), { target: { value: text } }); };
const FILE = 'C:\\Users\\me\\.clavilux\\workflows.yml';

/** A shell that keeps the settings of workflows as the main process does, and what it was handed. */
function shell(first: WorkflowSettingsRead) {
  let now = first;
  const bridge = {
    workflowSettings: vi.fn(async () => now),
    setWorkflowSettings: vi.fn(async (settings: WorkflowSettings): Promise<WorkflowSettingsKept> => {
      now = { state: 'kept', file: FILE, settings };
      return now;
    }),
  };
  vi.stubGlobal('clavilux', bridge);
  return bridge;
}

async function drawn(language = 'en', workspace = workspaceWith(), onUnsaved?: (save: (() => Promise<boolean>) | null) => void) {
  render(<Words.Provider value={messagesFor(language)}><WorkflowSettingsPart workspace={workspace} onUnsaved={onUnsaved} /></Words.Provider>);
  await act(async () => {});
}

describe('the part of the settings for workflows', () => {
  it('is not there without a shell that keeps them', async () => {
    await drawn();
    expect(marked('workflow-settings')).toEqual([]);
    vi.stubGlobal('clavilux', { setTheme: vi.fn() });
    await drawn();
    expect(marked('workflow-settings')).toEqual([]);
  });

  it('shows the program\'s own where there is no file, with both switches on and every field empty', async () => {
    shell({ state: 'none', file: FILE, settings: {} });
    await drawn();
    expect((field('enabled') as HTMLInputElement).checked).toBe(true);
    expect((field('keyword') as HTMLInputElement).checked).toBe(true);
    for (const name of ['heavy', 'quiet', 'caps', 'taskCaps', 'tokens', 'services', 'guideline', 'concurrent']) {
      expect(field(name).value, name).toBe('');
    }
    expect(field('caps').placeholder).toBe('USD 20');
    expect(field('quiet').placeholder).toBe('23:00-08:00');
    expect(one('workflow-file').textContent).toBe(FILE);
    expect(one('workflow-settings').textContent)
      .toContain('Clavilux reads these settings when it starts, so a change counts from the next start.');
  });

  it('tells the settings of changes that are not saved, with what saves them, until they are saved', async () => {
    const bridge = shell({ state: 'none', file: FILE, settings: {} });
    const told = vi.fn((_save: (() => Promise<boolean>) | null) => {});
    const unsaved = () => told.mock.calls.at(-1)?.[0] ?? null;
    await drawn('en', workspaceWith(), told);
    expect(unsaved()).toBeNull();
    // A value that cannot be used is not saved, and stays unsaved.
    write('guideline', 'many');
    let saved = false;
    await act(async () => { saved = await unsaved()!(); });
    expect(saved).toBe(false);
    expect(bridge.setWorkflowSettings).not.toHaveBeenCalled();
    expect(marked('workflow-wrong')).toHaveLength(1);
    expect(unsaved()).not.toBeNull();
    // What saves them saves the fields as they are now.
    write('guideline', '6');
    await act(async () => { saved = await unsaved()!(); });
    expect(saved).toBe(true);
    expect(bridge.setWorkflowSettings.mock.calls).toEqual([[{ enabled: true, keyword: true, guideline: 6 }]]);
    expect(unsaved()).toBeNull();
  });

  it('shows what the file holds', async () => {
    shell({
      state: 'kept', file: FILE, settings: {
        enabled: false, keyword: false, heavy: ['make *', 'cargo test*'], quiet_hours: '23:00-08:00', caps: { USD: 5, CNY: 30.5 },
        task_caps: { USD: 2 }, fallback_tokens: 2000, allowed_services: ['deepseek'], guideline: 4, concurrent: null,
      },
    });
    await drawn();
    expect((field('enabled') as HTMLInputElement).checked).toBe(false);
    expect((field('keyword') as HTMLInputElement).checked).toBe(false);
    expect(field('heavy').value).toBe('make *\ncargo test*');
    expect(field('quiet').value).toBe('23:00-08:00');
    expect(field('caps').value).toBe('USD 5\nCNY 30.5');
    expect(field('taskCaps').value).toBe('USD 2');
    expect(field('tokens').value).toBe('2000');
    expect(field('services').value).toBe('deepseek');
    expect(field('guideline').value).toBe('4');
    expect(field('concurrent').value).toBe('');
  });

  it('saves what the fields say, leaves out what is empty, and offers to start again', async () => {
    const bridge = shell({ state: 'none', file: FILE, settings: {} });
    const workspace = workspaceWith();
    await drawn('en', workspace);
    fireEvent.click(field('keyword'));
    write('heavy', '  make *  \n\ncargo test*\n');
    write('quiet', ' 22:30-07:15 ');
    write('caps', 'USD 12.5\nCNY 80');
    write('tokens', '500000');
    write('services', 'openai\n deepseek ');
    write('guideline', '6');
    write('concurrent', '3');
    expect(marked('workflow-saved')).toEqual([]);
    await act(async () => { fireEvent.click(one('workflow-save')); });
    expect(bridge.setWorkflowSettings).toHaveBeenCalledOnce();
    expect(bridge.setWorkflowSettings.mock.calls[0][0]).toEqual({
      enabled: true, keyword: false, heavy: ['make *', 'cargo test*'], quiet_hours: '22:30-07:15', caps: { USD: 12.5, CNY: 80 },
      allowed_services: ['openai', 'deepseek'], fallback_tokens: 500000, guideline: 6, concurrent: 3,
    });
    expect(one('workflow-saved').textContent).toContain('The settings were saved. They count from the next start of Clavilux.');
    fireEvent.click(one('workflow-restart'));
    expect(workspace.reconnect).toHaveBeenCalledOnce();
    // What was saved is shown as the file now holds it, and a change takes the note away.
    expect(field('caps').value).toBe('USD 12.5\nCNY 80');
    write('guideline', '7');
    expect(marked('workflow-saved')).toEqual([]);
  });

  it('keeps an amount of more places than cents that the file holds, and saves another change with it as it was', async () => {
    const bridge = shell({ state: 'kept', file: FILE, settings: { caps: { USD: 0.125 }, task_caps: { CNY: 0.000001 } } });
    await drawn();
    expect(field('caps').value).toBe('USD 0.125');
    expect(field('caps').getAttribute('aria-invalid')).not.toBe('true');
    fireEvent.click(field('keyword'));
    await act(async () => { fireEvent.click(one('workflow-save')); });
    expect(marked('workflow-wrong')).toEqual([]);
    expect(bridge.setWorkflowSettings).toHaveBeenCalledOnce();
    expect(bridge.setWorkflowSettings.mock.calls[0][0]).toEqual({
      enabled: true, keyword: false, caps: { USD: 0.125 }, task_caps: { CNY: 0.000001 },
    });
    expect(field('caps').value).toBe('USD 0.125');
    expect(field('taskCaps').value).toBe('CNY 0.000001');
  });

  it('saves only the two switches where every field is empty', async () => {
    const bridge = shell({ state: 'none', file: FILE, settings: {} });
    await drawn();
    fireEvent.click(field('enabled'));
    await act(async () => { fireEvent.click(one('workflow-save')); });
    expect(bridge.setWorkflowSettings.mock.calls[0][0]).toEqual({ enabled: false, keyword: true });
  });

  it('offers no start again without a project, where no service runs', async () => {
    shell({ state: 'none', file: FILE, settings: {} });
    await drawn('en', workspaceWith({ hasProject: false }));
    await act(async () => { fireEvent.click(one('workflow-save')); });
    expect(marked('workflow-saved')).toHaveLength(1);
    expect(marked('workflow-restart')).toEqual([]);
  });

  it.each([
    ['heavy', 'make\u0007'],
    ['heavy', 'x'.repeat(201)],
    ['heavy', Array.from({ length: 65 }, (_, index) => `job${index}`).join('\n')],
    ['quiet', '9:00-17:00'],
    ['quiet', '24:00-01:00'],
    ['quiet', '08:00-08:00'],
    ['quiet', '23:00 - 08:00'],
    ['caps', 'USD'],
    ['caps', 'USD -1'],
    ['caps', 'USD 1e3'],
    ['caps', 'USD 0.0000001'],
    ['caps', 'USD 1.'],
    ['caps', 'USD .5'],
    ['caps', 'USD 1\nUSD 2'],
    ['caps', '20 USD'],
    ['caps', 'USD 1000000001'],
    ['taskCaps', 'US$ 5'],
    ['tokens', '0'],
    ['tokens', '1.5'],
    ['tokens', '1000000001'],
    ['services', 'open ai'],
    ['services', '-openai'],
    ['guideline', '0'],
    ['guideline', '1001'],
    ['guideline', 'ten'],
    ['concurrent', '0'],
    ['concurrent', '-2'],
  ])('marks %s written as %j, and saves nothing', async (name, text) => {
    const bridge = shell({ state: 'none', file: FILE, settings: {} });
    await drawn();
    write(name, text);
    await act(async () => { fireEvent.click(one('workflow-save')); });
    expect(bridge.setWorkflowSettings).not.toHaveBeenCalled();
    expect(field(name).getAttribute('aria-invalid')).toBe('true');
    expect(one('workflow-wrong').textContent).toBe('The marked values cannot be used.');
    // Only that field is marked.
    expect(marked('workflow-settings')[0].querySelectorAll('[aria-invalid="true"]')).toHaveLength(1);
  });

  it('shows a file that was not written here, and no fields to write over it', async () => {
    const bridge = shell({ state: 'other', file: FILE });
    await drawn();
    expect(one('workflow-other').textContent).toContain('This file was not written by these settings, or cannot be read');
    expect(one('workflow-settings').textContent).toContain(FILE);
    expect(marked('workflow-form')).toEqual([]);
    expect(marked('workflow-save')).toEqual([]);
    expect(bridge.setWorkflowSettings).not.toHaveBeenCalled();
  });

  it('says why the shell did not save them', async () => {
    const bridge = shell({ state: 'none', file: FILE, settings: {} });
    bridge.setWorkflowSettings.mockRejectedValueOnce(new Error('The file of the settings of workflows was not written here.'));
    await drawn();
    await act(async () => { fireEvent.click(one('workflow-save')); });
    expect(one('workflow-failed').textContent).toBe('That did not go through. The file of the settings of workflows was not written here.');
    expect(marked('workflow-saved')).toEqual([]);
  });

  it.each([
    ['zh', '工作流', '使用工作流', '静默时段'],
    ['ja', 'ワークフロー', 'ワークフローを使う', '静かな時間帯'],
  ])('is said in %s', async (language, title, use, quiet) => {
    shell({ state: 'none', file: FILE, settings: {} });
    await drawn(language);
    const part = one('workflow-settings');
    expect(part.querySelector('h3')?.textContent).toBe(title);
    expect(part.textContent).toContain(use);
    expect(part.textContent).toContain(quiet);
    expect(part.textContent).not.toContain('Quiet hours');
  });
});

const offering: Hello = { protocol: 1, server: { name: 'clavilux', version: '0.1.0' }, cwd: 'F:\\work', commands: [], features: ['workflows'] };

/** The composer with what is written in it kept, as the page keeps it. */
function Held() {
  const [draft, setDraft] = useState('');
  const [held] = useState(() => ({ current: null as HTMLTextAreaElement | null }));
  return <Composer
    workspace={workspaceWith({ hello: offering })} draft={draft} onDraft={setDraft} onSend={vi.fn(async () => true)} field={held}
    returned={false} declined={false} commandsAsked={0}
    models={modelsWith()} onChooseModel={vi.fn()} onModelSettings={vi.fn()}
    attachments={[]} refused={[]} onRemoveAttachment={vi.fn()}
  />;
}
const kinds = () => [...document.querySelectorAll<HTMLElement>('[data-test="composer-mark"]')].map(mark => mark.dataset.kind);

describe('the keyword in the composer', () => {
  it('is not marked where the user turned it off, and a budget still is', async () => {
    shell({ state: 'kept', file: FILE, settings: { keyword: false } });
    render(<Held />);
    await act(async () => {});
    fireEvent.change(one('composer'), { target: { value: 'ultracode +500k' } });
    expect(kinds()).toEqual(['budget']);
  });

  it.each<[string, WorkflowSettingsRead]>([
    ['on', { state: 'kept', file: FILE, settings: { keyword: true } }],
    ['not named', { state: 'none', file: FILE, settings: {} }],
    ['in a file of another kind', { state: 'other', file: FILE }],
  ])('is marked where it is %s', async (_, read) => {
    shell(read);
    render(<Held />);
    await act(async () => {});
    fireEvent.change(one('composer'), { target: { value: 'ultracode +500k' } });
    expect(kinds()).toEqual(['ultracode', 'budget']);
  });

  it('is marked where the shell cannot say', async () => {
    render(<Held />);
    await act(async () => {});
    fireEvent.change(one('composer'), { target: { value: 'ultracode' } });
    expect(kinds()).toEqual(['ultracode']);
  });
});

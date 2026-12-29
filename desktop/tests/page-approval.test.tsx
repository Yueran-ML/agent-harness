// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApprovalCard } from '../src/app/ApprovalCard';
import { Words } from '../src/app/locale';
import { RunQuestions } from '../src/app/workflows/RunQuestions';
import type { PendingRunQuestion } from '../src/app/workflows/runs';
import { messagesFor } from '../src/i18n';
import type { PendingApproval } from '../src/useWorkspace';
import { likeABrowser } from './mounted';

const asked = (given: Partial<PendingApproval> = {}): PendingApproval => ({
  requestId: 7, session_id: 'parent', call_id: 'call', tool: 'bash', summary: 'Run a command.',
  target: 'cargo check', reason: 'Needs consent', standing: 'this command, word for word', ...given,
});
const question = (id: number, given: Partial<PendingRunQuestion> = {}): PendingRunQuestion => ({
  ...asked(), requestId: id, run_id: 'run', run_name: 'Review',
  agent: { key: `key-${id}`, label: `Reader ${id}`, phase: 'Read' }, run_standing: 'this command', ...given,
});
const settle = () => act(() => vi.advanceTimersByTime(500));
const card = (id: number) => {
  const found = document.querySelector<HTMLElement>(`[data-request-id="${id}"]`);
  if (!found) throw new Error(`Missing question ${id}`);
  return found;
};
beforeEach(() => { likeABrowser(); vi.useFakeTimers(); vi.setSystemTime(10000); });
afterEach(() => { cleanup(); vi.useRealTimers(); vi.unstubAllGlobals(); });

describe('questions of workflow agents beside a conversation question', () => {
  it('only the ordinary card consumes approval shortcuts while every run card remains unanswered', () => {
    const ordinary = vi.fn();
    const answerRun = vi.fn();
    const skip = vi.fn();
    const stopTurn = vi.fn();
    render(<>
      <RunQuestions questions={[question(1), question(2)]} onAnswer={answerRun} onSkip={skip} />
      <ApprovalCard approval={asked()} cancelling={false} onAnswer={ordinary} onStop={stopTurn} />
    </>);
    settle();
    expect(fireEvent.keyDown(document.body, { key: 'Enter', ctrlKey: true })).toBe(false);
    expect(ordinary).toHaveBeenCalledExactlyOnceWith('allowed-once', false);
    expect(answerRun).not.toHaveBeenCalled();
    expect(skip).not.toHaveBeenCalled();
    expect(stopTurn).not.toHaveBeenCalled();
    expect(card(1).querySelectorAll('kbd')).toHaveLength(0);
    expect(card(2).querySelectorAll('kbd')).toHaveLength(0);
    expect(screen.getAllByRole('button', { name: 'Stop the turn' })).toHaveLength(1);
    const headings = [...document.querySelectorAll('.consent h2')].map(heading => heading.id);
    expect(new Set(headings).size).toBe(3);
    for (const consent of document.querySelectorAll('.consent')) {
      expect(consent.getAttribute('aria-labelledby')).toBe(consent.querySelector('h2')?.id);
    }
  });

  it.each(['en', 'zh', 'ja'])('says whose question it is and permits only run-wide standing consent in %s', language => {
    const words = messagesFor(language);
    const answer = vi.fn();
    render(<Words.Provider value={words}><RunQuestions questions={[question(1)]} onAnswer={answer} onSkip={vi.fn()} /></Words.Provider>);
    expect(card(1).textContent).toContain('Review · Reader 1');
    expect(screen.queryByRole('button', { name: words.label.allowAlways })).toBeNull();
    const run = screen.getByRole('button', { name: words.label.workflows['Allow for this run'] });
    expect((run as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(run);
    expect(answer).not.toHaveBeenCalled();
    settle();
    fireEvent.click(run);
    expect(answer).toHaveBeenCalledExactlyOnceWith(1, 'allowed-once', true);
    expect(document.getElementById(run.getAttribute('aria-describedby')!)?.textContent)
      .toBe(words.hint.workflows['Allowing it for this run allows the same call for every agent of the run.']);
    fireEvent.click(screen.getByRole('button', { name: words.label.allowOnce }));
    expect(answer).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['Allow this once', 'allowed-once'], ['Do not allow', 'rejected'],
  ] as const)('routes %s to exactly its request without granting the other asker', (button, outcome) => {
    const answer = vi.fn();
    render(<RunQuestions questions={[question(1), question(2)]} onAnswer={answer} onSkip={vi.fn()} />);
    settle();
    fireEvent.click(within(card(2)).getByRole('button', { name: button }));
    expect(answer).toHaveBeenCalledExactlyOnceWith(2, outcome, false);
    expect((within(card(1)).getByRole('button', { name: button }) as HTMLButtonElement).disabled).toBe(false);
  });

  it('Skip calls the workflow agent callback and removes its answer buttons until withdrawal', () => {
    const answer = vi.fn();
    const skip = vi.fn();
    render(<RunQuestions questions={[question(1)]} onAnswer={answer} onSkip={skip} />);
    const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true);
    fireEvent.click(screen.getByRole('button', { name: 'Skip' }));
    expect(skip).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Skip' }));
    confirm.mockRestore();
    expect(skip).toHaveBeenCalledExactlyOnceWith('run', 'key-1');
    expect(answer).not.toHaveBeenCalled();
    expect(screen.queryByRole('button', { name: 'Allow this once' })).toBeNull();
    expect(screen.getByRole('status').textContent).toBe('Skipped');
  });

  it('leaves out actions whose corresponding run allowance or agent is absent', () => {
    const answer = vi.fn();
    render(<RunQuestions questions={[question(1, { run_name: undefined, agent: undefined, run_standing: null, target: null, reason: '' })]}
      onAnswer={answer} onSkip={vi.fn()} />);
    expect(card(1).querySelector('.consent-about')?.textContent).toBe('run');
    expect(screen.queryByRole('button', { name: 'Skip' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Allow for this run' })).toBeNull();
    expect(card(1).querySelector('[data-test="consent-target"]')?.textContent).toBe('Run a command.');
    settle();
    expect(fireEvent.keyDown(document.body, { key: 'Enter', metaKey: true })).toBe(true);
    expect(answer).not.toHaveBeenCalled();
  });

  it('withdraws one question without losing the answered state of a different request', () => {
    const answer = vi.fn();
    const skip = vi.fn();
    const view = render(<RunQuestions questions={[question(1), question(2)]} onAnswer={answer} onSkip={skip} />);
    settle();
    fireEvent.click(within(card(2)).getByRole('button', { name: 'Allow this once' }));
    view.rerender(<RunQuestions questions={[question(2), question(3)]} onAnswer={answer} onSkip={skip} />);
    expect(document.querySelector('[data-request-id="1"]')).toBeNull();
    expect((within(card(2)).getByRole('button', { name: 'Allow this once' }) as HTMLButtonElement).disabled).toBe(true);
    settle();
    fireEvent.click(within(card(3)).getByRole('button', { name: 'Allow this once' }));
    expect(answer.mock.calls).toEqual([[2, 'allowed-once', false], [3, 'allowed-once', false]]);
    view.rerender(<RunQuestions questions={[]} onAnswer={answer} onSkip={skip} />);
    expect(document.querySelectorAll('[data-test="workflow-question"]')).toHaveLength(0);
  });

  it('shows arguments when a tool has no target and ignores shortcuts outside the card', () => {
    const answer = vi.fn();
    const approval = asked({ target: null, arguments: '{"path":"example.txt"}' });
    render(<><input aria-label="Filter" /><ApprovalCard approval={approval} cancelling={false} onAnswer={answer} /></>);
    settle();
    expect(document.querySelector('[data-test="consent-target"]')?.textContent).toContain('example.txt');
    const field = screen.getByRole('textbox');
    field.focus();
    fireEvent.keyDown(field, { key: 'Enter', ctrlKey: true });
    expect(answer).not.toHaveBeenCalled();
  });

  it('changes keyboard ownership without disabling pointer answers and removes its listener on unmount', () => {
    const answer = vi.fn();
    const view = render(<ApprovalCard approval={asked()} cancelling={false} onAnswer={answer} keys={false} />);
    settle();
    expect(screen.queryByRole('button', { name: 'Stop the turn' })).toBeNull();
    expect(fireEvent.keyDown(document.body, { key: 'Enter', ctrlKey: true })).toBe(true);
    view.rerender(<ApprovalCard approval={asked()} cancelling={false} onAnswer={answer} keys />);
    expect(fireEvent.keyDown(document.body, { key: 'Enter', ctrlKey: true })).toBe(false);
    expect(answer).toHaveBeenCalledExactlyOnceWith('allowed-once', false);
    view.unmount();
    expect(fireEvent.keyDown(document.body, { key: 'Enter', ctrlKey: true })).toBe(true);
  });

  it('keeps numeric and string request identifiers distinct while one question is withdrawn', () => {
    const answer = vi.fn();
    const skip = vi.fn();
    const numeric = question(1, { agent: { key: 'number', label: 'Numeric asker', phase: null } });
    const text = question(1, { requestId: '1', agent: { key: 'text', label: 'Text asker', phase: null } });
    const view = render(<RunQuestions questions={[numeric, text]} onAnswer={answer} onSkip={skip} />);
    settle();
    const textCard = screen.getByText('Review · Text asker').closest('[data-test="workflow-question"]') as HTMLElement;
    fireEvent.click(within(textCard).getByRole('button', { name: 'Allow this once' }));
    expect(answer).toHaveBeenCalledExactlyOnceWith('1', 'allowed-once', false);
    view.rerender(<RunQuestions questions={[numeric]} onAnswer={answer} onSkip={skip} />);
    fireEvent.click(screen.getByRole('button', { name: 'Allow this once' }));
    expect(answer).toHaveBeenNthCalledWith(2, 1, 'allowed-once', false);
  });

  it('does not answer an ordinary approval while a modal sheet has the keyboard', () => {
    const answer = vi.fn();
    render(<><ApprovalCard approval={asked()} cancelling={false} onAnswer={answer} /><dialog open>Question</dialog></>);
    settle();
    expect(fireEvent.keyDown(document.body, { key: 'Enter', ctrlKey: true })).toBe(true);
    fireEvent.keyDown(document.body, { key: 'Enter' });
    expect(answer).not.toHaveBeenCalled();
  });
});

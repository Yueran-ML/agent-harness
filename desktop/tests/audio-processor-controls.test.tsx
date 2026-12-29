// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Knob } from '../src/studio/audio/Knob';
import { composing } from './composing';
import { likeABrowser } from './mounted';
beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.useRealTimers(); vi.unstubAllGlobals(); });
it('uses Alt and Shift tenth precision, absolute input, reset and cancel', () => {
  const change = vi.fn(), cancel = vi.fn(), commit = vi.fn();
  render(<Knob label="Trim" value={0} min={-20} max={20} step={1} fallback={0} onStart={() => true} onChange={change} onEnd={() => {}} onCancel={cancel} onCommit={commit} />);
  const knob = screen.getByRole('slider');
  fireEvent.pointerDown(knob, { button: 0, clientY: 100 }); fireEvent.pointerMove(knob, { clientY: 90, altKey: true });
  expect(change).toHaveBeenLastCalledWith(1);
  fireEvent.pointerCancel(knob); expect(cancel).toHaveBeenCalled();
  fireEvent.pointerDown(knob, { button: 0, clientY: 100 }); fireEvent.pointerMove(knob, { clientY: 90, shiftKey: true }); expect(change).toHaveBeenLastCalledWith(1);
  fireEvent.pointerUp(knob); fireEvent.doubleClick(screen.getByText('Trim')); expect(commit).toHaveBeenLastCalledWith(0);
  const input = screen.getByRole('spinbutton'); input.focus(); fireEvent.change(input, { target: { value: '7.25' } }); fireEvent.keyDown(input, { key: 'Enter' }); expect(commit).toHaveBeenLastCalledWith(7.25);
  fireEvent.change(input, { target: { value: '14' } }); fireEvent.keyDown(input, { key: 'Escape' }); expect(commit).toHaveBeenCalledTimes(2);
  input.focus();
  fireEvent.keyDown(input, { key: 'ArrowUp', altKey: true }); expect(change).toHaveBeenLastCalledWith(.1);
  fireEvent.keyUp(input, { key: 'ArrowUp' }); expect(commit).toHaveBeenCalledTimes(2);
  fireEvent.pointerDown(input, { button: 0, clientX: 100 }); fireEvent.pointerMove(input, { clientX: 120, altKey: true });
  expect(change).toHaveBeenLastCalledWith(2); fireEvent.pointerUp(input);
});
it('goes in to write by a press that does not drag, and sends a number written as its box is left, but not one dropped by Escape', () => {
  const commit = vi.fn(), end = vi.fn();
  const knob = (value: number) => <Knob label="Trim" value={value} min={-20} max={20} step={1} fallback={0} onStart={() => true} onChange={() => {}}
    onEnd={end} onCancel={() => {}} onCommit={commit} />;
  const view = render(knob(0));
  const input = screen.getByRole('spinbutton') as HTMLInputElement;
  fireEvent.pointerDown(input, { button: 0, clientX: 100 }); fireEvent.pointerUp(input);
  expect(end).toHaveBeenCalledTimes(1);
  // Still writing: a value that changes meanwhile does not take the box.
  view.rerender(knob(3));
  expect(input.value).toBe('0');
  fireEvent.change(input, { target: { value: '35' } });
  fireEvent.blur(input);
  expect(commit.mock.calls).toEqual([[20]]);
  fireEvent.change(input, { target: { value: '5' } }); fireEvent.keyDown(input, { key: 'Escape' }); fireEvent.blur(input);
  fireEvent.change(input, { target: { value: 'loud' } }); fireEvent.blur(input);
  fireEvent.change(input, { target: { value: '-4' } }); fireEvent.keyDown(input, { key: 'Enter' }); fireEvent.blur(input);
  expect(commit.mock.calls).toEqual([[20], [-4]]);
});

it('keeps a number being written while an input method takes Escape and Enter, and drops it on Escape otherwise', () => {
  const commit = vi.fn(), cancel = vi.fn();
  render(<Knob label="Trim" value={0} min={-20} max={20} step={1} fallback={0} onStart={() => true} onChange={() => {}} onEnd={() => {}}
    onCancel={cancel} onCommit={commit} />);
  const input = screen.getByRole('spinbutton') as HTMLInputElement;
  fireEvent.change(input, { target: { value: '7' } });
  fireEvent.keyDown(input, composing('Escape'));
  expect([input.value, cancel.mock.calls.length]).toEqual(['7', 0]);
  fireEvent.keyDown(input, composing('Enter'));
  expect(commit).not.toHaveBeenCalled();
  fireEvent.blur(input);
  expect(commit.mock.calls).toEqual([[7]]);
  fireEvent.change(input, { target: { value: '9' } });
  fireEvent.keyDown(input, { key: 'Escape' });
  fireEvent.blur(input);
  expect([commit.mock.calls, cancel.mock.calls.length]).toEqual([[[7]], 1]);
});

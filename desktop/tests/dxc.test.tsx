// @vitest-environment jsdom
/** The terms of the DirectX Shader Compiler that the engine brings: asked once at the start, and changed in the settings. */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import type { ReactElement } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DxcChoice, DxcTerms } from '../src/bridge';
import { DxcPrompt, DxcSettings, dxcOf, dxcToAsk } from '../src/app/Dxc';
import { likeABrowser } from './mounted';

beforeEach(likeABrowser);
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const marked = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const one = (name: string) => marked(name)[0];
const TERMS = '- **Terms for you.** You may use them only as part of Clavilux. See [the list](https://example.com/redist).';

/** A shell that keeps the choice, as it answers it. */
function shell(first: Partial<DxcTerms> = {}) {
  let now: DxcTerms = { brought: true, choice: null, terms: TERMS, ...first };
  const bridge = {
    dxc: vi.fn(async () => now),
    setDxc: vi.fn(async (choice: DxcChoice) => { now = { ...now, choice }; return now; }),
  };
  vi.stubGlobal('clavilux', bridge);
  return bridge;
}
const drawn = async (element: ReactElement) => {
  const view = render(element);
  await act(async () => {});
  return view;
};

describe('what the shell says of the terms', () => {
  it('is read as far as it says it, and the terms are asked only where there is something to accept', () => {
    expect(dxcOf(null)).toBeNull();
    expect(dxcOf({ brought: 'yes' })).toBeNull();
    expect(dxcOf({ brought: true, choice: 'maybe', terms: '  ' })).toEqual({ brought: true, choice: null, terms: null });
    expect(dxcToAsk({ brought: true, choice: null, terms: TERMS })).toBe(true);
    expect(dxcToAsk({ brought: true, choice: 'declined', terms: TERMS })).toBe(false);
    expect(dxcToAsk({ brought: false, choice: null, terms: null })).toBe(false);
    // Terms that cannot be shown cannot be accepted: the engine goes on with FXC.
    expect(dxcToAsk({ brought: true, choice: null, terms: null })).toBe(false);
    expect(dxcToAsk(null)).toBe(false);
  });
});

describe('the sheet that asks for the terms', () => {
  it('shows them where nothing was chosen, begins at Decline, and is gone once one is chosen', async () => {
    const bridge = shell();
    const onLink = vi.fn();
    await drawn(<DxcPrompt onLink={onLink} />);
    const sheet = document.querySelector('dialog.sheet')!;
    expect(sheet.getAttribute('aria-label')).toBe('DirectX Shader Compiler');
    expect(sheet.textContent).toContain('the engine uses it only if you accept them');
    expect(one('dxc-terms').textContent).toContain('You may use them only as part of Clavilux.');
    // A link of the terms is handed on, to be shown before it opens.
    fireEvent.click([...one('dxc-terms').querySelectorAll('button')].find(button => button.textContent === 'the list')!);
    expect(onLink).toHaveBeenCalledWith('https://example.com/redist');
    expect(document.activeElement).toBe(one('dxc-decline'));
    expect(one('dxc-decline').textContent).toBe('Decline');
    fireEvent.click(one('dxc-accept'));
    await act(async () => {});
    expect(bridge.setDxc.mock.calls).toEqual([['accepted']]);
    expect(document.querySelector('dialog.sheet')).toBeNull();
  });

  it('declines, and says what failed where the shell could not keep it', async () => {
    const bridge = shell();
    bridge.setDxc.mockRejectedValueOnce(new Error('The preferences could not be written.'));
    await drawn(<DxcPrompt onLink={vi.fn()} />);
    fireEvent.click(one('dxc-decline'));
    await act(async () => {});
    expect(document.querySelector('[role="alert"]')?.textContent).toBe('That did not go through. The preferences could not be written.');
    fireEvent.click(one('dxc-decline'));
    await act(async () => {});
    expect(bridge.setDxc.mock.calls).toEqual([['declined'], ['declined']]);
    expect(document.querySelector('dialog.sheet')).toBeNull();
  });

  it('is closed without an answer for this start, and is not there where a choice was made, nothing is brought, or no shell is', async () => {
    const bridge = shell();
    await drawn(<DxcPrompt onLink={vi.fn()} />);
    fireEvent.click(document.querySelector<HTMLElement>('.sheet-head button')!);
    expect(document.querySelector('dialog.sheet')).toBeNull();
    expect(bridge.setDxc).not.toHaveBeenCalled();
    cleanup();
    for (const given of [{ choice: 'declined' as const }, { brought: false, terms: null }, { terms: null }]) {
      shell(given);
      await drawn(<DxcPrompt onLink={vi.fn()} />);
      expect(document.querySelector('dialog.sheet')).toBeNull();
      cleanup();
    }
    vi.stubGlobal('clavilux', { setTheme: vi.fn() });
    await drawn(<DxcPrompt onLink={vi.fn()} />);
    expect(document.querySelector('dialog.sheet')).toBeNull();
  });
});

describe('the part of the settings for the terms', () => {
  it('accepts and declines them, with the terms folded and a word that a change counts from the next start of the engine', async () => {
    const bridge = shell({ choice: 'declined' });
    await drawn(<DxcSettings onLink={vi.fn()} />);
    expect(one('dxc-setting').querySelector('h3')?.textContent).toBe('DirectX Shader Compiler');
    const box = one('dxc-on') as HTMLInputElement;
    expect(box.checked).toBe(false);
    expect(one('dxc-terms').tagName).toBe('DETAILS');
    expect(one('dxc-terms').textContent).toContain('You may use them only as part of Clavilux.');
    expect(one('dxc-restart').textContent).toBe('A change applies the next time the engine starts.');
    fireEvent.click(box);
    await act(async () => {});
    expect((one('dxc-on') as HTMLInputElement).checked).toBe(true);
    fireEvent.click(one('dxc-on'));
    await act(async () => {});
    expect(bridge.setDxc.mock.calls).toEqual([['accepted'], ['declined']]);
    expect((one('dxc-on') as HTMLInputElement).checked).toBe(false);
  });

  it('cannot accept terms that cannot be read, and can still decline accepted ones', async () => {
    shell({ choice: null, terms: null });
    await drawn(<DxcSettings onLink={vi.fn()} />);
    expect((one('dxc-on') as HTMLInputElement).disabled).toBe(true);
    expect(one('dxc-unreadable').textContent).toBe('The terms could not be read, so the engine compiles its shaders with FXC.');
    expect(marked('dxc-terms')).toEqual([]);
    cleanup();
    shell({ choice: 'accepted', terms: null });
    await drawn(<DxcSettings onLink={vi.fn()} />);
    expect((one('dxc-on') as HTMLInputElement).disabled).toBe(false);
  });

  it('is not there where the engine brings no compiler, or without a shell', async () => {
    shell({ brought: false, terms: null });
    await drawn(<DxcSettings onLink={vi.fn()} />);
    expect(marked('dxc-setting')).toEqual([]);
    cleanup();
    vi.stubGlobal('clavilux', undefined);
    await drawn(<DxcSettings onLink={vi.fn()} />);
    expect(marked('dxc-setting')).toEqual([]);
  });
});

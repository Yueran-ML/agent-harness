// @vitest-environment jsdom
/**
 * Smart Zoom of the Fairlight timeline (Ctrl+Alt+E, Reference Manual 20, p. 3748), as ⌥⌘E on a Mac: there Option makes another
 * sign of a letter, or begins an accent (⌥E is the acute accent), so the page is told of ´ or of a dead key for E, and the key is
 * known by where it lies. Elsewhere a key is known by what it types, as it was.
 */
import { useState } from 'react';
import { cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import type { Timeline } from '../src/studio/engine';
import { FairlightTimeline } from '../src/studio/fairlight/FairlightTimeline';
import { useFairlightView } from '../src/studio/fairlight/viewState';
import { likeABrowser } from './mounted';
import { clip, media, timeline } from './timeline-fixture';

const song = (): Timeline => ({ ...timeline(), tracks: Array.from({ length: 4 }, (_, i) => ({
  id: `A${i + 1}`, kind: 'audio' as const, name: `Audio ${i + 1}`, enabled: true, locked: false, clips: [clip(`c${i}`, 10 * i, 50)], transitions: [],
})) });
const engine = () => ({ call: vi.fn<EngineBridge['call']>().mockResolvedValue({ ok: true, result: {} }), onEvent: () => () => {} });
function Page() {
  const [bridge] = useState(engine);
  const [view, update] = useFairlightView(bridge, 1, 't1');
  const [chosen, setChosen] = useState<string[]>([]);
  return <FairlightTimeline view={view} update={update} bridge={bridge} session={1} timeline={song()} media={[media]} revision={4}
    frame={0} playing={false} onSeek={() => {}} selectedTracks={chosen} onTrackSelect={id => setChosen([id])} onTracksSelect={setChosen} />;
}
const header = (id: string) => document.querySelector(`[data-track="${id}"] .timeline-track-header`)!;
const heights = () => ['A1', 'A2', 'A3', 'A4'].map(id => document.querySelector<HTMLElement>(`[data-track="${id}"]`)!.style.height);
const click = (target: Element, keys: PointerEventInit = {}) => {
  fireEvent.pointerDown(target, { button: 0, buttons: 1, ...keys });
  fireEvent.pointerUp(target, { button: 0 });
};
const timelineKey = (init: KeyboardEventInit) => fireEvent.keyDown(document.querySelector('.timeline')!, init);
const ZOOMED = ['128px', '128px', '197px', '197px'];
const UNZOOMED = ['128px', '128px', '128px', '128px'];

beforeEach(() => {
  likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent);
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(956);
  // A view 424 pixels high: 394 below the ruler of 30.
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(424);
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

it('zooms the tracks chosen with ⌥⌘E on a Mac, told as ´ or as a dead key, and back', () => {
  vi.stubGlobal('columbina', { platform: 'darwin' });
  render(<Page />);
  click(header('A3')); click(header('A4'), { metaKey: true });
  timelineKey({ key: '´', code: 'KeyE', metaKey: true, altKey: true });
  expect(heights()).toEqual(ZOOMED);
  timelineKey({ key: '´', code: 'KeyE', metaKey: true, altKey: true });
  expect(heights()).toEqual(UNZOOMED);
  timelineKey({ key: 'Dead', code: 'KeyE', metaKey: true, altKey: true });
  expect(heights()).toEqual(ZOOMED);
  timelineKey({ key: 'Dead', code: 'KeyE', metaKey: true, altKey: true });
  expect(heights()).toEqual(UNZOOMED);
});

it('leaves another letter held with Option on a Mac alone, whatever it types', () => {
  vi.stubGlobal('columbina', { platform: 'darwin' });
  render(<Page />);
  click(header('A3')); click(header('A4'), { metaKey: true });
  timelineKey({ key: '∑', code: 'KeyW', metaKey: true, altKey: true });
  timelineKey({ key: 'Dead', code: 'KeyU', metaKey: true, altKey: true });
  expect(heights()).toEqual(UNZOOMED);
});

it('knows Ctrl+Alt+E on Windows by what it types, as it did', () => {
  vi.stubGlobal('columbina', { platform: 'win32' });
  render(<Page />);
  click(header('A3')); click(header('A4'), { ctrlKey: true });
  timelineKey({ key: '´', code: 'KeyE', ctrlKey: true, altKey: true });
  timelineKey({ key: 'Dead', code: 'KeyE', ctrlKey: true, altKey: true });
  expect(heights()).toEqual(UNZOOMED);
  timelineKey({ key: 'e', code: 'KeyE', ctrlKey: true, altKey: true });
  expect(heights()).toEqual(ZOOMED);
});

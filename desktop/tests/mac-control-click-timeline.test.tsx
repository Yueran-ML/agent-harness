// @vitest-environment jsdom
/**
 * A click with Control on a Mac on the timeline and on what lies on it (`src/studio/timeline/useEditing`, `MarkerMarks`,
 * `RetimeBars`, `KeyframeTracks`, `ClipKeyMarks`, `TrackHeader`, `VolumeLine`, `FadeHandles`), and the effect that a drag of media
 * over the timeline asks for (`dropEffectOf`). On a Mac the left button pressed with Control is the right one: the page is told of
 * the press of the left button with Control, of the menu at once, and of the release, and of no click. Such a press chooses, drags
 * and moves nothing, as a press of the right button does not, while ⌘ with a click does what Ctrl with a click does elsewhere. On
 * Windows a click with Ctrl does what it did.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { emptyGrade, type AudioKey, type Clip, type Keyframe, type Marker, type Retime, type Timeline as TimelineModel } from '../src/studio/engine';
import { MEDIA_DRAG } from '../src/studio/media/drag';
import { dropEffectOf } from '../src/studio/timeline/drop';
import { HEADER_WIDTH } from '../src/studio/timeline/geometry';
import { Timeline } from '../src/studio/timeline/Timeline';
import { useKeyTracks } from '../src/studio/timeline/useKeyTracks';
import { useRetimeControls } from '../src/studio/timeline/useRetimeControls';
import { clip, media } from './timeline-fixture';
import { likeABrowser } from './mounted';

beforeEach(() => {
  likeABrowser();
  vi.stubGlobal('PointerEvent', MouseEvent);
  vi.stubGlobal('DragEvent', MouseEvent);
  // The timeline is 956 px wide beside its headers: the clips of its first frames are in the window that it draws, at 4 px a frame.
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(956 + HEADER_WIDTH);
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const settle = () => act(async () => { for (let i = 0; i < 12; i++) await Promise.resolve(); });

const rate = { num: 25, den: 1 };
const MEDIA = [media];
const NONE = { x: 0, y: 0, scale: 1, rotation: 0, opacity: 1 };
const key = (frame: number, value: number): Keyframe => ({ frame, value, interp: 'linear' });
const marker = (id: string, at: number): Marker => ({ id, at, length: 0, color: 'blue', name: '', note: '' });
/** 20 frames as the source is, a picture held for 10, and 30 frames back at half the speed. */
const POINTS: Retime = { points: [{ frame: 0, speed: { num: 1, den: 1 } }, { frame: 20, speed: { num: 0, den: 1 } }, { frame: 30, speed: { num: -1, den: 2 } }] };
const gainKeys = (): { keys: AudioKey[] } => ({ keys: [0, 1, 2].map((at, i) => ({ at: { ticks: at * 48000, scale: 48000 }, value: -12 + i * 6, interp: 'linear' })) });

/** A timeline of a video track and an audio track, with a marker of its own at frame 25. */
const model = (video: Clip[], audio: Clip[] = []): TimelineModel => ({
  id: 't1', name: 'Main', rate, width: 1920, height: 1080, sample_rate: 48000, grade: emptyGrade(), markers: [marker('r1', 25)],
  tracks: [
    { id: 'v1', kind: 'video', name: 'V1', enabled: true, locked: false, clips: video, transitions: [] },
    ...(audio.length > 0 ? [{ id: 'a1', kind: 'audio' as const, name: 'A1', enabled: true, locked: false, clips: audio, transitions: [] }] : []),
  ],
});

type Call = ReturnType<typeof vi.fn>;
interface PageProps { shown: TimelineModel; bridge: Pick<EngineBridge, 'call' | 'onEvent'>; onSeek: (frame: number, scrubbing: boolean) => void }
/** A timeline as the Edit page holds it: the page keeps which keyframe tracks and which Retime Controls are open. */
function Page({ shown, bridge, onSeek }: PageProps) {
  const keyTracks = useKeyTracks(shown, 1);
  const retimeControls = useRetimeControls(shown, 1);
  return <Timeline timeline={shown} media={MEDIA} bridge={bridge} session={1} revision={17} frame={30} playing={false} onSeek={onSeek}
    keyTracks={keyTracks} retimeControls={retimeControls} />;
}
function wire(shown: TimelineModel) {
  let revision = 17;
  const call: Call = vi.fn(async (method: string) => ({ ok: true, result: method === 'transaction.apply' ? { revision: ++revision, done: [] } : {} }));
  const onSeek = vi.fn();
  const bridge = { call, onEvent: vi.fn(() => () => {}) } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>;
  render(<Page shown={shown} bridge={bridge} onSeek={onSeek} />);
  return { call, onSeek };
}
const applied = (call: Call) => call.mock.calls.filter(([method]) => method === 'transaction.apply').map(([, params]) => params);

const root = () => screen.getByRole('region', { name: 'Timeline' });
const clipOf = (id: string) => document.querySelector<HTMLElement>(`[data-clip="${id}"]`)!;
const chosenClips = () => [...document.querySelectorAll<HTMLElement>('[data-clip][aria-selected="true"]')].map(each => each.dataset.clip);
const pointer = (clientX: number, clientY = 50, extra = {}) => ({ button: 0, buttons: 1, pointerId: 1, clientX, clientY, ...extra });
/** A click as the page is told of it: the press and the release of the left button. */
const click = (target: Element, clientX: number, extra = {}, release: Element = target) => {
  fireEvent.pointerDown(target, pointer(clientX, 50, extra));
  fireEvent.pointerUp(release, pointer(clientX, 50, extra));
};
/**
 * A press of the left button with Control on a Mac, as Chromium tells the page of it there: the press, the menu at once, and the
 * release, with no click. `to` is where the pointer is moved to before it is let go.
 */
const controlPress = (target: Element, clientX: number, given: { clientY?: number; to?: [number, number]; release?: Element; extra?: object } = {}) => {
  const clientY = given.clientY ?? 50, held = { ctrlKey: true, ...given.extra };
  const [toX, toY] = given.to ?? [clientX, clientY];
  fireEvent.pointerDown(target, pointer(clientX, clientY, held));
  fireEvent.contextMenu(target, { button: 0, ctrlKey: true, clientX, clientY, ...given.extra });
  if (given.to) fireEvent.pointerMove(given.release ?? target, pointer(toX, toY, held));
  fireEvent.pointerUp(given.release ?? target, { ...pointer(toX, toY, held), buttons: 0 });
};
/** Put away the menu that is open, as Escape does. */
const closeMenu = () => { fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' }); };
const keyed = () => clip('c1', 10, 60, { transform: { ...NONE, x: { keys: [key(0, 0), key(20, 0.25), key(40, 0)] } } });

describe('a click with Control on a Mac', () => {
  beforeEach(() => { vi.stubGlobal('columbina', { platform: 'darwin' }); });

  it('chooses no clip and drags none, as the right click, and opens the menu of the clip, while ⌘ with a click adds a clip to those chosen', async () => {
    const { call } = wire(model([clip('c1', 10, 60), clip('c2', 100, 60)]));
    click(clipOf('c1'), HEADER_WIDTH + 30 * 4, {}, root());
    expect(chosenClips()).toEqual(['c1']);
    controlPress(clipOf('c2'), HEADER_WIDTH + 120 * 4, { release: root() });
    expect(chosenClips()).toEqual(['c1']);
    expect(screen.getByRole('menuitem', { name: 'Retime Controls' })).toBeTruthy();
    closeMenu();
    // Moved while it is held, it moves no clip.
    controlPress(clipOf('c2'), HEADER_WIDTH + 120 * 4, { to: [HEADER_WIDTH + 160 * 4, 50], release: root() });
    closeMenu();
    await settle();
    expect(applied(call)).toEqual([]);
    expect(clipOf('c2').style.getPropertyValue('--start')).toBe('100');
    click(clipOf('c2'), HEADER_WIDTH + 120 * 4, { metaKey: true }, root());
    expect(chosenClips()).toEqual(['c1', 'c2']);
  });

  it('drags no marker and opens its menu, while a drag with the left button alone moves it', async () => {
    const { call } = wire(model([clip('c1', 10, 60)]));
    const pin = document.querySelector<HTMLElement>('[data-marker="/r1"] .timeline-marker-pin')!;
    controlPress(pin, 300, { to: [340, 50] });
    expect(screen.getByRole('menuitem', { name: 'Modify Marker' })).toBeTruthy();
    closeMenu();
    await settle();
    expect(applied(call)).toEqual([]);
    expect(document.querySelector<HTMLElement>('[data-marker="/r1"]')!.dataset.frame).toBe('25');
    fireEvent.pointerDown(pin, pointer(300)); fireEvent.pointerMove(pin, pointer(340)); fireEvent.pointerUp(pin, pointer(340));
    await settle();
    expect(applied(call).flatMap(each => (each as { ops: { op: string }[] }).ops.map(op => op.op))).toEqual(['set_marker']);
  });

  it('moves no handle of the Retime Controls, while a drag with the left button alone moves the speed point', async () => {
    const { call } = wire(model([clip('c1', 10, 60, { retime: POINTS })]));
    fireEvent.contextMenu(clipOf('c1'), { clientX: 200, clientY: 50 });
    fireEvent.click(screen.getByRole('menuitem', { name: 'Retime Controls' }));
    const lower = document.querySelector<HTMLElement>('[data-retime-handle="lower"][data-retime-at="20"]')!;
    controlPress(lower, 100, { to: [120, 50] });
    expect(document.querySelector('[data-test="retime-tip"]')).toBeNull();
    await settle();
    expect(applied(call)).toEqual([]);
    fireEvent.pointerDown(lower, pointer(100)); fireEvent.pointerMove(lower, pointer(120)); fireEvent.pointerUp(lower, pointer(120));
    await settle();
    expect(applied(call).length).toBeGreaterThan(0);
  });

  it('moves the playhead to no key of a clip, as the right button does not', () => {
    const { onSeek } = wire(model([keyed()]));
    const marks = [...clipOf('c1').querySelectorAll<HTMLElement>('.clip-key')];
    controlPress(marks[1], 100, { release: root() });
    expect(onSeek).not.toHaveBeenCalled();
    closeMenu();
    click(marks[1], 100, {}, root());
    expect(onSeek.mock.calls).toEqual([[30, false]]);
  });

  it('chooses no key of a keyframe track, while ⌘ with a click adds a key to those chosen', () => {
    wire(model([keyed()]));
    fireEvent.click(clipOf('c1').querySelector('[data-test="clip-keys-toggle"]')!);
    const track = document.querySelector<HTMLElement>('[data-key-track="c1"]')!;
    const diamonds = () => [...track.querySelectorAll<HTMLElement>('.key-track-key[data-key-row="transform.x"]')];
    const chosen = () => diamonds().filter(each => each.dataset.selected === 'true').map(each => Number(each.dataset.keyAt));
    click(diamonds()[0], 100);
    expect(chosen()).toEqual([10]);
    controlPress(diamonds()[1], 100);
    expect(chosen()).toEqual([10]);
    click(diamonds()[1], 100, { metaKey: true });
    expect(chosen()).toEqual([10, 30]);
  });

  it('changes the height of no track by a drag of the edge of its header, which the left button alone changes', () => {
    wire(model([clip('c1', 10, 60)]));
    const edge = screen.getByRole('separator', { name: /: V1$/ });
    const height = Number(edge.getAttribute('aria-valuenow'));
    controlPress(edge, 0, { clientY: 100, to: [0, 140] });
    expect(Number(edge.getAttribute('aria-valuenow'))).toBe(height);
    closeMenu();
    fireEvent.pointerDown(edge, pointer(0, 100)); fireEvent.pointerMove(edge, pointer(0, 140)); fireEvent.pointerUp(edge, pointer(0, 140));
    expect(Number(edge.getAttribute('aria-valuenow'))).toBe(height + 40);
  });

  it('chooses no key of the volume line, drags none and takes none away with Option', async () => {
    const { call } = wire(model([clip('c1', 10, 60)], [clip('a1c', 10, 60, { gain_db: gainKeys() })]));
    const line = screen.getByTestId('volume-line-a1c');
    const keys = line.querySelectorAll('[data-audio-key]');
    click(keys[0], 0);
    controlPress(keys[1], 100, { clientY: 40 });
    expect(line.querySelectorAll('[data-selected="true"]')).toHaveLength(1);
    closeMenu();
    controlPress(keys[1], 100, { clientY: 40, to: [100, 20] });
    closeMenu();
    controlPress(keys[1], 100, { clientY: 40, extra: { altKey: true } });
    closeMenu();
    await settle();
    expect(applied(call)).toEqual([]);
  });

  it('drags no fade of a clip, which the left button alone drags', async () => {
    const { call } = wire(model([clip('c1', 10, 60)], [clip('a1c', 10, 60)]));
    const handle = screen.getByTestId('fade-in-a1c');
    controlPress(handle, 0, { clientY: 4, to: [6, 4] });
    await settle();
    expect(applied(call)).toEqual([]);
    fireEvent.pointerDown(handle, pointer(0, 4)); fireEvent.pointerMove(handle, pointer(6, 4)); fireEvent.pointerUp(handle, pointer(6, 4));
    await settle();
    expect(applied(call).length).toBeGreaterThan(0);
  });
});

it('adds a clip and a key to those chosen by Ctrl with a click on Windows, as it did', () => {
  vi.stubGlobal('columbina', { platform: 'win32' });
  wire(model([keyed(), clip('c2', 100, 60)]));
  click(clipOf('c2'), HEADER_WIDTH + 120 * 4, {}, root());
  click(clipOf('c1'), HEADER_WIDTH + 30 * 4, { ctrlKey: true }, root());
  expect(chosenClips()).toEqual(['c1', 'c2']);
  fireEvent.click(clipOf('c1').querySelector('[data-test="clip-keys-toggle"]')!);
  const diamonds = [...document.querySelectorAll<HTMLElement>('[data-key-track="c1"] .key-track-key[data-key-row="transform.x"]')];
  click(diamonds[0], 100);
  click(diamonds[2], 100, { ctrlKey: true });
  expect(diamonds.filter(each => each.dataset.selected === 'true').map(each => Number(each.dataset.keyAt))).toEqual([10, 50]);
});

describe('a drag of media over the timeline', () => {
  const dragged = (effectAllowed: string) => ({ types: [MEDIA_DRAG], effectAllowed, dropEffect: 'none', getData: () => JSON.stringify({ session: 1, media: ['m1'] }) });
  const over = (effectAllowed: string) => {
    const dataTransfer = dragged(effectAllowed);
    fireEvent.dragOver(document.querySelector('.timeline-lane')!, { clientX: HEADER_WIDTH + 80, clientY: 45, dataTransfer });
    return dataTransfer.dropEffect;
  };

  it('asks on a Mac for a copy where the drag allows one, and else for what the keys held let it do, so that ⌘⇧ inserts', async () => {
    vi.stubGlobal('columbina', { platform: 'darwin' });
    const { call } = wire(model([clip('c1', 200, 60)]));
    // A drag of the media pool allows a copy and a move; a Mac leaves a copy alone with Option, a move with ⌘, and a link with Control.
    expect(['copyMove', 'copy', 'move', 'link', 'linkMove', 'all', 'uninitialized'].map(over)).toEqual(['copy', 'copy', 'move', 'link', 'move', 'copy', 'copy']);
    const dataTransfer = dragged('move');
    fireEvent.dragOver(document.querySelector('.timeline-lane')!, { clientX: HEADER_WIDTH + 80, clientY: 45, dataTransfer, metaKey: true, shiftKey: true });
    expect(dataTransfer.dropEffect).toBe('move');
    fireEvent.drop(document.querySelector('.timeline-lane')!, { clientX: HEADER_WIDTH + 80, clientY: 45, dataTransfer, metaKey: true, shiftKey: true });
    await settle();
    expect(applied(call)).toEqual([{ revision: 17, ops: [{ edit: 'insert', timeline: 't1', at: 20, source: { kind: 'media', media: 'm1' }, video_track: 'v1', audio_track: null }] }]);
  });

  it('asks for a copy on Windows and on Linux, whatever the drag allows', () => {
    for (const platform of ['win32', 'linux']) {
      vi.stubGlobal('columbina', { platform });
      wire(model([clip('c1', 200, 60)]));
      expect(['copyMove', 'move', 'link', 'none'].map(over), platform).toEqual(['copy', 'copy', 'copy', 'copy']);
      expect(['move', 'link', ''].map(dropEffectOf), platform).toEqual(['copy', 'copy', 'copy']);
      cleanup();
    }
  });
});

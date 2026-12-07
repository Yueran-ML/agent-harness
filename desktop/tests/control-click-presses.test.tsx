// @vitest-environment jsdom
/**
 * A click with Control on macOS where a menu is to be had (`src/studio/clicks.ts`): there it is the right click, and Chromium
 * tells the page of a press of the left button with Control, then of a context menu, and of no click. Such a press opens the
 * menu, and drags, chooses and toggles nothing, as the right button does: on a fader and a knob, in the node editors of the
 * Color and Fusion pages, on a thumbnail of the Color page, on a timeline and on the headers of the Fairlight timeline. ⌘ is
 * held in the place of Ctrl with a click there, and still chooses more. Elsewhere Ctrl with a click is a click, as it was.
 *
 * The menu of the sources of a sound clip, asked for with Ctrl or ⌘ held with the right click, is asked for so on macOS by ⌘ or
 * by Control with the right button, not by the click with Control that is the right click itself.
 */
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { Fader } from '../src/studio/audio/Fader';
import { Knob } from '../src/studio/audio/Knob';
import type { ColorClip } from '../src/studio/color/clips';
import { NodeEditor, NodeViews } from '../src/studio/color/NodeEditor';
import { newCorrector } from '../src/studio/color/nodeEdits';
import { ThumbnailTimeline } from '../src/studio/color/ThumbnailTimeline';
import { useGradeEditing } from '../src/studio/color/useGradeEditing';
import type { ClipTrack, Composition, Grade, GradeNode, Target, Timeline as TimelineModel } from '../src/studio/engine';
import { FairlightTimeline } from '../src/studio/fairlight/FairlightTimeline';
import { useFairlightView } from '../src/studio/fairlight/viewState';
import { newNode } from '../src/studio/fusion/edits';
import { FusionNodeEditor, type FusionSelection } from '../src/studio/fusion/FusionNodeEditor';
import { Timeline } from '../src/studio/timeline/Timeline';
import { likeABrowser } from './mounted';
import { clip, media, timeline } from './timeline-fixture';

beforeEach(() => {
  likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent);
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { callback(0); return 1; });
  vi.stubGlobal('cancelAnimationFrame', () => {});
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const on = (platform: string) => vi.stubGlobal('columbina', { platform });
/** A click with Control as Chromium tells it on macOS: the press of the left button, the menu at once, and the release. */
const controlClick = (element: Element, keys: MouseEventInit = {}, release: Element = element) => {
  fireEvent.pointerDown(element, { button: 0, buttons: 1, pointerId: 1, ctrlKey: true, ...keys });
  fireEvent.contextMenu(element, { button: 0, ctrlKey: true, ...keys });
  fireEvent.pointerUp(release, { button: 0, pointerId: 1, ctrlKey: true, ...keys });
};
/** A click with keys held: the press and the release of the left button. */
const click = (element: Element, keys: MouseEventInit = {}, release: Element = element) => {
  fireEvent.pointerDown(element, { button: 0, buttons: 1, pointerId: 1, ...keys });
  fireEvent.pointerUp(release, { button: 0, pointerId: 1, ...keys });
};
const engine = () => ({ call: vi.fn<EngineBridge['call']>().mockResolvedValue({ ok: true, result: {} }), onEvent: () => () => {} });

describe('a click with Control on a fader or a knob', () => {
  const fader = () => {
    const start = vi.fn(() => true), change = vi.fn();
    render(<Fader label="Gain" value={0} onStart={start} onChange={change} onEnd={() => {}} onCancel={() => {}} onCommit={change} />);
    return { cap: screen.getByRole('slider', { name: 'Gain' }), start, change };
  };
  const knob = () => {
    const start = vi.fn(() => true), change = vi.fn();
    render(<Knob label="Ratio" value={1} min={0} max={10} fallback={1} onStart={start} onChange={change} onEnd={() => {}} onCancel={() => {}} onCommit={change} />);
    return { cap: screen.getByRole('slider', { name: 'Ratio' }), box: screen.getByRole('spinbutton', { name: 'Ratio value' }), start, change };
  };

  it('drags nothing on macOS, as the right click opens a menu there', () => {
    on('darwin');
    const gain = fader();
    fireEvent.pointerDown(gain.cap, { button: 0, pointerId: 1, clientY: 100, ctrlKey: true });
    fireEvent.pointerMove(gain.cap, { pointerId: 1, clientY: 40, ctrlKey: true });
    expect(gain.start).not.toHaveBeenCalled();
    expect(gain.change).not.toHaveBeenCalled();
    cleanup();
    const ratio = knob();
    fireEvent.pointerDown(ratio.cap, { button: 0, pointerId: 1, clientY: 100, ctrlKey: true });
    fireEvent.pointerMove(ratio.cap, { pointerId: 1, clientY: 40, ctrlKey: true });
    fireEvent.pointerDown(ratio.box, { button: 0, pointerId: 1, clientX: 10, ctrlKey: true });
    fireEvent.pointerMove(ratio.box, { pointerId: 1, clientX: 60, ctrlKey: true });
    expect(ratio.start).not.toHaveBeenCalled();
    expect(ratio.change).not.toHaveBeenCalled();
  });

  it('drags them with ⌘ held on macOS, and with Ctrl held on Windows, as before', () => {
    on('darwin');
    const gain = fader();
    fireEvent.pointerDown(gain.cap, { button: 0, pointerId: 1, clientY: 100, metaKey: true });
    expect(gain.start).toHaveBeenCalledTimes(1);
    cleanup(); on('win32');
    const windows = fader();
    fireEvent.pointerDown(windows.cap, { button: 0, pointerId: 1, clientY: 100, ctrlKey: true });
    fireEvent.pointerMove(windows.cap, { pointerId: 1, clientY: 40, ctrlKey: true });
    expect(windows.start).toHaveBeenCalledTimes(1);
    expect(windows.change).toHaveBeenCalled();
    cleanup();
    const ratio = knob();
    fireEvent.pointerDown(ratio.cap, { button: 0, pointerId: 1, clientY: 100, ctrlKey: true });
    expect(ratio.start).toHaveBeenCalledTimes(1);
  });
});

const corrector = (id: string): GradeNode => ({ id, kind: 'corrector', label: '', enabled: true, params: newCorrector() });
const GRADE: Grade = { nodes: [corrector('n1'), corrector('n2')], links: [
  { from: 'source', to: 'n1', kind: 'rgb', input: 0 }, { from: 'n1', to: 'n2', kind: 'rgb', input: 0 }, { from: 'n2', to: 'output', kind: 'rgb', input: 0 },
] };
const C1: Target = { level: 'clip', timeline: 't1', clip: 'c1' };
function ColorNodes() {
  const [bridge] = useState(engine);
  const editing = useGradeEditing({ bridge, revision: 1, session: 1, grade: GRADE, target: C1 });
  const [views] = useState(() => new NodeViews());
  const [current, setCurrent] = useState<string | null>('n1');
  return <NodeEditor grade={GRADE} level="clip" levels={['clip']} onLevel={() => {}} current={current} onCurrent={setCurrent} hint="" target={C1}
    gradeKey="clip:c1" views={views} focused editing={editing} />;
}
const canvas = () => document.querySelector('[data-test="node-canvas"]')!;
const nodeOf = (id: string) => document.querySelector(`[data-node="${id}"]`)!;
const chosenNodes = () => [...document.querySelectorAll<SVGElement>('[data-node][data-chosen]')].map(each => each.dataset.node);

describe('a click with Control in the node editor of the Color page', () => {
  it('chooses no node more on macOS, and opens the menu of the node', () => {
    on('darwin');
    render(<ColorNodes />);
    controlClick(nodeOf('n2'), {}, canvas());
    expect(chosenNodes()).toEqual([]);
    expect(screen.getByRole('menu')).toBeTruthy();
  });

  it('keeps the nodes chosen on macOS for a click with Control on the graph, which opens its menu, as the right click does', () => {
    on('darwin');
    render(<ColorNodes />);
    click(nodeOf('n2'), { metaKey: true }, canvas());
    controlClick(canvas());
    expect(chosenNodes()).toEqual(['n2']);
    expect(screen.getByRole('menu')).toBeTruthy();
    // On Windows a click with Ctrl on the graph chooses no node more, as before.
    cleanup(); on('win32');
    render(<ColorNodes />);
    click(nodeOf('n2'), { ctrlKey: true }, canvas());
    click(canvas(), { ctrlKey: true });
    expect(chosenNodes()).toEqual([]);
  });

  it('chooses a node more with ⌘ held on macOS, and with Ctrl held on Windows, as before', () => {
    on('darwin');
    render(<ColorNodes />);
    click(nodeOf('n2'), { metaKey: true }, canvas());
    expect(chosenNodes()).toEqual(['n2']);
    cleanup(); on('win32');
    render(<ColorNodes />);
    click(nodeOf('n2'), { ctrlKey: true }, canvas());
    expect(chosenNodes()).toEqual(['n2']);
  });
});

const COMPOSITION: Composition = { nodes: [newNode('media_in', null, 'MediaIn1'), newNode('media_out', null, 'MediaOut1')],
  links: [{ from: 'MediaIn1', to: 'MediaOut1', input: 'input' }] };
function FusionNodes({ onSelection }: { onSelection: (selection: FusionSelection) => void }) {
  const [bridge] = useState(engine);
  const editing = useGradeEditing({ bridge, revision: 1, session: 1 });
  const [selection, setSelection] = useState<FusionSelection>({ current: 'MediaOut1', others: [] });
  return <FusionNodeEditor bridge={bridge} session={1} revision={1} clip={clip('c1', 0, 100)} composition={COMPOSITION} at={{ timeline: 't1', clip: 'c1' }}
    selection={selection} onSelection={chosen => { setSelection(chosen); onSelection(chosen); }} focused editing={editing} />;
}

describe('a click with Control in the node editor of the Fusion page', () => {
  it('chooses no node more on macOS', () => {
    on('darwin');
    const onSelection = vi.fn();
    render(<FusionNodes onSelection={onSelection} />);
    fireEvent.pointerDown(nodeOf('MediaIn1'), { button: 0, pointerId: 1, ctrlKey: true });
    fireEvent.pointerUp(canvas(), { button: 0, pointerId: 1, ctrlKey: true });
    expect(onSelection).not.toHaveBeenCalled();
  });

  it('chooses a node more with ⌘ held on macOS, and with Ctrl held on Windows, as before', () => {
    on('darwin');
    const mac = vi.fn();
    render(<FusionNodes onSelection={mac} />);
    click(nodeOf('MediaIn1'), { metaKey: true }, canvas());
    expect(mac).toHaveBeenLastCalledWith({ current: 'MediaOut1', others: ['MediaIn1'] });
    cleanup(); on('win32');
    const windows = vi.fn();
    render(<FusionNodes onSelection={windows} />);
    click(nodeOf('MediaIn1'), { ctrlKey: true }, canvas());
    expect(windows).toHaveBeenLastCalledWith({ current: 'MediaOut1', others: ['MediaIn1'] });
  });
});

describe('a click with Control on a thumbnail of the Color page', () => {
  const thumbnails = () => {
    const clips = [clip('c0', 0, 100), clip('c1', 100, 100)];
    const track: ClipTrack = { id: 'v1', kind: 'video', name: 'V1', enabled: true, locked: false, clips, transitions: [] };
    const listed: ColorClip[] = clips.map((each, at) => ({ clip: each, number: at + 1, track, trackNumber: 1 }));
    const onPick = vi.fn();
    render(<ThumbnailTimeline clips={listed} media={new Map([[media.id, media]])} rate={{ num: 25, den: 1 }} cache={null} current="c0" selected={new Set(['c0'])}
      onPick={onPick} pictures={{}} onPicture={() => {}} hint="" />);
    return { frame: document.querySelector('[data-clip="c1"] .color-thumb-frame')!, onPick };
  };

  it('chooses no clip on macOS, where it opens the menu of the thumbnail', () => {
    on('darwin');
    const strip = thumbnails();
    controlClick(strip.frame);
    expect(strip.onPick).not.toHaveBeenCalled();
  });

  it('chooses a clip more with ⌘ held on macOS, and with Ctrl held on Windows, as before', () => {
    on('darwin');
    const mac = thumbnails();
    click(mac.frame, { metaKey: true });
    expect(mac.onPick).toHaveBeenCalledWith('c1', { ctrl: true, shift: false });
    cleanup(); on('win32');
    const windows = thumbnails();
    click(windows.frame, { ctrlKey: true });
    expect(windows.onPick).toHaveBeenCalledWith('c1', { ctrl: true, shift: false });
  });
});

describe('a click with Control on a timeline', () => {
  const mount = () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(956);
    vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(400);
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 956, height: 400, right: 956, bottom: 400, x: 0, y: 0, toJSON() {} });
    const t: TimelineModel = timeline();
    t.tracks.push({ id: 'a1', name: 'A1', kind: 'audio', enabled: true, locked: false, clips: [clip('s1', 0, 100)], transitions: [] });
    const onSeek = vi.fn(), onTrackSelect = vi.fn(), onClipContext = vi.fn();
    render(<Timeline timeline={t} media={[media]} bridge={engine()} session={1} revision={0} frame={0} playing={false} onSeek={onSeek}
      onTrackSelect={onTrackSelect} onClipContext={onClipContext} />);
    const clipOf = (id: string) => document.querySelector(`[data-clip="${id}"]`)!;
    return { clipOf, chosen: (id: string) => clipOf(id).getAttribute('aria-selected'), onSeek, onTrackSelect, onClipContext,
      root: screen.getByRole('region', { name: 'Timeline' }), playhead: document.querySelector('.timeline-playhead')! };
  };

  it('chooses no clip and drags nothing on macOS: it chooses the track, as the right click does', () => {
    on('darwin');
    const view = mount();
    controlClick(view.clipOf('c2'), { clientX: 400, clientY: 60 }, view.root);
    expect(view.chosen('c2')).toBe('false');
    expect(view.onTrackSelect).toHaveBeenCalledWith('v1');
    // The playhead is taken nowhere by it.
    controlClick(view.playhead, { clientX: 400 }, view.root);
    expect(view.onSeek).not.toHaveBeenCalled();
  });

  it('chooses a clip more with ⌘ held on macOS, and with Ctrl held on Windows, as before', () => {
    on('darwin');
    const mac = mount();
    click(mac.clipOf('c2'), { metaKey: true, clientX: 400, clientY: 60 }, mac.root);
    expect(mac.chosen('c2')).toBe('true');
    cleanup(); on('win32');
    const windows = mount();
    click(windows.clipOf('c2'), { ctrlKey: true, clientX: 400, clientY: 60 }, windows.root);
    expect(windows.chosen('c2')).toBe('true');
    fireEvent.pointerDown(windows.playhead, { button: 0, pointerId: 1, ctrlKey: true, clientX: 400 });
    expect(windows.onSeek).toHaveBeenCalled();
  });

  it('opens the whole menu of a sound clip on macOS, and its sources alone with ⌘ or with Control and the right button', () => {
    on('darwin');
    const view = mount();
    const sourcesOnly = (keys: MouseEventInit) => {
      fireEvent.contextMenu(view.clipOf('s1'), keys);
      return (view.onClipContext.mock.lastCall![3] as { sourcesOnly: boolean }).sourcesOnly;
    };
    expect(sourcesOnly({ button: 0, ctrlKey: true })).toBe(false);
    expect(sourcesOnly({ button: 2 })).toBe(false);
    expect(sourcesOnly({ button: 2, ctrlKey: true })).toBe(true);
    expect(sourcesOnly({ button: 2, metaKey: true })).toBe(true);
    expect(sourcesOnly({ button: 0, ctrlKey: true, metaKey: true })).toBe(true);
  });

  it('opens the sources of a sound clip alone with Ctrl held on Windows, whichever button tells it, as before', () => {
    on('win32');
    const view = mount();
    const sourcesOnly = (keys: MouseEventInit) => {
      fireEvent.contextMenu(view.clipOf('s1'), keys);
      return (view.onClipContext.mock.lastCall![3] as { sourcesOnly: boolean }).sourcesOnly;
    };
    expect(sourcesOnly({ button: 0, ctrlKey: true })).toBe(true);
    expect(sourcesOnly({ button: 2, ctrlKey: true })).toBe(true);
    expect(sourcesOnly({ button: 2, metaKey: true })).toBe(true);
    expect(sourcesOnly({ button: 2 })).toBe(false);
  });
});

const song = (): TimelineModel => ({ ...timeline(), tracks: Array.from({ length: 4 }, (_, i) => ({
  id: `A${i + 1}`, kind: 'audio' as const, name: `Audio ${i + 1}`, enabled: true, locked: false, clips: [clip(`c${i}`, 10 * i, 50)], transitions: [],
})) });
function Fairlight() {
  const [bridge] = useState(engine);
  const [view, update] = useFairlightView(bridge, 1, 't1');
  const [chosen, setChosen] = useState<string[]>([]);
  return <FairlightTimeline view={view} update={update} bridge={bridge} session={1} timeline={song()} media={[media]} revision={4}
    frame={0} playing={false} onSeek={() => {}} selectedTracks={chosen} onTrackSelect={id => setChosen([id])} onTracksSelect={setChosen} />;
}

describe('a click with Control on a header of the Fairlight timeline', () => {
  const mount = () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(956);
    vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(424);
    render(<Fairlight />);
  };
  const header = (id: string) => document.querySelector(`[data-track="${id}"] .timeline-track-header`)!;
  const chosen = () => [...document.querySelectorAll<HTMLElement>('[data-mixer-selected]')].map(each => each.dataset.track);

  it('toggles no track on macOS: it does what the right click does, and opens the menu of the header', () => {
    on('darwin');
    mount();
    // The right button on A3, with A1 and A3 chosen by ⌘ and a click.
    click(header('A1')); click(header('A3'), { metaKey: true });
    expect(chosen()).toEqual(['A1', 'A3']);
    fireEvent.pointerDown(header('A3'), { button: 2, buttons: 2 });
    fireEvent.contextMenu(header('A3'), { button: 2 });
    fireEvent.pointerUp(header('A3'), { button: 2 });
    const right = chosen();
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' });
    cleanup();
    // The same with a click with Control in place of the right button.
    mount();
    click(header('A1')); click(header('A3'), { metaKey: true });
    controlClick(header('A3'));
    expect(chosen()).toEqual(right);
    expect(chosen()).not.toEqual(['A1']);
    expect(screen.getByRole('menu')).toBeTruthy();
  });

  it('toggles a track with ⌘ on macOS, and with Ctrl on Windows, as before', () => {
    on('darwin');
    mount();
    click(header('A1')); click(header('A3'), { metaKey: true }); click(header('A1'), { metaKey: true });
    expect(chosen()).toEqual(['A3']);
    cleanup(); on('win32');
    mount();
    click(header('A1')); click(header('A3'), { ctrlKey: true }); click(header('A1'), { ctrlKey: true });
    expect(chosen()).toEqual(['A3']);
  });
});

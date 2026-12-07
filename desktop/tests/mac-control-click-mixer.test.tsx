// @vitest-environment jsdom
/**
 * A click with Control on a Mac on the mixer and on the lanes of automation (`src/studio/fairlight/Mixer`, `PanControl`,
 * `ProcessorThumbnail`, `AutomationLanes`). On a Mac the left button pressed with Control is the right one: the page is told of the
 * press of the left button with Control, of the menu at once, and of the release, and of no click. Such a press switches, drags and
 * chooses nothing, as a press of the right button does not, and the menu that it opens does what the menu of a right click does,
 * with Control held as no key; ⌘ with the right button does what Ctrl with it does elsewhere. On Windows Ctrl does what it did.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { PanControl } from '../src/studio/audio/PanControl';
import { defaultDynamics, defaultEq } from '../src/studio/audio/processorModel';
import { defaultPan } from '../src/studio/audio/routingModel';
import type { EngineAnswer, Timeline } from '../src/studio/engine';
import { AutomationLane } from '../src/studio/fairlight/AutomationLanes';
import { Mixer } from '../src/studio/fairlight/Mixer';
import { timeline } from './timeline-fixture';
import { likeABrowser } from './mounted';

beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });

/**
 * A press of the left button with Control on a Mac, as Chromium tells the page of it there: the press, the menu at once, and the
 * release, with no click.
 */
const controlPress = (target: Element, held: object = {}, release: Element | Window = target) => {
  fireEvent.pointerDown(target, { button: 0, buttons: 1, ctrlKey: true, clientX: 100, clientY: 100, ...held });
  fireEvent.contextMenu(target, { button: 0, ctrlKey: true, clientX: 100, clientY: 100, ...held });
  fireEvent.pointerUp(release, { button: 0, ctrlKey: true, clientX: 100, clientY: 100, ...held });
};

/** Three tracks, Voice, Music and Room, each with an equalizer, the first of them chosen. */
function mixer() {
  const t = timeline([]);
  t.tracks = ['Voice', 'Music', 'Room'].map((name, i) => ({
    id: `a${i + 1}`, name, kind: 'audio' as const, enabled: true, locked: false, clips: [], transitions: [], strip: { eq: defaultEq(), dynamics: defaultDynamics() } as never,
  }));
  let revision = 4;
  const call = vi.fn(async (method: string, params: any) => ({ ok: true as const, result: method === 'audio.eq_response'
    ? { revision, sample_rate: 48000, frequencies: params.frequencies, gain_db: params.frequencies.map(() => 0) }
    : method === 'audio.dynamics_curve' ? { revision, inputs_db: params.inputs_db, outputs_db: params.inputs_db } : { revision: ++revision, done: [] } }));
  const props = { bridge: { call } as Pick<EngineBridge, 'call'>, timeline: t, revision, session: 1, frame: 0, selected: ['track:a1'], onSelect: vi.fn(), meters: null };
  render(<Mixer {...props} />);
  const writes = () => call.mock.calls.filter(([method]) => method === 'transaction.apply').map(([, params]) => params as { ops: { track?: string; patch?: unknown }[] });
  return { writes };
}
/** The tracks that an equalizer copied from Voice is pasted on, in a mixer of its own, by the menu that `open` opens on the equalizer of Music. */
async function pastedOn(open: (eq: Element) => void) {
  const { writes } = mixer();
  fireEvent.contextMenu(screen.getByRole('button', { name: 'EQ Voice' }));
  fireEvent.click(screen.getByRole('menuitem', { name: 'Copy' }));
  open(screen.getByRole('button', { name: 'EQ Music' }));
  fireEvent.click(screen.getByRole('menuitem', { name: 'Paste' })); await settle();
  const tracks = writes().map(each => each.ops.map(op => op.track));
  cleanup();
  return tracks;
}

/** A track whose pan is shown, in stereo, so that Ctrl with a drag spreads it. */
function pan() {
  const song = { ...timeline([]), tracks: [{ id: 'A1', name: 'Voice', kind: 'audio', format: 'stereo', enabled: true, locked: false, clips: [], transitions: [],
    strip: { pan: defaultPan(), outputs: [{ bus: 'B1', on: true }] } }], buses: [{ id: 'B1', name: 'Main', format: 'stereo', color: '#aaa' }] } as unknown as Timeline;
  const call = vi.fn(async (): Promise<EngineAnswer> => ({ ok: true, result: { revision: 8, done: [] } }));
  render(<PanControl context={{ bridge: { call }, session: 1, revision: 7, timeline: song, target: { track: 'A1' }, seconds: 0 }} stripKey="track:A1" />);
  return { writes: () => call.mock.calls.filter(c => (c as unknown[])[0] === 'transaction.apply') as unknown[] };
}

/** A lane of the fader with points at one and two seconds. */
async function lane() {
  const parameters = [{ path: 'fader_db', kind: 'continuous', scale: 'linear', value: 0, min: -100, max: 10 }];
  const call = vi.fn(async (method: string, _params?: unknown): Promise<EngineAnswer> => ({ ok: true,
    result: method === 'automation.parameters' ? { revision: 7, of: { track: 'a1' }, parameters } : { revision: 8, done: [] } }));
  const points = { fader_db: { points: [48000, 96000].map(at => ({ at: { ticks: at, scale: 48000 }, value: 0 })) } };
  const s = render(<AutomationLane bridge={{ call } as never} session={1} revision={7} timeline={timeline([])} of={{ track: 'a1' }} scale={4} from={0} to={100}
    height={128} snapping={false} marks={() => ({ in: null, out: null })} path="fader_db" pencil={false} onPath={() => {}} onEdit={() => {}} name="Voice"
    lanes={points} />);
  await settle();
  const svg = screen.getByLabelText('Voice Fader');
  return {
    point: (index: number) => s.container.querySelectorAll('circle')[index], svg,
    writes: () => call.mock.calls.filter(([method]) => method === 'transaction.apply').map(([, params]) => params as { ops: { action: string; at: unknown[] }[] }),
  };
}

describe('a click with Control on a Mac', () => {
  beforeEach(() => { vi.stubGlobal('columbina', { platform: 'darwin' }); });

  it('switches neither the mute nor the solo of a strip, nor its Solo Safe with Shift, as the right button does not', async () => {
    const { writes } = mixer();
    controlPress(screen.getByRole('button', { name: 'Mute Voice' }), {}, window);
    controlPress(screen.getByRole('button', { name: 'Solo Voice' }), {}, window);
    controlPress(screen.getByRole('button', { name: 'Solo Voice' }), { shiftKey: true }, window);
    await settle();
    expect(writes()).toEqual([]);
    // ⇧⌘ with a press and a release sets Solo Safe.
    fireEvent.pointerDown(screen.getByRole('button', { name: 'Solo Voice' }), { button: 0, metaKey: true, shiftKey: true });
    fireEvent.pointerUp(window); await settle();
    expect(writes()[0].ops[0]).toMatchObject({ track: 'a1', patch: { solo_safe: true } });
  });

  it('pastes an equalizer from its menu on the strip and those chosen with Option, as a right click with Alt, and on every strip with ⌥⌘', async () => {
    expect(await pastedOn(eq => fireEvent.contextMenu(eq, { button: 0, ctrlKey: true, altKey: true }))).toEqual([['a1', 'a2']]);
    expect(await pastedOn(eq => fireEvent.contextMenu(eq, { button: 2, metaKey: true, altKey: true }))).toEqual([['a1', 'a2', 'a3']]);
    // The right button with Control held is the right click with Ctrl there too.
    expect(await pastedOn(eq => fireEvent.contextMenu(eq, { button: 2, ctrlKey: true, altKey: true }))).toEqual([['a1', 'a2', 'a3']]);
  });

  it('neither drags the pan nor switches it, as ⌘ with a drag spreads it', async () => {
    vi.useFakeTimers();
    const { writes } = pan();
    const surface = screen.getByRole('slider', { name: 'Pan Voice' });
    fireEvent.pointerDown(surface, { button: 0, buttons: 1, ctrlKey: true, clientX: 100, clientY: 100 });
    fireEvent.contextMenu(surface, { button: 0, ctrlKey: true, clientX: 100, clientY: 100 });
    fireEvent.pointerMove(surface, { ctrlKey: true, clientX: 80, clientY: 60 });
    fireEvent.pointerUp(surface, { ctrlKey: true, clientX: 80, clientY: 60 });
    controlPress(surface);
    await act(async () => vi.advanceTimersByTimeAsync(600));
    expect(writes()).toEqual([]);
    fireEvent.pointerDown(surface, { button: 0, clientX: 100, clientY: 100, metaKey: true });
    fireEvent.pointerMove(surface, { clientX: 80, clientY: 60 }); fireEvent.pointerUp(surface);
    await act(async () => vi.advanceTimersByTimeAsync(600));
    expect((writes().at(-1) as [string, { ops: { patch: { strip: { pan: unknown } } }[] }])[1].ops[0].patch.strip.pan).toEqual({ spread: 89.2 });
  });

  it('chooses no point of a lane and takes none away with Option, and opens the menu of the point', async () => {
    const { point, svg, writes } = await lane();
    controlPress(point(1), { altKey: true }, svg); await settle();
    expect(writes()).toEqual([]);
    expect(screen.getByRole('menuitem', { name: 'Delete' })).toBeTruthy();
    fireEvent.click(screen.getByRole('menuitem', { name: 'Cancel' }));
    fireEvent.pointerDown(point(0), { button: 0 }); fireEvent.pointerUp(svg);
    controlPress(point(1), {}, svg);
    fireEvent.click(screen.getByRole('menuitem', { name: 'Cancel' }));
    fireEvent.keyDown(svg, { key: 'Delete' }); await settle();
    expect(writes().at(-1)!.ops[0]).toMatchObject({ action: 'remove', at: [{ ticks: 48000, scale: 48000 }] });
  });
});

describe('Ctrl on Windows', () => {
  beforeEach(() => { vi.stubGlobal('columbina', { platform: 'win32' }); });

  it('pastes an equalizer on every strip with Ctrl and Alt held with the right button, and sets Solo Safe with Ctrl and Shift held with a press', async () => {
    expect(await pastedOn(eq => fireEvent.contextMenu(eq, { button: 2, ctrlKey: true, altKey: true }))).toEqual([['a1', 'a2', 'a3']]);
    const { writes } = mixer();
    fireEvent.pointerDown(screen.getByRole('button', { name: 'Solo Voice' }), { button: 0, ctrlKey: true, shiftKey: true });
    fireEvent.pointerUp(window); await settle();
    expect(writes().at(-1)!.ops[0]).toMatchObject({ track: 'a1', patch: { solo_safe: true } });
  });

  it('spreads the pan with Ctrl and a drag, and takes a point away with Ctrl and Alt held with a click', async () => {
    const { writes } = pan();
    const surface = screen.getByRole('slider', { name: 'Pan Voice' });
    fireEvent.pointerDown(surface, { button: 0, clientX: 100, clientY: 100, ctrlKey: true });
    fireEvent.pointerMove(surface, { clientX: 80, clientY: 60 }); fireEvent.pointerUp(surface); await settle();
    expect((writes().at(-1) as [string, { ops: { patch: { strip: { pan: unknown } } }[] }])[1].ops[0].patch.strip.pan).toEqual({ spread: 89.2 });
    cleanup();
    const shown = await lane();
    fireEvent.pointerDown(shown.point(1), { button: 0, ctrlKey: true, altKey: true }); fireEvent.pointerUp(shown.svg); await settle();
    expect(shown.writes().at(-1)!.ops[0]).toMatchObject({ action: 'remove', at: [{ ticks: 96000, scale: 48000 }] });
  });
});

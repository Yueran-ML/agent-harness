// @vitest-environment jsdom
/**
 * The list of markers of the Edit page (`src/studio/markers/MarkerList`), and what the inspector
 * and the dialog of a new timeline set of what a project is exchanged with other editors by: the
 * name of a clip, the timecode that a timeline starts at, and whether it drops frames.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { emptyGrade, type Clip, type ClipTrack, type Marker, type Timeline } from '../src/studio/engine';
import { Inspector } from '../src/studio/inspector/Inspector';
import { MarkerList } from '../src/studio/markers/MarkerList';
import { NewTimeline } from '../src/studio/pages/NewTimeline';
import { clip, media } from './timeline-fixture';
import { likeABrowser } from './mounted';

beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); delete document.body.dataset.overlay; });
const settle = () => act(async () => { for (let i = 0; i < 12; i++) await Promise.resolve(); });

const marker = (id: string, at: number, fields: Partial<Marker> = {}): Marker => ({ id, at, length: 0, color: 'blue', name: '', note: '', ...fields });
const track = (id: string, kind: 'video' | 'audio', clips: Clip[]): ClipTrack => ({ id, kind, name: id.toUpperCase(), enabled: true, locked: false, clips, transitions: [] });
const make = (tracks: ClipTrack[], fields: Partial<Timeline> = {}): Timeline =>
  ({ id: 't1', name: 'Main', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000, tracks, grade: emptyGrade(), ...fields });
type Call = ReturnType<typeof vi.fn>;
const applied = (call: Call) => call.mock.calls.filter(([method]) => method === 'transaction.apply').map(([, params]) => params);
const sent = (...ops: object[]) => ({ revision: 17, ops });
const field = (name: string) => document.querySelector<HTMLInputElement>(`[data-test="${name}"]`)!;
const type = (input: HTMLElement, value: string, key = 'Enter') => { input.focus(); fireEvent.change(input, { target: { value } }); fireEvent.keyDown(input, { key }); };

describe('the list of markers', () => {
  /** c1 from frame 10: the place 5 of its media is shown at frame 15, and the place 500 is not shown. */
  const model = () => make([track('v1', 'video', [clip('c1', 10, 60, { markers: [marker('r2', 5, { name: 'Laugh' }), marker('r9', 500)] })])], {
    markers: [marker('r1', 25, { color: 'red', name: 'Scene 2', length: 10 }), marker('r3', 40, { note: 'Tighten' })],
  });
  function wire(timeline: Timeline | null = model()) {
    const call: Call = vi.fn().mockResolvedValue({ ok: true, result: {} });
    const onSeek = vi.fn();
    render(<MarkerList bridge={{ call } as unknown as Pick<EngineBridge, 'call'>} session={1} revision={17} timeline={timeline} media={[media]} onSeek={onSeek} />);
    return { call, onSeek };
  }
  const rows = () => [...document.querySelectorAll<HTMLElement>('tbody tr')];
  const keys = () => rows().map(each => each.dataset.marker);
  const rowOf = (key: string) => document.querySelector<HTMLElement>(`tbody tr[data-marker="${key}"]`)!;
  const cell = (key: string, label: string) => rowOf(key).querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!;

  it('has the markers of the timeline and those that its clips show, each with what it is', () => {
    wire();
    expect(keys()).toEqual(['c1/r2', '/r1', '/r3']);
    expect([...rowOf('/r1').querySelectorAll('td')].map(each => each.textContent)).toEqual(['', '', '00:00:01:00', '00:00:00:10', '', '', 'Timeline', '']);
    expect(rowOf('/r1').querySelector('[role="img"]')!.getAttribute('aria-label')).toBe('Red');
    expect(cell('/r1', 'Marker name').value).toBe('Scene 2');
    expect(cell('/r3', 'Notes').value).toBe('Tighten');
    expect(rowOf('c1/r2').querySelector('.marker-list-owner')!.textContent).toBe('Interview');
    expect(screen.getByRole('region', { name: 'Marker list' })).toBeDefined();
  });

  it('says that there are none on a timeline without any, and with no timeline', () => {
    wire(make([track('v1', 'video', [clip('c1', 10, 60)])]));
    expect(screen.getByText('No markers')).toBeDefined();
    cleanup();
    wire(null);
    expect(screen.getByText('No markers')).toBeDefined();
  });

  it('takes the playhead to a marker whose timecode is pressed', () => {
    const { onSeek } = wire();
    fireEvent.click(screen.getByRole('button', { name: 'Go to marker 00:00:00:15' }));
    expect(onSeek).toHaveBeenLastCalledWith(15, false);
    fireEvent.click(screen.getByRole('button', { name: 'Go to marker 00:00:01:15' }));
    expect(onSeek).toHaveBeenLastCalledWith(40, false);
  });

  it('writes its timecodes from the timecode that the timeline starts at', () => {
    wire({ ...model(), start_timecode: { frame: 90000, drop_frame: false } });
    expect(screen.getByRole('button', { name: 'Go to marker 01:00:01:00' })).toBeDefined();
  });

  it('is sorted by the head of a column, the other way round where it is pressed again', () => {
    wire();
    const head = (name: string) => screen.getByRole('button', { name }).closest('th')!;
    expect(head('Timecode').getAttribute('aria-sort')).toBe('ascending');
    expect(head('Name').getAttribute('aria-sort')).toBe('none');
    fireEvent.click(screen.getByRole('button', { name: 'Name' }));
    expect(keys()).toEqual(['/r3', 'c1/r2', '/r1']);
    expect(head('Name').getAttribute('aria-sort')).toBe('ascending');
    expect(head('Timecode').getAttribute('aria-sort')).toBe('none');
    fireEvent.click(screen.getByRole('button', { name: 'Name' }));
    expect(keys()).toEqual(['/r1', 'c1/r2', '/r3']);
    expect(head('Name').getAttribute('aria-sort')).toBe('descending');
    fireEvent.click(screen.getByRole('button', { name: 'Clip' }));
    expect(keys()).toEqual(['/r1', '/r3', 'c1/r2']);
  });

  it('is narrowed to a colour, to a text, and to the markers of the timeline', () => {
    wire();
    fireEvent.change(field('marker-filter'), { target: { value: 'red' } });
    expect(keys()).toEqual(['/r1']);
    fireEvent.change(field('marker-filter'), { target: { value: '' } });
    fireEvent.change(field('marker-search'), { target: { value: 'TIGHT' } });
    expect(keys()).toEqual(['/r3']);
    fireEvent.change(field('marker-search'), { target: { value: '' } });
    fireEvent.click(field('marker-clips'));
    expect(keys()).toEqual(['/r1', '/r3']);
  });

  it('writes a name and a note in place, each as one change, and leaves what was not changed', async () => {
    const { call } = wire();
    type(cell('/r3', 'Marker name'), ' Scene 3 ');
    await settle();
    expect(applied(call)).toEqual([sent({ op: 'set_marker', timeline: 't1', id: 'r3', name: 'Scene 3' })]);
    fireEvent.change(cell('c1/r2', 'Notes'), { target: { value: 'Good take' } });
    fireEvent.blur(cell('c1/r2', 'Notes'));
    await settle();
    expect(applied(call).at(-1)).toEqual(sent({ op: 'set_marker', timeline: 't1', clip: 'c1', id: 'r2', note: 'Good take' }));
    // Escape puts back what was there, and Enter on what was not changed sends nothing.
    type(cell('/r1', 'Marker name'), 'Scene 9', 'Escape');
    expect(cell('/r1', 'Marker name').value).toBe('Scene 2');
    fireEvent.keyDown(cell('/r1', 'Marker name'), { key: 'Enter' });
    await settle();
    expect(applied(call)).toHaveLength(2);
  });

  it('takes a marker away by the button at the end of its row', async () => {
    const { call } = wire();
    fireEvent.click(screen.getByRole('button', { name: 'Remove Marker 00:00:01:00' }));
    await settle();
    expect(applied(call)).toEqual([sent({ op: 'remove_marker', timeline: 't1', id: 'r1' })]);
  });

  it('colours the markers that are ticked, and takes them away, each as one step', async () => {
    const { call } = wire();
    expect(field('marker-chosen')).toBeNull();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select marker 00:00:00:15' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select marker 00:00:01:15' }));
    expect(field('marker-chosen').textContent).toContain('2 selected');
    fireEvent.change(field('marker-recolor'), { target: { value: 'green' } });
    await settle();
    expect(applied(call)).toEqual([sent(
      { op: 'set_marker', timeline: 't1', clip: 'c1', id: 'r2', color: 'green' },
      { op: 'set_marker', timeline: 't1', id: 'r3', color: 'green' },
    )]);
    fireEvent.click(field('marker-delete-chosen'));
    await settle();
    expect(applied(call).at(-1)).toEqual(sent(
      { op: 'remove_marker', timeline: 't1', clip: 'c1', id: 'r2' },
      { op: 'remove_marker', timeline: 't1', id: 'r3' },
    ));
  });

  it('ticks them all at once, and gives one that has the colour already no change', async () => {
    const { call } = wire();
    fireEvent.click(field('marker-all'));
    expect(field('marker-chosen').textContent).toContain('3 selected');
    fireEvent.change(field('marker-recolor'), { target: { value: 'red' } });
    await settle();
    expect(applied(call)).toEqual([sent(
      { op: 'set_marker', timeline: 't1', clip: 'c1', id: 'r2', color: 'red' },
      { op: 'set_marker', timeline: 't1', id: 'r3', color: 'red' },
    )]);
    fireEvent.click(field('marker-all'));
    expect(field('marker-chosen')).toBeNull();
  });
});

describe('the inspector', () => {
  function mount(timeline: Timeline, clips: string[] = []) {
    const call: Call = vi.fn().mockResolvedValue({ ok: true, result: {} });
    render(<Inspector bridge={{ call, onEvent: vi.fn(() => () => {}) } as unknown as Pick<EngineBridge, 'call' | 'onEvent'>} session={1} revision={17}
      timeline={timeline} media={[media]} clips={clips} transition={null} onSpeed={() => {}} />);
    return { call };
  }
  const row = (name: string) => document.querySelector<HTMLElement>(`[data-field="${name}"]`);
  const input = (name: string) => row(name)!.querySelector<HTMLInputElement>('input')!;
  const empty = (fields: Partial<Timeline> = {}) => make([track('v1', 'video', []), track('a1', 'audio', [])], fields);
  const one = (op: object) => [sent(op)];

  it('sets the timecode that a timeline starts at, typed whole', async () => {
    const { call } = mount(empty({ start_timecode: { frame: 90000, drop_frame: false } }));
    expect(input('start_timecode').value).toBe('01:00:00:00');
    // Drop-frame is offered only at a rate that has it.
    expect(row('drop_frame')).toBeNull();
    type(input('start_timecode'), 'ten o clock');
    await settle();
    expect(applied(call)).toEqual([]);
    type(input('start_timecode'), '10:00:00:00');
    await settle();
    expect(applied(call)).toEqual(one({ op: 'set_timeline', id: 't1', start_timecode: { frame: 900000, drop_frame: false } }));
  });

  it('shows 00:00:00:00 for a timeline that says no start', () => {
    mount(empty());
    expect(input('start_timecode').value).toBe('00:00:00:00');
  });

  it('offers drop-frame at 29.97, and keeps what the start is written as where it is turned on', async () => {
    const { call } = mount(empty({ rate: { num: 30000, den: 1001 }, start_timecode: { frame: 108000, drop_frame: false } }));
    const drop = row('drop_frame')!.querySelector('select')!;
    expect(drop.value).toBe('whole');
    fireEvent.change(drop, { target: { value: 'drop' } });
    await settle();
    expect(applied(call)).toEqual(one({ op: 'set_timeline', id: 't1', start_timecode: { frame: 107892, drop_frame: true } }));
  });

  it('writes a start that drops frames with a ;, and reads what is typed as drop-frame timecode', async () => {
    const { call } = mount(empty({ rate: { num: 30000, den: 1001 }, start_timecode: { frame: 107892, drop_frame: true } }));
    expect(input('start_timecode').value).toBe('01:00:00;00');
    expect(row('drop_frame')!.querySelector('select')!.value).toBe('drop');
    type(input('start_timecode'), '00:01:00;02');
    await settle();
    expect(applied(call)).toEqual(one({ op: 'set_timeline', id: 't1', start_timecode: { frame: 1800, drop_frame: true } }));
  });

  it('keeps what the start is written as where the frame rate is changed, in the same change', async () => {
    const { call } = mount(empty({ start_timecode: { frame: 90000, drop_frame: false } }));
    fireEvent.change(row('rate')!.querySelector('select')!, { target: { value: '24/1' } });
    await settle();
    expect(applied(call)).toEqual(one({ op: 'set_timeline', id: 't1', rate: { num: 24, den: 1 }, start_timecode: { frame: 86400, drop_frame: false } }));
  });

  it('names the clip chosen, and takes its name away for nothing written or the name of its media', async () => {
    const { call } = mount(make([track('v1', 'video', [clip('c1', 10, 60), clip('c2', 70, 60, { name: 'Take 2' })])]), ['c1']);
    expect(input('clip_name').value).toBe('Interview');
    type(input('clip_name'), ' Wide shot ');
    await settle();
    expect(applied(call)).toEqual(one({ op: 'set_clip', timeline: 't1', id: 'c1', name: 'Wide shot' }));
  });

  it('shows a dash for clips of different names, names them all in one change, and leaves one that is named so', async () => {
    const { call } = mount(make([track('v1', 'video', [clip('c1', 10, 60), clip('c2', 70, 60, { name: 'Take 2' })])]), ['c1', 'c2']);
    expect(input('clip_name').value).toBe('');
    expect(input('clip_name').placeholder).toBe('—');
    type(input('clip_name'), 'Take 2');
    await settle();
    expect(applied(call)).toEqual(one({ op: 'set_clip', timeline: 't1', id: 'c1', name: 'Take 2' }));
    // Written as the media is named, the clip that has a name of its own loses it.
    type(input('clip_name'), 'Interview');
    await settle();
    expect(applied(call).at(-1)).toEqual(sent({ op: 'set_clip', timeline: 't1', id: 'c2', name: null }));
  });
});

describe('the dialog of a new timeline', () => {
  function open() {
    const onCreate = vi.fn().mockResolvedValue(null);
    render(<NewTimeline media={[]} names={[]} onCreate={onCreate} onClose={() => {}} />);
    return onCreate;
  }

  it('starts it at 01:00:00:00 until another timecode is typed', async () => {
    const onCreate = open();
    expect(field('new-timeline-start').value).toBe('01:00:00:00');
    // 25 frames a second drops none: it is not offered.
    expect(field('new-timeline-drop')).toBeNull();
    fireEvent.change(field('new-timeline-start'), { target: { value: '00:00:00:00' } });
    fireEvent.click(field('create-timeline')); await settle();
    expect(onCreate.mock.calls[0][0]).toMatchObject({ rate: { num: 25, den: 1 }, start_timecode: { frame: 0, drop_frame: false } });
  });

  it('offers drop-frame where the rate chosen can drop frames', async () => {
    const onCreate = open();
    fireEvent.change(field('new-timeline-rate'), { target: { value: '30000/1001' } });
    expect(field('new-timeline-drop').checked).toBe(false);
    fireEvent.click(field('new-timeline-drop'));
    fireEvent.click(field('create-timeline')); await settle();
    expect(onCreate.mock.calls[0][0]).toMatchObject({ rate: { num: 30000, den: 1001 }, start_timecode: { frame: 107892, drop_frame: true } });
  });

  it('makes none while what is typed is no timecode, and says so', async () => {
    const onCreate = open();
    fireEvent.change(field('new-timeline-start'), { target: { value: '01:00:00:25' } });
    expect(field('create-timeline').disabled).toBe(true);
    expect(screen.getByRole('alert').textContent).toBe('This is not a timecode of this timeline');
    fireEvent.click(field('create-timeline')); await settle();
    expect(onCreate).not.toHaveBeenCalled();
  });
});

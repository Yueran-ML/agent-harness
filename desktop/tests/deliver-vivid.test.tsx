// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import type { EngineBridge } from '../src/bridge';
import { messagesFor } from '../src/i18n';
import type { HdrFault, HdrPreview, RenderVivid, RenderVividBase } from '../src/studio/engine';
import { cannedPreview } from '../src/studio/deliver/vivid/canned';
import { targetCode } from '../src/studio/deliver/vivid/model';
import { PREVIEW_DELAY_MS } from '../src/studio/deliver/vivid/useVividPreview';
import { VividPanel } from '../src/studio/deliver/vivid/VividPanel';
import { likeABrowser } from './mounted';

beforeEach(() => {
  likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent);
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { callback(0); return 1; });
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
});
afterEach(() => { cleanup(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const settle = () => act(async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); });
/** Let what is asked stand still for as long as the panel waits, and the engine answer. */
const wait = async () => { act(() => { vi.advanceTimersByTime(PREVIEW_DELAY_MS); }); await settle(); };
const box = (path: string) => document.querySelector<HTMLInputElement>(`[data-field="vivid-${path}"] input`)!;
const chooser = (path: string) => document.querySelector<HTMLSelectElement>(`select[data-field="vivid-${path}"]`)!;
const code = (path: string) => document.querySelector(`[data-code="${path}"]`)?.textContent;
const button = (name: string) => screen.getByRole('button', { name });
const radio = (name: string) => screen.getByRole('radio', { name }) as HTMLInputElement;
/** Write a number into a box of the panel: a double click, the number, Enter. */
const write = (field: HTMLInputElement, text: string) => {
  fireEvent.doubleClick(field);
  fireEvent.change(field, { target: { value: text } });
  fireEvent.keyDown(field, { key: 'Enter' });
};
const base: RenderVividBase = { m_p: 6553, m_m: 24, m_a: 900, m_b: 0, m_n: 10, k1: 1, k2: 1, k3: 1, delta_mode: 0, delta: 0 };
/** The base curve that the canned engine tells as the reference of every display. */
const reference: RenderVividBase = { m_p: 6144, m_m: 24, m_a: 924, m_b: 0, m_n: 10, k1: 1, k2: 1, k3: 1, delta_mode: 0, delta: 0 };

interface Mounted { value?: RenderVivid; frame?: number; disabledReason?: string | null; language?: string; faults?: HdrFault[] }

function mount(start: Mounted = {}) {
  /** The answers that the engine has not yet given, where a test holds them. */
  const held: (() => void)[] = [];
  let holding = false;
  const call = vi.fn((_method: string, params?: Record<string, unknown>) => {
    if (_method === 'render.hdr.preview.cancel') return Promise.resolve({ ok: true, result: null });
    const preview: HdrPreview = { ...cannedPreview(params ?? {}), faults: start.faults ?? [], valid: !start.faults?.length };
    const answer = { ok: true as const, result: preview };
    return holding ? new Promise<typeof answer>(resolve => held.push(() => resolve(answer))) : Promise.resolve(answer);
  });
  const bridge = { call } as unknown as Pick<EngineBridge, 'call'>;
  const changes: RenderVivid[] = [];
  function Host({ frame, disabledReason }: { frame: number; disabledReason?: string | null }) {
    const [value, setValue] = useState(start.value);
    return <VividPanel bridge={bridge} value={value} timeline="t1" frame={frame} disabledReason={disabledReason}
      onChange={next => { changes.push(next); setValue(next); }} />;
  }
  const tree = (frame: number, disabledReason = start.disabledReason) =>
    <Words.Provider value={messagesFor(start.language ?? 'en')}><Host frame={frame} disabledReason={disabledReason} /></Words.Provider>;
  const view = render(tree(start.frame ?? 10));
  return {
    call, changes,
    last: () => changes.at(-1),
    asked: () => call.mock.calls.map(([method, params]) => [method, params] as const),
    to: (frame: number, disabledReason?: string | null) => view.rerender(tree(frame, disabledReason)),
    hold: () => { holding = true; },
    answer: async () => { await act(async () => { held.shift()?.(); }); await settle(); },
  };
}

describe('the panel of HDR Vivid', () => {
  it('is named as uncertified in each language, says what was checked, and shows no logo', () => {
    for (const [language, name, note] of [
      ['en', 'HDR Vivid metadata (uncertified)', 'Only the bitstream is checked here: no HDR Vivid display was used.'],
      ['zh', 'HDR Vivid 元数据（未经认证）', '这里只核对码流，没有在 HDR Vivid 显示设备上验证过。'],
      ['ja', 'HDR Vivid メタデータ（未認証）', 'ここで確認しているのはビットストリームのみで、HDR Vivid 対応ディスプレイでは検証していません。'],
    ]) {
      mount({ language });
      expect(screen.getByRole('heading', { name }).textContent).toBe(name);
      expect(screen.getByRole('region', { name })).toBeTruthy();
      expect(screen.getByText(note)).toBeTruthy();
      // No picture of any kind: a panel that is off draws no plot either.
      expect(document.querySelectorAll('img, svg, picture, canvas')).toHaveLength(0);
      cleanup();
    }
  });

  it('is off at first and asks the engine nothing until it is turned on', async () => {
    const panel = mount();
    const enable = screen.getByRole('checkbox', { name: 'Write HDR Vivid metadata' }) as HTMLInputElement;
    expect(enable.checked).toBe(false);
    expect(radio('Per frame').disabled).toBe(true);
    await wait();
    expect(panel.call).not.toHaveBeenCalled();
    fireEvent.click(enable);
    expect(panel.last()).toEqual({ enabled: true });
    expect([radio('Per frame').checked, radio("Display's own").checked, radio('Per frame').disabled]).toEqual([true, true, false]);
    await wait();
    // The frame at the playhead, the display of the panel, and what the panel is set to.
    expect(panel.asked()).toEqual([['render.hdr.preview', { timeline: 't1', frame: 10, targets: [500], scene: false, hdr: { vivid: { enabled: true } } }]]);
    fireEvent.click(enable);
    expect(panel.last()).toEqual({ enabled: false });
    expect(document.querySelector('svg')).toBeNull();
  });

  it('says why the export cannot carry it, with everything disabled and the engine not asked', async () => {
    const reason = 'HDR Vivid is written into HEVC of 10 bits of an output of PQ, in an .mp4 or a .mov.';
    const panel = mount({ value: { enabled: true }, disabledReason: reason });
    expect(screen.getByRole('note').textContent).toBe(reason);
    expect((screen.getByRole('checkbox', { name: 'Write HDR Vivid metadata' }) as HTMLInputElement).disabled).toBe(true);
    expect(radio('Custom').disabled).toBe(true);
    expect(box('target-0').disabled).toBe(true);
    await wait();
    expect(panel.call).not.toHaveBeenCalled();
    expect(panel.changes).toEqual([]);
    // Once the export can carry it, the panel is as it was set, and the engine is asked.
    panel.to(10, null);
    expect(screen.queryByRole('note')).toBeNull();
    expect(radio('Custom').disabled).toBe(false);
    await wait();
    expect(panel.call).toHaveBeenCalledTimes(1);
  });

  it('draws the statistics of the frame and the curve of each display from what the engine tells', async () => {
    const panel = mount({ value: { enabled: true, curve: 'base', targets: [500, 300] } });
    expect(screen.getByRole('status').textContent).toBe('Measuring');
    await wait();
    const answered = cannedPreview(panel.asked()[0][1]!);
    const plot = screen.getByRole('img', { name: 'Tone mapping curves' });
    expect(plot.getAttribute('data-basis')).toBe('frame');
    // A dashed line for each display, of as many points as the engine told, from black.
    for (const at of [0, 1]) {
      const points = screen.getByTestId(`vivid-reference-${at}`).getAttribute('points')!.split(' ');
      expect(points).toHaveLength(answered.references[at].points!.length);
      expect(points[0]).toBe('0.0,300.0');
    }
    expect(screen.queryByTestId('vivid-custom-0')).toBeNull();
    // The statistics are marks on the axis of what goes in, and are read beside the plot in nits with their codes.
    expect(['minimum', 'average', 'maximum'].map(key => Number(screen.getByTestId(`vivid-mark-${key}`).getAttribute('data-nits'))))
      .toEqual([answered.statistics.minimum.nits, answered.statistics.average.nits, answered.statistics.maximum.nits]);
    const read = (key: string) => document.querySelector(`[data-statistic="${key}"] dd`)!.textContent!;
    expect(read('maximum')).toContain('3079');
    expect(read('maximum')).toMatch(/^100\d nits/);
    expect(read('variance')).toContain('1066');
    expect(read('light')).toBe('1000 / 180 nits');
    expect(read('scene')).toBe('1 · 0–119');
    expect(read('size')).toBe('480 × 270');
    // The axes are labelled in nits at the decades that the engine names, up to what is drawn.
    const labels = [...plot.querySelectorAll('.vivid-tick text')].map(each => each.textContent);
    expect(labels).toEqual(expect.arrayContaining(['0.01', '1', '100']));
    expect(labels).not.toContain('10000');
    expect(screen.getByText('Only the base curve is drawn: the splines that a display adds are not.')).toBeTruthy();
  });

  it('follows the playhead with one request at a time, the latest alone', async () => {
    const panel = mount({ value: { enabled: true } });
    // The playhead goes on before the panel has waited: only where it stops is asked for.
    for (const frame of [11, 12, 13]) { panel.to(frame); act(() => { vi.advanceTimersByTime(PREVIEW_DELAY_MS - 1); }); }
    expect(panel.call).not.toHaveBeenCalled();
    await wait();
    expect(panel.asked().map(([, params]) => params!.frame)).toEqual([13]);
    // While one is on its way, what is asked waits for it; of what was asked meanwhile, the latest alone is asked then.
    panel.hold();
    panel.to(20); await wait();
    panel.to(21); await wait();
    panel.to(22); await wait();
    expect(panel.asked()).toEqual([
      ['render.hdr.preview', expect.objectContaining({ frame: 13 })],
      ['render.hdr.preview', expect.objectContaining({ frame: 20 })],
      ['render.hdr.preview.cancel', {}], ['render.hdr.preview.cancel', {}],
    ]);
    await panel.answer();
    expect(panel.asked().filter(([method]) => method === 'render.hdr.preview').map(([, params]) => params!.frame)).toEqual([13, 20, 22]);
    // The answer to what is no longer asked was not shown; the one to what is asked is.
    expect(document.querySelector('[data-statistic="scene"] dd')!.textContent).toBe('1 · 0–119');
    panel.to(130);
    await panel.answer();
    await wait();
    await panel.answer();
    expect(document.querySelector('[data-statistic="scene"] dd')!.textContent).toBe('2 · 120–239');
  });

  it('sets the statistics, the curve and the displays as hdr.vivid takes them', async () => {
    const panel = mount({ value: { enabled: true } });
    fireEvent.click(radio('Per scene'));
    expect(panel.last()).toEqual({ enabled: true, statistics: 'scene' });
    expect(screen.getByText('Per scene draws the video once more before it is written.')).toBeTruthy();
    await wait();
    // The scene is measured where the statistics are of scenes, and told with how many frames of it were drawn.
    expect(panel.asked().at(-1)![1]).toMatchObject({ scene: true, hdr: { vivid: { statistics: 'scene' } } });
    expect(document.querySelector('[data-statistic="scene"] dd')!.textContent).toBe('1 · 0–119 · 120 Frames');
    expect(screen.getByRole('img', { name: 'Tone mapping curves' }).getAttribute('data-basis')).toBe('scene');
    fireEvent.click(radio('Per frame'));
    fireEvent.click(radio('Base'));
    expect(panel.last()).toEqual({ enabled: true, curve: 'base', targets: [500] });
    // A second display, half as bright; no third, as the syntax has two sets.
    fireEvent.click(button('Add display'));
    expect(panel.last()).toEqual({ enabled: true, curve: 'base', targets: [500, 250] });
    expect(screen.queryByRole('button', { name: 'Add display' })).toBeNull();
    write(box('target-1'), '320');
    expect(panel.last()).toEqual({ enabled: true, curve: 'base', targets: [500, 320] });
    // A display is of more than 100 nits and no more than 10000.
    write(box('target-0'), '50');
    expect(panel.last()!.targets).toEqual([101, 320]);
    write(box('target-0'), '4000');
    fireEvent.click(button('Remove display 2'));
    expect(panel.last()).toEqual({ enabled: true, curve: 'base', targets: [4000] });
    expect(screen.queryByRole('button', { name: 'Remove display 1' })).toBeNull();
    // The curve of the display takes no display; they are kept, and come back with the curve base.
    fireEvent.click(radio("Display's own"));
    expect(panel.last()).toEqual({ enabled: true });
    expect(box('target-0').value).toBe('4000');
    fireEvent.click(radio('Base'));
    expect(panel.last()).toEqual({ enabled: true, curve: 'base', targets: [4000] });
  });

  it('begins a custom curve as the reference of each display and shows each parameter as a number with its code', async () => {
    const panel = mount({ value: { enabled: true, curve: 'base', targets: [500, 300] } });
    await wait();
    fireEvent.click(radio('Custom'));
    expect(panel.last()).toEqual({ enabled: true, curve: 'given', sets: [{ target: 2771, base: reference }, { target: targetCode(300), base: reference }] });
    await wait();
    // The curve of each set is a full line, drawn of the points that the engine tells of it.
    expect(screen.getByTestId('vivid-custom-0').getAttribute('points')!.split(' ')).toHaveLength(17);
    expect(screen.getByTestId('vivid-custom-1')).toBeTruthy();
    // m_p is 10 × code / 16383: 3.750 of the code 6144; m_m is code / 10.
    expect([box('sets[0].base.m_p').value, code('sets[0].base.m_p')]).toEqual(['3.750', '6144']);
    expect([box('sets[0].base.m_m').value, code('sets[0].base.m_m')]).toEqual(['2.4', '24']);
    expect([box('sets[0].base.m_a').value, code('sets[0].base.m_a')]).toEqual(['0.903', '924']);
    expect(code('sets[0].target')).toBe('2771');
    // A number written is the nearest code of its field, and no more than the field holds.
    write(box('sets[0].base.m_p'), '4.5');
    expect(panel.last()!.sets![0].base!.m_p).toBe(7372);
    expect(code('sets[0].base.m_p')).toBe('7372');
    write(box('sets[0].base.m_p'), '25');
    expect(panel.last()!.sets![0].base!.m_p).toBe(16383);
    write(box('sets[0].base.m_b'), '0.125');
    expect(panel.last()!.sets![0].base!.m_b).toBe(512);
    // The choices of the syntax: K3 is 1, or 2 for the maximum of the frame; the factor is negative of the modes 2 and 6.
    fireEvent.change(chooser('sets[0].base.k3'), { target: { value: '2' } });
    expect(panel.last()!.sets![0].base!.k3).toBe(2);
    write(box('sets[0].base.delta'), '0.5');
    expect(panel.last()!.sets![0].base!.delta).toBe(64);
    fireEvent.change(chooser('sets[0].base.delta_mode'), { target: { value: '2' } });
    expect(panel.last()!.sets![0].base!.delta_mode).toBe(2);
    expect(box('sets[0].base.delta').value).toBe('-0.504');
    // The second set is untouched, and each set is of its own display.
    expect(panel.last()!.sets![1]).toEqual({ target: targetCode(300), base: reference });
    write(box('target-1'), '250');
    expect(panel.last()!.sets!.map(set => set.target)).toEqual([2771, targetCode(250)]);
  });

  it('resets a set to the reference, copies the first set into the second, and takes the base curve away', async () => {
    const panel = mount({ value: { enabled: true, curve: 'given', sets: [{ target: 2771, base, splines: [{ mode: 1, th: 600, delta1: 100, delta2: 100, strength: 128 }] }, { target: targetCode(300) }] } });
    // Until the engine has told a reference there is none to reset to.
    const resets = () => screen.getAllByRole('button', { name: 'Reset to reference' }) as HTMLButtonElement[];
    expect(resets().map(each => each.disabled)).toEqual([true, true]);
    expect(screen.getByText('No base curve: the display makes its own.')).toBeTruthy();
    await wait();
    expect(resets().map(each => each.disabled)).toEqual([false, false]);
    fireEvent.click(button('Copy from the first set'));
    expect(panel.last()!.sets![1]).toEqual({ target: targetCode(300), base, splines: [{ mode: 1, th: 600, delta1: 100, delta2: 100, strength: 128 }] });
    fireEvent.click(resets()[0]);
    expect(panel.last()!.sets![0]).toEqual({ target: 2771, base: reference });
    fireEvent.click(screen.getAllByRole('button', { name: 'Remove base curve' })[1]);
    expect(panel.last()!.sets![1]).toEqual({ target: targetCode(300), splines: [{ mode: 1, th: 600, delta1: 100, delta2: 100, strength: 128 }] });
  });

  it('adds up to two splines to a set, each with MB of the modes that carry it', async () => {
    const panel = mount({ value: { enabled: true, curve: 'given', sets: [{ target: 2771, base }] } });
    fireEvent.click(button('Add spline'));
    expect(panel.last()!.sets![0].splines).toEqual([{ mode: 1, th: 0, delta1: 0, delta2: 0, strength: 128 }]);
    expect(box('sets[0].splines[0].mb')).toBeNull();
    // The mode 0 carries MB: a slope in its six high bits and an offset in its two low bits.
    fireEvent.change(chooser('sets[0].splines[0].mode'), { target: { value: '0' } });
    expect(panel.last()!.sets![0].splines![0]).toEqual({ mode: 0, mb: 0, th: 0, delta1: 0, delta2: 0, strength: 128 });
    write(box('sets[0].splines[0].mb'), '129');
    expect(panel.last()!.sets![0].splines![0].mb).toBe(129);
    expect(screen.getByText('Slope 0.508 · Offset 0.033')).toBeTruthy();
    // TH is code / 4095; the strength is 2 × code / 255 − 1.
    write(box('sets[0].splines[0].th'), '0.25');
    expect(panel.last()!.sets![0].splines![0].th).toBe(1024);
    write(box('sets[0].splines[0].strength'), '-1');
    expect(panel.last()!.sets![0].splines![0].strength).toBe(0);
    fireEvent.click(button('Add spline'));
    expect(panel.last()!.sets![0].splines).toHaveLength(2);
    expect(screen.queryByRole('button', { name: 'Add spline' })).toBeNull();
    // A mode that carries no MB drops it.
    fireEvent.change(chooser('sets[0].splines[0].mode'), { target: { value: '3' } });
    expect(panel.last()!.sets![0].splines![0]).toEqual({ mode: 3, th: 1024, delta1: 0, delta2: 0, strength: 0 });
    fireEvent.click(button('Remove spline 1'));
    expect(panel.last()!.sets![0].splines).toEqual([{ mode: 1, th: 0, delta1: 0, delta2: 0, strength: 128 }]);
    fireEvent.click(button('Remove spline 1'));
    expect(panel.last()!.sets![0]).toEqual({ target: 2771, base });
  });

  it('sets up to seven gains of saturation, each the gain times 128', () => {
    const panel = mount({ value: { enabled: true } });
    fireEvent.click(button('Add gain'));
    expect(panel.last()).toEqual({ enabled: true, saturation: [128] });
    expect([box('saturation[0]').value, code('saturation[0]')]).toEqual(['1.000', '128']);
    write(box('saturation[0]'), '1.5');
    expect(panel.last()!.saturation).toEqual([192]);
    for (let more = 0; more < 6; more++) fireEvent.click(button('Add gain'));
    expect(panel.last()!.saturation).toHaveLength(7);
    expect(screen.queryByRole('button', { name: 'Add gain' })).toBeNull();
    fireEvent.click(button('Remove gain 1'));
    expect(panel.last()!.saturation).toEqual([128, 128, 128, 128, 128, 128]);
  });

  it('marks what the engine says wrong at its field, with the reason that the engine gives', async () => {
    const faults: HdrFault[] = [
      { field: 'sets[0].base.m_p', reason: 'range', message: 'base_param_m_p is 20000: its 14 bits hold 0 to 16383' },
      { field: 'sets[0].base.k3', reason: 'reserved', message: 'base_param_K3 is 5: it is 1, or 2 for the maximum of the frame, and anything else is reserved' },
      { field: 'saturation', reason: 'count', message: 'metadata has no more than seven gains of colour saturation' },
    ];
    mount({ value: { enabled: true, curve: 'given', sets: [{ target: 2771, base: { ...base, m_p: 20000, k3: 5 as 1 } }] }, faults });
    // Nothing is marked before the engine has said so; the value is shown as it is, a choice that the syntax has not among them.
    expect(document.querySelectorAll('[data-invalid]')).toHaveLength(0);
    expect([code('sets[0].base.m_p'), chooser('sets[0].base.k3').value]).toEqual(['20000', '5']);
    await wait();
    const said = (path: string) => document.querySelector(`[data-fault="${path}"]`)?.textContent;
    expect(said('sets[0].base.m_p')).toBe(faults[0].message);
    expect(said('sets[0].base.k3')).toBe(faults[1].message);
    expect(said('saturation')).toBe(faults[2].message);
    expect(box('sets[0].base.m_p').closest('[data-invalid]')).not.toBeNull();
    expect(chooser('sets[0].base.k3').closest('[data-invalid]')).not.toBeNull();
    expect(box('sets[0].base.m_a').closest('[data-invalid]')).toBeNull();
    expect(screen.getAllByRole('alert').map(each => each.textContent)).toEqual(expect.arrayContaining(faults.map(fault => fault.message)));
  });

  it('says that the preview failed in a sentence, and draws no older curve', async () => {
    const failing = vi.fn(async () => ({ ok: false as const, error: { code: -32602, message: 'hdr', data: { reason: 'hdr', field: 'hdr' } } }));
    const warned = vi.spyOn(console, 'warn').mockImplementation(() => {});
    render(<Words.Provider value={messagesFor('en')}>
      <VividPanel bridge={{ call: failing } as unknown as Pick<EngineBridge, 'call'>} value={{ enabled: true }} onChange={() => {}} timeline="t1" frame={0} />
    </Words.Provider>);
    await wait();
    expect(failing).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('alert').textContent!.length).toBeGreaterThan(0);
    expect(document.querySelector('svg')).toBeNull();
    expect(warned).toHaveBeenCalled();
  });

  it('is reached by the keyboard: its choices are radios and boxes, and a number is written with Enter', async () => {
    mount({ value: { enabled: true, curve: 'given', sets: [{ target: 2771, base }] } });
    // Every control is one that the Tab key stops at, or a radio of a group that the arrows walk.
    const controls = [...document.querySelectorAll<HTMLElement>('.vivid-panel input, .vivid-panel select, .vivid-panel button')];
    expect(controls.length).toBeGreaterThan(15);
    expect(controls.every(control => control.tabIndex >= 0)).toBe(true);
    expect(screen.getAllByRole('radiogroup').map(group => group.getAttribute('aria-label'))).toEqual(['Statistics', 'Curve']);
    // Enter on a box begins writing; Enter again sets the number.
    const field = box('sets[0].base.m_n');
    fireEvent.keyDown(field, { key: 'Enter' });
    expect(field.readOnly).toBe(false);
    fireEvent.change(field, { target: { value: '1.5' } });
    fireEvent.keyDown(field, { key: 'Enter' });
    expect(code('sets[0].base.m_n')).toBe('15');
  });
});

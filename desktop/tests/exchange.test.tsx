// @vitest-environment jsdom
/**
 * The exchange of a timeline with other editors (`src/studio/exchange`): what the dialogs make of
 * what the engine tells, the sheet of an import (the name of the timeline; of an EDL the frame
 * rate, the start timecode and the CDLs), the dialog of an export (the format, the track and the
 * CDLs of an EDL, the LUTs of the clips), the list of what was not carried, by its kind, and where
 * the studio offers them: the button of the Edit page, and the export of the list of markers. The
 * replay in a browser answers each with something to show.
 */
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { readFileSync } from 'node:fs';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import type { EngineBridge } from '../src/bridge';
import { exchangeEn, exchangeJa, exchangeZh, NOTE_KINDS } from '../src/messages/exchange';
import { zhCN } from '../src/messages/zh-CN';
import { createMockEngine } from '../src/mock';
import type { EngineAnswer, Timeline } from '../src/studio/engine';
import { ExchangeButton, ExchangeDialogs, ExchangeProvider } from '../src/studio/exchange/ExchangeDialogs';
import {
  carriesClips, edlRate, EXPORT_FORMATS, groupedNotes, isExported, isImported, ofOneTrack, pictureTracks, placeOf,
  type ExchangeNote, type TimelineChosen, type TimelineExported, type TimelineImported,
} from '../src/studio/exchange/exchange';
import { ExportTimeline } from '../src/studio/exchange/ExportTimeline';
import { ImportTimeline } from '../src/studio/exchange/ImportTimeline';
import { MarkerList } from '../src/studio/markers/MarkerList';
import { clip, media, timeline } from './timeline-fixture';
import { likeABrowser } from './mounted';

beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); delete document.body.dataset.overlay; });
const settle = () => act(async () => { for (let i = 0; i < 12; i++) await Promise.resolve(); });
const at = <T extends HTMLElement = HTMLElement>(name: string) => document.querySelector<T>(`[data-test="${name}"]`);
const there = <T extends HTMLElement = HTMLElement>(name: string) => {
  const found = at<T>(name);
  if (!found) throw new Error(`nothing is shown as "${name}"`);
  return found;
};
const press = async (name: string) => { fireEvent.click(there(name)); await settle(); };

const note = (kind: string, place: ExchangeNote['place'], reason = `why ${kind}`): ExchangeNote => ({ kind, place, reason });
const imported = (more: Partial<TimelineImported> = {}): TimelineImported => ({
  revision: 4, timeline: 't1', notes: [], beside: { offline: [], left_out: [] }, cdls: [], cdl_references: [], ...more,
});
const edl: TimelineChosen = { file: 'timeline-file-1', name: 'Reel 2', format: 'edl' };

describe('what the dialogs make of what the engine tells', () => {
  it('has a name for every kind of note that the engine has, in each language', () => {
    const source = readFileSync('../engine/crates/interchange/src/ir.rs', 'utf8');
    const kinds = [...source.matchAll(/Self::\w+ => "([a-z_]+)"/g)].map(found => found[1]);
    expect(kinds.length).toBeGreaterThan(30);
    expect(Object.keys(NOTE_KINDS).sort()).toEqual([...kinds].sort());
    for (const key of [...Object.values(NOTE_KINDS), 'Other'] as const) {
      expect([exchangeEn[key], typeof exchangeZh[key], typeof exchangeJa[key]], key).toEqual([key, 'string', 'string']);
    }
  });

  it('writes each format with the ending that the shell gives its file', () => {
    const shell = readFileSync('electron/main.cjs', 'utf8');
    for (const format of EXPORT_FORMATS) expect(shell, format.id).toContain(`${format.id}: { ending: '${format.ending}'`);
    expect(EXPORT_FORMATS.map(each => each.id)).toEqual(['otio', 'fcpxml', 'edl', 'marker_edl', 'marker_csv', 'cdl', 'ccc']);
    // An EDL and CDLs are of one track of picture; the lists of markers have no clips, whose grades could go as LUTs.
    expect(EXPORT_FORMATS.filter(each => ofOneTrack(each.id)).map(each => each.id)).toEqual(['edl', 'cdl', 'ccc']);
    expect(EXPORT_FORMATS.filter(each => !carriesClips(each.id)).map(each => each.id)).toEqual(['marker_edl', 'marker_csv']);
  });

  it('groups the notes by their kind, the kinds in the order that each was first told in', () => {
    const notes = [note('grade', { track: 'V1', item: 'c1' }), note('transition', { track: 'V1', item: 'x1' }), note('grade', { track: 'V1', item: 'c2' }),
      note('mixer', { timeline: true })];
    expect(groupedNotes(notes).map(group => [group.kind, group.notes.map(each => each.reason)])).toEqual([
      ['grade', ['why grade', 'why grade']], ['transition', ['why transition']], ['mixer', ['why mixer']],
    ]);
    expect(groupedNotes(notes)[0].notes[1].place).toEqual({ track: 'V1', item: 'c2' });
    expect(groupedNotes([])).toEqual([]);
  });

  it('says where a note is: nowhere for the timeline, a track, something on a track, or media', () => {
    expect(placeOf({ timeline: true })).toEqual({});
    expect(placeOf({ track: 'A2' })).toEqual({ track: 'A2' });
    expect(placeOf({ track: 'V1', item: 'c3' })).toEqual({ track: 'V1', item: 'c3' });
    expect(placeOf({ media: 'm4' })).toEqual({ media: 'm4' });
  });

  it('counts an EDL at the rate of the first timeline of the project, or at 24 frames a second, as the engine does', () => {
    expect(edlRate([])).toEqual({ num: 24, den: 1 });
    expect(edlRate([{ rate: { num: 30000, den: 1001 } }, { rate: { num: 25, den: 1 } }])).toEqual({ num: 30000, den: 1001 });
  });

  it('offers the tracks of picture of a timeline, and knows the answers of an import and of an export', () => {
    const both: Timeline = { ...timeline(), tracks: [...timeline().tracks, { id: 'a1', kind: 'audio', name: 'A1', enabled: true, locked: false, clips: [], transitions: [] }] };
    expect(pictureTracks(both)).toEqual([{ id: 'v1', name: 'V1' }]);
    expect(pictureTracks(null)).toEqual([]);
    expect(isImported(imported())).toBe(true);
    for (const given of [null, {}, { notes: [] }, { notes: [], beside: {} }, 'done']) expect(isImported(given)).toBe(false);
    expect(isExported({ path: 'C:/cut.otio', notes: [], beyond: [] })).toBe(true);
    for (const given of [null, { text: '{}', notes: [], beyond: [] }, { path: 'C:/cut.otio', notes: [] }]) expect(isExported(given)).toBe(false);
  });
});

describe('the sheet of an import', () => {
  function wire(chosen: TimelineChosen, answer: EngineAnswer<TimelineImported> = { ok: true, result: imported() }, timelines: Timeline[] = [timeline()]) {
    const onImport = vi.fn(async () => answer);
    const onImported = vi.fn();
    const onClose = vi.fn();
    render(<ImportTimeline chosen={chosen} timelines={timelines} onImport={onImport} onImported={onImported} onClose={onClose} />);
    return { onImport, onImported, onClose };
  }
  const type = (name: string, value: string) => fireEvent.change(there(name), { target: { value } });

  it('asks of an EDL the rate that it is counted at, which is that of the first timeline, where it starts and whether its CDLs are put as nodes', async () => {
    const { onImport } = wire(edl);
    expect(there('import-timeline-file').textContent).toBe('Reel 2CMX 3600 EDL');
    expect(there<HTMLInputElement>('import-timeline-name').value).toBe('Reel 2');
    expect(there<HTMLSelectElement>('import-timeline-rate').value).toBe('25/1');
    expect(there<HTMLInputElement>('import-timeline-start').value).toBe('');
    expect(there<HTMLInputElement>('import-timeline-cdl').checked).toBe(false);
    // As it stands: the name of the file, the rate, and the start that the EDL has.
    await press('import-timeline-go');
    expect(onImport).toHaveBeenLastCalledWith({ file: 'timeline-file-1', name: 'Reel 2', rate: { num: 25, den: 1 } });
  });

  it('sends the start that is typed as the number of its frame at the rate chosen, dropping frames where that is asked for', async () => {
    const { onImport } = wire(edl, { ok: false, error: { code: -32002, message: 'not yet', data: null } });
    type('import-timeline-name', '  Second reel ');
    type('import-timeline-start', '01:00:00:00');
    fireEvent.click(there('import-timeline-cdl'));
    // 25 frames a second drops none: there is nothing to ask.
    expect(at('import-timeline-drop')).toBeNull();
    await press('import-timeline-go');
    expect(onImport).toHaveBeenLastCalledWith({ file: 'timeline-file-1', name: 'Second reel', rate: { num: 25, den: 1 }, start: 90000, cdl: true });
    type('import-timeline-rate', '30000/1001');
    fireEvent.click(there('import-timeline-drop'));
    await press('import-timeline-go');
    expect(onImport).toHaveBeenLastCalledWith({ file: 'timeline-file-1', name: 'Second reel', rate: { num: 30000, den: 1001 }, start: 107892, cdl: true });
    // What is no timecode at the rate is said, and nothing is asked for until it is one.
    type('import-timeline-start', '01:00:00:45');
    expect(screen.getByText('This is not a timecode at this frame rate')).toBeDefined();
    expect(there<HTMLButtonElement>('import-timeline-go').disabled).toBe(true);
    fireEvent.submit(there('import-timeline'));
    await settle();
    expect(onImport).toHaveBeenCalledTimes(2);
  });

  it('defaults to 24 frames a second in a project without a timeline', () => {
    wire(edl, undefined, []);
    expect(there<HTMLSelectElement>('import-timeline-rate').value).toBe('24/1');
  });

  it('asks only the name of a file that says the rest itself, and leaves the name to the file where none is typed', async () => {
    const { onImport } = wire({ file: 'timeline-file-2', name: 'Cut', format: 'otio' });
    expect(there('import-timeline-file').textContent).toBe('CutOpenTimelineIO');
    for (const name of ['import-timeline-rate', 'import-timeline-start', 'import-timeline-cdl', 'import-timeline-unknown']) expect(at(name), name).toBeNull();
    await press('import-timeline-go');
    expect(onImport).toHaveBeenLastCalledWith({ file: 'timeline-file-2', name: 'Cut' });
    cleanup();
    const again = wire({ file: 'timeline-file-3', name: 'cut', format: null });
    expect(there('import-timeline-unknown').textContent).toBe('The name of this file does not say what it is');
    type('import-timeline-name', '   ');
    await press('import-timeline-go');
    expect(again.onImport).toHaveBeenLastCalledWith({ file: 'timeline-file-3' });
  });

  it('says what the engine refused, and stays open', async () => {
    const { onImported, onClose } = wire(edl, { ok: false, error: { code: -32002, message: 'Reel 2.edl cannot be read as a timeline: line 4', data: { reason: 'not_a_timeline' } } });
    await press('import-timeline-go');
    expect(there('import-timeline-refused').textContent).toBe('The timeline could not be importedReel 2.edl cannot be read as a timeline: line 4');
    expect(there('import-timeline-refused').querySelector('[lang="en"]')!.textContent).toContain('line 4');
    expect(at('import-timeline-result')).toBeNull();
    expect(onImported).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    expect(there<HTMLButtonElement>('import-timeline-go').disabled).toBe(false);
  });

  it('shows what came in: the timeline, the CDLs, the media that is offline, the clips left out, and what was not carried, by its kind', async () => {
    const told = imported({
      notes: [note('transition', { track: 'V1', item: 'x1' }, 'a wipe is put as a dissolve'), note('reel', { media: 'A001' }), note('transition', { track: 'V1', item: 'x2' }),
        note('rate', { timeline: true }), note('track', { track: 'A3' }), note('hologram', { timeline: true })],
      beside: {
        offline: [{ id: 'A001', name: 'A001C003', path: null, reel: 'A001' }, { id: 'm9', name: 'talk.mov', path: 'D:/lost/talk.mov', reel: null }],
        left_out: [{ track: 'V1', at: 96, length: 48, clip: 'c3', name: 'A001C003' }],
      },
      cdls: [{ clip: 'c16', cdl: { slope: [1, 1, 1], offset: [0, 0, 0], power: [1, 1, 1], saturation: 1 }, applied: true }],
    });
    const { onImported, onClose } = wire(edl, { ok: true, result: told });
    await press('import-timeline-go');
    expect(onImported).toHaveBeenCalledWith(told);
    expect(screen.getByRole('dialog', { name: 'Timeline imported' })).toBeDefined();
    expect(at('import-timeline')).toBeNull();
    // The timeline that the project now has is named as the project names it.
    expect(there('import-timeline-added').textContent).toBe('Main');
    expect(there('import-cdls').textContent).toBe('CDLs of the clips1Applied as a node');
    expect([...there('import-offline').querySelectorAll('li')].map(each => each.textContent)).toEqual(['A001C003A001', 'talk.movD:/lost/talk.mov']);
    // Where it was left out is written by the clock of the timeline.
    expect([...there('import-left-out').querySelectorAll('li')].map(each => each.textContent)).toEqual(['V1 · 00:00:03:21A001C003']);
    const groups = [...there('import-notes').querySelectorAll<HTMLDetailsElement>('details')];
    expect(groups.map(group => [group.dataset.kind, group.querySelector('summary')!.textContent, group.open])).toEqual([
      ['transition', 'Transitions2', true], ['reel', 'Reel names1', true], ['rate', 'Frame rates1', true], ['track', 'Tracks1', true], ['hologram', 'Other1', true],
    ]);
    expect([...groups[0].querySelectorAll('li')].map(each => each.textContent)).toEqual(['V1 · x1a wipe is put as a dissolve', 'V1 · x2why transition']);
    expect(groups[1].querySelector('li')!.textContent).toBe('Media A001why reel');
    expect(groups[2].querySelector('li')!.textContent).toBe('Whole timelinewhy rate');
    expect(groups[3].querySelector('li')!.textContent).toBe('Track A3why track');
    expect(groups[0].querySelector('[lang="en"]')!.textContent).toBe('a wipe is put as a dissolve');
    expect(at('exchange-clean')).toBeNull();
    await press('import-timeline-done');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('says that everything was carried where nothing is told, and names the timeline as it was asked for until the project has it', async () => {
    wire(edl, { ok: true, result: imported({ timeline: 't9' }) });
    await press('import-timeline-go');
    expect(there('import-timeline-added').textContent).toBe('Reel 2');
    expect(there('exchange-clean').textContent).toBe('Everything was carried');
    for (const name of ['import-notes', 'import-offline', 'import-left-out', 'import-cdls']) expect(at(name), name).toBeNull();
  });

  it('is said in the language of the interface', () => {
    render(<Words.Provider value={zhCN}><ImportTimeline chosen={edl} timelines={[]} onImport={vi.fn()} onClose={vi.fn()} /></Words.Provider>);
    expect(screen.getByRole('dialog', { name: '导入时间线' })).toBeDefined();
    expect(screen.getByText('把 CDL 应用为节点')).toBeDefined();
    expect(there('import-timeline-go').textContent).toBe('导入');
  });
});

describe('the dialog of an export', () => {
  const exported = (more: Partial<TimelineExported> = {}): TimelineExported => ({ path: 'D:\\cuts\\Main.edl', notes: [], beyond: [], ...more });
  function wire(answer: EngineAnswer<TimelineExported | null> = { ok: true, result: exported() }, timelines: Timeline[] = [timeline(), { ...timeline([clip('c3')]), id: 't2', name: 'Alternate' }]) {
    const onExport = vi.fn(async () => answer);
    const onClose = vi.fn();
    render(<ExportTimeline timelines={timelines} chosen="t1" media={[media]} onExport={onExport} onClose={onClose} />);
    return { onExport, onClose };
  }

  it('exports the timeline shown as OpenTimelineIO until something else is chosen', async () => {
    const { onExport } = wire({ ok: true, result: null });
    expect(there<HTMLSelectElement>('export-timeline-timeline').value).toBe('t1');
    expect(there<HTMLInputElement>('export-format-otio').checked).toBe(true);
    expect([...there('export-timeline').querySelectorAll('fieldset label')].map(each => each.textContent)).toEqual([
      'OpenTimelineIO (.otio)', 'FCPXML 1.10 (.fcpxml)', 'EDL of one track (.edl)', 'EDL of the markers (.edl)', 'CSV of the markers (.csv)',
      'ASC CDL (.cdl)', 'ASC CDL (.ccc)',
    ]);
    for (const name of ['export-timeline-track', 'export-timeline-cdl', 'export-timeline-flatten']) expect(at(name), name).toBeNull();
    await press('export-timeline-go');
    expect(onExport).toHaveBeenLastCalledWith({ timeline: 't1', format: 'otio', name: 'Main' });
    // Nothing chosen in Save As is nothing written: the dialog stays, to be asked again.
    expect(at('export-timeline-result')).toBeNull();
    expect(there<HTMLButtonElement>('export-timeline-go').disabled).toBe(false);
    fireEvent.change(there('export-timeline-timeline'), { target: { value: 't2' } });
    fireEvent.click(there('export-format-fcpxml'));
    fireEvent.click(there('export-timeline-luts'));
    await press('export-timeline-go');
    expect(onExport).toHaveBeenLastCalledWith({ timeline: 't2', format: 'fcpxml', name: 'Alternate', luts: true });
    // FCPXML writes multicam clips as such, unless they are to be laid flat as every other format lays them.
    fireEvent.click(there('export-timeline-flatten'));
    await press('export-timeline-go');
    expect(onExport).toHaveBeenLastCalledWith({ timeline: 't2', format: 'fcpxml', name: 'Alternate', luts: true, flatten: true });
  });

  it('asks of an EDL its track of picture and how the CDLs of its clips go, and of CDLs alone their track', async () => {
    const { onExport } = wire({ ok: true, result: null });
    fireEvent.click(there('export-format-edl'));
    expect(there<HTMLSelectElement>('export-timeline-track').value).toBe('v1');
    expect(there<HTMLSelectElement>('export-timeline-cdl').value).toBe('');
    await press('export-timeline-go');
    expect(onExport).toHaveBeenLastCalledWith({ timeline: 't1', format: 'edl', name: 'Main', track: 'v1' });
    fireEvent.change(there('export-timeline-cdl'), { target: { value: 'reference' } });
    fireEvent.click(there('export-timeline-luts'));
    expect(screen.getByText('The folder for the LUTs is asked for after the file')).toBeDefined();
    await press('export-timeline-go');
    expect(onExport).toHaveBeenLastCalledWith({ timeline: 't1', format: 'edl', name: 'Main', track: 'v1', cdl: 'reference', luts: true });
    // The CDLs alone are of the track too, and how they go into an EDL is no part of them.
    fireEvent.click(there('export-format-ccc'));
    expect(at('export-timeline-cdl')).toBeNull();
    await press('export-timeline-go');
    expect(onExport).toHaveBeenLastCalledWith({ timeline: 't1', format: 'ccc', name: 'Main', track: 'v1', luts: true });
    // A list of markers has neither a track nor clips whose grades could go as LUTs.
    fireEvent.click(there('export-format-marker_csv'));
    for (const name of ['export-timeline-track', 'export-timeline-cdl', 'export-timeline-luts']) expect(at(name), name).toBeNull();
    await press('export-timeline-go');
    expect(onExport).toHaveBeenLastCalledWith({ timeline: 't1', format: 'marker_csv', name: 'Main' });
  });

  it('exports no EDL of a timeline without a track of picture, and nothing of a project without a timeline', () => {
    const sound: Timeline = { ...timeline(), tracks: [{ id: 'a1', kind: 'audio', name: 'A1', enabled: true, locked: false, clips: [], transitions: [] }] };
    wire(undefined, [sound]);
    expect(there<HTMLButtonElement>('export-timeline-go').disabled).toBe(false);
    fireEvent.click(there('export-format-edl'));
    expect(there('export-timeline-no-track').textContent).toBe('This timeline has no video track');
    expect(there<HTMLButtonElement>('export-timeline-go').disabled).toBe(true);
    cleanup();
    wire(undefined, []);
    expect(there('export-timeline-none').textContent).toBe('No timeline to export');
    expect(there<HTMLButtonElement>('export-timeline-go').disabled).toBe(true);
  });

  it('says what the engine refused, and stays open', async () => {
    wire({ ok: false, error: { code: -32602, message: 'the rate of the timeline has no timecode', data: { reason: 'timeline' } } });
    await press('export-timeline-go');
    expect(there('export-timeline-refused').textContent).toBe('The timeline could not be exportedthe rate of the timeline has no timecode');
    expect(at('export-timeline-result')).toBeNull();
  });

  it('shows what was written, the LUTs that went with it, what the file does not carry and what no format exchanges, with the names of the clips', async () => {
    const told = exported({
      notes: [note('transform', { track: 'v1', item: 'c1' }), note('marker', { timeline: true })],
      beyond: [note('grade', { track: 'v1', item: 'c2' }), note('mixer', { timeline: true })],
      luts: [{ track: 'v1', clip: 'c1', path: 'D:\\cuts\\luts\\Main.c1.cube' }],
    });
    const { onClose } = wire({ ok: true, result: told });
    fireEvent.click(there('export-format-edl'));
    fireEvent.click(there('export-timeline-luts'));
    await press('export-timeline-go');
    expect(screen.getByRole('dialog', { name: 'Timeline exported' })).toBeDefined();
    expect(at('export-timeline')).toBeNull();
    expect(there('export-timeline-written').textContent).toBe('Written toMain.edl');
    expect(there('export-timeline-written').querySelector('[title]')!.getAttribute('title')).toBe('D:\\cuts\\Main.edl');
    expect([...there('export-luts').querySelectorAll('li')].map(each => each.textContent)).toEqual(['v1 · c1InterviewMain.c1.cube']);
    const kinds = (name: string) => [...there(name).querySelectorAll<HTMLElement>('details')].map(group => [group.dataset.kind, group.querySelector('li')!.textContent]);
    expect(kinds('export-notes')).toEqual([['transform', 'v1 · c1Interviewwhy transform'], ['marker', 'Whole timelinewhy marker']]);
    expect(kinds('export-beyond')).toEqual([['grade', 'v1 · c2Interviewwhy grade'], ['mixer', 'Whole timelinewhy mixer']]);
    expect(there('export-beyond').getAttribute('aria-label')).toBe('Not exchanged by any format');
    expect(at('exchange-clean')).toBeNull();
    await press('export-timeline-done');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('says that everything was carried by a file that lacks nothing', async () => {
    wire({ ok: true, result: exported({ path: 'D:/cuts/Main.otio' }) });
    await press('export-timeline-go');
    expect(there('export-timeline-written').textContent).toBe('Written toMain.otio');
    expect(there('exchange-clean').textContent).toBe('Everything was carried');
    for (const name of ['export-notes', 'export-beyond', 'export-luts']) expect(at(name), name).toBeNull();
  });
});

describe('where the studio offers the exchange', () => {
  type Shell = Pick<EngineBridge, 'chooseTimeline' | 'importTimeline' | 'exportTimeline'>;
  function wire(bridge: Shell, more: { timelines?: Timeline[]; children?: ReactNode } = {}) {
    const timelines = more.timelines ?? [timeline()];
    const onSelect = vi.fn();
    const onProblem = vi.fn();
    render(<ExchangeProvider bridge={bridge} language="ja" session={1} timelines={timelines} selected={timelines[0] ?? null} media={[media]}
      onSelect={onSelect} onProblem={onProblem}>
      <ExchangeButton />{more.children}<ExchangeDialogs />
    </ExchangeProvider>);
    return { onSelect, onProblem };
  }
  const shell = (answers: { chosen?: EngineAnswer<TimelineChosen | null>; imported?: EngineAnswer<TimelineImported>; exported?: EngineAnswer<TimelineExported | null> } = {}) => ({
    chooseTimeline: vi.fn(async () => answers.chosen ?? { ok: true as const, result: edl }),
    importTimeline: vi.fn(async () => answers.imported ?? { ok: true as const, result: imported({ timeline: 't7' }) }),
    exportTimeline: vi.fn(async () => answers.exported ?? { ok: true as const, result: { path: 'D:/cuts/Main.csv', notes: [], beyond: [] } }),
  });

  it('offers nothing in a shell that exchanges no timeline', () => {
    wire({});
    expect(at('exchange-menu')).toBeNull();
    cleanup();
    wire({ chooseTimeline: shell().chooseTimeline, importTimeline: shell().importTimeline });
    expect(at('exchange-menu')).toBeNull();
  });

  it('lets the file be chosen before the sheet of an import opens, and shows the timeline that came in', async () => {
    const bridge = shell();
    const { onSelect } = wire(bridge);
    await press('exchange-menu');
    expect(screen.getByRole('menu', { name: 'Timelines' })).toBeDefined();
    expect(there('menu-import-timeline').textContent).toBe('Import Timeline…');
    await press('menu-import-timeline');
    expect(bridge.chooseTimeline).toHaveBeenCalledWith({ language: 'ja' });
    expect(there<HTMLInputElement>('import-timeline-name').value).toBe('Reel 2');
    await press('import-timeline-go');
    expect(bridge.importTimeline).toHaveBeenCalledWith({ file: 'timeline-file-1', name: 'Reel 2', rate: { num: 25, den: 1 } });
    expect(onSelect).toHaveBeenCalledWith('t7');
    await press('import-timeline-done');
    expect(at('import-timeline-result')).toBeNull();
  });

  it('opens no sheet where no file was chosen, and says what the shell refused', async () => {
    const none = shell({ chosen: { ok: true, result: null } });
    const first = wire(none);
    await press('exchange-menu');
    await press('menu-import-timeline');
    expect(at('import-timeline')).toBeNull();
    expect(first.onProblem).not.toHaveBeenCalled();
    cleanup();
    const refusing = shell({ chosen: { ok: false, error: { code: null, message: 'No project is open in the studio.', data: null } } });
    const second = wire(refusing);
    await press('exchange-menu');
    await press('menu-import-timeline');
    expect(at('import-timeline')).toBeNull();
    expect(second.onProblem).toHaveBeenCalledTimes(1);
    expect(second.onProblem.mock.calls[0][0]).toBe('The timeline could not be imported');
    expect((second.onProblem.mock.calls[0][1] as Error).message).toBe('No project is open in the studio.');
  });

  it('opens the dialog of an export on the timeline shown, in the language of the interface, and offers none without a timeline', async () => {
    const bridge = shell({ exported: { ok: true, result: { path: 'D:/cuts/Main.otio', notes: [], beyond: [] } } });
    wire(bridge);
    await press('exchange-menu');
    await press('menu-export-timeline');
    expect(there<HTMLSelectElement>('export-timeline-timeline').value).toBe('t1');
    await press('export-timeline-go');
    expect(bridge.exportTimeline).toHaveBeenCalledWith({ timeline: 't1', format: 'otio', name: 'Main', language: 'ja' });
    expect(there('export-timeline-written').textContent).toBe('Written toMain.otio');
    cleanup();
    wire(shell(), { timelines: [] });
    await press('exchange-menu');
    expect(there<HTMLButtonElement>('menu-export-timeline').disabled).toBe(true);
    expect(there<HTMLButtonElement>('menu-import-timeline').disabled).toBe(false);
  });

  it('exports the list of markers as CSV and as an EDL of markers, where Save As says', async () => {
    const bridge = shell();
    const call = vi.fn().mockResolvedValue({ ok: true, result: {} });
    const model = timeline();
    const { onProblem } = wire(bridge, { children: <MarkerList bridge={{ call } as unknown as Pick<EngineBridge, 'call'>} session={1} revision={3} timeline={model} media={[media]} onSeek={vi.fn()} /> });
    expect(there('marker-export-csv').textContent).toBe('Export markers as CSV…');
    await press('marker-export-csv');
    expect(bridge.exportTimeline).toHaveBeenLastCalledWith({ language: 'ja', timeline: 't1', format: 'marker_csv', name: 'Main' });
    expect(screen.getByRole('dialog', { name: 'Markers exported' })).toBeDefined();
    expect(there('export-timeline-written').textContent).toBe('Written toMain.csv');
    // A list of markers lacks nothing of a timeline: nothing is said of what it does not carry.
    expect(at('exchange-clean')).toBeNull();
    await press('export-timeline-done');
    expect(at('export-timeline-result')).toBeNull();
    bridge.exportTimeline.mockResolvedValueOnce({ ok: false, error: { code: -32602, message: 'the rate of the timeline has no timecode', data: null } });
    await press('marker-export-edl');
    expect(bridge.exportTimeline).toHaveBeenLastCalledWith({ language: 'ja', timeline: 't1', format: 'marker_edl', name: 'Main' });
    expect(onProblem.mock.calls.at(-1)![0]).toBe('The markers could not be exported');
    expect(at('export-timeline-result')).toBeNull();
    // Nothing chosen in Save As is nothing to show.
    bridge.exportTimeline.mockResolvedValueOnce({ ok: true, result: null });
    await press('marker-export-edl');
    expect(at('export-timeline-result')).toBeNull();
    expect(onProblem).toHaveBeenCalledTimes(1);
  });

  it('has no export in a list of markers outside a shell that exchanges timelines, or without a timeline', () => {
    const call = vi.fn().mockResolvedValue({ ok: true, result: {} });
    render(<MarkerList bridge={{ call } as unknown as Pick<EngineBridge, 'call'>} session={1} revision={3} timeline={timeline()} media={[media]} onSeek={vi.fn()} />);
    expect(at('marker-export')).toBeNull();
    cleanup();
    wire(shell(), { children: <MarkerList bridge={{ call } as unknown as Pick<EngineBridge, 'call'>} session={1} revision={3} timeline={null} media={[media]} onSeek={vi.fn()} /> });
    expect(at('marker-export')).toBeNull();
  });

  it('is answered by the replay in a browser with something for each dialog to show', async () => {
    const replay = createMockEngine();
    wire(replay);
    await press('exchange-menu');
    await press('menu-import-timeline');
    expect(there('import-timeline-file').textContent).toBe('Harbour cutCMX 3600 EDL');
    fireEvent.click(there('import-timeline-cdl'));
    await press('import-timeline-go');
    expect(there('import-cdls').textContent).toBe('CDLs of the clips2Applied as a node');
    expect(there('import-offline').querySelectorAll('li')).toHaveLength(1);
    expect(there('import-left-out').querySelectorAll('li')).toHaveLength(1);
    expect([...there('import-notes').querySelectorAll<HTMLElement>('details')].map(group => group.dataset.kind)).toEqual(['transition', 'reel', 'offline']);
    await press('import-timeline-done');
    await press('exchange-menu');
    await press('menu-export-timeline');
    fireEvent.click(there('export-format-edl'));
    fireEvent.click(there('export-timeline-luts'));
    await press('export-timeline-go');
    expect(there('export-timeline-written').textContent).toBe('Written toMain.edl');
    expect(there('export-luts').querySelectorAll('li')).toHaveLength(1);
    expect([...there('export-notes').querySelectorAll<HTMLElement>('details')].map(group => group.dataset.kind)).toEqual(['transform', 'track_sound', 'marker']);
    expect([...there('export-beyond').querySelectorAll<HTMLElement>('details')].map(group => group.dataset.kind)).toEqual(['grade', 'mixer']);
  });
});

// @vitest-environment jsdom
/**
 * The export of photos of the Photo page (P4 of the photo plan): what its dialog chooses and keeps, what the shell is asked, how the
 * job is followed by `render.progress` of photos and cancelled, why photos that were not written were not, and the dialog and the
 * status in the bar of the page.
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Words } from '../src/app/locale';
import type { PhotoExportAsked } from '../src/bridge';
import { en } from '../src/messages/en';
import { zhCN } from '../src/messages/zh-CN';
import { newPhoto, type EngineEvent, type Media, type Photo, type PhotoExported } from '../src/studio/engine';
import { ExportDialog, PhotoExportStatus } from '../src/studio/photo/ExportDialog';
import {
  CHOICES_KEPT, choicesProblem, defaultChoices, exportAsked, failureReason, failuresByReason, keepChoices, keptChoices, patternValid,
  PhotoExports, photoExportsOf, sizeOf, suffixValid,
} from '../src/studio/photo/exports';
import { likeABrowser } from './mounted';

const all = (name: string, root: ParentNode = document) => [...root.querySelectorAll<HTMLElement>(`[data-test="${name}"]`)];
const the = (name: string, root: ParentNode = document) => {
  const found = all(name, root);
  if (found.length !== 1) throw new Error(`There is not exactly one "${name}".`);
  return found[0];
};
const settle = () => act(async () => { for (let i = 0; i < 40; i++) await Promise.resolve(); });
beforeEach(() => { likeABrowser(); localStorage.clear(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); delete document.body.dataset.overlay; localStorage.clear(); });

describe('what the dialog chooses', () => {
  it('begins as JPEG of 90 in sRGB at its own size, keeps what it chose, and reads back only what is one', () => {
    expect(keptChoices()).toEqual(defaultChoices());
    const chosen = { ...defaultChoices(), format: 'tiff' as const, bits: 16 as const, mode: 'fit' as const, width: 3000, height: 2000, suffix: '-print' };
    keepChoices(chosen);
    expect(keptChoices()).toEqual(chosen);
    localStorage.setItem(CHOICES_KEPT, JSON.stringify({ format: 'gif', bits: 12, quality: 70, mode: 'long_edge', strip_gps: 'yes', name: '{photo}' }));
    expect(keptChoices()).toEqual({ ...defaultChoices(), quality: 70, mode: 'long_edge', name: '{photo}' });
    localStorage.setItem(CHOICES_KEPT, 'not json');
    expect(keptChoices()).toEqual(defaultChoices());
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => { throw new Error('denied'); });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('denied'); });
    expect(keptChoices()).toEqual(defaultChoices());
    expect(() => keepChoices(chosen)).not.toThrow();
  });

  it('says what is wrong: a quality, a size, or a name', () => {
    const at = defaultChoices();
    expect(choicesProblem(at)).toBeNull();
    expect(choicesProblem({ ...at, quality: 0 })).toBe('quality');
    expect(choicesProblem({ ...at, quality: 0, format: 'png' })).toBeNull();
    expect(choicesProblem({ ...at, mode: 'long_edge', pixels: 70000 })).toBe('size');
    expect(choicesProblem({ ...at, mode: 'fit', width: 10, height: Number.NaN })).toBe('size');
    expect(choicesProblem({ ...at, mode: 'percent', percent: 0 })).toBe('size');
    expect(choicesProblem({ ...at, mode: 'original', pixels: -1 })).toBeNull();
    expect(choicesProblem({ ...at, name: '{name}_{when}' })).toBe('name');
    expect(choicesProblem({ ...at, suffix: 'a/b' })).toBe('name');
    expect(patternValid('{date} {index} - {title}{version}{photo}{name}')).toBe(true);
    expect(patternValid('{name')).toBe(false);
    expect(patternValid('name}')).toBe(false);
    expect(suffixValid('x'.repeat(64))).toBe(true);
    expect(suffixValid('x'.repeat(65))).toBe(false);
    expect(suffixValid('a\tb')).toBe(false);
  });

  it('asks the shell for what photo.export takes, the quality of a JPEG alone and 16 bits of a PNG or a TIFF alone', () => {
    const jpeg = { ...defaultChoices(), mode: 'short_edge' as const, pixels: 1080, bits: 16 as const, strip_gps: true };
    expect(exportAsked(['p1', 'p2'], jpeg, 'zh-CN')).toEqual({
      language: 'zh-CN', photos: ['p1', 'p2'], format: 'jpeg', quality: 90, bits: 8, space: 'srgb', size: { mode: 'short_edge', pixels: 1080 },
      enlarge: false, strip_gps: true, name: '{name}', suffix: '', overwrite: false,
    });
    const png = exportAsked(['p1'], { ...jpeg, format: 'png', space: 'display_p3', mode: 'percent', percent: 25 }, 'en');
    expect(png).not.toHaveProperty('quality');
    expect(png).toMatchObject({ bits: 16, space: 'display_p3', size: { mode: 'percent', percent: 25 } });
    expect(sizeOf({ ...defaultChoices(), mode: 'fit' })).toEqual({ mode: 'fit', width: 1920, height: 1080 });
    expect(sizeOf(defaultChoices())).toEqual({ mode: 'original' });
  });

  it('groups the photos that were not written by why', () => {
    const files: PhotoExported[] = [
      { photo: 'p1', path: 'C:\\out\\a.jpg', width: 10, height: 10 },
      { photo: 'p2', error: { code: -32002, message: 'gone', data: { reason: 'not_found' } } },
      { photo: 'p3', error: { code: -32001, message: 'taken', data: { reason: 'exists', path: 'x' } } },
      { photo: 'p4', error: { code: -32002, message: 'gone', data: { reason: 'not_found' } } },
      { photo: 'p5', error: { code: -32004, message: 'lost', data: { reason: 'draw' } } },
      { photo: 'p6', error: { code: -32000, message: 'odd' } },
    ];
    expect(failuresByReason(files)).toEqual([
      { reason: 'read', photos: ['p2', 'p4'] }, { reason: 'draw', photos: ['p5'] }, { reason: 'exists', photos: ['p3'] },
      { reason: 'other', photos: ['p6'] },
    ]);
    expect(failureReason({ code: -32602, data: { reason: 'too_large' } })).toBe('too_large');
    expect(failureReason({ code: -32001, data: { reason: 'write', path: 'x' } })).toBe('write');
  });
});

/** A shell that asks for a folder (`folder`: none for a dialog cancelled) and starts `photo.export`, or refuses it. */
function shell(folder: string | null = 'C:\\Exports', refusal: { code: number; message: string; data: unknown } | null = null) {
  const listeners = new Set<(event: EngineEvent) => void>();
  const call = vi.fn(async (method: string): Promise<unknown> => (method === 'render.cancel' ? { ok: true, result: {} } : { ok: true, result: {} }));
  const exportPhotos = vi.fn(async (_asked: PhotoExportAsked) => {
    if (refusal !== null) return { ok: false, error: refusal };
    return { ok: true, result: folder === null ? null : { job: 'render-3' } };
  });
  const bridge = {
    call, exportPhotos, reveal: vi.fn(async () => true),
    onEvent: (listener: (event: EngineEvent) => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  };
  const tell = (event: EngineEvent) => act(() => { listeners.forEach(listener => listener(event)); });
  const progress = (params: Record<string, unknown>) => tell({ kind: 'notification', session: 1, method: 'render.progress', params: { job: 'render-3', kind: 'photos', ...params } });
  return { bridge, call, exportPhotos, tell, progress };
}

describe('the export of photos of the page', () => {
  it('starts through the shell, follows the progress of its job alone, and ends as the engine tells', async () => {
    const given = shell();
    const exports = new PhotoExports(given.bridge as never);
    given.tell({ kind: 'opened', session: 1, project: 'F:/p', owned: true, pid: 1, revision: 0 });
    expect(await exports.start(exportAsked(['p1', 'p2'], defaultChoices(), 'en'), 1)).toEqual({ kind: 'started' });
    expect(exports.running()).toBe(true);
    expect(exports.getSnapshot().job).toMatchObject({ job: 'render-3', state: 'running', done: 0, total: 2 });
    // A job of a timeline, or of another, is not this one.
    given.tell({ kind: 'notification', session: 1, method: 'render.progress', params: { job: 'render-3', state: 'done', frame: 9, frames: 9, fps: 1 } });
    given.progress({ job: 'render-9', state: 'done', frame: 9, frames: 9, fps: 1 });
    expect(exports.getSnapshot().job!.state).toBe('running');
    given.progress({ state: 'running', frame: 1, frames: 2, fps: 0.5, path: 'C:\\Exports', failed: 0, photo: 'p2', part: 0.4 });
    expect(exports.getSnapshot().job).toMatchObject({ done: 1, total: 2, folder: 'C:\\Exports', photo: 'p2', part: 0.4 });
    const files = [{ photo: 'p1', path: 'C:\\Exports\\a.jpg', width: 1, height: 1 }, { photo: 'p2', error: { code: -32002, message: 'gone' } }];
    given.progress({ state: 'done', frame: 2, frames: 2, fps: 0.5, failed: 1, files, message: '1 of 2 photos could not be exported' });
    expect(exports.getSnapshot().job).toMatchObject({ state: 'done', failed: 1, files, photo: null, part: 0 });
    expect(exports.running()).toBe(false);
    // Told again, an export that ended stays as it ended; put away, it is gone.
    given.progress({ state: 'running', frame: 0, frames: 2 });
    expect(exports.getSnapshot().job!.state).toBe('done');
    await exports.reveal();
    expect(given.bridge.reveal).toHaveBeenCalledWith('render-3');
    exports.dismiss();
    expect(exports.getSnapshot().job).toBeNull();
  });

  it('cancels its job, says nothing was started where no folder was chosen, and hands on a refusal', async () => {
    const given = shell();
    const exports = new PhotoExports(given.bridge as never);
    await exports.start(exportAsked(['p1'], defaultChoices(), 'en'), 1);
    // A second is not asked for while one runs.
    expect(await exports.start(exportAsked(['p1'], defaultChoices(), 'en'), 1)).toMatchObject({ kind: 'refused', reason: 'busy' });
    await act(async () => { await exports.cancel(); });
    expect(given.call).toHaveBeenCalledWith('render.cancel', { job: 'render-3' }, { expectedSession: 1 });
    expect(exports.getSnapshot().job!.state).toBe('cancelling');
    given.progress({ state: 'cancelled', frame: 0, frames: 1, files: [] });
    expect(exports.getSnapshot().job!.state).toBe('cancelled');
    const none = new PhotoExports(shell(null).bridge as never);
    expect(await none.start(exportAsked(['p1'], defaultChoices(), 'en'), 1)).toEqual({ kind: 'cancelled' });
    expect(none.getSnapshot().job).toBeNull();
    const busy = new PhotoExports(shell('C:\\x', { code: -32001, message: 'an export is running', data: { reason: 'busy' } }).bridge as never);
    expect(await busy.start(exportAsked(['p1'], defaultChoices(), 'en'), 1)).toEqual({ kind: 'refused', reason: 'busy', message: 'an export is running' });
    // An engine gone stops it.
    const gone = shell();
    const stopping = new PhotoExports(gone.bridge as never);
    await stopping.start(exportAsked(['p1'], defaultChoices(), 'en'), 1);
    gone.tell({ kind: 'exited', session: 1, code: 1 } as EngineEvent);
    expect(stopping.getSnapshot().job!.state).toBe('stopped');
    // One for each bridge.
    expect(photoExportsOf(given.bridge as never)).toBe(photoExportsOf(given.bridge as never));
  });
});

const media = (id: string, name: string): Media => ({
  id, name, bin: null, mark_in: null, mark_out: null, path: `C:\\photos\\${name}`,
  identity: { size: 1, modified_us: 0, digest: '0'.repeat(64) },
  facts: { duration: { ticks: 1, scale: 25 }, video: { still: true, width: 600, height: 400, rate: { num: 25, den: 1 }, codec: 'mjpeg', bits: 8, rotation: 0 }, audio: null },
});
const photos: Photo[] = [{ ...newPhoto('m1'), id: 'p1' }, { ...newPhoto('m2'), id: 'p2' }, { ...newPhoto('m3'), id: 'p3' }];

function exportDialog(given: ReturnType<typeof shell>, chosen: Photo[], messages = en) {
  const exports = new PhotoExports(given.bridge as never);
  const onClose = vi.fn();
  const view = render(<Words.Provider value={messages}>
    <ExportDialog sets={{ chosen, album: photos, inAlbum: true }} exports={exports} session={1} language="zh-CN" onClose={onClose} />
  </Words.Provider>);
  return { ...view, exports, onClose };
}
const field = (name: string) => the(`export-${name}`) as HTMLInputElement;

describe('the dialog of the export', () => {
  it('offers everything that photo.export takes, and asks the shell for the photos chosen with what it chose', async () => {
    const given = shell();
    const view = exportDialog(given, [photos[1]]);
    expect((the('export-which-chosen') as HTMLInputElement).checked).toBe(true);
    expect([...(the('export-format') as unknown as HTMLSelectElement).options].map(option => option.textContent)).toEqual(['JPEG', 'PNG', 'TIFF']);
    expect([...(the('export-space') as unknown as HTMLSelectElement).options].map(option => option.value)).toEqual(['srgb', 'display_p3', 'adobe_rgb']);
    expect((the('export-bits') as unknown as HTMLSelectElement).disabled).toBe(true);
    expect(field('enlarge').disabled).toBe(true);
    fireEvent.change(field('quality'), { target: { value: '75' } });
    fireEvent.change(the('export-size-mode'), { target: { value: 'long_edge' } });
    fireEvent.change(field('pixels'), { target: { value: '2400' } });
    fireEvent.click(field('enlarge'));
    fireEvent.click(field('strip-gps'));
    fireEvent.click(the('export-token-date'));
    fireEvent.change(field('suffix'), { target: { value: '-web' } });
    fireEvent.click(field('overwrite'));
    fireEvent.click(the('export-confirm'));
    await settle();
    expect(given.exportPhotos).toHaveBeenCalledWith({
      language: 'zh-CN', photos: ['p2'], format: 'jpeg', quality: 75, bits: 8, space: 'srgb', size: { mode: 'long_edge', pixels: 2400 },
      enlarge: true, strip_gps: true, name: '{name}{date}', suffix: '-web', overwrite: true,
    });
    expect(view.onClose).toHaveBeenCalled();
    // What it chose is kept for the next time.
    expect(keptChoices()).toMatchObject({ quality: 75, mode: 'long_edge', pixels: 2400, name: '{name}{date}' });
  });

  it('exports the photos of the album where it is asked to, at 16 bits of a TIFF', async () => {
    const given = shell();
    exportDialog(given, [photos[0]]);
    fireEvent.click(the('export-which-album'));
    fireEvent.change(the('export-format'), { target: { value: 'tiff' } });
    expect(all('export-quality')).toHaveLength(0);
    fireEvent.change(the('export-bits'), { target: { value: '16' } });
    fireEvent.click(the('export-confirm'));
    await settle();
    expect(given.exportPhotos.mock.calls[0][0]).toMatchObject({ photos: ['p1', 'p2', 'p3'], format: 'tiff', bits: 16 });
    expect(given.exportPhotos.mock.calls[0][0]).not.toHaveProperty('quality');
  });

  it('says beside the field what is wrong, and asks nothing then', async () => {
    const given = shell();
    exportDialog(given, [], zhCN);
    expect(all('export-which-chosen')).toHaveLength(0);
    fireEvent.change(field('quality'), { target: { value: '101' } });
    expect(the('export-quality-said').textContent).toBe(zhCN.hint.studio.photoPage.export.qualityRange);
    expect(field('quality').getAttribute('aria-invalid')).toBe('true');
    expect((the('export-confirm') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(field('quality'), { target: { value: '80' } });
    fireEvent.change(field('pattern'), { target: { value: '{name}-{when}' } });
    expect(the('export-pattern-said').textContent).toBe(zhCN.hint.studio.photoPage.export.name);
    expect((the('export-confirm') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(field('pattern'), { target: { value: '{name}' } });
    fireEvent.change(the('export-size-mode'), { target: { value: 'percent' } });
    fireEvent.change(field('percent'), { target: { value: '0' } });
    expect(the('export-size-said').textContent).toBe(zhCN.hint.studio.photoPage.export.size);
    fireEvent.click(the('export-confirm'));
    await settle();
    expect(given.exportPhotos).not.toHaveBeenCalled();
  });

  it('stays open where no folder was chosen, and says why the engine refused', async () => {
    const none = shell(null);
    const view = exportDialog(none, [photos[0]]);
    fireEvent.click(the('export-confirm'));
    await settle();
    expect(view.onClose).not.toHaveBeenCalled();
    expect(all('export-refusal')).toHaveLength(0);
    cleanup();
    const refused = shell('C:\\x', { code: -32602, message: 'the pattern', data: { reason: 'name' } });
    const again = exportDialog(refused, [photos[0]]);
    fireEvent.click(the('export-confirm'));
    await settle();
    expect(the('export-refusal').textContent).toBe(en.hint.studio.photoPage.export.name);
    expect(again.onClose).not.toHaveBeenCalled();
  });
});

describe('the status of the export in the bar', () => {
  it('shows how far it is with Cancel, and at its end what was written and why the others were not', async () => {
    const given = shell();
    const exports = new PhotoExports(given.bridge as never);
    const mediaById = new Map([media('m1', 'beach.jpg'), media('m2', 'dunes.jpg'), media('m3', 'harbour.jpg')].map(each => [each.id, each]));
    render(<PhotoExportStatus exports={exports} mediaById={mediaById} photos={photos} />);
    expect(all('export-status')).toHaveLength(0);
    await act(async () => { await exports.start(exportAsked(['p1', 'p2', 'p3'], defaultChoices(), 'en'), 1); });
    given.progress({ state: 'running', frame: 1, frames: 3, fps: 1, path: 'C:\\Exports', failed: 0, photo: 'p2', part: 0.5 });
    expect(the('export-numbers').textContent).toBe('1 / 3');
    expect(the('export-bar').getAttribute('aria-valuenow')).toBe('50');
    fireEvent.click(the('export-cancel'));
    await settle();
    expect(given.call).toHaveBeenCalledWith('render.cancel', { job: 'render-3' }, { expectedSession: 1 });
    expect((the('export-cancel') as HTMLButtonElement).disabled).toBe(true);
    given.progress({
      state: 'done', frame: 3, frames: 3, fps: 1, failed: 2, message: '2 of 3 photos could not be exported',
      files: [
        { photo: 'p1', path: 'C:\\Exports\\beach.jpg', width: 600, height: 400 },
        { photo: 'p2', error: { code: -32001, message: 'taken', data: { reason: 'exists', path: 'x' } } },
        { photo: 'p3', error: { code: -32002, message: 'gone', data: { reason: 'not_found' } } },
      ],
    });
    expect(the('export-status').dataset.state).toBe('done');
    expect(the('export-written').textContent).toBe(`${en.label.studio.photoPage.export.written} 1`);
    expect(the('export-not-written').textContent).toBe(`${en.label.studio.photoPage.export.notWritten} 2`);
    fireEvent.click(the('export-details'));
    expect(the('export-summary-said').textContent).toBe(en.hint.studio.photoPage.export.someFailed);
    expect(all('export-failure').map(each => [each.dataset.reason, each.querySelector('dd')!.textContent])).toEqual([['read', 'harbour.jpg'], ['exists', 'dunes.jpg']]);
    fireEvent.click(document.querySelector<HTMLElement>('dialog [data-first]')!);
    fireEvent.click(the('export-reveal'));
    await settle();
    expect(given.bridge.reveal).toHaveBeenCalledWith('render-3');
    fireEvent.click(the('export-dismiss'));
    expect(all('export-status')).toHaveLength(0);
  });

  it.each([
    ['macOS', 'darwin', '/Users/me/Exports/beach.jpg', 'Show in Finder'],
    ['Windows', 'win32', 'C:\\Exports\\beach.jpg', 'Show folder'],
  ] as const)('names the button that shows the folder of the photos as %s names it', async (_system, platform, written, said) => {
    vi.stubGlobal('clavilux', { platform });
    const given = shell();
    const exports = new PhotoExports(given.bridge as never);
    render(<PhotoExportStatus exports={exports} mediaById={new Map([['m1', media('m1', 'beach.jpg')]])} photos={photos} />);
    await act(async () => { await exports.start(exportAsked(['p1'], defaultChoices(), 'en'), 1); });
    given.progress({ state: 'done', frame: 1, frames: 1, fps: 1, failed: 0, files: [{ photo: 'p1', path: written, width: 600, height: 400 }] });
    expect(the('export-reveal').textContent).toBe(said);
    fireEvent.click(the('export-reveal'));
    await settle();
    expect(given.bridge.reveal).toHaveBeenCalledWith('render-3');
  });
});

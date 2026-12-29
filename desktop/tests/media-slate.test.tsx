// @vitest-environment jsdom
/**
 * The camera, angle, scene, shot and take of media (`src/studio/media/slateFields.ts`): the
 * transaction that sets them, the copy of the project that follows it, the columns that show,
 * sort and search them, and the fields of the pool that write them on every medium chosen.
 */
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { poolEn, poolJa, poolZh, type PoolText } from '../src/messages/pool';
import { applyOp, type Media, type Op, type Project } from '../src/studio/engine';
import { COLUMN_IDS, columnOf, type Said } from '../src/studio/media/columns';
import { MediaPool } from '../src/studio/MediaPool';
import { found, MediaIndex, sortedBy, termsOf } from '../src/studio/media/search';
import { SlatePanel } from '../src/studio/media/SlatePanel';
import { LONGEST_SLATE_FIELD, SLATE_FIELDS, SLATE_WORDS, slateOf, slateOps, slatesOf, slateValue } from '../src/studio/media/slateFields';
import { likeABrowser } from './mounted';

beforeEach(() => { likeABrowser(); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const english: Said = { text: (key: PoolText) => poolEn[key], timelines: [] };
const identity = { size: 1, modified_us: 0, digest: '0'.repeat(64) };
const shot = (id: string, name: string, slate?: Media['slate']): Media => ({
  id, name, bin: null, mark_in: null, mark_out: null, path: `/media/${name}.mov`, identity,
  facts: { duration: { ticks: 250, scale: 25 }, video: { width: 1920, height: 1080, rate: { num: 25, den: 1 }, codec: 'h264', bits: 8, rotation: 0 }, audio: null },
  ...(slate ? { slate } : {}),
});
const wide = shot('m1', 'Wide', { camera: 'A', angle: 'Wide', scene: '12', shot: '4b', take: '3' });
const close = shot('m2', 'Close', { camera: 'B', angle: 'Close', scene: '12', take: '10' });
const plain = shot('m3', 'Plain');
const three = [wide, close, plain];
const idsOf = (media: readonly Media[]) => media.map(each => each.id);

describe('the transaction that sets a field of the media chosen', () => {
  it('has one operation for each medium that has another value, and none for one that has it already', () => {
    expect(slateOps(three, 'scene', '12')).toEqual([{ op: 'set_media_slate', id: 'm3', scene: '12' }]);
    expect(slateOps(three, 'camera', 'C')).toEqual([
      { op: 'set_media_slate', id: 'm1', camera: 'C' }, { op: 'set_media_slate', id: 'm2', camera: 'C' }, { op: 'set_media_slate', id: 'm3', camera: 'C' },
    ]);
    expect(slateOps([wide, close], 'scene', '12')).toEqual([]);
  });

  it('takes the field away, with null, where what is typed is nothing or blanks, from the media that have it', () => {
    expect(slateOps(three, 'take', '   ')).toEqual([{ op: 'set_media_slate', id: 'm1', take: null }, { op: 'set_media_slate', id: 'm2', take: null }]);
    expect(slateOps([plain], 'take', '')).toEqual([]);
  });

  it('keeps what is typed without the blanks at its ends and no longer than a field may be', () => {
    expect(slateValue('  Wide left ')).toBe('Wide left');
    expect(slateValue('')).toBeNull();
    expect([...slateValue('场'.repeat(LONGEST_SLATE_FIELD + 20))!]).toHaveLength(LONGEST_SLATE_FIELD);
  });
});

describe('what the fields say of the media chosen', () => {
  it('is what every one of them has, nothing where none has any, and null where they differ or none is chosen', () => {
    expect(slatesOf([wide])).toEqual({ camera: 'A', angle: 'Wide', scene: '12', shot: '4b', take: '3' });
    expect(slatesOf([wide, close])).toEqual({ camera: null, angle: null, scene: '12', shot: null, take: null });
    expect(slatesOf([plain, plain])).toEqual({ camera: '', angle: '', scene: '', shot: '', take: '' });
    expect(slatesOf([])).toEqual({ camera: null, angle: null, scene: null, shot: null, take: null });
  });
});

describe('the copy of the project', () => {
  const project = { media: three } as unknown as Project;

  it('sets the fields that are given, leaves the others, and takes away one that is set to null', () => {
    const set = applyOp(project, { op: 'set_media_slate', id: 'm2', camera: null, shot: '7' });
    expect(set.media[1].slate).toEqual({ angle: 'Close', scene: '12', shot: '7', take: '10' });
    expect(set.media[0]).toBe(wide);
    expect(set.media[2]).toBe(plain);
  });

  it('leaves media whose every field is taken away with no slate at all, as the engine writes it', () => {
    const written = applyOp(project, { op: 'set_media_slate', id: 'm3', angle: 'Top' });
    expect(written.media[2].slate).toEqual({ angle: 'Top' });
    const cleared = applyOp(written, { op: 'set_media_slate', id: 'm3', angle: null });
    expect(cleared.media[2]).toEqual(plain);
    expect('slate' in cleared.media[2]).toBe(false);
  });
});

describe('the columns of what is written of media', () => {
  const index = new MediaIndex(english);

  it('are five, after the reel, each saying its field or nothing', () => {
    expect(COLUMN_IDS.slice(COLUMN_IDS.indexOf('reel') + 1, COLUMN_IDS.indexOf('reel') + 6)).toEqual([...SLATE_FIELDS]);
    expect(SLATE_FIELDS.map(field => columnOf(field).cell(wide, english))).toEqual(['A', 'Wide', '12', '4b', '3']);
    expect(SLATE_FIELDS.map(field => columnOf(field).cell(plain, english))).toEqual(['', '', '', '', '']);
    expect(SLATE_FIELDS.map(field => english.text(columnOf(field).head))).toEqual(['Camera #', 'Angle', 'Scene', 'Shot', 'Take']);
  });

  it('are found by a search of all fields and of one column alone', () => {
    expect(idsOf(found(index, three, { terms: termsOf('4B'), field: 'all', kind: 'all' }))).toEqual(['m1']);
    expect(idsOf(found(index, three, { terms: termsOf('12'), field: 'scene', kind: 'all' }))).toEqual(['m1', 'm2']);
    // The name of m2 says Close as well: a search of the camera alone does not look at it.
    expect(idsOf(found(index, three, { terms: termsOf('close'), field: 'camera', kind: 'all' }))).toEqual([]);
    expect(idsOf(found(index, three, { terms: termsOf('close'), field: 'angle', kind: 'all' }))).toEqual(['m2']);
  });

  it('sort as they are read, take 3 before take 10, with media that have none first', () => {
    expect(idsOf(sortedBy(index, three, { by: 'take', descending: false }))).toEqual(['m3', 'm1', 'm2']);
    expect(idsOf(sortedBy(index, three, { by: 'take', descending: true }))).toEqual(['m2', 'm1', 'm3']);
    expect(idsOf(sortedBy(index, three, { by: 'camera', descending: false }))).toEqual(['m3', 'm1', 'm2']);
  });

  it('follow an operation that sets a field: the medium that changed is searched by its new words', () => {
    const before = { media: three } as unknown as Project;
    expect(idsOf(found(index, before.media, { terms: termsOf('crane'), field: 'all', kind: 'all' }))).toEqual([]);
    const after = applyOp(before, { op: 'set_media_slate', id: 'm3', angle: 'Crane' });
    expect(idsOf(found(index, after.media, { terms: termsOf('crane'), field: 'all', kind: 'all' }))).toEqual(['m3']);
  });
});

describe('the words of the fields', () => {
  it('are in Chinese and in Japanese, with no English left in them', () => {
    for (const key of ['Shot & Scene', ...SLATE_FIELDS.map(field => SLATE_WORDS[field])] as PoolText[]) {
      expect(poolZh[key], key).not.toMatch(/[A-Za-z]/);
      expect(poolJa[key], key).not.toMatch(/[A-Za-z]/);
      expect(poolEn[key], key).not.toMatch(/\.$/);
    }
  });
});

describe('the fields of the pool', () => {
  const field = (label: string) => screen.getByLabelText(label) as HTMLInputElement;

  it('show what all the media chosen have, and that they differ where they do', () => {
    render(<SlatePanel media={[wide, close]} onApply={async () => true} />);
    expect(field('Scene').value).toBe('12');
    expect(field('Camera #').value).toBe('');
    expect(field('Camera #').placeholder).toBe('—');
    expect(field('Camera #').closest('[data-field]')!.hasAttribute('data-mixed')).toBe(true);
    expect(field('Scene').closest('[data-field]')!.hasAttribute('data-mixed')).toBe(false);
    expect(slateOf(close, 'shot')).toBe('');
  });

  it('set what is typed on every medium chosen, in one transaction', () => {
    const apply = vi.fn<(ops: Op[]) => Promise<boolean>>(async () => true);
    render(<SlatePanel media={three} onApply={apply} />);
    field('Camera #').focus(); fireEvent.change(field('Camera #'), { target: { value: ' C ' } });
    fireEvent.keyDown(field('Camera #'), { key: 'Enter' });
    expect(apply).toHaveBeenCalledExactlyOnceWith([
      { op: 'set_media_slate', id: 'm1', camera: 'C' }, { op: 'set_media_slate', id: 'm2', camera: 'C' }, { op: 'set_media_slate', id: 'm3', camera: 'C' },
    ]);
  });

  it('take a field away from the media that have it where it is emptied, and send nothing where it is left as it was', () => {
    const apply = vi.fn<(ops: Op[]) => Promise<boolean>>(async () => true);
    render(<SlatePanel media={[wide, close]} onApply={apply} />);
    fireEvent.focus(field('Angle'));
    fireEvent.blur(field('Angle'));
    expect(apply).not.toHaveBeenCalled();
    fireEvent.change(field('Scene'), { target: { value: '' } });
    fireEvent.blur(field('Scene'));
    expect(apply).toHaveBeenCalledExactlyOnceWith([{ op: 'set_media_slate', id: 'm1', scene: null }, { op: 'set_media_slate', id: 'm2', scene: null }]);
  });

  it('are in the pane of the pool, and write on the media chosen there through one transaction of the engine', async () => {
    const call = vi.fn().mockResolvedValue({ ok: true, result: {} });
    render(<MediaPool media={three} bins={[]} timelines={[]} proxies={{}} loaded={null} bridge={{ call, onEvent: () => () => {} }} session={7}
      onImport={vi.fn()} onLoad={vi.fn()} onMakeAgain={vi.fn()} />);
    expect(document.querySelector('[data-test="pool-slate"]')).toBeNull();
    fireEvent.click(document.querySelector('[data-media="m1"]')!);
    fireEvent.click(document.querySelector('[data-media="m3"]')!, { ctrlKey: true });
    const fields = within(document.querySelector<HTMLElement>('[data-test="pool-pane"]')!).getByRole('region', { name: 'Shot & Scene' });
    const angle = within(fields).getByLabelText('Angle') as HTMLInputElement;
    expect(angle.placeholder).toBe('—');
    angle.focus(); fireEvent.change(angle, { target: { value: 'Top' } });
    fireEvent.keyDown(angle, { key: 'Enter' });
    await act(async () => { for (let i = 0; i < 20; i += 1) await Promise.resolve(); });
    expect(call).toHaveBeenLastCalledWith('transaction.apply', { ops: [
      { op: 'set_media_slate', id: 'm1', angle: 'Top' }, { op: 'set_media_slate', id: 'm3', angle: 'Top' },
    ] }, { expectedSession: 7 });
  });
});

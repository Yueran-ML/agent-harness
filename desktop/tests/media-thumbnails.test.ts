/**
 * The pictures that the rows of a list ask for (`Thumbnails.want`): a few are asked of the engine at
 * a time, the one wanted last first, and one that every row let go while it waited is never asked.
 */
import { describe, expect, it, vi } from 'vitest';
import type { EngineAnswer, Media } from '../src/studio/engine';
import { Thumbnails } from '../src/studio/media/Thumbnails';

const film = (id: string): Media => ({
  id, name: `${id}.mov`, bin: null, mark_in: null, mark_out: null, path: `C:/media/${id}.mov`,
  identity: { size: 1, modified_us: 0, digest: '0'.repeat(64) },
  facts: { duration: { ticks: 100, scale: 25 }, video: { width: 1920, height: 1080, rate: { num: 25, den: 1 }, codec: 'prores', bits: 10, rotation: 0 }, audio: null },
});
const ten = Array.from({ length: 10 }, (_, at) => film(`m${at + 1}`));

/** An engine that answers a picture when the test says so. */
function engine() {
  const waiting = new Map<string, (answer: EngineAnswer) => void>();
  const call = vi.fn((_method: string, params?: Record<string, unknown>) => new Promise<EngineAnswer>((resolve) => { waiting.set(String(params?.media), resolve); }));
  const asked = () => call.mock.calls.map(([, params]) => String(params?.media));
  const settle = async () => { for (let at = 0; at < 10; at += 1) await Promise.resolve(); };
  const answer = async (media: string) => { waiting.get(media)!({ ok: true, result: { width: 160, height: 90, png: media } }); await settle(); };
  const refuse = async (media: string) => { waiting.get(media)!({ ok: false, error: { code: -32002, message: 'the file cannot be read', data: null } }); await settle(); };
  return { cache: new Thumbnails({ call }), call, asked, answer, refuse };
}

describe('the pictures that the rows of a list want', () => {
  it('are asked of the engine four at a time', () => {
    const { cache, asked } = engine();
    for (const each of ten) cache.want(each);
    expect(asked()).toEqual(['m1', 'm2', 'm3', 'm4']);
  });

  it('are asked the one wanted last first, as each one before is answered', async () => {
    const { cache, asked, answer } = engine();
    for (const each of ten) cache.want(each);
    await answer('m1');
    expect(asked()).toEqual(['m1', 'm2', 'm3', 'm4', 'm10']);
    await answer('m3');
    expect(asked()).toEqual(['m1', 'm2', 'm3', 'm4', 'm10', 'm9']);
  });

  it('are never asked where every row let them go while they waited', async () => {
    const { cache, asked, answer } = engine();
    const wanted = ten.map(each => cache.want(each));
    wanted[9].release();
    wanted[8].release();
    await answer('m1');
    expect(asked()).toEqual(['m1', 'm2', 'm3', 'm4', 'm8']);
    for (const each of wanted) each.release();
    await answer('m2');
    await answer('m4');
    await answer('m8');
    // Nothing waits any more: the rows that left cost nothing.
    expect(asked()).toEqual(['m1', 'm2', 'm3', 'm4', 'm8']);
  });

  it('are read to the end once asked, though the row let go, and are kept for the row that wants them again', async () => {
    const { cache, call, answer } = engine();
    const first = cache.want(ten[0]);
    first.release();
    await answer('m1');
    await expect(first.image).resolves.toBe('data:image/png;base64,m1');
    await expect(cache.want(ten[0]).image).resolves.toBe('data:image/png;base64,m1');
    expect(call).toHaveBeenCalledTimes(1);
  });

  it('wait on while one of two rows that want the same one lets it go', async () => {
    const { cache, asked, answer } = engine();
    for (const each of ten.slice(0, 4)) cache.want(each);
    const one = cache.want(ten[4]);
    const other = cache.want(ten[4]);
    one.release();
    one.release();
    await answer('m1');
    expect(asked()).toEqual(['m1', 'm2', 'm3', 'm4', 'm5']);
    await answer('m5');
    await expect(other.image).resolves.toBe('data:image/png;base64,m5');
  });

  it('that could not be read are told so, make room for the next, and are asked again when wanted again', async () => {
    const { cache, asked, refuse } = engine();
    const wanted = ten.slice(0, 5).map(each => cache.want(each));
    const failed = expect(wanted[0].image).rejects.toThrow('the file cannot be read');
    await refuse('m1');
    await failed;
    expect(asked()).toEqual(['m1', 'm2', 'm3', 'm4', 'm5']);
    cache.want(ten[0]);
    expect(asked()).toEqual(['m1', 'm2', 'm3', 'm4', 'm5']);
    await refuse('m2');
    expect(asked()).toEqual(['m1', 'm2', 'm3', 'm4', 'm5', 'm1']);
  });
});

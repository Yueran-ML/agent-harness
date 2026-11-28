/**
 * The search, the filter by kind and the sorting of the media pool (`src/studio/media/search.ts`),
 * the columns that they read (`columns.ts`), and the media of a large bin that the replay and the
 * tests make of a seed (`largeBin.ts`).
 */
import { describe, expect, it, vi } from 'vitest';
import { poolEn, poolZh, type PoolText } from '../src/messages/pool';
import { applyOp, type Media, type Project } from '../src/studio/engine';
import { COLUMNS, COLUMN_IDS, kindOf, type Said } from '../src/studio/media/columns';
import { largeBin } from '../src/studio/media/largeBin';
import { asks, fold, found, MediaIndex, naturalKey, sortedBy, termsOf, type Asked } from '../src/studio/media/search';

const english: Said = { text: (key: PoolText) => poolEn[key], timelines: [] };
const identity = { size: 1, modified_us: 0, digest: '0'.repeat(64) };

const harbour: Media = {
  id: 'm1', name: 'Harbour', bin: null, mark_in: null, mark_out: null, path: 'C:\\media\\A001_C003.mov', identity,
  facts: {
    duration: { ticks: 250, scale: 25 },
    video: { width: 3840, height: 2160, rate: { num: 25, den: 1 }, codec: 'prores', bits: 10, rotation: 0 },
    audio: { rate: 48000, channels: 2, codec: 'pcm_s24le' },
    timecode: { frame: 90_000 }, reel: 'A001',
  },
};
const phone: Media = {
  id: 'm2', name: '采访 第三条', bin: 'b1', mark_in: null, mark_out: null, path: '/home/me/IMG_0412.MOV', identity,
  facts: { duration: { ticks: 8 * 60000, scale: 60000 }, video: { width: 1920, height: 1080, rate: { num: 60000, den: 1001 }, codec: 'hevc', bits: 8, rotation: 90 }, audio: null },
};
const theme: Media = {
  id: 'm3', name: 'Theme', bin: null, mark_in: null, mark_out: null, path: '/home/me/theme.wav', identity,
  facts: { duration: { ticks: 63 * 48000, scale: 48000 }, video: null, audio: { rate: 48000, channels: 2, codec: 'pcm_s16le' } },
};
const poster: Media = {
  id: 'm4', name: 'インタビューのポスター', bin: null, mark_in: null, mark_out: null, path: 'C:\\photos\\poster.PNG', identity,
  facts: { duration: { ticks: 1, scale: 25 }, video: { still: true, width: 4000, height: 6000, rate: { num: 25, den: 1 }, codec: 'png', bits: 16, rotation: 0 }, audio: null },
};
const four = [harbour, phone, theme, poster];
const ask = (text: string, given: Partial<Asked> = {}): Asked => ({ terms: termsOf(text), field: 'all', kind: 'all', ...given });
const idsOf = (media: readonly Media[]) => media.map(each => each.id);

describe('the words of a search', () => {
  it('are compared with letters of either case alike', () => {
    expect(fold('Harbour.MP4')).toBe('harbour.mp4');
  });

  it('are compared with the wide and the narrow forms of a letter, a digit and a kana alike', () => {
    expect(fold('ＡＢＣ１２３')).toBe('abc123');
    expect(fold('ｲﾝﾀﾋﾞｭｰ')).toBe('インタビュー');
  });

  it('write the sign between the two numbers of a size as the letter that is typed for it', () => {
    expect(fold('1920×1080')).toBe('1920x1080');
  });

  it('are parted into terms at blanks, wide ones too, and are no terms where nothing is typed', () => {
    expect(termsOf('  A001   c0003 ')).toEqual(['a001', 'c0003']);
    expect(termsOf('采访　第三')).toEqual(['采访', '第三']);
    expect(termsOf('   ')).toEqual([]);
  });

  it('are sorted as they are read: a smaller number before a larger one, whatever their lengths', () => {
    const names = ['clip 10', 'Clip 2', 'clip 1', 'clip 1b'];
    expect([...names].sort((one, other) => (naturalKey(one) < naturalKey(other) ? -1 : 1))).toEqual(['clip 1', 'clip 1b', 'Clip 2', 'clip 10']);
  });
});

describe('the columns of the media pool', () => {
  it('are each named once', () => {
    expect(new Set(COLUMN_IDS).size).toBe(COLUMNS.length);
    expect(COLUMN_IDS[0]).toBe('name');
  });

  it('tell a picture that moves from sound alone and from a still', () => {
    expect(four.map(kindOf)).toEqual(['video', 'video', 'audio', 'still']);
  });
});

describe('the index of the search', () => {
  it('holds of a medium its name, how long it lasts, its size, its rate, its codecs, its kind, its depth, its channels, its reel, its timecode and the name of its file', () => {
    const index = new MediaIndex(english);
    // After the five fields of the slate, the People and the Audio Category of media, of which it holds none.
    expect(index.text(harbour, 'all').split('\n')).toEqual([
      'harbour', '00:00:10:00', '3840x2160', '25', 'prores / pcm_s24le', 'video + audio', '10', '2', 'a001', '', '', '', '', '', '', '', '01:00:00:00',
      'a001_c003.mov',
    ]);
  });

  it('holds nothing where media has no such fact, the size of a picture as it is held upright, and no rate of a still', () => {
    const index = new MediaIndex(english);
    expect(index.text(theme, 'all').split('\n')).toEqual(['theme', '00:01:03:00', '', '', 'pcm_s16le', 'audio', '', '2', '', '', '', '', '', '', '', '', '', 'theme.wav']);
    expect(index.text(phone, 'resolution')).toBe('1080x1920');
    expect(index.text(phone, 'fps')).toBe('59.94');
    expect(index.text(poster, 'fps')).toBe('');
    expect(index.text(poster, 'type')).toBe('still');
  });

  it('says the kind of media in the words of the language', () => {
    const chinese = new MediaIndex({ text: (key: PoolText) => poolZh[key], timelines: [] });
    expect(chinese.text(harbour, 'type')).toBe('视频 + 音频');
    expect(chinese.text(theme, 'type')).toBe('音频');
  });

  it('counts how long sound alone lasts at the rate of the first timeline', () => {
    const index = new MediaIndex({ ...english, timelines: [{ rate: { num: 50, den: 1 } }] });
    expect(index.text(theme, 'duration')).toBe('00:01:03:00');
    expect(index.text(harbour, 'duration')).toBe('00:00:10:00');
  });

  it('works out the words of a medium once, and again only for one that an operation changed', () => {
    const text = vi.fn((key: PoolText) => poolEn[key]);
    const index = new MediaIndex({ text, timelines: [] });
    const project: Project = { schema: 6, groups: [], next_id: 10, media: four, bins: [], timelines: [] };
    for (const each of project.media) index.text(each, 'all');
    for (const each of project.media) index.text(each, 'all');
    // The kind of each is said once: the second search reads what the first worked out.
    expect(text).toHaveBeenCalledTimes(4);
    const next = applyOp(project, { op: 'set_media', id: 'm3', name: 'Closing music' });
    expect(next.media[0]).toBe(project.media[0]);
    expect(next.media[2]).not.toBe(project.media[2]);
    for (const each of next.media) index.text(each, 'all');
    expect(text).toHaveBeenCalledTimes(5);
    expect(index.text(next.media[2], 'name')).toBe('closing music');
    // The medium as it was is told as it was.
    expect(index.text(theme, 'name')).toBe('theme');
  });

  it('works out what a medium is sorted by once', () => {
    const index = new MediaIndex(english);
    expect(index.key(harbour, 'name')).toBe('harbour');
    expect(index.key(harbour, 'duration')).toBe(10);
    expect(index.key(harbour, 'resolution')).toBe(3840 * 2160);
    expect(index.key(theme, 'resolution')).toBe(0);
    expect(index.key(phone, 'fps')).toBeCloseTo(59.94, 2);
  });
});

describe('a search of the media pool', () => {
  const index = new MediaIndex(english);

  it('asks nothing with nothing typed and every kind shown, and then gives the media as they are', () => {
    expect(asks(ask(''))).toBe(false);
    expect(found(index, four, ask(''))).toBe(four);
    expect(asks(ask('a'))).toBe(true);
    expect(asks(ask('', { kind: 'audio' }))).toBe(true);
  });

  it('finds media by a part of its name, whatever the case', () => {
    expect(idsOf(found(index, four, ask('HARB')))).toEqual(['m1']);
    expect(idsOf(found(index, four, ask('the')))).toEqual(['m3']);
  });

  it('finds media named in Chinese and in Japanese, typed in the narrow kana as well', () => {
    expect(idsOf(found(index, four, ask('采访')))).toEqual(['m2']);
    expect(idsOf(found(index, four, ask('インタビュー')))).toEqual(['m4']);
    expect(idsOf(found(index, four, ask('ｲﾝﾀﾋﾞｭｰ')))).toEqual(['m4']);
  });

  it('finds media by the name of its file, its reel, its codec, its size, its rate, how long it lasts and its kind', () => {
    expect(idsOf(found(index, four, ask('img_0412')))).toEqual(['m2']);
    expect(idsOf(found(index, four, ask('a001')))).toEqual(['m1']);
    expect(idsOf(found(index, four, ask('prores')))).toEqual(['m1']);
    expect(idsOf(found(index, four, ask('1080x1920')))).toEqual(['m2']);
    expect(idsOf(found(index, four, ask('3840×2160')))).toEqual(['m1']);
    expect(idsOf(found(index, four, ask('59.94')))).toEqual(['m2']);
    expect(idsOf(found(index, four, ask('00:01:03')))).toEqual(['m3']);
    expect(idsOf(found(index, four, ask('still')))).toEqual(['m4']);
  });

  it('wants every term, each anywhere', () => {
    expect(idsOf(found(index, four, ask('hevc 采访')))).toEqual(['m2']);
    expect(idsOf(found(index, four, ask('hevc harbour')))).toEqual([]);
    expect(idsOf(found(index, four, ask('pcm 2')))).toEqual(['m1', 'm3']);
  });

  it('looks in one column alone where it is set to', () => {
    // The reel is in the name of the file as well: a search of the names of the clips does not find it there.
    expect(idsOf(found(index, four, ask('a001', { field: 'name' })))).toEqual([]);
    expect(idsOf(found(index, four, ask('a001', { field: 'file' })))).toEqual(['m1']);
    expect(idsOf(found(index, four, ask('a001', { field: 'reel' })))).toEqual(['m1']);
    expect(idsOf(found(index, four, ask('png', { field: 'codec' })))).toEqual(['m4']);
  });

  it('shows one kind of media alone, with or without anything typed', () => {
    expect(idsOf(found(index, four, ask('', { kind: 'video' })))).toEqual(['m1', 'm2']);
    expect(idsOf(found(index, four, ask('', { kind: 'audio' })))).toEqual(['m3']);
    expect(idsOf(found(index, four, ask('', { kind: 'still' })))).toEqual(['m4']);
    expect(idsOf(found(index, four, ask('pcm', { kind: 'video' })))).toEqual(['m1']);
  });

  it('counts in a bin of twenty thousand what a plain look through its media counts', () => {
    const many = largeBin({ count: 20_000, seed: 7 });
    const interviews = many.filter(each => each.name.includes('インタビュー'));
    expect(interviews.length).toBeGreaterThan(100);
    expect(found(index, many, ask('インタビュー'))).toEqual(interviews);
    expect(found(index, many, ask('ｲﾝﾀﾋﾞｭｰ'))).toEqual(interviews);
    const sound = many.filter(each => !each.facts.video);
    expect(found(index, many, ask('', { kind: 'audio' }))).toEqual(sound);
    expect(found(index, many, ask('SND_', { field: 'name' }))).toEqual(sound);
    expect(found(index, many, ask('no such thing anywhere'))).toEqual([]);
  });
});

describe('sorting the media pool', () => {
  const index = new MediaIndex(english);
  const named = (id: string, name: string, seconds = 10): Media => ({ ...theme, id, name, facts: { ...theme.facts, duration: { ticks: seconds * 48000, scale: 48000 } } });

  it('leaves the media as they are where there is nothing to sort by', () => {
    expect(sortedBy(index, four, null)).toBe(four);
  });

  it('sorts by the names as they are read, and the other way round', () => {
    const media = [named('m1', 'clip 10'), named('m2', 'Clip 2'), named('m3', 'clip 1')];
    expect(idsOf(sortedBy(index, media, { by: 'name', descending: false }))).toEqual(['m3', 'm2', 'm1']);
    expect(idsOf(sortedBy(index, media, { by: 'name', descending: true }))).toEqual(['m1', 'm2', 'm3']);
    // The list that was given is not changed.
    expect(idsOf(media)).toEqual(['m1', 'm2', 'm3']);
  });

  it('sorts by numbers as numbers', () => {
    const media = [named('m1', 'a', 100), named('m2', 'b', 9), named('m3', 'c', 20)];
    expect(idsOf(sortedBy(index, media, { by: 'duration', descending: false }))).toEqual(['m2', 'm3', 'm1']);
    expect(idsOf(sortedBy(index, media, { by: 'duration', descending: true }))).toEqual(['m1', 'm3', 'm2']);
  });

  it('keeps media that are alike in the column in the order that they came in, either way', () => {
    const media = [named('m1', 'a', 5), named('m2', 'b', 5), named('m3', 'c', 1), named('m4', 'd', 5)];
    expect(idsOf(sortedBy(index, media, { by: 'duration', descending: false }))).toEqual(['m3', 'm1', 'm2', 'm4']);
    expect(idsOf(sortedBy(index, media, { by: 'duration', descending: true }))).toEqual(['m1', 'm2', 'm4', 'm3']);
  });

  it('puts media without the fact first, ascending', () => {
    expect(idsOf(sortedBy(index, four, { by: 'reel', descending: false }))).toEqual(['m2', 'm3', 'm4', 'm1']);
    expect(idsOf(sortedBy(index, four, { by: 'resolution', descending: false }))).toEqual(['m3', 'm2', 'm1', 'm4']);
  });

  it('sorts every column of a bin of twenty thousand into an order that holds from each medium to the next', () => {
    const many = largeBin({ count: 20_000, seed: 3 });
    for (const by of COLUMN_IDS) {
      const sorted = sortedBy(index, many, { by, descending: false });
      expect(sorted).toHaveLength(many.length);
      let ordered = true;
      for (let at = 1; at < sorted.length && ordered; at += 1) ordered = index.key(sorted[at - 1], by) <= index.key(sorted[at], by);
      expect(ordered, by).toBe(true);
    }
  });
});

describe('the media of a large bin, made of a seed', () => {
  it('are the same for the same count and seed, and others for another seed', () => {
    expect(largeBin({ count: 500, seed: 4 })).toEqual(largeBin({ count: 500, seed: 4 }));
    expect(largeBin({ count: 500, seed: 4 })).not.toEqual(largeBin({ count: 500, seed: 5 }));
  });

  it('are as many as asked for, each with an id of its own from the first on, in the bin that is named', () => {
    const media = largeBin({ count: 5000, bin: 'b1', first: 1001 });
    expect(media).toHaveLength(5000);
    expect(new Set(idsOf(media)).size).toBe(5000);
    expect([media[0].id, media[4999].id]).toEqual(['m1001', 'm6000']);
    expect(media.every(each => each.bin === 'b1')).toBe(true);
    expect(largeBin({ count: 3 }).map(each => each.bin)).toEqual([null, null, null]);
  });

  it('hold pictures that move, sound alone and stills, and names in Chinese and in Japanese', () => {
    const media = largeBin({ count: 5000 });
    const kinds = new Set(media.map(kindOf));
    expect(kinds).toEqual(new Set(['video', 'audio', 'still']));
    expect(media.some(each => each.name.startsWith('采访'))).toBe(true);
    expect(media.some(each => each.name.startsWith('インタビュー'))).toBe(true);
    expect(media.some(each => each.facts.reel !== undefined && each.facts.timecode !== undefined)).toBe(true);
  });
});

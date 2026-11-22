// @vitest-environment jsdom
/**
 * What a large project puts into the DOM, counted, not timed: the clips of the main timeline of
 * the benchmark project L (a film of 8000 clips, 216000 frames) at four zooms, from two views of
 * the zoom that a timeline opens at to the whole film in view; the rows of its tracks; the rows of
 * a media pool of 5000 media; and the rows of it that are drawn again when one medium is chosen
 * and when all are. A count does not change with how busy the machine is, so these run with the
 * ordinary tests. How long the same things take is timed apart, in large-project.perf.test.tsx.
 *
 * Each count is held below what the code of today gives (`TODAY`), so that it cannot grow unseen,
 * and each says which task of phase 6 is to lower it, and to what. When that task is done, the
 * number in `TODAY` is lowered to what the task then gives. Each test writes what it counted as a
 * line of JSON, for the baseline.
 */
import { cleanup } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { emptyGrade, type ClipTrack, type Track } from '../src/studio/engine';
import { COARSE } from '../src/studio/timeline/coarse';
import { duration, fitZoom } from '../src/studio/timeline/geometry';
import { poolStage, timelineStage, VIEW } from './large-project-stage';
import { clip } from './timeline-fixture';
import { bigPool, bigTimeline, L_MEDIA, L_TIMELINE, M_MEDIA, M_TIMELINE } from './timeline-perf-fixture';

/** The media whose rows were drawn, in order: a row works out the standing of its proxy each time it is drawn (as studio.perf.test.tsx counts them). */
const drawn = vi.hoisted(() => [] as string[]);
vi.mock('../src/studio/media/facts', async original => {
  const real = await original<typeof import('../src/studio/media/facts')>();
  return { ...real, proxyStanding: (...given: Parameters<typeof real.proxyStanding>) => { drawn.push(given[0].id); return real.proxyStanding(...given); } };
});

afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.restoreAllMocks(); drawn.length = 0; });

/**
 * What the code of today puts into the DOM, each number an upper bound of a count below. None of
 * them was measured when this was written: each was worked out by reading the code, and is to be
 * set to what the first run counts (the line of JSON of each test says it).
 */
const TODAY = {
  /**
   * Clips in the DOM at 4 px a frame: the window is two views, 479 frames (`scrollWindow`), and each track draws every clip
   * of it (`TrackRow.tsx:59`). A window of 479 frames meets at most 5 slots of a video track (144 frames or more each) and 3
   * of an audio track (258 or more): 8 × 5 + 24 × 3. About 50 are expected.
   * P6 (timeline: coarse drawing at low zoom, windowing of tracks); target ≤ `COARSE.budget` (240) clip elements at any zoom, which this zoom meets.
   */
  clipsAtUsualZoom: 112, // from reading, to be set by the first run
  /**
   * Clips in the DOM at 0.4 px a frame: the window is 4780 frames, three minutes and a third, a 45th of the film, and
   * holds a 45th of the clips of each track and one more: about 210 are expected (no more than 760 can be).
   * P6; target ≤ 240 clip elements at any zoom (`COARSE.budget`, chosen to hold this zoom whole), which this zoom meets.
   */
  clipsAtThreeMinutes: 240, // from reading (about 210), to be set by the first run
  /**
   * Clips in the DOM at 0.04 px a frame: the window is 47800 frames, 33 minutes, 22% of the film: about 1800 are expected
   * (22% of 8000 and one more of each of the 32 tracks).
   * P6 (timeline: coarse drawing at low zoom, windowing of tracks); target ≤ 240 clip elements at any zoom. The lanes of
   * picture have some 83 clips each in the window, more than `COARSE.enterCount`, and go coarse of themselves; of those of
   * sound, the budget keeps as elements no more than it allows.
   */
  clipsAtHalfAnHour: 240, // 597 at the first run (2026-11-21), with a budget of 600; now the budget, from reading
  /**
   * Clips in the DOM with the whole film in view (Shift+Z, 916 px for 216000 frames): the window is wider than the film,
   * so every clip of every track is drawn (`geometry.ts:68-72`, `TrackRow.tsx:59`): all 8000.
   * P6 (timeline: coarse drawing at low zoom, windowing of tracks); target ≤ 240 clip elements at any zoom.
   */
  clipsOfWholeFilm: 240, // 0 at the first run (2026-11-21): every lane is drawn coarsely
  /**
   * The nodes of a clip element at 4 px a frame, on average: a clip of picture is its block and its name (2); one of sound
   * is those, the box of its waveform with the tiles that the window covers (up to five, an svg and two paths each), and
   * the gain line with the fades (12), up to 30. All of it can be seen at that width; it is as many as before.
   */
  nodesPerClipAtUsualZoom: 30, // from reading, to be set by the first run
  /**
   * The nodes of a clip element with half an hour in the window, on average. The clips of sound there are 16 to 66 px
   * wide: under 20 a block and a waveform of one tile (5), to 64 with the name as well (6), 18 only from 64 px on (a few
   * of them). Before, every clip of sound mounted 18 here, and 597 elements were some 8800 nodes (2026-11-21).
   */
  nodesPerClipAtHalfAnHour: 8, // from reading (about 6.4), to be set by the first run
  /**
   * Track rows in the DOM: every track has one, whatever the view shows (`Timeline.tsx:557`): 8 of picture and 24 of sound.
   * P6 (timeline: coarse drawing at low zoom, windowing of tracks); target: the tracks that a view shows, and a few more.
   */
  trackRows: 32, // from reading, to be set by the first run
  /**
   * Rows of the media pool in the DOM, of a bin of 5000 media: one for each (`media/Clips.tsx:82`).
   * P5 (media pool: windowing, selection set, search); target: one or two screens of rows.
   */
  poolRows: 5000, // from reading, to be set by the first run
  /**
   * Rows of the pool drawn again when one medium is chosen: all of them, since what a row calls when it is clicked or
   * dragged is made again whenever the selection changes (`media/Clips.tsx:44-52`), and a row is given it.
   * P5 (media pool: windowing, selection set, search); target: the rows whose state changed, two, and never more than a screen or two.
   */
  rowsDrawnForOne: 5000, // from reading, to be set by the first run
  /**
   * Rows of the pool drawn again when all 5000 are chosen: all of them (and whether each is chosen is looked up in a list,
   * `media/Clips.tsx:42,82`: 5000 × 5000 comparisons at every draw, which the perf test times).
   * P5 (media pool: windowing, selection set, search); target: one or two screens of rows.
   */
  rowsDrawnForAll: 5000, // from reading, to be set by the first run
} as const;

/** Long enough for the DOM of the tests to draw 8000 clips, or 5000 rows, on a busy machine: the ordinary 5 s is not. */
const LONG = 180_000;
/** The frame in the middle of the film, where the playhead of these tests stands. */
const MIDDLE = L_TIMELINE.frames / 2;
const clipTrack = (track: Track): track is ClipTrack => track.kind !== 'subtitle';

describe('the large timelines and pools that the tests are given', () => {
  it('makes, of nothing said, the timeline of a thousand evenly laid clips that it always made', () => {
    const track = (kind: 'video' | 'audio', row: number) => ({
      id: `${kind[0]}${row}`, kind, name: `${kind === 'video' ? 'V' : 'A'}${row + 1}`, enabled: true, locked: false, transitions: [],
      clips: Array.from({ length: 100 }, (_, i) => clip(`${kind[0]}${row}_${i}`, i * 200, 180, { link: `l${row % 4}_${i}` })),
    });
    expect(bigTimeline()).toEqual({
      id: 't1', name: 'Main', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000,
      tracks: [...Array.from({ length: 6 }, (_, row) => track('video', row)), ...Array.from({ length: 4 }, (_, row) => track('audio', row))],
      grade: emptyGrade(),
    });
  });

  it('makes a film of 3000 clips of picture on 8 tracks and 5000 of sound on 24, in order and apart, 216000 frames long with 300 transitions, the same each time', () => {
    const film = bigTimeline(L_TIMELINE);
    const tracks = film.tracks.filter(clipTrack);
    const clips = (kind: 'video' | 'audio') => tracks.filter(track => track.kind === kind).map(track => track.clips.length);
    expect(clips('video')).toEqual(Array.from({ length: 8 }, () => 375));
    expect(clips('audio')).toEqual([...Array.from({ length: 8 }, () => 209), ...Array.from({ length: 16 }, () => 208)]);
    expect(duration(film)).toBe(216000);
    // No clip is empty, and none begins before the one before it has ended; some touch, and some have a gap between them.
    const across = tracks.flatMap(track => track.clips.slice(1).map((each, at) => each.start - (track.clips[at].start + track.clips[at].length)));
    expect(tracks.flatMap(track => track.clips).filter(each => each.length < 1 || each.start < 0)).toEqual([]);
    expect(across.filter(gap => gap < 0)).toEqual([]);
    expect(across.filter(gap => gap === 0).length).toBeGreaterThan(4000);
    expect(across.filter(gap => gap > 0).length).toBeGreaterThan(1000);
    // The lengths differ: the slots that the bounds of `TODAY` are worked out of are as long as it says, and many lengths are found.
    const slots = (kind: 'video' | 'audio') => tracks.filter(track => track.kind === kind).flatMap(track => track.clips.map((each, at) => each.start + each.length - (at === 0 ? 0 : track.clips[at - 1].start + track.clips[at - 1].length)));
    expect(Math.min(...slots('video'))).toBeGreaterThanOrEqual(144);
    expect(Math.min(...slots('audio'))).toBeGreaterThanOrEqual(258);
    expect(new Set(tracks.flatMap(track => track.clips.map(each => each.length))).size).toBeGreaterThan(500);
    // Each transition lies on a cut between two clips of its track that touch, and is shorter than either.
    const transitions = tracks.flatMap(track => track.transitions.map(each => {
      const right = track.clips.findIndex(one => one.id === each.right);
      const left = track.clips[right - 1];
      return right > 0 && left.id === each.left && left.start + left.length === track.clips[right].start && each.length < Math.min(left.length, track.clips[right].length);
    }));
    expect(transitions).toHaveLength(300);
    expect(transitions.filter(sound => !sound)).toEqual([]);
    expect(bigTimeline(L_TIMELINE)).toEqual(film);
  }, LONG);

  it('makes the timeline of the middle project of 2000 clips on 12 tracks, 30 minutes long', () => {
    const middle = bigTimeline(M_TIMELINE);
    const tracks = middle.tracks.filter(clipTrack);
    expect(tracks).toHaveLength(12);
    expect(tracks.reduce((sum, track) => sum + track.clips.length, 0)).toBe(2000);
    expect(tracks.reduce((sum, track) => sum + track.transitions.length, 0)).toBe(80);
    expect(duration(middle)).toBe(43200);
  });

  it('makes a pool of as many media as it is asked for, each with an id and a name of its own, a fifth of them in bins', () => {
    const project = bigPool(L_MEDIA);
    expect(project.media).toHaveLength(5000);
    expect(new Set(project.media.map(each => each.id)).size).toBe(5000);
    expect(new Set(project.media.map(each => each.name)).size).toBe(5000);
    expect(project.media.filter(each => each.bin === null)).toHaveLength(4000);
    const bins = new Set(project.bins.map(each => each.id));
    expect(project.media.filter(each => each.bin !== null && !bins.has(each.bin))).toEqual([]);
    expect(project.bins.filter(each => each.parent !== null && !bins.has(each.parent))).toEqual([]);
    expect(bigPool(L_MEDIA)).toEqual(project);
    // Said to keep none in bins, all of them are in the master bin, which the pool shows as it opens.
    expect(bigPool(M_MEDIA, { binned: 0 }).media.filter(each => each.bin === null)).toHaveLength(1000);
  }, LONG);
});

describe('the timeline of a film of 8000 clips', () => {
  it('holds in the DOM no more clips than were counted of it at each zoom, from two views at its usual zoom to the whole film in view', async () => {
    const film = bigTimeline(L_TIMELINE);
    const stage = await timelineStage(film, MIDDLE);
    const seen = (zoom: string) => ({ zoom, scale: stage.scale(), clips: stage.clips(), coarse: stage.coarse(), held: stage.held(), tracks: stage.rows(), clipNodes: stage.clipNodes() });
    const said = (level: ReturnType<typeof seen>) => `${level.clips} clips in the DOM and ${level.coarse} lanes drawn coarsely at ${level.zoom} (${level.scale} px a frame), where the window holds ${level.held} clips of the film`;
    // The playhead, in the middle of the film, is brought to the middle of the view: a zoom keeps it there, so that the window is in the film on both sides.
    stage.scrollTo(MIDDLE * 4 - VIEW / 2);
    const usual = seen('the usual zoom');
    stage.zoomBy(0.1);
    const minutes = seen('three minutes in the window');
    stage.zoomBy(0.1);
    const halfHour = seen('half an hour in the window');
    stage.fit();
    const whole = seen('the whole film in view');
    console.log(JSON.stringify({ name: 'L timeline: clips in the DOM', levels: [usual, minutes, halfHour, whole], nodes: stage.nodes() }));
    // The zooms are those meant, and something was drawn at each, as elements or as a lane drawn coarsely: a count of nothing would be below any bound.
    expect(usual.scale).toBe(4);
    expect(minutes.scale).toBeCloseTo(0.4, 6);
    expect(halfHour.scale).toBeCloseTo(0.04, 6);
    expect(whole.scale).toBeCloseTo(fitZoom(L_TIMELINE.frames, VIEW), 9);
    for (const level of [usual, minutes, halfHour, whole]) expect(level.clips + level.coarse, said(level)).toBeGreaterThan(0);
    // The whole film in view has clips too narrow to be elements: its lanes are drawn coarsely.
    expect(whole.coarse, said(whole)).toBeGreaterThan(0);
    expect(usual.clips, said(usual)).toBeLessThanOrEqual(TODAY.clipsAtUsualZoom);
    expect(minutes.clips, said(minutes)).toBeLessThanOrEqual(TODAY.clipsAtThreeMinutes);
    expect(halfHour.clips, said(halfHour)).toBeLessThanOrEqual(TODAY.clipsAtHalfAnHour);
    expect(whole.clips, said(whole)).toBeLessThanOrEqual(TODAY.clipsOfWholeFilm);
    // No zoom holds more clip elements than the lanes may have between them.
    for (const level of [usual, minutes, halfHour, whole]) expect(level.clips, said(level)).toBeLessThanOrEqual(COARSE.budget);
  }, LONG);

  it('holds the nodes of a clip element under what was counted of it, at its usual zoom and with half an hour in the window', async () => {
    const stage = await timelineStage(bigTimeline(L_TIMELINE), MIDDLE);
    stage.scrollTo(MIDDLE * 4 - VIEW / 2);
    const usual = { clips: stage.clips(), nodes: stage.clipNodes() };
    stage.zoomBy(0.1);
    stage.zoomBy(0.1);
    expect(stage.scale()).toBeCloseTo(0.04, 6);
    const halfHour = { clips: stage.clips(), nodes: stage.clipNodes() };
    console.log(JSON.stringify({ name: 'L timeline: nodes of the clip elements', usual, halfHour }));
    // Some clips are elements at both zooms: else there would be nothing to count.
    expect(usual.clips).toBeGreaterThan(0);
    expect(halfHour.clips).toBeGreaterThan(0);
    expect(usual.nodes / usual.clips, `${usual.nodes} nodes in ${usual.clips} clips at 4 px a frame`).toBeLessThanOrEqual(TODAY.nodesPerClipAtUsualZoom);
    expect(halfHour.nodes / halfHour.clips, `${halfHour.nodes} nodes in ${halfHour.clips} clips with half an hour in the window`).toBeLessThanOrEqual(TODAY.nodesPerClipAtHalfAnHour);
  }, LONG);

  it('holds in the DOM no more track rows than were counted of it', async () => {
    const stage = await timelineStage(bigTimeline(L_TIMELINE), MIDDLE);
    const rows = stage.rows();
    console.log(JSON.stringify({ name: 'L timeline: track rows in the DOM', tracks: L_TIMELINE.videoTracks + L_TIMELINE.audioTracks, rows }));
    expect(rows).toBeGreaterThan(0);
    expect(rows, `${rows} track rows in the DOM of a timeline of ${L_TIMELINE.videoTracks + L_TIMELINE.audioTracks} tracks`).toBeLessThanOrEqual(TODAY.trackRows);
  }, LONG);
});

describe('the media pool of 5000 media', () => {
  it('holds in the DOM no more rows than were counted of a bin of them all', () => {
    // All of them loose, in the master bin: the bin of 5000 media that the pool opens on.
    const project = bigPool(L_MEDIA, { binned: 0 });
    const pool = poolStage(project);
    const rows = pool.rows();
    console.log(JSON.stringify({ name: 'L pool: rows in the DOM', media: project.media.length, rows }));
    expect(rows).toBeGreaterThan(0);
    expect(rows, `${rows} rows in the DOM of a bin of ${project.media.length} media`).toBeLessThanOrEqual(TODAY.poolRows);
  }, LONG);

  it('draws again no more rows than were counted of it when one medium is chosen, and when all are', () => {
    const project = bigPool(L_MEDIA, { binned: 0 });
    const pool = poolStage(project);
    // A still, which has no sound: chosen, the pool shows what it holds and no pane of its channels.
    const still = project.media.find(each => !each.facts.audio)!;
    drawn.length = 0;
    pool.choose(still.id);
    const one = { rows: new Set(drawn).size, chosen: pool.chosen() };
    drawn.length = 0;
    pool.chooseAll(still.id);
    const all = { rows: new Set(drawn).size, chosen: pool.chosen() };
    console.log(JSON.stringify({ name: 'L pool: rows drawn again', media: project.media.length, one, all }));
    // The one was chosen, and then more than it: else nothing was counted.
    expect(one.chosen).toBe(1);
    expect(all.chosen).toBeGreaterThan(1);
    expect(one.rows).toBeGreaterThan(0);
    expect(all.rows).toBeGreaterThan(0);
    expect(one.rows, `${one.rows} rows drawn again when one of ${project.media.length} media is chosen`).toBeLessThanOrEqual(TODAY.rowsDrawnForOne);
    expect(all.rows, `${all.rows} rows drawn again when all ${project.media.length} media are chosen`).toBeLessThanOrEqual(TODAY.rowsDrawnForAll);
  }, LONG);
});

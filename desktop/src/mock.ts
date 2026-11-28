import type { EngineBridge, ThemeEntry, ThemesBridge } from './bridge';
import { createReplayService } from './replay.shared.js';
import { cannedPreview } from './studio/deliver/vivid/canned';
import { colorsOf, isThemeId } from './themes';
import type { RpcMessage } from './protocol';
import type { EngineAnswer, EngineEvent, Media, Project, ProxyEvent, SourceTransportState as TransportState, ViewerPhoto } from './studio/engine';
import { mockDeliver } from './studio/deliver/mockDeliver';
import type { Transport } from './transport';
import { applyOp, newLook, newPhoto, type MediaMetadata, type Op, type Photo, type PhotoAlbum, type PhotoPreset } from './studio/engine';
import { carriesClips, EXPORT_FORMATS, type TimelineChosen, type TimelineExported, type TimelineImported } from './studio/exchange/exchange';
import { largeBin } from './studio/media/largeBin';

export function createMockTransport(options: { cwd?: string; delayMs?: number } = {}): Transport {
  const listeners = new Set<(message: RpcMessage) => void>();
  const closeListeners = new Set<(reason: string) => void>();
  let closed = false;
  const service = createReplayService((message: RpcMessage) => {
    queueMicrotask(() => { if (!closed) for (const listener of listeners) listener(message); });
  }, options);
  return {
    send(message) {
      if (closed) throw new Error('The replay service is closed.');
      void service.receive(message);
    },
    subscribe(listener) { listeners.add(listener); return () => listeners.delete(listener); },
    onClose(listener) { closeListeners.add(listener); return () => closeListeners.delete(listener); },
    close() {
      if (closed) return;
      service.close(); closed = true;
      for (const listener of closeListeners) listener('The replay service is closed.');
      listeners.clear(); closeListeners.clear();
    },
  };
}

const digest = (seed: string) => seed.repeat(64).slice(0, 64);
/** The room of the derived cache of AI that an engine says it keeps: 64 GiB (spec of the video AI round, §6.2). */
const VIDEO_AI_ROOM = 64 * 2 ** 30;
const identity = (seed: string, size: number) => ({ size, modified_us: 1_790_000_000_000_000, digest: digest(seed) });

/** The media of the replay: a camera's film, an interview, a phone's film held upright, music, and three stills for the Photo page. */
const replayMedia: Media[] = [
  {
    id: 'm1', name: 'harbour-4k.mp4', bin: null, mark_in: null, mark_out: null, path: 'C:\\media\\harbour-4k.mp4', identity: identity('a', 418_000_000),
    facts: {
      duration: { ticks: 375 * 1001, scale: 30000 },
      video: { width: 3840, height: 2160, rate: { num: 30000, den: 1001 }, codec: 'hevc', bits: 10, rotation: 0 },
      audio: { rate: 48000, channels: 2, codec: 'aac' },
    },
  },
  {
    id: 'm2', name: 'interview.mov', bin: null, mark_in: null, mark_out: null, path: 'C:\\media\\interview.mov', identity: identity('b', 2_100_000_000),
    facts: {
      duration: { ticks: 95 * 25 * 512, scale: 12800 },
      video: { width: 1920, height: 1080, rate: { num: 25, den: 1 }, codec: 'prores', bits: 10, rotation: 0 },
      audio: { rate: 48000, channels: 2, codec: 'pcm_s24le' },
    },
  },
  {
    id: 'm3', name: 'IMG_0412.MOV', bin: null, mark_in: null, mark_out: null, path: 'C:\\media\\phone\\IMG_0412.MOV', identity: identity('c', 96_000_000),
    facts: {
      duration: { ticks: 8 * 60000, scale: 60000 },
      video: { width: 1920, height: 1080, rate: { num: 60000, den: 1001 }, codec: 'hevc', bits: 8, rotation: 90 },
      audio: { rate: 44100, channels: 2, codec: 'aac' },
    },
  },
  {
    id: 'm4', name: 'theme.wav', bin: null, mark_in: null, mark_out: null, path: 'C:\\media\\theme.wav', identity: identity('d', 11_000_000),
    facts: { duration: { ticks: 63 * 48000, scale: 48000 }, video: null, audio: { rate: 48000, channels: 2, codec: 'pcm_s16le' } },
  },
  still('m5', 'IMG_2041.JPG', 'C:\\photos\\IMG_2041.JPG', 'e', 7_400_000, { width: 6000, height: 4000, codec: 'mjpeg', bits: 8 }),
  still('m6', 'DSC_0718.png', 'C:\\photos\\DSC_0718.png', 'f', 31_000_000, { width: 4000, height: 6000, codec: 'png', bits: 16 }),
  still('m7', 'harbour-pano.tif', 'C:\\photos\\harbour-pano.tif', 'a', 96_000_000, { width: 12000, height: 3000, codec: 'tiff', bits: 16 }),
];

/** A still of the replay: a picture that holds its frame, as the engine reads a photo. */
function still(id: string, name: string, path: string, seed: string, size: number, picture: { width: number; height: number; codec: string; bits: number }): Media {
  return {
    id, name, bin: null, mark_in: null, mark_out: null, path, identity: identity(seed, size),
    facts: { duration: { ticks: 1, scale: 25 }, video: { still: true, rate: { num: 25, den: 1 }, rotation: 0, ...picture }, audio: null },
  };
}

/**
 * The photos of the replay, of its three stills, and their albums: a trip, the harbour inside it, and a portfolio. The first has
 * keywords and a title, and a second version that starts from another still, as an edit of Apple Photos does; the second a time
 * set by hand, which wins over what its file says.
 */
const replayPhotos: Photo[] = [
  {
    ...newPhoto('m5'), id: 'p9', rating: 3, flag: 'pick', label: 'orange', keywords: ['Kyoto', 'Morning'], title: 'Kiyomizu-dera',
    versions: [newLook('Version 1'), { ...newLook('Edited'), media: 'm6' }],
  },
  { ...newPhoto('m6'), id: 'p10', rating: 5, time: { utc: 1_790_000_000, offset: 540 } },
  { ...newPhoto('m7'), id: 'p11', flag: 'reject', label: 'teal' },
];

/** What the EXIF of the files of the stills of the replay says (`media.metadata`): the PNG has none. */
/** The presets that the replay lists: the first of each group of the studio's, with the sliders of their looks alone. */
const replayPresets: PhotoPreset[] = [
  { id: 'builtin:portrait_soft', name: 'Soft Light', builtin: true, category: 'portrait', look: { basic: { exposure: 0.15, texture: -25 } } },
  { id: 'builtin:landscape_vivid', name: 'Vivid', builtin: true, category: 'landscape', look: { basic: { vibrance: 30, clarity: 15 } } },
  { id: 'builtin:film_warm', name: 'Warm Film', builtin: true, category: 'film', look: { basic: { temperature: 10, contrast: -10 } } },
  { id: 'builtin:japanese_airy', name: 'Airy', builtin: true, category: 'japanese', look: { basic: { exposure: 0.4, contrast: -20 } } },
  { id: 'builtin:bw_classic', name: 'Classic B&W', builtin: true, category: 'bw', look: { basic: { saturation: -100, contrast: 15 } } },
  { id: 'builtin:vintage_sepia', name: 'Sepia', builtin: true, category: 'vintage', look: { basic: { saturation: -100, contrast: 5 } } },
];

const replayMetadata: Readonly<Record<string, Omit<MediaMetadata, 'id'>>> = {
  m5: {
    exif: true, orientation: 1, taken: { date: '2026-10-03T07:41:12.5', offset: 540, utc: 1_790_980_872 },
    make: 'FUJIFILM', model: 'X-T5', lens: 'XF16-55mmF2.8 R LM WR', iso: 160, exposure: [1, 500], aperture: 5.6, focal_length: 23,
    gps: { latitude: 34.99485, longitude: 135.78504, altitude: 64 },
  },
  m6: {
    exif: false, orientation: null, taken: null, make: null, model: null, lens: null, iso: null, exposure: null, aperture: null,
    focal_length: null, gps: null,
  },
  m7: {
    exif: true, orientation: 1, taken: { date: '2026-09-12T18:02:40', offset: null, utc: null }, make: 'Canon', model: 'Canon EOS R6',
    lens: null, iso: 800, exposure: [1, 60], aperture: 4, focal_length: 24, gps: null,
  },
};
const replayAlbums: PhotoAlbum[] = [
  { id: 'l12', name: 'Trip', photos: ['p9', 'p10'] },
  { id: 'l13', name: 'Harbour', parent: 'l12', photos: ['p11'] },
  { id: 'l14', name: 'Portfolio', photos: ['p10'] },
];

/**
 * What the replay answers of an import of a timeline, for the sheet of the import to show: an EDL of three events whose third
 * names a reel that the project has no file of. It reads no file, and adds no timeline.
 */
const replayImported = (revision: number, applied: boolean): TimelineImported => ({
  revision, timeline: null,
  notes: [
    { kind: 'transition', place: { track: 'V1', item: 'x1' }, reason: 'an EDL says of a wipe only its number, 001: it is put as a dissolve of the same length' },
    { kind: 'reel', place: { media: 'A001C003' }, reason: 'the EDL names a reel and no file: the media is found by its reel and the timecode of what is shown of it' },
    { kind: 'offline', place: { media: 'A001C003' }, reason: 'no media of the project has the reel A001C003, and the EDL names no file of it' },
  ],
  beside: {
    offline: [{ id: 'A001C003', name: 'A001C003', path: null, reel: 'A001C003' }],
    left_out: [{ track: 'V1', at: 96, length: 48, clip: 'c3', name: 'A001C003' }],
  },
  cdls: [
    { clip: 'c16', cdl: { slope: [1.1, 1, 0.92], offset: [0.01, 0, -0.01], power: [1, 1, 1], saturation: 0.9 }, applied },
    { clip: 'c17', cdl: { slope: [1, 1, 1], offset: [0, 0, 0], power: [1, 1, 1], saturation: 1 }, applied },
  ],
  cdl_references: [],
});

/**
 * What the replay answers of an export of a timeline, for its dialog to show: it writes no file. A list of markers lacks
 * nothing; a timeline is told with what an EDL does not carry, and what no format exchanges.
 */
function replayExported(asked: { timeline: string; format: string; name?: string; luts?: boolean }): TimelineExported {
  const format = EXPORT_FORMATS.find(each => each.id === asked.format) ?? EXPORT_FORMATS[0];
  const path = `C:\\exports\\${asked.name || 'Timeline'}.${format.ending}`;
  if (!carriesClips(format.id)) return { path, notes: [], beyond: [] };
  return {
    path,
    notes: format.id === 'otio' ? [] : [
      { kind: 'transform', place: { track: 'V1', item: 'c1' }, reason: 'where its picture is put has no place in this file' },
      { kind: 'track_sound', place: { track: 'A1' }, reason: 'the level and the pan of the track have no place in this file' },
      { kind: 'marker', place: { timeline: true }, reason: 'the markers of the timeline are written as an EDL of their own' },
    ],
    beyond: [
      { kind: 'grade', place: { track: 'V1', item: 'c1' }, reason: 'its grade is kept by the project alone: a CDL says the Primaries of its first corrector, and a LUT the whole of it' },
      { kind: 'mixer', place: { timeline: true }, reason: 'the buses and the sends of the mixer are kept by the project alone' },
    ],
    ...(asked.luts === true ? { luts: [{ track: 'V1', clip: 'c1', path: `C:\\exports\\luts\\${asked.name || 'Timeline'}.c1.cube` }] } : {}),
  };
}

/**
 * An operation as the engine does it: a photo, an album or a marker added without an id is given the next one (`p`, `l`
 * or `r` and a number).
 */
function named(op: Op, next: () => number): Op {
  if (op.op === 'add_photos') {
    return { ...op, photos: op.photos.map(placed => (placed.photo.id === '' ? { ...placed, photo: { ...placed.photo, id: `p${next()}` } } : placed)) };
  }
  if (op.op === 'add_album' && op.album.id === '') return { ...op, album: { ...op.album, id: `l${next()}` } };
  if (op.op === 'add_marker' && op.marker.id === '') return { ...op, marker: { ...op.marker, id: `r${next()}` } };
  if (op.op === 'set_markers') return { ...op, markers: op.markers.map(marker => (marker.id === '' ? { ...marker, id: `r${next()}` } : marker)) };
  return op;
}

/**
 * An engine of the studio for the replay in a browser, which has no shell and no engine: a
 * project of a few media, photos and albums, a transport that says where it is and plays nothing,
 * and proxies that are being made or failed. Transactions are applied as the page's copy applies
 * them, and undone and redone, so that the Photo page can be used. The view is nobody's: nothing
 * is drawn. A timeline is exchanged with no file: the dialogs open, and are answered what an engine
 * could answer, so that what they show of it can be seen.
 */
export function createMockEngine(): EngineBridge {
  const listeners = new Set<(event: EngineEvent) => void>();
  // The pool of a large project, to be seen in a browser: `?pool=5000` in the address gives the replay a bin of that many media
  // beside its own (`largeBin`), numbered from 1001 on, after everything that the replay has.
  const asked = typeof location === 'undefined' ? 0 : Math.floor(Number(new URLSearchParams(location.search).get('pool')));
  const many = asked > 0 ? Math.min(asked, 50_000) : 0;
  const large = many === 0 ? null : { bin: { id: 'b1000', name: `Shoot (${many})`, parent: null }, media: largeBin({ count: many, bin: 'b1000', first: 1001 }) };
  let project: Project = {
    schema: 6, bins: large === null ? [] : [large.bin], next_id: large === null ? 15 : 1001 + many, media: large === null ? replayMedia : [...replayMedia, ...large.media],
    timelines: [], groups: [], photos: replayPhotos, albums: replayAlbums,
  };
  let revision = 0;
  // The projects before each transaction, and those undone: the replay takes a step back by the project as it was.
  const past: Project[] = [];
  const future: Project[] = [];
  const session = 1;
  const lastOf = (media: Media) => {
    const rate = media.facts.video?.rate ?? { num: 25, den: 1 };
    const { ticks, scale } = media.facts.duration;
    return Math.max(0, Math.round((ticks / scale) * (rate.num / rate.den)) - 1);
  };
  let state: TransportState = {
    monitor: 'source', media: 'm1', frame: 37, playing: false, speed: 1, exact: true, shown: 37, last: lastOf(replayMedia[0]),
    sound: 'off', source: 'original', proxies: true,
  };
  const tell = (event: EngineEvent) => queueMicrotask(() => { for (const listener of [...listeners]) listener(event); });
  const notify = (method: string, params: unknown) => tell({ kind: 'notification', session, method, params });
  const proxy = (told: ProxyEvent) => notify('media.proxy', told);
  const loaded = () => project.media.find(media => media.id === state.media) ?? null;
  const change = (next: Partial<TransportState>) => {
    state = { ...state, ...next };
    const media = loaded();
    const heard = media?.facts.audio ? (state.playing && state.speed === 1 ? 'on' : 'off') : 'none';
    state = { ...state, sound: heard, shown: media?.facts.video ? state.frame : null };
    notify('transport.state', state);
  };
  const ok = (result: unknown): EngineAnswer => ({ ok: true, result });
  const clamp = (frame: number) => Math.max(0, Math.min(state.last ?? 0, Math.round(frame)));
  // The replay draws nothing: the timeline monitor shows no photo, and none has a thumbnail. One that the project has is not drawn,
  // as a headless engine draws none (the Photo page then shows the still of its file, or its icon where the replay has none).
  const shownPhoto: ViewerPhoto = { monitor: 'timeline', photo: null };
  // The render queue and the render presets of the Deliver page: jobs that go on by a timer, and write nothing (`mockDeliver`).
  const deliver = mockDeliver(notify, () => ({ project, revision }));
  const noPhoto = (photo: string) => ((project.photos ?? []).some(each => each.id === photo)
    ? { code: -32601, message: 'the replay draws no photo', data: null }
    : { code: -32602, message: `there is no photo ${photo} in the project`, data: { reason: 'missing', photo } });

  return {
    async open(cwd) {
      const opened = { session, project: `${cwd}\\.columbina\\studio`, owned: true, pid: 4242, revision };
      tell({ kind: 'opened', ...opened });
      proxy({ media: 'm1', state: 'running', progress: 0.4 });
      proxy({ media: 'm3', state: 'failed', message: 'ffmpeg wrote no frame for 60 s' });
      return opened;
    },
    async call(method, params = {}) {
      switch (method) {
        case 'project.get':
          return ok({ revision, next_id: project.next_id, project });
        case 'transaction.apply': {
          // The operations as the copy applies them (`applyOp`), what is added without an id given one, as the engine gives it.
          let changed = project;
          let nextId = project.next_id;
          const done: Op[] = [];
          try {
            for (const asked of Array.isArray(params.ops) ? params.ops as Op[] : []) {
              const op = named(asked, () => nextId++);
              changed = applyOp({ ...changed, next_id: nextId }, op);
              done.push(op);
            }
          } catch (failure) {
            const message = failure instanceof Error ? failure.message : String(failure);
            return { ok: false, error: { code: -32001, message, data: { reason: 'invalid_op' } } };
          }
          if (done.length === 0) return { ok: false, error: { code: -32001, message: 'the transaction changes nothing', data: { reason: 'empty' } } };
          past.push(project);
          future.length = 0;
          project = { ...changed, next_id: nextId };
          revision += 1;
          notify('project.changed', { revision, by: 'desktop', made_by: 'desktop', next_id: project.next_id, done });
          return ok({ revision, done, next_id: project.next_id, names: {}, clamped: [] });
        }
        case 'history.undo':
        case 'history.redo': {
          const [from, to] = method === 'history.undo' ? [past, future] : [future, past];
          const back = from.pop();
          if (back === undefined) return ok({ revision, done: null });
          to.push(project);
          // Ids are never given twice, so the next one stays as far on as it went.
          project = { ...back, next_id: Math.max(back.next_id, project.next_id) };
          revision += 1;
          // The replay keeps no inverses: it tells of a change that the copy cannot apply to its own, and the copy fetches the
          // project again, as it does whenever it falls behind.
          notify('project.changed', { revision, base: -1, by: 'desktop', made_by: 'desktop', next_id: project.next_id, done: [] });
          return ok({ revision, done: [], next_id: project.next_id });
        }
        case 'media.metadata': {
          const id = String(params.id);
          const media = replayMedia.find(each => each.id === id);
          if (!media) return { ok: false, error: { code: -32602, message: `there is no media ${id} in the project`, data: { reason: 'missing', media: id } } };
          const said = replayMetadata[id];
          if (media.facts.video?.still !== true || said === undefined) {
            return { ok: false, error: { code: -32602, message: `media ${id} is not a still`, data: { reason: 'not_still', media: id } } };
          }
          return ok({ id, ...said });
        }
        // The preview of HDR Vivid: canned statistics and curves, so that its panel draws where there is no engine.
        case 'render.hdr.preview':
          return ok(cannedPreview(params));
        // The Sync Bin of the Cut page: the replay's media have no source timecode, so no clip has any to follow.
        case 'timeline.sync_bin':
          return ok({ revision, reference: null, why: 'no_timecode', of: null, total: 0, media: [] });
        case 'transport.state':
          return ok(state);
        case 'transport.load': {
          const media = project.media.find(each => each.id === params.media);
          if (!media) return { ok: false, error: { code: -32602, message: 'there is no such media', data: { reason: 'missing' } } };
          change({ media: media.id, frame: 0, playing: false, speed: 1, exact: true, last: lastOf(media), source: 'original' });
          return ok(state);
        }
        case 'transport.play':
          change({ playing: true, speed: typeof params.speed === 'number' ? params.speed : 1 });
          return ok({});
        case 'transport.pause':
          change({ playing: false });
          return ok({});
        case 'transport.seek':
          change({ frame: clamp(Number(params.frame)), exact: params.scrubbing !== true, playing: params.scrubbing === true ? false : state.playing });
          return ok({});
        case 'transport.step':
          change({ frame: clamp((state.frame ?? 0) + Number(params.frames)), playing: false, exact: true });
          return ok({});
        case 'transport.proxies':
          change({ proxies: params.on === true });
          return ok({});
        case 'media.make_proxy':
          proxy({ media: String(params.media), state: 'queued' });
          return ok({});
        case 'viewer.photo': {
          // How a photo is to be shown is checked as the engine checks it, before the replay says that it draws none.
          const how = params.uncropped === true || (params.compare !== undefined && params.compare !== null);
          const named = typeof params.photo === 'string';
          if (how && !named) return { ok: false, error: { code: -32602, message: 'a photo is shown uncropped or compared where one is named', data: { reason: 'photo' } } };
          if (params.uncropped === true && params.compare !== undefined && params.compare !== null) {
            return { ok: false, error: { code: -32602, message: 'a photo is shown uncropped or compared, not both', data: { reason: 'compare' } } };
          }
          if (!named) return ok(shownPhoto);
          return { ok: false, error: noPhoto(String(params.photo)) };
        }
        case 'photo.thumbnail': {
          const photos = Array.isArray(params.photos) ? params.photos.map(String) : [];
          return ok({ thumbnails: photos.map(photo => ({ photo, error: noPhoto(photo) })) });
        }
        // The replay has no Lensfun database and reads no file: a photo of the project is told of with nothing found and nothing said.
        case 'photo.lens': {
          const photo = String(params.photo);
          if (!(project.photos ?? []).some(each => each.id === photo)) return { ok: false, error: noPhoto(photo) };
          return ok({
            photo, database: false, camera: null, lens: null, focal_length: null, aperture: null, distance: null,
            missing: ['camera', 'lens', 'focal_length', 'aperture', 'distance'], found: null, embedded: null, profiles: [],
          });
        }
        // The presets of the Photo page: the replay lists one of each group of the studio's and keeps none of the user's; it draws
        // none on a photo, and applies none, as it applies no edit.
        case 'photo_presets.list':
          return ok({ presets: replayPresets });
        case 'photo.preset_thumbnails': {
          const presets = Array.isArray(params.presets) ? params.presets.map(String) : [];
          return ok({ thumbnails: presets.map(preset => ({ preset, error: noPhoto(String(params.photo)) })) });
        }
        // The tools, selections, layers, jobs and analyses of photos and the AI models: the replay draws no photo, keeps no pixels and
        // runs no model, so it answers as an engine without them does: no tool is bound, and the rest is refused (reason `mock`).
        case 'photo.tool':
          return ok({ binding: null, kind: null });
        case 'photo.tool.set': case 'photo.tool.action': case 'photo.select': case 'photo.selection.copy': case 'photo.empty':
        case 'photo.job': case 'photo.job.cancel': case 'photo.analysis': case 'photo.layer_thumbnails':
        case 'ai.models': case 'ai.configure': case 'ai.remove': case 'ai.verify':
          return { ok: false, error: { code: -32601, message: `the replay has no ${method}`, data: { reason: 'mock' } } };
        // The AI features of video (spec of the video AI round, §17.1): the replay runs no model and keeps no cache of AI, so no job
        // waits or runs, the cache of AI holds nothing in its room of 64 GiB, and everything else is refused (reason `mock`).
        case 'video.jobs':
          return ok({ jobs: [] });
        case 'video.cache':
          return ok({ bytes: 0, room: VIDEO_AI_ROOM, kinds: [] });
        case 'video.job': case 'video.job.cancel': case 'video.cache.clear': case 'video.series': case 'media.transcript': case 'transcript.edit':
        case 'transcript.export': case 'transcript.import': case 'timeline.transcript': case 'timeline.text_edit': case 'subtitles.import':
        case 'subtitles.export': case 'scene.probabilities': case 'scene.add_to_pool': case 'people.list': case 'people.face': case 'people.assign':
        case 'people.reset': case 'smart_bins.members': case 'media.beats': case 'video.nr_analyze': case 'face.detect':
        case 'sound.dialogue_profile': case 'sound.match_dialogue':
          return { ok: false, error: { code: -32601, message: `the replay has no ${method}`, data: { reason: 'mock' } } };
        // The render queue and the render presets are the replay's own (`studio/deliver/mockDeliver.ts`): it lists one preset of each
        // group of the studio's and those that the user saves, applies them, and works out the name of a job, for the Deliver page and
        // for the row of presets of Quick Export alike.
        default:
          return deliver.call(method, params) ?? { ok: false, error: { code: -32601, message: `the replay has no ${method}`, data: null } };
      }
    },
    ...deliver.bridge,
    async importFiles() { return ok(null) as EngineAnswer<null>; },
    // The text files of the AI tools: a browser has no dialog of the system, so none is chosen.
    async chooseTextFile() { return ok(null) as EngineAnswer<null>; },
    async saveTextFile() { return ok(null) as EngineAnswer<null>; },
    async importStills() { return ok(null) as EngineAnswer<null>; },
    async exportStills() { return ok(null) as EngineAnswer<null>; },
    async exportLut() { return ok(null) as EngineAnswer<null>; },
    // The exchange of a timeline: no dialog of the system and no file, but an answer for each dialog of the page to show.
    async chooseTimeline() { return ok({ file: 'timeline-file-1', name: 'Harbour cut', format: 'edl' }) as EngineAnswer<TimelineChosen>; },
    async importTimeline(asked) { return ok(replayImported(revision, asked.cdl === true)) as EngineAnswer<TimelineImported>; },
    async exportTimeline(asked) { return ok(replayExported(asked)) as EngineAnswer<TimelineExported>; },
    async render() { return { ok: true, result: { cancelled: true } }; },
    async reveal() { return false; },
    async openLutFolder() { return false; },
    async viewRect() {},
    async viewShow() {},
    // A browser has no window of the scopes: they float within the page.
    async scopesWindow() { return { open: false }; },
    async close() {},
    onEvent(listener) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
  };
}

/**
 * The themes of the user's own for the replay in a browser, which has no shell and no folder: kept
 * in memory while the page lives, and checked as the shell checks what is kept. A file can be
 * neither imported nor exported, and the bar of the window is the browser's.
 */
export function createMockThemes(): ThemesBridge {
  const kept = new Map<string, Extract<ThemeEntry, { usable: true }>>();
  const listeners = new Set<() => void>();
  const changed = () => queueMicrotask(() => { for (const listener of [...listeners]) listener(); });
  const idFor = (name: string) => {
    const stem = name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 60) || 'theme';
    let id = stem;
    for (let number = 2; kept.has(id); number += 1) id = `${stem}-${number}`;
    return id;
  };
  return {
    async list() {
      return { folder: '', themes: [...kept.values()].sort((one, other) => one.id.localeCompare(other.id)).map(entry => ({ ...entry, colors: { ...entry.colors } })) };
    },
    async save(theme) {
      const name = typeof theme?.name === 'string' ? theme.name.trim() : '';
      if (!name || Array.from(name).length > 60 || !isThemeId(theme.base)) throw new Error('The theme is not one that can be kept.');
      const id = theme.id === null ? idFor(name) : theme.id;
      if (!/^[a-z0-9-]{1,64}$/.test(id)) throw new Error('A theme is named by its file.');
      const entry = { id, usable: true as const, name, base: theme.base, colors: colorsOf(theme.colors), problems: [] };
      kept.set(id, entry);
      changed();
      return { ...entry, colors: { ...entry.colors } };
    },
    async remove(id) {
      kept.delete(id);
      changed();
    },
    async importFile() { return null; },
    async exportFile() { return false; },
    async openFolder() {},
    async previewBar() {},
    onChanged(listener) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
  };
}

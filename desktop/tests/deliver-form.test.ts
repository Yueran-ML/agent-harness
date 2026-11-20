/**
 * The form of the Render Settings of the Deliver page (`src/studio/deliver/form.ts`): the export that it asks for, of which
 * only what its file and its codec take; the form that a preset and a job of the queue fill; the settings that a preset keeps;
 * and what stands in the way of a job before the engine is asked.
 */
import { describe, expect, it } from 'vitest';
import type { RenderVivid, RenderVividBase, SubtitleTrack, Timeline } from '../src/studio/engine';
import {
  CLIP_PATTERN_VARIABLES, fileVariablesOf, firstForm, folderOf, formCarriesVivid, formOf, leafOf, optionsOf, presetSettingsOf, problemsOf, rendersClips, soundCodecOf,
  variablesOf, withCodec, withFile, withVideo, type DeliverForm,
} from '../src/studio/deliver/form';
import { draftOf, targetCode, valueOf } from '../src/studio/deliver/vivid/model';
import { isRenderPresetSettings } from '../src/studio/render/queue';
import { clip, timeline as fixtureTimeline } from './timeline-fixture';

const subtitles = (id: string, enabled: boolean): SubtitleTrack => ({ id, kind: 'subtitle', name: id, language: 'en', enabled, locked: false, cues: [] });
/** A timeline of one video track, and the subtitle tracks S1 (shown) and S2, in that order. */
const timeline: Timeline = { ...fixtureTimeline([clip('c1', 0, 100)]), tracks: [...fixtureTimeline([clip('c1', 0, 100)]).tracks, subtitles('S1', true), subtitles('S2', false)] };
const form = (change: Partial<DeliverForm> = {}): DeliverForm => ({ ...firstForm(), ...change });
const asked = (change: Partial<DeliverForm> = {}, pq = false) => optionsOf(form(change), timeline, null, pq);

describe('the export that the form asks for', () => {
  it('is an export as it always was where nothing is set', () => {
    expect(asked()).toEqual({ timeline: 't1', subtitle_tracks: [], codec: 'h264', quality: 'high' });
    expect(Object.keys(asked()).sort()).toEqual(['codec', 'quality', 'subtitle_tracks', 'timeline']);
    expect(optionsOf(firstForm(), timeline, { from: 10, to: 50 }, false).range).toEqual({ from: 10, to: 50 });
  });

  it('asks of the picture what is set, and of a rate of bits a most that is no less than its mean', () => {
    expect(asked({
      profile: 'high', encoder: 'h264_nvenc', size: { width: 1920, height: 1080, scaling: 'fill' }, bitrate: { average: 8_000_000, max: null }, keyframes: 50, bFrames: 2,
      rate: { num: 30000, den: 1001, conversion: 'blend' }, startTimecode: ' 01:00:00:00 ',
    })).toEqual({
      timeline: 't1', subtitle_tracks: [], codec: 'h264', quality: 'high', profile: 'high', encoder: 'h264_nvenc', size: { width: 1920, height: 1080, scaling: 'fill' },
      bitrate: { average: 8_000_000 }, keyframe_interval: 50, b_frames: 2, rate: { num: 30000, den: 1001 }, rate_conversion: 'blend', start_timecode: '01:00:00:00',
    });
    expect(asked({ bitrate: { average: 8_000_000, max: 6_000_000 } }).bitrate).toEqual({ average: 8_000_000, max: 8_000_000 });
    expect(asked({ bitrate: { average: 8_000_000, max: 12_000_000 } }).bitrate).toEqual({ average: 8_000_000, max: 12_000_000 });
    // The nearest frame is how a film of another rate is made where nothing is said.
    expect(asked({ rate: { num: 50, den: 1, conversion: 'nearest' } })).toMatchObject({ rate: { num: 50, den: 1 } });
    expect(asked({ rate: { num: 50, den: 1, conversion: 'nearest' } })).not.toHaveProperty('rate_conversion');
  });

  it('keeps what a codec does not take, and does not ask for it', () => {
    const set = form({ profile: 'high', encoder: 'h264_nvenc', bitrate: { average: 8_000_000, max: null }, keyframes: 50, bFrames: 2 });
    const prores = withCodec(set, 'prores');
    // ProRes is in a .mov, has no profile High and no encoder of H.264; the rate of bits is kept for the way back.
    expect(prores).toMatchObject({ codec: 'prores', extension: 'mov', profile: null, encoder: null, bitrate: { average: 8_000_000, max: null }, keyframes: 50, bFrames: 2 });
    expect(optionsOf(prores, timeline, null, false)).toEqual({ timeline: 't1', subtitle_tracks: [], codec: 'prores', quality: 'high' });
    expect(optionsOf(withCodec(prores, 'hevc'), timeline, null, false)).toMatchObject({ codec: 'hevc', bitrate: { average: 8_000_000 }, keyframe_interval: 50, b_frames: 2 });
    // A codec stays in its file where the file holds it, and a file takes a codec that it holds.
    expect(withCodec(form({ extension: 'mov' }), 'hevc').extension).toBe('mov');
    expect(withCodec(form({ extension: 'mov' }), 'av1').extension).toBe('mp4');
    expect(withFile(form(), 'mxf')).toMatchObject({ extension: 'mxf', codec: 'dnxhr', video: true });
    expect(withFile(form({ codec: 'hevc' }), 'mov')).toMatchObject({ extension: 'mov', codec: 'hevc' });
    expect(withFile(form(), 'wav')).toMatchObject({ extension: 'wav', video: false });
  });

  it('has alpha with ProRes 4444 alone, and then burns nothing in', () => {
    const mark = { ...firstForm().watermark, kind: 'text' as const, text: 'Draft' };
    const with4444 = asked({ codec: 'prores', extension: 'mov', profile: '4444', alpha: true, watermark: mark });
    expect(with4444).toMatchObject({ profile: '4444', alpha: true });
    expect(with4444).not.toHaveProperty('burn_in');
    const withHq = asked({ codec: 'prores', extension: 'mov', profile: 'hq', alpha: true, watermark: mark });
    expect(withHq).not.toHaveProperty('alpha');
    expect(withHq.burn_in).toEqual({ watermark: { text: 'Draft', anchor: 'bottom_right', size: 0.15 } });
  });

  it('is the sound alone where the picture is off, in the file of its codec', () => {
    const alone = withVideo(form(), false);
    expect(alone).toMatchObject({ video: false, extension: 'm4a' });
    expect(optionsOf(alone, timeline, null, false)).toEqual({ timeline: 't1', subtitle_tracks: [], video: null });
    expect(withVideo(form({ soundCodec: 'flac' }), false).extension).toBe('flac');
    expect(withVideo(form({ extension: 'mov', soundCodec: 'pcm_s24le' }), false).extension).toBe('wav');
    // Back to a film: in a file that holds its picture.
    expect(withVideo(withVideo(form({ codec: 'prores', extension: 'mov' }), false), true)).toMatchObject({ video: true, extension: 'mov' });
    // Nothing of a picture is asked of the sound alone, whatever the form holds.
    const full = optionsOf({ ...alone, profile: 'high', size: { width: 1280, height: 720, scaling: 'fit' }, startTimecode: '01:00:00:00', light: 'measure' }, timeline, null, true);
    expect(Object.keys(full).sort()).toEqual(['subtitle_tracks', 'timeline', 'video']);
  });

  it('asks of the sound what its file and its codec take', () => {
    expect(asked({ soundCodec: 'aac', soundBitrate: 320000, soundRate: 44100 }).audio).toEqual({ codec: 'aac', bitrate: 320000, rate: 44100 });
    // The usual rate of bits is the engine's own, and is not asked for; PCM takes none.
    expect(asked({ soundBitrate: 192000 }).audio).toBeUndefined();
    expect(asked({ extension: 'mov', soundCodec: 'pcm_s24le', soundBitrate: 320000 }).audio).toEqual({ codec: 'pcm_s24le' });
    // A codec that the file does not hold is not asked for: the file's own is written.
    expect(asked({ soundCodec: 'pcm_f32le' }).audio).toBeUndefined();
    expect(soundCodecOf(form({ soundCodec: 'pcm_f32le' }))).toBe('aac');
    // A rate that the codec does not take is not asked for, and an .mxf has its own.
    expect(asked({ soundCodec: 'opus', soundRate: 44100 }).audio).toEqual({ codec: 'opus' });
    expect(asked({ soundCodec: 'opus', soundRate: 48000 }).audio).toEqual({ codec: 'opus', rate: 48000 });
    expect(asked({ codec: 'dnxhr', extension: 'mxf', soundRate: 96000 }).audio).toBeUndefined();
  });

  it('renders the bus monitored, one bus, or several as tracks of a film; and normalizes one', () => {
    const normalize = { standard: 'ebu-r128', target: null, mode: 'normalize' as const };
    expect(asked({ buses: ['B1'] }).audio).toEqual({ bus: 'B1' });
    expect(asked({ buses: ['B1', 'B2'], splitChannels: true }).audio).toEqual({ buses: ['B1', 'B2'], split_channels: true });
    expect(asked({ buses: ['B1'], normalize }).audio).toEqual({ bus: 'B1', normalize: { standard: 'ebu-r128', mode: 'normalize' } });
    expect(asked({ normalize: { standard: 'spotify', target: -14, mode: 'optimize' } }).audio).toEqual({ normalize: { standard: 'spotify', target: -14, mode: 'optimize' } });
    // Audio Normalization is of one bus.
    expect(asked({ buses: ['B1', 'B2'], normalize }).audio).toEqual({ buses: ['B1', 'B2'] });
    // The sound alone is one track: the first bus, and no track for each channel.
    const alone = withVideo(form({ buses: ['B1', 'B2'], splitChannels: true }), false);
    expect(optionsOf(alone, timeline, null, false).audio).toEqual({ bus: 'B1' });
  });

  it('sends out the subtitle tracks checked, in the order of the timeline, by the ways that the file has', () => {
    expect(asked({ subtitleTracks: ['S2', 'S1'] })).toMatchObject({ subtitle_tracks: ['S1', 'S2'] });
    // As SRT alone, nothing is said of how: it is how they always were written.
    expect(asked({ subtitleTracks: ['S1'] })).not.toHaveProperty('subtitle_formats');
    expect(asked({ subtitleTracks: ['S1'], subtitleFormats: ['vtt', 'burned'] })).toMatchObject({ subtitle_tracks: ['S1'], subtitle_formats: ['vtt', 'burned'] });
    // An .mxf holds no track of subtitles, and the sound alone shows none.
    expect(asked({ codec: 'dnxhr', extension: 'mxf', subtitleTracks: ['S1'], subtitleFormats: ['srt', 'embedded'] })).not.toHaveProperty('subtitle_formats');
    expect(asked({ codec: 'dnxhr', extension: 'mxf', subtitleTracks: ['S1'], subtitleFormats: ['embedded'] }).subtitle_tracks).toEqual([]);
    expect(optionsOf(withVideo(form({ subtitleTracks: ['S1'], subtitleFormats: ['vtt', 'burned', 'embedded'] }), false), timeline, null, false))
      .toEqual({ timeline: 't1', subtitle_tracks: ['S1'], subtitle_formats: ['vtt'], video: null });
    // A track that the timeline has not is not sent; each clip as a file has no subtitles.
    expect(asked({ subtitleTracks: ['S9'] }).subtitle_tracks).toEqual([]);
    expect(asked({ mode: 'clips', subtitleTracks: ['S1'] })).toMatchObject({ subtitle_tracks: [], mode: 'clips', clips: {} });
  });

  it('burns in a watermark and a line of data, each with where it is put', () => {
    const image = asked({ watermark: { kind: 'image', image: { image: 'watermark-3', name: 'logo.png' }, text: '', anchor: 'top_left', size: 0.2, opacity: 0.5 } });
    expect(image.burn_in).toEqual({ watermark: { image: 'watermark-3', anchor: 'top_left', size: 0.2, opacity: 0.5 } });
    // A picture that is not chosen, and a text of nothing, are no watermark.
    expect(asked({ watermark: { ...firstForm().watermark, kind: 'image' } })).not.toHaveProperty('burn_in');
    expect(asked({ watermark: { ...firstForm().watermark, kind: 'text', text: '  ' } })).not.toHaveProperty('burn_in');
    const data = asked({ data: { timecode: true, sourceTimecode: false, clipName: true, frame: false, text: ' Draft ', background: false, anchor: 'top' } });
    expect(data.burn_in).toEqual({ data: { timecode: true, clip_name: true, text: 'Draft', background: false, anchor: 'top' } });
    expect(asked({ data: { ...firstForm().data, frame: true } }).burn_in).toEqual({ data: { frame: true, anchor: 'bottom' } });
  });

  it('asks of HDR only of a film whose output is of PQ, and of HDR Vivid what its panel gave, as it gave it', () => {
    const vivid: RenderVivid = { enabled: true, statistics: 'scene', curve: 'base', targets: [600, 1000] };
    expect(asked({ light: 'measure', codec: 'hevc', vivid }, false)).not.toHaveProperty('hdr');
    expect(asked({ light: 'measure' }, true).hdr).toEqual({ light: 'measure' });
    // The greatest mean of a frame is no more than the greatest of a pixel.
    expect(asked({ light: 'given', maxCll: 1000, maxFall: 1200 }, true).hdr).toEqual({ light: { max_cll: 1000, max_fall: 1000 } });
    expect(asked({}, true)).not.toHaveProperty('hdr');
    // The form makes nothing of HDR Vivid and leaves nothing of it out: the value of the panel itself is handed on.
    expect(asked({ codec: 'hevc', vivid }, true).hdr).toEqual({ vivid });
    expect(asked({ codec: 'hevc', vivid }, true).hdr!.vivid).toBe(vivid);
    expect(asked({ codec: 'hevc', extension: 'mov', profile: 'main10', vivid, light: 'measure' }, true).hdr).toEqual({ light: 'measure', vivid });
    // Off, it asks nothing, whatever else it holds; and a form that the panel has said nothing to has none.
    expect(asked({ codec: 'hevc', vivid: { ...vivid, enabled: false } }, true)).not.toHaveProperty('hdr');
    expect(firstForm().vivid).toBeUndefined();
    // HDR Vivid is carried by HEVC of 10 bits in MP4 or QuickTime, and by nothing else.
    expect(asked({ codec: 'h264', vivid }, true)).not.toHaveProperty('hdr');
    expect(asked({ codec: 'hevc', profile: 'main', vivid }, true)).not.toHaveProperty('hdr');
    expect(asked({ codec: 'av1', vivid, light: 'measure' }, true).hdr).toEqual({ light: 'measure' });
    expect([form({ codec: 'hevc' }), form({ codec: 'hevc', extension: 'mov', profile: 'main10' }), form({ codec: 'hevc', profile: 'main' }), form(), withVideo(form({ codec: 'hevc' }), false)]
      .map(formCarriesVivid)).toEqual([true, true, false, false, false]);
  });

  it('keeps HDR Vivid whole from its panel to a job, to a preset, and back to the panel', () => {
    const base: RenderVividBase = { m_p: 8000, m_m: 24, m_a: 512, m_b: 0, m_n: 10, k1: 1, k2: 1, k3: 1, delta_mode: 0, delta: 0 };
    // What the panel gives of each curve (`valueOf` of its draft): the display's own, a base curve for two displays, a curve of
    // the user's own of two sets with splines and gains of saturation, and a set for SDR.
    const values: RenderVivid[] = [
      { enabled: true },
      { enabled: true, statistics: 'scene', curve: 'base', targets: [600, 1000], saturation: [128] },
      {
        enabled: true, curve: 'given', saturation: [128, 140, 0, 255],
        sets: [
          { target: targetCode(1000), base, splines: [{ mode: 0, mb: 12, th: 1024, delta1: 100, delta2: 200, strength: 128 }, { mode: 1, th: 3000, delta1: 0, delta2: 0, strength: 0 }] },
          { target: targetCode(500) },
        ],
      },
      { enabled: true, statistics: 'scene', curve: 'given', sets: [{ target: 2080, base }] },
    ];
    for (const vivid of values) {
      const said = JSON.stringify(vivid);
      const start = form({ codec: 'hevc', vivid });
      const options = optionsOf(start, timeline, null, true);
      expect(options.hdr, said).toEqual({ vivid });
      // A job keeps it, and the form that the job is loaded into asks it again.
      const loaded = formOf({ ...options, path: 'C:\\Exports\\hdr.mp4' }, '', firstForm(), true);
      expect(loaded.vivid, said).toEqual(vivid);
      expect(optionsOf(loaded, timeline, null, true), said).toEqual(options);
      // A preset keeps it, and fills the form with it.
      const kept = presetSettingsOf(start);
      expect(kept.hdr, said).toEqual({ vivid });
      expect(isRenderPresetSettings(kept), said).toBe(true);
      expect(formOf(kept, 'mp4', firstForm(), false).vivid, said).toEqual(vivid);
      // And the panel, shown what the form holds, gives the same back.
      expect(valueOf(draftOf(loaded.vivid)), said).toEqual(vivid);
    }
    // Settings that say nothing of HDR Vivid leave the form with none.
    expect(formOf({ timeline: 't1', path: 'C:\\Exports\\a.mp4', codec: 'hevc', quality: 'high', hdr: { light: 'measure' } }, '', form({ vivid: values[1] }), true).vivid).toBeUndefined();
  });

  it('renders each clip as a file of its own, with its tracks, its handles and the names of its films', () => {
    expect(asked({ mode: 'clips' })).toMatchObject({ mode: 'clips', clips: {} });
    expect(asked({ mode: 'clips', clipTracks: ['v1'], handles: 12, clipName: ' {clip}_{index} ' }).clips).toEqual({ tracks: ['v1'], handles: 12, name: '{clip}_{index}' });
    expect(asked({ mode: 'single', clipTracks: ['v1'], handles: 12 })).not.toHaveProperty('clips');
  });
});

describe('the settings that a preset keeps of the form', () => {
  it('are of no one export and of no one timeline', () => {
    const kept = presetSettingsOf(form({
      profile: 'high', size: { width: 1920, height: 1080, scaling: 'fit' }, bitrate: { average: 8_000_000, max: 12_000_000 }, keyframes: 50, encoder: 'h264_nvenc',
      soundBitrate: 320000, soundRate: 48000, buses: ['B1', 'B2'], splitChannels: true, startTimecode: '01:00:00:00', subtitleTracks: ['S1'], light: 'measure',
      watermark: { ...firstForm().watermark, kind: 'text', text: 'Draft' }, rate: { num: 50, den: 1, conversion: 'blend' }, replace: true, file: 'x',
    }));
    // The name of the file, whether it replaces one, the buses, the subtitle tracks and the start timecode are of the one export.
    expect(kept).toEqual({
      codec: 'h264', quality: 'high', profile: 'high', size: { width: 1920, height: 1080, scaling: 'fit' }, bitrate: { average: 8_000_000, max: 12_000_000 }, keyframe_interval: 50,
      encoder: 'h264_nvenc', audio: { bitrate: 320000, rate: 48000, split_channels: true },
      rate: { num: 50, den: 1 }, rate_conversion: 'blend', burn_in: { watermark: { text: 'Draft', anchor: 'bottom_right', size: 0.15 } }, hdr: { light: 'measure' },
    });
    expect(isRenderPresetSettings(kept)).toBe(true);
    expect(presetSettingsOf(withVideo(form({ soundCodec: 'pcm_s24le', extension: 'mov' }), false))).toEqual({ video: null, audio: { codec: 'pcm_s24le' } });
    expect(presetSettingsOf(form())).toEqual({ codec: 'h264', quality: 'high' });
  });

  it('keep another frame rate, how subtitles are written, what is burned in but no picture, and each clip as a file without its tracks', () => {
    // The nearest frame is how a film of another rate is made where nothing is said.
    expect(presetSettingsOf(form({ rate: { num: 30000, den: 1001, conversion: 'nearest' } }))).toEqual({ codec: 'h264', quality: 'high', rate: { num: 30000, den: 1001 } });
    // As SRT alone nothing is said; else the ways that the file has, and of the sound alone those that are files beside it.
    expect(presetSettingsOf(form({ subtitleFormats: ['srt'] }))).not.toHaveProperty('subtitle_formats');
    expect(presetSettingsOf(form({ subtitleFormats: ['vtt', 'embedded'] })).subtitle_formats).toEqual(['vtt', 'embedded']);
    expect(presetSettingsOf(form({ codec: 'dnxhr', extension: 'mxf', subtitleFormats: ['vtt', 'embedded'] })).subtitle_formats).toEqual(['vtt']);
    expect(presetSettingsOf(withVideo(form({ subtitleFormats: ['vtt', 'burned'] }), false))).toEqual({ video: null, subtitle_formats: ['vtt'] });
    // The line of data and a watermark of text are kept; the picture of a watermark is a file of this computer, named by a word
    // of the shell's, and is never kept.
    const data = { ...firstForm().data, timecode: true, text: ' v3 ' };
    const image = { kind: 'image' as const, image: { image: 'watermark-3', name: 'logo.png' }, text: 'Draft', anchor: 'top_left' as const, size: 0.2, opacity: 0.5 };
    expect(presetSettingsOf(form({ data, watermark: { ...image, kind: 'text' } })).burn_in)
      .toEqual({ watermark: { text: 'Draft', anchor: 'top_left', size: 0.2, opacity: 0.5 }, data: { timecode: true, text: 'v3', anchor: 'bottom' } });
    const marked = presetSettingsOf(form({ data, watermark: image }));
    expect(marked.burn_in).toEqual({ data: { timecode: true, text: 'v3', anchor: 'bottom' } });
    expect(presetSettingsOf(form({ watermark: image }))).not.toHaveProperty('burn_in');
    expect(JSON.stringify([marked, presetSettingsOf(form({ watermark: image }))])).not.toMatch(/watermark-3|logo|image/);
    expect(isRenderPresetSettings(marked)).toBe(true);
    // A film with alpha burns nothing in, in a preset as in an export.
    expect(presetSettingsOf(form({ codec: 'prores', extension: 'mov', profile: '4444', alpha: true, data }))).toEqual({ codec: 'prores', quality: 'high', profile: '4444', alpha: true });
    // Each clip as a file of its own, with its handles and the names of its films; the tracks are of one timeline.
    const clips = presetSettingsOf(form({ mode: 'clips', clipTracks: ['v1', 'v2'], handles: 8, clipName: ' {clip}_{index} ' }));
    expect(clips).toEqual({ codec: 'h264', quality: 'high', mode: 'clips', clips: { handles: 8, name: '{clip}_{index}' } });
    expect(isRenderPresetSettings(clips)).toBe(true);
    expect(presetSettingsOf(form({ mode: 'clips' }))).toEqual({ codec: 'h264', quality: 'high', mode: 'clips' });
    expect(presetSettingsOf(form({ mode: 'single', handles: 8, clipName: '{clip}' }))).toEqual({ codec: 'h264', quality: 'high' });
  });
});

describe('the form that settings fill', () => {
  const applied = {
    timeline: 't1', codec: 'hevc' as const, quality: 'high' as const, size: { width: 3840, height: 2160, scaling: 'fit' as const },
    bitrate: { average: 40_000_000, max: 60_000_000 }, keyframe_interval: 13, audio: { codec: 'aac' as const, bitrate: 320000 as const, rate: 48000 },
  };

  it('takes of a preset everything that a preset keeps, and keeps what is of the one export', () => {
    const base = form({
      file: '{timeline}_final', replace: true, subtitleTracks: ['S1'], startTimecode: '01:00:00:00', light: 'measure', buses: ['B1'], profile: 'high', bFrames: 2, mode: 'clips',
      clipTracks: ['v1'], handles: 4, clipName: '{clip}', subtitleFormats: ['vtt'], data: { ...firstForm().data, frame: true }, vivid: { enabled: true },
    });
    const filled = formOf(applied, 'mp4', base, false);
    expect(filled).toMatchObject({
      codec: 'hevc', extension: 'mp4', video: true, size: { width: 3840, height: 2160, scaling: 'fit' }, bitrate: { average: 40_000_000, max: 60_000_000 }, keyframes: 13,
      soundCodec: 'aac', soundBitrate: 320000, soundRate: 48000,
      // What the preset leaves out is as it is at first: of the picture, and of everything else that a preset says.
      profile: null, bFrames: null, encoder: null, rate: null,
      mode: 'single', handles: 0, clipName: '{stem}_{index}', subtitleFormats: ['srt'], data: firstForm().data, watermark: firstForm().watermark, light: 'written',
      // What is of the one export stays: the name of its file, its tracks, its buses and its start timecode.
      file: '{timeline}_final', replace: true, subtitleTracks: ['S1'], startTimecode: '01:00:00:00', buses: ['B1'], clipTracks: ['v1'],
    });
    expect(filled.vivid).toBeUndefined();
    // A preset that says more fills more.
    const more = formOf({
      ...applied, rate: { num: 30000, den: 1001 }, rate_conversion: 'flow', subtitle_formats: ['vtt', 'burned'], mode: 'clips', clips: { handles: 12, name: '{timeline}_{clip}' },
      burn_in: { watermark: { text: 'Draft', anchor: 'top', size: 0.05, opacity: 0.5 }, data: { timecode: true, background: false, anchor: 'top_left' } },
      hdr: { light: { max_cll: 1000, max_fall: 400 }, vivid: { enabled: true, curve: 'base', targets: [600] } },
    }, 'mp4', base, false);
    expect(more).toMatchObject({
      rate: { num: 30000, den: 1001, conversion: 'flow' }, subtitleFormats: ['vtt', 'burned'], mode: 'clips', handles: 12, clipName: '{timeline}_{clip}', clipTracks: ['v1'],
      watermark: { kind: 'text', image: null, text: 'Draft', anchor: 'top', size: 0.05, opacity: 0.5 },
      data: { timecode: true, sourceTimecode: false, clipName: false, frame: false, text: '', background: false, anchor: 'top_left' },
      light: 'given', maxCll: 1000, maxFall: 400, vivid: { enabled: true, curve: 'base', targets: [600] },
    });
    // The picture of a watermark is of this computer, and of no preset: one that says nothing of a watermark leaves the picture
    // that the form has, and one that has a watermark of text puts it in its place.
    const image = { kind: 'image' as const, image: { image: 'watermark-3', name: 'logo.png' }, text: '', anchor: 'top_left' as const, size: 0.2, opacity: 1 };
    expect(formOf(applied, 'mp4', form({ watermark: image }), false).watermark).toEqual(image);
    expect(formOf({ ...applied, burn_in: { data: { frame: true } } }, 'mp4', form({ watermark: image }), false).watermark).toEqual(image);
    expect(formOf({ ...applied, burn_in: { watermark: { text: 'Draft' } } }, 'mp4', form({ watermark: image }), false).watermark).toMatchObject({ kind: 'text', image: null, text: 'Draft' });
    // What the form saves as a preset fills a form again with the same.
    const saved = form({
      codec: 'hevc', rate: { num: 50, den: 1, conversion: 'blend' }, subtitleFormats: ['vtt', 'embedded'], mode: 'clips', handles: 6, clipName: '{clip}_{index}', light: 'measure',
      watermark: { kind: 'text', image: null, text: 'Draft', anchor: 'top_right', size: 0.05, opacity: 0.6 }, data: { ...firstForm().data, clipName: true, anchor: 'top' },
      vivid: { enabled: true, statistics: 'scene' },
    });
    const again = formOf(presetSettingsOf(saved), saved.extension, firstForm(), false);
    expect(again).toEqual(saved);
    // The sound alone, in the file of the preset; and a film again in a file that holds its picture.
    expect(formOf({ video: null, audio: { codec: 'pcm_s24le' } }, 'wav', base, false)).toMatchObject({ video: false, extension: 'wav', soundCodec: 'pcm_s24le' });
    expect(formOf({ codec: 'prores', quality: 'high', profile: 'hq' }, 'mov', form(), false)).toMatchObject({ video: true, codec: 'prores', extension: 'mov', profile: 'hq' });
    expect(formOf({ codec: 'prores', quality: 'high' }, 'mp4', form(), false).extension).toBe('mov');
  });

  it('is all of a job of the queue, with the name of its file, and asks again what the job asked', () => {
    const rich = form({
      codec: 'hevc', profile: 'main10', size: { width: 1920, height: 1080, scaling: 'fill' }, bitrate: { average: 20_000_000, max: 30_000_000 }, keyframes: 48, bFrames: 3,
      encoder: 'hevc_nvenc', rate: { num: 24000, den: 1001, conversion: 'flow' }, soundCodec: 'aac', soundBitrate: 256000, soundRate: 48000, buses: ['B1', 'B2'], splitChannels: true,
      subtitleTracks: ['S1', 'S2'], subtitleFormats: ['srt', 'embedded'], startTimecode: '00:59:50:00',
      watermark: { kind: 'text', image: null, text: 'Draft', anchor: 'top_right', size: 0.05, opacity: 0.6 },
      data: { timecode: true, sourceTimecode: true, clipName: false, frame: true, text: 'v3', background: false, anchor: 'top' },
      light: 'given', maxCll: 1000, maxFall: 400, vivid: { enabled: true, statistics: 'scene', curve: 'base', targets: [600], saturation: [130] },
    });
    const options = optionsOf(rich, timeline, { from: 5, to: 60 }, true);
    const loaded = formOf({ ...options, path: 'C:\\Exports\\{timeline}_{resolution}.v2.mp4', replace: true }, '', firstForm(), true);
    expect(loaded).toMatchObject({ file: '{timeline}_{resolution}.v2', extension: 'mp4', replace: true });
    expect(optionsOf(loaded, timeline, { from: 5, to: 60 }, true)).toEqual(options);
    // A job of the sound alone, of each clip as a file, and of one bus.
    const alone = formOf({ timeline: 't1', path: '/exports/mix.flac', video: null, audio: { bus: 'B2', codec: 'flac' }, subtitle_tracks: [] }, '', firstForm(), true);
    expect(alone).toMatchObject({ file: 'mix', extension: 'flac', video: false, buses: ['B2'], soundCodec: 'flac', replace: false });
    const clips = formOf({ timeline: 't1', path: 'C:\\x\\rushes.mov', codec: 'prores', quality: 'high', mode: 'clips', clips: { tracks: ['v1'], handles: 8, name: '{clip}' }, subtitle_tracks: [] }, '', firstForm(), true);
    expect(clips).toMatchObject({ mode: 'clips', clipTracks: ['v1'], handles: 8, clipName: '{clip}', codec: 'prores', extension: 'mov' });
    // The picture of a watermark of a job is a file of the shell's: the form holds none, and it is chosen again.
    const marked = formOf({ timeline: 't1', path: 'C:\\x\\a.mp4', codec: 'h264', quality: 'high', burn_in: { watermark: { image: 'C:\\brand\\logo.png', size: 0.3 } } }, '', firstForm(), true);
    expect(marked.watermark).toEqual({ kind: 'image', image: null, text: '', anchor: 'bottom_right', size: 0.3, opacity: 1 });
    expect(problemsOf(marked, true)).toEqual(['watermark']);
  });

  it('reads the folder and the name of a file of either kind of path', () => {
    expect([leafOf('C:\\Exports\\cut.mp4'), folderOf('C:\\Exports\\cut.mp4')]).toEqual(['cut.mp4', 'C:\\Exports']);
    expect([leafOf('/home/me/cut.mp4'), folderOf('/home/me/cut.mp4')]).toEqual(['cut.mp4', '/home/me']);
    expect([leafOf('cut.mp4'), folderOf('cut.mp4')]).toEqual(['cut.mp4', '']);
  });
});

describe('what stands in the way of a job', () => {
  it('is nothing of the form as it is at first', () => {
    expect(problemsOf(firstForm(), true)).toEqual([]);
  });

  it('is a name that is no name of a file, or holds what the queue does not fill', () => {
    for (const file of ['', '  ', 'a/b', 'a\\b', '..', 'x'.repeat(201)]) expect(problemsOf(form({ file }), true), file).toContain('file');
    expect(problemsOf(form({ file: '{timeline' }), true)).toEqual(['braces']);
    expect(problemsOf(form({ file: 'cut}' }), true)).toEqual(['braces']);
    expect(problemsOf(form({ file: '{timeline}_{shot}' }), true)).toEqual(['variable']);
    // A variable is named in any case of its letters, and by the name that DaVinci Resolve has for it.
    for (const file of ['{Timeline}_{ COUNTER }', '{Timeline Name}_{Render Resolution}', '{project}_{preset}_{codec}_{width}x{height}_{fps}_{date}_{time}']) {
      expect(problemsOf(form({ file }), true), file).toEqual([]);
    }
    expect(variablesOf('{Timeline}_{ counter }.x')).toEqual({ variables: ['timeline', 'counter'], braces: true });
    expect(variablesOf('a{b').braces).toBe(false);
  });

  it('is a picture of a watermark that is not chosen, a timecode that is none, a light that is not given, and displays that cannot be', () => {
    expect(problemsOf(form({ watermark: { ...firstForm().watermark, kind: 'image' } }), true)).toEqual(['watermark']);
    expect(problemsOf(form({ startTimecode: '01:00:00:99' }), false)).toEqual(['timecode']);
    // An empty start timecode is that of the timeline, whatever is said of it.
    expect(problemsOf(form({ startTimecode: ' ' }), false)).toEqual([]);
    expect(problemsOf(form({ light: 'given', maxCll: 400, maxFall: 1000 }), true)).toEqual(['light']);
    expect(problemsOf(form({ light: 'given', maxCll: 1000.5, maxFall: 400 }), true)).toEqual(['light']);
    expect(problemsOf(form({ light: 'given', maxCll: 1000, maxFall: 400 }), true)).toEqual([]);
    const vivid: RenderVivid = { enabled: true, curve: 'base' };
    for (const targets of [[], [100], [10001], [500, 500], [500, 600, 700]]) expect(problemsOf(form({ codec: 'hevc', vivid: { ...vivid, targets } }), true), String(targets)).toEqual(['targets']);
    expect(problemsOf(form({ codec: 'hevc', vivid }), true)).toEqual(['targets']);
    expect(problemsOf(form({ codec: 'hevc', vivid: { ...vivid, targets: [600, 1000] } }), true)).toEqual([]);
    // The displays are asked of a base curve alone, of HDR Vivid that is on, of a film that carries it.
    expect(problemsOf(form({ codec: 'hevc', vivid: { enabled: true, targets: [] } }), true)).toEqual([]);
    expect(problemsOf(form({ codec: 'hevc', vivid: { ...vivid, enabled: false, targets: [] } }), true)).toEqual([]);
    expect(problemsOf(form({ codec: 'h264', vivid: { ...vivid, targets: [] } }), true)).toEqual([]);
  });

  it('is a variable that a job of its kind does not take', () => {
    // Those of each clip are of a job of clips alone.
    for (const file of ['{clip}', '{timeline}_{reel}', '{index}', '{track}', '{Clip Name}', '{stem}']) expect(problemsOf(form({ file }), true), file).toEqual(['variable']);
    const clips = { mode: 'clips' as const };
    expect(rendersClips(form(clips))).toBe(true);
    for (const file of ['{timeline}_{clip}_{index}', '{Reel Name}_{track}', '{Clip Name}', '{timeline}']) expect(problemsOf(form({ ...clips, file }), true), file).toEqual([]);
    // Its films are numbered by `{index}`: it takes no counter. `{stem}` is of the names of the films alone.
    expect(problemsOf(form({ ...clips, file: '{timeline}_{counter}' }), true)).toEqual(['variable']);
    expect(problemsOf(form({ ...clips, file: '{stem}_{index}' }), true)).toEqual(['variable']);
    // The names of the films take those of each clip, the name of the file chosen, and those of the queue but the counter.
    for (const clipName of ['{timeline}_{stem}_{clip}', '{Timeline Name}_{Reel Name}_{index}_{track}', '{date}_{clip}', '', '{stem}_{index}']) {
      expect(problemsOf(form({ ...clips, clipName }), true), clipName).toEqual([]);
    }
    expect(problemsOf(form({ ...clips, clipName: '{clip}_{counter}' }), true)).toEqual(['variable']);
    expect(problemsOf(form({ ...clips, clipName: '{clip}_{shot}' }), true)).toEqual(['variable']);
    expect(problemsOf(form({ ...clips, clipName: '{clip' }), true)).toEqual(['braces']);
    // Written in the name of the file or in the names of the films, not in both; the names of the films as they are at first are not asked for.
    expect(problemsOf(form({ ...clips, file: '{timeline}_{clip}', clipName: '{index}' }), true)).toEqual(['clip_variables']);
    expect(problemsOf(form({ ...clips, file: '{timeline}_{clip}', clipName: '{timeline}_{stem}' }), true)).toEqual([]);
    expect(problemsOf(form({ ...clips, file: '{timeline}_{clip}' }), true)).toEqual([]);
    // The sound alone renders no clips, and a job of one film looks at no names of films.
    expect(rendersClips(withVideo(form(clips), false))).toBe(false);
    expect(problemsOf({ ...withVideo(form(clips), false), file: '{clip}' }, true)).toEqual(['variable']);
    expect(problemsOf(form({ clipName: '{clip' }), true)).toEqual([]);
    // What the menus offer is what is taken.
    expect(fileVariablesOf(form())).toEqual(['timeline', 'project', 'preset', 'codec', 'resolution', 'width', 'height', 'fps', 'date', 'time', 'counter']);
    expect(fileVariablesOf(form(clips))).toEqual(['timeline', 'project', 'preset', 'codec', 'resolution', 'width', 'height', 'fps', 'date', 'time', 'clip', 'reel', 'index', 'track']);
    expect(CLIP_PATTERN_VARIABLES).toEqual(['stem', 'index', 'clip', 'reel', 'track', 'timeline', 'project', 'preset', 'codec', 'resolution', 'width', 'height', 'fps', 'date', 'time']);
    for (const each of fileVariablesOf(form(clips))) expect(problemsOf(form({ ...clips, file: `{${each}}` }), true), each).toEqual([]);
    for (const each of CLIP_PATTERN_VARIABLES) expect(problemsOf(form({ ...clips, clipName: `{${each}}` }), true), each).toEqual([]);
  });

  it('is a codec of two channels beside several buses, and subtitle tracks with no way to write them', () => {
    expect(problemsOf(form({ soundCodec: 'mp3', buses: ['B1', 'B2'] }), true)).toEqual(['channels']);
    expect(problemsOf(form({ soundCodec: 'mp3', buses: ['B1', 'B2'], splitChannels: true }), true)).toEqual([]);
    expect(problemsOf(form({ soundCodec: 'aac', buses: ['B1', 'B2'] }), true)).toEqual([]);
    expect(problemsOf(form({ codec: 'dnxhr', extension: 'mxf', subtitleTracks: ['S1'], subtitleFormats: ['embedded'] }), true)).toEqual(['no_subtitle_way']);
    expect(problemsOf(form({ subtitleTracks: ['S1'], subtitleFormats: [] }), true)).toEqual(['no_subtitle_way']);
    expect(problemsOf(form({ subtitleTracks: [], subtitleFormats: [] }), true)).toEqual([]);
  });
});

/**
 * The operations of the AI features of video in the page's copy of the project (PROTOCOL.md, "Operations of video AI"): each applied as
 * the engine applies it and written as the engine writes it, so that its inverse gives the project back to the bit; a cue whose start,
 * length or text changes without words losing its words; what is kept of the AI of media, a clip and the project, and none where
 * nothing is left; and the records over the kinds and the inputs of the nodes of compositions, and the words, that grow with them.
 */
import { describe, expect, it } from 'vitest';
import { newCorrectorNode } from '../src/studio/color/nodeEdits';
import { en } from '../src/messages/en';
import { ja } from '../src/messages/ja';
import { VIDEO_AI_KINDS, VIDEO_AI_REASONS, VIDEO_AI_STAGES, VIDEO_AI_TRACK_CATEGORIES } from '../src/messages/videoAi';
import { zhCN } from '../src/messages/zh-CN';
import {
  applyOp, CopyMismatch, emptyGrade,
  type Clip, type ClipTrack, type Corrector, type Cue, type Media, type Op, type Project, type SubtitleTrack, type Track, type Transition,
} from '../src/studio/engine';
import { handedOn, INPUTS, matteInputs, pictureInputs } from '../src/studio/fusion/graph';
import { FUSION_SETTINGS } from '../src/studio/fusion/settings';
import {
  DEFAULT_SMOOTH_CUT, DEFAULT_SUBTITLE_SETTINGS, keptClipAi, keptMediaAi, keptProjectAi,
  type CaptionStyle, type CueWord, type MagicMask, type ProjectAi, type SmartBin, type TranscriptRef,
} from '../src/studio/videoAiModel';

const SCALE = 15360;
const media = (id: string): Media => ({
  id, name: `${id}.mp4`, bin: null, mark_in: null, mark_out: null, path: `C:\\media\\${id}.mp4`,
  identity: { size: 1000, modified_us: 1_790_000_000_000_000, digest: '0'.repeat(64) },
  facts: {
    duration: { ticks: 10 * SCALE, scale: SCALE },
    video: { width: 1920, height: 1080, rate: { num: 25, den: 1 }, codec: 'h264', bits: 8, rotation: 0 },
    audio: { rate: 48000, channels: 2, codec: 'aac' },
  },
});
const clip = (id: string, start: number, length: number): Clip => ({
  id, source: { kind: 'media', media: 'm1', in: { ticks: 0, scale: SCALE } }, start, length, enabled: true, speed: { num: 1, den: 1 }, reverse: false,
  link: null, transform: { x: 0, y: 0, scale: 1, rotation: 0, opacity: 1 }, gain_db: 0, pan: 0, fade_in: 0, fade_out: 0, grade: emptyGrade(), group: null,
});
const words: CueWord[] = [{ from: 0, to: 5, at: 0, length: 6 }, { from: 6, to: 11, at: 6, length: 4 }];
const smoothCut: Transition = { id: 'x1', kind: 'smooth_cut', left: 'c1', right: 'c3', length: 25, align: 'center' };

/** A project of media m1 and a timeline t1 of a track of picture (c1 and c3 with a Smooth Cut between them), one of sound and one of subtitles. */
function project(ai?: ProjectAi): Project {
  const picture: ClipTrack = { id: 'V1', kind: 'video', name: 'Video 1', enabled: true, locked: false, clips: [clip('c1', 0, 50), clip('c3', 50, 50)], transitions: [smoothCut] };
  const sound: ClipTrack = { id: 'A1', kind: 'audio', name: 'Audio 1', enabled: true, locked: false, clips: [clip('c2', 0, 100)], transitions: [] };
  const subtitles: SubtitleTrack = {
    id: 'S1', kind: 'subtitle', name: 'Subtitles', enabled: true, locked: false, language: 'en', cues: [{ id: 'q1', start: 0, length: 10, text: 'Hello world', words }],
  };
  const made: Project = {
    schema: 6, next_id: 20, bins: [], groups: [], media: [media('m1')],
    timelines: [{ id: 't1', name: 'Cut', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000, tracks: [picture, sound, subtitles], grade: emptyGrade() }],
  };
  return ai === undefined ? made : { ...made, ai };
}

/** `op` applied, then `inverse`: the project changed, and then as it was, to the bit. */
function undone(before: Project, op: Op, inverse: Op): Project {
  const changed = applyOp(before, op);
  expect(changed).not.toStrictEqual(before);
  expect(applyOp(changed, inverse)).toStrictEqual(before);
  return changed;
}

const trackOf = (of: Project, id: string): Track => of.timelines[0].tracks.find(track => track.id === id)!;
const cueOf = (of: Project): Cue => (trackOf(of, 'S1') as SubtitleTrack).cues[0];
const transcript: TranscriptRef = { digest: 'a'.repeat(64), language: 'en', engine: 'qwen3_asr_06b/1+qwen3_aligner_06b/1', of: '0'.repeat(64), speakers: true };
const bin: SmartBin = { id: 'f9', name: 'Talk', rules: [{ field: 'transcript', test: 'contains', value: 'hello' }] };
const style: CaptionStyle = {
  size: 0.06, color: '#ffffffff', highlight: '#ffcc00ff', outline: { color: '#000000ff', width: 0.1 }, x: 0.5, y: 0.9, align: 'center', animation: 'karaoke',
};

describe('the operations of the AI features of video in the copy of the project', () => {
  it('sets what media holds, each field given in place of the one there, and writes no ai where it then holds nothing', () => {
    const before = project();
    const set = undone(before,
      { op: 'set_media_ai', id: 'm1', transcript, people: ['pe-0000000a'], sound: { category: 'dialogue', labels: ['Speech'], model: 'yamnet/1' } },
      { op: 'set_media_ai', id: 'm1', transcript: null, people: [], sound: null });
    expect(set.media[0].ai).toStrictEqual({ transcript, people: ['pe-0000000a'], sound: { category: 'dialogue', labels: ['Speech'], model: 'yamnet/1' } });
    // A field left out stays as it is.
    const beats = applyOp(set, { op: 'set_media_ai', id: 'm1', beats: { digest: 'b'.repeat(64), bpm: 120, meter: 4, model: 'beat_this/1' } });
    expect(Object.keys(beats.media[0].ai!).sort()).toEqual(['beats', 'people', 'sound', 'transcript']);
    expect('ai' in applyOp(set, { op: 'set_media_ai', id: 'm1', transcript: null, people: [], sound: null }).media[0]).toBe(false);
    expect(() => applyOp(before, { op: 'set_media_ai', id: 'm9', sound: null })).toThrow(CopyMismatch);
  });

  it('records the file that Super Scale made as a proxy is recorded, beside the Super Scale, and takes it away by null', () => {
    const scale = { factor: 2, sharpness: 0.5, noise: 0.5 };
    const scaled = { path: 'C:\\film\\generated\\m1-ss2-0123456789ab.mov', width: 3840, height: 2160, codec: 'prores', digest_of_source: '0'.repeat(64), settings: 'c'.repeat(32) };
    const scaledUp = applyOp(project(), { op: 'set_media_ai', id: 'm1', super_scale: scale });
    const recorded = undone(scaledUp, { op: 'set_media_ai', id: 'm1', scaled }, { op: 'set_media_ai', id: 'm1', scaled: null });
    expect(recorded.media[0].ai).toStrictEqual({ super_scale: scale, scaled });
    expect(applyOp(scaledUp, { op: 'set_media_ai', id: 'm1', super_scale: null })).toStrictEqual(project());
  });

  it('sets what a clip sets of its motion and its sound, and keeps a motion of no setting as the engine keeps it', () => {
    const before = project();
    const warped = undone(before,
      { op: 'set_clip_ai', timeline: 't1', clip: 'c1', motion: { estimation: 'speed_warp_better', range: 'large' } },
      { op: 'set_clip_ai', timeline: 't1', clip: 'c1', motion: null });
    expect((trackOf(warped, 'V1') as ClipTrack).clips[0].ai).toStrictEqual({ motion: { estimation: 'speed_warp_better', range: 'large' } });
    const isolated = applyOp(before, { op: 'set_clip_ai', timeline: 't1', clip: 'c2', sound: { voice_isolation: { on: true, amount: 75, strong: false } } });
    expect((trackOf(isolated, 'A1') as ClipTrack).clips[0].ai).toStrictEqual({ sound: { voice_isolation: { on: true, amount: 75, strong: false } } });
    // A motion that follows the project in everything is kept, as the engine keeps the field set.
    const following = applyOp(before, { op: 'set_clip_ai', timeline: 't1', clip: 'c1', motion: {} });
    expect((trackOf(following, 'V1') as ClipTrack).clips[0].ai).toStrictEqual({ motion: {} });
  });

  it('sets what the project holds whole, writes nothing of what is as at first, and no ai where nothing is left', () => {
    const before = project();
    const speakers = [{ id: 'sp-0000000a', name: 'Ann' }, { id: 'sp-0000000b' }];
    const subtitles = { ...DEFAULT_SUBTITLE_SETTINGS, max_line: 42, language: 'zh' };
    const set = undone(before,
      { op: 'set_project_ai', speakers, voices: 'd'.repeat(64), speaker_detection: true, subtitles, auto_bins: { people: true } },
      { op: 'set_project_ai', speakers: [], voices: null, speaker_detection: false, subtitles: DEFAULT_SUBTITLE_SETTINGS, auto_bins: {} });
    expect(set.ai).toStrictEqual({ speakers, voices: 'd'.repeat(64), speaker_detection: true, subtitles, auto_bins: { people: true } });
    // What is as at first is not written: settings of no change, a Frame Interpolation of Standard Faster and Medium.
    const first = applyOp(before, {
      op: 'set_project_ai', subtitles: { ...DEFAULT_SUBTITLE_SETTINGS, language: '' }, frame_interpolation: { motion: 'standard_faster', range: 'medium' },
      auto_bins: { people: false }, speaker_detection: false,
    });
    expect(first).toStrictEqual(before);
    const output = applyOp(before, { op: 'set_project_ai', output_super_scale: { mode: 'auto', sharpness: 0.5, noise: 0 }, frame_interpolation: { motion: 'enhanced_better' } });
    expect(output.ai).toStrictEqual({ output_super_scale: { mode: 'auto', sharpness: 0.5, noise: 0 }, frame_interpolation: { motion: 'enhanced_better' } });
  });

  it('names a speaker and a person, and writes no name or role where they are empty', () => {
    const before = project({ speakers: [{ id: 'sp-0000000a' }], people: [{ id: 'pe-0000000a', name: 'Ann' }] });
    const named = undone(before, { op: 'set_speaker', id: 'sp-0000000a', name: 'Ann' }, { op: 'set_speaker', id: 'sp-0000000a', name: '' });
    expect(named.ai!.speakers).toStrictEqual([{ id: 'sp-0000000a', name: 'Ann' }]);
    const cast = undone(before, { op: 'set_person', id: 'pe-0000000a', role: 'Host' }, { op: 'set_person', id: 'pe-0000000a', role: '' });
    expect(cast.ai!.people).toStrictEqual([{ id: 'pe-0000000a', name: 'Ann', role: 'Host' }]);
    expect(applyOp(before, { op: 'set_person', id: 'pe-0000000a', name: '' }).ai!.people).toStrictEqual([{ id: 'pe-0000000a' }]);
    expect(() => applyOp(before, { op: 'set_speaker', id: 'sp-0000000c', name: 'Bo' })).toThrow(CopyMismatch);
    expect(() => applyOp(project(), { op: 'set_person', id: 'pe-0000000a', name: 'Bo' })).toThrow(/person pe-0000000a/);
  });

  it('adds, sets and takes away a smart bin at its place, and writes Match All only where it is off', () => {
    const before = project();
    const added = undone(before, { op: 'add_smart_bin', bin, index: 0 }, { op: 'remove_smart_bin', id: 'f9' });
    expect(added.ai).toStrictEqual({ smart_bins: [bin] });
    const any = undone(added, { op: 'set_smart_bin', id: 'f9', all: false, name: 'Talks' }, { op: 'set_smart_bin', id: 'f9', all: true, name: 'Talk' });
    expect(any.ai!.smart_bins).toStrictEqual([{ ...bin, name: 'Talks', all: false }]);
    // Every rule is what a smart bin takes where it says nothing: Match All is not written.
    expect(applyOp(before, { op: 'add_smart_bin', bin: { ...bin, all: true } })).toStrictEqual(added);
    const second: SmartBin = { ...bin, id: 'f10', name: 'Music' };
    expect(applyOp(added, { op: 'add_smart_bin', bin: second, index: 0 }).ai!.smart_bins!.map(each => each.id)).toEqual(['f10', 'f9']);
    expect(() => applyOp(added, { op: 'add_smart_bin', bin: second, index: 2 })).toThrow(CopyMismatch);
    expect(() => applyOp(before, { op: 'remove_smart_bin', id: 'f9' })).toThrow(/smart bin f9/);
  });

  it('gives a track of subtitles its style of captions and a track of sound its category, and takes them away by null', () => {
    const before = project();
    const styled = undone(before, { op: 'set_track_ai', timeline: 't1', track: 'S1', caption_style: style }, { op: 'set_track_ai', timeline: 't1', track: 'S1', caption_style: null });
    expect((trackOf(styled, 'S1') as SubtitleTrack).caption_style).toStrictEqual(style);
    const talking = undone(before, { op: 'set_track_ai', timeline: 't1', track: 'A1', category: 'dialogue' }, { op: 'set_track_ai', timeline: 't1', track: 'A1', category: null });
    expect((trackOf(talking, 'A1') as ClipTrack).category).toBe('dialogue');
    // What a track of the other kind has not got is left as it is.
    expect(applyOp(before, { op: 'set_track_ai', timeline: 't1', track: 'S1', category: null })).toStrictEqual(before);
  });

  it('gives the strip of a track its sound by models, and writes none where a patch takes it away by null', () => {
    const isolation = { voice_isolation: { on: true, amount: 75, strong: false } };
    const set = applyOp(project(), { op: 'set_track_audio', timeline: 't1', track: 'A1', patch: { strip: { sound_ai: isolation } } });
    expect((trackOf(set, 'A1') as ClipTrack).strip?.sound_ai).toStrictEqual(isolation);
    const taken = applyOp(set, { op: 'set_track_audio', timeline: 't1', track: 'A1', patch: { strip: { sound_ai: null } } });
    expect('sound_ai' in ((trackOf(taken, 'A1') as ClipTrack).strip ?? {})).toBe(false);
  });

  it('gives a corrector its Magic Mask, and writes none where a patch of the node takes it away by null', () => {
    const grade = { level: 'clip', timeline: 't1', clip: 'c1' } as const;
    const graded = applyOp(project(), { op: 'add_node', grade, node: newCorrectorNode('n1') });
    const mask: MagicMask = { objects: [{ id: 'o1', clicks: [{ frame: 0, x: 0.5, y: 0.5, add: true }] }], quality: 'faster' };
    const corrector = (of: Project): Corrector => (trackOf(of, 'V1') as ClipTrack).clips[0].grade.nodes[0].params as Corrector;
    const masked = applyOp(graded, { op: 'set_node', grade, id: 'n1', params: { magic_mask: mask } });
    expect(corrector(masked).magic_mask).toStrictEqual(mask);
    const taken = applyOp(masked, { op: 'set_node', grade, id: 'n1', params: { magic_mask: null } });
    expect('magic_mask' in corrector(taken)).toBe(false);
    expect(taken).toStrictEqual(graded);
  });

  it('takes the words of a cue away where its start, length or text is given without them, and puts them where they are given', () => {
    const before = project();
    const retyped = undone(before, { op: 'set_cue', timeline: 't1', id: 'q1', text: 'Hello there' }, { op: 'set_cue', timeline: 't1', id: 'q1', text: 'Hello world', words });
    expect(cueOf(retyped)).toStrictEqual({ id: 'q1', start: 0, length: 10, text: 'Hello there' });
    expect('words' in cueOf(applyOp(before, { op: 'set_cue', timeline: 't1', id: 'q1', start: 5 }))).toBe(false);
    expect('words' in cueOf(applyOp(before, { op: 'set_cue', timeline: 't1', id: 'q1', length: 12 }))).toBe(false);
    const given: CueWord[] = [{ from: 0, to: 2, at: 0, length: 10 }];
    expect(cueOf(applyOp(before, { op: 'set_cue', timeline: 't1', id: 'q1', text: 'Hi', words: given }))).toStrictEqual({ id: 'q1', start: 0, length: 10, text: 'Hi', words: given });
    // Words given as none are none, and written as none.
    expect(cueOf(applyOp(before, { op: 'set_cue', timeline: 't1', id: 'q1', words: [] }))).toStrictEqual({ id: 'q1', start: 0, length: 10, text: 'Hello world' });
  });

  it('adds a cue with its words, and writes none where it has none', () => {
    const before = project();
    const added = undone(before,
      { op: 'add_cue', timeline: 't1', track: 'S1', cue: { id: 'q2', start: 20, length: 10, text: 'Again', words: [{ from: 0, to: 5, at: 0, length: 10 }] } },
      { op: 'remove_cue', timeline: 't1', id: 'q2' });
    expect((trackOf(added, 'S1') as SubtitleTrack).cues[1].words).toStrictEqual([{ from: 0, to: 5, at: 0, length: 10 }]);
    const bare = applyOp(before, { op: 'add_cue', timeline: 't1', track: 'S1', cue: { id: 'q2', start: 20, length: 10, text: 'Again', words: [] } });
    expect((trackOf(bare, 'S1') as SubtitleTrack).cues[1]).toStrictEqual({ id: 'q2', start: 20, length: 10, text: 'Again' });
  });

  it('sets the settings of a Smooth Cut, and takes them away by null, which reads its default', () => {
    const before = project();
    const faster = undone(before,
      { op: 'set_transition', timeline: 't1', id: 'x1', smooth: { mode: 'faster', speed_warp: false } },
      { op: 'set_transition', timeline: 't1', id: 'x1', smooth: null });
    expect((trackOf(faster, 'V1') as ClipTrack).transitions[0]).toStrictEqual({ ...smoothCut, smooth: { mode: 'faster', speed_warp: false } });
    // A length given leaves the settings as they are.
    const longer = applyOp(faster, { op: 'set_transition', timeline: 't1', id: 'x1', length: 30 });
    expect((trackOf(longer, 'V1') as ClipTrack).transitions[0].smooth).toStrictEqual({ mode: 'faster', speed_warp: false });
    expect(DEFAULT_SMOOTH_CUT).toStrictEqual({ mode: 'better', speed_warp: true });
  });

  it('writes no ai of media and of a clip, and no words of a cue, that hold none where they are added', () => {
    const before = project();
    const withNothing: Media = { ...media('m2'), ai: { people: [] } };
    expect(applyOp(before, { op: 'add_media', media: withNothing }).media[1]).toStrictEqual(media('m2'));
    const bare = applyOp(before, { op: 'insert_clip', timeline: 't1', track: 'A1', clip: { ...clip('c5', 200, 10), ai: {} } });
    expect((trackOf(bare, 'A1') as ClipTrack).clips[1]).toStrictEqual(clip('c5', 200, 10));
    const subtitles: SubtitleTrack = { id: 'S2', kind: 'subtitle', name: 'Other', enabled: false, locked: false, language: 'zh', cues: [{ id: 'q7', start: 0, length: 5, text: '你好', words: [] }] };
    const added = applyOp(before, { op: 'add_track', timeline: 't1', track: subtitles });
    expect((trackOf(added, 'S2') as SubtitleTrack).cues).toStrictEqual([{ id: 'q7', start: 0, length: 5, text: '你好' }]);
  });
});

describe('what is kept of the AI features', () => {
  it('is nothing of media, a clip or the project that holds nothing, and every field that is set', () => {
    expect(keptMediaAi({ people: [], sound: undefined })).toBeUndefined();
    expect(keptMediaAi({ transcript, people: [] })).toStrictEqual({ transcript });
    expect(keptClipAi({})).toBeUndefined();
    expect(keptClipAi({ sound: {} })).toStrictEqual({ sound: {} });
    expect(keptProjectAi({ speakers: [], subtitles: DEFAULT_SUBTITLE_SETTINGS, auto_bins: {}, frame_interpolation: { range: 'medium' }, speaker_detection: false })).toBeUndefined();
    expect(keptProjectAi({ subtitles: { ...DEFAULT_SUBTITLE_SETTINGS, lines: 2, language: '' } })).toStrictEqual({ subtitles: { ...DEFAULT_SUBTITLE_SETTINGS, lines: 2 } });
    expect(keptProjectAi({ smart_bins: [bin], faces: 'e'.repeat(64) })).toStrictEqual({ smart_bins: [bin], faces: 'e'.repeat(64) });
  });
});

describe('the records that grow with the nodes whose planes models make', () => {
  it('have the inputs of each, the first first, and hand on its input', () => {
    expect(INPUTS.magic_mask).toEqual(['input', 'garbage_matte', 'solid_matte', 'mask']);
    expect(INPUTS.depth_map).toEqual(['input', 'mask']);
    expect(INPUTS.relight).toEqual(['input', 'normals', 'mask']);
    expect(INPUTS.object_removal).toEqual(['input', 'clean_plate', 'matte', 'mask']);
    for (const kind of ['magic_mask', 'depth_map', 'relight', 'object_removal'] as const) {
      expect(handedOn(kind), kind).toBe('input');
      expect(FUSION_SETTINGS[kind], kind).toEqual([]);
    }
    expect(matteInputs('magic_mask')).toEqual(['garbage_matte', 'solid_matte']);
    expect(pictureInputs('object_removal')).toEqual(['input', 'clean_plate', 'matte']);
  });

  it('name the kinds, the inputs, the Smooth Cut and the palettes in every language', () => {
    for (const messages of [en, zhCN, ja]) {
      const page = messages.label.studio.fusionPage;
      for (const kind of ['magic_mask', 'depth_map', 'relight', 'object_removal'] as const) expect(page.kinds[kind].trim(), kind).not.toBe('');
      for (const input of ['normals', 'clean_plate', 'matte'] as const) expect(page.inputs[input].trim(), input).not.toBe('');
      expect(messages.label.studio.timeline.smooth_cut.trim()).not.toBe('');
      const palette = messages.label.studio.colorPage.palette;
      expect([palette.motion_effects, palette.magic_mask, palette.effects].every(name => name.trim() !== '')).toBe(true);
    }
    expect([en.label.studio.fusionPage.kinds.magic_mask, en.label.studio.timeline.smooth_cut, en.label.studio.colorPage.palette.motion_effects])
      .toEqual(['Magic Mask', 'Smooth Cut', 'Motion Effects']);
  });
});

describe('the words of the video jobs', () => {
  it('have a label for every kind, stage and Track Category, and a sentence for every reason, in every language', () => {
    // 28 kinds of video job and IntelliTrack.
    expect(Object.keys(VIDEO_AI_KINDS)).toHaveLength(29);
    for (const [labels, hints] of [[en.label.studio.videoAi, en.hint.studio.videoAi], [zhCN.label.studio.videoAi, zhCN.hint.studio.videoAi], [ja.label.studio.videoAi, ja.hint.studio.videoAi]] as const) {
      for (const label of [...Object.values(VIDEO_AI_KINDS), ...Object.values(VIDEO_AI_STAGES), ...Object.values(VIDEO_AI_TRACK_CATEGORIES)]) {
        expect(labels[label]?.trim(), label).toBeTruthy();
      }
      for (const sentence of Object.values(VIDEO_AI_REASONS)) expect(hints[sentence]?.trim(), sentence).toBeTruthy();
    }
    expect(en.label.studio.videoAi['About {n} min left']).toBe('About {n} min left');
    expect(zhCN.label.studio.videoAi['Audio Panning to Video']).not.toBe('Audio Panning to Video');
    expect('yielded' in VIDEO_AI_REASONS).toBe(false);
  });

  it('are wired beside those of the jobs of photos, a table of each feature with a label and a sentence', () => {
    const tables = ['videoAi', 'transcript', 'subtitles', 'scenes', 'people', 'editAi', 'pictureAi', 'magicMask', 'colorAi', 'soundAi', 'fusionAi', 'panAi'] as const;
    for (const name of tables) {
      expect(Object.keys(en.label.studio[name]).length, name).toBeGreaterThan(0);
      expect(Object.keys(en.hint.studio[name]).length, name).toBeGreaterThan(0);
      expect(Object.keys(ja.hint.studio[name]), name).toEqual(Object.keys(en.hint.studio[name]));
    }
  });
});

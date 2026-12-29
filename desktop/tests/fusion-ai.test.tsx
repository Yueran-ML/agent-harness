// @vitest-environment jsdom
/**
 * The nodes of the Fusion page whose planes models make (PROTOCOL.md, "Fusion's AI nodes"): a Magic Mask, a Depth Map, a Relight and an
 * Object Removal, added from the node menus with the settings that the engine gives a new one; the strokes of a Magic Mask, kept as a
 * click every two hundredths of the height of the picture along each; and their inspectors, which say that a node's plane is of the clip's
 * source, send each change as one patch of the node, and ask the jobs of the mask and of the removal.
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineBridge } from '../src/bridge';
import { en } from '../src/messages/en';
import { zhCN } from '../src/messages/zh-CN';
import { emptyGrade, type Clip, type Composition, type FusionLink, type FusionNode, type Timeline } from '../src/studio/engine';
import {
  AiNodeInspector, CLICK_SPACING, clickRoom, clicksAt, firstClickFrame, jobDirection, MOST_CLICKS, nodePatch, STROKE_OBJECT, strokeClicks, strokedObjects,
  timelineFrameOf, withoutClicksAt, type AiFusionNode, type AiNodeKind,
} from '../src/studio/fusion/ai/AiNodeInspector';
import { ADDABLE_EFFECTS, addNode, newMagicMask, newNode, newObjectRemoval } from '../src/studio/fusion/edits';
import { ADD_ICONS, matchingTools, TOOLS } from '../src/studio/fusion/SelectTool';
import type { Build } from '../src/studio/inspector/useCommit';
import { likeABrowser } from './mounted';
import { clip, media } from './timeline-fixture';

const settle = () => act(async () => { for (let i = 0; i < 15; i++) await Promise.resolve(); });
const rect = (left: number, top: number, w: number, h: number) =>
  ({ left, top, width: w, height: h, right: left + w, bottom: top + h, x: left, y: top, toJSON() {} }) as DOMRect;
beforeEach(() => { likeABrowser(); vi.stubGlobal('PointerEvent', MouseEvent); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const AT = { timeline: 't1', clip: 'c1' };
const KINDS: readonly AiNodeKind[] = ['magic_mask', 'depth_map', 'relight', 'object_removal'];
const said = en.hint.studio.fusionAi;
const link = (from: string, to: string, input: FusionLink['input'] = 'input'): FusionLink => ({ from, to, input });
const marked = (name: string) => document.querySelector<HTMLElement>(`[data-test="${name}"]`);
/** The node `n9` of `kind`, as a new one is. */
const aiNode = (kind: AiNodeKind): AiFusionNode => newNode(kind, null, 'n9') as AiFusionNode;
/** MediaIn1 through `node` (the node `n9`) into MediaOut1, and the links given besides. */
const compositionOf = (node: FusionNode, more: FusionLink[] = []): Composition => ({
  nodes: [newNode('media_in', null, 'MediaIn1'), newNode('media_out', null, 'MediaOut1'), node],
  links: [link('MediaIn1', 'n9'), link('n9', 'MediaOut1'), ...more],
});
const timelineOf = (clips: Clip[], locked = false): Timeline => ({
  id: 't1', name: 'Main', rate: { num: 25, den: 1 }, width: 1920, height: 1080, sample_rate: 48000, grade: emptyGrade(),
  tracks: [{ id: 'v1', kind: 'video', name: 'V1', enabled: true, locked, clips, transitions: [] }],
});

/**
 * The inspector of `node` of the clip `c1` (frames 0 to 99, of the media of 1920 × 1080 at 25 a second, or `shown`), the playhead at its
 * frame 10, the source frame 10: what the engine is asked (`call`), the transactions sent as they are worked out from the timeline
 * (`sent`), and the seeks.
 */
function mount(node: AiFusionNode, shown: Clip = clip('c1', 0, 100, { fusion: compositionOf(node) })) {
  const timeline = timelineOf([shown]);
  const answers: Record<string, unknown> = {
    'media.thumbnail': { width: 160, height: 90, png: 'iVBORw0KGgo=' }, 'video.job': { job: 'vj1' }, 'video.jobs': { jobs: [{ job: 'vj1' }] },
  };
  const call = vi.fn(async (method: string, _params?: Record<string, unknown>) => ({ ok: true as const, result: answers[method] ?? {} }));
  const builds: Build[] = [];
  const commit = vi.fn(async (made: Build) => { builds.push(made); return true; });
  const onSeek = vi.fn();
  render(<AiNodeInspector bridge={{ call } as unknown as Pick<EngineBridge, 'call'>} session={1} revision={1} timeline={timeline} clip={shown}
    media={[media]} node={node} frame={10} onSeek={onSeek} locked={false} commit={commit} />);
  return { call, answers, onSeek, sent: () => builds.map(made => made(timeline)) };
}
/** What the engine was asked by `method`, in order. */
const asked = (call: { mock: { calls: readonly (readonly unknown[])[] } }, method: string) =>
  call.mock.calls.filter(([name]) => name === method).map(([, params]) => params);

describe('the nodes of models in the node menus', () => {
  it('are added among the effects, each with a face of its own, and found by their names in every language', () => {
    expect(ADDABLE_EFFECTS.slice(-4)).toEqual([...KINDS]);
    for (const kind of KINDS) {
      expect(TOOLS).toContain(kind);
      expect(ADD_ICONS[kind]).toBeDefined();
    }
    const names = en.label.studio.fusionPage.kinds;
    expect([matchingTools('magic', names), matchingTools('depth', names), matchingTools('relight', names), matchingTools('removal', names)])
      .toEqual([['magic_mask'], ['depth_map'], ['relight'], ['object_removal']]);
    expect(matchingTools('object_removal', names)).toEqual(['object_removal']);
    const chinese = zhCN.label.studio.fusionPage.kinds;
    expect(matchingTools(chinese.magic_mask, chinese)).toEqual(['magic_mask']);
  });

  it('are made with the settings that the engine gives a new one, and go in after the node chosen on its picture', () => {
    const base = { id: 'n3', label: '', pass_through: false, pos: null };
    expect(newNode('magic_mask', null, 'n3')).toEqual({
      ...base, kind: 'magic_mask', params: {
        mask: { objects: [], quality: 'faster' }, post_multiply: true, reference: null, filter: 'gaussian', matte_blur: 0, erode: 0, gamma: 1,
        threshold: [0, 1], restore_fringe: false, invert_matte: false,
      },
    });
    expect(newNode('depth_map', null, 'n3')).toEqual({
      ...base, kind: 'depth_map', params: {
        quality: 'better', preview: true, invert: false, far: 0, near: 1, gamma: 1, isolate: null, post_filter: 0, contract: 0, blur: 0,
        blanking: 'automatic', crop: [0, 0, 0, 0],
      },
    });
    expect(newNode('relight', null, 'n3')).toEqual({
      ...base, kind: 'relight', params: {
        quality: 'better', surface: 'internal', output_surface_map: false, light: 'directional', color_lighting: true, preview: true, diffuse_brightness: 1,
        diffuse_softness: 0.5, falloff: 0.5, brightness: 1, reach: 0.5, contrast: 1, glossiness: 0, specularity: 0.5, shadow_softness: 0,
        beam_angle: 45, edge_softness: 0.5, azimuth: 0, elevation: 45, position: [0.5, 0.5, 0.5], target: [0.5, 0.5], follows_tracker: false,
      },
    });
    expect(newNode('object_removal', null, 'n3')).toEqual({
      ...base, kind: 'object_removal', params: {
        assume_no_motion: false, scene: 'background', grow: 4, search: 10, blend: 'linear', clean_plate: 'internal', plate_frame: null,
        show_mask: false, generation: 0,
      },
    });
    // After the Transform n3, which fed the MediaOut: n3 into its picture, and it into the MediaOut, in the one operation.
    const transformed: Composition = {
      nodes: [newNode('media_in', null, 'MediaIn1'), newNode('media_out', null, 'MediaOut1'), newNode('transform', null, 'n3')],
      links: [link('MediaIn1', 'n3'), link('n3', 'MediaOut1')],
    };
    for (const kind of KINDS) {
      expect(addNode(AT, transformed, kind, 'n3', null), kind).toEqual([{
        op: 'add_fusion_node', ...AT, node: newNode(kind), links: [link('n3', '', 'input'), link('', 'MediaOut1', 'input')],
      }]);
      expect(addNode(AT, transformed, kind, null, { x: 10.4, y: 20.6 }), kind).toEqual([{ op: 'add_fusion_node', ...AT, node: newNode(kind, { x: 10, y: 21 }) }]);
    }
  });
});

describe('the strokes of a Magic Mask', () => {
  const aspect = 16 / 9;

  it('are kept as a click every two hundredths of the height of the picture along each, from its start', () => {
    // A fifth of the height across a picture of 16 by 9: eleven clicks, the last at its end.
    const across = strokeClicks([[0.1, 0.5], [0.1 + 0.2 / aspect, 0.5]], aspect, true, 12);
    expect(across).toHaveLength(11);
    expect(across[0]).toEqual({ frame: 12, x: 0.1, y: 0.5, add: true });
    expect(across[1].x - across[0].x).toBeCloseTo(CLICK_SPACING / aspect, 3);
    expect(across[10].x).toBeCloseTo(0.1 + 0.2 / aspect, 3);
    // Down the picture, and round a corner: the spacing is along the stroke.
    expect(strokeClicks([[0.5, 0.2], [0.5, 0.25]], aspect, false, 3).map(click => click.y)).toEqual([0.2, 0.22, 0.24]);
    const bent = strokeClicks([[0.5, 0.2], [0.5, 0.23], [0.5 + 0.03 / aspect, 0.23]], aspect, true, 3);
    expect(bent).toHaveLength(4);
    expect([bent[2].x, bent[2].y]).toEqual([expect.closeTo(0.5 + 0.01 / aspect, 3), 0.23]);
    // A press that does not move is one click; one beyond the picture is at its edge.
    expect(strokeClicks([[0.3, 0.4]], aspect, false, 7)).toEqual([{ frame: 7, x: 0.3, y: 0.4, add: false }]);
    expect(strokeClicks([[1.2, -0.1]], aspect, true, 7)).toEqual([{ frame: 7, x: 1, y: 0, add: true }]);
  });

  it('give no more clicks than the mask has room for, spread evenly from the start of the stroke to its end', () => {
    const long: [number, number][] = [[0, 0.5], [1, 0.5]];
    expect(strokeClicks(long, aspect, true, 0)).toHaveLength(MOST_CLICKS);
    const four = strokeClicks(long, aspect, true, 0, 4);
    expect(four.map(click => click.x)).toEqual([0, 0.3333, 0.6667, 1]);
    expect(strokeClicks(long, aspect, true, 0, 0)).toEqual([]);
  });

  it('go to the one object that the strokes pick, made at the first stroke, and are cleared by frame', () => {
    const first = strokeClicks([[0.1, 0.5]], aspect, true, 12);
    const once = strokedObjects([], first);
    expect(once).toEqual([{ id: STROKE_OBJECT, clicks: first }]);
    const red = { frame: 20, x: 0.5, y: 0.5, add: false };
    const twice = strokedObjects(once, [red]);
    expect(twice).toEqual([{ id: STROKE_OBJECT, clicks: [...first, red] }]);
    expect(clickRoom(twice)).toBe(MOST_CLICKS - 2);
    expect([clicksAt(twice, 20), clicksAt(twice, null)]).toEqual([[red], []]);
    expect(firstClickFrame(twice)).toBe(12);
    expect(firstClickFrame([])).toBeNull();
    // The clicks of a frame cleared, and the object taken away once it has none, as the engine keeps none.
    expect(withoutClicksAt(twice, 12)).toEqual([{ id: STROKE_OBJECT, clicks: [red] }]);
    expect(withoutClicksAt(withoutClicksAt(twice, 12), 20)).toEqual([]);
    // Another object of the mask, given by the agent, keeps its clicks.
    const other = { id: 'o2', clicks: [{ frame: 3, x: 0.2, y: 0.2, add: true }] };
    expect(strokedObjects([other], [red])).toEqual([other, { id: STROKE_OBJECT, clicks: [red] }]);
  });

  it('are tracked both ways where Fusion tracks forward then reverse, and are found at the frame of the timeline that shows them', () => {
    expect([jobDirection('forward_and_back'), jobDirection('one_reverse'), jobDirection('forward')]).toEqual(['both', 'one_reverse', 'forward']);
    const later = clip('c1', 40, 100);
    const timeline = timelineOf([later]);
    expect(timelineFrameOf(later, timeline, media, 25)).toBe(65);
    // A source frame that the clip does not reach: the nearest that it shows.
    expect(timelineFrameOf(later, timeline, media, 400)).toBe(139);
  });
});

describe('the inspectors of the nodes of models', () => {
  it('say that a node works on the picture of the clip\'s source, or that a clip cut from no media gives it none', () => {
    for (const kind of KINDS) {
      mount(aiNode(kind));
      expect(marked('ai-node-inspector')!.dataset.kind).toBe(kind);
      expect(marked('fusion-ai-source')!.textContent).toBe(said["The node works on the picture of the clip's source at the frame that the clip shows. Fed by the MediaIn, or by nodes that do not move the picture, its plane lies over its input; after a Transform or a Merge that moves the picture, it lies where the source's picture was."]);
      expect(marked('fusion-ai-pending')!.textContent).toBe(said['The node passes its input through until processing finishes.']);
      cleanup();
    }
    const node = aiNode('depth_map');
    mount(node, clip('c1', 0, 100, { source: { kind: 'color', color: '#ff0000ff' }, fusion: compositionOf(node) }));
    expect(marked('fusion-ai-no-media')!.textContent).toBe(said['This clip has no source media. The node passes its input through unchanged.']);
    expect(marked('fusion-ai-source')).toBeNull();
  });

  it('send each change as one patch of the node, worked out from the node as it is sent, and nothing to a locked track', async () => {
    const { sent } = mount(aiNode('depth_map'));
    fireEvent.click(marked('ai-invert')!); await settle();
    expect(sent()).toEqual([[{ op: 'set_fusion_node', ...AT, id: 'n9', params: { invert: true } }]]);
    // Isolate Specific Depth is turned on as the engine makes a new one, and its numbers then shown.
    fireEvent.click(marked('ai-isolate')!); await settle();
    expect(sent()[1]).toEqual([{ op: 'set_fusion_node', ...AT, id: 'n9', params: { isolate: { target: 0.5, tolerance: 0.2, softness: 0.1 } } }]);
    // The same patch, worked out from a timeline whose track is locked, or whose node is gone or of another kind, sends nothing.
    const patch = nodePatch(AT, 'n9', () => ({ invert: true }));
    const node = aiNode('depth_map');
    expect(patch(timelineOf([clip('c1', 0, 100, { fusion: compositionOf(node) })], true))).toEqual([]);
    expect(patch(timelineOf([clip('c1', 0, 100, { fusion: compositionOf(newNode('blur', null, 'n9')) })]))).toEqual([]);
    expect(patch(timelineOf([clip('c1', 0, 100)]))).toEqual([]);
  });

  it('draw a stroke of a Magic Mask on the picture of its frame, send it as clicks and ask the matte of that frame at once', async () => {
    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(() => rect(0, 0, 160, 90));
    const { call, sent } = mount(aiNode('magic_mask'));
    await settle();
    // The picture of the source frame at the playhead, upright.
    expect(asked(call, 'media.thumbnail')).toEqual([{ media: 'm1', frame: 10, height: 180 }]);
    expect(marked('fusion-ai-picture')).not.toBeNull();
    const pad = marked('fusion-ai-strokes')!;
    fireEvent.pointerDown(pad, { clientX: 16, clientY: 45, button: 0 });
    fireEvent.pointerMove(pad, { clientX: 32, clientY: 45 });
    fireEvent.pointerUp(pad, { clientX: 48, clientY: 45 });
    await settle();
    // From a tenth of the width to three tenths, in the middle. A stroke keeps at most twelve clicks.
    const clicks = strokeClicks([[0.1, 0.5], [0.2, 0.5], [0.3, 0.5]], 16 / 9, true, 10, 12);
    expect(clicks).toHaveLength(12);
    expect(sent()).toEqual([[{ op: 'set_fusion_node', ...AT, id: 'n9', params: { mask: { objects: [{ id: STROKE_OBJECT, clicks }] } } }]]);
    expect(asked(call, 'video.job')).toEqual([{
      job: { kind: 'magic_mask', target: { fusion: { timeline: 't1', clip: 'c1', node: 'n9' } }, direction: 'frame', frame: 10 },
    }]);
    // With Subtract chosen, a stroke takes from the mask.
    fireEvent.click(document.querySelector<HTMLButtonElement>(`[aria-label="${en.label.studio.fusionAi['Subtract']}"]`)!);
    fireEvent.pointerDown(pad, { clientX: 80, clientY: 45, button: 0 });
    fireEvent.pointerUp(pad, { clientX: 80, clientY: 45 });
    await settle();
    expect(sent()[1]).toEqual([{
      op: 'set_fusion_node', ...AT, id: 'n9', params: { mask: { objects: [{ id: STROKE_OBJECT, clicks: [{ frame: 10, x: 0.5, y: 0.5, add: false }] }] } },
    }]);
  });

  it('name the key held that makes a stroke take from a Magic Mask as the system writes it: ⌥ on macOS, Alt elsewhere', async () => {
    for (const [platform, held] of [['darwin', '⌥'], ['win32', 'Alt']]) {
      cleanup();
      vi.stubGlobal('clavilux', { platform });
      mount(aiNode('magic_mask'));
      await settle();
      expect(marked('fusion-ai-strokes-hint')!.textContent, platform).toBe('Draw strokes over what to pick on the picture below. '
        + `Blue strokes add to the mask and red ones take from it, as do strokes drawn with ${held} held.`);
    }
  });

  it('track a Magic Mask from the playhead by the buttons of its tracker, stop the track, and clear and place its strokes by frame', async () => {
    const node = { ...aiNode('magic_mask'), params: { ...newMagicMask(), mask: { objects: [{ id: 'o1', clicks: [{ frame: 10, x: 0.5, y: 0.5, add: true }] }], quality: 'faster' } } } as AiFusionNode;
    const { call, answers, onSeek, sent } = mount(node);
    await settle();
    fireEvent.click(marked('tracker-forward')!); await settle();
    expect(asked(call, 'video.job')).toEqual([{
      job: { kind: 'magic_mask', target: { fusion: { timeline: 't1', clip: 'c1', node: 'n9' } }, direction: 'forward', frame: 10 },
    }]);
    expect((marked('tracker-stop') as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(marked('tracker-stop')!); await settle();
    expect(asked(call, 'video.job.cancel')).toEqual([{ job: 'vj1' }]);
    // The clicks of the frame at the playhead are drawn over its picture; Current clears them, and All every one with the Reference Time,
    // raising the generation of the mask as Regenerate All does, so that nothing that the tracking made is taken again.
    expect(document.querySelectorAll('[data-test="fusion-ai-strokes"] circle')).toHaveLength(1);
    fireEvent.click(marked('ai-clear-current')!); await settle();
    fireEvent.click(marked('ai-clear-all')!); await settle();
    expect((marked('ai-regenerate') as HTMLButtonElement).disabled).toBe(true);
    answers['video.jobs'] = { jobs: [] };
    await vi.waitFor(() => expect((marked('ai-regenerate') as HTMLButtonElement).disabled).toBe(false), { timeout: 3000 });
    fireEvent.click(marked('ai-regenerate')!); await settle();
    expect(sent()).toEqual([
      [{ op: 'set_fusion_node', ...AT, id: 'n9', params: { mask: { objects: [] } } }],
      [{ op: 'set_fusion_node', ...AT, id: 'n9', params: { mask: { objects: [], generation: 1 }, reference: null } }],
      [{ op: 'set_fusion_node', ...AT, id: 'n9', params: { mask: { generation: 1 } } }],
    ]);
    // With no Reference Time of its own, the mask's is the frame of its first click, which the playhead is taken to.
    expect(marked('fusion-ai-no-reference')).not.toBeNull();
    fireEvent.click(marked('ai-go-reference')!);
    expect(onSeek).toHaveBeenCalledWith(10, false);
    fireEvent.click(marked('ai-set-reference')!); await settle();
    expect(sent()[3]).toEqual([{ op: 'set_fusion_node', ...AT, id: 'n9', params: { reference: 10 } }]);
  });

  it('say that a Relight lights the map of its Normals input where one is linked', () => {
    const node = aiNode('relight');
    mount(node, clip('c1', 0, 100, { fusion: compositionOf(node, [link('MediaIn1', 'n9', 'normals')]) }));
    expect(marked('fusion-ai-normals')!.textContent).toBe(said['With its Normals input linked, the node lights the map of surfaces that comes into it.']);
    cleanup();
    mount(aiNode('relight'));
    expect(marked('fusion-ai-normals')).toBeNull();
  });

  it('raise the generation of an Object Removal for Scene Analysis and ask its removal', async () => {
    const { call, sent } = mount(aiNode('object_removal'));
    fireEvent.click(marked('ai-scene-analysis')!); await settle();
    expect(sent()).toEqual([[{ op: 'set_fusion_node', ...AT, id: 'n9', params: { generation: 1 } }]]);
    expect(asked(call, 'video.job')).toEqual([{ job: { kind: 'object_removal', target: { fusion: { timeline: 't1', clip: 'c1', node: 'n9' } } } }]);
    // An External clean plate is a frame of the clip: the source frame at the playhead, where none is chosen yet.
    fireEvent.change(document.querySelector('[data-field="clean_plate"] select')!, { target: { value: 'external' } }); await settle();
    expect(sent()[1]).toEqual([{ op: 'set_fusion_node', ...AT, id: 'n9', params: { clean_plate: 'external', plate_frame: 10 } }]);
  });

  it('take the frame of the External clean plate of an Object Removal at the playhead, and go to it', async () => {
    const external = (plate: number | null) =>
      ({ ...aiNode('object_removal'), params: { ...newObjectRemoval(), clean_plate: 'external', plate_frame: plate } }) as AiFusionNode;
    const none = mount(external(null));
    expect(marked('fusion-ai-no-plate')!.textContent).toBe(said['An external clean plate is a frame of the clip: choose one.']);
    expect((marked('ai-plate-go') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(marked('ai-plate-current')!); await settle();
    expect(none.sent()).toEqual([[{ op: 'set_fusion_node', ...AT, id: 'n9', params: { plate_frame: 10 } }]]);
    cleanup();
    const chosen = mount(external(30));
    expect(marked('fusion-ai-no-plate')).toBeNull();
    fireEvent.click(marked('ai-plate-go')!);
    expect(chosen.onSeek).toHaveBeenCalledWith(30, false);
  });
});

/**
 * The layers, the selection and the effects of a version of a photo in the page's copy of the project (PROTOCOL.md, "Layers of
 * photos"): each operation applied as the engine applies it and written as the engine writes it, so that its inverse gives the
 * project back to the bit; the grade layer alone where nothing else is left; the analysis that the engine filled in kept; and the
 * grade of an adjustment layer changed by the operations of grades.
 */
import { describe, expect, it } from 'vitest';
import {
  applyOp, CopyMismatch, currentLook, emptyGrade, GRADE_LAYER, gradeLayer, newLook, newPhoto, placeOfNewLayer,
  type Beauty, type GradeNode, type Media, type Op, type Photo, type PhotoLayer, type PhotoLayerContent, type PhotoLook, type Project,
  type Reshape,
} from '../src/studio/engine';
import { addLayer, addVersion, layerGrade, moveLayer, removeLayer, setLayer, setPhotoEffects, setPhotoSelection } from '../src/studio/photos';

const still = (id: string): Media => ({
  id, name: `${id}.jpg`, bin: null, mark_in: null, mark_out: null, path: `C:\\photos\\${id}.jpg`,
  identity: { size: 1000, modified_us: 1_790_000_000_000_000, digest: '0'.repeat(64) },
  facts: {
    duration: { ticks: 1, scale: 25 },
    video: { still: true, width: 6000, height: 4000, rate: { num: 25, den: 1 }, codec: 'mjpeg', bits: 8, rotation: 0 },
    audio: null,
  },
});

/** A hash of the pixel store: 64 of one hexadecimal digit. */
const hash = (digit: string) => digit.repeat(64);

/** A project of one photo, p11, whose one version is `look` over a look that changes nothing. */
function withLook(look: Partial<PhotoLook> = {}): Project {
  const photo: Photo = { ...newPhoto('m1'), id: 'p11', versions: [{ ...newLook('Version 1'), ...look }] };
  return { schema: 6, next_id: 40, bins: [], groups: [], media: [still('m1')], timelines: [], photos: [photo] };
}

const lookOf = (project: Project): PhotoLook => currentLook(project.photos![0]);
const idsOf = (project: Project): string[] => (lookOf(project).layers ?? []).map(layer => layer.id);

const pixel = (id: string, more: Partial<PhotoLayer> = {}): PhotoLayer => ({ id, content: { kind: 'pixel', pixels: hash('a') }, ...more });
const retouch = (id: string): PhotoLayer => ({ id, content: { kind: 'pixel', pixels: hash('a'), retouch: true } });
const adjust = (id: string): PhotoLayer => ({ id, content: { kind: 'adjust', grade: emptyGrade() } });
const liquify = (id: string): PhotoLayer => ({ id, content: { kind: 'liquify', field: hash('b') } });
const beautyOf = (more: Partial<Beauty> = {}): Beauty => ({
  smoothing: 0.35, texture: 1, brighten: 0.15, eyes: 0.25, teeth: 0.3, blemishes: 'red', ...more,
});
const reshapeOf = (more: Partial<Reshape> = {}): Reshape => ({ eyes: 0.2, face: 0.2, chin: 0, body: 0, legs: 0, ...more });
const beauty = (id: string, more: Partial<Beauty> = {}): PhotoLayer => ({ id, content: { kind: 'beauty', ...beautyOf(more) } });
const reshape = (id: string, more: Partial<Reshape> = {}): PhotoLayer => ({ id, content: { kind: 'reshape', ...reshapeOf(more) } });
const hiddenGrade = (): PhotoLayer => ({ ...gradeLayer(), visible: false });

/** A stack of a pixel layer and an adjustment layer below the grade layer, and a pixel layer above it. */
const stacked = (): Project => withLook({ layers: [pixel('y20'), adjust('y21'), gradeLayer(), pixel('y22')] });

/** `op` applied, then `inverse`: the project changed, and then as it was, to the bit. */
function undone(before: Project, op: Op, inverse: Op): Project {
  const changed = applyOp(before, op);
  expect(changed).not.toStrictEqual(before);
  expect(applyOp(changed, inverse)).toStrictEqual(before);
  return changed;
}

describe('the operations of the layers of a version in the copy of the project', () => {
  it('applies each one, and its inverse gives the project back as it was', () => {
    const before = stacked();
    const smooth: PhotoLayer = { id: 'y30', content: { kind: 'smooth', strength: 0.35, texture: 1, radius: 20 } };
    expect(idsOf(undone(before, addLayer('p11', smooth, 1), removeLayer('p11', 'y30')))).toEqual(['y20', 'y30', 'y21', GRADE_LAYER, 'y22']);
    expect(idsOf(undone(before, removeLayer('p11', 'y20'), addLayer('p11', pixel('y20'), 0)))).toEqual(['y21', GRADE_LAYER, 'y22']);
    // Each setting given, and back to what it was at first: then the engine writes none of them.
    const set = undone(before,
      setLayer('p11', 'y20', { name: 'Paint', opacity: 0.5, blend: 'multiply', visible: false, locked: true, mask: { pixels: hash('c') } }),
      setLayer('p11', 'y20', { name: '', opacity: 1, blend: 'normal', visible: true, locked: false, mask: null }));
    expect(lookOf(set).layers![0]).toStrictEqual({
      id: 'y20', name: 'Paint', content: { kind: 'pixel', pixels: hash('a') }, opacity: 0.5, blend: 'multiply', visible: false, locked: true,
      mask: { pixels: hash('c') },
    });
    const moved: PhotoLayerContent = { kind: 'pixel', pixels: hash('d'), transform: [1, 0, 0, 1, 12, -4] };
    const placed = undone(before, setLayer('p11', 'y20', { content: moved }), setLayer('p11', 'y20', { content: pixel('y20').content }));
    expect(lookOf(placed).layers![0].content).toStrictEqual(moved);
    expect(idsOf(undone(before, moveLayer('p11', 'y20', 2), moveLayer('p11', 'y20', 0)))).toEqual(['y21', GRADE_LAYER, 'y20', 'y22']);
    // The grade layer moves as any other.
    expect(idsOf(undone(before, moveLayer('p11', GRADE_LAYER, 3), moveLayer('p11', GRADE_LAYER, 2)))).toEqual(['y20', 'y21', 'y22', GRADE_LAYER]);
    const selected = undone(before, setPhotoSelection('p11', { mask: hash('e') }), setPhotoSelection('p11', null));
    expect(lookOf(selected).selection).toStrictEqual({ mask: hash('e') });
    const sharpen = { amount: 0.4, radius: 1, detail: 0.25, masking: 0 };
    const sharpened = undone(before, setPhotoEffects('p11', { sharpen }), setPhotoEffects('p11', null));
    expect(lookOf(sharpened).effects).toStrictEqual({ sharpen });
  });

  it('adds the first layer of a version with the grade layer, below it or at index 1 above it', () => {
    const bare = withLook();
    expect(lookOf(undone(bare, addLayer('p11', pixel('y30'), 0), removeLayer('p11', 'y30'))).layers).toStrictEqual([pixel('y30'), gradeLayer()]);
    expect(lookOf(applyOp(bare, addLayer('p11', adjust('y30')))).layers).toStrictEqual([adjust('y30'), gradeLayer()]);
    expect(lookOf(undone(bare, addLayer('p11', pixel('y30'), 1), removeLayer('p11', 'y30'))).layers).toStrictEqual([gradeLayer(), pixel('y30')]);
    expect(() => applyOp(bare, addLayer('p11', pixel('y30'), 2))).toThrow(CopyMismatch);
    // The grade layer is never added, and an id is never held twice.
    expect(() => applyOp(bare, addLayer('p11', gradeLayer()))).toThrow(CopyMismatch);
    expect(() => applyOp(stacked(), addLayer('p11', pixel('y21'), 0))).toThrow(/layer y21 already/);
  });

  it('writes the version as it was before it had layers where the grade layer is left alone and shown, and keeps a hidden one', () => {
    const shown = withLook({ layers: [pixel('y30'), gradeLayer()] });
    const emptied = undone(shown, removeLayer('p11', 'y30'), addLayer('p11', pixel('y30'), 0));
    expect('layers' in lookOf(emptied)).toBe(false);
    expect(emptied).toStrictEqual(withLook());
    // Hidden, the grade layer stays alone, and the inverse fills the stack again on either side of it.
    const below = withLook({ layers: [pixel('y30'), hiddenGrade()] });
    expect(lookOf(undone(below, removeLayer('p11', 'y30'), addLayer('p11', pixel('y30'), 0))).layers).toStrictEqual([hiddenGrade()]);
    const above = withLook({ layers: [hiddenGrade(), pixel('y30')] });
    expect(lookOf(undone(above, removeLayer('p11', 'y30'), addLayer('p11', pixel('y30'), 1))).layers).toStrictEqual([hiddenGrade()]);
    // The grade layer is not taken away.
    expect(() => applyOp(shown, removeLayer('p11', GRADE_LAYER))).toThrow(CopyMismatch);
    expect(() => applyOp(shown, removeLayer('p11', 'y99'))).toThrow(/layer y99/);
  });

  it('puts a layer added without an index where its kind goes', () => {
    const layers = [beauty('y18'), pixel('y19'), liquify('y20'), reshape('y21'), gradeLayer(), pixel('y22')];
    // Below the lowest warp below the grade layer, for the layer that the retouching tools paint into.
    expect(placeOfNewLayer(layers, retouch('').content)).toBe(2);
    expect(placeOfNewLayer([pixel('y19'), gradeLayer()], retouch('').content)).toBe(1);
    // Right below the grade layer, for a pixel layer of one's own, an adjustment, smoothing and liquify.
    const smoothing: PhotoLayerContent = { kind: 'smooth', strength: 0.35, texture: 1, radius: 20 };
    for (const content of [pixel('').content, adjust('').content, smoothing, liquify('').content]) expect(placeOfNewLayer(layers, content)).toBe(4);
    // A beauty layer at the bottom, and a reshape layer right above it, or at the bottom without one.
    expect(placeOfNewLayer(layers.slice(1), beauty('').content)).toBe(0);
    expect(placeOfNewLayer([beauty('y18'), gradeLayer()], reshape('').content)).toBe(1);
    expect(placeOfNewLayer([pixel('y19'), gradeLayer()], reshape('').content)).toBe(0);
    const added = applyOp(withLook({ layers }), addLayer('p11', retouch('y30')));
    expect(idsOf(added)).toEqual(['y18', 'y19', 'y30', 'y20', 'y21', GRADE_LAYER, 'y22']);
  });

  it('keeps the analysis of a beauty or reshape layer that a content of no analysis is set on', () => {
    const analysed = withLook({ layers: [beauty('y30', { analysis: hash('f') }), reshape('y31', { analysis: hash('f'), band: [1200, 3400] }), gradeLayer()] });
    const smoother = applyOp(analysed, setLayer('p11', 'y30', { content: { kind: 'beauty', ...beautyOf({ smoothing: 0.6 }) } }));
    expect(lookOf(smoother).layers![0].content).toStrictEqual({ kind: 'beauty', ...beautyOf({ smoothing: 0.6, analysis: hash('f') }) });
    // Written as null, as a page whose copy is behind may write it, it is kept too.
    const nulled = { kind: 'reshape', ...reshapeOf({ legs: 0.5 }), analysis: null } as unknown as PhotoLayerContent;
    const longer = applyOp(analysed, setLayer('p11', 'y31', { content: nulled }));
    expect(lookOf(longer).layers![1].content).toStrictEqual({ kind: 'reshape', ...reshapeOf({ legs: 0.5, analysis: hash('f') }) });
    // Another analysis is put in place of the layer's; a layer of none has none.
    const other = applyOp(analysed, setLayer('p11', 'y30', { content: { kind: 'beauty', ...beautyOf({ analysis: hash('9') }) } }));
    expect((lookOf(other).layers![0].content as Beauty).analysis).toBe(hash('9'));
    const unanalysed = withLook({ layers: [beauty('y30'), gradeLayer()] });
    const unknown = { kind: 'beauty', ...beautyOf({ eyes: 0.5 }), analysis: null } as unknown as PhotoLayerContent;
    const none = applyOp(unanalysed, setLayer('p11', 'y30', { content: unknown }));
    expect(lookOf(none).layers![0].content).toStrictEqual({ kind: 'beauty', ...beautyOf({ eyes: 0.5 }) });
    // A content of another kind is not one that the engine sets.
    expect(() => applyOp(analysed, setLayer('p11', 'y30', { content: pixel('').content }))).toThrow(CopyMismatch);
  });

  it('writes a version without the layers, selection, effects and generated that it has none of', () => {
    const bare = { ...newLook('Bare'), layers: [], selection: null, effects: null, generated: false } as unknown as PhotoLook;
    const added = applyOp(withLook(), addVersion('p11', bare));
    expect(added.photos![0].versions[1]).toStrictEqual(newLook('Bare'));
    // Effects of no group are none, and a group that is not set is not written.
    expect('effects' in lookOf(applyOp(withLook(), setPhotoEffects('p11', {})))).toBe(false);
    const grain = { amount: 0.2, size: 0.25, roughness: 0.5 };
    const grained = applyOp(withLook(), setPhotoEffects('p11', { grain, sharpen: undefined }));
    expect(lookOf(grained).effects).toStrictEqual({ grain });
    // A version whose picture a generative model made says so, and a copy of it keeps it.
    const generated = applyOp(withLook(), addVersion('p11', { ...newLook('x2'), generated: true }));
    expect(generated.photos![0].versions[1].generated).toBe(true);
    // A layer is written as the engine writes it: what is as at first left out.
    const written = applyOp(withLook(), addLayer('p11', pixel('y30', { name: '', opacity: 1, blend: 'normal', visible: true, locked: false }), 0));
    expect(lookOf(written).layers![0]).toStrictEqual(pixel('y30'));
  });

  it('writes a beauty and a reshape layer as the engine writes them, what is none, empty or as at first left out', () => {
    const plain = beauty('y30', { strength: 1, moles: false, edited: [], faces: [], spots: [], rejected: [] });
    expect(lookOf(applyOp(withLook(), addLayer('p11', plain, 0))).layers![0]).toStrictEqual(beauty('y30'));
    const shaped = reshape('y31', { strength: 1, protect: 2, all_faces: false, edited: [], faces: [] });
    expect(lookOf(applyOp(withLook(), addLayer('p11', shaped, 0))).layers![0]).toStrictEqual(reshape('y31'));
    // A strength of its own, the first protection, every face, the items set by hand, the band and the person are written.
    const own = reshape('y31', { strength: 0.5, protect: 1, all_faces: true, edited: ['legs'], band: [1200, 3400], person: 'b1' });
    expect(lookOf(applyOp(withLook(), addLayer('p11', own, 0))).layers![0]).toStrictEqual(own);
  });

  it('changes the grade of an adjustment layer by the operations of grades, its links in the engine\'s order', () => {
    const before = withLook({ layers: [adjust('y30'), pixel('y31'), gradeLayer()] });
    const grade = layerGrade('p11', 'y30');
    const node = { id: 'n40', kind: 'corrector', label: '', enabled: true, params: {} } as unknown as GradeNode;
    let copy = applyOp(before, {
      op: 'add_node', grade, node,
      links: [{ from: 'n40', to: 'output', kind: 'rgb', input: 0 }, { from: 'source', to: 'n40', kind: 'rgb', input: 0 }],
    });
    const layer = lookOf(copy).layers![0];
    if (layer.content.kind !== 'adjust') throw new Error('the layer is an adjustment layer');
    expect(layer.content.grade.nodes.map(each => each.id)).toEqual(['n40']);
    expect(layer.content.grade.links.map(link => link.to)).toEqual(['n40', 'output']);
    // The version's own grade is another one.
    expect(lookOf(copy).grade).toStrictEqual(emptyGrade());
    copy = applyOp(copy, { op: 'set_node', grade, id: 'n40', label: 'Warm' });
    const labelled = lookOf(copy).layers![0].content;
    expect(labelled.kind === 'adjust' && labelled.grade.nodes[0].label).toBe('Warm');
    // A layer of another kind has no grade, and one that is not there none either.
    expect(() => applyOp(before, { op: 'set_grade', grade: layerGrade('p11', 'y31'), value: emptyGrade() })).toThrow(CopyMismatch);
    expect(() => applyOp(before, { op: 'set_grade', grade: layerGrade('p11', 'y99'), value: emptyGrade() })).toThrow(/layer y99/);
  });
});

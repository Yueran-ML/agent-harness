import { describe, expect, it } from 'vitest';
import type { HdrPreview, RenderVivid, RenderVividBase, RenderVividSet } from '../src/studio/engine';
import { cannedPreview } from '../src/studio/deliver/vivid/canned';
import {
  BASE_FIELDS, FIRST_TARGET, GAIN, SDR_TARGET, SPLINE_FIELDS, bareSet, carriesMb, copyFromFirst, draftOf, faultsByField, firstSpline, mbValues, mostCode,
  nitsOfPq, pqOfNits, previewParams, referenceOf, resetToReference, sameValue, targetCode, targetNits, toCode, toNumber, valueOf, withMode, withSet,
  withTarget, withTargetNits, withoutBase, withoutTarget,
} from '../src/studio/deliver/vivid/model';
import { basisStatistics, plotExtent } from '../src/studio/deliver/vivid/VividPlot';
import { vividEn, vividJa, vividZh } from '../src/studio/deliver/vivid/words';

const base: RenderVividBase = { m_p: 6553, m_m: 24, m_a: 900, m_b: 0, m_n: 10, k1: 1, k2: 1, k3: 1, delta_mode: 0, delta: 0 };

describe('the syntax of HDR Vivid as the panel knows it (T/UWA 005.1, 7.4)', () => {
  it('reads each code as the number that the standard says, and writes the nearest code back', () => {
    // m_p is 10 × code / 16383; m_m and m_n are code / 10; m_a is code / 1023; m_b is code × 0.25 / 1023.
    expect(toNumber(BASE_FIELDS.m_p, 16383)).toBeCloseTo(10, 9);
    expect(toNumber(BASE_FIELDS.m_p, 6553)).toBeCloseTo(4, 3);
    expect(toNumber(BASE_FIELDS.m_m, 24)).toBeCloseTo(2.4, 9);
    expect(toNumber(BASE_FIELDS.m_a, 1023)).toBeCloseTo(1, 9);
    expect(toNumber(BASE_FIELDS.m_b, 1023)).toBeCloseTo(0.25, 9);
    expect(toNumber(BASE_FIELDS.m_n, 63)).toBeCloseTo(6.3, 9);
    expect(toNumber(BASE_FIELDS.delta, 127)).toBeCloseTo(1, 9);
    // The threshold of a spline is code / 4095, its offsets code × 0.25 / 1023, its strength 2 × code / 255 − 1.
    expect(toNumber(SPLINE_FIELDS.th, 4095)).toBeCloseTo(1, 9);
    expect(toNumber(SPLINE_FIELDS.delta1, 1023)).toBeCloseTo(0.25, 9);
    expect([0, 255].map(code => toNumber(SPLINE_FIELDS.strength, code))).toEqual([-1, 1]);
    expect(Math.abs(toNumber(SPLINE_FIELDS.strength, 128))).toBeLessThan(0.005);
    // A gain of saturation is code / 128.
    expect(toNumber(GAIN, 128)).toBe(1);
    expect([mostCode(BASE_FIELDS.m_p), mostCode(BASE_FIELDS.m_m), mostCode(BASE_FIELDS.m_a), mostCode(BASE_FIELDS.delta), mostCode(SPLINE_FIELDS.th), mostCode(GAIN)])
      .toEqual([16383, 63, 1023, 127, 4095, 255]);
    for (const field of [...Object.values(BASE_FIELDS), ...Object.values(SPLINE_FIELDS), GAIN]) {
      for (const code of [0, 1, Math.floor(mostCode(field) / 2), mostCode(field)]) expect(toCode(field, toNumber(field, code))).toBe(code);
      // What is beyond the field is kept to it, and what is no number is its least.
      expect(toCode(field, toNumber(field, mostCode(field)) + 100)).toBe(mostCode(field));
      expect(toCode(field, toNumber(field, 0) - 100)).toBe(0);
      expect(toCode(field, NaN)).toBe(0);
    }
    expect(toCode(BASE_FIELDS.m_p, 4)).toBe(6553);
    expect(toCode(SPLINE_FIELDS.strength, 0)).toBe(128);
  });

  it('carries MB of the modes 0 and 2 alone, and reads it by its mode', () => {
    expect([0, 1, 2, 3].map(carriesMb)).toEqual([true, false, true, false]);
    // Of the mode 0: a slope in its six high bits over 63, and an offset in its two low bits times 0.1 / 3.
    expect(mbValues(0, 0b111111_11)).toEqual({ slope: 1, offset: expect.closeTo(0.1, 9) });
    expect(mbValues(0, 0b100000_01).slope).toBeCloseTo(32 / 63, 9);
    expect(mbValues(0, 0b100000_01).offset).toBeCloseTo(0.1 / 3, 9);
    // Of the others: the code times 1.1 / 255.
    expect(mbValues(2, 255)).toEqual({ slope: expect.closeTo(1.1, 9), offset: null });
    expect(withMode({ mode: 1, th: 9, delta1: 1, delta2: 2, strength: 3 }, 0)).toEqual({ mode: 0, mb: 0, th: 9, delta1: 1, delta2: 2, strength: 3 });
    expect(withMode({ mode: 2, mb: 77, th: 9, delta1: 1, delta2: 2, strength: 3 }, 0).mb).toBe(77);
    expect(withMode({ mode: 2, mb: 77, th: 9, delta1: 1, delta2: 2, strength: 3 }, 3)).toEqual({ mode: 3, th: 9, delta1: 1, delta2: 2, strength: 3 });
    expect(carriesMb(firstSpline().mode)).toBe(false);
  });

  it('names a display by its nits where the syntax has the code of its PQ', () => {
    // The codes of the engine's own tests: 100 nits is 2081 (2080 is kept for SDR), 500 is 2771, 1000 is 3079.
    expect([100, 500, 1000, 10000].map(targetCode)).toEqual([2081, 2771, 3079, 4095]);
    // A code is that of several whole numbers of nits: the roundest is named, to the nit where none is round.
    expect([2771, 3079, 4095, 2467, 2085].map(targetNits)).toEqual([500, 1000, 10000, 250, 101]);
    expect(targetNits(SDR_TARGET)).toBe(100);
    expect(pqOfNits(100)).toBeCloseTo(0.508078, 5);
    for (const nits of [0.01, 1, 203, 4000]) expect(nitsOfPq(pqOfNits(nits))).toBeCloseTo(nits, 6);
    expect([pqOfNits(0), nitsOfPq(0), nitsOfPq(1)]).toEqual([expect.closeTo(0, 5), 0, expect.closeTo(10000, 6)]);
    expect(SDR_TARGET).toBe(2080);
  });
});

describe('the draft of the panel and the hdr.vivid that it is', () => {
  it('begins off, with the statistics of each frame, the curve of the display and one display', () => {
    const draft = draftOf(undefined);
    expect(draft).toEqual({ enabled: false, statistics: 'frame', curve: 'display', targets: [FIRST_TARGET], sets: [bareSet(FIRST_TARGET)], saturation: [] });
    // What is the engine's own is left out, and so is what the curve does not take.
    expect(valueOf(draft)).toEqual({ enabled: false });
    expect(valueOf({ ...draft, enabled: true, statistics: 'scene' })).toEqual({ enabled: true, statistics: 'scene' });
    expect(valueOf({ ...draft, enabled: true, saturation: [128, 140] })).toEqual({ enabled: true, saturation: [128, 140] });
  });

  it('sends the displays with the curve base and the sets with the curve given, and neither with another', () => {
    const draft = { ...draftOf(undefined), enabled: true, targets: [600, 300], sets: [{ target: 1, base, splines: [firstSpline()] }, bareSet(300)] };
    expect(valueOf({ ...draft, curve: 'display' })).toEqual({ enabled: true });
    expect(valueOf({ ...draft, curve: 'base' })).toEqual({ enabled: true, curve: 'base', targets: [600, 300] });
    // Each set is of its display, whatever target it held; one without splines says none, and one without a base curve none.
    expect(valueOf({ ...draft, curve: 'given' })).toEqual({
      enabled: true, curve: 'given',
      sets: [{ target: targetCode(600), base, splines: [firstSpline()] }, { target: targetCode(300) }],
    });
    // A set for SDR keeps its code: no display of HDR has it.
    const sdr = valueOf({ ...draft, curve: 'given', sets: [{ target: SDR_TARGET, splines: [] }, bareSet(300)] });
    expect(sdr.sets?.map(set => set.target)).toEqual([SDR_TARGET, targetCode(300)]);
  });

  it('shows a value of the page and keeps what that value does not say from what it held', () => {
    const given: RenderVivid = { enabled: true, statistics: 'scene', curve: 'given', sets: [{ target: targetCode(800), base }, { target: targetCode(250), splines: [firstSpline()] }], saturation: [128] };
    const draft = draftOf(given);
    expect(draft.targets).toEqual([800, 250]);
    expect(draft.sets).toEqual([{ target: targetCode(800), base, splines: [] }, { target: targetCode(250), splines: [firstSpline()] }]);
    expect(valueOf(draft)).toEqual({ ...given, sets: [{ target: targetCode(800), base }, { target: targetCode(250), splines: [firstSpline()] }] });
    expect(sameValue(valueOf(draft), given)).toBe(true);
    // The curve of the display says no display and no set: both are kept for when they are chosen again.
    const display = draftOf({ enabled: true }, draft);
    expect([display.curve, display.targets, display.sets]).toEqual(['display', [800, 250], draft.sets]);
    expect(display.saturation).toEqual([128]);
    // The curve base says its displays; a set is kept for each, in their order.
    const based = draftOf({ enabled: true, curve: 'base', targets: [400] }, draft);
    expect([based.targets, based.sets]).toEqual([[400], [draft.sets[0]]]);
    // More than the syntax has is not shown.
    expect(draftOf({ enabled: true, curve: 'base', targets: [900, 700, 500] }).targets).toEqual([900, 700]);
    // A set for SDR is shown at the least display that the panel takes, and sent as it was.
    const sdr = draftOf({ enabled: true, curve: 'given', sets: [{ target: SDR_TARGET }] });
    expect(sdr.targets).toEqual([101]);
    expect(valueOf(sdr).sets).toEqual([{ target: SDR_TARGET }]);
    expect(sameValue(undefined, undefined)).toBe(true);
    expect(sameValue({ enabled: false }, undefined)).toBe(false);
  });

  it('adds and removes a display with its set, up to the two that the syntax has', () => {
    const one = { ...draftOf(undefined), sets: [{ target: targetCode(500), base, splines: [] }] as RenderVividSet[] };
    const two = withTarget(one);
    expect(two.targets).toEqual([500, 250]);
    expect(two.sets).toEqual([one.sets[0], bareSet(250)]);
    expect(withTarget(two)).toBe(two);
    expect(withoutTarget(two, 0)).toEqual({ ...two, targets: [250], sets: [bareSet(250)] });
    expect(withoutTarget(one, 0)).toBe(one);
    // A display is of more than 100 and no more than 10000 nits, and its set takes its code.
    const moved = withTargetNits(two, 1, 20000);
    expect(moved.targets).toEqual([500, 10000]);
    expect(moved.sets[1].target).toBe(4095);
    expect(withTargetNits(two, 0, 50).targets[0]).toBe(101);
    // Half of a display that is already there is not added twice.
    expect(withTarget({ ...one, targets: [202], sets: [bareSet(202)] }).targets).toEqual([202, 101]);
    expect(withTarget({ ...one, targets: [101], sets: [bareSet(101)] }).targets).toEqual([101, 201]);
  });

  it('resets a set to the reference of its display and copies the first set into the second', () => {
    const reference: RenderVividBase = { ...base, m_p: 6144, m_a: 924 };
    const draft = { ...draftOf(undefined), targets: [500, 250], sets: [{ target: targetCode(500), base, splines: [firstSpline()] }, bareSet(250)] };
    const reset = resetToReference(draft, 0, reference);
    expect(reset.sets[0]).toEqual({ target: targetCode(500), base: reference, splines: [] });
    expect(reset.sets[1]).toBe(draft.sets[1]);
    // Without a reference nothing is changed.
    expect(resetToReference(draft, 0, undefined)).toBe(draft);
    const copied = copyFromFirst(draft, 1);
    expect(copied.sets[1]).toEqual({ target: targetCode(250), base, splines: [firstSpline()] });
    expect(copied.sets[1].base).not.toBe(base);
    expect(copyFromFirst(draft, 0)).toBe(draft);
    expect(withoutBase(draft.sets[0])).toEqual({ target: targetCode(500), splines: [firstSpline()] });
    expect(withSet(draft, 1, set => ({ ...set, base })).sets).toEqual([draft.sets[0], { ...bareSet(250), base }]);
  });

  it('asks the engine for the displays of the panel whatever the curve, and for the scene where the statistics are of scenes', () => {
    const draft = { ...draftOf({ enabled: true, curve: 'base', targets: [600, 300] }) };
    expect(previewParams(draft, 't1', 42)).toEqual({ timeline: 't1', frame: 42, targets: [600, 300], scene: false, hdr: { vivid: { enabled: true, curve: 'base', targets: [600, 300] } } });
    expect(previewParams({ ...draft, curve: 'display', statistics: 'scene' }, 't1', 7)).toEqual({ timeline: 't1', frame: 7, targets: [600, 300], scene: true, hdr: { vivid: { enabled: true, statistics: 'scene' } } });
  });

  it('finds the fault of a field by its path, the first where there are several', () => {
    const faults = faultsByField([
      { field: 'sets[0].base.m_p', reason: 'range', message: 'first' },
      { field: 'sets[0].base.m_p', reason: 'syntax', message: 'second' },
      { field: 'saturation', reason: 'count', message: 'too many' },
    ]);
    expect([...faults]).toEqual([['sets[0].base.m_p', 'first'], ['saturation', 'too many']]);
    expect(faultsByField(undefined).size).toBe(0);
  });
});

describe('what the replay in a browser answers the preview', () => {
  it('is the answer of the engine in shape, with a curve for each display and each set asked for', () => {
    const preview: HdrPreview = cannedPreview({ timeline: 't1', frame: 130, targets: [500, 300], scene: true,
      hdr: { vivid: { enabled: true, statistics: 'scene', curve: 'given', sets: [{ target: targetCode(500), base }, { target: SDR_TARGET }] } } });
    expect([preview.timeline, preview.frame, preview.basis, preview.valid]).toEqual(['t1', 130, 'scene', true]);
    expect(preview.scene).toMatchObject({ index: 1, from: 120, to: 240, drawn: 120 });
    expect(basisStatistics(preview)).toBe(preview.scene.statistics);
    expect(preview.statistics.maximum.nits).toBeCloseTo(1000, -1);
    expect(preview.axis.map(each => each.nits)).toEqual([0.01, 0.1, 1, 10, 100, 1000, 10000]);
    expect(preview.references.map(reference => reference.target)).toEqual([2771, targetCode(300)]);
    for (const reference of preview.references) {
      const points = reference.points!;
      expect(points).toHaveLength(17);
      expect([points[0].in, points[0].out]).toEqual([0, 0]);
      // The curve rises to the most of its display, at the light that the frame is corrected to.
      expect(points.at(-1)!.out).toBeCloseTo(reference.target! / 4095, 9);
      expect(points.at(-1)!.in).toBeCloseTo(reference.max_lum!.pq, 9);
      expect(points.every((point, at) => at === 0 || point.out > points[at - 1].out)).toBe(true);
    }
    expect(referenceOf(preview, 0)).toBe(preview.references[0]);
    // A set of HDR is drawn with the reference of its display; one for SDR is not.
    expect(preview.sets.map(set => [set.sdr, Array.isArray(set.points), set.reference !== undefined])).toEqual([[false, true, true], [true, false, false]]);
    expect(plotExtent(preview)).toBeGreaterThan(preview.statistics.maximum.pq);
    expect(plotExtent(preview)).toBeLessThanOrEqual(1);
    // Without the scene asked for, the curves are of the frame; without displays, there is no reference.
    const plain = cannedPreview({ timeline: 't1', frame: 0, hdr: { vivid: { enabled: true, statistics: 'scene' } } });
    expect([plain.basis, plain.references, plain.sets, plain.scene.statistics]).toEqual(['frame', [], [], undefined]);
    expect(basisStatistics(plain)).toBe(plain.statistics);
    expect(referenceOf(plain, 0)).toBeUndefined();
    expect(referenceOf(null, 0)).toBeUndefined();
  });
});

describe('the words of the panel', () => {
  it('names the feature as uncertified in each language, and says that the bitstream alone was checked', () => {
    const name = 'HDR Vivid metadata (uncertified)' as const;
    expect([vividEn[name], vividZh[name], vividJa[name]]).toEqual(['HDR Vivid metadata (uncertified)', 'HDR Vivid 元数据（未经认证）', 'HDR Vivid メタデータ（未認証）']);
    const note = 'Only the bitstream is checked here: no HDR Vivid display was used.' as const;
    expect(vividEn[note]).toBe(note);
    expect(vividZh[note]).toContain('码流');
    expect(vividJa[note]).toContain('ビットストリーム');
    // Every word has its Chinese and its Japanese, and none is left empty.
    for (const key of Object.keys(vividEn) as (keyof typeof vividEn)[]) {
      expect(vividZh[key].length, key).toBeGreaterThan(0);
      expect(vividJa[key].length, key).toBeGreaterThan(0);
    }
  });
});

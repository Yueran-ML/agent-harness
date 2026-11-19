/**
 * The geometry of the crop tool of the Photo page (`photo/crop.ts`): the box held to an aspect, moved and resized within the
 * canvas, made smaller as the photo is straightened so that it takes no empty corner, a line along a horizon made level, the
 * frame turned and flipped as it is seen, and what the engine is asked to draw.
 */
import { describe, expect, it } from 'vitest';
import { wholeFrame, type PhotoFrame, type PhotoRect } from '../src/studio/engine';
import {
  aspectPair, boxOf, clampAngle, cropOf, cropOverlay, cursorOf, fittedBox, flippedFrame, gripOf, inscribedBox, levelledAngle, movedBox,
  pictureOf, ratioOf, resizedBox, shownScale, swappedFor, turnedFrame, type Size,
} from '../src/studio/photo/crop';

const CANVAS: Size = { width: 6000, height: 4000 };
const box = (x: number, y: number, width: number, height: number): PhotoRect => ({ x, y, width, height });
const frame = (given: Partial<PhotoFrame> = {}): PhotoFrame => ({ ...wholeFrame(), ...given });
/** Whether the picture of `canvas`, turned by `angle` degrees about the middle, covers each corner of a box. */
const covered = (rect: PhotoRect, canvas: Size, angle: number) => {
  const turn = (angle * Math.PI) / 180;
  return [[rect.x, rect.y], [rect.x + rect.width, rect.y], [rect.x, rect.y + rect.height], [rect.x + rect.width, rect.y + rect.height]]
    .every(([x, y]) => {
      const [dx, dy] = [x - canvas.width / 2, y - canvas.height / 2];
      const along = dx * Math.cos(turn) + dy * Math.sin(turn);
      const across = -dx * Math.sin(turn) + dy * Math.cos(turn);
      return Math.abs(along) <= canvas.width / 2 + 1e-6 && Math.abs(across) <= canvas.height / 2 + 1e-6;
    });
};

describe('the crop box', () => {
  it('is the crop of the frame, or the whole canvas, and sets no crop where it is the whole canvas', () => {
    expect(boxOf(frame(), CANVAS)).toEqual(box(0, 0, 6000, 4000));
    expect(boxOf(frame({ crop: box(10, 20, 30, 40) }), CANVAS)).toEqual(box(10, 20, 30, 40));
    expect(cropOf(box(0, 0, 6000, 4000), CANVAS)).toBeNull();
    expect(cropOf(box(0, 0, 6000.0001, 3999.9999), CANVAS)).toBeNull();
    // Kept within the canvas, a pixel at least, to a thousandth of a pixel.
    expect(cropOf(box(-1e-9, 10.12345, 100, 0.2), CANVAS)).toEqual({ x: 0, y: 10.123, width: 100, height: 1 });
    expect(cropOf(box(5990, 3990, 50, 50), CANVAS)).toEqual({ x: 5990, y: 3990, width: 10, height: 10 });
  });

  it('is taken by a corner, a side, inside or not at all, as near as the reach', () => {
    const shown = box(1000, 1000, 2000, 1000);
    expect(gripOf(shown, [1000, 1000], 10)).toBe('nw');
    expect(gripOf(shown, [3005, 2008], 10)).toBe('se');
    expect(gripOf(shown, [2000, 995], 10)).toBe('n');
    expect(gripOf(shown, [992, 1500], 10)).toBe('w');
    expect(gripOf(shown, [3000, 1500], 10)).toBe('e');
    expect(gripOf(shown, [2000, 1500], 10)).toBe('inside');
    expect(gripOf(shown, [500, 1500], 10)).toBe('outside');
    expect(gripOf(shown, [2000, 2100], 10)).toBe('outside');
    expect(['inside', 'outside', 'e', 'n', 'se'].map(grip => cursorOf(grip as never, false))).toEqual(['move', 'arrow', 'resize_ew', 'resize_ns', 'crosshair']);
    expect(cursorOf('inside', true)).toBe('crosshair');
  });

  it('moves within the canvas', () => {
    expect(movedBox(box(1000, 1000, 2000, 1000), 500, -200, CANVAS)).toEqual(box(1500, 800, 2000, 1000));
    expect(movedBox(box(1000, 1000, 2000, 1000), 9000, -9000, CANVAS)).toEqual(box(4000, 0, 2000, 1000));
  });

  it('is resized freely by a corner or a side, within the canvas and no thinner than a few pixels', () => {
    const start = box(1000, 1000, 2000, 1000);
    expect(resizedBox(start, 'se', [4000, 2500], CANVAS, null)).toEqual(box(1000, 1000, 3000, 1500));
    expect(resizedBox(start, 'nw', [-50, 500], CANVAS, null)).toEqual(box(0, 500, 3000, 1500));
    expect(resizedBox(start, 'e', [7000, 9999], CANVAS, null)).toEqual(box(1000, 1000, 5000, 1000));
    expect(resizedBox(start, 'n', [0, 3000], CANVAS, null)).toEqual(box(1000, 1992, 2000, 8));
  });

  it('keeps its aspect when held to one: by a corner the opposite corner stays, by a side the opposite side and the middle', () => {
    const start = box(1000, 1000, 1500, 1000);
    // Along the axis that the pointer has gone further along.
    expect(resizedBox(start, 'se', [4000, 2000], CANVAS, 1.5)).toEqual(box(1000, 1000, 3000, 2000));
    expect(resizedBox(start, 'se', [2000, 3400], CANVAS, 1.5)).toEqual(box(1000, 1000, 3600, 2400));
    // No further than the canvas lets it.
    const far = resizedBox(start, 'se', [9000, 9000], CANVAS, 1.5);
    expect(far).toEqual(box(1000, 1000, 4500, 3000));
    const side = resizedBox(start, 'e', [3100, 0], CANVAS, 1.5);
    expect(side.x).toBe(1000);
    expect(side.width).toBeCloseTo(2100);
    expect(side.height).toBeCloseTo(1400);
    expect(side.y + side.height / 2).toBeCloseTo(1500);
    const top = resizedBox(start, 'n', [0, 500], CANVAS, 1.5);
    expect(top.y + top.height).toBeCloseTo(2000);
    expect(top.height).toBeCloseTo(1500);
    expect(top.x + top.width / 2).toBeCloseTo(1750);
  });

  it('takes the ratio of an aspect, turned to match the box, the original being the canvas’s', () => {
    expect(aspectPair('free', CANVAS, [5, 7])).toBeNull();
    expect(aspectPair('original', CANVAS, [5, 7])).toEqual([6000, 4000]);
    expect(aspectPair('4:5', CANVAS, [5, 7])).toEqual([4, 5]);
    expect(aspectPair('custom', CANVAS, [5, 7])).toEqual([5, 7]);
    expect(aspectPair('custom', CANVAS, [0, 7])).toBeNull();
    expect(ratioOf('16:9', CANVAS, [5, 7], false)).toBeCloseTo(16 / 9);
    expect(ratioOf('16:9', CANVAS, [5, 7], true)).toBeCloseTo(9 / 16);
    // A wide box takes 4:5 turned the other way round; a tall one as it is named.
    expect(swappedFor('4:5', CANVAS, [5, 7], box(0, 0, 600, 400))).toBe(true);
    expect(swappedFor('4:5', CANVAS, [5, 7], box(0, 0, 400, 600))).toBe(false);
    expect(swappedFor('1:1', CANVAS, [5, 7], box(0, 0, 400, 600))).toBe(false);
  });
});

describe('straightening', () => {
  it('crops to the largest box of a ratio that the turned picture covers, about the middle', () => {
    expect(inscribedBox(CANVAS, 0, 1)).toEqual(box(1000, 0, 4000, 4000));
    expect(inscribedBox(CANVAS, 0, null)).toEqual(box(0, 0, 6000, 4000));
    for (const angle of [-30, -5.71, 2, 45]) {
      const inside = inscribedBox(CANVAS, angle, 1.5);
      expect(inside.width / inside.height).toBeCloseTo(1.5);
      expect(covered(inside, CANVAS, angle)).toBe(true);
      // And no larger: a little more would take an empty corner.
      const more = { ...inside, x: inside.x - 3, y: inside.y - 2, width: inside.width + 6, height: inside.height + 4 };
      expect(covered(more, CANVAS, angle)).toBe(false);
    }
  });

  it('makes a crop smaller about its middle, keeping its shape, until the picture covers it', () => {
    // In the corner of the canvas, which the turned picture leaves empty.
    const crop = box(4000, 3000, 2000, 1000);
    expect(fittedBox(crop, CANVAS, 0)).toEqual(crop);
    expect(covered(crop, CANVAS, 10)).toBe(false);
    const fitted = fittedBox(crop, CANVAS, 10);
    expect(fitted.width / fitted.height).toBeCloseTo(2);
    expect(fitted.x + fitted.width / 2).toBeCloseTo(5000);
    expect(fitted.y + fitted.height / 2).toBeCloseTo(3500);
    expect(fitted.width).toBeLessThan(2000);
    expect(covered(fitted, CANVAS, 10)).toBe(true);
    // The whole canvas becomes the largest box of its shape.
    const whole = fittedBox(box(0, 0, 6000, 4000), CANVAS, -5.71);
    const largest = inscribedBox(CANVAS, -5.71, 1.5);
    expect(whole.width).toBeCloseTo(largest.width);
    expect(whole.x).toBeCloseTo(largest.x);
    // One whose middle the picture does not cover becomes the largest of its shape about the middle of the canvas.
    const corner = fittedBox(box(0, 0, 100, 100), CANVAS, 45);
    expect(corner).toEqual(inscribedBox(CANVAS, 45, 1));
  });

  it('makes a line drawn along a horizon level, or upright where it is nearer upright, within 45 degrees', () => {
    expect(levelledAngle([0, 0], [1000, 100], 0)).toBeCloseTo(-5.71, 2);
    expect(levelledAngle([1000, 100], [0, 0], 0)).toBeCloseTo(-5.71, 2);
    expect(levelledAngle([0, 0], [1000, -100], 2)).toBeCloseTo(7.71, 2);
    // Nearer upright: a line whose top leans right is turned back anticlockwise to stand, one whose top leans left clockwise.
    expect(levelledAngle([0, 1000], [100, 0], 0)).toBeCloseTo(-5.71, 2);
    expect(levelledAngle([0, 0], [100, 1000], 0)).toBeCloseTo(5.71, 2);
    expect(levelledAngle([0, 0], [1, 1], 0)).toBeNull();
    expect(levelledAngle([0, 0], [1000, 600], -20)).toBe(-45);
    expect([clampAngle(50), clampAngle(-0.004), clampAngle(Number.NaN), clampAngle(1.23456)]).toEqual([45, 0, 0, 1.23]);
  });
});

describe('turns and flips', () => {
  it('turn the frame as it is seen, the crop with the canvas and the flips changing places', () => {
    const cropped = frame({ crop: box(100, 200, 300, 400), angle: 3, flip_horizontal: true });
    const right = turnedFrame(cropped, CANVAS, 1);
    expect(right).toEqual({ crop: box(4000 - 200 - 400, 100, 400, 300), angle: 3, turns: 1, flip_horizontal: false, flip_vertical: true });
    // Turned back, it is as it was.
    expect(turnedFrame(right, { width: 4000, height: 6000 }, -1)).toEqual(cropped);
    expect(turnedFrame(frame({ turns: 0 }), CANVAS, -1).turns).toBe(3);
    expect(turnedFrame(frame(), CANVAS, 1).crop).toBeNull();
  });

  it('flip the frame as it is seen: the flip changed, the straightening the other way and the crop mirrored', () => {
    const cropped = frame({ crop: box(100, 200, 300, 400), angle: 3 });
    expect(flippedFrame(cropped, CANVAS, 'horizontal')).toEqual(frame({ crop: box(6000 - 100 - 300, 200, 300, 400), angle: -3, flip_horizontal: true }));
    expect(flippedFrame(cropped, CANVAS, 'vertical')).toEqual(frame({ crop: box(100, 4000 - 200 - 400, 300, 400), angle: -3, flip_vertical: true }));
    expect(flippedFrame(flippedFrame(cropped, CANVAS, 'vertical'), CANVAS, 'vertical')).toEqual(cropped);
    expect(flippedFrame(frame(), CANVAS, 'horizontal').angle).toBe(0);
  });
});

describe('what the engine draws of the crop tool', () => {
  it('is the box, its handles and the shade outside it, in pixels of the picture, with the thirds and a line while dragged', () => {
    const drawn = cropOverlay(box(1000, 500, 3000, 2000), [3000, 2000], 0.5, { active: null, thirds: false, line: null });
    expect(drawn.canvas).toEqual([3000, 2000]);
    expect(drawn.lines).toEqual([[[500, 250], [2000, 250], [2000, 1250], [500, 1250], [500, 250]]]);
    expect(drawn.shade).toEqual([500, 250, 1500, 1000]);
    expect(drawn.dots).toEqual([{ kind: 'key', at: [[500, 250], [1250, 250], [2000, 250], [2000, 750], [2000, 1250], [1250, 1250], [500, 1250], [500, 750]] }]);
    const dragged = cropOverlay(box(0, 0, 300, 300), [600, 400], 1, { active: 'se', thirds: true, line: [[0, 0], [10, 20]] });
    expect(dragged.lines).toHaveLength(1 + 4 + 1);
    expect(dragged.lines[1]).toEqual([[100, 0], [100, 300]]);
    expect(dragged.lines.at(-1)).toEqual([[0, 0], [10, 20]]);
    expect(dragged.dots).toEqual([
      { kind: 'key', at: [[0, 0], [150, 0], [300, 0], [300, 150], [150, 300], [0, 300], [0, 150]] },
      { kind: 'active', at: [[300, 300]] },
    ]);
  });

  it('is drawn over the picture that the view shows: the canvas, made 16384 long where it is longer', () => {
    expect(shownScale(CANVAS)).toBe(1);
    expect(pictureOf(CANVAS, 1)).toEqual([6000, 4000]);
    const long = { width: 40000, height: 3001 };
    expect(shownScale(long)).toBe(16384 / 40000);
    expect(pictureOf(long, shownScale(long))).toEqual([16384, Math.round(3001 * 16384 / 40000)]);
  });
});

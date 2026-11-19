import { MOST_PHOTO_ANGLE, type OverlayPoint, type PhotoFrame, type PhotoRect, type ViewOverlay } from '../engine';

/**
 * The geometry of the crop tool of the Photo page, worked out by the page and drawn by the engine (`view.overlay`), as the motion
 * path of the Edit page is. Everything is in pixels of the canvas that the crop is a rectangle of: the picture upright, turned by
 * its quarter turns, flipped and straightened (`PhotoFrame`), as the engine shows it uncropped (`viewer.photo` `uncropped`). The
 * view counts the pixels of that picture made `scale` times as large (1 unless it is longer than 16384), so what is drawn and what
 * the pointer says are multiplied and divided by it.
 */

/** A size in pixels. */
export interface Size { width: number; height: number }
/** A place in pixels of the canvas. */
export type Point = [x: number, y: number];
/** A handle of the crop box: a corner or the middle of a side, by the compass. */
export type Handle = 'nw' | 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w';
/** What the pointer presses: a handle, the box to move it, or the picture outside it. */
export type Grip = Handle | 'inside' | 'outside';
/** The longest side of a picture that a view shows (`geometry::MOST_SHOWN` of the engine). */
export const MOST_SHOWN = 16384;
/** How near a handle or a side the pointer may be to take it, in pixels of the screen. */
export const GRIP_PX = 10;
/** The shortest side that a crop is dragged to, in pixels of the canvas (or the canvas's own, where it is shorter). */
export const LEAST_SIDE = 8;
/** The handles, in the order that they are drawn. */
export const HANDLES: readonly Handle[] = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'];

/** The aspect ratios that a crop is held to, as Lightroom offers them; `original` is the canvas's, `custom` the user's own. */
export const ASPECTS = ['free', 'original', '1:1', '4:5', '3:2', '16:9', 'custom'] as const;
export type Aspect = (typeof ASPECTS)[number];
/** The two numbers of a ratio of an aspect as it is named, width first; none for `free`. */
export function aspectPair(aspect: Aspect, canvas: Size, custom: readonly [number, number]): [number, number] | null {
  switch (aspect) {
    case 'free': return null;
    case 'original': return [canvas.width, canvas.height];
    case 'custom': return custom[0] > 0 && custom[1] > 0 && Number.isFinite(custom[0] / custom[1]) ? [custom[0], custom[1]] : null;
    default: {
      const [width, height] = aspect.split(':').map(Number);
      return [width, height];
    }
  }
}
/** The width of a crop to its height for an aspect, turned the other way round where `swapped`; none where it is free. */
export function ratioOf(aspect: Aspect, canvas: Size, custom: readonly [number, number], swapped: boolean): number | null {
  const pair = aspectPair(aspect, canvas, custom);
  if (pair === null) return null;
  return swapped ? pair[1] / pair[0] : pair[0] / pair[1];
}
/** Whether an aspect is turned the other way round from how it is named, to match the box: a tall box takes a tall crop. */
export function swappedFor(aspect: Aspect, canvas: Size, custom: readonly [number, number], box: PhotoRect): boolean {
  const pair = aspectPair(aspect, canvas, custom);
  // A square box takes it as it is named.
  if (pair === null || pair[0] === pair[1] || box.width === box.height) return false;
  return (pair[0] > pair[1]) !== (box.width > box.height);
}

/** How many pixels of the picture the view shows to a pixel of the canvas: 1, unless it is longer than `MOST_SHOWN`. */
export function shownScale(canvas: Size): number {
  const long = Math.max(canvas.width, canvas.height, 1);
  return long <= MOST_SHOWN ? 1 : MOST_SHOWN / long;
}
/** The size of the picture that the view shows of the canvas, as the engine rounds it: what an overlay is drawn over. */
export function pictureOf(canvas: Size, scale: number): [number, number] {
  const side = (length: number) => Math.max(1, Math.round(length * scale));
  return [side(canvas.width), side(canvas.height)];
}

/** The whole canvas, as a rectangle. */
export function wholeRect(canvas: Size): PhotoRect {
  return { x: 0, y: 0, width: canvas.width, height: canvas.height };
}
/** The box of a frame: its crop, or the whole canvas where it has none. */
export function boxOf(frame: PhotoFrame, canvas: Size): PhotoRect {
  return frame.crop ?? wholeRect(canvas);
}
/**
 * The crop that a box sets: none where it is the whole canvas, else the box kept within the canvas, a pixel at least each way,
 * its numbers to a thousandth of a pixel.
 */
export function cropOf(box: PhotoRect, canvas: Size): PhotoRect | null {
  const tidy = (value: number) => Math.round(value * 1000) / 1000;
  const x = Math.min(Math.max(0, tidy(box.x)), Math.max(0, canvas.width - 1));
  const y = Math.min(Math.max(0, tidy(box.y)), Math.max(0, canvas.height - 1));
  const width = Math.max(1, Math.min(tidy(box.width), canvas.width - x));
  const height = Math.max(1, Math.min(tidy(box.height), canvas.height - y));
  const whole = x === 0 && y === 0 && Math.abs(width - canvas.width) < 1e-3 && Math.abs(height - canvas.height) < 1e-3;
  return whole ? null : { x, y, width, height };
}
/** An angle of straightening kept within what a frame takes, to a hundredth of a degree. */
export function clampAngle(angle: number): number {
  if (!Number.isFinite(angle)) return 0;
  const kept = Math.round(Math.min(MOST_PHOTO_ANGLE, Math.max(-MOST_PHOTO_ANGLE, angle)) * 100) / 100;
  return kept === 0 ? 0 : kept;
}

/** What the pointer at `at` takes of the box: a corner, a side, the box itself, or the picture outside it; `reach` in canvas pixels. */
export function gripOf(box: PhotoRect, at: Point, reach: number): Grip {
  const [x, y] = at;
  const right = box.x + box.width;
  const bottom = box.y + box.height;
  const across = y >= box.y - reach && y <= bottom + reach;
  const down = x >= box.x - reach && x <= right + reach;
  const west = across && Math.abs(x - box.x) <= reach;
  const east = across && Math.abs(x - right) <= reach;
  const north = down && Math.abs(y - box.y) <= reach;
  const south = down && Math.abs(y - bottom) <= reach;
  // A side nearer than its opposite wins where the box is thinner than the reach.
  const ew = west && east ? (Math.abs(x - box.x) <= Math.abs(x - right) ? 'w' : 'e') : west ? 'w' : east ? 'e' : '';
  const ns = north && south ? (Math.abs(y - box.y) <= Math.abs(y - bottom) ? 'n' : 's') : north ? 'n' : south ? 's' : '';
  if (ns !== '' || ew !== '') return `${ns}${ew}` as Handle;
  return x > box.x && x < right && y > box.y && y < bottom ? 'inside' : 'outside';
}

/** The box moved by `dx` and `dy`, kept within the canvas. */
export function movedBox(box: PhotoRect, dx: number, dy: number, canvas: Size): PhotoRect {
  return {
    ...box,
    x: Math.min(Math.max(0, box.x + dx), Math.max(0, canvas.width - box.width)),
    y: Math.min(Math.max(0, box.y + dy), Math.max(0, canvas.height - box.height)),
  };
}

/**
 * The box with a handle dragged to `at`, within the canvas, no side shorter than `LEAST_SIDE`. Held to `ratio` (width to height)
 * where there is one: a corner keeps the corner opposite it where it is and follows the pointer along the axis that it has gone
 * further along, a side keeps the side opposite it and stays about the middle of the other two.
 */
export function resizedBox(box: PhotoRect, handle: Handle, at: Point, canvas: Size, ratio: number | null): PhotoRect {
  const least = Math.min(LEAST_SIDE, canvas.width, canvas.height);
  const [px, py] = [Math.min(Math.max(0, at[0]), canvas.width), Math.min(Math.max(0, at[1]), canvas.height)];
  let left = box.x;
  let top = box.y;
  let right = box.x + box.width;
  let bottom = box.y + box.height;
  const west = handle.includes('w');
  const east = handle.includes('e');
  const north = handle.includes('n');
  const south = handle.includes('s');
  if (ratio === null || !(ratio > 0)) {
    if (west) left = Math.min(px, right - least);
    if (east) right = Math.max(px, left + least);
    if (north) top = Math.min(py, bottom - least);
    if (south) bottom = Math.max(py, top + least);
    return { x: left, y: top, width: right - left, height: bottom - top };
  }
  const leastWidth = Math.max(least, least * ratio);
  if ((west || east) && (north || south)) {
    // A corner: the opposite one stays.
    const ax = west ? right : left;
    const ay = north ? bottom : top;
    const room = Math.min(west ? ax : canvas.width - ax, (north ? ay : canvas.height - ay) * ratio);
    const wanted = Math.max(Math.abs(px - ax), Math.abs(py - ay) * ratio);
    const width = Math.max(Math.min(wanted, room), Math.min(leastWidth, room));
    const height = width / ratio;
    return { x: west ? ax - width : ax, y: north ? ay - height : ay, width, height };
  }
  if (west || east) {
    // A side: the opposite one stays, and the box stays about its middle the other way.
    const ax = west ? right : left;
    const middle = top + (bottom - top) / 2;
    const room = Math.min(west ? ax : canvas.width - ax, 2 * Math.min(middle, canvas.height - middle) * ratio);
    const width = Math.max(Math.min(Math.abs(px - ax), room), Math.min(leastWidth, room));
    const height = width / ratio;
    return { x: west ? ax - width : ax, y: middle - height / 2, width, height };
  }
  const ay = north ? bottom : top;
  const middle = left + (right - left) / 2;
  const room = Math.min(north ? ay : canvas.height - ay, (2 * Math.min(middle, canvas.width - middle)) / ratio);
  const height = Math.max(Math.min(Math.abs(py - ay), room), Math.min(leastWidth / ratio, room));
  const width = height * ratio;
  return { x: middle - width / 2, y: north ? ay - height : ay, width, height };
}

/**
 * The largest box of `ratio` (width to height) about the middle of the canvas that the picture, turned by `angle` degrees about
 * the middle, covers: no empty corner in it. With no ratio, the canvas's own.
 */
export function inscribedBox(canvas: Size, angle: number, ratio: number | null): PhotoRect {
  const r = ratio !== null && ratio > 0 ? ratio : canvas.width / canvas.height;
  const turn = (Math.abs(angle) * Math.PI) / 180;
  const [cos, sin] = [Math.cos(turn), Math.sin(turn)];
  let height = Math.min(canvas.width / (r * cos + sin), canvas.height / (r * sin + cos));
  let width = r * height;
  if (width > canvas.width) { width = canvas.width; height = width / r; }
  if (height > canvas.height) { height = canvas.height; width = height * r; }
  return { x: (canvas.width - width) / 2, y: (canvas.height - height) / 2, width, height };
}

/**
 * The box made smaller about its middle, keeping its shape, until the picture turned by `angle` degrees covers it and it lies in
 * the canvas: what straightening does to a crop, so that it takes no empty corner. One whose middle the picture does not cover
 * becomes the largest box of its shape about the middle of the canvas.
 */
export function fittedBox(box: PhotoRect, canvas: Size, angle: number): PhotoRect {
  const turn = (angle * Math.PI) / 180;
  const [cos, sin] = [Math.cos(turn), Math.sin(turn)];
  const middle: Point = [box.x + box.width / 2, box.y + box.height / 2];
  const from: Point = [middle[0] - canvas.width / 2, middle[1] - canvas.height / 2];
  // The axes of the picture as it is turned, and how far it reaches along each from the middle of the canvas.
  const axes: [number, number, number][] = [[cos, sin, canvas.width / 2], [-sin, cos, canvas.height / 2]];
  let most = 1;
  for (const [ax, ay, reach] of axes) {
    if (Math.abs(from[0] * ax + from[1] * ay) > reach + 1e-9) return inscribedBox(canvas, angle, box.width / box.height);
  }
  for (const kx of [-box.width / 2, box.width / 2]) {
    for (const ky of [-box.height / 2, box.height / 2]) {
      for (const [ax, ay, reach] of axes) {
        const centre = from[0] * ax + from[1] * ay;
        const toward = kx * ax + ky * ay;
        if (toward > 1e-12) most = Math.min(most, (reach - centre) / toward);
        else if (toward < -1e-12) most = Math.min(most, (-reach - centre) / toward);
      }
      // And within the canvas.
      if (kx > 0) most = Math.min(most, (canvas.width - middle[0]) / kx);
      else most = Math.min(most, middle[0] / -kx);
      if (ky > 0) most = Math.min(most, (canvas.height - middle[1]) / ky);
      else most = Math.min(most, middle[1] / -ky);
    }
  }
  most = Math.max(0, Math.min(1, most));
  const width = box.width * most;
  const height = box.height * most;
  if (width < 1 || height < 1) return inscribedBox(canvas, angle, box.width / box.height);
  return { x: middle[0] - width / 2, y: middle[1] - height / 2, width, height };
}

/**
 * The angle that makes a line drawn from `from` to `to` on the picture, as it is straightened by `angle`, level, or upright where it
 * is nearer upright: Lightroom's Straighten tool. None for a line too short to have a direction.
 */
export function levelledAngle(from: Point, to: Point, angle: number): number | null {
  const dx = to[0] - from[0];
  const dy = to[1] - from[1];
  if (Math.hypot(dx, dy) < 2) return null;
  // How far the line is turned clockwise from level, either way along it: −90 to 90.
  let tilt = (Math.atan2(dy, dx) * 180) / Math.PI;
  if (tilt > 90) tilt -= 180;
  else if (tilt <= -90) tilt += 180;
  const off = Math.abs(tilt) <= 45 ? tilt : tilt - 90 * Math.sign(tilt);
  return clampAngle(angle - off);
}

/**
 * The frame turned a quarter clockwise (`by` 1) or anticlockwise (−1) as it is seen: one more or one fewer quarter turn, its flips
 * changing places (a flip left for right, turned a quarter, is one top for bottom), its straightening as it was, and its crop
 * turned with the canvas, of `canvas` before the turn.
 */
export function turnedFrame(frame: PhotoFrame, canvas: Size, by: 1 | -1): PhotoFrame {
  const crop = frame.crop;
  const turned = crop === null ? null : by === 1
    ? { x: canvas.height - crop.y - crop.height, y: crop.x, width: crop.height, height: crop.width }
    : { x: crop.y, y: canvas.width - crop.x - crop.width, width: crop.height, height: crop.width };
  return {
    crop: turned, angle: frame.angle, turns: (frame.turns + by + 4) % 4,
    flip_horizontal: frame.flip_vertical, flip_vertical: frame.flip_horizontal,
  };
}

/** The frame flipped as it is seen, left for right or top for bottom: its flip changed, its straightening the other way, its crop mirrored. */
export function flippedFrame(frame: PhotoFrame, canvas: Size, axis: 'horizontal' | 'vertical'): PhotoFrame {
  const crop = frame.crop;
  const mirrored = crop === null ? null : axis === 'horizontal'
    ? { ...crop, x: canvas.width - crop.x - crop.width }
    : { ...crop, y: canvas.height - crop.y - crop.height };
  return {
    ...frame, crop: mirrored, angle: frame.angle === 0 ? 0 : -frame.angle,
    flip_horizontal: axis === 'horizontal' ? !frame.flip_horizontal : frame.flip_horizontal,
    flip_vertical: axis === 'vertical' ? !frame.flip_vertical : frame.flip_vertical,
  };
}

/** The canvas after a quarter turn: its sides change places. */
export function turnedCanvas(canvas: Size): Size {
  return { width: canvas.height, height: canvas.width };
}

/** Where each handle of a box is. */
export function handlePoints(box: PhotoRect): Record<Handle, Point> {
  const { x, y, width, height } = box;
  const [cx, cy, r, b] = [x + width / 2, y + height / 2, x + width, y + height];
  return { nw: [x, y], n: [cx, y], ne: [r, y], e: [r, cy], se: [r, b], s: [cx, b], sw: [x, b], w: [x, cy] };
}

/**
 * What the engine draws for the crop tool over the picture of `picture` pixels (`scale` of the canvas's): the box, its handles
 * (the one dragged marked), the picture outside it shaded, the thirds while it is dragged, and the line drawn along a horizon.
 */
export function cropOverlay(box: PhotoRect, picture: [number, number], scale: number, shown: {
  active: Handle | null; thirds: boolean; line: [Point, Point] | null;
}): ViewOverlay {
  const at = (x: number, y: number): OverlayPoint => [x * scale, y * scale];
  const { x, y, width, height } = box;
  const lines: OverlayPoint[][] = [[at(x, y), at(x + width, y), at(x + width, y + height), at(x, y + height), at(x, y)]];
  if (shown.thirds) {
    for (const third of [1, 2]) {
      lines.push([at(x + (width * third) / 3, y), at(x + (width * third) / 3, y + height)]);
      lines.push([at(x, y + (height * third) / 3), at(x + width, y + (height * third) / 3)]);
    }
  }
  if (shown.line !== null) lines.push([at(...shown.line[0]), at(...shown.line[1])]);
  const points = handlePoints(box);
  const keys = HANDLES.filter(handle => handle !== shown.active).map(handle => at(...points[handle]));
  const dots: ViewOverlay['dots'] = [{ kind: 'key', at: keys }];
  if (shown.active !== null) dots.push({ kind: 'active', at: [at(...points[shown.active])] });
  return { canvas: picture, lines, dots, shade: [x * scale, y * scale, width * scale, height * scale] };
}

/** The cursor that the view shows over what the pointer would take. */
export function cursorOf(grip: Grip, straightening: boolean): 'arrow' | 'crosshair' | 'move' | 'resize_ew' | 'resize_ns' {
  if (straightening) return 'crosshair';
  switch (grip) {
    case 'inside': return 'move';
    case 'e': case 'w': return 'resize_ew';
    case 'n': case 's': return 'resize_ns';
    case 'outside': return 'arrow';
    default: return 'crosshair';
  }
}

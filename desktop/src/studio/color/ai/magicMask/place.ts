/**
 * Where a point of the timeline monitor lies on the picture of the current clip's source, and the other way (video spec §2: points of
 * clicks are in shares of the **upright** picture, x right and y down), and which source frame of its media the clip shows at a frame
 * of the timeline. Pure.
 *
 * The engine lays a clip's picture as `compose/src/geometry.rs` says: the upright picture (its media's rotation done) fitted to the
 * canvas, its shape kept, in the middle; then moved by the clip's transform (shares of the canvas), made larger about its middle and
 * turned clockwise about it. A crop cuts the picture but does not move it. The page does the same sums the other way. What it does not
 * undo: the motion of an analysed stabilizer, which the engine works out of the clip's analysis, and a composition that moves the
 * picture (the Color page's AI nodes do nothing on a clip with a composition of its own, video spec §11.4).
 */
import type { Clip, Media, Rate, Transform, VideoFacts } from '../../../engine';
import { valueAt } from '../../../keyframes/value';
import { firstShowing, keyClockOf, keyRunsOf, shownKeyRange } from '../../keyFrames';

/** An affine map of the plane: (x, y) goes to (a x + b y + tx, c x + d y + ty). */
export interface Affine { a: number; b: number; c: number; d: number; tx: number; ty: number }
export type Point = readonly [x: number, y: number];

/** Where an affine map puts a point. */
export function applied(map: Affine, [x, y]: Point): [number, number] {
  return [map.a * x + map.b * y + map.tx, map.c * x + map.d * y + map.ty];
}

/** The map that takes the points back; none where the map flattens the plane (a clip made 0 times larger). */
export function inverted(map: Affine): Affine | null {
  const det = map.a * map.d - map.b * map.c;
  if (!Number.isFinite(det) || Math.abs(det) < 1e-12) return null;
  const [a, b, c, d] = [map.d / det, -map.b / det, -map.c / det, map.a / det];
  return { a, b, c, d, tx: -(a * map.tx + b * map.ty), ty: -(c * map.tx + d * map.ty) };
}

/** The size of a picture as it is shown upright: its sides swapped by a quarter turn (a rotation that is no multiple of 90 is none). */
export function uprightSize(video: Pick<VideoFacts, 'width' | 'height' | 'rotation'>): [number, number] {
  const turned = ((Math.round(video.rotation) % 360) + 360) % 360;
  return turned === 90 || turned === 270 ? [video.height, video.width] : [video.width, video.height];
}

/** The size of the frame that a picture of `shown` pixels is fitted into on a canvas: as large as it fits, its shape kept. */
export function fitted(canvas: Point, shown: Point): [number, number] {
  if (canvas[0] <= 0 || canvas[1] <= 0 || shown[0] <= 0 || shown[1] <= 0) return [0, 0];
  return canvas[0] * shown[1] <= canvas[1] * shown[0] ? [canvas[0], (shown[1] * canvas[0]) / shown[0]] : [(shown[0] * canvas[1]) / shown[1], canvas[1]];
}

/** How a clip's transform is at a frame: moved by shares of the canvas, made larger, turned clockwise in degrees. */
export interface Moved { x: number; y: number; scale: number; rotation: number }

/**
 * How the points of a frame of `frame` pixels, fitted into a canvas, are put on it: its middle to the middle of the canvas moved by
 * `x` and `y` shares of it, then made `scale` times larger and turned `rotation` degrees clockwise about its middle (`placement`).
 */
export function placement(canvas: Point, frame: Point, moved: Moved): Affine {
  const radians = (moved.rotation * Math.PI) / 180;
  const [sin, cos] = [Math.sin(radians), Math.cos(radians)];
  // With y down, a clockwise turn takes x towards y.
  const [a, b, c, d] = [moved.scale * cos, -moved.scale * sin, moved.scale * sin, moved.scale * cos];
  const middle = [canvas[0] / 2 + moved.x * canvas[0], canvas[1] / 2 + moved.y * canvas[1]];
  const [halfWidth, halfHeight] = [frame[0] / 2, frame[1] / 2];
  return { a, b, c, d, tx: middle[0] - (a * halfWidth + b * halfHeight), ty: middle[1] - (c * halfWidth + d * halfHeight) };
}

/** A clip's picture laid on a canvas at a frame: the canvas, the frame its picture is fitted into, and the maps between the two. */
export interface Placed { canvas: [number, number]; frame: [number, number]; toCanvas: Affine; toFrame: Affine }

/** Whether a clip is cut from media with a picture that it shows: what a Magic Mask may mask. */
export function maskable(clip: Clip, media: Media | null): media is Media {
  return clip.source.kind === 'media' && media !== null && media.id === clip.source.media && !!media.facts.video;
}

/** The transform of a clip at a frame of the timeline: each of its settings at the frame that its keys count (`keyClockOf`). */
export function movedAt(transform: Transform, keyFrame: number): Moved {
  return { x: valueAt(transform.x, keyFrame), y: valueAt(transform.y, keyFrame), scale: valueAt(transform.scale, keyFrame), rotation: valueAt(transform.rotation, keyFrame) };
}

/** Where the picture of a clip of media lies on a canvas at a frame of a timeline of `rate`; none where it cannot be laid there. */
export function placedAt(clip: Clip, media: Media, rate: Rate, canvas: Point, timelineFrame: number): Placed | null {
  const video = media.facts.video;
  if (!video) return null;
  const frame = fitted(canvas, uprightSize(video));
  if (frame[0] <= 0 || frame[1] <= 0) return null;
  const toCanvas = placement(canvas, frame, movedAt(clip.transform, keyClockOf(clip, rate, media)(timelineFrame)));
  const toFrame = inverted(toCanvas);
  return toFrame === null ? null : { canvas: [canvas[0], canvas[1]], frame, toCanvas, toFrame };
}

/** A point of the canvas (pixels, a pixel's centre at .5, as `view.pointer` tells it) in shares of the upright picture. */
export function sharesOf(placed: Placed, point: Point): [number, number] {
  const [x, y] = applied(placed.toFrame, point);
  return [x / placed.frame[0], y / placed.frame[1]];
}

/** A place in shares of the upright picture as a point of the canvas, where `view.overlay` draws it. */
export function canvasOf(placed: Placed, shares: Point): [number, number] {
  return applied(placed.toCanvas, [shares[0] * placed.frame[0], shares[1] * placed.frame[1]]);
}

/** The source frame of its media that a clip shows at a frame of the timeline: the picture's number at the media's rate; 0 of a still. */
export function sourceFrameOf(clip: Clip, media: Media, rate: Rate, timelineFrame: number): number {
  if (media.facts.video?.still) return 0;
  return keyClockOf(clip, rate, media)(timelineFrame);
}

/** The runs of the timeline along which the clock of a clip goes one way: each segment of its speed points, or the whole clip. */
function runsOf(clip: Clip): { first: number; last: number }[] {
  return keyRunsOf(clip) ?? [{ first: clip.start, last: clip.start + Math.max(clip.length, 1) - 1 }];
}

/** The first frame of the timeline at which a clip shows a source frame of its media; none where it shows it nowhere, or of a still. */
export function timelineFrameOf(clip: Clip, media: Media, rate: Rate, sourceFrame: number): number | null {
  if (media.facts.video?.still) return null;
  return firstShowing(keyClockOf(clip, rate, media), runsOf(clip), sourceFrame);
}

/** The least and the greatest source frame that a clip shows; 0 and 0 of a still. */
export function sourceRangeOf(clip: Clip, media: Media, rate: Rate): [number, number] {
  if (media.facts.video?.still) return [0, 0];
  const clock = keyClockOf(clip, rate, media);
  return shownKeyRange(clip, clock);
}

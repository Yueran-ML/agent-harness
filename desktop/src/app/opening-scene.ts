/**
 * The opening, drawn as it plays: on black, a thin beam of white light sweeps in from the
 * left, comes to rest on a prism of glass, and leaves it as a fan of soft spectral light. The prism
 * is the one of the icon (scripts/draw-icon.mjs), stood on its apex and turned a little.
 *
 * Where everything is at a time is worked out by `sceneAt`, apart from the drawing, so that it can
 * be tried; `drawOpening` draws it on a canvas.
 */

/** How long the scene plays, in seconds; it stands still at its last frame after that. */
export const OPENING_SECONDS = 5.2;
/** When the name and the way in come up, while the light is still settling. */
export const REVEAL_SECONDS = 3.4;

// The prism as the icon draws it, upright in a square of 1024 before it is turned over.
const A = [458, 300] as const;
const B = [248, 664] as const;
const C = [668, 664] as const;
const ENTRY = 0.56;
const BEAM_RISE = (-21 * Math.PI) / 180;
const FAN = [(12 * Math.PI) / 180, (40 * Math.PI) / 180] as const;
const TILT = (-9 * Math.PI) / 180;
const CENTRE = [(A[0] + B[0] + C[0]) / 3, (A[1] + B[1] + C[1]) / 3] as const;

/** The spectrum, from red, which the glass turns least, to violet, which it turns most. */
export const SPECTRUM: readonly (readonly [number, readonly [number, number, number]])[] = [
  [0, [255, 79, 109]], [0.17, [255, 140, 66]], [0.33, [255, 214, 90]], [0.5, [122, 230, 164]],
  [0.68, [69, 184, 255]], [0.85, [111, 108, 255]], [1, [179, 108, 255]],
];

export type Point = readonly [number, number];

const clamp01 = (v: number) => Math.min(1, Math.max(0, v));
/** Eased from 0 to 1 between two times. */
const ease = (from: number, to: number, time: number) => {
  const t = clamp01((time - from) / (to - from));
  return 1 - (1 - t) ** 3;
};
const smooth = (from: number, to: number, time: number) => {
  const t = clamp01((time - from) / (to - from));
  return t * t * (3 - 2 * t);
};

/** The colour of the spectrum at `t`, from 0 (red) to 1 (violet). */
export function spectrumAt(t: number): [number, number, number] {
  const v = clamp01(t);
  for (let i = 1; i < SPECTRUM.length; i++) {
    const [at, colour] = SPECTRUM[i];
    if (v <= at) {
      const [before, previous] = SPECTRUM[i - 1];
      const k = (v - before) / (at - before);
      return [0, 1, 2].map((c) => Math.round(previous[c] + (colour[c] - previous[c]) * k)) as [number, number, number];
    }
  }
  return [...SPECTRUM[SPECTRUM.length - 1][1]] as [number, number, number];
}

/** Where the prism and its light stand in a window of this size. */
export interface Layout {
  /** The corners of the prism. */
  prism: readonly [Point, Point, Point];
  /** Where the beam meets the glass, and where the light leaves it. */
  entry: Point;
  exit: Point;
  /** The direction the beam comes from (pointing back along it), and those of the red and the violet edges of the fan. */
  beamBack: number;
  fan: readonly [number, number];
  /** A length that reaches past every edge of the window from anywhere in it. */
  reach: number;
  /** How large the prism is drawn: the length, in pixels, of one unit of the icon's square. */
  unit: number;
}

export function layoutFor(width: number, height: number): Layout {
  const unit = Math.min(width, height * 1.25) / 1024 * 0.62;
  const centre: Point = [width * 0.47, height * 0.4];
  // Upright, then stood on its apex and turned, about its own middle.
  const [cos, sin] = [Math.cos(TILT), Math.sin(TILT)];
  const place = ([x, y]: readonly [number, number]): Point => {
    const [u, v] = [x - CENTRE[0], CENTRE[1] - y];
    return [centre[0] + (u * cos - v * sin) * unit, centre[1] + (u * sin + v * cos) * unit];
  };
  const along = (from: readonly [number, number], to: readonly [number, number]) =>
    [from[0] + (to[0] - from[0]) * ENTRY, from[1] + (to[1] - from[1]) * ENTRY] as const;
  // A direction of the upright prism as it is on the page: turned over, then turned.
  const turned = (angle: number) => Math.atan2(-Math.sin(angle) * cos + Math.cos(angle) * sin, Math.cos(angle) * cos + Math.sin(angle) * sin);
  return {
    prism: [place(A), place(B), place(C)],
    entry: place(along(A, B)),
    exit: place(along(A, C)),
    beamBack: turned(BEAM_RISE + Math.PI),
    fan: [turned(FAN[0]), turned(FAN[1])],
    reach: Math.hypot(width, height) * 1.2,
    unit,
  };
}

/** How the scene stands at a time: each a share from 0 to 1, but for the angle of the beam. */
export interface SceneState {
  /** How far the ground has come up out of black. */
  ground: number;
  /** How much of the beam there is, from its source to its head, and how bright it is. */
  beamLength: number;
  beamLight: number;
  /** How far, in radians, the beam is still turned from where it comes to rest. */
  beamSweep: number;
  /** How much the glass shows: faintly at first, fully once the light is in it. */
  glass: number;
  /** The light within the glass, and the flash where the beam first rests on it. */
  within: number;
  flash: number;
  /** How far the fan has opened, how far it reaches, and how bright it is. */
  fanOpen: number;
  fanReach: number;
  fanLight: number;
}

/** The scene at `time` seconds; past the end it is the last frame. */
export function sceneAt(time: number): SceneState {
  const t = Math.min(Math.max(time, 0), OPENING_SECONDS);
  const sweep = smooth(0.3, 2.05, t);
  return {
    ground: smooth(0, 0.9, t),
    beamLength: ease(0.35, 1.05, t),
    beamLight: smooth(0.35, 0.8, t),
    // From well above the glass down onto it, slowing as it comes to rest.
    beamSweep: 0.34 * (sweep - 1),
    glass: 0.35 * smooth(0.5, 1.4, t) + 0.65 * smooth(1.9, 2.5, t),
    within: smooth(2.0, 2.3, t),
    flash: Math.exp(-(((t - 2.1) / 0.28) ** 2)),
    fanOpen: ease(2.15, 3.6, t),
    fanReach: ease(2.15, 3.2, t),
    fanLight: smooth(2.15, 2.9, t) * (1 - 0.12 * smooth(3.6, 5.2, t)),
  };
}

const rgba = ([r, g, b]: readonly [number, number, number], a: number) => `rgba(${r}, ${g}, ${b}, ${a.toFixed(3)})`;
const WHITE = [247, 248, 255] as const;
const SILVER = [228, 232, 255] as const;
const ahead = (from: Point, angle: number, length: number): Point =>
  [from[0] + Math.cos(angle) * length, from[1] + Math.sin(angle) * length];

/** Where a ray first meets the prism, if it does: the length along it. */
export function hitPrism(from: Point, angle: number, prism: readonly [Point, Point, Point]): number | null {
  const [dx, dy] = [Math.cos(angle), Math.sin(angle)];
  let nearest: number | null = null;
  for (let i = 0; i < 3; i++) {
    const [a, b] = [prism[i], prism[(i + 1) % 3]];
    const [ex, ey] = [b[0] - a[0], b[1] - a[1]];
    const across = dx * ey - dy * ex;
    if (Math.abs(across) < 1e-9) continue;
    const along = ((a[0] - from[0]) * ey - (a[1] - from[1]) * ex) / across;
    const on = ((a[0] - from[0]) * dy - (a[1] - from[1]) * dx) / across;
    if (along > 0 && on >= 0 && on <= 1 && (nearest === null || along < nearest)) nearest = along;
  }
  return nearest;
}

/** A thin line of light with a soft glow about it, added to what is there. */
function lightLine(context: CanvasRenderingContext2D, from: Point, to: Point, unit: number, light: number) {
  context.save();
  context.globalCompositeOperation = 'lighter';
  context.lineCap = 'round';
  context.strokeStyle = rgba(WHITE, 0.95 * light);
  context.lineWidth = Math.max(1.3, 3 * unit);
  context.shadowColor = rgba([200, 205, 255], 0.9 * light);
  context.shadowBlur = Math.max(6, 18 * unit);
  context.beginPath();
  context.moveTo(from[0], from[1]);
  context.lineTo(to[0], to[1]);
  context.stroke();
  context.restore();
}

/** A soft round light, added to what is there. */
function bloom(context: CanvasRenderingContext2D, at: Point, radius: number, light: number) {
  if (light <= 0.001) return;
  context.save();
  context.globalCompositeOperation = 'lighter';
  const glow = context.createRadialGradient(at[0], at[1], 0, at[0], at[1], radius);
  glow.addColorStop(0, rgba(WHITE, 0.8 * light));
  glow.addColorStop(0.35, rgba(WHITE, 0.25 * light));
  glow.addColorStop(1, rgba(WHITE, 0));
  context.fillStyle = glow;
  context.fillRect(at[0] - radius, at[1] - radius, radius * 2, radius * 2);
  context.restore();
}

/** The canvas that the fan is drawn on before it is laid on the scene, one for each canvas of a scene. */
const fanLayers = new WeakMap<HTMLCanvasElement, HTMLCanvasElement>();
function fanLayerOf(canvas: HTMLCanvasElement | undefined): HTMLCanvasElement | null {
  if (!canvas || typeof document === 'undefined') return null;
  let layer = fanLayers.get(canvas);
  if (!layer) {
    layer = document.createElement('canvas');
    fanLayers.set(canvas, layer);
  }
  if (layer.width !== canvas.width) layer.width = canvas.width;
  if (layer.height !== canvas.height) layer.height = canvas.height;
  return layer;
}

/**
 * The fan of spectral light: a wedge coloured by its angle from the point where the light leaves the
 * glass, soft at its two edges and fading as it goes, drawn apart and laid on the scene as light.
 */
function drawFan(context: CanvasRenderingContext2D, layout: Layout, state: SceneState, scale: number) {
  const layer = fanLayerOf(context.canvas);
  const fan = layer?.getContext('2d');
  if (!layer || !fan) return;
  const { exit } = layout;
  const [red, violet] = layout.fan;
  const middle = (red + violet) / 2;
  const open = Math.max(state.fanOpen, 0.002);
  const angleOf = (t: number) => middle + (red + (violet - red) * t - middle) * open;
  // Past each edge the light fades out over a tenth of the fan's width.
  const soft = 0.12;
  const reach = layout.reach * state.fanReach;
  fan.setTransform(scale, 0, 0, scale, 0, 0);
  fan.globalCompositeOperation = 'source-over';
  fan.clearRect(0, 0, layer.width, layer.height);
  const [low, high] = [Math.min(angleOf(-soft), angleOf(1 + soft)), Math.max(angleOf(-soft), angleOf(1 + soft))];
  const start = low - 0.01;
  const conic = fan.createConicGradient(start, exit[0], exit[1]);
  const stops: [number, string][] = [];
  for (let i = 0; i <= 40; i++) {
    const t = -soft + ((1 + 2 * soft) * i) / 40;
    const edge = smooth(-soft, 0.03, t) * (1 - smooth(0.97, 1 + soft, t));
    stops.push([(angleOf(t) - start) / (2 * Math.PI), rgba(spectrumAt(t), edge)]);
  }
  for (const [offset, colour] of stops.sort(([a], [b]) => a - b)) conic.addColorStop(Math.min(1, Math.max(0, offset)), colour);
  fan.fillStyle = conic;
  fan.beginPath();
  fan.moveTo(exit[0], exit[1]);
  for (const angle of [low, high]) {
    const p = ahead(exit, angle, reach);
    fan.lineTo(p[0], p[1]);
  }
  fan.closePath();
  fan.fill();
  // Fading as it goes: from nothing at the glass, at once to its full light, then slowly away.
  fan.globalCompositeOperation = 'destination-in';
  const fade = fan.createRadialGradient(exit[0], exit[1], 0, exit[0], exit[1], Math.max(reach, 1));
  fade.addColorStop(0, 'rgba(0, 0, 0, 0)');
  fade.addColorStop(0.03, 'rgba(0, 0, 0, 1)');
  fade.addColorStop(0.45, 'rgba(0, 0, 0, 0.7)');
  fade.addColorStop(1, 'rgba(0, 0, 0, 0)');
  fan.fillStyle = fade;
  fan.fillRect(0, 0, layer.width / scale, layer.height / scale);

  context.save();
  context.setTransform(1, 0, 0, 1, 0, 0);
  context.globalCompositeOperation = 'source-over';
  context.globalAlpha = 0.72 * state.fanLight;
  context.drawImage(layer, 0, 0);
  // And a glow of the same light about it.
  context.globalCompositeOperation = 'lighter';
  context.globalAlpha = 0.35 * state.fanLight;
  context.filter = `blur(${Math.round(18 * scale * layout.unit)}px)`;
  context.drawImage(layer, 0, 0);
  context.restore();
}

/**
 * Draw the scene at `time` seconds on a canvas that shows `width` by `height` pixels of the page,
 * with `scale` pixels of the canvas to each of them.
 */
export function drawOpening(context: CanvasRenderingContext2D, width: number, height: number, time: number, scale = 1): void {
  const layout = layoutFor(width, height);
  const state = sceneAt(time);
  const { prism, entry, exit, unit } = layout;

  context.save();
  context.setTransform(scale, 0, 0, scale, 0, 0);
  context.globalCompositeOperation = 'source-over';
  context.globalAlpha = 1;
  // The ground: black, coming up into the near black of the icon, lighter about the glass.
  context.fillStyle = '#000000';
  context.fillRect(0, 0, width, height);
  context.globalAlpha = state.ground;
  const ground = context.createLinearGradient(0, 0, 0, height);
  ground.addColorStop(0, '#141414');
  ground.addColorStop(0.6, '#0a0a0a');
  ground.addColorStop(1, '#000000');
  context.fillStyle = ground;
  context.fillRect(0, 0, width, height);
  const lift = context.createRadialGradient(exit[0], exit[1], 0, exit[0], exit[1], Math.max(width, height) * 0.6);
  lift.addColorStop(0, 'rgba(40, 40, 44, 0.5)');
  lift.addColorStop(1, 'rgba(40, 40, 44, 0)');
  context.fillStyle = lift;
  context.fillRect(0, 0, width, height);
  context.globalAlpha = 1;

  if (state.fanLight > 0.001) drawFan(context, layout, state, scale);

  // The glass, over the light behind it: clear, a little silver toward its base.
  const outline = () => {
    context.beginPath();
    context.moveTo(prism[0][0], prism[0][1]);
    context.lineTo(prism[1][0], prism[1][1]);
    context.lineTo(prism[2][0], prism[2][1]);
    context.closePath();
  };
  if (state.glass > 0.001) {
    const base: Point = [(prism[1][0] + prism[2][0]) / 2, (prism[1][1] + prism[2][1]) / 2];
    const fill = context.createLinearGradient(prism[0][0], prism[0][1], base[0], base[1]);
    fill.addColorStop(0, rgba(SILVER, 0.04 * state.glass));
    fill.addColorStop(1, rgba(SILVER, 0.16 * state.glass));
    context.fillStyle = fill;
    outline();
    context.fill();
  }

  // The beam: from a source just off the left of the window, turning down onto the glass, cut where
  // it meets it.
  if (state.beamLight > 0.001) {
    const back = layout.beamBack;
    const toEdge = Math.cos(back) < -0.05 ? (entry[0] + width * 0.06) / -Math.cos(back) : layout.reach;
    const from = ahead(entry, back, toEdge);
    const angle = back + Math.PI + state.beamSweep;
    const hit = hitPrism(from, angle, prism);
    const length = layout.reach * 1.5 * state.beamLength;
    lightLine(context, from, ahead(from, angle, Math.min(length, hit ?? Infinity)), unit, state.beamLight);
    if (hit !== null && hit <= length) bloom(context, ahead(from, angle, hit), 26 * unit, 0.4 * state.beamLight);
  }

  // The light within the glass, and where it rests on it and leaves it.
  if (state.within > 0.001) {
    const head: Point = [entry[0] + (exit[0] - entry[0]) * state.within, entry[1] + (exit[1] - entry[1]) * state.within];
    lightLine(context, entry, head, unit * 0.8, 0.7 * state.within);
    bloom(context, exit, 30 * unit, 0.5 * state.within);
  }
  bloom(context, entry, 90 * unit, state.flash);
  bloom(context, entry, 26 * unit, 0.55 * state.within);

  // The edges of the glass: silver, and white where the light comes in.
  if (state.glass > 0.001) {
    context.globalCompositeOperation = 'source-over';
    context.lineJoin = 'miter';
    context.lineWidth = Math.max(1.2, 3.4 * unit);
    context.strokeStyle = rgba(SILVER, 0.8 * state.glass);
    outline();
    context.stroke();
    context.strokeStyle = rgba(WHITE, 0.95 * state.glass);
    context.beginPath();
    context.moveTo(prism[0][0], prism[0][1]);
    context.lineTo(prism[1][0], prism[1][1]);
    context.stroke();
  }
  context.restore();
}

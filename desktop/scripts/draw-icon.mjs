// Draw the icon of Clavilux: a prism of clear glass on a rounded square of deep indigo, a thin white
// beam that enters it, and a fan of soft spectral light that leaves it. A clavilux was Thomas
// Wilfred's light organ, which played coloured light; the icon is drawn here from shapes, so that the
// repository keeps no picture of it: the preparation of the assets draws it into `public/` for every
// build, with the small sizes drawn at their own size rather than shrunk from the large one.
//
// Usage: node scripts/draw-icon.mjs [folder]   (public of the desktop folder by default)
//        node scripts/draw-icon.mjs --svg [file]   (the SVG of the same mark, printed or written to the file;
//                                                   npm run assets:svg writes docs/assets/clavilux-icon.svg)
import { mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { deflateSync } from 'node:zlib';

const here = path.dirname(fileURLToPath(import.meta.url));

/** The file of the large icon, and the sizes drawn beside it in `icons/`, for the systems' icon files. */
export const ICON_FILE = 'clavilux-icon.png';
export const ICON_SIZES = [16, 24, 32, 48, 64, 128, 256, 512, 1024];
export const iconFileOf = (size) => `icons/clavilux-${size}.png`;

// The mark is laid out on a square of 1024 units.
const D = 1024;
const MID = D / 2;
// The prism is drawn upright below and stood on its apex on the page, so that the light it lets out
// rises; the whole mark is then turned a little, so that the beam comes in nearly level.
const TILT = (-9 * Math.PI) / 180;

// The prism, upright before the turn: its apex and the two ends of its base.
const A = [458, 300];
const B = [248, 664];
const C = [668, 664];
// Where the beam meets the left face, and where the light leaves by the right face, a little more
// than half way down each: within the glass the light runs level with the base.
const ENTRY = 0.56;
const P = [A[0] + (B[0] - A[0]) * ENTRY, A[1] + (B[1] - A[1]) * ENTRY];
const Q = [A[0] + (C[0] - A[0]) * ENTRY, A[1] + (C[1] - A[1]) * ENTRY];
// The beam comes from far off, rising at this angle; the fan leaves falling, red least and violet most.
const BEAM_RISE = (-21 * Math.PI) / 180;
const FAN = [(12 * Math.PI) / 180, (40 * Math.PI) / 180];

// The colours, as sRGB.
const hex = (text) => [1, 3, 5].map((at) => Number.parseInt(text.slice(at, at + 2), 16) / 255);
const INDIGO_TOP = hex('#2c2a78');
const INDIGO_MID = hex('#1a1752');
const INDIGO_DEEP = hex('#0b0a2b');
const SILVER = hex('#e4e8ff');
const WHITE = hex('#f7f8ff');
/** The spectrum, from red, which the glass turns least, to violet, which it turns most. */
export const SPECTRUM = [
  [0.0, '#ff4f6d'], [0.17, '#ff8c42'], [0.33, '#ffd65a'], [0.5, '#7ae6a4'],
  [0.68, '#45b8ff'], [0.85, '#6f6cff'], [1.0, '#b36cff'],
];
const SPECTRUM_RGB = SPECTRUM.map(([at, colour]) => [at, hex(colour).map(toLinear)]);

function toLinear(c) {
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}
function toSrgb(c) {
  const v = Math.min(1, Math.max(0, c));
  return v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055;
}
const lin = (rgb) => rgb.map(toLinear);
const LIN = {
  top: lin(INDIGO_TOP), mid: lin(INDIGO_MID), deep: lin(INDIGO_DEEP), silver: lin(SILVER), white: lin(WHITE),
};

/** The length of a vector: Math.hypot, which is slow, called millions of times. */
const norm = (x, y) => Math.sqrt(x * x + y * y);
const clamp01 = (v) => Math.min(1, Math.max(0, v));
const smooth = (e0, e1, v) => {
  const t = clamp01((v - e0) / (e1 - e0));
  return t * t * (3 - 2 * t);
};
const mix = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];

/** The colour of the spectrum at `t`, from 0 (red) to 1 (violet), in linear light. */
function spectrumAt(t) {
  const v = clamp01(t);
  for (let i = 1; i < SPECTRUM_RGB.length; i++) {
    const [at, colour] = SPECTRUM_RGB[i];
    if (v <= at) {
      const [before, previous] = SPECTRUM_RGB[i - 1];
      return mix(previous, colour, smooth(0, 1, (v - before) / (at - before)));
    }
  }
  return SPECTRUM_RGB.at(-1)[1];
}

/** How far a point is from the segment from `a` to `b`, and how far along it, from 0 to 1. */
function fromSegment(x, y, a, b) {
  const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
  const along = clamp01(((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy));
  return [norm(x - a[0] - dx * along, y - a[1] - dy * along), along];
}

/** How far inside the prism a point is: the least distance to its three faces, below 0 outside. */
function insidePrism(x, y) {
  let outside = -Infinity;
  for (const [a, b] of [[A, B], [B, C], [C, A]]) {
    const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
    const length = norm(dx, dy);
    // The faces go round the prism against the clock on the page, so the outside is on the left of each.
    outside = Math.max(outside, ((x - a[0]) * -dy + (y - a[1]) * dx) / length);
  }
  return -outside;
}

/** How far a point is inside the rounded square, below 0 outside. */
function insideSquare(x, y, margin, radius) {
  const half = MID - margin;
  const qx = Math.abs(x - MID) - (half - radius);
  const qy = Math.abs(y - MID) - (half - radius);
  const outside = norm(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - radius;
  return -outside;
}

// Where the mark stands in the square, before it is turned over.
const SHIFT = [30, 50];
const BEAM_FROM = [P[0] - Math.cos(BEAM_RISE) * 900, P[1] - Math.sin(BEAM_RISE) * 900];

/**
 * How the icon is drawn at a size: the margin and corner of the square, and the least width, in
 * pixels, of the beam and of the edges of the glass, so that they still show at 16 pixels.
 */
function lookAt(size) {
  const pixel = D / size;
  const small = size <= 48;
  return {
    margin: small ? pixel * 0.5 : 64,
    radius: small ? 190 : 196,
    zoom: size <= 32 ? 1.16 : small ? 1.08 : 1,
    beam: Math.max(7, pixel * 0.5),
    edge: Math.max(5.5, pixel * (small ? 0.7 : 0.5)),
    // Small, the glass is left nearly clear and its bevel undrawn, so that its edges read as a triangle.
    tint: small ? 0.45 : 1,
    bevel: !small,
    pixel,
  };
}

/** The colour at a point of the square of 1024, in linear light, with how much of it shows. */
function shade(px, py, look) {
  const body = insideSquare(px, py, look.margin, look.radius);
  if (body < 0) return null;
  // Into the frame of the upright prism: undo the zoom, then the turn.
  const zx = MID + (px - MID) / look.zoom;
  const zy = MID + (py - MID) / look.zoom;
  const cos = Math.cos(-TILT);
  const sin = Math.sin(-TILT);
  const x = MID + (zx - MID) * cos - (zy - MID) * sin + SHIFT[0];
  const y = D - (MID + (zx - MID) * sin + (zy - MID) * cos) + SHIFT[1];

  // The ground: deep indigo, lighter where the light is and toward the top of the square.
  const down = clamp01((py - look.margin) / (D - 2 * look.margin));
  let colour = down < 0.5 ? mix(LIN.top, LIN.mid, down * 2) : mix(LIN.mid, LIN.deep, (down - 0.5) * 2);
  const nearLight = norm(x - Q[0], y - Q[1] - 30) / 520;
  colour = mix(colour, LIN.top, 0.55 * (1 - smooth(0, 1, nearLight)));

  // The fan of spectral light, from where it leaves the glass.
  const [fx, fy] = [x - Q[0], y - Q[1]];
  const reach = norm(fx, fy);
  const depth = insidePrism(x, y);
  if (fx > 0 && depth < 0) {
    const angle = Math.atan2(fy, fx);
    const t = (angle - FAN[0]) / (FAN[1] - FAN[0]);
    const within = smooth(-0.07, 0.03, t) * (1 - smooth(0.93, 1.08, t));
    const halo = Math.exp(-(((t - 0.5) / 0.75) ** 2)) * 0.16;
    const strength = (within * 0.92 + halo) * smooth(0, 70, reach) * (1 - 0.3 * clamp01(reach / 520));
    const light = spectrumAt(t);
    colour = colour.map((c, i) => c + light[i] * strength);
  }

  // The glass: clear, silver toward its base and thinning toward its apex, with a sheen across it
  // and a bevel inside its edge.
  if (depth >= 0) {
    const height = clamp01((y - A[1]) / (B[1] - A[1]));
    colour = mix(colour, LIN.silver, (0.1 + 0.12 * height) * look.tint);
    const across = (x - A[0]) * 0.8 + (y - A[1]) * 0.6;
    colour = mix(colour, LIN.white, 0.13 * look.tint * Math.exp(-(((across - 250) / 70) ** 2)));
    const bevel = depth - look.edge - 16;
    if (look.bevel && bevel > 0 && bevel < look.edge * 0.6) colour = mix(colour, LIN.silver, 0.14);
    // A cool light along the left face, where the beam comes in.
    const [fromLeft] = fromSegment(x, y, A, B);
    colour = mix(colour, LIN.white, 0.18 * look.tint * (1 - smooth(0, 90, fromLeft)));
    // The light within the glass, white turning to colour as it goes.
    const [d, along] = fromSegment(x, y, P, Q);
    const core = d < look.beam * 0.8 ? 0.75 : 0;
    const glow = Math.exp(-((d / 26) ** 2)) * 0.3;
    const within = mix(LIN.white, spectrumAt(0.45), along * 0.6);
    colour = colour.map((c, i) => c + within[i] * (core + glow));
  }

  // The beam, thin and white, with a soft glow about it, fading in from far off.
  const [d, along] = fromSegment(x, y, BEAM_FROM, P);
  if (d < 110) {
    const fade = smooth(0.2, 0.7, along);
    const core = d < look.beam ? fade : 0;
    const glow = Math.exp(-((d / 18) ** 2)) * 0.12 * fade;
    colour = colour.map((c, i) => c * (1 - core) + LIN.white[i] * Math.min(1, core + glow));
  }

  // The edges of the glass: crisp and silver, brightest at the left face.
  if (depth >= -look.edge * 0.5 && depth < look.edge * 0.5) {
    const [fromLeft] = fromSegment(x, y, A, B);
    colour = mix(colour, fromLeft < look.edge ? LIN.white : LIN.silver, fromLeft < look.edge ? 0.97 : 0.82);
  }

  // Where the light meets the glass, a small bloom.
  for (const [point, size] of [[P, 22], [Q, 20]]) {
    const near = norm(x - point[0], y - point[1]) / size;
    if (near > 3.5) continue;
    const bloom = Math.exp(-(near ** 2)) * 0.5;
    colour = colour.map((c, i) => c + LIN.white[i] * bloom);
  }

  // A fine light line just inside the top of the square, as glass catches light at its rim.
  const rim = body < look.pixel * 1.2 && py < MID ? 0.1 * (1 - py / MID) : 0;
  colour = mix(colour, LIN.white, rim);
  return colour;
}

/**
 * The light of the icon at a size: for each pixel, its colour in linear light times how much of the
 * pixel the square covers, and that cover; each the mean of a grid of samples inside the pixel.
 */
function lightOf(size) {
  const look = lookAt(size);
  const grid = size >= 1024 ? 3 : Math.max(4, Math.ceil(64 / size));
  const light = new Float32Array(size * size * 4);
  const step = D / size;
  const samples = grid * grid;
  for (let py = 0; py < size; py++) {
    for (let px = 0; px < size; px++) {
      const at = (py * size + px) * 4;
      for (let sy = 0; sy < grid; sy++) {
        for (let sx = 0; sx < grid; sx++) {
          const colour = shade((px + (sx + 0.5) / grid) * step, (py + (sy + 0.5) / grid) * step, look);
          if (!colour) continue;
          light[at] += colour[0] / samples;
          light[at + 1] += colour[1] / samples;
          light[at + 2] += colour[2] / samples;
          light[at + 3] += 1 / samples;
        }
      }
    }
  }
  return light;
}

/** The light of a size from that of twice the size: each pixel the mean of the four it covers. */
function halved(light, size) {
  const half = size / 2;
  const out = new Float32Array(half * half * 4);
  for (let y = 0; y < half; y++) {
    for (let x = 0; x < half; x++) {
      for (let c = 0; c < 4; c++) {
        const at = (dy, dx) => light[((2 * y + dy) * size + 2 * x + dx) * 4 + c];
        out[(y * half + x) * 4 + c] = (at(0, 0) + at(0, 1) + at(1, 0) + at(1, 1)) / 4;
      }
    }
  }
  return out;
}

/** Light as RGBA bytes of sRGB. */
function bytesOf(light, size) {
  const data = Buffer.alloc(size * size * 4);
  for (let at = 0; at < data.length; at += 4) {
    const cover = light[at + 3];
    if (cover <= 0) continue;
    for (let c = 0; c < 3; c++) data[at + c] = Math.round(toSrgb(light[at + c] / cover) * 255);
    data[at + 3] = Math.round(Math.min(1, cover) * 255);
  }
  return { width: size, height: size, data };
}

/**
 * The icon at every size, as RGBA bytes, by size. The sizes of 64 pixels and more are the large
 * icon halved and halved again; the small ones are drawn at their own size, with their own look.
 */
export function drawIconSizes(sizes = ICON_SIZES) {
  const drawn = new Map();
  let light = sizes.some((size) => size >= 64) ? lightOf(1024) : null;
  for (let size = 1024; light && size >= 64; size /= 2) {
    if (sizes.includes(size)) drawn.set(size, bytesOf(light, size));
    if (size > 64) light = halved(light, size);
  }
  for (const size of sizes) if (!drawn.has(size)) drawn.set(size, bytesOf(lightOf(size), size));
  return drawn;
}

/** A point of the upright prism, where it stands in the square of 1024 (the turn of `shade`, undone). */
function onPage([x, y]) {
  const [u, v] = [x - SHIFT[0] - MID, MID + SHIFT[1] - y];
  const [cos, sin] = [Math.cos(TILT), Math.sin(TILT)];
  return [MID + u * cos - v * sin, MID + u * sin + v * cos];
}
const at = (point) => point.map((v) => Number(v.toFixed(1))).join(' ');
/** A point as two attributes of an element of SVG. */
const attrs = (x, y, point) => `${x}="${Number(point[0].toFixed(1))}" ${y}="${Number(point[1].toFixed(1))}"`;
const away = (from, angle, length) => [from[0] + Math.cos(angle) * length, from[1] + Math.sin(angle) * length];

/**
 * The same mark as an SVG, for pages that show the project: the shapes of the PNG, with gradients
 * and blurs in place of its light, at 1024 by 1024.
 */
export function svgIcon() {
  const [a, b, c, p, q] = [A, B, C, P, Q].map(onPage);
  const from = onPage(away(P, BEAM_RISE + Math.PI, 700));
  const fan = (spread, length) => [Q, away(Q, FAN[0] - spread, length), away(Q, FAN[1] + spread, length)].map(onPage);
  // Across the fan, from its red edge to its violet edge, at the middle of its length.
  const [red, violet] = [away(Q, FAN[0], 380), away(Q, FAN[1], 380)].map(onPage);
  const reach = onPage(away(Q, (FAN[0] + FAN[1]) / 2, 520));
  // The bevel: the prism made smaller about the centre of its inner circle.
  const sides = [norm(b[0] - c[0], b[1] - c[1]), norm(a[0] - c[0], a[1] - c[1]), norm(a[0] - b[0], a[1] - b[1])];
  const round = sides[0] + sides[1] + sides[2];
  const centre = [0, 1].map((i) => (sides[0] * a[i] + sides[1] * b[i] + sides[2] * c[i]) / round);
  const s = (round / 2);
  const inner = Math.sqrt(((s - sides[0]) * (s - sides[1]) * (s - sides[2])) / s);
  const scale = (inner - 26) / inner;
  const bevel = [a, b, c].map((point) => [0, 1].map((i) => centre[i] + (point[i] - centre[i]) * scale));
  const stops = SPECTRUM.map(([offset, colour]) => `<stop offset="${offset}" stop-color="${colour}"/>`).join('');
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024">
  <title>Clavilux</title>
  <defs>
    <clipPath id="square"><rect x="64" y="64" width="896" height="896" rx="196"/></clipPath>
    <linearGradient id="ground" x1="0" y1="64" x2="0" y2="960" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#2c2a78"/><stop offset="0.5" stop-color="#1a1752"/><stop offset="1" stop-color="#0b0a2b"/>
    </linearGradient>
    <radialGradient id="lift" cx="${q[0].toFixed(1)}" cy="${(q[1] - 30).toFixed(1)}" r="520" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#2c2a78" stop-opacity="0.75"/><stop offset="1" stop-color="#2c2a78" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="spectrum" ${attrs('x1', 'y1', red)} ${attrs('x2', 'y2', violet)} gradientUnits="userSpaceOnUse">${stops}</linearGradient>
    <linearGradient id="reach" ${attrs('x1', 'y1', q)} ${attrs('x2', 'y2', reach)} gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#fff" stop-opacity="0.35"/><stop offset="0.15" stop-color="#fff" stop-opacity="1"/><stop offset="1" stop-color="#fff" stop-opacity="0.7"/>
    </linearGradient>
    <mask id="fade" maskUnits="userSpaceOnUse" x="0" y="0" width="1024" height="1024"><rect width="1024" height="1024" fill="url(#reach)"/></mask>
    <linearGradient id="beam" ${attrs('x1', 'y1', from)} ${attrs('x2', 'y2', p)} gradientUnits="userSpaceOnUse">
      <stop offset="0.2" stop-color="#f7f8ff" stop-opacity="0"/><stop offset="0.7" stop-color="#f7f8ff"/>
    </linearGradient>
    <linearGradient id="glass" ${attrs('x1', 'y1', a)} x2="${((b[0] + c[0]) / 2).toFixed(1)}" y2="${((b[1] + c[1]) / 2).toFixed(1)}" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#e4e8ff" stop-opacity="0.12"/><stop offset="1" stop-color="#e4e8ff" stop-opacity="0.3"/>
    </linearGradient>
    <radialGradient id="bloom"><stop offset="0" stop-color="#fff" stop-opacity="0.7"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient>
    <filter id="soft" filterUnits="userSpaceOnUse" x="0" y="0" width="1024" height="1024"><feGaussianBlur stdDeviation="7"/></filter>
    <filter id="haze" filterUnits="userSpaceOnUse" x="0" y="0" width="1024" height="1024"><feGaussianBlur stdDeviation="40"/></filter>
    <filter id="glow" filterUnits="userSpaceOnUse" x="0" y="0" width="1024" height="1024"><feGaussianBlur stdDeviation="12"/></filter>
  </defs>
  <g clip-path="url(#square)">
    <rect width="1024" height="1024" fill="url(#ground)"/>
    <rect width="1024" height="1024" fill="url(#lift)"/>
    <g mask="url(#fade)">
      <polygon points="${fan(0.2, 900).map(at).join(' ')}" fill="url(#spectrum)" opacity="0.22" filter="url(#haze)"/>
      <polygon points="${fan(0, 900).map(at).join(' ')}" fill="url(#spectrum)" opacity="0.92" filter="url(#soft)"/>
    </g>
    <polygon points="${[a, b, c].map(at).join(' ')}" fill="url(#glass)"/>
    <polygon points="${bevel.map(at).join(' ')}" fill="none" stroke="#e4e8ff" stroke-opacity="0.16" stroke-width="4"/>
    <line ${attrs('x1', 'y1', p)} ${attrs('x2', 'y2', q)} stroke="#f7f8ff" stroke-width="22" stroke-opacity="0.35" filter="url(#glow)"/>
    <line ${attrs('x1', 'y1', p)} ${attrs('x2', 'y2', q)} stroke="#f7f8ff" stroke-width="11" stroke-opacity="0.8"/>
    <line ${attrs('x1', 'y1', from)} ${attrs('x2', 'y2', p)} stroke="url(#beam)" stroke-width="30" stroke-opacity="0.3" filter="url(#glow)"/>
    <line ${attrs('x1', 'y1', from)} ${attrs('x2', 'y2', p)} stroke="url(#beam)" stroke-width="14"/>
    <polygon points="${[a, b, c].map(at).join(' ')}" fill="none" stroke="#e4e8ff" stroke-opacity="0.85" stroke-width="11" stroke-linejoin="miter"/>
    <line ${attrs('x1', 'y1', a)} ${attrs('x2', 'y2', b)} stroke="#f7f8ff" stroke-width="11"/>
    <circle ${attrs('cx', 'cy', p)} r="26" fill="url(#bloom)"/>
    <circle ${attrs('cx', 'cy', q)} r="22" fill="url(#bloom)"/>
  </g>
</svg>
`;
}

const CRC = new Uint32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function crc32(bytes) {
  let c = 0xffffffff;
  for (const byte of bytes) c = CRC[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
function chunk(type, body) {
  const head = Buffer.alloc(8);
  head.writeUInt32BE(body.length, 0);
  head.write(type, 4, 'ascii');
  const tail = Buffer.alloc(4);
  tail.writeUInt32BE(crc32(Buffer.concat([head.subarray(4), body])), 0);
  return Buffer.concat([head, body, tail]);
}
/** A picture as a PNG: eight bits for each of red, green, blue and how much shows. */
export function png({ width, height, data }) {
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, 6, 0, 0, 0], 8);
  const rows = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y++) data.copy(rows, y * (width * 4 + 1) + 1, y * width * 4, (y + 1) * width * 4);
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', header), chunk('IDAT', deflateSync(rows, { level: 9 })), chunk('IEND', Buffer.alloc(0)),
  ]);
}

/** Draw the icon into `out`: the large one, and every size in `icons/`. Return the files written. */
export function drawIcons(out) {
  mkdirSync(path.join(out, 'icons'), { recursive: true });
  const written = [];
  for (const [size, picture] of [...drawIconSizes()].sort(([a], [b]) => a - b)) {
    const file = png(picture);
    writeFileSync(path.join(out, iconFileOf(size)), file);
    written.push(iconFileOf(size));
    if (size === 1024) {
      writeFileSync(path.join(out, ICON_FILE), file);
      written.push(ICON_FILE);
    }
  }
  return written;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url) && process.argv[2] === '--svg') {
  // The SVG that the READMEs show is kept in docs/assets, and written again by this when the mark changes.
  if (process.argv[3]) writeFileSync(path.resolve(process.argv[3]), svgIcon());
  else process.stdout.write(svgIcon());
} else if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const out = path.resolve(process.argv[2] ?? path.join(here, '..', 'public'));
  console.log(`Drew ${drawIcons(out).join(', ')} in ${out}.`);
}

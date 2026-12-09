/**
 * The icon, as scripts/draw-icon.mjs draws it: a rounded square that is clear outside, the glass and
 * the fan of the spectrum still there at 16 pixels, and the SVG kept for the READMEs the same mark.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { drawIconSizes, png, svgIcon } from '../scripts/draw-icon.mjs';

const repository = path.resolve(fileURLToPath(new URL('.', import.meta.url)), '..', '..');
type Picture = { width: number; height: number; data: Buffer };

const pixel = (picture: Picture, x: number, y: number) => [...picture.data.subarray((y * picture.width + x) * 4, (y * picture.width + x) * 4 + 4)];
/** How far a colour is from grey: the spread of its channels. */
const chroma = ([r, g, b]: number[]) => Math.max(r, g, b) - Math.min(r, g, b);

describe('the icon at the small sizes', () => {
  const drawn = drawIconSizes([16, 32]) as Map<number, Picture>;

  it.each([16, 32])('is a rounded square of black at %i pixels, clear at its corners', (size) => {
    const picture = drawn.get(size)!;
    expect([picture.width, picture.height]).toEqual([size, size]);
    expect(pixel(picture, 0, 0)[3]).toBe(0);
    expect(pixel(picture, size - 1, size - 1)[3]).toBe(0);
    // Below the glass, on the left: black, without a hue, and nothing shows through.
    const ground = pixel(picture, Math.round(size * 0.2), Math.round(size * 0.85));
    expect(ground[3]).toBe(255);
    expect(Math.max(ground[0], ground[1], ground[2])).toBeLessThan(40);
    expect(chroma(ground.slice(0, 3))).toBeLessThan(8);
  });

  it.each([16, 32])('shows the light at %i pixels: the beam and the glass light, the fan in colour', (size) => {
    const picture = drawn.get(size)!;
    let light = 0;
    const hues = new Set<'warm' | 'cool'>();
    for (let y = 0; y < size; y++) {
      for (let x = 0; x < size; x++) {
        const [r, g, b, a] = pixel(picture, x, y);
        if (a < 255) continue;
        if (Math.min(r, g, b) > 170) light++;
        if (chroma([r, g, b]) > 90) hues.add(r > b ? 'warm' : 'cool');
      }
    }
    expect(light).toBeGreaterThanOrEqual(size / 2);
    // Warm colours and cool ones, both strong: the fan, from red to violet.
    expect([...hues].sort()).toEqual(['cool', 'warm']);
  });

  it('is written as a PNG of that size', () => {
    const file = png(drawn.get(16)!);
    expect(file.subarray(0, 8)).toEqual(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]));
    expect(file.readUInt32BE(16)).toBe(16);
    expect(file.readUInt32BE(20)).toBe(16);
  });
});

describe('the SVG of the icon', () => {
  it('is kept in docs/assets as draw-icon.mjs writes it (npm run assets:svg)', () => {
    const kept = readFileSync(path.join(repository, 'docs', 'assets', 'clavilux-icon.svg'), 'utf8').replace(/\r\n/g, '\n');
    expect(kept).toBe(svgIcon());
  });

  it('is the same mark: the square, the glass, the beam and the spectrum, with nothing that is not a number', () => {
    const svg = svgIcon();
    expect(svg).toMatch(/^<svg xmlns="http:\/\/www\.w3\.org\/2000\/svg" viewBox="0 0 1024 1024"/);
    expect(svg).toContain('<rect x="64" y="64" width="896" height="896" rx="196"/>');
    for (const colour of ['#ff4f6d', '#ffd65a', '#45b8ff', '#b36cff', '#141414']) expect(svg).toContain(colour);
    expect(svg.match(/<polygon /g)).toHaveLength(5);
    expect(svg).not.toMatch(/NaN|undefined|Infinity/);
  });
});

/**
 * How much of a clip is drawn as an element, by the pixels it is wide on the screen. A clip is a
 * coloured block at any width; what it shows inside the block can be seen, or taken hold of, only
 * from some width on, and below that width it is not mounted at all: at half an hour in the view
 * a lane has dozens of clips ten to eighty pixels wide, and each part that cannot be seen there is
 * nodes that every zoom draws again for nothing.
 *
 * The widths, in pixels of the page:
 * - `wavePx`: the waveform of a clip of sound (and what a page draws inside a clip, as the
 *   channel lanes of Fairlight). A column of peaks is two pixels: under twelve, under six columns,
 *   it is a smudge.
 * - `namePx`: the name of the clip, its speed, the mark of camera raw that cannot be read, and the
 *   marks and the toggle of its keys. The name has five pixels of padding on each side: under
 *   twenty, not one letter shows. A clip drawn without its name is still called by it, as the label
 *   of its element (`aria-label`), and its tooltip says it as before.
 * - `overlayPx`: the gain line and the fade handles of a clip of sound. A handle is ten pixels
 *   wide, one at each end, and a fade is dragged from it towards the middle: under sixty-four
 *   pixels the two handles cover a third of the clip, a fade has less than twenty-two pixels to
 *   go, and the gain line (twelve nodes with the handles) is the most of what the clip mounts.
 */
export const CLIP_DETAIL = { wavePx: 12, namePx: 20, overlayPx: 64 } as const;

/**
 * What of a clip is drawn: 0 its block alone; 1 with its waveform; 2 with its name and badges as
 * well; 3 everything, with the gain line and the fades of a clip of sound. A clip given no detail is
 * drawn with everything, as every clip was before there were these widths.
 */
export type ClipDetail = 0 | 1 | 2 | 3;

/** The detail of a clip `pixels` wide. It changes only where a width above is crossed, so a clip that is told it is drawn again only there. */
export function clipDetail(pixels: number): ClipDetail {
  if (pixels >= CLIP_DETAIL.overlayPx) return 3;
  if (pixels >= CLIP_DETAIL.namePx) return 2;
  return pixels >= CLIP_DETAIL.wavePx ? 1 : 0;
}

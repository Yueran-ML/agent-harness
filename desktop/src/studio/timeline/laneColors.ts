/**
 * The colours that a canvas of the timeline paints with. A canvas cannot say `var(--accent)`: it
 * is given colours as text. They are read from the styles of the timeline, where the style sheet
 * names them (`--clip-…` in `timeline.css`, which the clips drawn as elements are coloured by too,
 * and the tokens of the theme), once for each theme: a theme is put on the root of the page
 * (`applyTheme` sets `data-theme` and, for a theme of the user's own, the tokens in its style), so
 * a change of either there is a change of theme, and what was read is read again.
 */
import { useSyncExternalStore } from 'react';
import type { Tone } from './coarse';

/** The custom properties read, by what they are for. A kind of clip is `--clip-<kind>` and `--clip-<kind>-edge`. */
const NAMED = { chosen: '--clip-chosen', mark: '--clip-mark', accent: '--accent' } as const;

/** What is painted where the styles say nothing, as in a page without its style sheet: the colour of the text, which is always there. */
const UNSTYLED = 'currentColor';

export interface LaneColors {
  /** The colour of what is chosen, of a transition, of a transition that is chosen. */
  chosen: string; mark: string; accent: string;
  /** The colours of a kind of thing on a lane (`video`, `audio`, `title`, `color`, `cue`, or one that comes later), else those of `otherwise`. */
  tone: (kind: string, otherwise: string) => Tone;
}

let version = 0;
let read: { version: number; colors: LaneColors } | null = null;
const listeners = new Set<() => void>();
let observer: MutationObserver | null = null;

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  if (observer === null && typeof MutationObserver !== 'undefined') {
    observer = new MutationObserver(() => { version++; for (const each of listeners) each(); });
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'style'] });
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) { observer?.disconnect(); observer = null; }
  };
}

/** A number that is another after each change of theme: what is drawn with the colours is drawn again when it changes. */
export function useThemeVersion(): number {
  return useSyncExternalStore(subscribe, () => version, () => version);
}

/**
 * The colours of the lanes, read from the styles of `within`, an element of a timeline. They are
 * read once and kept until the theme changes; every timeline has the same.
 */
export function laneColors(within: Element): LaneColors {
  if (read && read.version === version) return read.colors;
  const styles = getComputedStyle(within.closest('.timeline') ?? within);
  const value = (name: string) => styles.getPropertyValue(name).trim();
  const tones = new Map<string, Tone | null>();
  const toneOf = (kind: string): Tone | null => {
    let tone = tones.get(kind);
    if (tone === undefined) {
      const body = value(`--clip-${kind}`);
      tone = body === '' ? null : { body, edge: value(`--clip-${kind}-edge`) || body };
      tones.set(kind, tone);
    }
    return tone;
  };
  const colors: LaneColors = {
    chosen: value(NAMED.chosen) || UNSTYLED, mark: value(NAMED.mark) || UNSTYLED, accent: value(NAMED.accent) || UNSTYLED,
    tone: (kind, otherwise) => toneOf(kind) ?? toneOf(otherwise) ?? { body: UNSTYLED, edge: UNSTYLED },
  };
  read = { version, colors };
  return colors;
}

/** Forget what was read, for a test that changes the styles without changing the theme. */
export function forgetLaneColors(): void {
  version++;
  read = null;
}

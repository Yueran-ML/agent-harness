/**
 * What the Color page gives its Magic Mask palette beside what the palettes give every palette (`AiPaletteProps`): the node edited and
 * where it is, the current clip with its timeline and media, the playhead and a way to move it, the viewer's Highlight (which Mask
 * Overlay turns on), and the viewer's pointer, which the palette's tools take while one is chosen (video spec §17.6: clicks on the
 * viewer, in shares of the upright picture, add or subtract). The page makes it with `useMagicMaskPage` and gives it to the palettes
 * through `MagicMaskContext`; the viewer's input (`useViewerInput`) hands the pointer to the tool that took it, after a picker of
 * colour that is in force.
 *
 * The page also keeps what the palette's own controls are left at (the tool, the object chosen, the brush, the quality of a first
 * object): the palettes are drawn anew whenever the playhead moves (`useNodeEdit` begins again), and a tool chosen stays chosen.
 */
import { createContext, useCallback, useContext, useMemo, useState } from 'react';
import type { Clip, Media, Timeline } from '../../../engine';
import type { MaskQuality } from '../../../videoAiModel';
import type { ViewerPicker } from '../../pickers';
import type { EditedNode } from '../../useNodeEdit';
import { BRUSH, type MaskTool } from './viewer';

/**
 * What the palette's controls are left at: the tool on the viewer (none: the viewer is the page's), the object that takes the clicks
 * (`new` for a new one; none for the first) and the node it is of (`place`), the brush's size in shares of the height, and the quality
 * that a first object is made with.
 */
export interface MaskUi { tool: MaskTool | null; choice: string | null; place: string; brush: number; quality: MaskQuality }
/** What they are at first: the plus eyedropper chosen, as the palette opens ready for a click (p. 3206). */
export const FIRST_UI: Readonly<MaskUi> = { tool: 'click_add', choice: null, place: '', brush: BRUSH.first, quality: 'faster' };

/** The Color page as the Magic Mask palette sees it. */
export interface MaskPage {
  suspended?: boolean;
  /** The node that the palettes edit and where its grade is; none where there is no node. */
  edited: EditedNode | null;
  /** The timeline shown and its current clip, and the clip's media where it is cut from one; none where the page grades photos. */
  timeline: Timeline | null;
  clip: Clip | null;
  media: Media | null;
  /** Whether the page grades photos, which Magic Mask does not mask. */
  photo: boolean;
  /** The playhead, a frame of the timeline. */
  frame: number;
  /** Move the playhead to a frame of the timeline. */
  onSeek(frame: number): void;
  /** Whether the viewer highlights the current node's key (Mask Overlay), and what turns it on or off. */
  highlight: boolean;
  onHighlight(on: boolean): void;
  /** Give the viewer's pointer to a tool of the palette, or take it back from it where it still has it. */
  take(tool: ViewerPicker): void;
  leave(tool: ViewerPicker): void;
  /** What the palette's controls are left at, and what changes some of them. */
  ui: MaskUi;
  setUi(change: Partial<MaskUi>): void;
}

/** The Color page of the Magic Mask palette; none outside the page (a test that mounts the palettes alone), and the palette says so. */
export const MagicMaskContext = createContext<MaskPage | null>(null);

/** The Color page of the Magic Mask palette, or none. */
export function useMaskPage(): MaskPage | null {
  return useContext(MagicMaskContext);
}

/** What the page knows of what the palette works on. */
export type MaskPageGiven = Omit<MaskPage, 'take' | 'leave' | 'ui' | 'setUi'>;

/**
 * The Magic Mask palette's view of the page, made once a render from what the page knows, and the tool that has taken the viewer's
 * pointer (none while no tool of the palette has it), which the page hands to `useViewerInput` after a picker of colour.
 */
export function useMagicMaskPage(given: MaskPageGiven): { page: MaskPage; tool: ViewerPicker | null } {
  const [tool, setTool] = useState<ViewerPicker | null>(null);
  const [ui, setUiNow] = useState<MaskUi>(FIRST_UI);
  const take = useCallback((taker: ViewerPicker) => setTool(old => (old === taker ? old : taker)), []);
  const leave = useCallback((taker: ViewerPicker) => setTool(old => (old === taker ? null : old)), []);
  const setUi = useCallback((change: Partial<MaskUi>) => setUiNow(old => ({ ...old, ...change })), []);
  const { edited, timeline, clip, media, photo, frame, onSeek, highlight, onHighlight } = given;
  const page = useMemo<MaskPage>(() => ({ edited, timeline, clip, media, photo, frame, onSeek, highlight, onHighlight, take, leave, ui, setUi }),
    [edited, timeline, clip, media, photo, frame, onSeek, highlight, onHighlight, take, leave, ui, setUi]);
  return { page, tool };
}

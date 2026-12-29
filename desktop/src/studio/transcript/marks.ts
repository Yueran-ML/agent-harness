/**
 * The In and Out that the Transcription window sets on a timeline in timeline mode (p. 859: "the In and Out points of that sentence
 * were automatically set in the Timeline behind it"). The marks of a timeline are kept by the page that shows it (`useEditing`), not
 * by the engine, and the window is no part of that page: it tells them here, and a page that shows the timeline follows them
 * (`subscribe`, then `get`) and takes them as its own. The source monitor's marks are media's own (`set_media`), which the window sets
 * itself.
 */

/** Marks of a timeline: the first frame and the frame after the last, as `timeline/snap.ts` `Marks` keeps them. */
export type TranscriptMarks = { timeline: string } & ({ in: number; out: number } | { in: null; out: null });

type Listener = () => void;

let current: TranscriptMarks | null = null;
const listeners = new Set<Listener>();

/** The marks that the window set last (null for none, or taken away by Alt+X), and who follows them. */
export const transcriptMarks = {
  get(): TranscriptMarks | null {
    return current;
  },
  set(marks: TranscriptMarks | null): void {
    if (marks === current || (marks !== null && current !== null && marks.timeline === current.timeline && marks.in === current.in && marks.out === current.out)) return;
    current = marks;
    for (const listener of [...listeners]) listener();
  },
  subscribe(listener: Listener): () => void {
    listeners.add(listener);
    return () => { listeners.delete(listener); };
  },
};

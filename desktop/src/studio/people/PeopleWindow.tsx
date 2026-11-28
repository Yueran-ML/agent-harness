import type { AiWindowProps } from '../ai/context';

/** What the windows of the AI tools give the People Management window. */
export type PeopleWindowProps = AiWindowProps;

/**
 * The People Management window (spec of the video AI round, §17.6; Reference Manual 20, pp. 415–417): a place kept for it in the
 * windows of the AI tools (`ai/windows.tsx`, by the name `people`), which a cell per person with its face, name and role, Other People,
 * New Person, Untag and Reset Face Database take. V3-04 rewrites this file whole, keeping these props, which the windows give it.
 */
export function PeopleWindow(_props: PeopleWindowProps) {
  return <div className="ai-window" data-test="people-window" />;
}

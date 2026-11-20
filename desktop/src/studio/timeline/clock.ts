import { createContext } from 'react';
import type { Clock } from '../timecode';

/**
 * The clock of the timeline that is drawn: its rate with the timecode that it starts at, by which
 * what lies on it says where it lies. Null outside a timeline: a clip then counts from frame 0.
 * It is the same object until the rate or the start of the timeline changes, so that nothing is
 * drawn again for it as the playhead moves.
 */
export const TimelineClock = createContext<Clock | null>(null);

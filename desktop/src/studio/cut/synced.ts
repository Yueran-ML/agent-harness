import type { Time } from '../engine';

/** A medium in sync with the clip under the playhead, as `timeline.sync_bin` tells it (PROTOCOL.md). */
export interface SyncedMedia {
  media: string;
  name: string;
  /** Its frame at the place on the clock under the playhead, counted from its first at its own rate. */
  frame: number;
  /** Where that frame begins, in ticks of the scale of its duration. */
  at?: Time;
  camera?: string;
  angle?: string;
  /** Whether it is the media of the clip under the playhead. */
  current?: true;
}

/** The clip under the playhead that the Sync Bin follows, and the place on the clock that it shows there. */
export interface SyncReference {
  track: string | null;
  clip: string;
  media: string;
  timecode: { frame: number; nominal: number };
}

/** What the Sync Bin of the Cut page shows at a frame of a timeline (`timeline.sync_bin`). */
export interface SyncBin {
  revision: number;
  reference: SyncReference | null;
  /** Why there is no clip to follow, where there is none. */
  why?: 'nothing_at' | 'no_timecode';
  of?: string | null;
  /** How many media are in sync; `media` holds the first hundred at most. */
  total: number;
  media: SyncedMedia[];
}

/** The camera and the angle of a medium of the Sync Bin, as its slate names them, or null where it names neither. */
export function cameraOf(item: Pick<SyncedMedia, 'camera' | 'angle'>): string | null {
  const parts = [item.camera, item.angle].map(part => part?.trim() ?? '').filter(part => part !== '');
  return parts.length > 0 ? parts.join(' · ') : null;
}

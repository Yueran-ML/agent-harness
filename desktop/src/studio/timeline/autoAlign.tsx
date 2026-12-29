import type { ReactNode } from 'react';
import type { EngineBridge } from '../../bridge';
import type { ClipsAligned } from '../engine';
import { REASONS, syncFailure, SyncProgressLine, useMulticamText } from '../media/MakeMulticam';
import { useSyncJob } from '../media/syncJob';
import type { TrackMenu } from './SubtitleTrack';

/**
 * Auto Align Clips (DaVinci Resolve, Reference Manual 20, pp. 809–810): the clips selected, at most one on a track, are moved onto
 * the one of the first track, Based on Timecode at once or Based on Waveform as a job of the engine, which shows how far it is and
 * may be cancelled before anything moves. One step to undo. Clips that could not be aligned stay where they are, and are told.
 *
 * Returns the two items of a clip's menu, given the clips selected, and what shows a sync by waveform as it goes.
 */
export function useAutoAlign(bridge: Pick<EngineBridge, 'call' | 'onEvent'>, session: number, timeline: string | null,
  onProblem: (problem: string | null) => void, name: (id: string) => string = id => id): { items: (selected: ReadonlySet<string>, pending: boolean) => TrackMenu['items']; status: ReactNode } {
  const t = useMulticamText();
  const sync = useSyncJob(bridge, session);
  const align = async (clips: string[], by: 'timecode' | 'waveform') => {
    if (timeline === null) return;
    onProblem(null);
    try {
      const ended = await sync.run('timeline.auto_align', { timeline, clips, by });
      if (ended.cancelled) return;
      const answer = ended.made as unknown as ClipsAligned;
      const notices = answer.aligned.flatMap(item => item.drift?.warns
        ? [name(item.clip) + ' · ' + t('End drift in frames') + ' ' + item.drift.frames.toFixed(1)] : []);
      if (answer.unsynced.length > 0) notices.push(`${t('Clips aligned')} · ${answer.aligned.length} · ${t('The clips could not be aligned')} (${answer.unsynced.map(each => name(each.clip) + ' · ' + (REASONS[each.reason] ? t(REASONS[each.reason]) : each.reason)).join(', ')})`);
      if (notices.length) onProblem(notices.join(' · '));
    } catch (failure) {
      onProblem(`${t('The clips could not be aligned')} (${syncFailure(failure, name, t)})`);
    }
  };
  const items = (selected: ReadonlySet<string>, pending: boolean): TrackMenu['items'] => {
    const clips = [...selected];
    const off = timeline === null || clips.length < 2 || pending || sync.progress !== null;
    return [
      { id: 'auto-align-timecode', label: t('Auto Align Clips Based on Timecode'), disabled: off, run: () => void align(clips, 'timecode') },
      { id: 'auto-align-waveform', label: t('Auto Align Clips Based on Waveform'), disabled: off, run: () => void align(clips, 'waveform') },
    ];
  };
  const status = sync.progress === null ? null : <div className="timeline-sync" data-test="timeline-sync">
    <SyncProgressLine progress={sync.progress} say={t} />
    <button type="button" className="btn" onClick={sync.cancel} data-test="timeline-sync-cancel">{t('Cancel sync')}</button>
  </div>;
  return { items, status };
}

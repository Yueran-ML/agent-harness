import { useState, type FormEvent } from 'react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { EngineBridge } from '../../bridge';
import type { AudioSynced, Media } from '../engine';
import '../exchange/exchange.css';
import { REASONS, syncFailure, SyncProgressLine, useMulticamText } from './MakeMulticam';
import './multicam.css';
import { useSyncJob } from './syncJob';

/**
 * Auto Sync Audio (DaVinci Resolve, Reference Manual 20, pp. 438–443): the pictures among the selected media are synced with the
 * recordings of sound among them, by timecode (the time reference of a Broadcast Wave file) or by waveform. Each picture synced
 * becomes a synced clip beside its media; Append Tracks keeps the camera's own sound in it as a second angle, Replace Audio
 * leaves it out. By waveform the engine reads every file first, with progress and Cancel. Media that could not be synced is
 * listed with why.
 *
 * Args:
 *   media: The media chosen, pictures and recordings.
 *   bin: The bin that the synced clips are kept in, or each beside its picture.
 *   bridge: The bridge to the engine.
 *   session: The session of the engine that the media is of.
 */
export function AutoSyncAudio({ timeline, media, bin, bridge, session, onClose }: {
  timeline?: string | null;
  media: readonly Media[];
  bin: string | null;
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  session: number;
  onClose: () => void;
}) {
  const words = useWords();
  const t = useMulticamText();
  const [by, setBy] = useState<'timecode' | 'waveform'>('timecode');
  const [audio, setAudio] = useState<'append' | 'replace'>('append');
  const [pending, setPending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [made, setMade] = useState<AudioSynced | null>(null);
  const sound = useSyncJob(bridge, session);
  const drifts = (answer: AudioSynced) => answer.synced.flatMap(item =>
    (item.segments?.length ? item.segments : [item]).flatMap(segment => segment.drift?.warns
      ? [{ audio: segment.audio, frames: segment.drift.frames }] : []));

  const gaps = (answer: AudioSynced) => {
    const lengths = new Map(media.map(each => [each.id, each.facts.duration.ticks / each.facts.duration.scale]));
    return answer.synced.flatMap(item => {
      const end = lengths.get(item.media) ?? 0;
      const segments = [...(item.segments?.length ? item.segments : [item])].map(segment => ({
        start: segment.offset.ticks / segment.offset.scale, length: lengths.get(segment.audio) ?? 0,
      })).sort((a, b) => a.start - b.start);
      let cursor = 0;
      const missing: string[] = [];
      const gap = (to: number) => {
        if (to - cursor > 0.04) missing.push(cursor.toFixed(2) + '–' + to.toFixed(2) + ' s');
      };
      for (const segment of segments) {
        gap(Math.min(segment.start, end));
        cursor = Math.max(cursor, segment.start + segment.length);
      }
      gap(end);
      return missing.length ? [{ media: item.media, ranges: missing.join(', ') }] : [];
    });
  };
  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    if (pending) return;
    setPending(true);
    setProblem(null);
    try {
      const params: Record<string, unknown> = { media: media.map(each => each.id), by, audio };
      if (timeline) params.timeline = timeline;
      if (bin !== null) params.bin = bin;
      const ended = await sound.run('media.auto_sync_audio', params);
      if (!ended.cancelled) {
        const answer = ended.made as unknown as AudioSynced;
        if (answer.unsynced.length === 0 && !gaps(answer).length && !drifts(answer).length) onClose();
        else setMade(answer);
      }
    } catch (failure) {
      setProblem(syncFailure(failure, id => media.find(each => each.id === id)?.name ?? id, t));
    }
    setPending(false);
  };

  if (made !== null) {
    const nameOf = (id: string) => media.find(each => each.id === id)?.name ?? id;
    return <Sheet key="made" title={t('Synced clips created')} onClose={onClose} foot={
      <button type="button" className="btn btn-main" data-first onClick={onClose} data-test="auto-sync-done">{t('Done')}</button>
    }>
      {drifts(made).map((item, i) => <p key={i} role="alert">{nameOf(item.audio)} · {t('End drift in frames')} {item.frames.toFixed(1)}</p>)}
      {gaps(made).map(each => <p key={each.media} role="alert">{words.label.studio.missingAudioRanges} · {nameOf(each.media)} · {each.ranges}</p>)}
      <section className="exchange-notes" aria-label={t('Media not synced')} data-test="auto-sync-unsynced">
        <h3 className="overline">{t('Media not synced')}<span className="caption exchange-count">{made.unsynced.length}</span></h3>
        <ul>
          {made.unsynced.map(each => <li key={each.media}>
            <span className="exchange-place">{nameOf(each.media)}</span>
            <span className="exchange-reason">{t(REASONS[each.reason] ?? 'The match is not sure enough')}</span>
          </li>)}
        </ul>
      </section>
    </Sheet>;
  }

  return <Sheet title={t('Auto Sync Audio')} onClose={onClose} foot={<>
    {sound.progress !== null && <button type="button" className="btn" onClick={sound.cancel} data-test="auto-sync-cancel">{t('Cancel sync')}</button>}
    <button type="button" className="btn" onClick={onClose}>{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={pending} onClick={() => void submit()} data-test="auto-sync-run">{t('Sync')}</button>
  </>}>
    <form className="exchange-dialog" onSubmit={event => void submit(event)} data-test="auto-sync-dialog">
      <p className="caption">{words.label.studio.syncBeforeMulti}</p>
      <span className="setting-name">{t('Selected clips')}</span>
      <p className="exchange-file" data-test="auto-sync-media"><span className="mono">{media.map(each => each.name).join(', ')}</span></p>

      <label className="setting-name" htmlFor="auto-sync-by">{t('Sync By')}</label>
      <select id="auto-sync-by" className="field" value={by} data-first onChange={event => setBy(event.target.value as 'timecode' | 'waveform')} data-test="auto-sync-by">
        <option value="timecode">{t('Based on Timecode')}</option>
        <option value="waveform">{t('Based on Waveform')}</option>
      </select>
      {by === 'waveform' && <p className="caption">{t('Sound is read from every file first, which can take a while')}</p>}

      <label className="setting-name" htmlFor="auto-sync-audio">{t('Camera audio')}</label>
      <select id="auto-sync-audio" className="field" value={audio} onChange={event => setAudio(event.target.value as 'append' | 'replace')} data-test="auto-sync-audio">
        <option value="append">{t('Append Tracks')}</option>
        <option value="replace">{t('Replace Audio')}</option>
      </select>
      {sound.progress !== null && <SyncProgressLine progress={sound.progress} say={t} />}

      {problem !== null && <p className="exchange-problem" role="alert" data-test="auto-sync-refused">
        {t('The media could not be synced')}
        <span className="caption" lang="en" title={problem}>{problem}</span>
      </p>}
    </form>
  </Sheet>;
}

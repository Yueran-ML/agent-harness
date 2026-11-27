import { useState } from 'react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import { JobState, MissingModels, SpeechRow } from '../subtitles/SubtitlesDialog';
import {
  checkerboardJob, currentTranscript, givenRange, mediaOfClips, NEEDS_ASR, NEEDS_SPEAKERS, NEEDS_VAD, QUEUED, soundClips, timelineOf,
  trackOfClips, useModels, useSpeechJob, type ModelNeed,
} from './actions/speech';
import type { AiContext } from './context';
import '../settings/settings.css';

/** What AI Checkerboard to New Tracks works on: the clips chosen, or the In to Out range of their track. */
type Target = 'clips' | 'range';

/**
 * AI Checkerboard to New Tracks (AI Tools of a clip, Reference Manual 20, pp. 3792–3793; spec of 2026-11-28 §12.7, D36): on the
 * clips of sound chosen, or on the In to Out range of their track where the page gave the In and Out points of the timeline
 * (`from`, `to`) and the clips lie on one track. Start asks the job `checkerboard`, which transcribes with speakers the media that
 * has no transcript with them, makes a new audio track for each speaker heard with a copy of the clip cut to each of their parts,
 * and mutes the clips, left as they were: one step that one undo takes back. While it runs the dialog shows its progress under
 * Transcribing Audio, as Resolve's dialog of that name does, with Cancel; it closes when the tracks are made.
 */
export function CheckerboardDialog({ ctx, onClose, timeline, clips, from, to }: {
  ctx: AiContext;
  onClose: () => void;
  timeline?: string;
  /** The clips chosen on the timeline. */
  clips?: string[];
  /** The In to Out range of the timeline, where the page has In and Out points. */
  from?: number;
  to?: number;
  media?: string[];
  track?: string;
}) {
  const words = useWords();
  const labels = words.label.studio.subtitles;
  const said = words.hint.studio.subtitles;
  const shown = timelineOf(ctx.project, timeline);
  const targets = soundClips(shown, clips ?? []);
  const range = givenRange(from, to);
  const track = trackOfClips(shown, targets);
  const [target, setTarget] = useState<Target>('clips');
  const listed = useModels(ctx);
  const job = useSpeechJob(ctx, (news) => { if (news.outcome === 'done') onClose(); });
  const media = mediaOfClips(ctx.project, targets);
  const needs: ModelNeed[] = media.some(each => currentTranscript(each) === null) ? [NEEDS_ASR, NEEDS_VAD, NEEDS_SPEAKERS]
    : media.some(each => currentTranscript(each)?.speakers !== true) ? [NEEDS_VAD, NEEDS_SPEAKERS] : [];
  const canRange = range !== null && track !== null;
  const progress = job.running ? job.news ?? QUEUED : null;
  const ended = !job.running && job.news !== null && job.news.outcome !== 'done' ? job.news : null;
  const openModels = () => ctx.openSettings('ai');

  const start = () => {
    if (shown === null || targets.length === 0 || job.running) return;
    if (target === 'range' && range !== null && track !== null) void job.ask(checkerboardJob(shown.id, { track: track.id, range }));
    else void job.ask(checkerboardJob(shown.id, { clips: targets.map(clip => clip.id) }));
  };

  return <Sheet title={labels['AI Checkerboard to New Tracks']} onClose={onClose} foot={progress === null ? <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="checkerboard-cancel">{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={shown === null || targets.length === 0} onClick={start}
      data-test="checkerboard-start">{labels.Start}</button>
  </> : <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="checkerboard-close">{words.label.close}</button>
    <button type="button" className="btn" disabled={job.job === null} onClick={job.cancel} data-test="checkerboard-stop">{words.label.cancel}</button>
  </>}>
    <div className="project-settings-panel" data-test="checkerboard-dialog">
      {progress !== null ? <JobState news={progress} title={labels['Transcribing Audio']} onDownload={openModels} /> : <>
        {ended !== null && <JobState news={ended} onDownload={openModels} />}
        {targets.length === 0 && <p className="project-settings-problem" role="alert" data-test="checkerboard-no-clips">
          {said['Choose one or more clips of sound on the timeline.']}</p>}
        <MissingModels listed={listed} needs={needs} onDownload={openModels} />
        <p className="caption">{said['Each speaker heard gets a new audio track with copies of their parts. The clips are muted and left as they are.']}</p>
        <SpeechRow label={labels.Clips} test="clips"><span data-test="checkerboard-count">{targets.length}</span></SpeechRow>
        <div role="radiogroup" aria-label={labels['AI Checkerboard to New Tracks']} data-test="checkerboard-target">
          <label className="project-setting project-check">
            <input type="radio" name="checkerboard-target" checked={target === 'clips'} onChange={() => setTarget('clips')} data-test="checkerboard-clips" />
            <span>{labels['The clips chosen']}</span>
          </label>
          <label className="project-setting project-check">
            <input type="radio" name="checkerboard-target" checked={target === 'range'} disabled={!canRange} onChange={() => setTarget('range')}
              data-test="checkerboard-range" />
            <span>{labels['The In to Out range of the track']}{track !== null && canRange ? ` · ${track.name}` : ''}</span>
          </label>
        </div>
        {range !== null && track === null && targets.length > 0 && <p className="caption project-setting-hint" data-test="checkerboard-one-track">
          {said['A range is of one track: choose clips of one track.']}</p>}
      </>}
    </div>
  </Sheet>;
}

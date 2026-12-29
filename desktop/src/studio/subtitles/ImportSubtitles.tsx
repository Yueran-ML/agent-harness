import { useCallback, useEffect, useRef, useState } from 'react';
import { FileText } from 'lucide-react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import { callEngine, type SubtitleTrack } from '../engine';
import { refusalText } from '../inspector/refusal';
import { pageLocale, timelineOf } from '../ai/actions/speech';
import type { AiWindowProps } from '../ai/context';
import { SpeechRow } from './SubtitlesDialog';
import '../settings/settings.css';

/** A text file that the shell read for the page (`chooseTextFile`): its name, and what it holds. */
interface ChosenText { name: string; text: string }

/**
 * Import Subtitles of a timeline (spec of 2026-11-28 §12.5, §17.1, §17.6): an SRT or WebVTT file chosen in the dialog of the
 * system, which the shell reads (`chooseTextFile` of kind `subtitles`: the page never names a path to the engine), then imported
 * by `subtitles.import` with its text and its name, into a new subtitle track (whose language the engine takes from a name like
 * `talk.zh.srt`) or in place of the subtitles of a track of the timeline. The file is asked for as soon as the dialog opens, as
 * Resolve's Import Subtitle asks; where none is chosen then, the dialog closes. It closes too once the subtitles are imported.
 */
export function ImportSubtitles({ ctx, onClose, timeline }: AiWindowProps & { timeline: string }) {
  const words = useWords();
  const labels = words.label.studio.subtitles;
  const said = words.hint.studio.subtitles;
  const shown = timelineOf(ctx.project, timeline);
  const tracks = shown === null ? [] : shown.tracks.filter((track): track is SubtitleTrack => track.kind === 'subtitle');
  const [file, setFile] = useState<ChosenText | null>(null);
  const [into, setInto] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const live = useRef(true);
  const asked = useRef(false);
  const now = useRef({ ctx, onClose, file, said });
  now.current = { ctx, onClose, file, said };

  const choose = useCallback(async () => {
    const { ctx: at, said: sentences } = now.current;
    if (at.bridge.chooseTextFile === undefined) { setProblem(sentences['Files can be chosen only in the desktop app.']); return; }
    setBusy(true);
    setProblem(null);
    try {
      const answer = await at.bridge.chooseTextFile({ language: pageLocale(), kind: 'subtitles' });
      if (!live.current) return;
      if (!answer.ok) {
        const reason = (answer.error.data as { reason?: string } | null)?.reason;
        setProblem(sentences[reason === 'not_text' ? 'Save the file as UTF-8 or UTF-16 and try again.'
          : reason === 'too_large' ? 'Choose a text file of at most 16 MiB.' : 'The file could not be read.']);
      }
      else if (answer.result !== null) setFile(answer.result);
      // Nothing chosen when the dialog opened: there is nothing to import.
      else if (now.current.file === null) now.current.onClose();
    } catch {
      if (live.current) setProblem(sentences['The file could not be read.']);
    } finally {
      if (live.current) setBusy(false);
    }
  }, []);

  useEffect(() => {
    live.current = true;
    if (!asked.current) {
      asked.current = true;
      void choose();
    }
    return () => { live.current = false; };
  }, [choose]);

  const importFile = async () => {
    if (file === null || shown === null || busy) return;
    setBusy(true);
    setProblem(null);
    try {
      await callEngine(ctx.bridge, 'subtitles.import', {
        timeline: shown.id, text: file.text, name: file.name, ...(into === '' ? {} : { track: into }),
      }, { expectedSession: ctx.session });
      if (live.current) onClose();
    } catch (error) {
      if (live.current) setProblem(refusalText(error, words.hint.studio));
    } finally {
      if (live.current) setBusy(false);
    }
  };

  return <Sheet title={words.label.studio.videoAi['Import Subtitles']} onClose={onClose} foot={<>
    <button type="button" className="btn" onClick={onClose} data-first data-test="import-subtitles-cancel">{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={file === null || shown === null || busy} onClick={() => void importFile()}
      data-test="import-subtitles-import">{labels.Import}</button>
  </>}>
    <div className="project-settings-panel" data-test="import-subtitles">
      {problem !== null && <p className="project-settings-problem" role="alert" data-test="import-subtitles-problem">{problem}</p>}
      {shown === null && <p className="project-settings-problem" role="alert">{said['This timeline is not in the project.']}</p>}
      <p className="caption">{said['Choose an SRT or WebVTT file of subtitles.']}</p>
      <SpeechRow label={labels.File} test="file">
        <span data-test="import-subtitles-file">{file?.name ?? '—'}</span>
        <button type="button" className="btn btn-quiet" disabled={busy} onClick={() => void choose()} data-test="import-subtitles-choose">
          <FileText size={13} aria-hidden="true" />{labels['Choose File']}
        </button>
      </SpeechRow>
      <SpeechRow label={labels['Import into']} htmlFor="import-subtitles-into" test="into">
        <select id="import-subtitles-into" className="field" value={into} onChange={event => setInto(event.target.value)} data-test="import-subtitles-into">
          <option value="">{labels['New subtitle track']}</option>
          {tracks.length > 0 && <optgroup label={labels['Replace a track']}>
            {tracks.map(track => <option key={track.id} value={track.id}>{track.name}</option>)}
          </optgroup>}
        </select>
      </SpeechRow>
      {into === '' && <p className="caption project-setting-hint">{said['The language of a new track is taken from the name of the file, as in talk.zh.srt.']}</p>}
    </div>
  </Sheet>;
}

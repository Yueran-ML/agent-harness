import { useCallback, useEffect, useRef, useState } from 'react';
import { FileText } from 'lucide-react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import { JobState, MissingModels, SpeechRow } from '../subtitles/SubtitlesDialog';
import {
  currentTranscript, intelliScriptJob, NEEDS_ASR, NEEDS_VAD, pageLocale, soundMedia, unmetNeeds, useModels, useSpeechJob,
} from './actions/speech';
import type { AiWindowProps } from './context';
import '../settings/settings.css';

/** The script that the shell read for the page (`chooseTextFile` of kind `script`): the name of its file, and its text. */
interface Script { name: string; text: string }

/** How many lines of the script the dialog shows, for the user to see that it is the one meant. */
const SHOWN_LINES = 6;

/**
 * Create New Timeline Using IntelliScript (AI Tools of the media pool, Reference Manual 20, pp. 856–857; spec of 2026-11-28 §12.6,
 * §17.6): the plain text of a script of spoken lines, a full stop after each sentence, chosen in the dialog of the system and read
 * by the shell (`chooseTextFile` of kind `script`) as soon as the dialog opens, as Resolve prompts for it; and the name of the new
 * timeline (the engine's "IntelliScript" where none is given). Create asks the job `intelliscript` of the selected media that hold
 * sound, which transcribes those that are not, lays the best take of each sentence on the first tracks in the order of the script
 * and the other takes on tracks that are turned off; the dialog shows its progress and closes once the timeline is made.
 */
export function IntelliScriptDialog({ ctx, onClose, media }: AiWindowProps & {
  /** The media chosen in the pool. */
  media?: string[];
  timeline?: string;
  track?: string;
}) {
  const words = useWords();
  const labels = words.label.studio.subtitles;
  const said = words.hint.studio.subtitles;
  const takes = soundMedia(ctx.project, media ?? []);
  const [script, setScript] = useState<Script | null>(null);
  const [name, setName] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [choosing, setChoosing] = useState(false);
  const listed = useModels(ctx);
  const [missing, setMissing] = useState<string[]>([]);
  const job = useSpeechJob(ctx, (ended) => {
    if (ended.outcome !== 'done') return;
    if (ended.result?.missing?.length) setMissing(ended.result.missing);
    else onClose();
  });
  const live = useRef(true);
  const asked = useRef(false);
  const now = useRef({ ctx, said });
  now.current = { ctx, said };
  const needs = takes.some(each => currentTranscript(each) === null) ? [NEEDS_ASR, NEEDS_VAD] : [];
  const ended = !job.running && job.job !== null && job.job.outcome !== 'done' ? job.job : null;
  const openModels = (id?: string) => ctx.openSettings('ai', id);

  const choose = useCallback(async () => {
    const { ctx: at, said: sentences } = now.current;
    if (at.bridge.chooseTextFile === undefined) { setProblem(sentences['Files can be chosen only in the desktop app.']); return; }
    setChoosing(true);
    setProblem(null);
    try {
      const answer = await at.bridge.chooseTextFile({ language: pageLocale(), kind: 'script' });
      if (!live.current) return;
      if (!answer.ok) {
        const reason = (answer.error.data as { reason?: string } | null)?.reason;
        setProblem(sentences[reason === 'not_text' ? 'Save the file as UTF-8 or UTF-16 and try again.'
          : reason === 'too_large' ? 'Choose a text file of at most 16 MiB.' : 'The file could not be read.']);
      }
      else if (answer.result !== null) setScript(answer.result);
    } catch {
      if (live.current) setProblem(sentences['The file could not be read.']);
    } finally {
      if (live.current) setChoosing(false);
    }
  }, []);

  useEffect(() => {
    live.current = true;
    if (!asked.current && takes.length > 0) {
      asked.current = true;
      void choose();
    }
    return () => { live.current = false; };
  }, [choose, takes.length]);

  const create = () => {
    if (script === null || takes.length === 0 || job.running) return;
    void job.ask(intelliScriptJob(takes.map(each => each.id), script.text, name));
  };

  return <Sheet title={words.label.studio.videoAi['Create New Timeline Using IntelliScript']} onClose={onClose} foot={missing.length ? <button type="button" className="btn" onClick={onClose}>{words.label.close}</button> : !job.running ? <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="intelliscript-cancel">{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={unmetNeeds(listed, needs).length > 0 || script === null || takes.length === 0 || choosing} onClick={create}
      data-test="intelliscript-create">{labels.Create}</button>
  </> : <>
    <button type="button" className="btn" onClick={onClose} data-first data-test="intelliscript-close">{words.label.close}</button>
    <button type="button" className="btn" disabled={job.id === null || job.job?.cancelling === true} onClick={job.cancel}
      data-test="intelliscript-stop">{words.label.cancel}</button>
  </>}>
    <div className="project-settings-panel" data-test="intelliscript-dialog">
      {job.running ? <JobState job={job.job} title={labels['Transcribing Audio']} onDownload={openModels} /> : <>
        {ended !== null && <JobState job={ended} onDownload={openModels} />}
        {missing.length > 0 && <div role="status">{words.hint.studio.videoAi['Some lines could not be matched.']}
          <ul>{missing.map((line, index) => <li key={index}>{line}</li>)}</ul></div>}
        {problem !== null && <p className="project-settings-problem" role="alert" data-test="intelliscript-problem">{problem}</p>}
        {takes.length === 0 && <p className="project-settings-problem" role="alert" data-test="intelliscript-no-media">
          {said['Choose media with sound in the media pool.']}</p>}
        <MissingModels listed={listed} needs={needs} onDownload={openModels} />
        <p className="caption">{said['Choose a plain text file of the spoken lines alone, with a full stop after each sentence.']}</p>
        <SpeechRow label={labels.Clips} test="clips"><span data-test="intelliscript-takes">{takes.length}</span></SpeechRow>
        <SpeechRow label={labels.Script} test="script">
          <span data-test="intelliscript-file">{script?.name ?? '—'}</span>
          <button type="button" className="btn btn-quiet" disabled={choosing || takes.length === 0} onClick={() => void choose()}
            data-test="intelliscript-choose"><FileText size={13} aria-hidden="true" />{labels['Choose Script']}</button>
        </SpeechRow>
        {script !== null && <textarea className="field" readOnly rows={SHOWN_LINES} aria-label={labels.Script}
          value={script.text.split(/\r?\n/).slice(0, SHOWN_LINES * 4).join('\n')} data-test="intelliscript-text" />}
        <SpeechRow label={labels['Timeline name']} htmlFor="intelliscript-name" test="name">
          <input id="intelliscript-name" className="field" type="text" value={name} maxLength={255} placeholder="IntelliScript"
            onChange={event => setName(event.target.value)} data-test="intelliscript-name" />
        </SpeechRow>
        <p className="caption">{said['The best take of each sentence goes on the first track, and the other takes go on tracks that are turned off.']}</p>
      </>}
    </div>
  </Sheet>;
}

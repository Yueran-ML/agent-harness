import type { EngineBridge } from '../../bridge';
import { useEffect, useState, type FormEvent } from 'react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { EngineAnswer, Timeline } from '../engine';
import { RATES, rateKey } from '../inspector/TimelineSettings';
import { clockOf, dropsFrames, enteredStart, rateText, timecode } from '../timecode';
import { useMarkerText } from '../timeline/markerWords';
import { edlRate, isImported, type ExchangeSource, type TimelineChosen, type TimelineImportAsked, type TimelineImported } from './exchange';
import { NoteList } from './Notes';
import { useExchangeText } from './words';
import './exchange.css';

/** What a file is, by the name that every editor knows it by in every language. */
const SOURCES: Readonly<Record<ExchangeSource, string>> = {
  otio: 'OpenTimelineIO', otioz: 'OpenTimelineIO (.otioz)', edl: 'CMX 3600 EDL', fcpxml: 'FCPXML',
};

/**
 * Import Timeline, once its file is chosen in the dialog of the system (DaVinci Resolve's Load
 * dialogs; Reference Manual 20, pp. 1191, 1200): the name of the timeline, which is that of the
 * file until another is typed, and that which the file says where none is; and, of an EDL, which
 * says neither, the frame rate that it is counted at (that of the first timeline of the project,
 * or 24, as the engine has it) and the timecode that its timeline starts at (that of its first
 * event, where none is typed), with whether the CDLs of its clips are put as nodes.
 *
 * Then what came of it: the timeline that was added, the media whose files are not there, the
 * clips that were left out, and what was not carried, by its kind. Nothing here relinks media
 * that is offline: the engine has no way to yet.
 *
 * Args:
 *   chosen: The file, as the shell names it to the page.
 *   timelines: The timelines of the project, as the page has them now.
 *   onImport: Ask the shell for the import; it answers as the engine did.
 *   onImported: Told what was imported, as soon as it is.
 */
export function ImportTimeline({ bridge, session, chosen, timelines, onImport, onImported, onClose }: {
  bridge?: Partial<Pick<EngineBridge, 'call' | 'onEvent'>>; session?: number;
  chosen: TimelineChosen;
  timelines: readonly Timeline[];
  onImport: (asked: TimelineImportAsked) => Promise<EngineAnswer<TimelineImported>>;
  onImported?: (imported: TimelineImported) => void;
  onClose: () => void;
}) {
  const words = useWords();
  const labels = words.label.studio;
  const t = useExchangeText();
  const mt = useMarkerText();
  const edl = chosen.format === 'edl';
  const [name, setName] = useState(chosen.name);
  const fallback = edlRate(timelines);
  const rates = RATES.some(each => rateKey(each) === rateKey(fallback)) ? RATES : [...RATES, fallback];
  const [rate, setRate] = useState(() => rateKey(fallback));
  const chosenRate = rates.find(each => rateKey(each) === rate) ?? fallback;
  // The timecode that the timeline of an EDL starts at, as it is typed: nothing is that of its first event.
  const [start, setStart] = useState('');
  const [drop, setDrop] = useState(false);
  const [cdl, setCdl] = useState(false);
  const canDrop = dropsFrames(chosenRate);
  const typed = start.trim() !== '';
  const startCode = edl && typed ? enteredStart(start, chosenRate, drop && canDrop) : null;
  const badStart = edl && typed && startCode === null;
  const [pending, setPending] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  useEffect(() => bridge?.onEvent?.(event => {
    if (event.kind === 'notification' && event.method === 'timeline.import.progress' && event.session === session)
      setProgress(event.params as { done: number; total: number });
  }), [bridge, session]);
  const close = () => {
    if (!pending) { onClose(); return; }
    if (bridge?.call && session !== undefined) void bridge.call('timeline.import.cancel', {}, { expectedSession: session })
      .then(answer => { if (!answer.ok) setProblem(answer.error.message); }, error => setProblem(String(error)));
  };
  const [problem, setProblem] = useState<string | null>(null);
  const [imported, setImported] = useState<TimelineImported | null>(null);

  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    if (pending || badStart) return;
    setProgress(null);
    setPending(true);
    setProblem(null);
    const named = name.trim();
    try {
      const answer = await onImport({
        file: chosen.file, ...(named ? { name: named } : {}),
        ...(edl ? { rate: { num: chosenRate.num, den: chosenRate.den }, ...(startCode ? { start: startCode.frame } : {}), ...(cdl ? { cdl: true } : {}) } : {}),
      });
      if (!answer.ok) setProblem(answer.error.message);
      else if (isImported(answer.result)) {
        setImported(answer.result);
        onImported?.(answer.result);
      } else onClose();
    } catch (failure) {
      setProblem(failure instanceof Error ? failure.message : String(failure));
    }
    setPending(false);
  };

  if (imported !== null) {
    const added = timelines.find(each => each.id === imported.timeline) ?? null;
    const clock = added ? clockOf(added) : null;
    const { offline, left_out: leftOut } = imported.beside;
    const clean = imported.notes.length === 0 && offline.length === 0 && leftOut.length === 0;
    return <Sheet key="result" title={t('Timeline imported')} onClose={onClose} wide foot={
      <button type="button" className="btn btn-main" data-first onClick={onClose} data-test="import-timeline-done">{t('Done')}</button>
    }>
      <div className="exchange-result" data-test="import-timeline-result">
        <p className="exchange-head" data-test="import-timeline-added">{added?.name ?? (name.trim() || chosen.name)}</p>
        {clean && <p className="caption" data-test="exchange-clean">{t('Everything was carried')}</p>}
        {imported.cdls.length > 0 && <p className="exchange-line" data-test="import-cdls">
          <span>{t('CDLs of the clips')}</span><span className="mono">{imported.cdls.length}</span>
          <span className="caption">{t(imported.cdls.every(each => each.applied) ? 'Applied as a node' : 'Not applied')}</span>
        </p>}
        {offline.length > 0 && <section className="exchange-notes" aria-label={t('Offline media')} data-test="import-offline">
          <p role="note">{t('Missing files leave gaps. Restore the original paths, undo the import and import again.')}</p>
          <h3 className="overline">{t('Offline media')}<span className="caption exchange-count">{offline.length}</span></h3>
          <ul>
            {offline.map(media => <li key={media.id}>
              <span className="exchange-place">{media.name}</span>
              <span className="exchange-reason mono" title={media.path ?? undefined}>{media.path ?? media.reel ?? media.id}</span>
            </li>)}
          </ul>
        </section>}
        {leftOut.length > 0 && <section className="exchange-notes" aria-label={t('Clips left out')} data-test="import-left-out">
          <h3 className="overline">{t('Clips left out')}<span className="caption exchange-count">{leftOut.length}</span></h3>
          <ul>
            {leftOut.map(left => <li key={`${left.track}/${left.clip}/${left.at}`}>
              <span className="exchange-place mono">{left.track} · {clock ? timecode(left.at, clock) : left.at}</span>
              <span className="exchange-reason">{left.name}</span>
            </li>)}
          </ul>
        </section>}
        <NoteList title={t('Not carried')} notes={imported.notes} test="import-notes" />
      </div>
    </Sheet>;
  }

  return <Sheet title={t('Import Timeline')} onClose={close} foot={<>
    {pending && <progress max={progress?.total || 1} value={progress?.done} aria-label={t('Import')} />}
    <button type="button" className="btn" onClick={close}>{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={pending || badStart} onClick={() => void submit()} data-test="import-timeline-go">{t('Import')}</button>
  </>}>
    <form className="exchange-dialog" onSubmit={event => void submit(event)} data-test="import-timeline">
      <span className="setting-name">{t('File')}</span>
      <p className="exchange-file" data-test="import-timeline-file">
        <span className="mono">{chosen.name}</span>
        {chosen.format !== null && <span className="caption">{SOURCES[chosen.format]}</span>}
      </p>
      {chosen.format === null && <p className="caption" data-test="import-timeline-unknown">{t('The name of this file does not say what it is')}</p>}

      <label className="setting-name" htmlFor="import-timeline-name">{t('Timeline name')}</label>
      <input id="import-timeline-name" className="field" value={name} placeholder={t('As the file names it')} data-first autoComplete="off" spellCheck={false}
        maxLength={200} onChange={event => setName(event.target.value)} data-test="import-timeline-name" />

      {edl && <>
        <label className="setting-name" htmlFor="import-timeline-rate">{labels.inspector.frameRate}</label>
        <select id="import-timeline-rate" className="field" value={rate} onChange={event => setRate(event.target.value)} data-test="import-timeline-rate">
          {rates.map(each => <option key={rateKey(each)} value={rateKey(each)}>{labels.fps(rateText(each))}</option>)}
        </select>
        <label className="setting-name" htmlFor="import-timeline-start">{mt('Start timecode')}</label>
        <input id="import-timeline-start" className="field mono" value={start} placeholder={t('As the first event of the EDL')} autoComplete="off" spellCheck={false}
          aria-invalid={badStart || undefined} onChange={event => setStart(event.target.value)} data-test="import-timeline-start" />
        {canDrop && typed && <label className="exchange-check"><input type="checkbox" checked={drop} onChange={event => setDrop(event.target.checked)}
          data-test="import-timeline-drop" />{mt('Drop frame timecode')}</label>}
        {badStart && <p className="caption" role="alert">{t('This is not a timecode at this frame rate')}</p>}
        <p className="caption">{t('An EDL says neither its frame rate nor where its timeline starts')}</p>
        <label className="exchange-check"><input type="checkbox" checked={cdl} onChange={event => setCdl(event.target.checked)} data-test="import-timeline-cdl" />
          {t('Apply CDL as a node')}</label>
      </>}

      {problem !== null && <p className="exchange-problem" role="alert" data-test="import-timeline-refused">
        {t('The timeline could not be imported')}
        <span className="caption" lang="en" title={problem}>{problem}</span>
      </p>}
    </form>
  </Sheet>;
}

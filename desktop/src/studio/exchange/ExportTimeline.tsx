import { useState, type FormEvent } from 'react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { ClipTrack, EngineAnswer, Media, Timeline } from '../engine';
import { clipName, fileName } from '../timecode';
import {
  carriesClips, EXPORT_FORMATS, isExported, ofOneTrack, pictureTracks,
  type CdlForm, type ExchangeFormat, type TimelineExportAsked, type TimelineExported,
} from './exchange';
import { NoteList } from './Notes';
import { useExchangeText } from './words';
import './exchange.css';

/** The name that each clip of a timeline is shown by, by its id: its own, or that of its media. */
function clipNames(timeline: Timeline | null, media: readonly Media[]): (item: string) => string | null {
  const names = new Map<string, string>();
  for (const track of timeline?.tracks ?? []) {
    if (track.kind === 'subtitle') continue;
    for (const clip of (track as ClipTrack).clips) {
      const name = clipName(clip, media);
      if (name !== null) names.set(clip.id, name);
    }
  }
  return item => names.get(item) ?? null;
}

/**
 * What came of an export: the file that was written, the LUTs of the clips that went with it,
 * and what the file does not carry of the timeline, by its kind; apart from that, what the
 * project has that no format exchanges (its grades, its compositions, its mixer).
 *
 * Args:
 *   exported: What the engine answered.
 *   markers: Whether a list of markers was written, and no timeline.
 *   timeline: The timeline that was written, where the page still has it: its clips are named in the notes.
 */
export function ExportResult({ exported, markers = false, timeline, media, onClose }: {
  exported: TimelineExported; markers?: boolean; timeline: Timeline | null; media: readonly Media[]; onClose: () => void;
}) {
  const t = useExchangeText();
  const nameOf = clipNames(timeline, media);
  const luts = exported.luts ?? [];
  const clean = exported.notes.length === 0 && exported.beyond.length === 0;
  return <Sheet key="result" title={t(markers ? 'Markers exported' : 'Timeline exported')} onClose={onClose} wide foot={
    <button type="button" className="btn btn-main" data-first onClick={onClose} data-test="export-timeline-done">{t('Done')}</button>
  }>
    <div className="exchange-result" data-test="export-timeline-result">
      <p className="exchange-line" data-test="export-timeline-written">
        <span>{t('Written to')}</span><span className="mono" title={exported.path}>{fileName(exported.path)}</span>
      </p>
      {luts.length > 0 && <section className="exchange-notes" aria-label={t('LUTs of the clips')} data-test="export-luts">
        <h3 className="overline">{t('LUTs of the clips')}<span className="caption exchange-count">{luts.length}</span></h3>
        <ul>
          {luts.map(lut => <li key={`${lut.track}/${lut.clip}`}>
            <span className="exchange-place mono">{lut.track} · {lut.clip}<span className="exchange-name">{nameOf(lut.clip)}</span></span>
            <span className="exchange-reason mono" title={lut.path}>{fileName(lut.path)}</span>
          </li>)}
        </ul>
      </section>}
      {clean && !markers && <p className="caption" data-test="exchange-clean">{t('Everything was carried')}</p>}
      <NoteList title={t('Not carried')} notes={exported.notes} nameOf={nameOf} test="export-notes" />
      {!markers && <NoteList title={t('Not exchanged by any format')} notes={exported.beyond} nameOf={nameOf} test="export-beyond" />}
    </div>
  </Sheet>;
}

/**
 * Export Timeline (DaVinci Resolve's File > Export > Timeline; Reference Manual 20, p. 4091):
 * the timeline, and what it is written as: OpenTimelineIO, FCPXML 1.10, the EDL of one track of
 * picture, the EDL or the CSV of its markers, or the CDLs of the clips of a track alone, in a
 * `.cdl` or a `.ccc`. An EDL and CDLs are of one video track, which is chosen; in an EDL
 * the CDL of each clip goes as comments, by reference to a collection, or not at all. With the
 * clips, the whole grade of each graded one can go as a LUT, into a folder that the shell asks
 * for after the file. The file is chosen in Save As, which the shell opens: the page names no
 * path. Then what came of it (`ExportResult`).
 *
 * Args:
 *   timelines: The timelines of the project.
 *   chosen: The timeline chosen at first: the one that the page shows.
 *   media: The media of the project, which names the clips in what is told.
 *   onExport: Ask the shell for the export; null is answered where nothing was chosen in Save As.
 */
export function ExportTimeline({ timelines, chosen, media, onExport, onClose }: {
  timelines: readonly Timeline[];
  chosen: string | null;
  media: readonly Media[];
  onExport: (asked: Omit<TimelineExportAsked, 'language'>) => Promise<EngineAnswer<TimelineExported | null>>;
  onClose: () => void;
}) {
  const words = useWords();
  const t = useExchangeText();
  const [timelineId, setTimelineId] = useState(() => chosen ?? timelines[0]?.id ?? '');
  const timeline = timelines.find(each => each.id === timelineId) ?? null;
  const [format, setFormat] = useState<ExchangeFormat>('otio');
  const tracks = pictureTracks(timeline);
  // The video track of an EDL or of CDLs, as it was chosen: the first of the timeline, where it is not one of them.
  const [trackId, setTrackId] = useState('');
  const track = tracks.find(each => each.id === trackId) ?? tracks[0] ?? null;
  const [cdl, setCdl] = useState<CdlForm | ''>('');
  const [luts, setLuts] = useState(false);
  const [flatten, setFlatten] = useState(false);
  const [pending, setPending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [exported, setExported] = useState<TimelineExported | null>(null);
  const oneTrack = ofOneTrack(format);
  const withClips = carriesClips(format);
  const blocked = timeline === null || pending || (oneTrack && track === null);

  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    if (timeline === null || blocked) return;
    setPending(true);
    setProblem(null);
    try {
      const answer = await onExport({
        timeline: timeline.id, format, name: timeline.name,
        ...(oneTrack && track !== null ? { track: track.id } : {}),
        ...(format === 'edl' && cdl !== '' ? { cdl } : {}),
        ...(withClips && luts ? { luts: true } : {}),
        ...(format === 'fcpxml' && flatten ? { flatten: true } : {}),
      });
      if (!answer.ok) setProblem(answer.error.message);
      // Nothing chosen in Save As is nothing written: the dialog stays as it was.
      else if (isExported(answer.result)) setExported(answer.result);
    } catch (failure) {
      setProblem(failure instanceof Error ? failure.message : String(failure));
    }
    setPending(false);
  };

  if (exported !== null) {
    return <ExportResult exported={exported} markers={!withClips} timeline={timeline} media={media} onClose={onClose} />;
  }

  return <Sheet title={t('Export Timeline')} onClose={() => { if (!pending) onClose(); }} foot={<>
    {pending && <progress aria-label={t('Export')} />}
    <button type="button" className="btn" onClick={onClose} disabled={pending}>{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={blocked} onClick={() => void submit()} data-test="export-timeline-go">{t('Export')}…</button>
  </>}>
    <form className="exchange-dialog" onSubmit={event => void submit(event)} data-test="export-timeline">
      <label className="setting-name" htmlFor="export-timeline-timeline">{words.label.studio.render.timeline}</label>
      <select id="export-timeline-timeline" className="field" value={timelineId} data-first disabled={timelines.length === 0}
        onChange={event => { setTimelineId(event.target.value); setProblem(null); }} data-test="export-timeline-timeline">
        {timelines.map(each => <option key={each.id} value={each.id}>{each.name}</option>)}
      </select>
      {timeline === null && <p className="caption" data-test="export-timeline-none">{t('No timeline to export')}</p>}

      <fieldset className="exchange-choice">
        <legend className="setting-name">{t('Format')}</legend>
        {EXPORT_FORMATS.map(each => <label key={each.id}>
          <input type="radio" name="export-timeline-format" checked={format === each.id} onChange={() => { setFormat(each.id); setProblem(null); }}
            data-test={`export-format-${each.id}`} />{each.words ? `${t(each.words)} (.${each.ending})` : each.name}
        </label>)}
      </fieldset>

      {oneTrack && <>
        <label className="setting-name" htmlFor="export-timeline-track">{t('Video track')}</label>
        <select id="export-timeline-track" className="field" value={track?.id ?? ''} disabled={tracks.length === 0}
          onChange={event => setTrackId(event.target.value)} data-test="export-timeline-track">
          {tracks.map(each => <option key={each.id} value={each.id}>{each.name === each.id ? each.id : `${each.id} · ${each.name}`}</option>)}
        </select>
        {timeline !== null && track === null && <p className="caption" role="alert" data-test="export-timeline-no-track">{t('This timeline has no video track')}</p>}
      </>}

      {format === 'edl' && <>
        <label className="setting-name" htmlFor="export-timeline-cdl">{t('CDL of each clip')}</label>
        <select id="export-timeline-cdl" className="field" value={cdl} onChange={event => setCdl(event.target.value as CdlForm | '')} data-test="export-timeline-cdl">
          <option value="">{t('Not written')}</option>
          <option value="comments">{t('As comments in the EDL')}</option>
          <option value="reference">{t('By reference to a collection')}</option>
        </select>
      </>}

      {withClips && <>
        <label className="exchange-check"><input type="checkbox" checked={luts} onChange={event => setLuts(event.target.checked)} data-test="export-timeline-luts" />
          {t('A LUT for each graded clip')}</label>
        {luts && <p className="caption">{t('The folder for the LUTs is asked for after the file')}</p>}
      </>}

      {format === 'fcpxml' && <label className="exchange-check">
        <input type="checkbox" checked={flatten} onChange={event => setFlatten(event.target.checked)} data-test="export-timeline-flatten" />
        {t('Flatten multicam clips')}</label>}

      {problem !== null && <p className="exchange-problem" role="alert" data-test="export-timeline-refused">
        {t('The timeline could not be exported')}
        <span className="caption" lang="en" title={problem}>{problem}</span>
      </p>}
    </form>
  </Sheet>;
}

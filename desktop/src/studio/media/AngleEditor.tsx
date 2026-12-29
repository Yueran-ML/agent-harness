import { useEffect, useState } from 'react';
import { Sheet } from '../../app/Sheet';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import { callEngine, type Media, type MulticamAngle, type Timeline } from '../engine';
import type { Change } from '../timeline/commands';
import { materialLength } from '../timeline/drop';
import { useMulticamText } from './MakeMulticam';

type Row = { angle: MulticamAngle; append: Media[] };
type Source = { revision: number; timeline: Timeline; media: Media[] };

function changes(source: Source, rows: Row[]): Change[] {
  const { timeline } = source;
  const ops: Change[] = [];
  const angles = rows.map(({ angle, append }, index) => {
    const result = { ...angle, name: angle.name.trim() };
    let at = 0;
    for (const track of timeline.tracks) {
      if (track.kind === 'subtitle' || track.id !== angle[track.kind]) continue;
      for (const clip of track.clips) at = Math.max(at, clip.start + clip.length);
    }
    for (const media of append) {
      for (const kind of ['video', 'audio'] as const) {
        if (result[kind] || !media.facts[kind]) continue;
        const id = '$camera' + index + kind;
        result[kind] = id;
        ops.push({ op: 'add_track', timeline: timeline.id,
          track: { id, kind, name: result.name, enabled: true, locked: false, clips: [], transitions: [] } });
      }
      ops.push({ edit: 'overwrite', timeline: timeline.id, at, source: { kind: 'media', media: media.id },
        video_track: media.facts.video ? result.video ?? null : null, audio_track: media.facts.audio ? result.audio ?? null : null });
      at += materialLength(media, timeline.rate);
    }
    return result;
  });
  ops.push({ op: 'set_timeline', id: timeline.id, multicam: { ...timeline.multicam!, angles } });
  return ops;
}

export function AngleEditor({ id, bridge, session, onClose }: {
  id: string; bridge: Pick<EngineBridge, 'call'>; session: number; onClose: () => void;
}) {
  const t = useMulticamText();
  const words = useWords();
  const [source, setSource] = useState<Source | null>(null);
  const [rows, setRows] = useState<Row[]>([]);
  const [video, setVideo] = useState('');
  const [audio, setAudio] = useState('');
  const [pending, setPending] = useState(false);
  const [problem, setProblem] = useState('');
  useEffect(() => {
    let live = true;
    void callEngine(bridge, 'project.get', {}, { expectedSession: session }).then(({ project, revision }) => {
      if (!live) return;
      const timeline = project.timelines.find(item => item.id === id);
      if (!timeline?.multicam) { setProblem(words.hint.studio.mediaEditFailed); return; }
      setSource({ timeline, revision, media: project.media });
      setRows(timeline.multicam.angles.map(angle => ({ angle, append: [] })));
    }, error => { if (live) setProblem(String(error)); });
    return () => { live = false; };
  }, [bridge, id, session, words]);
  const save = async () => {
    if (!source || pending) return;
    setPending(true);
    try {
      await callEngine(bridge, 'transaction.apply', { revision: source.revision, ops: changes(source, rows) }, { expectedSession: session });
      onClose();
    } catch (error) { setProblem(String(error)); setPending(false); }
  };
  const move = (from: number, to: number) => {
    const next = rows.slice();
    [next[from], next[to]] = [next[to], next[from]];
    setRows(next);
  };
  const mediaPicker = (index?: number) => {
    const label = t(index === undefined ? 'New angle from media' : 'Append clip');
    return <select className="field" value="" aria-label={label} disabled={index === undefined && rows.length >= 64}
      onChange={event => {
        const file = source?.media.find(m => m.id === event.target.value);
        if (!file) return;
        setRows(index === undefined ? [...rows, { angle: { name: file.name.slice(0, 255) }, append: [file] }]
          : rows.map((row, i) => i === index ? { ...row, append: [...row.append, file] } : row));
      }}>
      <option value="">{label}</option>
      {source?.media.map(m => <option key={m.id} value={m.id}>{m.name}</option>)}
    </select>;
  };
  return <Sheet title={t('Edit angles')} onClose={onClose} foot={<>
    <button type="button" className="btn" onClick={onClose}>{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={pending || !rows.length || rows.some(row => !row.angle.name.trim())}
      onClick={() => void save()}>{t('Done')}</button>
  </>}>
    <fieldset disabled={pending || !source} className="exchange-dialog">
      <legend>{source?.timeline.name}</legend>
      {rows.map(({ angle, append }, index) => <div key={index}>
        <input aria-label={t('Angle Name')} className="field" value={angle.name} maxLength={255} onChange={event =>
          setRows(rows.map((row, i) => i === index ? { ...row, angle: { ...angle, name: event.target.value } } : row))} />
        <button type="button" aria-label={t('Move up')} disabled={!index} onClick={() => move(index, index - 1)}>↑</button>
        <button type="button" aria-label={t('Move down')} disabled={index === rows.length - 1} onClick={() => move(index, index + 1)}>↓</button>
        {mediaPicker(index)}
        {append.map((file, at) => <button type="button" key={at} onClick={() => setRows(rows.flatMap((row, i) => {
          if (i !== index) return [row];
          const rest = append.filter((_, j) => at !== j);
          return rest.length || angle.video || angle.audio ? [{ ...row, append: rest }] : [];
        }))}>{file.name} ×</button>)}
      </div>)}
      <p className="caption">{t('New angles start at frame zero. Additional clips follow the last clip in their angle.')}</p>
      {mediaPicker()}
      {(['video', 'audio'] as const).map(kind => <label key={kind}>
        {t(kind === 'video' ? 'Video track' : 'Audio track')}
        <select className="field" value={kind === 'video' ? video : audio} onChange={e => (kind === 'video' ? setVideo : setAudio)(e.target.value)}>
          <option value="">—</option>
          {source?.timeline.tracks.filter(track => track.kind === kind && !rows.some(row => row.angle[kind] === track.id))
            .map(track => <option key={track.id} value={track.id}>{track.name}</option>)}
        </select>
      </label>)}
      <button type="button" disabled={(!video && !audio) || rows.length >= 64} onClick={() => {
        const name = source?.timeline.tracks.find(track => track.id === (video || audio))?.name || String(rows.length + 1);
        setRows([...rows, { angle: { name, ...(video ? { video } : {}), ...(audio ? { audio } : {}) }, append: [] }]);
        setVideo(''); setAudio('');
      }}>{t('Add angle')}</button>
    </fieldset>
    {problem && <p role="alert">{problem}</p>}
  </Sheet>;
}

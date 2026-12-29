import { useCallback, useState, type FormEvent } from 'react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { EngineBridge } from '../../bridge';
import type { MulticamText } from '../../messages/multicam';
import { EngineError } from '../engine';
import type { AngleNames, Media, MulticamCreated, MulticamSync } from '../engine';
import '../exchange/exchange.css';
import './multicam.css';
import { useSyncJob, type SyncProgress } from './syncJob';

/** Says a word of making a multicam clip by its English. */
export type SayMulticam = (key: MulticamText) => string;

/** The words of making a multicam clip: the same function while the language is the same. */
export function useMulticamText(): SayMulticam {
  const text = useWords().label.studio.multicam;
  return useCallback((key: MulticamText) => text[key], [text]);
}

/** The ways of Angle Sync, in the order of the dialog of DaVinci Resolve (p. 891), with their words. */
const SYNCS: readonly (readonly [MulticamSync, MulticamText])[] = [
  ['timecode', 'Timecode'], ['in', 'In'], ['out', 'Out'], ['sound', 'Sound'],
];

/** The ways of Angle Name (p. 891), with their words. */
const NAMES: readonly (readonly [AngleNames, MulticamText])[] = [
  ['sequential', 'Sequential'], ['angle', 'Angle'], ['camera', 'Camera'], ['name', 'Clip Name'],
];

/** What the engine says of media that it could not lay, in words. */
export const REASONS: Readonly<Record<string, MulticamText>> = {
  before_start: 'Before the start of the timeline', no_match: 'No recording overlaps it', no_timecode: 'No timecode', no_mark: 'No In or Out point', no_audio: 'No sound', cannot_read: 'The file could not be read',
  no_overlap: 'No sound in common was found', low_confidence: 'The match is not sure enough', silent: 'Silent',
};

export function syncFailure(error: unknown, name: (id: string) => string, t: SayMulticam): string {
  const failed = error instanceof EngineError ? (error.data as { unsynced?: unknown } | null)?.unsynced : undefined;
  if (!Array.isArray(failed) || !failed.length) return error instanceof Error ? error.message : String(error);
  return failed.map(({ media, clip, reason }) => name(media ?? clip) + ' · ' + (REASONS[reason] ? t(REASONS[reason]) : reason)).join(' / ');
}

/**
 * Create New Multicam Clip Using Selected Clips (DaVinci Resolve, Reference Manual 20, pp. 890–891):
 * the name of the multicam clip, how its angles are laid against each other (Angle Sync: by
 * timecode, In or Out point, or sound) and how they are named (Angle Name). The engine makes it
 * in the bin that is open, as one step to undo, and says which media it could not lay and why;
 * those are listed, and the rest is made.
 *
 * Args:
 *   media: The media chosen, in the order of the pool, each an angle.
 *   bin: The bin that the multicam clip is kept in, or none at the root.
 *   bridge: The bridge to the engine.
 *   session: The session of the engine that the media is of.
 */
export function MakeMulticam({ timeline, media, bin, bridge, session, onClose }: {
  timeline?: string | null;
  media: readonly Media[];
  bin: string | null;
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  session: number;
  onClose: () => void;
}) {
  const words = useWords();
  const t = useMulticamText();
  const [name, setName] = useState(t('Multicam') + ' 1');
  const [sync, setSync] = useState<MulticamSync>('timecode');
  const [group, setGroup] = useState({ reel: false, camera: false, folder: false });
  const [names, setNames] = useState<AngleNames>('sequential');
  const [pending, setPending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [made, setMade] = useState<MulticamCreated | null>(null);
  // By sound the engine reads every file first, as a job: how far it is, and Cancel.
  const sound = useSyncJob(bridge, session);
  const named = name.trim();

  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    if (pending || named === '') return;
    setPending(true);
    setProblem(null);
    try {
      const params = { ...(timeline ? { timeline } : {}), media: media.map(each => each.id), sync, name: named, bin, angle_names: names, ...(t('Angle') === 'Angle' ? {} : { angle_label: t('Angle') }), ...(Object.values(group).some(Boolean) ? { same_camera: group } : {}) };
      const ended = await sound.run('multicam.create', params);
      if (!ended.cancelled) {
        const answer = ended.made as unknown as MulticamCreated;
        if (answer.unsynced.length === 0 && !answer.isolated?.length && !answer.alignments?.some(a => a.drift?.warns) && (answer.residual_frames ?? 0) <= 0.5) onClose();
        else setMade(answer);
      }
    } catch (failure) {
      setProblem(syncFailure(failure, id => media.find(each => each.id === id)?.name ?? id, t));
    }
    setPending(false);
  };

  if (made !== null) {
    const nameOf = (id: string) => media.find(each => each.id === id)?.name ?? id;
    return <Sheet key="made" title={t('Multicam clip created')} onClose={onClose} foot={
      <button type="button" className="btn btn-main" data-first onClick={onClose} data-test="multicam-done">{t('Done')}</button>
    }>
      {made.alignments?.map(a => a.drift?.warns && <p key={a.media} role="alert">{nameOf(a.media)} · {t('End drift in frames')} {a.drift.frames.toFixed(1)}</p>)}
      {(made.residual_frames ?? 0) > 0.5 && <p role="alert">{t('Pair discrepancy in frames')} {made.residual_frames?.toFixed(1)}</p>}
      {!!made.isolated?.length && <p role="alert">{words.label.studio.isolatedAngles} · {made.isolated.map(nameOf).join(', ')}</p>}
      <section className="exchange-notes" aria-label={t('Media not synced')} data-test="multicam-unsynced">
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

  return <Sheet title={t('New Multicam Clip')} onClose={onClose} foot={<>
    {sound.progress !== null && <button type="button" className="btn" onClick={sound.cancel} data-test="multicam-sync-cancel">{t('Cancel sync')}</button>}
    <button type="button" className="btn" onClick={onClose}>{words.label.cancel}</button>
    <button type="button" className="btn btn-main" disabled={pending || named === ''} onClick={() => void submit()} data-test="multicam-create">{t('Create')}</button>
  </>}>
    <form className="exchange-dialog" onSubmit={event => void submit(event)} data-test="multicam-dialog">
      <span className="setting-name">{t('Selected clips')}</span>
      <p className="exchange-file" data-test="multicam-media"><span className="mono">{media.map(each => each.name).join(', ')}</span></p>

      <label className="setting-name" htmlFor="multicam-name">{t('Multicam Clip Name')}</label>
      <input id="multicam-name" className="field" value={name} data-first autoComplete="off" spellCheck={false}
        maxLength={200} onChange={event => setName(event.target.value)} data-test="multicam-name" />

      <label className="setting-name" htmlFor="multicam-sync">{t('Angle Sync')}</label>
      <select id="multicam-sync" className="field" value={sync} onChange={event => setSync(event.target.value as MulticamSync)} data-test="multicam-sync">
        {SYNCS.map(([value, said]) => <option key={value} value={value}>{t(said)}</option>)}
      </select>
      {sync === 'sound' && <p className="caption" data-test="multicam-sound-slow">{t('Sound is read from every file first, which can take a while')}</p>}
      {sound.progress !== null && <SyncProgressLine progress={sound.progress} say={t} />}

      <label className="setting-name" htmlFor="multicam-names">{t('Angle Name')}</label>
      <select id="multicam-names" className="field" value={names} onChange={event => setNames(event.target.value as AngleNames)} data-test="multicam-names">
        {NAMES.map(([value, said]) => <option key={value} value={value}>{t(said)}</option>)}
      </select>

      <fieldset disabled={pending}>
        <legend>{t('Group clips from the same camera')}</legend>
        {(['reel', 'camera', 'folder'] as const).map(key => <label key={key}>
          <input type="checkbox" checked={group[key]} onChange={event => setGroup({ ...group, [key]: event.target.checked })} />
          {t(key === 'reel' ? 'Match reel' : key === 'camera' ? 'Match camera' : 'Match folder')}
        </label>)}
      </fieldset>
      {problem !== null && <p className="exchange-problem"  role="alert" data-test="multicam-refused">
        {t('The multicam clip could not be created')}
        <span className="caption" lang="en" title={problem}>{problem}</span>
      </p>}
    </form>
  </Sheet>;
}

/** How far a sync by sound is: the files read and the pairs matched, each of all, and a bar of both together. */
export function SyncProgressLine({ progress, say }: { progress: SyncProgress; say: SayMulticam }) {
  const { read, files, matched, pairs } = progress;
  const whole = files + pairs;
  return <div className="multicam-progress" role="status" aria-live="polite" data-test="sync-progress">
    <span className="setting-name">{say('Reading sound')}</span>
    <progress max={Math.max(whole, 1)} value={read + matched} aria-label={say('Reading sound')} />
    <span className="caption">{say('Files read')} <span className="mono">{read} / {files}</span></span>
    <span className="caption">{say('Pairs matched')} <span className="mono">{matched} / {pairs}</span></span>
  </div>;
}

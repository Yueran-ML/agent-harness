import { useCallback, useState, type FormEvent } from 'react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { EngineBridge } from '../../bridge';
import type { MulticamText } from '../../messages/multicam';
import { callEngine, type AngleNames, type Media, type MulticamCreated, type MulticamSync } from '../engine';
import '../exchange/exchange.css';
import './multicam.css';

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
const REASONS: Readonly<Record<string, MulticamText>> = {
  no_timecode: 'No timecode', no_mark: 'No In or Out point', no_audio: 'No sound', cannot_read: 'The file could not be read',
  no_overlap: 'No sound in common was found', low_confidence: 'The match is not sure enough', silent: 'Silent',
};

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
export function MakeMulticam({ media, bin, bridge, session, onClose }: {
  media: readonly Media[];
  bin: string | null;
  bridge: Pick<EngineBridge, 'call'>;
  session: number;
  onClose: () => void;
}) {
  const words = useWords();
  const t = useMulticamText();
  const [name, setName] = useState('Multicam 1');
  const [sync, setSync] = useState<MulticamSync>('timecode');
  const [names, setNames] = useState<AngleNames>('sequential');
  const [pending, setPending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [made, setMade] = useState<MulticamCreated | null>(null);
  const named = name.trim();

  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    if (pending || named === '') return;
    setPending(true);
    setProblem(null);
    try {
      const params = { media: media.map(each => each.id), sync, name: named, bin, angle_names: names };
      const answer = await callEngine(bridge, 'multicam.create', params, { expectedSession: session });
      if (answer.unsynced.length === 0) onClose();
      else setMade(answer);
    } catch (failure) {
      setProblem(failure instanceof Error ? failure.message : String(failure));
    }
    setPending(false);
  };

  if (made !== null) {
    const nameOf = (id: string) => media.find(each => each.id === id)?.name ?? id;
    return <Sheet key="made" title={t('Multicam clip created')} onClose={onClose} foot={
      <button type="button" className="btn btn-main" data-first onClick={onClose} data-test="multicam-done">{t('Done')}</button>
    }>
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

      <label className="setting-name" htmlFor="multicam-names">{t('Angle Name')}</label>
      <select id="multicam-names" className="field" value={names} onChange={event => setNames(event.target.value as AngleNames)} data-test="multicam-names">
        {NAMES.map(([value, said]) => <option key={value} value={value}>{t(said)}</option>)}
      </select>

      {problem !== null && <p className="exchange-problem" role="alert" data-test="multicam-refused">
        {t('The multicam clip could not be created')}
        <span className="caption" lang="en" title={problem}>{problem}</span>
      </p>}
    </form>
  </Sheet>;
}

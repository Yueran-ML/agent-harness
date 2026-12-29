import { useEffect, useState, useSyncExternalStore } from 'react';
import { FolderInput, Library, X } from 'lucide-react';
import { useWords } from '../../app/locale';
import { onMac } from '../../app/system';
import { Sheet } from '../../app/Sheet';
import type { EngineBridge } from '../../bridge';
import { EngineError, type EngineAnswer, type PhotoImported, type PhotoImportProgress, type PhotoOmission } from '../engine';

/** The kinds of what an import leaves out, in the order that the summary says them: what the user can do something about first. */
export const OMISSIONS: readonly PhotoOmission[] = ['icloud', 'referenced', 'missing', 'unreadable', 'not_still', 'refused', 'apple'];

/** What an import of photos did, where it was not stopped. */
export type PhotoImportDone = Exclude<PhotoImported, { cancelled: true }>;

/** What is left out by an import, grouped by its kind, in the order of `OMISSIONS`; kinds that have none are not there. */
export function leftOutByKind(done: PhotoImportDone): { kind: PhotoOmission; items: PhotoImportDone['left_out'] }[] {
  return OMISSIONS.map(kind => ({ kind, items: done.left_out.filter(each => each.kind === kind) })).filter(group => group.items.length > 0);
}

type Source = 'library' | 'folder';
/** An import of photos as the page follows it: asked about, running and how far it has come, what it did, or why it failed. */
type Run =
  | { state: 'idle' }
  | { state: 'asking'; source: Source }
  | { state: 'running'; source: Source; progress: PhotoImportProgress | null }
  | { state: 'done'; done: PhotoImportDone }
  | { state: 'cancelled' }
  | { state: 'failed'; failure: unknown };

type ImportBridge = Pick<EngineBridge, 'onEvent' | 'importAppleLibrary' | 'importPhotoFolder' | 'cancelPhotoImport'>;
const IDLE: Run = { state: 'idle' };

/**
 * The import of photos of a shell, kept above the page: it runs in the shell whether the page is shown or not, so what the page
 * says of it (how far it has come, what it did, why it failed) is kept here, for the engine of one session, and heard from the
 * shell all along; a page shown again says it where it was.
 */
export class PhotoImports {
  private kept: { session: number; run: Run } = { session: -1, run: IDLE };
  private readonly listeners = new Set<() => void>();

  constructor(private readonly bridge: ImportBridge) {
    // How far it has come, as the shell tells it among the events of the engine of this session.
    bridge.onEvent((event) => {
      const { session, run } = this.kept;
      if (event.kind !== 'photo-import' || event.session !== session || run.state !== 'running') return;
      this.set(session, { ...run, progress: { phase: event.phase, done: event.done, total: event.total } });
    });
  }

  /** What is said of the import of the engine of `session`. */
  run(session: number): Run {
    return this.kept.session === session ? this.kept.run : IDLE;
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };

  set(session: number, run: Run): void {
    this.kept = { session, run };
    for (const listener of this.listeners) listener();
  }

  /** Run an import in the shell, and keep what it says as it ends. */
  async start(session: number, source: Source, language: string, options: { hidden: boolean; people: boolean; albums: boolean }): Promise<void> {
    this.set(session, { state: 'running', source, progress: null });
    let answer: EngineAnswer<PhotoImported | null> | undefined;
    try {
      answer = source === 'library'
        ? await this.bridge.importAppleLibrary?.({ language, hidden: options.hidden, people: options.people })
        : await this.bridge.importPhotoFolder?.({ language, albums: options.albums });
      if (answer !== undefined && !answer.ok) throw new EngineError(answer.error);
    } catch (failure) {
      if (this.kept.session === session) this.set(session, { state: 'failed', failure });
      return;
    }
    if (this.kept.session !== session) return;
    const result = answer?.ok ? answer.result : null;
    if (result === null) this.set(session, IDLE);
    else if ('cancelled' in result) this.set(session, { state: 'cancelled' });
    else this.set(session, { state: 'done', done: result });
  }
}

const imports = new WeakMap<object, PhotoImports>();
/** The imports of a shell, one for its bridge. */
export function importsOf(bridge: ImportBridge): PhotoImports {
  let found = imports.get(bridge);
  if (found === undefined) {
    found = new PhotoImports(bridge);
    imports.set(bridge, found);
  }
  return found;
}

/**
 * The import of photos into the project from an Apple Photos library or a folder (`clavilux video import-photos`, which the
 * shell runs beside the studio): the commands, each asked about first with its options in a sheet, a line that says how far it
 * has come with a button that stops it, and, once it ends, what it did: how many photos, videos and albums it added, and what it
 * left out grouped by why, each kind said so that the user knows what to do. The commands are not there where the shell cannot
 * import (a browser). What it says is kept above the page (`PhotoImports`): an import that runs on while another page is shown
 * is followed again as this one is shown again.
 */
export function PhotoImport({ bridge, session, language, onProblem }: {
  bridge: Pick<EngineBridge, 'onEvent' | 'importAppleLibrary' | 'importPhotoFolder' | 'cancelPhotoImport'>;
  session: number; language: string;
  onProblem: (said: string, failure: unknown) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  const store = importsOf(bridge);
  const run = useSyncExternalStore(store.subscribe, () => store.run(session));
  const setRun = (next: Run) => store.set(session, next);
  const [hidden, setHidden] = useState(false);
  const [people, setPeople] = useState(false);
  const [albums, setAlbums] = useState(true);
  // An import that failed, here or while another page was shown, is said once.
  useEffect(() => {
    if (run.state !== 'failed') return;
    store.set(session, IDLE);
    onProblem(said.photoImportFailed, run.failure);
  }, [run]);
  const canLibrary = typeof bridge.importAppleLibrary === 'function';
  const canFolder = typeof bridge.importPhotoFolder === 'function';
  if (!canLibrary && !canFolder) return null;

  const start = (source: Source) => { void store.start(session, source, language, { hidden, people, albums }); };
  const [stopping, setStopping] = useState(false);
  useEffect(() => { if (run.state !== 'running') setStopping(false); }, [run.state]);
  const cancel = () => {
    if (stopping || !bridge.cancelPhotoImport) return;
    setStopping(true);
    const failed = (error: unknown) => {
      if (store.run(session).state !== 'running') return;
      setStopping(false);
      onProblem(words.label.studio.cancelNotSent, error);
    };
    void bridge.cancelPhotoImport().then(sent => { if (!sent) failed(new Error(words.label.studio.cancelNotSent)); }, failed);
  };
  const running = run.state === 'running';

  return <section className="photo-import" aria-label={labels.importTitle} data-test="photo-import">
    <div className="photo-tools photo-import-commands">
      {canLibrary && <button type="button" className="btn btn-quiet" disabled={running} onClick={() => setRun({ state: 'asking', source: 'library' })}
        data-test="import-library"><Library size={14} aria-hidden="true" />{labels.importLibrary}</button>}
      {canFolder && <button type="button" className="btn btn-quiet" disabled={running} onClick={() => setRun({ state: 'asking', source: 'folder' })}
        data-test="import-folder"><FolderInput size={14} aria-hidden="true" />{labels.importFolder}</button>}
    </div>
    {run.state === 'running' && <div className="photo-import-progress" role="status" data-test="import-progress">
      <span className="photo-import-phase" data-test="import-phase">
        {run.progress === null ? labels.importStarting : labels.importPhases[run.progress.phase]}
      </span>
      {run.progress !== null && <>
        <progress max={Math.max(1, run.progress.total)} value={run.progress.total ? run.progress.done : undefined} aria-label={labels.importPhases[run.progress.phase]} />
        <span className="caption" data-test="import-count">{run.progress.total === 0 ? run.progress.done : `${run.progress.done} / ${run.progress.total}`}</span>
      </>}
      {run.progress !== null && typeof bridge.cancelPhotoImport === 'function' && <button type="button" className="btn btn-quiet" disabled={stopping} onClick={cancel} data-test="import-cancel">
        {stopping ? words.label.studio.cancelWaiting : labels.importStop}
      </button>}
    </div>}
    {run.state === 'cancelled' && <div className="photo-import-summary" role="status" data-test="import-summary">
      <p data-test="import-cancelled">{said.photoImportStopped}</p>
      <button type="button" className="icon-btn" aria-label={words.label.close} title={words.label.close} onClick={() => setRun({ state: 'idle' })}
        data-test="import-close"><X size={13} /></button>
    </div>}
    {run.state === 'done' && <Summary done={run.done} onClose={() => setRun({ state: 'idle' })} />}
    {run.state === 'asking' && <Sheet title={run.source === 'library' ? labels.importLibraryTitle : labels.importFolderTitle}
      onClose={() => setRun({ state: 'idle' })} foot={<>
        <button type="button" className="btn" onClick={() => setRun({ state: 'idle' })} data-first>{words.label.cancel}</button>
        <button type="button" className="btn btn-main" onClick={() => start(run.source)} data-test="import-start">
          {run.source === 'library' ? labels.importChooseLibrary : labels.importChooseFolder}
        </button>
      </>}>
      {run.source === 'library' ? <div className="photo-import-options">
        <p className="caption">{said.photoImportLibrary}</p>
        <label className="photo-check"><input type="checkbox" checked={hidden} onChange={event => setHidden(event.target.checked)}
          data-test="import-hidden" />{labels.importHidden}</label>
        <label className="photo-check"><input type="checkbox" checked={people} onChange={event => setPeople(event.target.checked)}
          data-test="import-people" />{labels.importPeople}</label>
      </div> : <div className="photo-import-options">
        <p className="caption">{said.photoImportFolder}</p>
        <label className="photo-check"><input type="checkbox" checked={albums} onChange={event => setAlbums(event.target.checked)}
          data-test="import-albums" />{labels.importAlbums}</label>
      </div>}
    </Sheet>}
  </section>;
}

/** What an import did: its counts, what it left out grouped by why, and its notes. */
function Summary({ done, onClose }: { done: PhotoImportDone; onClose: () => void }) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  // On a Mac the library is read where it lies: nothing of it is copied to another computer.
  const leftOutWhy = (kind: PhotoOmission) => (onMac() && (kind === 'icloud' || kind === 'referenced') ? said.leftOutMac[kind] : said.leftOut[kind]);
  const groups = leftOutByKind(done);
  const unlisted = done.left_out_count - done.left_out.length;
  const counts: [string, string, number][] = [
    ['imported-photos', labels.importedPhotos, done.photos], ['imported-already', labels.importedAlready, done.already],
    ['imported-videos', labels.importedVideos, done.videos], ['imported-albums', labels.importedAlbums, done.albums],
    ['imported-left-out', labels.importedLeftOut, done.left_out_count],
  ];
  return <div className="photo-import-summary" role="status" data-test="import-summary">
    <header className="photo-panel-head">
      <h3 className="overline">{labels.importDone}</h3>
      <button type="button" className="icon-btn" aria-label={words.label.close} title={words.label.close} onClick={onClose} data-test="import-close">
        <X size={13} />
      </button>
    </header>
    <dl className="photo-facts">
      {counts.map(([test, name, value]) => <div key={test}><dt>{name}</dt><dd data-test={test}>{value}</dd></div>)}
    </dl>
    {groups.map(({ kind, items }) => <details key={kind} className="photo-left-out" data-kind={kind} data-test="left-out" open={kind === 'icloud' || kind === 'referenced'}>
      <summary><span data-test="left-out-why">{leftOutWhy(kind)}</span> <span className="caption" data-test="left-out-count">{items.length}</span></summary>
      <ul>{items.map((item, at) => <li key={at} title={item.reason} data-test="left-out-name">{item.name}</li>)}</ul>
    </details>)}
    {unlisted > 0 && <p className="caption" data-test="left-out-more">{`+${unlisted}`}</p>}
    {done.notes.length > 0 && <details className="photo-left-out" data-test="import-notes">
      <summary>{labels.importNotes} <span className="caption">{done.notes_count}</span></summary>
      <ul lang="en">{done.notes.map((note, at) => <li key={at}>{note}</li>)}</ul>
    </details>}
  </div>;
}

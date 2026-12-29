import { ModelSetup } from '../ai/ModelSetup';
/**
 * The People Management window (spec of the video AI round, §13.2 and §17.6; Reference Manual 20, pp. 415–417), opened by
 * Workspace > People and once Analyze clips for people is done:
 *
 * - Its bins, at the left: People (every person of the project), one for each person (their faces), and Other People (the faces of
 *   nobody, `unassigned`). A bin of a person and Other People take faces dropped on them.
 * - People shows a cell for each person: their face (`people.face` of the face that shows them), their name and their role, which
 *   are written as they are typed and left (`set_person`; a name is written to the People of the media the person is seen in, as
 *   the manual's keywords are), and how many faces are theirs. A cell takes faces dropped on it.
 * - A person's bin and Other People show the faces, which are picked (a click, Ctrl for more, Shift for a run) and dragged onto a
 *   person, onto Other People (Untag) or onto New Person; or given by the buttons Untag, New Person and Tag As
 *   (`people.assign`, one step a media, the faces then tagged by hand: the analysis moves them no more).
 * - Reset Face Database asks first, then takes every face and every person away from the project (`people.reset`, one step).
 *
 * Where the models that find faces and tell them apart are not installed, it says so above, with Download (the AI models panel).
 * The faces never leave the project's folder (research Q5): the window shows them, and keeps their pictures while it is open.
 */
import { useCallback, useEffect, useMemo, useRef, useState, type DragEvent, type KeyboardEvent, type MouseEvent } from 'react';
import { Hand, ScanFace, UserPlus, Users, UserX } from 'lucide-react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { PeopleLabel } from '../../messages/people';
import { applyWith, problemOf, type AiContext, type AiWindowProps } from '../ai/context';
import { callEngine, type Op } from '../engine';
import { FaceCache, useFace, type FaceShown } from './faces';
import {
  assignee, byMedia, draggedFaces, faceKey, facesDragData, facesNamed, FACES_DRAG, listedOf, NO_ONE, type FacesTo, type Listed, type ListedFace,
  type ListedPerson, type PeopleAnswered,
} from './listed';
import { cleanName, LONGEST_NAME, nameOps, roleOps } from './naming';
import './people.css';

/** What the windows of the AI tools give the People Management window. */
export type PeopleWindowProps = AiWindowProps;

/** The models that find faces and tell them apart (spec §13.2, D30). */
export const FACE_MODELS: readonly string[] = ['yunet', 'sface'];

/** The states of a model that is there to run. */
const PRESENT: ReadonlySet<string> = new Set(['installed', 'imported']);

/** What the window shows: every person, one person's faces, or the faces of nobody. */
type Shown = { kind: 'all' } | { kind: 'person'; id: string } | { kind: 'others' };

/** No face picked. */
const NONE: ReadonlySet<string> = new Set();

/** The words of the window's labels. */
type Labels = Readonly<Record<PeopleLabel, string>>;

/** The people of the project as `people.list` tells them: asked at each revision and again after the window changed them. */
function usePeople(ctx: AiContext): { listed: Listed; loading: boolean; failed: boolean; again: () => void } {
  const { bridge, session, revision } = ctx;
  const [loading, setLoading] = useState(true);
  const [listed, setListed] = useState<Listed>(NO_ONE);
  const [failed, setFailed] = useState(false);
  const [asked, setAsked] = useState(0);
  useEffect(() => {
    let gone = false;
    setLoading(true);
    callEngine(bridge, 'people.list', {}, { expectedSession: session }).then((answer) => {
      if (gone) return;
      const told: PeopleAnswered = answer;
      setListed(listedOf(told));
      setFailed(false);
    }, () => { if (!gone) setFailed(true); }).finally(() => { if (!gone) setLoading(false); });
    return () => { gone = true; };
  }, [bridge, session, revision, asked]);
  const again = useCallback(() => setAsked(count => count + 1), []);
  return { listed, loading, failed, again };
}

/** Whether a model that finds or tells faces apart is listed and is not there (`ai.models`, read once a window). */
function useFaceModelsMissing(ctx: AiContext): string[] {
  const { bridge, session } = ctx;
  const [missing, setMissing] = useState<string[]>([]);
  useEffect(() => {
    let gone = false;
    callEngine(bridge, 'ai.models', {}, { expectedSession: session }).then((listed) => {
      if (gone) return;
      const models = Array.isArray(listed?.models) ? listed.models : [];
      setMissing(models.filter(model => FACE_MODELS.includes(model.id) && !PRESENT.has(model.state)).map(model => model.id));
    }, () => { /* Without the list, nothing is said of the models. */ });
    return () => { gone = true; };
  }, [bridge, session]);
  return missing;
}

/** A person's name as the window says it: their own, else Unnamed. */
const nameOf = (labels: Labels, person: ListedPerson): string => (person.name === '' ? labels.Unnamed : person.name);

/** A field of a name or a role: written once it is left or Enter is pressed, put back by Escape. */
function NameField({ value, placeholder, label, onCommit, test }: {
  value: string; placeholder: string; label: string; onCommit: (typed: string) => void; test: string;
}) {
  const [typed, setTyped] = useState(value);
  useEffect(() => { setTyped(value); }, [value]);
  const commit = () => {
    if (cleanName(typed) === value) setTyped(value);
    else onCommit(typed);
  };
  const keys = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === 'Enter') {
      event.preventDefault();
      event.currentTarget.blur();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      setTyped(value);
    }
  };
  return <input className="field people-field" value={typed} placeholder={placeholder} aria-label={label} maxLength={LONGEST_NAME} autoComplete="off"
    spellCheck={false} onChange={event => setTyped(event.target.value)} onBlur={commit} onKeyDown={keys} onClick={event => event.stopPropagation()}
    data-test={test} />;
}

/** The picture of a face, asked of the engine; the mark of a face while it comes, or where it could not be made. */
function FaceImage({ cache, face, label }: { cache: FaceCache; face: FaceShown | null; label: string }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [visible, setVisible] = useState(typeof IntersectionObserver !== 'function');
  useEffect(() => {
    if (!ref.current || typeof IntersectionObserver !== 'function') return;
    const observer = new IntersectionObserver(entries => setVisible(!!entries[0]?.isIntersecting), { rootMargin: '60px' });
    observer.observe(ref.current);
    return () => observer.disconnect();
  }, []);
  const { image, failed } = useFace(cache, visible ? face : null);
  return <span ref={ref} className="people-face" data-failed={failed || undefined}>
    {image !== null ? <img src={image} alt={label} draggable={false} /> : <ScanFace size={28} aria-hidden="true" />}
  </span>;
}

/** What a part of the window that takes faces dropped on it is given: the handlers of a drag over it and of a drop. */
interface DropProps { onDragLeave: (event: DragEvent) => void; onDragOver: (event: DragEvent) => void; onDrop: (event: DragEvent) => void }

/** A person's cell of People: their face, their name and role to write, and how many faces are theirs. */
function PersonCard({ person, cache, labels, drop, onShow, onName, onRole }: {
  person: ListedPerson; cache: FaceCache; labels: Labels; drop: DropProps; onShow: () => void; onName: (typed: string) => void; onRole: (typed: string) => void;
}) {
  const name = nameOf(labels, person);
  return <li className="people-card" data-person={person.id} data-test="person" {...drop}>
    <button type="button" className="people-card-face" title={name} onClick={onShow} data-test="person-show">
      <FaceImage cache={cache} face={person.sample} label={name} />
    </button>
    <NameField value={person.name} placeholder={labels.Unnamed} label={labels.Name} onCommit={onName} test="person-name" />
    <NameField value={person.role} placeholder={labels.Role} label={labels.Role} onCommit={onRole} test="person-role" />
    <span className="caption" data-test="person-faces">{labels['Faces: {n}'].replace('{n}', String(person.tracks))}</span>
  </li>;
}

/** The keys held as a face is picked: Ctrl or ⌘ for one more, Shift for a run. */
type Held = Pick<MouseEvent, 'ctrlKey' | 'metaKey' | 'shiftKey'>;

/** A face of a person's bin or of Other People: picked by a click, dragged onto who it is given to. */
function FaceTile({ face, picked, cache, labels, onPick, onDrag }: {
  face: ListedFace; picked: boolean; cache: FaceCache; labels: Labels; onPick: (face: ListedFace, held: Held) => void;
  onDrag: (face: ListedFace, data: DataTransfer) => void;
}) {
  // Space and Enter pick it as a click does, with Ctrl for one more and Shift for a run.
  const keys = (event: KeyboardEvent<HTMLLIElement>) => {
    if (event.key !== ' ' && event.key !== 'Enter') return;
    event.preventDefault();
    onPick(face, event);
  };
  return <li role="option" aria-selected={picked} className="people-face-tile" tabIndex={0} draggable data-face={faceKey(face)}
    data-manual={face.manual || undefined} data-test="face" onClick={event => onPick(face, event)} onKeyDown={keys}
    onDragStart={event => onDrag(face, event.dataTransfer)}>
    <FaceImage cache={cache} face={face} label={labels.People} />
    {face.manual && <span className="people-manual" title={labels['Tagged by hand']}><Hand size={12} aria-hidden="true" /></span>}
  </li>;
}

/** The People Management window. */
export function PeopleWindow({ ctx, onClose }: PeopleWindowProps) {
  const words = useWords();
  const labels = words.label.studio.people;
  const hints = words.hint.studio.people;
  const { bridge, session } = ctx;
  const cache = useMemo(() => new FaceCache(bridge, session), [bridge, session]);
  const people = usePeople(ctx);
  const missing = useFaceModelsMissing(ctx);
  const { listed } = people;
  const [shown, setShown] = useState<Shown>({ kind: 'all' });
  const [picked, setPicked] = useState<ReadonlySet<string>>(NONE);
  const anchor = useRef<string | null>(null);
  const [resetting, setResetting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<{ said: string; detail: string } | null>(null);

  // A person shown who is there no more (taken away, or not listed yet): People is shown meanwhile.
  const person = shown.kind === 'person' ? listed.people.find(each => each.id === shown.id) ?? null : null;
  const view: Shown = shown.kind === 'person' && person === null ? { kind: 'all' } : shown;
  const faces = view.kind === 'others' ? listed.others : person?.faces ?? [];
  const pickedFaces = facesNamed(faces, picked);
  const show = (next: Shown) => {
    setShown(next);
    setPicked(NONE);
    anchor.current = null;
  };

  /** Write what a name or a role became, as one step; what the engine refused is said in the window. */
  const write = (ops: Op[]) => {
    if (ops.length === 0) return;
    setProblem(null);
    void applyWith(bridge, session, ctx.revision, ops, detail => setProblem({ said: hints['The name or the role could not be written.'], detail }));
  };

  /** Give faces to whom they are dropped on or given: one `people.assign` a media, each at the revision of the one before. */
  const give = async (given: readonly { media: string; track: number }[], to: FacesTo) => {
    const groups = byMedia(given);
    if (groups.length === 0 || busy) return;
    setBusy(true);
    setProblem(null);
    let revision = ctx.revision;
    let whom = assignee(to);
    try {
      for (const group of groups) {
        const answer = await callEngine(bridge, 'people.assign', { media: group.media, tracks: group.tracks, person: whom, revision }, { expectedSession: session });
        revision = answer.revision;
        // The faces of the next media go to the new person that the first made.
        if (whom !== null && typeof whom === 'object' && typeof answer.person === 'string') whom = answer.person;
      }
      setPicked(NONE);
      anchor.current = null;
      if ('new' in to && typeof whom === 'string') setShown({ kind: 'person', id: whom });
    } catch (failure) {
      setProblem({ said: hints['The faces could not be tagged.'], detail: problemOf(failure) });
    } finally {
      setBusy(false);
      people.again();
    }
  };

  const reset = async () => {
    setBusy(true);
    setProblem(null);
    try {
      await callEngine(bridge, 'people.reset', { revision: ctx.revision }, { expectedSession: session });
      show({ kind: 'all' });
    } catch (failure) {
      setProblem({ said: hints['The face database could not be reset.'], detail: problemOf(failure) });
    } finally {
      setBusy(false);
      setResetting(false);
      people.again();
    }
  };

  /** What takes faces dropped on it: given to `to`. */
  const dropOn = (to: FacesTo): DropProps => ({
    onDragLeave: event => event.currentTarget.removeAttribute('data-dropping'),
    onDragOver: (event) => {
      if (!event.dataTransfer.types.includes(FACES_DRAG)) return;
      event.preventDefault();
      event.currentTarget.setAttribute('data-dropping', 'true');
      event.dataTransfer.dropEffect = 'move';
    },
    onDrop: (event) => {
      event.currentTarget.removeAttribute('data-dropping');
      if (!event.dataTransfer.types.includes(FACES_DRAG)) return;
      event.preventDefault();
      void give(draggedFaces(event.dataTransfer.getData(FACES_DRAG), session), to);
    },
  });

  /** Pick a face: alone, one more (Ctrl or ⌘), or every face from the one picked last (Shift), in the order shown. */
  const pick = (face: ListedFace, event: Held) => {
    const key = faceKey(face);
    if (event.shiftKey && anchor.current !== null) {
      const keys = faces.map(faceKey);
      const from = keys.indexOf(anchor.current);
      const to = keys.indexOf(key);
      if (from >= 0 && to >= 0) {
        setPicked(new Set(keys.slice(Math.min(from, to), Math.max(from, to) + 1)));
        return;
      }
    }
    anchor.current = key;
    if (event.ctrlKey || event.metaKey) {
      setPicked((old) => {
        const next = new Set(old);
        if (next.has(key)) next.delete(key);
        else next.add(key);
        return next;
      });
    } else setPicked(new Set([key]));
  };

  /** A drag of a face: the faces picked where it is one of them, else it alone (which is then picked). */
  const drag = (face: ListedFace, data: DataTransfer) => {
    const key = faceKey(face);
    const dragged = picked.has(key) ? pickedFaces : [face];
    if (!picked.has(key)) setPicked(new Set([key]));
    data.setData(FACES_DRAG, facesDragData(session, dragged));
    data.effectAllowed = 'move';
  };

  const nothing = listed.people.length === 0 && listed.others.length === 0 && listed.unassigned === 0;
  const titles = new Map(listed.people.map((each, i) => [each.id, each.name || labels.Unnamed + ' ' + (i + 1)]));
  const others = listed.people.filter(each => view.kind !== 'person' || each.id !== view.id);
  const mainLabel = view.kind === 'all' ? labels.People : person === null ? labels['Other People'] : nameOf(labels, person);

  /** What shows a bin: a click, or Space or Enter where it has the keyboard. */
  const opens = (next: Shown) => ({
    tabIndex: 0,
    onClick: () => show(next),
    onKeyDown: (event: KeyboardEvent<HTMLLIElement>) => {
      if (event.key !== ' ' && event.key !== 'Enter') return;
      event.preventDefault();
      show(next);
    },
  });
  const bins = <ul className="people-bins" role="listbox" aria-label={labels['People Management']} data-test="people-bins">
    <li role="option" aria-selected={view.kind === 'all'} className="people-bin" {...opens({ kind: 'all' })} data-test="people-bin-all">
      <Users size={14} aria-hidden="true" /><span className="people-bin-name">{labels.People}</span>
      <span className="caption">{listed.people.length}</span>
    </li>
    {listed.people.map(each => <li key={each.id} role="option" aria-selected={view.kind === 'person' && view.id === each.id} className="people-bin"
      data-person={each.id} {...opens({ kind: 'person', id: each.id })} data-test="people-bin" {...dropOn({ person: each.id })}>
      <FaceImage cache={cache} face={each.sample} label={titles.get(each.id) ?? labels.Unnamed} />
        <span className="people-bin-name">{titles.get(each.id)}</span><span className="caption">{each.tracks}</span>
    </li>)}
    <li role="option" aria-selected={view.kind === 'others'} className="people-bin" {...opens({ kind: 'others' })} data-test="people-bin-others"
      {...dropOn({ untag: true })}>
      <UserX size={14} aria-hidden="true" /><span className="people-bin-name">{labels['Other People']}</span>
      <span className="caption">{listed.unassigned}</span>
    </li>
  </ul>;

  const everyone = <>
    <p className="caption">{hints['A name given here is written to the People of the media that the person is seen in.']}</p>
    <ul className="people-cards" data-test="people-cards">
      {listed.people.map(each => <PersonCard key={each.id} person={each} cache={cache} labels={labels} drop={dropOn({ person: each.id })}
        onShow={() => show({ kind: 'person', id: each.id })} onName={typed => write(nameOps(ctx.project, each.id, typed, each.media))}
        onRole={typed => write(roleOps(ctx.project, each.id, typed))} />)}
    </ul>
  </>;

  const facesShown = <>
    {person !== null && <div key={person.id} className="people-person" data-person={person.id} data-test="people-person">
      <FaceImage cache={cache} face={person.sample} label={nameOf(labels, person)} />
      <NameField value={person.name} placeholder={labels.Unnamed} label={labels.Name} test="person-name"
        onCommit={typed => write(nameOps(ctx.project, person.id, typed, person.media))} />
      <NameField value={person.role} placeholder={labels.Role} label={labels.Role} test="person-role"
        onCommit={typed => write(roleOps(ctx.project, person.id, typed))} />
    </div>}
    <div className="people-tools" role="toolbar" aria-label={labels['Tag As']}>
      {view.kind === 'person' && <button type="button" className="btn btn-quiet" disabled={pickedFaces.length === 0 || busy}
        onClick={() => void give(pickedFaces, { untag: true })} data-test="faces-untag"><UserX size={14} aria-hidden="true" />{labels.Untag}</button>}
      <button type="button" className="btn btn-quiet" disabled={pickedFaces.length === 0 || busy} onClick={() => void give(pickedFaces, { new: true })}
        data-test="faces-new-person" {...dropOn({ new: true })}><UserPlus size={14} aria-hidden="true" />{labels['New Person']}</button>
      <select className="field people-tag-as" aria-label={labels['Tag As']} value="" disabled={pickedFaces.length === 0 || busy || others.length === 0}
        onChange={(event) => { const id = event.target.value; if (id !== '') void give(pickedFaces, { person: id }); }} data-test="faces-tag-as">
        <option value="">{labels['Tag As']}</option>
        {others.map(each => <option key={each.id} value={each.id}>{titles.get(each.id)} · {each.tracks}</option>)}
      </select>
    </div>
    <p className="caption">{hints['Drag faces onto a person to tag them, onto Other People to untag them, or onto New Person.']}</p>
    <ul className="people-faces" role="listbox" aria-multiselectable aria-label={person === null ? labels['Other People'] : nameOf(labels, person)}
      data-test="people-faces">
      {faces.map(face => <FaceTile key={faceKey(face)} face={face} picked={picked.has(faceKey(face))} cache={cache} labels={labels} onPick={pick}
        onDrag={drag} />)}
    </ul>
  </>;

  const foot = resetting ? <>
    <button type="button" className="btn" onClick={() => setResetting(false)} data-test="people-reset-cancel">{labels.Cancel}</button>
    <button type="button" className="btn btn-main" disabled={busy} onClick={() => void reset()} data-test="people-reset-confirm">{labels.Reset}</button>
  </> : <>
    <button type="button" className="btn btn-quiet" disabled={busy || nothing} onClick={() => setResetting(true)} data-test="people-reset">
      {labels['Reset Face Database']}
    </button>
    <span className="people-gap" />
    <button type="button" className="btn btn-main" onClick={onClose} data-first data-test="people-close">{labels.Close}</button>
  </>;

  return <Sheet title={labels['People Management']} wide onClose={onClose} foot={foot}>
    <div className="people-window" data-view={view.kind} data-test="people-window">
      {missing.length > 0 && <p className="people-models" role="status" data-test="people-models">
        {hints['The models that find and recognize faces are not installed.']}
        <ModelSetup ids={missing} open={id => { onClose(); ctx.openSettings('ai', id); }} test="people-download" />
      </p>}
      {people.failed && <p className="people-problem" role="alert" data-test="people-failed">{hints['The people could not be listed.']}</p>}
      {problem !== null && <p className="people-problem" role="alert" data-test="people-problem">
        {problem.said}<span className="caption" title={problem.detail}>{problem.detail}</span>
      </p>}
      {resetting ? <p className="people-ask" data-test="people-reset-words">
        {hints['All analyzed faces and people will be removed from the project. Undo brings them back.']}
      </p> : nothing && people.loading ? <progress aria-label={labels.People} />
          : nothing && people.failed ? <button type="button" className="btn" onClick={people.again}>{words.label.studio.retryPeople}</button>
          : nothing ? <p className="people-empty" data-test="people-empty">
        {hints['No faces have been analyzed yet: choose media in the media pool, then Analyze clips for people in its AI Tools.']}
      </p> : <div className="people-body">
        {bins}
        <section className="people-main" aria-label={mainLabel}>
          {view.kind === 'all' ? everyone : facesShown}
        </section>
      </div>}
    </div>
  </Sheet>;
}

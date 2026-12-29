import { useReturnFocus } from './useReturnFocus';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { FolderOpen, MessageSquare, Pencil, Play, Plus, Trash2, TriangleAlert } from 'lucide-react';
import { RpcError } from '../transport';
import type { OnUnsaved } from './AssistantPanel';
import type { Workspace } from '../useWorkspace';
import { useWords } from './locale';
import {
  failureOf, formOf, schedulesOf, taskOf, WEEKDAYS, whenOf, type Every, type Schedule, type Weekday,
} from './work';

/** The codes of the service that say why a task did not run at once: it runs already, or it is not there. */
const RUNNING = 1003;
const UNKNOWN = -32602;

/** The form as it is before anything is written in it. */
const EMPTY_FORM = {
  name: '', prompt: '', every: 'day' as Every, minutes: '30', time: '09:00', minute: '0',
  weekday: 'mon' as Weekday, missed: 'run' as 'run' | 'skip',
};

/**
 * The part of the settings for the tasks that run at set times: those there are, whether each
 * runs, how it ran last, a form that adds one or changes one, a way to run one at once, and a
 * way to the conversation of its last run. Without the shell, as in a replay, there is no part for it.
 *
 * Args:
 *   onOpenRun: Open the conversation of a run, in the folder of its task.
 */
export function Schedules({ workspace, language, onOpenRun, onUnsaved, sectionRef }: {
  workspace: Workspace;
  language: string;
  sectionRef?: React.Ref<HTMLElement>;
  onUnsaved?: OnUnsaved;
  onOpenRun?: (session: string, cwd: string) => void;
}) {
  const words = useWords();
  const said = words.label.work.schedules;
  const told = words.hint.work.schedules;
  const bridge = window.clavilux?.schedules ? window.clavilux : undefined;
  const [tasks, setTasks] = useState<Schedule[] | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // A task runs in the folder of the project that is open, unless another one is chosen.
  const home = workspace.chat ? '' : workspace.folder ?? '';
  const [cwd, setCwd] = useState(home);
  const [form, setForm] = useState(EMPTY_FORM);
  // The task that the form holds to be changed, by its id. Null where the form adds one.
  const [editing, setEditing] = useState<string | null>(null);
  const task = taskOf({ ...form, cwd });
  // The task whose removal is asked about, by its id. The keyboard begins at the answer that changes nothing.
  const [asking, setAsking] = useState<string | null>(null);
  const returnTo = useReturnFocus(asking);
  const keep = useRef<HTMLButtonElement>(null);
  useEffect(() => { if (asking !== null) keep.current?.focus(); }, [asking]);
  // What became of a task that was asked to run at once, where it did not: by its id.
  const [notRun, setNotRun] = useState<{ id: string; said: string } | null>(null);
  const nameField = useRef<HTMLInputElement>(null);

  const revision = useRef(0);
  const list = async () => {
    if (!bridge) return;
    const request = ++revision.current;
    try {
      const next = schedulesOf(await bridge.schedules({ what: 'list' }));
      if (request === revision.current) setTasks(next);
    } catch (problem) {
      if (request === revision.current) setFailed(`${told.failed} ${failureOf(problem)}`);
    }
  };
  const asked = async (what: () => Promise<unknown>) => {
    if (!bridge) return;
    setBusy(true);
    setFailed(null);
    try {
      await what();
      await list();
      return true;
    } catch (problem) {
      setFailed(`${told.failed} ${failureOf(problem)}`);
      return false;
    } finally {
      setBusy(false);
    }
  };
  // Refresh when a run starts or ends.
  useEffect(() => {
    void list();
  }, [workspace.scheduled?.told, workspace.scheduleCount]);

  const clear = () => {
    setForm(EMPTY_FORM);
    setCwd(home);
    setEditing(null);
  };
  const save = async () => {
    if (!bridge || busy || task === null) {
      nameField.current?.scrollIntoView({ block: 'center' });
      return false;
    }
    const id = editing;
    if (await asked(() => bridge.schedules(id === null ? { what: 'add', task } : { what: 'edit', id, task }))) {
      clear();
      return true;
    }
    return false;
  };
  const original = tasks?.find(one => one.id === editing);
  const before = original ? formOf(original) : EMPTY_FORM;
  const dirty = cwd !== (original?.cwd ?? home) || (Object.keys(form) as (keyof typeof form)[]).some(k => form[k] !== before[k]);
  useLayoutEffect(() => {
    onUnsaved?.(dirty || busy ? save : null);
    return () => onUnsaved?.(null);
  });
  if (!bridge) return null;
  if (tasks === null) return <section className="setting" ref={sectionRef}>
    <h3>{said.title}</h3>
    {failed && <p role="alert">{failed}</p>}
  </section>;
  const edit = (one: Schedule) => {
    setForm(formOf(one));
    setCwd(one.cwd);
    setEditing(one.id);
    setFailed(null);
    nameField.current?.focus();
  };
  const remove = async (id: string) => {
    if (await asked(() => bridge.schedules({ what: 'remove', id }))) {
      setAsking(null);
      if (editing === id) clear();
    }
  };
  // A task is run at once by the service of the project that is open: a chat runs none.
  const canRun = workspace.connected && workspace.hasProject && !workspace.chat && workspace.mode === 'service';
  const runNow = async (id: string) => {
    setBusy(true);
    setNotRun(null);
    try {
      await workspace.runSchedule(id);
    } catch (problem) {
      const code = problem instanceof RpcError ? problem.code : null;
      setNotRun({
        id, said: code === RUNNING ? told.running : code === UNKNOWN ? told.unknown : `${told.runFailed} ${failureOf(problem)}`,
      });
    } finally {
      // The run has begun, and the list says so; or it says how the run that could not begin ended.
      await list().catch(() => {});
      setBusy(false);
    }
  };
  const askedAbout = tasks.find(one => one.id === asking) ?? null;
  const edited = tasks.find(one => one.id === editing) ?? null;
  const choose = async () => {
    const chosen = await workspace.pickFolder(language);
    if (chosen !== null) setCwd(chosen);
  };
  const field = <K extends keyof typeof form>(key: K) => (value: typeof form[K]) => setForm(current => ({ ...current, [key]: value }));

  return <section className="setting" ref={sectionRef} data-test="schedules">
    <h3>{said.title}</h3>
    <p className="caption">{told.about}</p>
    {tasks.length === 0 && <p className="caption" data-test="schedules-none">{told.none}</p>}
    {tasks.length > 0 && <ul className="work-list" data-test="schedules-list">
      {tasks.map(one => <li key={one.id} className="work-item" data-test="schedule">
        <div className="work-words">
          <strong>{one.name}</strong>
          <span className="caption">{whenOf(words, one)} · <span className="mono">{one.cwd}</span></span>
          {one.last !== null && one.lastEnd !== null && <span className="caption" data-test="schedule-last">
            {said.last(Intl.DateTimeFormat(language, { dateStyle: 'short', timeStyle: 'short' }).format(one.last), one.lastEnd === 'blocked' ? words.hint.work.blockedTask : one.lastEnd)}
          </span>}
          {notRun?.id === one.id && <span className="caption" data-tone="warn" role="alert" data-test="schedule-not-run">{notRun.said}</span>}
          {one.lastSession !== null && one.lastEnd !== 'running' && onOpenRun && <button
            type="button"
            className="btn btn-quiet work-link"
            onClick={() => onOpenRun(one.lastSession!, one.cwd)}
            data-test="schedule-open-run"
          >
            <MessageSquare size={13} aria-hidden="true" />{said.openRun}
          </button>}
        </div>
        <label className="check">
          <input
            type="checkbox"
            checked={one.enabled}
            disabled={busy}
            onChange={event => void asked(() => bridge.schedules({ what: event.target.checked ? 'enable' : 'disable', id: one.id }))}
            data-test="schedule-on"
          />
          {said.on}
        </label>
        {one.lastEnd === 'running' && <button type="button" className="btn btn-bad"
          disabled={busy || !canRun} onClick={() => void asked(() => workspace.stopSchedule(one.id))}
          data-test="schedule-stop">{words.label.stop}</button>}
        <button
          type="button"
          className="icon-btn"
          aria-label={said.runNow}
          title={said.runNow}
          disabled={busy || !canRun || one.lastEnd === 'running'}
          onClick={() => void runNow(one.id)}
          data-test="schedule-run"
        >
          <Play size={14} />
        </button>
        <button
          type="button"
          className="icon-btn"
          aria-label={said.edit}
          title={said.edit}
          aria-pressed={editing === one.id}
          disabled={busy}
          onClick={() => edit(one)}
          data-test="schedule-edit"
        >
          <Pencil size={14} />
        </button>
        <button
          type="button"
          className="icon-btn"
          aria-label={said.remove}
          title={said.remove}
          disabled={busy || one.lastEnd === 'running'}
          ref={returnTo(one.id)} onClick={() => setAsking(one.id)}
          data-test="schedule-remove"
        >
          <Trash2 size={14} />
        </button>
      </li>)}
    </ul>}
    {tasks.length > 0 && !canRun && <p className="caption" data-test="schedules-run-here">{told.runHere}</p>}
    {askedAbout !== null && <div className="callout" data-tone="warn" role="alert" data-test="schedule-remove-ask">
      <TriangleAlert size={15} aria-hidden="true" />
      <div className="callout-words">
        <p>{told.removeAsk(askedAbout.name)}</p>
        <div className="callout-actions">
          <button type="button" ref={keep} className="btn" disabled={busy} onClick={() => setAsking(null)} data-test="schedule-keep">
            {words.hint.cancelEdit}
          </button>
          <button type="button" className="btn btn-bad" disabled={busy || askedAbout.lastEnd === 'running'} onClick={() => void remove(askedAbout.id)} data-test="schedule-remove-sure">
            {said.remove}
          </button>
        </div>
      </div>
    </div>}

    <fieldset className="work-form" disabled={busy} style={{ border: 0, margin: 0, minWidth: 0 }} data-test="schedule-form">
      {edited !== null && <p className="caption" data-test="schedule-editing">{told.editing(edited.name)}</p>}
      <div className="setting-row">
        <label className="setting-name" htmlFor="schedule-name">{said.name}</label>
        <input id="schedule-name" ref={nameField} className="field setting-grow" value={form.name} maxLength={80} onChange={event => field('name')(event.target.value)} data-test="schedule-name" />
      </div>
      <div className="setting-row">
        <span className="setting-name">{said.folder}</span>
        <span className="mono setting-grow work-path" data-test="schedule-cwd">{cwd}</span>
        <button type="button" className="btn" onClick={() => void choose()} data-test="schedule-choose">
          <FolderOpen size={14} aria-hidden="true" />{said.chooseFolder}
        </button>
      </div>
      <label className="setting-name" htmlFor="schedule-prompt">{said.prompt}</label>
      <textarea id="schedule-prompt" className="field work-prompt" rows={3} value={form.prompt} onChange={event => field('prompt')(event.target.value)} data-test="schedule-prompt" />
      <div className="setting-row">
        <label className="setting-name" htmlFor="schedule-every">{said.every}</label>
        <select id="schedule-every" className="field" value={form.every} onChange={event => field('every')(event.target.value as Every)} data-test="schedule-every">
          {(['minutes', 'hour', 'day', 'week'] as const).map(kind => <option key={kind} value={kind}>{said.kinds[kind]}</option>)}
        </select>
        {form.every === 'minutes' && <input
          className="field work-number" type="number" min={5} aria-label={said.minutes} title={said.minutes}
          value={form.minutes} onChange={event => field('minutes')(event.target.value)} data-test="schedule-minutes"
        />}
        {form.every === 'hour' && <input
          className="field work-number" type="number" min={0} max={59} aria-label={said.minute} title={said.minute}
          value={form.minute} onChange={event => field('minute')(event.target.value)} data-test="schedule-minute"
        />}
        {form.every === 'week' && <select
          className="field" aria-label={said.weekday} value={form.weekday}
          onChange={event => field('weekday')(event.target.value as Weekday)} data-test="schedule-weekday"
        >
          {WEEKDAYS.map(day => <option key={day} value={day}>{said.days[day]}</option>)}
        </select>}
        {(form.every === 'day' || form.every === 'week') && <input
          className="field work-time" type="time" aria-label={said.at} value={form.time}
          onChange={event => field('time')(event.target.value)} data-test="schedule-time"
        />}
      </div>
      <div className="setting-row">
        <label className="setting-name" htmlFor="schedule-missed">{said.missed}</label>
        <select id="schedule-missed" className="field" value={form.missed} onChange={event => field('missed')(event.target.value as 'run' | 'skip')} data-test="schedule-missed">
          <option value="run">{said.missedKinds.run}</option>
          <option value="skip">{said.missedKinds.skip}</option>
        </select>
      </div>
      {task === null && <p className="caption">{words.hint.work.missingTask}</p>}
      <div className="setting-row">
        <button type="button" className="btn" disabled={busy || task === null} onClick={() => void save()} data-test="schedule-add">
          {editing === null ? <Plus size={14} aria-hidden="true" /> : null}{editing === null ? said.add : said.save}
        </button>
        {editing !== null && <button type="button" className="btn btn-quiet" disabled={busy} onClick={clear} data-test="schedule-edit-cancel">
          {words.label.cancel}
        </button>}
      </div>
    </fieldset>
    {failed && <p className="caption" data-tone="warn" role="alert" data-test="schedules-failed">{failed}</p>}
  </section>;
}

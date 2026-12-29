import { serviceLanguage, ZH_BUILTIN_WORKFLOWS, JA_BUILTIN_WORKFLOWS } from '../../messages/serviceText';
import { useCallback, useEffect, useRef, useState } from 'react';
import type { SavedWorkflow, WorkflowAgent, WorkflowAgentEvents, WorkflowDetail, WorkflowRun } from '../../protocol';
import { useWords } from '../locale';
import { colonAfter } from '../../messages/spacing';
import { AgentTrace } from '../TraceView';
import { useRunClock } from './RunCard';
import { RunQuestions } from './RunQuestions';
import { RunTree, type RunTreeControls } from './RunTree';
import { workflowExplanation } from './explanation';
import { countOf } from '../tell';
import { heldKey, isLive, moneyText, statusKey, type WorkflowsViewProps } from './runs';

/** What the view does with saved workflows. A view given none of these shows none of them. */
export interface SavedWorkflowsProps {
  onArchive?(id: string, archived: boolean): void;
  saved?: SavedWorkflow[];
  invalid?: { file: string; reason: string }[];
  /** Save a run's script as a workflow, and tell whether it was saved. */
  onSave?(id: string, name: string, home: boolean, replace: boolean): Promise<boolean>;
  /** Have the conversation run a saved workflow by the name that reaches it. */
  onRunSaved?(name: string): void;
}

/** What a person may do with a run while it runs, and after. A view given none of these offers none. */
export interface RunControlProps extends Omit<RunTreeControls, 'onOpenAgent'> {
  /** Take up an ended run, reusing every finished call that comes again. */
  onResumeAll?(id: string): void;
  activeSession?: string | null;
  onOpenTask?(id: string): void;
  /** Read a page of the events of one agent of a run; a view given this opens agents. */
  agentEvents?(id: string, key: string, from: number): Promise<WorkflowAgentEvents | null>;
  /** The language that the trace of an agent tells its times in. */
  locale?: string;
}

/** The states of an agent whose events may still grow. */
const atWork = new Set<WorkflowAgent['state']>(['starting', 'running', 'waiting', 'held']);

/** What one agent of a run did, read only, in the place of the trace of a conversation. */
function AgentPanel({ run, row, agentEvents, locale, onClose }: {
  run: WorkflowRun; row: WorkflowAgent; agentEvents: NonNullable<RunControlProps['agentEvents']>; locale: string; onClose(): void;
}) {
  const labels = useWords().label.workflows;
  const read = useCallback((from: number) => agentEvents(run.run_id, row.key, from), [agentEvents, run.run_id, row.key]);
  // It opens below the agents, which may fill the view: it is brought into sight, as little as that takes.
  const panel = useRef<HTMLElement>(null);
  useEffect(() => { panel.current?.scrollIntoView({ block: 'nearest' }); }, []);
  return <section ref={panel} className="workflow-agent-trace" data-test="workflow-agent-trace" aria-label={labels['What the agent did']}>
    <header><h3>{colonAfter(labels['What the agent did'])}{row.label}</h3>
      <button type="button" className="btn btn-quiet" onClick={onClose}>{labels['Close the agent']}</button>
    </header>
    <AgentTrace read={read} live={isLive(run) && atWork.has(row.state)} sessionId={row.session_id ?? row.key} locale={locale} />
  </section>;
}

const SAVED_NAME = /^[a-z0-9][a-z0-9._-]{0,63}$/;
const DEVICE = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/;
/** Whether a name can be the name of a saved workflow on every system, as the service decides it. */
export const validSavedName = (name: string) => SAVED_NAME.test(name) && !DEVICE.test(name.split('.')[0]);
/** The name that reaches a saved workflow: a built-in one passed over for another has its prefix. */
export const savedName = (workflow: SavedWorkflow) =>
  workflow.place === 'builtin' && workflow.shadowed ? `builtin:${workflow.name}` : workflow.name;

function SaveForm({ run, saved, onSave, onSaved }: {
  run: WorkflowRun; saved: SavedWorkflow[]; onSave: NonNullable<SavedWorkflowsProps['onSave']>; onSaved(): void;
}) {
  const words = useWords();
  const labels = words.label.workflows;
  const hints = words.hint.workflows;
  const [name, setName] = useState(validSavedName(run.name) ? run.name : '');
  const [home, setHome] = useState(false);
  const [replace, setReplace] = useState(false);
  const [saving, setSaving] = useState(false);
  // Whether the last save failed: the form stays, and says so until the next try.
  const [failed, setFailed] = useState(false);
  const valid = validSavedName(name);
  // Only one of the same place is written over: a saved workflow of another place is shadowed or shadows.
  const taken = saved.some(one => one.name === name && one.place === (home ? 'home' : 'project'));
  const ready = valid && (!taken || replace) && !saving;
  return <form className="workflow-save-form" data-test="workflow-save-form" aria-label={labels['Save as workflow']} onSubmit={event => {
    event.preventDefault();
    if (!ready) return;
    setSaving(true);
    setFailed(false);
    void onSave(run.run_id, name, home, replace).then(
      done => { setSaving(false); setFailed(!done); if (done) onSaved(); },
      () => { setSaving(false); setFailed(true); });
  }}>
    <label>{labels.Name}
      <input className="field" value={name} required spellCheck={false} aria-invalid={name !== '' && !valid ? true : undefined}
        onChange={event => setName(event.target.value)} />
    </label>
    <label><input type="checkbox" checked={home} onChange={event => setHome(event.target.checked)} />{labels['For all projects']}</label>
    <label><input type="checkbox" checked={replace} onChange={event => setReplace(event.target.checked)} />{labels.Replace}</label>
    {name !== '' && !valid && <p className="workflow-held" role="alert">
      {hints['A name is made of lower-case letters, digits, dots, dashes and underscores, begins with a letter or a digit, and has at most 64 characters.']}
    </p>}
    {valid && taken && !replace && <p className="workflow-held" role="alert">
      {hints['A saved workflow of this name is there already. Choose Replace to write over it, or give another name.']}
    </p>}
    {!home && <p className="caption">{words.hint.projectScript}</p>}
    {failed && <p className="workflow-held" role="alert">{hints['The script of the run was not saved as a workflow.']}</p>}
    <button type="submit" className="btn" disabled={!ready}>{labels.Save}</button>
  </form>;
}

function SavedList({ saved, onRunSaved }: { saved: SavedWorkflow[]; onRunSaved?(name: string): void }) {
  const words = useWords();
  const labels = words.label.workflows;
  const [parameters, setParameters] = useState<Record<string, string>>({});
  const isZh = serviceLanguage(words) === 'zh';
  const isJa = serviceLanguage(words) === 'ja';
  const where = (workflow: SavedWorkflow) => workflow.place === 'project' ? labels['This project']
    : workflow.place === 'home' ? labels['All projects'] : labels['Built in'];
  return <section className="workflow-saved" data-test="workflow-saved" aria-label={labels.Saved}><h3>{labels.Saved}</h3>
    <ul>{saved.map(workflow => {
      // One passed over in the project or the user's own directory cannot be reached by any name.
      const reached = !workflow.shadowed || workflow.place === 'builtin';
      const rawAbout = workflow.when_to_use ?? workflow.description;
      const about = workflow.place === 'builtin'
        ? (isZh ? (ZH_BUILTIN_WORKFLOWS[rawAbout] ?? rawAbout) : isJa ? (JA_BUILTIN_WORKFLOWS[rawAbout] ?? rawAbout) : rawAbout)
        : rawAbout;
      return <li key={`${workflow.place}:${workflow.name}`}>
        <strong>{savedName(workflow)}</strong> <small>{where(workflow)}</small>
        {workflow.shadowed && <> <small>{labels['Passed over']}</small></>}
        <p>{about}</p>
        {reached && onRunSaved && <>
          <label>{labels.Arguments}<textarea rows={2} className="field" value={parameters[savedName(workflow)] ?? ''}
            onChange={event => { const value = event.target.value; setParameters(old => ({ ...old, [savedName(workflow)]: value })); }} /></label>
          <button type="button" className="btn" onClick={() => {
            const name = savedName(workflow);
            const args = parameters[name]?.trim();
            onRunSaved(args ? `${name}\n${labels.Arguments}\n${args}` : name);
          }}>{labels.Run}</button>
        </>}
      </li>;
    })}</ul>
  </section>;
}

function RunDetail({ run, ...props }: Omit<WorkflowsViewProps, 'detail'> & SavedWorkflowsProps & RunControlProps & { run: WorkflowRun; detail: WorkflowDetail }) {
  const words = useWords();
  const labels = words.label.workflows;
  const [scriptShown, setScriptShown] = useState(false);
  // The key of the agent whose trace is open, read only, below the agents.
  const [agentShown, setAgentShown] = useState<string | null>(null);
  const [wholeLog, setWholeLog] = useState(false);
  const [caps, setCaps] = useState<Record<string, string>>({});
  const [tokens, setTokens] = useState('');
  const tokenFloor = Math.max(run.fallback.limit, run.fallback.chain_used, run.fallback.task_used);
  const canRaise = Number.isSafeInteger(Number(tokens)) && Number(tokens) > tokenFloor;
  const [saving, setSaving] = useState(false);
  const live = isLive(run);
  const elsewhere = live && !run.here;
  const originalTask = props.activeSession === undefined || props.activeSession === run.session_id;
  const now = useRunClock(live);
  const detail = props.detail;
  const previous = run.resumed_from;
  const next = run.resumed_by;
  const currencies = Object.keys({ ...run.caps, ...run.task_caps });
  const floor = (currency: string) => Math.max(run.caps[currency] ?? 0, run.task_caps[currency] ?? 0);
  const entered = Object.fromEntries(currencies.filter(c => caps[c]?.trim()).map(c => [c, Number(caps[c])]));
  const higher = Object.keys(entered).length > 0 && Object.entries(entered).every(([c, amount]) =>
    Number.isFinite(amount) && amount >= floor(c) && amount > 0)
    && Object.entries(entered).some(([c, amount]) => amount > (run.caps[c] ?? 0) || amount > (run.task_caps[c] ?? 0));
  const refresh = useRef(props.onOpen);
  refresh.current = props.onOpen;
  useEffect(() => {
    if (!wholeLog || !live) return;
    const timer = setInterval(() => refresh.current(run.run_id), 3000);
    return () => clearInterval(timer);
  }, [wholeLog, live, run.run_id]);
  useEffect(() => {
    if (!live && isLive(detail.run)) refresh.current(run.run_id);
  }, [live, run.run_id, detail.run.status]);
  const log = wholeLog ? detail.log : run.log.slice(-8);
  const rows = props.state.rows[run.run_id] ?? detail.agents;
  const agentRow = agentShown === null ? null : rows.find(row => row.key === agentShown) ?? null;
  const locale = props.locale ?? (document.documentElement.lang || 'en');
  const date = (value: number) => new Date(value).toLocaleString(locale, { dateStyle: 'short', timeStyle: 'short' });
  return <section className="workflow-detail" data-test="workflow-detail" aria-label={run.name}>
    <header><h2>{run.name}</h2><span className="workflow-status" data-state={run.status}>{labels[statusKey(run.status)]}</span></header>
    <p>{run.description}</p>
    {run.detail && <p>{workflowExplanation(run.detail, words.hint.workflows, run.cause)}</p>}
    <dl className="workflow-facts">
      <div><dt>{labels.Started}</dt><dd><time dateTime={new Date(run.started_at).toISOString()}>{date(run.started_at)}</time></dd></div>
      <div><dt>{labels.Took}</dt><dd>{words.duration(Math.max(0, (run.ended_at ?? now) - run.started_at) / 1000)}</dd></div>
      <div><dt>{labels.Cost}</dt><dd>{moneyText(run.spent) || '—'}</dd></div>
      <div><dt>{labels['Spend cap']}</dt><dd>{moneyText(run.caps) || '—'}</dd></div>
      <div><dt>{labels['Chain cost']}</dt><dd>{moneyText(run.chain_spent) || '—'}</dd></div>
      <div><dt>{labels['Task cost']}</dt><dd>{moneyText(run.task_spent) || '—'}</dd></div>
      <div><dt>{labels['Task spend cap']}</dt><dd>{moneyText(run.task_caps) || '—'}</dd></div>
      <div><dt>{labels.Budget} · {labels['Output tokens']}</dt><dd>{countOf(run.budget.spent, locale)} / {run.budget.total == null ? '—' : countOf(run.budget.total, locale)}</dd></div>
      <div><dt>{labels['Token ceiling']}</dt><dd>{run.fallback.limit}</dd></div>
      <div><dt>{labels['Chain tokens']}</dt><dd>{countOf(run.fallback.chain_used, locale)}</dd></div>
      <div><dt>{labels['Task tokens']}</dt><dd>{countOf(run.fallback.task_used, locale)}</dd></div>
    </dl>
    {run.unpriced.length > 0 && <p>{colonAfter(labels['Not priced'])}{run.unpriced.join(serviceLanguage(words) === 'en' ? ', ' : '、')}</p>}
    {run.unpriced.length > 0 && <p className="workflow-held">{words.hint.workflows['Some prices are unknown; the token ceiling applies, but dollar cost cannot be bounded.']}</p>}
    {elsewhere && <p className="workflow-held">{words.hint.workflows['This run is held by another window of Clavilux.']}</p>}
    {run.status === 'paused' && <p>{words.hint.workflows['The run is paused: no agent begins, and the agents at work stop before their next step.']}</p>}
    {run.held && <div className="workflow-held" role="status">
      <p>{words.hint.workflows[heldKey(run.held)]}</p>
      {run.held.service && <p>{run.held.service}</p>}
      <details><summary>{words.label.details}</summary><p>{workflowExplanation(run.held.said, words.hint.workflows)}</p></details>
      {run.held.resets_at !== null && <p>{colonAfter(labels['Resets at'])}<time dateTime={new Date(run.held.resets_at).toISOString()}>{date(run.held.resets_at)}</time></p>}
      {!elsewhere && run.status === 'held' && run.held.code === 'SPEND_UNKNOWN' && <button
        type="button" className="btn" onClick={() => props.onContinue(run.run_id, undefined, { acknowledge_unknown: true })}>
        {labels['Accept unknown usage and continue']}
      </button>}
      {!elsewhere && run.status === 'held' && run.held.code === 'SPEND_TOKENS' && <form
        className="workflow-cap-form" onSubmit={event => {
          event.preventDefault();
          if (canRaise) props.onContinue(run.run_id, undefined, { fallback_tokens: Number(tokens) });
        }}>
        <label>{labels['Token ceiling']}
          <input type="number" step="1" min={tokenFloor + 1} required value={tokens}
            onChange={event => setTokens(event.target.value)} />
        </label>
        <button type="submit" className="btn" disabled={!canRaise}>{labels['Continue with this cap']}</button>
      </form>}
      {!elsewhere && run.status === 'held' && run.held.why === 'spend'
        && run.held.code !== 'SPEND_RECORDS' && run.held.code !== 'SPEND_UNKNOWN' && run.held.code !== 'SPEND_TOKENS' && <form className="workflow-cap-form" onSubmit={event => {
        event.preventDefault(); if (higher) props.onContinue(run.run_id, entered);
      }}>
        {currencies.map(currency => <label key={currency}>{/[\u4e00-\u9fff]/.test(labels['New spend cap']) ? `${labels['New spend cap']}（${currency}）` : `${labels['New spend cap']} (${currency})`}
          <input type="number" step="any" min={floor(currency)} placeholder={String(floor(currency))} value={caps[currency] ?? ''}
            onChange={event => setCaps(old => ({ ...old, [currency]: event.target.value }))} />
        </label>)}
        <button type="submit" className="btn" disabled={!higher}>{labels['Continue with this cap']}</button>
      </form>}
    </div>}
    <div className="workflow-actions">
      {run.here && live && run.status !== 'stopping' && <>
        <button type="button" className="btn" onClick={() => props.onStop(run.run_id)}>{labels.Stop}</button>
        {run.status === 'paused' || run.status === 'held'
          ? (run.held?.why !== 'spend' && <button type="button" className="btn" onClick={() => props.onContinue(run.run_id)}>{labels.Continue}</button>)
          : <button type="button" className="btn" onClick={() => props.onPause(run.run_id)}>{labels.Pause}</button>}
      </>}
      {!live && !originalTask && run.resumed_by === null && props.onOpenTask && <button type="button" className="btn"
        onClick={() => props.onOpenTask?.(run.session_id)}>{words.hint.resumeInTask}</button>}
      {!live && originalTask && run.resumed_by === null && <button type="button" className="btn" onClick={() => props.onResume(run.run_id)}>{labels.Resume}</button>}
      {!live && originalTask && run.resumed_by === null && props.onResumeAll && <button type="button" className="btn"
        title={words.hint.workflows['Every finished call that comes again is taken from the record, wherever it stands; only new and failed calls run.']}
        onClick={() => props.onResumeAll?.(run.run_id)}>{labels['Resume and reuse all']}</button>}
      {next && <button type="button" className="btn" onClick={() => props.onOpen(next)}>{labels['Resumed in another run']}</button>}
      {previous && <button type="button" className="btn" onClick={() => props.onOpen(previous)}>{labels['Resumes an earlier run']}</button>}
      <button type="button" className="btn btn-quiet" aria-expanded={scriptShown} onClick={() => setScriptShown(shown => !shown)}>
        {scriptShown ? labels['Hide the script'] : labels['Show the script']}
      </button>
      {props.onSave && <button type="button" className="btn btn-quiet" aria-expanded={saving} onClick={() => setSaving(shown => !shown)}>
        {labels['Save as workflow']}
      </button>}
    </div>
    {saving && props.onSave && <SaveForm run={run} saved={props.saved ?? []} onSave={props.onSave} onSaved={() => setSaving(false)} />}
    {detail.args != null && <details><summary>{labels.Arguments}</summary><pre className="block" tabIndex={0}>{JSON.stringify(detail.args, null, 2)}</pre></details>}
    {detail.result_preview != null && <details open><summary>{labels['Result of a workflow']}</summary>
      <pre className="block" tabIndex={0}>{detail.result_preview}</pre></details>}
    {scriptShown && <section aria-label={labels.Script}><pre className="block workflow-script" tabIndex={0}>{detail.script}</pre></section>}
    {log.length > 0 && <section className="workflow-log" aria-label={labels.Log}><h3>{labels.Log}</h3>
      <pre className="block" tabIndex={0}>{log.map(line => workflowExplanation(line, words.hint.workflows)).join('\n')}</pre>
    </section>}
    {/* The last lines are all there is of a short log. */}
    {wholeLog && <button type="button" className="btn btn-quiet" onClick={() => setWholeLog(false)}>{labels['Recent log']}</button>}
    {!wholeLog && run.log.length > 8 && <button type="button" className="btn btn-quiet" onClick={() => { setWholeLog(true); props.onOpen(run.run_id); }}>
      {labels['Show up to 200 lines']}
    </button>}
    {live && run.here && run.status !== 'stopping' && <RunQuestions questions={props.questions.filter(question => question.run_id === run.run_id)} onAnswer={props.onAnswer} onSkip={props.onSkip} />}
    <RunTree run={run} rows={rows} onSkip={props.onSkip} onSteer={props.onSteer} onReprompt={props.onReprompt}
      onOpenAgent={props.agentEvents && (key => setAgentShown(key))} />
    {props.agentEvents && agentRow && <AgentPanel key={agentRow.key} run={run} row={agentRow} agentEvents={props.agentEvents}
      locale={props.locale ?? (document.documentElement.lang || 'en')} onClose={() => setAgentShown(null)} />}
  </section>;
}

export function WorkflowsView(props: WorkflowsViewProps & SavedWorkflowsProps & RunControlProps) {
  const words = useWords();
  const labels = words.label.workflows;
  const [showArchived, setShowArchived] = useState(false);
  const tasks = words.label.talk.tasks;
  const toggle = props.onArchive && <button type="button" className="btn btn-quiet" aria-pressed={showArchived}
    onClick={() => setShowArchived(!showArchived)}>{showArchived ? tasks.hideArchived : tasks.showArchived}</button>;
  const runs = props.state.order.map(id => props.state.runs[id]).filter(run => showArchived || !run.archived).sort((one, other) => other.started_at - one.started_at);
  const groups = new Map<string, WorkflowRun[]>();
  for (const run of runs) {
    const group = groups.get(run.session_id);
    if (group) group.push(run); else groups.set(run.session_id, [run]);
  }
  // A run waits for the user where one of its agents asks to be allowed something, or where it
  // is held at its budget and goes on only once the user gives it more.
  const waits = (run: WorkflowRun) => isLive(run)
    && (props.questions.some(question => question.run_id === run.run_id) || run.status === 'held');
  // A view that opens with no run chosen shows the first one that is under way, once.
  const firstLive = [...groups.values()].flat().find(isLive)?.run_id ?? null;
  const looked = useRef(false);
  const { detail, onOpen } = props;
  useEffect(() => {
    if (looked.current || runs.length === 0) return;
    looked.current = true;
    if (detail === null && firstLive !== null) onOpen(firstLive);
  }, [runs.length, detail, firstLive, onOpen]);
  const savedList = props.saved && <>
    {props.invalid?.map(item => <p className="caption" role="alert" key={item.file}>
      {words.hint.invalidWorkflow} <code>{item.file}</code> · {item.reason}
    </p>)}
    <SavedList saved={props.saved} onRunSaved={props.onRunSaved} />
  </>;
  // Without runs the saved workflows have the whole view, and scroll in it.
  if (runs.length === 0) {
    return <div className="workflow-runs" data-alone="" data-test="workflows-empty">
      {toggle}{savedList}<p className="workflow-empty">{words.hint.workflows['No workflow has run in this project yet.']}</p>
    </div>;
  }
  const selected = props.detail ? runs.find(run => run.run_id === props.detail?.run.run_id) ?? null : null;
  return <div className="workflows-view" data-test="workflows-view">
    <nav className="workflow-runs" aria-label={labels.Workflows}>
      {toggle}
      {[...groups].map(([session, group]) => <section key={session} data-test="workflow-task"><h3>{props.tasks[session] ?? session}</h3>
        {group.map(run => <div key={run.run_id}><button type="button" className="workflow-run-choice"
          aria-current={(props.pendingRun ?? selected?.run_id) === run.run_id ? 'true' : undefined} onClick={() => props.onOpen(run.run_id)}
          data-waiting={waits(run) ? '' : undefined}>
          <strong>{run.name}</strong><span>{labels[statusKey(run.status)]}</span>
          {waits(run) && <small className="workflow-run-waiting" data-test="run-waiting">{labels['Waiting for you']}</small>}
          <span>{labels.Done} {run.counts.done + run.counts.cached}/{run.agents} · {moneyText(run.spent) || '—'}</span>
          {run.resumed_by && <small>{labels['Resumed in another run']}</small>}
          {run.resumed_from && <small>{labels['Resumes an earlier run']}</small>}
        </button>
        {props.onArchive && !isLive(run) && <button type="button" className="btn btn-quiet"
          onClick={() => props.onArchive?.(run.run_id, !run.archived)}>
          {run.archived ? tasks.unarchive : tasks.archive}
        </button>}
        </div>)}
      </section>)}
      {savedList}
    </nav>
    {selected && props.detail ? <RunDetail key={selected.run_id} {...props} detail={props.detail} run={selected} />
      : props.pendingRun ? <p className="workflow-empty" role="status">{labels['Loading run']}…</p>
      : <p className="workflow-empty">{words.hint.workflows['Choose a run on the left to see its agents.']}</p>}
  </div>;
}

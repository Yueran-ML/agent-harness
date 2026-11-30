import { useState } from 'react';
import type { WorkflowDetail, WorkflowRun } from '../../protocol';
import { useWords } from '../locale';
import { useRunClock } from './RunCard';
import { RunQuestions } from './RunQuestions';
import { RunTree } from './RunTree';
import { heldKey, isLive, moneyText, statusKey, type WorkflowsViewProps } from './runs';

function RunDetail({ run, ...props }: Omit<WorkflowsViewProps, 'detail'> & { run: WorkflowRun; detail: WorkflowDetail }) {
  const words = useWords();
  const labels = words.label.workflows;
  const [scriptShown, setScriptShown] = useState(false);
  const [wholeLog, setWholeLog] = useState(false);
  const [caps, setCaps] = useState<Record<string, string>>({});
  const live = isLive(run);
  const elsewhere = live && !run.here;
  const now = useRunClock(live);
  const detail = props.detail;
  const previous = run.resumed_from;
  const next = run.resumed_by;
  const currencies = Object.keys(run.caps);
  const entered = Object.fromEntries(currencies.map(currency => [currency, Number(caps[currency] ?? run.caps[currency])]));
  const higher = currencies.length > 0 && currencies.every(currency => Number.isFinite(entered[currency]) && entered[currency] > 0
    && entered[currency] >= run.caps[currency]) && currencies.some(currency => entered[currency] > run.caps[currency]);
  const log = wholeLog ? detail.log : run.log.slice(-8);
  const date = (value: number) => new Date(value).toLocaleString(document.documentElement.lang || undefined);
  return <section className="workflow-detail" data-test="workflow-detail" aria-label={run.name}>
    <header><h2>{run.name}</h2><span className="workflow-status" data-state={run.status}>{labels[statusKey(run.status)]}</span></header>
    <p>{run.description}</p>
    {run.detail && <p>{run.detail}</p>}
    <dl className="workflow-facts">
      <div><dt>{labels.Started}</dt><dd><time dateTime={new Date(run.started_at).toISOString()}>{date(run.started_at)}</time></dd></div>
      <div><dt>{labels.Took}</dt><dd>{words.duration(Math.max(0, (run.ended_at ?? now) - run.started_at) / 1000)}</dd></div>
      <div><dt>{labels.Cost}</dt><dd>{moneyText(run.spent) || '—'}</dd></div>
      <div><dt>{labels['Spend cap']}</dt><dd>{moneyText(run.caps) || '—'}</dd></div>
      <div><dt>{labels['Chain cost']}</dt><dd>{moneyText(run.chain_spent) || '—'}</dd></div>
      <div><dt>{labels['Task cost']}</dt><dd>{moneyText(run.task_spent) || '—'}</dd></div>
      <div><dt>{labels['Task spend cap']}</dt><dd>{moneyText(run.task_caps) || '—'}</dd></div>
      <div><dt>{labels.Budget} · {labels['Output tokens']}</dt><dd>{run.budget.spent} / {run.budget.total ?? '—'}</dd></div>
      <div><dt>{labels['Token ceiling']}</dt><dd>{run.fallback.limit}</dd></div>
      <div><dt>{labels['Chain tokens']}</dt><dd>{run.fallback.chain_used}</dd></div>
      <div><dt>{labels['Task tokens']}</dt><dd>{run.fallback.task_used}</dd></div>
    </dl>
    {run.unpriced.length > 0 && <p>{labels['Not priced']}: {run.unpriced.join(', ')}</p>}
    {run.fallback.unknown && <p className="workflow-held">{words.hint.workflows['Some prices are unknown; the token ceiling applies, but dollar cost cannot be bounded.']}</p>}
    {elsewhere && <p className="workflow-held">{words.hint.workflows['This run is held by another window of Columbina.']}</p>}
    {run.status === 'paused' && <p>{words.hint.workflows['The run is paused: no agent begins, and the agents at work stop before their next step.']}</p>}
    {run.held && <div className="workflow-held" role="status">
      <p>{words.hint.workflows[heldKey(run.held)]}</p>
      {run.held.service && <p>{run.held.service}</p>}
      <p>{run.held.said}</p>
      {run.held.resets_at !== null && <p>{labels['Resets at']}: <time dateTime={new Date(run.held.resets_at).toISOString()}>{date(run.held.resets_at)}</time></p>}
      {!elsewhere && run.status === 'held' && run.held.why === 'spend' && <form className="workflow-cap-form" onSubmit={event => {
        event.preventDefault(); if (higher) props.onContinue(run.run_id, entered);
      }}>
        {currencies.map(currency => <label key={currency}>{labels['New spend cap']} ({currency})
          <input type="number" step="any" min={run.caps[currency]} required value={caps[currency] ?? String(run.caps[currency])}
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
      {!live && run.resumed_by === null && <button type="button" className="btn" onClick={() => props.onResume(run.run_id)}>{labels.Resume}</button>}
      {next && <button type="button" className="btn" onClick={() => props.onOpen(next)}>{labels['Resumed in another run']}</button>}
      {previous && <button type="button" className="btn" onClick={() => props.onOpen(previous)}>{labels['Resumes an earlier run']}</button>}
      <button type="button" className="btn btn-quiet" aria-expanded={scriptShown} onClick={() => setScriptShown(shown => !shown)}>
        {scriptShown ? labels['Hide the script'] : labels['Show the script']}
      </button>
    </div>
    {scriptShown && <section aria-label={labels.Script}><pre className="block workflow-script" tabIndex={0}>{detail.script}</pre></section>}
    {log.length > 0 && <section className="workflow-log" aria-label={labels.Log}><h3>{labels.Log}</h3>
      <pre className="block" tabIndex={0}>{log.join('\n')}</pre>
    </section>}
    {!wholeLog && <button type="button" className="btn btn-quiet" onClick={() => { setWholeLog(true); props.onOpen(run.run_id); }}>{labels['Show the whole log']}</button>}
    {live && run.here && run.status !== 'stopping' && <RunQuestions questions={props.questions.filter(question => question.run_id === run.run_id)} onAnswer={props.onAnswer} onSkip={props.onSkip} />}
    <RunTree run={run} rows={props.state.rows[run.run_id] ?? detail.agents} onSkip={props.onSkip} />
  </section>;
}

export function WorkflowsView(props: WorkflowsViewProps) {
  const words = useWords();
  const labels = words.label.workflows;
  const runs = props.state.order.map(id => props.state.runs[id]).sort((one, other) => other.started_at - one.started_at);
  const groups = new Map<string, WorkflowRun[]>();
  for (const run of runs) {
    const group = groups.get(run.session_id);
    if (group) group.push(run); else groups.set(run.session_id, [run]);
  }
  if (runs.length === 0) return <p className="workflow-empty">{words.hint.workflows['No workflow has run in this project yet.']}</p>;
  const selected = props.detail ? props.state.runs[props.detail.run.run_id] ?? props.detail.run : null;
  return <div className="workflows-view" data-test="workflows-view">
    <nav className="workflow-runs" aria-label={labels.Workflows}>
      {[...groups].map(([session, group]) => <section key={session} data-test="workflow-task"><h3>{props.tasks[session] ?? session}</h3>
        {group.map(run => <button type="button" className="workflow-run-choice" key={run.run_id}
          aria-current={selected?.run_id === run.run_id ? 'true' : undefined} onClick={() => props.onOpen(run.run_id)}>
          <strong>{run.name}</strong><span>{labels[statusKey(run.status)]}</span>
          <span>{labels.Done} {run.counts.done + run.counts.cached}/{run.agents} · {moneyText(run.spent) || '—'}</span>
          {run.resumed_by && <small>{labels['Resumed in another run']}</small>}
          {run.resumed_from && <small>{labels['Resumes an earlier run']}</small>}
        </button>)}
      </section>)}
    </nav>
    {selected && props.detail ? <RunDetail key={selected.run_id} {...props} detail={props.detail} run={selected} />
      : <p className="workflow-empty">{words.hint.workflows['Choose a run on the left to see its agents.']}</p>}
  </div>;
}

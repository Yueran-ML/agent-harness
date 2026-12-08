import { useCallback, useEffect, useRef, useState } from 'react';
import type { SavedWorkflow, WorkflowAgent, WorkflowAgentEvents, WorkflowDetail, WorkflowRun } from '../../protocol';
import { useWords } from '../locale';
import { colonAfter } from '../../messages/spacing';
import { AgentTrace } from '../TraceView';
import { useRunClock } from './RunCard';
import { RunQuestions } from './RunQuestions';
import { RunTree, type RunTreeControls } from './RunTree';
import { heldKey, isLive, moneyText, statusKey, type WorkflowsViewProps } from './runs';

/** What the view does with saved workflows. A view given none of these shows none of them. */
export interface SavedWorkflowsProps {
  saved?: SavedWorkflow[];
  /** Save a run's script as a workflow, and tell whether it was saved. */
  onSave?(id: string, name: string, home: boolean, replace: boolean): Promise<boolean>;
  /** Have the conversation run a saved workflow by the name that reaches it. */
  onRunSaved?(name: string): void;
}

/** What a person may do with a run while it runs, and after. A view given none of these offers none. */
export interface RunControlProps extends Omit<RunTreeControls, 'onOpenAgent'> {
  /** Take up an ended run, reusing every finished call that comes again. */
  onResumeAll?(id: string): void;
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
    {failed && <p className="workflow-held" role="alert">{hints['The script of the run was not saved as a workflow.']}</p>}
    <button type="submit" className="btn" disabled={!ready}>{labels.Save}</button>
  </form>;
}

const ZH_BUILTIN_WORKFLOWS: Readonly<Record<string, string>> = {
  'A task with many good answers, where the best one is worth several tries: a design, a hard fix, a text. Args: {"task": what to do, "attempts": how many tries (optional, 3), "criteria": what a good answer has (optional, a list)}.':
    '适用于有多种可行方案的设计、疑难修复或写作任务，并行尝试多个方向后由评审组打分并融合最优方案。参数：{"task": 任务描述, "attempts": 尝试数（可选，默认 3）, "criteria": 评分标准列表（可选）}。',
  'Move many places from one interface to another. Args: {"old": the old interface, "new": the new one, "how": how to change a use (optional), "most": how many places in one run (optional, 40)}.':
    '在独立 Worktree 中批量将旧接口迁移到新接口并逐处校验。参数：{"old": 旧接口, "new": 新接口, "how": 替换说明（可选）, "most": 单次最多处理处数（可选，默认 40）}。',
  'Answer a question that needs sources: documents, issue trackers, code, recent changes. Args: {"question": what to find out, "angles": where to look (optional, a list)}.':
    '从多个角度并行检索资料、精读来源并汇总带引用的回答。参数：{"question": 调研问题, "angles": 检索维度列表（可选）}。',
  'Review the changes of a branch or of a range of commits. Args: {"base": the ref to compare with, "dimensions": what to look for (optional, a list), "votes": skeptics for each finding (optional, 3)}.':
    '按维度并行审查分支或提交范围的变更，仅保留多数质疑 Agent 未能推翻的问题。参数：{"base": 对比基准引用, "dimensions": 审查维度列表（可选）, "votes": 每条发现的复核人数（可选，默认 3）}。',
};

const JA_BUILTIN_WORKFLOWS: Readonly<Record<string, string>> = {
  'A task with many good answers, where the best one is worth several tries: a design, a hard fix, a text. Args: {"task": what to do, "attempts": how many tries (optional, 3), "criteria": what a good answer has (optional, a list)}.':
    '設計、難解な修正、文章作成など複数の解が考えられるタスクで、複数案を並列に試して評価・統合し最良案を導きます。引数：{"task": タスク内容, "attempts": 試行回数（任意、既定 3）, "criteria": 評価基準のリスト（任意）}。',
  'Move many places from one interface to another. Args: {"old": the old interface, "new": the new one, "how": how to change a use (optional), "most": how many places in one run (optional, 40)}.':
    '独立したワークツリーで旧インターフェースから新インターフェースへ一括移行し、箇所ごとに検証します。引数：{"old": 旧インターフェース, "new": 新インターフェース, "how": 書き換え方針（任意）, "most": 1 回の最大処理箇所数（任意、既定 40）}。',
  'Answer a question that needs sources: documents, issue trackers, code, recent changes. Args: {"question": what to find out, "angles": where to look (optional, a list)}.':
    'ドキュメント、Issue、コード、最近の変更など複数の観点から並列に調査し、出典付きで回答をまとめます。引数：{"question": 調べたい内容, "angles": 調査観点のリスト（任意）}。',
  'Review the changes of a branch or of a range of commits. Args: {"base": the ref to compare with, "dimensions": what to look for (optional, a list), "votes": skeptics for each finding (optional, 3)}.':
    'ブランチやコミット範囲の変更を観点別に並列レビューし、複数の検証エージェントが妥当と認めた指摘のみを残します。引数：{"base": 比較元の参照, "dimensions": レビュー観点のリスト（任意）, "votes": 各指摘の検証人数（任意、既定 3）}。',
};

function SavedList({ saved, onRunSaved }: { saved: SavedWorkflow[]; onRunSaved?(name: string): void }) {
  const words = useWords();
  const labels = words.label.workflows;
  const isZh = labels.Saved === '已保存的工作流';
  const isJa = labels.Saved === '保存したワークフロー';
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
        {reached && onRunSaved && <button type="button" className="btn" onClick={() => onRunSaved(savedName(workflow))}>{labels.Run}</button>}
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
  const [saving, setSaving] = useState(false);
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
  const rows = props.state.rows[run.run_id] ?? detail.agents;
  const agentRow = agentShown === null ? null : rows.find(row => row.key === agentShown) ?? null;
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
    {run.unpriced.length > 0 && <p>{colonAfter(labels['Not priced'])}{run.unpriced.join(', ')}</p>}
    {run.fallback.unknown && <p className="workflow-held">{words.hint.workflows['Some prices are unknown; the token ceiling applies, but dollar cost cannot be bounded.']}</p>}
    {elsewhere && <p className="workflow-held">{words.hint.workflows['This run is held by another window of Columbina.']}</p>}
    {run.status === 'paused' && <p>{words.hint.workflows['The run is paused: no agent begins, and the agents at work stop before their next step.']}</p>}
    {run.held && <div className="workflow-held" role="status">
      <p>{words.hint.workflows[heldKey(run.held)]}</p>
      {run.held.service && <p>{run.held.service}</p>}
      <p>{run.held.said}</p>
      {run.held.resets_at !== null && <p>{colonAfter(labels['Resets at'])}<time dateTime={new Date(run.held.resets_at).toISOString()}>{date(run.held.resets_at)}</time></p>}
      {!elsewhere && run.status === 'held' && run.held.why === 'spend' && <form className="workflow-cap-form" onSubmit={event => {
        event.preventDefault(); if (higher) props.onContinue(run.run_id, entered);
      }}>
        {currencies.map(currency => <label key={currency}>{/[\u4e00-\u9fff]/.test(labels['New spend cap']) ? `${labels['New spend cap']}（${currency}）` : `${labels['New spend cap']} (${currency})`}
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
      {!live && run.resumed_by === null && props.onResumeAll && <button type="button" className="btn"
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
    {scriptShown && <section aria-label={labels.Script}><pre className="block workflow-script" tabIndex={0}>{detail.script}</pre></section>}
    {log.length > 0 && <section className="workflow-log" aria-label={labels.Log}><h3>{labels.Log}</h3>
      <pre className="block" tabIndex={0}>{log.join('\n')}</pre>
    </section>}
    {/* The last lines are all there is of a short log. */}
    {!wholeLog && run.log.length > 8 && <button type="button" className="btn btn-quiet" onClick={() => { setWholeLog(true); props.onOpen(run.run_id); }}>
      {labels['Show the whole log']}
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
  const runs = props.state.order.map(id => props.state.runs[id]).sort((one, other) => other.started_at - one.started_at);
  const groups = new Map<string, WorkflowRun[]>();
  for (const run of runs) {
    const group = groups.get(run.session_id);
    if (group) group.push(run); else groups.set(run.session_id, [run]);
  }
  // A run waits for the user where one of its agents asks to be allowed something, or where it
  // is held at its budget and goes on only once the user gives it more.
  const waits = (run: WorkflowRun) => isLive(run)
    && (props.questions.some(question => question.run_id === run.run_id) || run.held?.why === 'spend');
  // A view that opens with no run chosen shows the first one that is under way, once.
  const firstLive = [...groups.values()].flat().find(isLive)?.run_id ?? null;
  const looked = useRef(false);
  const { detail, onOpen } = props;
  useEffect(() => {
    if (looked.current || runs.length === 0) return;
    looked.current = true;
    if (detail === null && firstLive !== null) onOpen(firstLive);
  }, [runs.length, detail, firstLive, onOpen]);
  const savedList = props.saved && <SavedList saved={props.saved} onRunSaved={props.onRunSaved} />;
  // Without runs the saved workflows have the whole view, and scroll in it.
  if (runs.length === 0) {
    return <div className="workflow-runs" data-alone="" data-test="workflows-empty">
      {savedList}<p className="workflow-empty">{words.hint.workflows['No workflow has run in this project yet.']}</p>
    </div>;
  }
  const selected = props.detail ? props.state.runs[props.detail.run.run_id] ?? props.detail.run : null;
  return <div className="workflows-view" data-test="workflows-view">
    <nav className="workflow-runs" aria-label={labels.Workflows}>
      {[...groups].map(([session, group]) => <section key={session} data-test="workflow-task"><h3>{props.tasks[session] ?? session}</h3>
        {group.map(run => <button type="button" className="workflow-run-choice" key={run.run_id}
          aria-current={selected?.run_id === run.run_id ? 'true' : undefined} onClick={() => props.onOpen(run.run_id)}
          data-waiting={waits(run) ? '' : undefined}>
          <strong>{run.name}</strong><span>{labels[statusKey(run.status)]}</span>
          {waits(run) && <small className="workflow-run-waiting" data-test="run-waiting">{labels['Waiting for you']}</small>}
          <span>{labels.Done} {run.counts.done + run.counts.cached}/{run.agents} · {moneyText(run.spent) || '—'}</span>
          {run.resumed_by && <small>{labels['Resumed in another run']}</small>}
          {run.resumed_from && <small>{labels['Resumes an earlier run']}</small>}
        </button>)}
      </section>)}
      {savedList}
    </nav>
    {selected && props.detail ? <RunDetail key={selected.run_id} {...props} detail={props.detail} run={selected} />
      : <p className="workflow-empty">{words.hint.workflows['Choose a run on the left to see its agents.']}</p>}
  </div>;
}

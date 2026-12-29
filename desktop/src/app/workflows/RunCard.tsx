import { useEffect, useState } from 'react';
import type { WorkflowPhase } from '../../protocol';
import { useWords } from '../locale';
import { heldKey, isLive, moneyText, statusKey, type RunCardProps } from './runs';

/** Shared clock for visible rows; finished runs keep their recorded duration. */
export function useRunClock(live: boolean): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!live) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [live]);
  return now;
}

export function PhaseBar({ phase }: { phase: WorkflowPhase }) {
  const words = useWords();
  const labels = words.label.workflows;
  const width = (count: number) => `${phase.total > 0 ? Math.min(100, count / phase.total * 100) : 0}%`;
  return <div className="workflow-phase-progress">
    <div className="workflow-bar" role="progressbar" aria-label={phase.title}
      aria-valuemin={0} aria-valuemax={phase.total || 1} aria-valuenow={phase.done}
      aria-valuetext={`${phase.done}/${phase.total}`}>
      <span className="workflow-bar-done" style={{ width: width(phase.done) }} />
      <span className="workflow-bar-running" style={{ width: width(phase.running) }} />
      <span className="workflow-bar-failed" style={{ width: width(phase.failed) }} />
    </div>
    <span className="caption">{labels.Done} {phase.done}/{phase.total} · {labels.Running} {phase.running} · {labels.Failed} {phase.failed}
      {!!phase.stopped && <> · {labels.Stopped} {phase.stopped}</>}
      {!!phase.interrupted && <> · {labels.Interrupted} {phase.interrupted}</>}
    </span>
  </div>;
}

export function RunCard({ run, onOpen, onStop, onContinue }: RunCardProps) {
  const words = useWords();
  const labels = words.label.workflows;
  const live = isLive(run);
  const now = useRunClock(live);
  return <section className="workflow-card" data-test="workflow-card" aria-label={run.name}>
    <header><strong>{run.name}</strong><span className="workflow-status" data-state={run.status}>{labels[statusKey(run.status)]}</span></header>
    {run.phases.map(phase => <div key={phase.title} className="workflow-card-phase">
      <span>{phase.title === 'Agents' ? labels.Agents : phase.title}</span><PhaseBar phase={phase} />
    </div>)}
    <p className="caption">{labels.Running} {run.counts.running} · {labels['Waiting for you']} {run.counts.waiting} · {labels.Failed} {run.counts.failed}</p>
    <p className="caption">{labels.Cost} {moneyText(run.spent) || '—'} · {labels.Took} {words.duration(Math.max(0, (run.ended_at ?? now) - run.started_at) / 1000)}</p>
    {run.held && <p className="workflow-held" role="status">{words.hint.workflows[heldKey(run.held)]}</p>}
    <div className="workflow-actions">
      <button type="button" className="btn" onClick={() => onOpen(run.run_id)}>{labels.Open}</button>
      {live && run.here && run.status !== 'stopping' && <>
        {(run.status === 'held' || run.status === 'paused') && <button type="button" className="btn" onClick={() => onContinue(run.run_id)}>{labels.Continue}</button>}
        <button type="button" className="btn btn-quiet" onClick={() => onStop(run.run_id)}>{labels.Stop}</button>
      </>}
    </div>
  </section>;
}

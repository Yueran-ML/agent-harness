import { Sheet } from '../Sheet';
import { useWords } from '../locale';
import { onMac } from '../system';
import { isLive, statusKey, type CloseRunsProps } from './runs';

export function CloseRuns({ runs, work, reason, stopping, error, onCancel, onStopAndContinue }: CloseRunsProps) {
  const words = useWords();
  const labels = words.label.workflows;
  const live = runs.filter(run => run.here && isLive(run));
  if (live.length === 0 && !work) return null;
  // Closing may also put the window away in the tray, which is the menu bar on a Mac, where the runs
  // go on. The close is called off first, so that a later one, from the window or from the tray,
  // asks again.
  const bridge = window.clavilux;
  const toTray = reason === 'close' && bridge ? () => {
    onCancel();
    void bridge.toTray().catch(() => {});
  } : null;
  const sentence = reason === 'close'
    ? 'Workflows are running. Closing Clavilux stops them, and they can be resumed later in the view of workflows.'
    : reason === 'project'
      ? 'Switching projects stops the running workflows. Their results are kept, and they can be resumed later.'
      : 'Opening chat stops the running workflows. Their results are kept, and they can be resumed later.';
  return <Sheet title={work ? words.label.confirmLeave : labels.Workflows} onClose={() => { if (!stopping) onCancel(); }} foot={<>
    <button type="button" className="btn" data-first disabled={stopping} onClick={onCancel}>
      {reason === 'close' ? labels['Keep Clavilux open'] : words.label.cancel}
    </button>
    {toTray && <button type="button" className="btn" disabled={stopping} data-test="close-runs-tray" onClick={toTray}>
      {onMac() ? labels['Keep running in the menu bar'] : labels['Keep running in the tray']}
    </button>}
    <button type="button" className="btn btn-main" disabled={stopping} onClick={onStopAndContinue}>
      {reason === 'close' ? labels['Stop them and close'] : labels['Stop them and continue']}
    </button>
  </>}>
    {error && <p role="alert">{error}</p>}
    {stopping && <p role="status">{words.label.stopping}</p>}
    {work && <>
      <p>{words.hint.work.leaveWork}</p>
      <ul className="workflow-close-list">
        {work.saveFailed && <li role="alert">{words.hint.work.saveFailed}</li>}
        {work.agent && <li>{words.hint.work.agentWork}</li>}
        {work.jobs?.map((name, i) => <li key={`job-${i}`}>{words.hint.work.aiWork} · {name}</li>)}
        {work.exports.map((path, i) => <li key={i}>{words.hint.work.exportWork}{path && ` · ${path}`}</li>)}
        {work.unsent && <li>{words.hint.work.draftWork}</li>}
        {work.schedules.map((name, i) => <li key={i}>{words.label.work.schedules.title} · {name}</li>)}
      </ul>
    </>}
    {live.length > 0 && <p>{reason === 'restart' ? words.hint.work.restartWork : words.hint.workflows[sentence]}</p>}
    <ul className="workflow-close-list">{live.map(run => <li key={run.run_id}>
      <strong>{run.name}</strong> <span>{labels[statusKey(run.status)]}</span>
    </li>)}</ul>
  </Sheet>;
}

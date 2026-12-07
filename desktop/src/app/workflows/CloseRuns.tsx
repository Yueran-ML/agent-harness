import { Sheet } from '../Sheet';
import { useWords } from '../locale';
import { onMac } from '../system';
import { isLive, statusKey, type CloseRunsProps } from './runs';

export function CloseRuns({ runs, reason, onCancel, onStopAndContinue }: CloseRunsProps) {
  const words = useWords();
  const labels = words.label.workflows;
  const live = runs.filter(run => run.here && isLive(run));
  if (live.length === 0) return null;
  // Closing may also put the window away in the tray, which is the menu bar on a Mac, where the runs
  // go on. The close is called off first, so that a later one, from the window or from the tray,
  // asks again.
  const bridge = window.columbina;
  const toTray = reason === 'close' && bridge ? () => {
    onCancel();
    void bridge.toTray().catch(() => {});
  } : null;
  const sentence = reason === 'close'
    ? 'Workflows are running. Closing Columbina stops them, and they can be resumed later in the view of workflows.'
    : reason === 'project'
      ? 'Switching projects stops the running workflows. Their results are kept, and they can be resumed later.'
      : 'Opening chat stops the running workflows. Their results are kept, and they can be resumed later.';
  return <Sheet title={labels.Workflows} onClose={onCancel} foot={<>
    <button type="button" className="btn" data-first onClick={onCancel}>
      {reason === 'close' ? labels['Keep Columbina open'] : words.label.cancel}
    </button>
    {toTray && <button type="button" className="btn" data-test="close-runs-tray" onClick={toTray}>
      {onMac() ? labels['Keep running in the menu bar'] : labels['Keep running in the tray']}
    </button>}
    <button type="button" className="btn btn-main" onClick={onStopAndContinue}>
      {reason === 'close' ? labels['Stop them and close'] : labels['Stop them and continue']}
    </button>
  </>}>
    <p>{words.hint.workflows[sentence]}</p>
    <ul className="workflow-close-list">{live.map(run => <li key={run.run_id}>
      <strong>{run.name}</strong> <span>{labels[statusKey(run.status)]}</span>
    </li>)}</ul>
  </Sheet>;
}

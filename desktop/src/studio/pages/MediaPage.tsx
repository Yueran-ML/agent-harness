import type { ReactNode } from 'react';
import { ScanSearch, Users } from 'lucide-react';
import { useWords } from '../../app/locale';
import { useAiContext } from '../ai/context';
import { openPeople } from '../ai/actions/people';
import { openSceneDetector } from '../ai/actions/scenes';
import { useShellWords } from '../ai/shellWords';
import '../ai/ai.css';

/**
 * Media keeps the pool beside its source monitor; Cut and Edit share the same project pool. Above the monitor, the AI tools of the
 * Media page (spec of the video AI round, §17.5): the Scene Cut Detector, on the media loaded in the viewer (Reference Manual 20,
 * p. 459), and the People Management window (p. 416); where the studio has no AI context (a page mounted alone), neither is offered.
 */
export function MediaPage({ pool, monitor, loaded = null }: {
  pool: ReactNode; monitor: ReactNode;
  /** The media that the source monitor has loaded, which the Scene Cut Detector opens on. */
  loaded?: string | null;
}) {
  const ai = useAiContext();
  const labels = useWords().label.studio.videoAi;
  const shell = useShellWords();
  if (ai === null) return <div className="studio-body media-page">{pool}{monitor}</div>;
  const waits = shell.hints['Load a clip in the viewer to find its scene cuts.'];
  return <div className="studio-body media-page">
    {pool}
    <div className="media-page-side">
      <div className="media-page-ai" role="toolbar" aria-label={labels['AI Tools']} data-test="media-page-ai">
        <button type="button" className="btn btn-quiet ai-menu-button" disabled={loaded === null} title={loaded === null ? waits : labels['Scene Cut Detector']}
          onClick={() => { if (loaded !== null) openSceneDetector(ai, loaded); }} data-test="scene-cut-detector">
          <ScanSearch size={14} aria-hidden="true" />{labels['Scene Cut Detector']}
        </button>
        <button type="button" className="btn btn-quiet ai-menu-button" onClick={() => openPeople(ai)} data-test="open-people">
          <Users size={14} aria-hidden="true" />{labels.People}
        </button>
      </div>
      {monitor}
    </div>
  </div>;
}

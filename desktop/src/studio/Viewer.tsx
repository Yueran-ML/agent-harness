import { useEffect, useState } from 'react';
import { useRef } from 'react';
import { RotateCw } from 'lucide-react';
import { useWords } from '../app/locale';
import { onMac } from '../app/system';
import { useViewerRect, type ViewBridge } from './useViewerRect';
import { useViewerPointer, type PointerBridge } from './useViewerPointer';
import type { EngineNotifications, Monitor } from './engine';

/** What of the engine a viewer needs: where it lies, and, on macOS, what the pointer does over it. */
export type ViewerBridge = ViewBridge & PointerBridge;

/** What the viewer says in its place, where no picture can be shown there. */
export type ViewerNotice =
  | { kind: 'failed'; missing: boolean; detail: string }
  | { kind: 'takingOver' }
  | { kind: 'opening' }
  | { kind: 'stopped' }
  | { kind: 'unsupported' }
  | { kind: 'headless' }
  | { kind: 'browser' };

/**
 * The place of the picture. The page draws nothing in it: the engine lays its view over it, in
 * the desktop app. In a browser it is a grey box that says where the preview appears, and where
 * no view can be had it says why. On macOS, where the view is a layer that no event of the
 * system reaches, the page tells it what the pointer does over it (`useViewerPointer`).
 */
export function Viewer({ bridge, native, active, notice, onRetry, monitor = 'source' }: {
  bridge: ViewerBridge;
  /** Whether the shell lays the engine's view over the viewer. */
  native: boolean;
  /** Whether the viewer is shown: the view is hidden once it is not. */
  active: boolean;
  monitor?: Monitor;
  notice: ViewerNotice | null;
  /** Open the project in the studio again. */
  onRetry: () => void;
}) {
  const words = useWords();
  const [link, setLink] = useState<string | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const [outputIssue, setOutputIssue] = useState<{ stalled: boolean; detail: string } | null>(null);
  useEffect(() => {
    setOutputIssue(null);
    if (!native || !active || !bridge?.onEvent) return undefined;
    let latest = -1;
    return bridge.onEvent(event => {
      if (event.kind === 'opened' || event.kind === 'exited') {
        latest = -1;
        setOutputIssue(null);
      }
      if (event.kind !== 'notification' || event.method !== 'view.status') return;
      const status = event.params as EngineNotifications['view.status'] | null;
      if (!status || status.monitor !== monitor || typeof status.instance !== 'number' || status.instance < latest) return;
      latest = status.instance;
      setOutputIssue(status.kind === 'recovered' ? null : { stalled: status.kind === 'stalled', detail: status.message ?? '' });
    });
  }, [active, native, bridge, monitor]);
  useViewerRect(box, native ? bridge : null, active && native, monitor);
  // Where the viewer says something in place of the picture (its button to try again among it), it is the page's.
  useViewerPointer(box, native && onMac() ? bridge : null, active && native && notice === null, monitor);
  const said = words.hint.studio;
  const failure = notice?.kind === 'failed' ? notice.detail : '';
  const schema = /project is of schema (\d+), and this engine reads schema (\d+)/i.exec(failure);
  const newer = (!!schema && Number(schema[1]) > Number(schema[2])) || (/project\.json/i.test(failure) && /unknown field/i.test(failure));
  const unavailable = /engine .*did not answer|no engine for the project .*could be reached/i.test(failure);
  const sentence = notice === null ? null
    : newer ? said.newerProject : unavailable ? said.engineUnavailable
      : /cannot (open|read) .*project\.json/i.test(failure) ? said.unreadableProject
    : notice.kind === 'failed' ? (notice.missing ? said.missing : said.notOpened)
      : said[notice.kind];
  const retry = (!newer && notice?.kind === 'failed') || notice?.kind === 'stopped' || notice?.kind === 'headless';
  return <div className="viewer" data-browser={native ? undefined : ''} data-test="viewer">
    {outputIssue && !notice && <div role="status" className="viewer-output-issue" title={outputIssue.detail}>
      {outputIssue.stalled ? words.label.studio.viewerStalled : words.label.studio.viewerOutputError} {outputIssue.detail}
    </div>}
    <div ref={box} className="viewer-box" data-test="viewer-box">
      {notice && <div className="viewer-notice" role="status" data-kind={notice.kind} data-test="viewer-notice">
        {(notice.kind === 'opening' || notice.kind === 'takingOver') && <span className="moon" aria-hidden="true" />}
        <p data-test="viewer-words">{sentence}</p>
        {notice.kind === 'failed' && notice.missing && <>
          <p className="viewer-install" data-test="viewer-install">{said.install}</p>
          <p className="caption">{words.label.studio.engineQuarantine} · <code>resources/engine/clavilux-engine{navigator.platform.startsWith('Win') ? '.exe' : ''}</code></p>
          <button type="button" className="btn" onClick={() => {
            const url = 'https://github.com/Yueran-ML/agent-harness/releases';
            if (window.clavilux) void window.clavilux.openExternal(url).catch(() => setLink(url));
            else setLink(url);
          }}>{words.label.studio.downloadPage}</button>
          {link && <code>{link}</code>}
        </>}
        {/* What the shell said, in its own words, beneath what the page says of it. */}
        {notice.kind === 'failed' && notice.detail && <p className="caption viewer-detail" lang="en" data-test="viewer-detail">{notice.detail}</p>}
        {retry && <button type="button" className="btn" onClick={onRetry} data-test="retry">
          <RotateCw size={14} aria-hidden="true" />{words.label.studio.retry}
        </button>}
      </div>}
    </div>
  </div>;
}

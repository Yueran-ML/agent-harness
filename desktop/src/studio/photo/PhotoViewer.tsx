import { Maximize, Scan } from 'lucide-react';
import { useWords } from '../../app/locale';
import type { Photo, ViewerPhoto } from '../engine';
import type { ViewBridge } from '../useViewerRect';
import { Viewer, type ViewerNotice } from '../Viewer';
import { PhotoPicture, type PictureRequest } from './PhotoPicture';

/** What the timeline monitor shows of the photos of the page: being asked to show one, showing it, or unable to. */
export type ShownPhoto =
  | { state: 'none' }
  | { state: 'showing'; photo: string }
  | { state: 'shown'; photo: string; answer: ViewerPhoto }
  | { state: 'failed'; photo: string; message: string };

/**
 * The viewer of the Photo page: the timeline monitor's view of the engine, which shows the current photo in place of its timeline
 * (`viewer.photo`), graded and framed, fitted, at 1:1, zoomed and panned by the view, as the Color page hosts it. Where there is
 * no view (a browser) or the engine cannot draw the photo, its thumbnail as the engine draws it is shown instead, or the still of
 * its file, and the page says why.
 */
export function PhotoViewer({ bridge, native, photo, name, shown, active, notice, onRetry, fallback, empty, onFit, onActualSize }: {
  bridge: ViewBridge; native: boolean;
  photo: Photo | null;
  /** The name of the photo's own file. */
  name: string;
  shown: ShownPhoto;
  /** Whether the view is shown: once the engine has drawn a photo for it. */
  active: boolean;
  notice: ViewerNotice | null; onRetry: () => void;
  /** The picture shown where the view cannot show the photo. */
  fallback: PictureRequest | null;
  /** What is said where there is no photo to show. */
  empty: string;
  onFit: () => void; onActualSize: () => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  if (photo === null) {
    return <div className="photo-viewer" data-test="photo-viewer"><p className="caption photo-empty" data-test="viewer-empty">{empty}</p></div>;
  }
  const failure = shown.state === 'failed' && shown.photo === photo.id ? shown.message : null;
  const failed = failure !== null;
  const answer = shown.state === 'shown' && shown.photo === photo.id ? shown.answer : null;
  return <div className="photo-viewer" data-test="photo-viewer" data-drawn={native && !failed ? '' : undefined}>
    {native && !failed
      ? <>
        <div className="photo-viewer-tools">
          <button type="button" className="photo-tool" onClick={onFit} title={labels.fit} data-test="viewer-fit">
            <Maximize size={13} aria-hidden="true" /><span>{labels.fit}</span>
          </button>
          <button type="button" className="photo-tool" onClick={onActualSize} title={labels.actualSize} data-test="viewer-actual">
            <Scan size={13} aria-hidden="true" /><span>{labels.actualSize}</span>
          </button>
          {answer?.width !== undefined && answer.height !== undefined && <span className="caption photo-viewer-size" data-test="viewer-size">
            {`${answer.width} × ${answer.height}`}
          </span>}
        </div>
        <Viewer bridge={bridge} native={native} monitor="timeline" active={active} notice={notice} onRetry={onRetry} />
      </>
      : <>
        <PhotoPicture request={fallback} alt={name} className="photo-viewer-picture" iconSize={40} />
        {failed && <p className="caption photo-viewer-note" role="status" data-test="viewer-note" title={failure ?? undefined}>{said.notDrawn}</p>}
      </>}
  </div>;
}

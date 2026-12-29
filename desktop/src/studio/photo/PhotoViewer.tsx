import type { ReactNode } from 'react';
import { Columns2, Crop, Maximize, Scan } from 'lucide-react';
import { useWords } from '../../app/locale';
import type { MissingLut, Photo, PhotoBefore, PhotoCompare, ViewerPhoto } from '../engine';
import { Viewer, type ViewerBridge, type ViewerNotice } from '../Viewer';
import { PhotoPicture, type PictureRequest } from './PhotoPicture';

/** What the timeline monitor shows of the photos of the page: being asked to show one, showing it, or unable to. */
export type ShownPhoto =
  | { state: 'none' }
  | { state: 'showing'; photo: string }
  | { state: 'shown'; photo: string; answer: ViewerPhoto }
  | { state: 'failed'; photo: string; message: string };

/** The comparison of the photo with a look before it, as the page keeps it: whether it is on, how it is laid out, and with what. */
export interface Comparing { on: boolean; layout: PhotoCompare['layout']; before: PhotoBefore }

/** What `before` is as the value of a choice: `original`, or `v` and the place of a version. */
const beforeValue = (before: PhotoBefore) => (before === 'original' ? 'original' : `v${before.version}`);
const beforeOf = (value: string): PhotoBefore => (value === 'original' ? 'original' : { version: Number(value.slice(1)) });

/**
 * The viewer of the Photo page: the timeline monitor's view of the engine, which shows the current photo in place of its timeline
 * (`viewer.photo`), graded and framed, fitted, at 1:1, zoomed and panned by the view, as the Color page hosts it. Where there is
 * no view (a browser) or the engine cannot draw the photo, its thumbnail as the engine draws it is shown instead, or the still of
 * its file, and the page says why. Its bar turns the crop tool on and off (R), whose panel is shown over the view while it is on,
 * and compares the photo with its own file or another version (`\`); it says quietly where the picture shown is a draft and which
 * LUTs it lacks. While a photo is edited the tools of the page have their bar at the left of the view and their options above it,
 * and it says where some pixels of the photo's layers cannot be read, which the engine draws empty.
 */
export function PhotoViewer({
  bridge, native, photo, name, shown, active, notice, onRetry, fallback, empty, onFit, onActualSize, cropping, onCrop, cropPanel, comparing,
  onCompare, status, toolBar = null, toolOptions = null,
}: {
  bridge: ViewerBridge; native: boolean;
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
  cropping: boolean; onCrop: () => void;
  /** The panel of the crop tool, while it is on. */
  cropPanel: ReactNode;
  comparing: Comparing; onCompare: (comparing: Comparing) => void;
  /**
   * Whether the picture shown is a draft, the LUTs that it lacks, and whether some pixels of its layers cannot be read (and are
   * drawn empty), as the engine last said.
   */
  status: { draft: boolean; missing: MissingLut[]; missingPixels?: boolean; error?: string | undefined } | null;
  /** The tool bar, at the left of the view, and the options of the tool, above it, while the photo is edited. */
  toolBar?: ReactNode;
  toolOptions?: ReactNode;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  const toolHints = words.hint.studio.photoTools;
  if (photo === null) {
    return <div className="photo-viewer" data-test="photo-viewer"><p className="caption photo-empty" data-test="viewer-empty">{empty}</p></div>;
  }
  const failure = shown.state === 'failed' && shown.photo === photo.id ? shown.message : null;
  const failed = failure !== null;
  const answer = shown.state === 'shown' && shown.photo === photo.id ? shown.answer : null;
  const compareWords = labels.compare;
  const canCompare = native && !failed && !cropping;
  const missing = status?.missing ?? [];
  const tools = <div className="photo-viewer-tools">
    <button type="button" className="photo-tool" aria-pressed={cropping} onClick={onCrop} title={`${labels.crop.tool} (R)`} data-test="crop-toggle">
      <Crop size={13} aria-hidden="true" /><span>{labels.crop.tool}</span>
    </button>
    <button type="button" className="photo-tool" aria-pressed={comparing.on && canCompare} disabled={!canCompare}
      onClick={() => onCompare({ ...comparing, on: !comparing.on })} title={native ? `${compareWords.tool} (\\)` : said.compareNeedsView}
      data-test="compare-toggle">
      <Columns2 size={13} aria-hidden="true" /><span>{compareWords.tool}</span>
    </button>
    {comparing.on && canCompare && <>
      <select className="field" aria-label={compareWords.with} title={compareWords.with} value={beforeValue(comparing.before)}
        onChange={event => onCompare({ ...comparing, before: beforeOf(event.target.value) })} data-test="compare-before">
        <option value="original">{compareWords.original}</option>
        {photo.versions.map((look, index) => <option key={index} value={`v${index}`}>{look.name}</option>)}
      </select>
      <select className="field" aria-label={compareWords.layout} title={compareWords.layout} value={comparing.layout}
        onChange={event => onCompare({ ...comparing, layout: event.target.value as Comparing['layout'] })} data-test="compare-layout">
        <option value="split">{compareWords.split}</option>
        <option value="side_by_side">{compareWords.sideBySide}</option>
      </select>
    </>}
    {native && !failed && <>
      <button type="button" className="photo-tool" onClick={onFit} title={labels.fit} data-test="viewer-fit">
        <Maximize size={13} aria-hidden="true" /><span>{labels.fit}</span>
      </button>
      <button type="button" className="photo-tool" onClick={onActualSize} title={labels.actualSize} disabled={comparing.on && canCompare}
        data-test="viewer-actual">
        <Scan size={13} aria-hidden="true" /><span>{labels.actualSize}</span>
      </button>
    </>}
    <span className="photo-gap" />
    {status?.draft === true && <span className="photo-badge" title={said.draft} data-test="viewer-draft">{labels.preview}</span>}
    {missing.length > 0 && <span className="caption photo-viewer-missing" title={`${said.missingLuts} ${missing.map(lut => lut.message).join(' ')}`}
      data-test="viewer-missing-luts">
      <span>{labels.missingLuts}</span> <span data-test="viewer-missing-names">{missing.map(lut => lut.name).join(', ')}</span>
    </span>}
    {answer?.width !== undefined && answer.height !== undefined && <span className="caption photo-viewer-size" data-test="viewer-size">
      {`${answer.width} × ${answer.height}`}
    </span>}
  </div>;
  const drawn = native && !failed;
  return <div className="photo-viewer" data-test="photo-viewer" data-drawn={drawn ? '' : undefined} data-cropping={cropping || undefined}>
    {tools}
    {drawn && toolOptions}
    {drawn && status?.error && <p className="caption photo-viewer-note" role="alert" title={status.error}>{said.notDrawn}</p>}
    {drawn && status?.missingPixels === true && <p className="caption photo-viewer-pixels" role="status" data-test="viewer-missing-pixels">
      {toolHints["Some pixels of this photo's layers cannot be read: they are drawn empty."]}
    </p>}
    {cropPanel}
    {drawn
      ? <div className="photo-viewer-body">
        {toolBar}
        <Viewer bridge={bridge} native={native} monitor="timeline" active={active} notice={notice} onRetry={onRetry} />
      </div>
      : <>
        <PhotoPicture request={fallback} alt={name} className="photo-viewer-picture" iconSize={40} />
        {failed && <p className="caption photo-viewer-note" role="status" data-test="viewer-note" title={failure ?? undefined}>{said.notDrawn}</p>}
      </>}
  </div>;
}

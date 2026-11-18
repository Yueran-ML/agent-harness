import { useWords } from '../../app/locale';
import type { Photo } from '../engine';
import { PhotoPicture, type PictureSource } from './PhotoPicture';

/**
 * The viewer of the Photo page. The engine does not draw photos yet (P3; a viewer, a scope or a sample of a photo is refused as
 * `photo_not_drawn`), so the page asks it for nothing of the viewer: it shows the still that the current version of the photo
 * starts from (its own, or another file's), as large as the engine draws a thumbnail and scaled to fit, and says quietly that
 * the photo itself comes later.
 */
export function PhotoViewer({ photo, picture, name, source, empty }: {
  photo: Photo | null;
  /** The still that it shows, and the name of the photo's own file. */
  picture: string | null; name: string;
  source: PictureSource;
  /** What is said where there is no photo to show. */
  empty: string;
}) {
  const words = useWords();
  const said = words.hint.studio.photoPage;
  return <div className="photo-viewer" data-test="photo-viewer">
    {photo === null
      ? <p className="caption photo-empty" data-test="viewer-empty">{empty}</p>
      : <>
        <PhotoPicture media={picture} source={source} alt={name} className="photo-viewer-picture" iconSize={40} />
        <p className="caption photo-viewer-note" data-test="viewer-note">{said.drawnLater}</p>
      </>}
  </div>;
}

import { User } from 'lucide-react';
import { useWords } from '../../../app/locale';
import type { AnalysedFace } from '../../photoEngine';
import { faceCrop, faceNumber, glassesOf, offOf, ownOf, type BeautyContent, type FaceSource, type ReshapeContent } from './beauty';

/** How wide and high the thumbnail of a face is, in pixels (`.photo-beauty-face-thumb`). */
export const FACE_BOX = 40;

/** What the Beauty tab gives the list of the faces. */
export interface FacesListProps {
  /** The faces of the analysis of the current version (`photo.analysis`), `f1` the widest first. */
  faces: readonly AnalysedFace[];
  /** What their thumbnails are cut from, where the photo's thumbnail and its size are known; else each shows an icon. */
  source: FaceSource | null;
  /** The contents of the beauty layer and of the reshape layer of the version, where it has them. */
  beauty: BeautyContent | undefined;
  reshape: ReshapeContent | undefined;
  /** Whether each takes a change: the version has it, and it is not locked. */
  beautyOpen: boolean;
  reshapeOpen: boolean;
  /** The face chosen: clicked here or with the faces tool, the one whose own values the sliders set. */
  chosen: string | null;
  onChoose: (face: string) => void;
  /** Turn a face off (none of the beauty and the reshaping) or on again. */
  onOff: (face: string, off: boolean) => void;
  /** Give a face values of its own, or take them away (this face on its own). */
  onOwn: (face: string, own: boolean) => void;
  /** Say that a face wears glasses: its eyes are not made larger. */
  onGlasses: (face: string, glasses: boolean) => void;
}

/** The thumbnail of a face, cut from the photo's; an icon where it cannot be. */
function FaceThumb({ face, source, name }: { face: AnalysedFace; source: FaceSource | null; name: string }) {
  const crop = source === null ? null : faceCrop(face.rect, source, FACE_BOX);
  if (source === null || crop === null) {
    return <span className="photo-beauty-face-thumb" aria-hidden="true" data-test="beauty-face-icon"><User size={18} /></span>;
  }
  return <span className="photo-beauty-face-thumb" role="img" aria-label={name} data-test="beauty-face-thumb" style={{
    backgroundImage: `url("${source.picture.src}")`,
    backgroundSize: `${crop.width.toFixed(2)}px ${crop.height.toFixed(2)}px`,
    backgroundPosition: `${crop.x.toFixed(2)}px ${crop.y.toFixed(2)}px`,
  }} />;
}

/**
 * The faces of the Beauty tab (spec of 2026-11-27 §13.6.5): each face of the analysis with its thumbnail cut from the photo's, its
 * name (Face 1 the widest) and whether it is a subject (the reshaping deforms the subjects alone unless every face is asked); and
 * for each, whether the beauty and the reshaping are done to it (On), whether it has values of its own (On its own: the sliders then
 * set its own while it is chosen), and whether it wears glasses (its eyes are not made larger). A face is chosen by a click on it,
 * here or on the photo with the faces tool that Show mesh binds.
 */
export function FacesList({ faces, source, beauty, reshape, beautyOpen, reshapeOpen, chosen, onChoose, onOff, onOwn, onGlasses }: FacesListProps) {
  const labels = useWords().label.studio.photoBeauty;
  const open = beautyOpen || reshapeOpen;
  return <ul className="photo-beauty-faces" aria-label={labels.Faces} data-test="beauty-faces">
    {faces.map((face, at) => {
      const name = `${labels.Face} ${faceNumber(face.id, at)}`;
      const off = offOf(beauty, reshape, face.id);
      const own = ownOf(beauty, reshape, face.id);
      const glasses = glassesOf(reshape, face.id);
      return <li key={face.id} className="photo-beauty-face" data-face={face.id} data-chosen={chosen === face.id || undefined}
        data-off={off || undefined} data-test="beauty-face">
        <button type="button" className="photo-beauty-face-pick" aria-pressed={chosen === face.id} onClick={() => onChoose(face.id)}
          data-test="beauty-face-pick">
          <FaceThumb face={face} source={source} name={name} />
          <span className="photo-beauty-face-name" data-test="beauty-face-name">{name}</span>
          {face.subject && <span className="caption" data-test="beauty-face-subject">{labels.Subject}</span>}
        </button>
        <label className="photo-beauty-check"><input type="checkbox" checked={!off} disabled={!open}
          onChange={event => onOff(face.id, !event.target.checked)} data-test="beauty-face-on" />{labels.On}</label>
        <label className="photo-beauty-check"><input type="checkbox" checked={own} disabled={!open}
          onChange={event => onOwn(face.id, event.target.checked)} data-test="beauty-face-own" />{labels['On its own']}</label>
        <label className="photo-beauty-check"><input type="checkbox" checked={glasses} disabled={!reshapeOpen}
          onChange={event => onGlasses(face.id, event.target.checked)} data-test="beauty-face-glasses" />{labels.Glasses}</label>
      </li>;
    })}
  </ul>;
}

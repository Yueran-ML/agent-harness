import { useEffect, useState } from 'react';
import { Film } from 'lucide-react';
import { FramePictures, MAIN_HEIGHT, SIDE_HEIGHT } from './rpc';
import type { SceneWords } from './words';

/** The picture of a frame that a viewer shows: the last one read of the frames it was asked for, or none; none where there is no frame. */
function usePicture(pictures: FramePictures, slot: string, frame: number | null, height: number): string | null {
  const [image, setImage] = useState<string | null>(null);
  useEffect(() => {
    if (frame === null) {
      setImage(null);
      return undefined;
    }
    let live = true;
    pictures.want(slot, frame, height, (got) => { if (live) setImage(got); });
    return () => { live = false; };
  }, [pictures, slot, frame, height]);
  return frame === null ? null : image;
}

/** One viewer: the picture of its frame, or the mark of a film where it has none; named by what it shows. */
function Viewer({ pictures, slot, frame, height, label, main = false }: {
  pictures: FramePictures; slot: string; frame: number | null; height: number; label: string; main?: boolean;
}) {
  const image = usePicture(pictures, slot, frame, height);
  return <figure className={main ? 'scene-viewer scene-viewer-main' : 'scene-viewer'} aria-label={label} data-frame={frame ?? undefined}
    data-test={`scene-viewer-${slot}`}>
    <div className="scene-viewer-picture">
      {image !== null ? <img src={image} alt="" draggable={false} data-test={`scene-picture-${slot}`} /> : <Film size={main ? 28 : 18} aria-hidden="true" />}
    </div>
    <figcaption className="caption">{label}</figcaption>
  </figure>;
}

/**
 * The three viewers of the Scene Detect window (Reference Manual 20, pp. 459–460): at the left the last frame of the shot that goes
 * out (the frame before the playhead), in the middle the first frame of the shot that comes in (the playhead's), and at the right its
 * second. On a cut, the left is unlike the other two, which are alike; three alike are no cut. A side that has no frame (before the
 * first, after the last) shows none.
 */
export function ScenePictures({ pictures, frame, count, words }: { pictures: FramePictures; frame: number; count: number; words: SceneWords }) {
  const { labels } = words;
  return <div className="scene-viewers" data-test="scene-viewers">
    <Viewer pictures={pictures} slot="before" frame={frame > 0 ? frame - 1 : null} height={SIDE_HEIGHT} label={labels['Last frame of the outgoing shot']} />
    <Viewer pictures={pictures} slot="at" frame={frame} height={MAIN_HEIGHT} label={labels['First frame of the incoming shot']} main />
    <Viewer pictures={pictures} slot="after" frame={frame + 1 < count ? frame + 1 : null} height={SIDE_HEIGHT} label={labels['Second frame of the incoming shot']} />
  </div>;
}

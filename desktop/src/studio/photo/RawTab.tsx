import { useEffect, useMemo, useRef, useState } from 'react';
import { RotateCcw } from 'lucide-react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import { callEngine, type CameraRaw, type Media, type Photo, type RawGot } from '../engine';
import { RawField, type RawFieldEvents } from '../color/CameraRawPalette';
import { fromOf, rawControls, rawGroups, settableNow, valueOf, type RawSaid } from '../color/cameraRaw';
import { useAudioGesture } from '../timeline/useAudioGesture';
import { isCameraRaw, photoPlaces, photoRawOf, photoRawOp, photoSettingOp, pictureOf } from './raw';
import '../color/cameraRaw.css';

/**
 * What the engine says of the raw file of a photo (`raw.get` of its media): the settings that its source lets be set (`said.specs`)
 * and the file's own values (`said.camera`). Asked once for each media, since neither changes with what a version sets.
 */
function useSaid(bridge: Pick<EngineBridge, 'call'>, session: number, media: string | null, onFailure: (failure: unknown) => void) {
  const [got, setGot] = useState<RawGot | null>(null);
  const [asking, setAsking] = useState(false);
  const failed = useRef(onFailure);
  failed.current = onFailure;
  useEffect(() => {
    setGot(null);
    if (media === null) { setAsking(false); return undefined; }
    let over = false;
    setAsking(true);
    callEngine(bridge, 'raw.get', { media }, { expectedSession: session }).then(
      // An engine that answers something else (an older one, a stand-in of a test) is taken as one that says nothing.
      (answer) => { if (!over) { setGot(answer?.settings === undefined ? null : answer); setAsking(false); } },
      (failure) => { if (!over) { setGot(null); setAsking(false); failed.current(failure); } },
    );
    return () => { over = true; };
  }, [bridge, session, media]);
  return { said: got !== null && got.media === media ? got.said : null, asking };
}

/**
 * The Raw tab of the inspector of the Photo page (DaVinci Resolve 21), and the Camera Raw palette of the Color page while it grades a
 * photo: how the current version of the current photo develops the camera raw that it starts from (`raw` of its look, set whole by
 * `set_photo_raw`; PROTOCOL.md, "Camera raw"). Its controls are those of the Camera Raw palette (`RawField`), made of what the
 * source of the file says can be set: White Balance (As Shot or Custom), Color Temp and Tint of a custom one, Exposure, Highlight
 * Recovery and the demosaic. Each shows what the version sets, else the file's own value, else the default; the button beside one
 * that the version sets takes it away, so that the file's shows again, and Reset All takes them all away. A slider dragged is one
 * gesture and one step to undo; a check box and a menu are one transaction each. Each version keeps its own settings, so another
 * version chosen shows its own. A photo that is not camera raw (a JPEG, a HEIC) says so, and shows no controls.
 */
export function RawTab({ bridge, session, revision, photo, media, onProblem }: {
  bridge: Pick<EngineBridge, 'call'>;
  session: number;
  revision: number;
  /** The current photo, whose current version is set. */
  photo: Photo | null;
  /** The media of the project, by their ids: the still that the version starts from is found there. */
  media: ReadonlyMap<string, Media>;
  /** Say that a change was refused. */
  onProblem: (failure: unknown) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.cameraRaw;
  const said = words.hint.studio.cameraRaw;
  const picture = photo === null ? undefined : media.get(pictureOf(photo));
  const raw = isCameraRaw(picture);
  const { said: fileSaid, asking } = useSaid(bridge, session, raw && picture !== undefined ? picture.id : null, onProblem);
  const [dragged, setDragged] = useState<{ id: string; value: number } | null>(null);
  const gesture = useAudioGesture({
    bridge, session, revision, identity: JSON.stringify(['photo-raw', photo?.id ?? null, photo?.version ?? null]),
    locked: photo === null || !raw, onFailure: (failure) => { setDragged(null); onProblem(failure); },
  });
  const blocked = useRef(false);
  const begun = useRef<CameraRaw | null>(null);
  const saidNow: RawSaid | null = fileSaid;
  const controls = useMemo(() => rawControls(saidNow?.specs ?? [], saidNow?.format ?? null), [saidNow]);

  if (photo === null) return <p className="caption" data-test="raw-tab-empty">{words.hint.studio.photoPage.noPhoto}</p>;
  if (!raw) return <p className="caption color-empty" data-test="raw-tab-not-raw">{said.photoNotRaw}</p>;
  if (saidNow === null) {
    return <p className="caption" role="status" data-test={asking ? 'raw-tab-asking' : 'raw-tab-unavailable'}>
      {asking ? said.asking : said.photoUnreadable}
    </p>;
  }

  const id = photo.id;
  const own = photoRawOf(photo);
  const places = photoPlaces(photo);
  const events: RawFieldEvents = {
    begin: () => {
      // What the version held as the drag began, which a cancel puts back.
      begun.current = own;
      blocked.current = !gesture.start([photoRawOp(id, own)]);
    },
    move: (setting, value) => {
      if (blocked.current) return;
      if (gesture.active()) {
        // Each move sets the version whole, from what it held as the drag began.
        gesture.preview([photoSettingOp(id, begun.current, setting, value)]);
        setDragged({ id: setting, value });
      } else gesture.commit([photoSettingOp(id, own, setting, value)]);
    },
    end: () => { if (!blocked.current && gesture.active()) gesture.end(); blocked.current = false; setDragged(null); },
    set: (setting, value) => gesture.commit([photoSettingOp(id, own, setting, value)]),
  };

  return <div className="camera-raw photo-raw" data-test="raw-tab">
    <p className="caption" data-test="raw-tab-version">{said.photoVersion}</p>
    {controls.length === 0 && <p className="caption color-empty">{said.noSettings}</p>}
    {rawGroups(controls).map(({ group, controls: inGroup }) => <section key={group} className="camera-raw-group" aria-label={group || labels.settings}>
      {group !== '' && <h4 className="overline">{group}</h4>}
      {inGroup.map((control) => {
        const { spec } = control;
        const set = fromOf(places, spec.id) !== 'file';
        const value = dragged?.id === spec.id ? dragged.value : valueOf(places, saidNow, spec);
        return <RawField key={spec.id} control={control} value={value} from={null} disabled={!settableNow(spec, places, saidNow)}
          events={events} onReset={set ? () => gesture.commit([photoSettingOp(id, own, spec.id, undefined)]) : null} />;
      })}
    </section>)}
    <button type="button" className="btn photo-raw-reset" disabled={own === null} onClick={() => gesture.commit([photoRawOp(id, null)])}
      data-test="raw-tab-reset-all"><RotateCcw size={14} aria-hidden="true" /><span>{labels.resetAll}</span></button>
  </div>;
}

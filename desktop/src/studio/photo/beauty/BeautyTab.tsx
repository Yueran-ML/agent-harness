import { useRangeDrag } from '../useRangeDrag';
import { useEffect, useId, useRef, useState } from 'react';
import { Eraser, RefreshCw, RotateCcw, Scan, Sparkles, WandSparkles } from 'lucide-react';
import { useWords } from '../../../app/locale';
import { Sheet } from '../../../app/Sheet';
import type { EngineBridge } from '../../../bridge';
import { callEngine, type Blemishes, type Op, type Photo, type Style } from '../../engine';
import type { AnalysedFace, AnalysedPerson, PhotoAnalysis, PhotoJobSpec, ToolColour } from '../../photoEngine';
import type { Change } from '../../timeline/commands';
import { useAudioGesture } from '../../timeline/useAudioGesture';
import type { PhotoJobs } from '../jobs/useJobs';
import type { PhotoTool } from '../tools/usePhotoTool';
import {
  allFacesOps, BEAUTY_ROWS, beautyOf, BLEMISH_NAMES, BLEMISHES, blemishesOps, faceGlassesOps, faceNumber, faceOffOps, faceOwnOps,
  isDeformation, molesOps, ownOf, personOf, personOps, protectOps, resetOps, RESHAPE_ROWS, reshapeOf, restoreOps, sliderDefault, sliderSent, sliderValue,
  STYLE_NAMES, styleOf, STYLES, strengthOps, type FaceSource, type ItemRow, type SliderContext, type SliderId,
} from './beauty';
import { FacesList } from './FacesList';
import './beauty.css';

/** What the inspector gives the Beauty tab. */
export interface BeautyTabProps {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>;
  session: number;
  revision: number;
  /** The current photo, and what tells its look from another (`lookKey`). */
  photo: Photo | null;
  look: string | null;
  /** Send operations as one transaction: whether it was done. */
  onApply: (ops: Op[]) => Promise<boolean>;
  /** Say that a change was refused. */
  onProblem: (failure: unknown) => void;
  /** The tool of the page (showing the mesh binds the faces tool, whose state names the face clicked), and its jobs. */
  tool: PhotoTool;
  jobs: PhotoJobs;
  /**
   * The layer chosen in the Layers panel, and choosing one there: Erase beauty and Erase deformation choose the beauty or the
   * reshape layer and bind the page's brush on its mask, in black. Where the inspector gives neither, the Erase buttons say to paint
   * the layer's mask from the Layers panel.
   */
  layer?: string | null;
  onLayer?: (layer: string) => void;
}

/** How high the photo's thumbnail that the faces are cut from is asked for (`photo.thumbnail`), in pixels. */
export const FACE_SOURCE_HEIGHT = 256;
/**
 * How long after the look of the photo changes its analysis is asked for again, and its thumbnail drawn again for the faces: a drag
 * of a slider changes the look at every step, and neither is asked for meanwhile. Another photo is asked for at once.
 */
export const ANALYSIS_MS = 250;
export const FACE_SOURCE_MS = 750;
/** What the brush paints on a mask to take away what its layer does there (white brings it back). */
const BLACK: ToolColour = [0, 0, 0];
const NO_FACES: readonly AnalysedFace[] = [];
const NO_PEOPLE: readonly AnalysedPerson[] = [];

/**
 * Run `ask` (which is told whether its answer is still wanted) at once where `key` is new, else `ms` after `look` last changed: what
 * the tab asks of a photo is asked again as its look settles, not at each step of a drag.
 */
function useAsked(key: string | null, look: string | null, ms: number, ask: (wanted: () => boolean) => void): void {
  const asked = useRef<string | null>(null);
  const latest = useRef(ask);
  latest.current = ask;
  useEffect(() => {
    if (key === null) {
      asked.current = null;
      return undefined;
    }
    let over = false;
    const wanted = () => !over;
    const fresh = asked.current !== key;
    asked.current = key;
    if (fresh) {
      latest.current(wanted);
      return () => { over = true; };
    }
    const later = setTimeout(() => latest.current(wanted), ms);
    return () => { over = true; clearTimeout(later); };
  }, [key, look, ms]);
}

/**
 * The analysis of the current version of `photo` as the engine keeps it (`photo.analysis`, which runs none), asked again as its
 * look settles (the engine puts an analysis into its layers as a change of its own) and when `again` changes; none until it is
 * told, and where the engine tells none.
 */
function useAnalysis(bridge: Pick<EngineBridge, 'call'>, session: number, photo: string | null, look: string | null, again: number): PhotoAnalysis | null {
  const [told, setTold] = useState<{ photo: string; analysis: PhotoAnalysis } | null>(null);
  useAsked(photo === null ? null : `${session}/${photo}/${again}`, look, ANALYSIS_MS, (wanted) => {
    if (photo === null) return;
    callEngine(bridge, 'photo.analysis', { photo }, { expectedSession: session }).then((analysis) => {
      if (wanted()) setTold({ photo, analysis });
    }, () => { if (wanted()) setTold(null); });
  });
  return told !== null && told.photo === photo ? told.analysis : null;
}

/**
 * What the thumbnails of the faces are cut from: the photo's thumbnail (`photo.thumbnail`) and the size of the photo as it is framed,
 * which the viewer tells of the photo that it shows as it is (`viewer.photo`, in whose output pixels the faces' rectangles are);
 * none where it shows another photo, or the photo uncropped or compared, or where nothing is wanted.
 */
function useFaceSource(bridge: Pick<EngineBridge, 'call'>, session: number, photo: string | null, look: string | null, wanted: boolean): FaceSource | null {
  const [made, setMade] = useState<{ photo: string; source: FaceSource } | null>(null);
  useAsked(photo === null || !wanted ? null : `${session}/${photo}`, look, FACE_SOURCE_MS, (still) => {
    if (photo === null) return;
    const asked = { expectedSession: session };
    Promise.all([
      callEngine(bridge, 'viewer.photo', {}, asked),
      callEngine(bridge, 'photo.thumbnail', { photos: [photo], height: FACE_SOURCE_HEIGHT }, asked),
    ]).then(([shown, drawn]) => {
      if (!still()) return;
      const thumbnail = drawn.thumbnails.find(each => each.photo === photo);
      const framed = shown.photo === photo && shown.uncropped !== true && shown.compare == null;
      if (thumbnail === undefined || !('png' in thumbnail) || !framed || shown.width === undefined || shown.height === undefined) {
        setMade(null);
        return;
      }
      setMade({
        photo,
        source: {
          output: { width: shown.width, height: shown.height },
          picture: { src: `data:image/png;base64,${thumbnail.png}`, width: thumbnail.width, height: thumbnail.height },
        },
      });
    }, () => { if (still()) setMade(null); });
  });
  return made !== null && made.photo === photo ? made.source : null;
}

/**
 * A slider of the Beauty tab: its name (with the mark of a deformation), which a double click puts back to its default, its value as
 * a slider of 0 to 100 shows it, and its track, whose drag, or run of keys, is one step to undo. A hint under it says what the engine
 * found of it.
 */
function BeautySlider({ slider, label, least, most, value, disabled, deformation, hint, onStart, onMove, onEnd, onCancel, onReset }: {
  slider: SliderId; label: string; least: number; most: number;
  /** The share that it is at. */
  value: number;
  disabled: boolean;
  /** The mark of a deformation, or none. */
  deformation: string | null;
  hint: string | null;
  onStart: () => void; onMove: (value: number) => void; onEnd: () => void; onCancel: () => void; onReset: () => void;
}) {
  const id = useId();
  const rangeDrag = useRangeDrag(onStart, amount => onMove(amount / 100), onEnd, onCancel);
  const shown = Math.round(value * 100);
  return <div className="photo-beauty-slider" data-slider={slider} data-disabled={disabled || undefined} data-test={`beauty-${slider}`}>
    <label className="photo-beauty-slider-name" htmlFor={id}
      onDoubleClick={(event) => { event.preventDefault(); if (!disabled) onReset(); }}>
      <span>{label}</span>
      {deformation !== null && <span className="photo-beauty-deformation" data-test="beauty-deformation-mark">{deformation}</span>}
    </label>
    <output className="mono photo-beauty-slider-value" htmlFor={id} data-test={`beauty-value-${slider}`}>{shown}</output>
    <input id={id} type="range" onDoubleClick={() => { if (!disabled) onReset(); }} min={Math.round(least * 100)} max={Math.round(most * 100)} step={1} value={shown} disabled={disabled}
      {...rangeDrag} data-test={`beauty-slider-${slider}`} />
    {hint !== null && <p className="caption photo-beauty-hint" data-test={`beauty-hint-${slider}`}>{hint}</p>}
  </div>;
}

/**
 * The Beauty tab of the inspector of the Photo page (spec of 2026-11-27 §13.6 and §17.6; PROTOCOL.md, "Beauty of photos"), as the
 * beauty panels of the photo apps have it:
 *
 * - **One-click beauty**: Natural or Refined (the job `beauty`, its face reshaping with it), and the strength of the style, whose drag
 *   restyles the beauty and the reshape layers in one gesture of `set_layer`, the items set by hand kept.
 * - **The items**: smoothing, texture, brighter skin, bright eyes and white teeth of the beauty layer; and, marked as deformation,
 *   larger eyes, a slimmer face, the chin, a slimmer body and longer legs of the reshape layer, with what the engine found of them (the
 *   background bent near the body, another person stretched with the legs), the background's protection, every face or the subjects
 *   alone, and the person whose body and legs are reshaped (the band of that person's legs written along). Each drag is a gesture of
 *   `set_layer` that marks the item set by hand, of the face chosen where it is on its own; a drag where the version has no such layer
 *   yet adds it with that value as it is let go. The blemishes that the beauty layer heals and its moles, Find blemishes (the job
 *   `blemishes`; the blemish tool of the tool bar adds and takes away spots), and Erase beauty or Erase deformation (the page's brush
 *   in black on that layer's mask).
 * - **The faces** of the analysis (`FacesList`): each on or off, on its own, wearing glasses; Show mesh binds the faces tool, which
 *   draws their ovals on the photo and chooses the face clicked; Detect faces again (the job `analyze`, forced).
 * - **Reset** takes the beauty and the reshape layers away, one step.
 *
 * What it sends of a layer's content never names its analysis, which the engine keeps.
 */
export function BeautyTab({ bridge, session, revision, photo, look, onApply, onProblem, tool, jobs, layer = null, onLayer }: BeautyTabProps) {
  const words = useWords();
  const labels = words.label.studio.photoBeauty;
  const said = words.hint.studio.photoBeauty;
  const id = useId();
  const photoId = photo?.id ?? null;
  const version = photo === null ? undefined : photo.versions[photo.version];
  const beauty = beautyOf(version);
  const reshape = reshapeOf(version);
  const [again, setAgain] = useState(0);
  const analysis = useAnalysis(bridge, session, photoId, look, again);
  const analysed = analysis !== null && analysis.analysed === true;
  const faces = analysis !== null && analysis.analysed === true ? analysis.faces : NO_FACES;
  const people = analysis !== null && analysis.analysed === true ? analysis.people : NO_PEOPLE;
  const source = useFaceSource(bridge, session, photoId, look, faces.length > 0);
  const [chosen, setChosen] = useState<string | null>(null);
  const [detecting, setDetecting] = useState<string | null>(null);
  const [resetting, setResetting] = useState(false);
  useEffect(() => { setChosen(null); setDetecting(null); setResetting(false); }, [photoId]);
  // A face clicked on the photo with the faces tool (Show mesh) is the face chosen in the list.
  const clicked = tool.state !== null && tool.state.kind === 'faces' ? tool.state.face : undefined;
  useEffect(() => { if (clicked !== undefined) setChosen(clicked); }, [clicked]);
  // Detect faces again: the analysis is asked for again once its job has ended.
  const detected = detecting === null ? undefined : jobs.jobs.find(job => job.job === detecting)?.outcome ?? undefined;
  useEffect(() => {
    if (detected === undefined) return;
    setDetecting(null);
    setAgain(count => count + 1);
  }, [detected]);

  // The sliders: each drag, or run of keys, one gesture of `set_layer`, or one `add_layer` as it is let go where the layer is not
  // there yet; the value dragged is shown until the copy is told of it, or another face is chosen.
  const ownFace = chosen !== null && ownOf(beauty?.content, reshape?.content, chosen) ? chosen : null;
  const context: SliderContext = { face: ownFace, people, names: { beauty: labels.Beauty, reshape: labels.Reshape } };
  const [dragged, setDragged] = useState<{ slider: SliderId; value: number } | null>(null);
  const held = useRef<{ slider: SliderId; added: boolean; value: number; moved: boolean } | null>(null);
  const adding = useRef(false);
  useEffect(() => { if (held.current === null) setDragged(null); }, [revision, photoId, chosen]);
  const gesture = useAudioGesture({
    bridge, session, revision, identity: `beauty/${photoId ?? ''}`, locked: photoId === null,
    onFailure: (failure) => { setDragged(null); onProblem(failure); },
  });
  const now = useRef({ photoId, version, context, onApply });
  now.current = { photoId, version, context, onApply };
  const changes = (ops: Op[]): Change[] => ops.map(op => op as unknown as Change);
  const start = (slider: SliderId): boolean => {
    if (held.current !== null) return held.current.slider === slider;
    const at = now.current;
    if (at.photoId === null || adding.current) return false;
    const value = sliderValue(at.version, slider, at.context.face);
    const probe = sliderSent(at.photoId, at.version, slider, value, at.context);
    if (probe === null) return false;
    if (!probe.added && !gesture.start(changes(restoreOps(at.photoId, at.version, slider)))) return false;
    held.current = { slider, added: probe.added, value, moved: false };
    return true;
  };
  const move = (slider: SliderId, value: number) => {
    if (!start(slider)) return;
    const mine = held.current;
    const at = now.current;
    if (mine === null || at.photoId === null) return;
    mine.value = value;
    mine.moved = true;
    setDragged({ slider, value });
    if (mine.added) return;
    const sent = sliderSent(at.photoId, at.version, slider, value, at.context);
    if (sent !== null && !sent.added) gesture.preview(changes(sent.ops));
  };
  const cancelDrag = () => {
    const current = held.current;
    if (!current) return;
    held.current = null; setDragged(null);
    if (!current.added) gesture.cancel();
  };
  const end = () => {
    const mine = held.current;
    if (mine === null) return;
    held.current = null;
    if (!mine.added) {
      gesture.end();
      return;
    }
    const at = now.current;
    const sent = at.photoId === null || !mine.moved ? null : sliderSent(at.photoId, at.version, mine.slider, mine.value, at.context);
    if (sent === null || !sent.added) {
      setDragged(null);
      return;
    }
    adding.current = true;
    void at.onApply(sent.ops).then((done) => { if (!done) setDragged(null); }, () => setDragged(null))
      .finally(() => { adding.current = false; });
  };
  const shownValue = (slider: SliderId) => (dragged !== null && dragged.slider === slider ? dragged.value
    : sliderValue(version, slider, ownFace));
  // A double click on a slider's name puts it back to its default, one step; where the layer is not there yet it is there already.
  const reset = (slider: SliderId) => {
    const at = now.current;
    const value = sliderDefault(slider);
    if (held.current !== null || at.photoId === null || shownValue(slider) === value) return;
    const sent = sliderSent(at.photoId, at.version, slider, value, at.context);
    if (sent !== null && !sent.added) void at.onApply(sent.ops);
  };

  if (photo === null) {
    return <div className="photo-beauty" data-test="beauty-tab">
      <p className="caption" data-test="beauty-empty">{words.hint.studio.photoPage.noPhoto}</p>
    </div>;
  }
  const on = photo.id;
  const send = (ops: Op[]) => { if (ops.length > 0) void onApply(ops); };
  const running = (kind: string) => jobs.jobs.some(job => job.photo === on && job.kind === kind && job.outcome === null);
  const ask = (job: PhotoJobSpec, name?: string) => jobs.start(on, job, name === undefined ? {} : { name });
  const styled = styleOf(version);
  const beautyLocked = beauty?.layer.locked === true;
  const reshapeLocked = reshape?.layer.locked === true;
  const beautyOpen = beauty !== null && !beautyLocked;
  const reshapeOpen = reshape !== null && !reshapeLocked;
  // One click asks for the style at the strength that the version's style has (1 where it has none), its face reshaped with it.
  const oneClick = (style: Style) => {
    const strength = styled?.strength ?? 1;
    const job: PhotoJobSpec = strength === 1 ? { kind: 'beauty', style, deform: true } : { kind: 'beauty', style, deform: true, strength };
    void ask(job, labels.Beauty);
  };
  const styling = running('beauty');

  // The person whose body and legs are reshaped, the band of that person's legs, and what the engine found of the reshaping.
  const person = personOf(people, reshape?.content.person);
  const band = person?.band ?? reshape?.content.band;
  const legsPending = (reshape?.content.legs ?? 0) > 0 && reshape?.content.band === undefined;
  const bent = analysis?.reshape?.bent ?? 0;
  const stretched = analysis?.reshape?.legs_faces ?? 0;
  const hintOf = (row: ItemRow): string | null => {
    if (row.layer !== 'reshape') return null;
    if (row.value === 'body') {
      if (analysed && (people.length === 0 || analysis?.reshape?.body_found === false)) return said['No usable body shape was found.'];
      if (bent > 0) return said['The background bends near the body.'];
      return (analysis?.reshape?.body ?? 1) < 1 ? said['The effect was reduced to prevent distortion.'] : null;
    }
    if (row.value !== 'legs') {
      const done = (analysis?.reshape?.faces ?? []).filter((_, i) => ownFace === null || faces[i]?.id === ownFace);
      if (done.some(face => face.gate <= 0)) return said['Some faces were excluded by selection, pose or detection quality.'];
      if (row.value !== 'eyes' && done.some(face => face.covered)) return said['The lower face is covered.'];
      if (row.value === 'eyes' && done.some(face => face.glasses)) return said['Glasses limit eye enlargement.'];
      if (done.some(face => face.gate < 1 || face.share < 1)) return said['The effect was reduced to prevent distortion.'];
      return null;
    }
    if (legsPending) return said['Leg length is unchanged. Analyse the photo and apply the detected legs.'];
    if (band === undefined) return analysed ? said['The legs of a person are not found in this photo.'] : null;
    return stretched > 0 ? said['Another person is stretched with the legs.'] : null;
  };
  // The items of the faces (every one of the beauty layer, and the eyes, the face and the chin of the reshape) do nothing where no
  // face is found, or the faces are not detected yet.
  const faceless = !analysed || faces.length === 0;
  const itemSlider = (row: ItemRow) => {
    const legsLost = row.layer === 'reshape' && row.value === 'legs' && band === undefined;
    const bodyLost = row.layer === 'reshape' && row.value === 'body'
      && (people.length === 0 || analysis?.reshape?.body_found === false) && !shownValue(row.id);
    const ofFaces = row.layer === 'beauty' || row.own !== null;
    return <BeautySlider key={row.id} slider={row.id} label={labels[row.label]} least={row.least} most={row.most} value={shownValue(row.id)}
      disabled={(row.layer === 'beauty' ? beautyLocked : reshapeLocked) || bodyLost || legsLost || (ofFaces && faceless)}
      deformation={isDeformation(row) ? labels.Reshaping : null} hint={hintOf(row)}
      onStart={() => { start(row.id); }} onMove={value => move(row.id, value)} onEnd={end} onCancel={cancelDrag} onReset={() => reset(row.id)} />;
  };

  // Show mesh and Erase: the page's tool, bound on the photo shown.
  const meshing = tool.chosen?.kind === 'faces';
  const erasing = (target: string | undefined) => target !== undefined && tool.chosen?.kind === 'brush' && tool.chosen.target === 'mask'
    && layer === target;
  const erase = (target: string | undefined) => {
    if (target === undefined || onLayer === undefined) return;
    if (erasing(target)) {
      tool.pick(null);
      return;
    }
    onLayer(target);
    tool.pick('brush', { target: 'mask', options: { colour: BLACK } });
  };
  const eraseTitle = onLayer === undefined ? said['Choose the layer in the Layers panel and paint its mask with black.'] : undefined;
  const erasingNow = erasing(beauty?.layer.id) || erasing(reshape?.layer.id);
  const chosenAt = chosen === null ? -1 : faces.findIndex(face => face.id === chosen);
  const spots = beauty?.content.spots?.length ?? 0;
  const resettable = resetOps(on, version).length > 0;

  return <div className="photo-beauty" data-photo={on} data-test="beauty-tab">
    <section className="photo-beauty-group" aria-labelledby={`${id}-style`} data-test="beauty-styles">
      <h3 id={`${id}-style`} className="overline"><Sparkles size={12} aria-hidden="true" />{labels['One-click beauty']}</h3>
      <div className="photo-beauty-row">
        {STYLES.map(style => <button key={style} type="button" className="btn" aria-pressed={styled?.style === style}
          disabled={styling || beautyLocked || reshapeLocked} onClick={() => oneClick(style)} data-test={`beauty-style-${style}`}>
          {labels[STYLE_NAMES[style]]}</button>)}
      </div>
      <BeautySlider slider="strength" label={labels.Strength} least={0} most={1} value={shownValue('strength')}
        disabled={strengthOps(on, version, 1).length === 0} deformation={null} hint={null}
        onStart={() => { start('strength'); }} onMove={value => move('strength', value)} onEnd={end} onCancel={cancelDrag} onReset={() => reset('strength')} />
    </section>

    <section className="photo-beauty-group" aria-labelledby={`${id}-faces`} data-test="beauty-faces-group">
      <h3 id={`${id}-faces`} className="overline">{labels.Faces}</h3>
      <div className="photo-beauty-row">
        <button type="button" className="btn" aria-pressed={meshing} disabled={!tool.available}
          onClick={() => tool.pick(meshing ? null : 'faces')} data-test="beauty-show-mesh">
          <Scan size={14} aria-hidden="true" />{labels['Show mesh']}</button>
        <button type="button" className="btn" disabled={detecting !== null || running('analyze')}
          onClick={() => { void ask({ kind: 'analyze', force: true }).then((job) => { if (job !== null) setDetecting(job); }); }}
          data-test="beauty-detect"><RefreshCw size={14} aria-hidden="true" />
          {analysed ? labels['Detect faces again'] : labels['Detect faces']}</button>
      </div>
      {analysis !== null && !analysed && <p className="caption photo-beauty-note" data-test="beauty-not-analysed">
        {said['The faces of this photo are not detected yet.']}</p>}
      {analysed && faces.length === 0 && <p className="caption photo-beauty-note" data-test="beauty-no-faces">
        {said['No faces are found in this photo.']}</p>}
      {faces.length > 0 && <FacesList faces={faces} source={source} beauty={beauty?.content} reshape={reshape?.content}
        beautyOpen={beautyOpen} reshapeOpen={reshapeOpen} chosen={chosen} onChoose={setChosen}
        onOff={(face, off) => send(faceOffOps(on, version, face, off))}
        onOwn={(face, own) => send(faceOwnOps(on, version, face, own))}
        onGlasses={(face, glasses) => send(faceGlassesOps(on, version, face, glasses))} />}
    </section>

    <section className="photo-beauty-group" aria-labelledby={`${id}-items`} data-test="beauty-items">
      <h3 id={`${id}-items`} className="overline">{labels['Beauty items']}</h3>
      {faceless && <div className="caption photo-beauty-note">
        {analysed ? said['No faces are found in this photo.'] : said['The faces of this photo are not detected yet.']}
        <button type="button" className="btn" disabled={detecting !== null || running('analyze')}
          onClick={() => { void ask({ kind: 'analyze', force: true }).then(job => { if (job !== null) setDetecting(job); }); }}>
          {analysed ? labels['Detect faces again'] : labels['Detect faces']}
        </button>
      </div>}
      {beautyLocked && <p className="caption photo-beauty-note" data-test="beauty-locked">{said['The beauty layer is locked.']}</p>}
      {ownFace !== null && <p className="caption photo-beauty-note" data-test="beauty-own">
        {`${labels.Face} ${faceNumber(ownFace, chosenAt)} · ${labels['On its own']}`}</p>}
      {BEAUTY_ROWS.map(itemSlider)}
      <div className="photo-beauty-row">
        <label className="photo-beauty-select"><span>{labels.Blemishes}</span>
          <select value={beauty?.content.blemishes ?? 'off'} disabled={beautyLocked} aria-label={labels.Blemishes}
            onChange={event => send(blemishesOps(on, version, event.target.value as Blemishes, labels.Beauty))} data-test="beauty-blemishes">
            {BLEMISHES.map(value => <option key={value} value={value}>{labels[BLEMISH_NAMES[value]]}</option>)}
          </select></label>
        <label className="photo-beauty-check"><input type="checkbox" checked={beauty?.content.moles === true} disabled={beautyLocked}
          onChange={event => send(molesOps(on, version, event.target.checked, labels.Beauty))} data-test="beauty-moles" />{labels.Moles}</label>
      </div>
      <div className="photo-beauty-row">
        <button type="button" className="btn" disabled={beautyLocked || running('blemishes')}
          onClick={() => { void ask({ kind: 'blemishes' }, labels.Beauty); }} data-test="beauty-find-blemishes">
          <WandSparkles size={14} aria-hidden="true" />{labels['Find blemishes']}</button>
        {spots > 0 && <span className="caption mono" data-test="beauty-spots">{/[\u3005\u3040-\u30ff\u4e00-\u9fff]/.test(labels['Spots healed']) ? `${labels['Spots healed']}：${spots}` : `${labels['Spots healed']} ${spots}`}</span>}
        <button type="button" className="btn" aria-pressed={erasing(beauty?.layer.id)} title={eraseTitle}
          disabled={!beautyOpen || onLayer === undefined || !tool.available} onClick={() => erase(beauty?.layer.id)} data-test="beauty-erase">
          <Eraser size={14} aria-hidden="true" />{labels['Erase beauty']}</button>
      </div>
    </section>

    <section className="photo-beauty-group" aria-labelledby={`${id}-deform`} data-test="beauty-deformation">
      <h3 id={`${id}-deform`} className="overline">{labels.Reshaping}</h3>
      {reshapeLocked && <p className="caption photo-beauty-note" data-test="reshape-locked">{said['The reshape layer is locked.']}</p>}
      {RESHAPE_ROWS.map(itemSlider)}
      <div className="photo-beauty-row">
        <label className="photo-beauty-select"><span>{labels['Background protection']}</span>
          <select value={String(reshape?.content.protect ?? 2)} disabled={!reshapeOpen} aria-label={labels['Background protection']}
            onChange={event => send(protectOps(on, version, event.target.value === '1' ? 1 : 2))} data-test="beauty-protect">
            <option value="1">{labels['Level 1']}</option>
            <option value="2">{labels['Level 2']}</option>
          </select></label>
        <label className="photo-beauty-check"><input type="checkbox" checked={reshape?.content.all_faces === true} disabled={!reshapeOpen}
          onChange={event => send(allFacesOps(on, version, event.target.checked))} data-test="beauty-all-faces" />
          {labels['Reshape every face']}</label>
      </div>
      {legsPending && person?.band && <button type="button" className="btn" disabled={!reshapeOpen}
        onClick={() => send(personOps(on, version, person.id, people))}>{labels['Apply detected legs']}</button>}
      {people.length > 0 && <div className="photo-beauty-row">
        <label className="photo-beauty-select"><span>{labels.Person}</span>
          <select value={person?.id ?? ''} disabled={!reshapeOpen} aria-label={labels.Person}
            onChange={event => send(personOps(on, version, event.target.value, people))} data-test="beauty-person">
            {people.map((each, at) => <option key={each.id} value={each.id}>{`${labels.Person} ${at + 1}`}</option>)}
          </select></label>
      </div>}
      <div className="photo-beauty-row">
        <button type="button" className="btn" aria-pressed={erasing(reshape?.layer.id)} title={eraseTitle}
          disabled={!reshapeOpen || onLayer === undefined || !tool.available} onClick={() => erase(reshape?.layer.id)}
          data-test="beauty-erase-deformation"><Eraser size={14} aria-hidden="true" />{labels['Erase reshaping']}</button>
      </div>
      {erasingNow && <p className="caption photo-beauty-note" data-test="beauty-erasing">
        {said['Paint black on the photo to take this away there, and white to bring it back.']}</p>}
    </section>

    <button type="button" className="btn photo-beauty-reset" disabled={!resettable} onClick={() => setResetting(true)} data-test="beauty-reset">
      <RotateCcw size={14} aria-hidden="true" /><span>{labels.Reset}</span></button>
    {resetting && <Sheet title={labels['Reset beauty']} onClose={() => setResetting(false)} foot={<>
      <button type="button" className="btn" onClick={() => setResetting(false)} data-first>{words.label.cancel}</button>
      <button type="button" className="btn btn-bad" onClick={() => { setResetting(false); send(resetOps(on, version)); }}
        data-test="beauty-reset-confirm">{labels.Reset}</button>
    </>}>
      <p data-test="beauty-reset-words">{said['Takes the beauty and reshape layers away from this version.']}</p>
    </Sheet>}
  </div>;
}

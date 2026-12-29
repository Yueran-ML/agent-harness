import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Check, FlipHorizontal2, FlipVertical2, Keyboard, RectangleHorizontal, RotateCcw, RotateCcwSquare, RotateCwSquare, Ruler, TriangleAlert,
} from 'lucide-react';
import { useWords } from '../../app/locale';
import { modifier } from '../../app/system';
import type { EngineBridge } from '../../bridge';
import {
  callEngine, frameCanvas, MOST_PHOTO_ANGLE, viewPointerOf, wholeFrame, type Media, type Op, type Photo, type PhotoFrame, type PhotoRect,
  type ViewerPhoto, type ViewPointer,
} from '../engine';
import { setPhotoFrame } from '../photos';
import { useAudioGesture } from '../timeline/useAudioGesture';
import {
  ASPECTS, boxOf, clampAngle, cropOf, cropOverlay, cursorOf, fittedBox, flippedFrame, GRIP_PX, gripOf, inscribedBox, levelledAngle,
  movedBox, pictureOf, ratioOf, resizedBox, shownScale, swappedFor, turnedFrame, type Aspect, type Handle, type Point, type Size,
} from './crop';
import { turnsMoveBitmaps } from './lens';
import { uprightSize } from './library';

/** A drag on the picture while the crop tool is on: of the box, by a handle or whole, or of a line along a horizon. */
type Drag =
  | { kind: 'box'; grip: Handle | 'inside'; from: Point; box: PhotoRect; frame: PhotoFrame; ratio: number | null; began: boolean; cancelled: boolean }
  | { kind: 'line'; from: Point; to: Point; cancelled: boolean };

/** What the crop tool gives the page: what its panel shows and does, and the box as it is shown. */
export interface CropTool {
  /** The frame of the current version as it is now, and the canvas that its crop is a rectangle of (none where it is not known). */
  frame: PhotoFrame | null;
  canvas: Size | null;
  box: PhotoRect | null;
  aspect: Aspect; custom: [number, number]; swapped: boolean; straightening: boolean;
  /** The angle shown by the slider: the one being dragged, else the frame's. */
  angle: number;
  setAspect: (aspect: Aspect) => void;
  setCustom: (custom: [number, number]) => void;
  swap: () => void;
  setStraightening: (on: boolean) => void;
  slide: (angle: number) => void;
  slideEnd: () => void;
  turn: (by: 1 | -1) => void;
  flip: (axis: 'horizontal' | 'vertical') => void;
  reset: () => void;
  /** Leave the tool keeping what was done, or giving the photo back the frame that it had as the tool was opened on it. */
  apply: () => void;
  cancel: () => void;
  /**
   * Whether its turns and flips move the picture under the painted layers, masks or selection of the current version, which stay
   * where they are (spec §14.4.3): it holds some, and its lens Transform, made in the orientation shown, is not at rest.
   */
  moves: boolean;
}

const sameFrame = (a: PhotoFrame, b: PhotoFrame) => JSON.stringify(a) === JSON.stringify(b);

/**
 * The crop tool of the Photo page (R), as Lightroom's Crop Overlay: while it is on, the engine shows the current photo uncropped
 * (`viewer.photo` `uncropped`), and the page has it draw the crop box over it with the picture outside shaded, its handles, the
 * thirds while it is dragged, and a line drawn along a horizon (`view.overlay`); the view takes the pointer (`view.pointer`) and
 * says what it does on the picture, which the page hit-tests itself, as the motion path of the Edit page does.
 *
 * - A corner or a side dragged crops, held to the aspect chosen (or, with Shift, to the box's own); the box dragged inside moves
 *   it. Each drag is one gesture (`useAudioGesture`): each move sets the whole frame with `set_photo_frame`, and the whole is one
 *   step to undo; Esc during it takes it back.
 * - Straighten (or Ctrl held as the button is pressed) draws a line: let go, the photo is turned so that the line is level, or
 *   upright where it was nearer upright, and the crop made smaller about its middle so that it takes no empty corner. The angle
 *   slider does the same, as one gesture while it is dragged.
 * - An aspect crops to the largest box of its ratio that the straightened picture covers; swapping its orientation turns it.
 * - The turn and flip buttons turn and flip the photo as it is seen, its crop with it; Reset gives it the whole picture.
 * - Enter leaves the tool keeping what was done; Esc gives the photo back the frame that it had as the tool was opened on it.
 */
export function useCropTool({ bridge, session, revision, native, on, photo, picture, answer, onEdit, onFailure, onDone }: {
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>; session: number; revision: number;
  /** Whether the shell lays the engine's view over the viewer: in a browser no box is drawn. */
  native: boolean;
  on: boolean;
  photo: Photo | null;
  /** The still that the current version of the photo shows, whose facts give its canvas until the engine says it. */
  picture: Media | undefined;
  /** What the engine said it shows, where it shows the photo uncropped. */
  answer: ViewerPhoto | null;
  onEdit: (ops: Op[]) => void;
  onFailure: (failure: unknown) => void;
  /** The tool is left. */
  onDone: () => void;
}): CropTool {
  const frame = photo === null ? null : photo.versions[photo.version]?.frame ?? null;
  const upright = uprightSize(picture);
  const local = frame === null || upright === null ? null : frameCanvas(frame, upright.width, upright.height);
  const told = answer !== null && answer.uncropped === true && photo !== null && answer.photo === photo.id
    && answer.width !== undefined && answer.height !== undefined ? { width: answer.width, height: answer.height } : null;
  // The engine's canvas, where it lies the way round that the frame has now (a turn asks it again); else the one of the facts.
  const canvas = told !== null && (local === null || (told.width >= told.height) === (local.width >= local.height)) ? told : local;
  const scale = told !== null && canvas === told && answer?.scale !== undefined ? answer.scale : canvas === null ? 1 : shownScale(canvas);
  const picturePx = canvas === null ? null : pictureOf(canvas, scale);
  const showing = native && on && photo !== null && canvas !== null;

  const [aspect, setAspectState] = useState<Aspect>('free');
  const [custom, setCustomState] = useState<[number, number]>([5, 7]);
  const [swapped, setSwapped] = useState(false);
  const [straightening, setStraightening] = useState(false);
  const [drag, setDrag] = useState<Drag | null>(null);
  // The box being dragged, as the moves have made it.
  const [live, setLiveState] = useState<PhotoRect | null>(null);
  const liveBox = useRef<PhotoRect | null>(null);
  const setLive = (next: PhotoRect | null) => { liveBox.current = next; setLiveState(next); };
  // A box let go and sent, shown until the copy of the project has the frame that it makes.
  const [held, setHeld] = useState<{ box: PhotoRect; before: string } | null>(null);
  // The angle being dragged, and the box and frame as they were when it began.
  const [sliding, setSlidingState] = useState<{ angle: number; box: PhotoRect; frame: PhotoFrame } | null>(null);
  const slid = useRef<{ angle: number; box: PhotoRect; frame: PhotoFrame } | null>(null);
  const setSliding = (next: { angle: number; box: PhotoRect; frame: PhotoFrame } | null) => { slid.current = next; setSlidingState(next); };
  const frameKey = frame === null ? '' : JSON.stringify(frame);

  const gesture = useAudioGesture({
    bridge, session, revision, identity: `${photo?.id ?? ''}/crop/${photo?.version ?? 0}`, locked: photo === null, onFailure: (error) => {
      drags.current = null;
      setDrag(null);
      setHeld(null);
      setLive(null);
      setSliding(null);
      onFailure(error);
    },
  });
  const drags = useRef<Drag | null>(null);
  useEffect(() => {
    if (!gesture.busy() && (drags.current?.kind === 'box' && drags.current.began || slid.current !== null)) {
      drags.current = null;
      setDrag(null);
      setLive(null);
      setSliding(null);
      setHeld(null);
    }
  });
  const heard = useRef({ instance: -1, event: -1 });
  const cursor = useRef<string | null>(null);
  // The frame that the photo had as the tool was opened on it: what Esc gives back.
  const entry = useRef<{ photo: string; version: number; frame: PhotoFrame } | null>(null);
  useEffect(() => {
    if (!on || photo === null || frame === null) { entry.current = null; return; }
    if (entry.current?.photo !== photo.id || entry.current.version !== photo.version) entry.current = { photo: photo.id, version: photo.version, frame };
  }, [on, photo?.id, photo?.version, frameKey]);
  // Another photo or the tool left: nothing is dragged.
  useEffect(() => {
    const was = drags.current;
    drags.current = null;
    if (was?.kind === 'box' && was.began && !was.cancelled) gesture.end();
    setDrag(null);
    setLive(null);
    setHeld(null);
    setSliding(null);
  }, [session, photo?.id, photo?.version, on]);
  useEffect(() => { if (held !== null && held.before !== frameKey) setHeld(null); }, [frameKey]);

  const box = canvas === null || frame === null ? null
    : live ?? (held !== null && held.before === frameKey ? held.box : sliding !== null ? fittedBox(sliding.box, canvas, sliding.angle) : boxOf(frame, canvas));
  const active = drag?.kind === 'box' && drag.grip !== 'inside' ? drag.grip : null;
  const line = drag?.kind === 'line' ? [drag.from, drag.to] as [Point, Point] : null;
  const drawn = useMemo(() => (showing && box !== null && picturePx !== null
    ? cropOverlay(box, picturePx, scale, { active, thirds: drag?.kind === 'box' || sliding !== null, line })
    : null), [showing, box?.x, box?.y, box?.width, box?.height, picturePx?.[0], picturePx?.[1], scale, active, drag?.kind, sliding !== null,
    line?.[0][0], line?.[0][1], line?.[1][0], line?.[1][1]]);

  // What the engine draws, told whenever it changes; and nothing, once the tool is left.
  useEffect(() => {
    if (drawn !== null) void callEngine(bridge, 'view.overlay', { monitor: 'timeline', overlay: drawn }, { expectedSession: session }).catch(() => {});
  }, [bridge, session, drawn]);
  useEffect(() => {
    if (!showing) return undefined;
    return () => { void callEngine(bridge, 'view.overlay', { monitor: 'timeline', overlay: null }, { expectedSession: session }).catch(() => {}); };
  }, [bridge, session, showing]);
  // While the tool is on the view takes the pointer; a view attached later is asked again.
  const point = useCallback((shape: string) => {
    cursor.current = shape;
    void callEngine(bridge, 'view.pointer', { monitor: 'timeline', on: true, cursor: shape }, { expectedSession: session }).catch(() => {});
  }, [bridge, session]);
  useEffect(() => {
    if (!showing) return undefined;
    point(straightening ? 'crosshair' : 'arrow');
    const unheard = bridge.onEvent((event) => {
      if (event.kind === 'attached' && event.session === session && event.monitor === 'timeline') point(cursor.current ?? 'arrow');
    });
    return () => {
      unheard();
      cursor.current = null;
      void callEngine(bridge, 'view.pointer', { monitor: 'timeline', on: false }, { expectedSession: session }).catch(() => {});
    };
  }, [bridge, session, showing, point]);
  useEffect(() => { if (showing) point(straightening ? 'crosshair' : 'arrow'); }, [straightening]);

  // What the handlers read: they are made once, and this render's are these.
  const now = useRef({ session, showing, photo, frame, canvas, scale, box, straightening, aspect, custom, swapped, gesture, onEdit, onDone });
  now.current = { session, showing, photo, frame, canvas, scale, box, straightening, aspect, custom, swapped, gesture, onEdit, onDone };

  const send = (from: Photo, next: PhotoFrame) => now.current.onEdit([setPhotoFrame(from.id, next)]);

  const release = useCallback(() => {
    const was = drags.current;
    drags.current = null;
    setDrag(null);
    const at = now.current;
    if (was === null || was.cancelled || at.photo === null || at.frame === null || at.canvas === null) { setLive(null); return; }
    if (was.kind === 'box') {
      const last = liveBox.current;
      setLive(null);
      if (was.began) {
        at.gesture.end();
        if (last !== null) setHeld({ box: last, before: JSON.stringify(at.frame) });
      }
      return;
    }
    setLive(null);
    const angle = levelledAngle(was.from, was.to, at.frame.angle);
    if (angle === null || angle === at.frame.angle) return;
    send(at.photo, { ...at.frame, angle, crop: cropOf(fittedBox(boxOf(at.frame, at.canvas), at.canvas, angle), at.canvas) });
  }, []);

  useEffect(() => bridge.onEvent((event) => {
    const pointer = viewPointerOf(event);
    const at = now.current;
    if (!pointer || event.session !== at.session || pointer.monitor !== 'timeline') return;
    const seen = heard.current;
    if (pointer.instance !== undefined) {
      if (pointer.instance < seen.instance) return;
      if (pointer.instance > seen.instance) { seen.instance = pointer.instance; seen.event = -1; release(); }
    }
    if (pointer.event !== undefined) {
      if (pointer.event <= seen.event) return;
      seen.event = pointer.event;
    }
    if (!at.showing || at.photo === null || at.frame === null || at.canvas === null || at.box === null) return;
    const place = canvasPoint(pointer, at.scale);
    const held = drags.current;
    if (pointer.kind === 'down') {
      if (held !== null || place === null || pointer.button !== 'left') return;
      if (at.straightening || pointer.ctrl) {
        const started: Drag = { kind: 'line', from: place, to: place, cancelled: false };
        drags.current = started;
        setDrag(started);
        return;
      }
      const grip = gripOf(at.box, place, reachOf(pointer, at.scale));
      if (grip === 'outside') return;
      const shape = ratioOf(at.aspect, at.canvas, at.custom, at.swapped);
      const started: Drag = {
        kind: 'box', grip, from: place, box: at.box, frame: at.frame, began: false, cancelled: false,
        ratio: pointer.shift ? at.box.width / at.box.height : shape,
      };
      drags.current = started;
      setDrag(started);
      return;
    }
    if (pointer.kind === 'move') {
      if (held === null) {
        // Hovering: the cursor says what a press would take.
        if (place === null) return;
        const shape = cursorOf(gripOf(at.box, place, reachOf(pointer, at.scale)), at.straightening || pointer.ctrl);
        if (shape !== cursor.current) point(shape);
        return;
      }
      if (held.cancelled || place === null) return;
      if (held.kind === 'line') {
        const moved: Drag = { ...held, to: place };
        drags.current = moved;
        setDrag(moved);
        return;
      }
      const next = held.grip === 'inside'
        ? movedBox(held.box, place[0] - held.from[0], place[1] - held.from[1], at.canvas)
        : resizedBox(held.box, held.grip, place, at.canvas, held.ratio);
      if (!held.began) {
        if (place[0] === held.from[0] && place[1] === held.from[1]) return;
        // What the gesture puts back where it is taken back: the frame as it was at the press.
        if (!at.gesture.start([setPhotoFrame(at.photo.id, held.frame)])) { drags.current = null; setDrag(null); return; }
        held.began = true;
      }
      setLive(next);
      at.gesture.preview([setPhotoFrame(at.photo.id, { ...held.frame, crop: cropOf(next, at.canvas) })]);
      return;
    }
    if ((pointer.kind === 'up' && pointer.button === 'left') || pointer.kind === 'cancel') release();
  }), [bridge, release, point]);

  const cancel = useCallback(() => {
    const at = now.current;
    const held = drags.current;
    if (held !== null && !held.cancelled) {
      // Esc during a drag takes the drag back alone.
      held.cancelled = true;
      if (held.kind === 'box' && held.began) at.gesture.cancel();
      setLive(null);
      setDrag(null);
      return;
    }
    const back = entry.current;
    if (at.photo !== null && at.frame !== null && back !== null && back.photo === at.photo.id && back.version === at.photo.version && !sameFrame(back.frame, at.frame)) {
      send(at.photo, back.frame);
    }
    at.onDone();
  }, []);
  const apply = useCallback(() => {
    const held = drags.current;
    if (held !== null) release();
    now.current.onDone();
  }, [release]);

  useEffect(() => {
    if (!on) return undefined;
    const key = (event: KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return;
      if (event.defaultPrevented || (event.key !== 'Escape' && event.key !== 'Enter')) return;
      const target = event.target;
      // A field being written in takes its own Enter and Esc.
      if (target instanceof HTMLElement && (target.matches('textarea, select, input:not([type="range"]):not([type="checkbox"])') || target.isContentEditable)) return;
      if (event.key === 'Enter' && target instanceof HTMLButtonElement) return;
      event.preventDefault();
      event.stopPropagation();
      if (event.key === 'Escape') cancel();
      else apply();
    };
    window.addEventListener('keydown', key, true);
    return () => window.removeEventListener('keydown', key, true);
  }, [on, cancel, apply]);

  const change = (make: (from: PhotoFrame, shape: Size) => PhotoFrame | null) => {
    if (photo === null || frame === null || canvas === null) return;
    const next = make(frame, canvas);
    if (next !== null && !sameFrame(next, frame)) send(photo, next);
  };
  const cropTo = (choice: Aspect, pair: [number, number], turned: boolean) => change((from, shape) => {
    const r = ratioOf(choice, shape, pair, turned);
    return r === null ? null : { ...from, crop: cropOf(inscribedBox(shape, from.angle, r), shape) };
  });
  return {
    frame, canvas, box, aspect, custom, swapped, straightening,
    angle: sliding?.angle ?? frame?.angle ?? 0,
    setAspect: (choice) => {
      setAspectState(choice);
      const turned = canvas !== null && box !== null ? swappedFor(choice, canvas, custom, box) : false;
      setSwapped(turned);
      cropTo(choice, custom, turned);
    },
    setCustom: (pair) => {
      if (custom[0] === pair[0] && custom[1] === pair[1]) return;
      setCustomState(pair);
      if (aspect === 'custom') cropTo('custom', pair, swapped);
    },
    swap: () => {
      setSwapped(!swapped);
      cropTo(aspect, custom, !swapped);
    },
    setStraightening,
    slide: (value) => {
      if (photo === null || frame === null || canvas === null || box === null) return;
      const angle = clampAngle(Math.max(-MOST_PHOTO_ANGLE, Math.min(MOST_PHOTO_ANGLE, value)));
      let from = slid.current;
      if (from === null) {
        if (!gesture.start([setPhotoFrame(photo.id, frame)])) return;
        from = { angle, box, frame };
      }
      setSliding({ ...from, angle });
      gesture.preview([setPhotoFrame(photo.id, { ...from.frame, angle, crop: cropOf(fittedBox(from.box, canvas, angle), canvas) })]);
    },
    slideEnd: () => {
      const was = slid.current;
      if (was === null) return;
      gesture.end();
      if (canvas !== null) setHeld({ box: fittedBox(was.box, canvas, was.angle), before: frameKey });
      setSliding(null);
    },
    turn: by => change((from, shape) => turnedFrame(from, shape, by)),
    flip: axis => change((from, shape) => flippedFrame(from, shape, axis)),
    reset: () => change(() => wholeFrame()),
    apply, cancel,
    moves: photo !== null && turnsMoveBitmaps(photo.versions[photo.version]),
  };
}

/** Where the pointer is on the canvas, from where it is on the picture that the view shows. */
function canvasPoint(pointer: ViewPointer, scale: number): Point | null {
  if (pointer.x === null || pointer.y === null || !(scale > 0)) return null;
  return [pointer.x / scale, pointer.y / scale];
}

/** How near a handle the pointer may be to take it, in pixels of the canvas: `GRIP_PX` of the screen, as the picture is shown. */
function reachOf(pointer: ViewPointer, scale: number): number {
  const map = pointer.presentation?.map;
  const onPicture = map && map.dest[2] > 0 ? (GRIP_PX * (globalThis.devicePixelRatio || 1) * map.picture[0]) / map.dest[2] : GRIP_PX;
  return onPicture / (scale > 0 ? scale : 1);
}

/** The panel of the crop tool, over the viewer while it is on: the aspect, the angle, the turns and flips, Reset and Done. */
export function CropPanel({ tool }: { tool: CropTool }) {
  const words = useWords();
  const labels = words.label.studio.photoPage.crop;
  const said = words.hint.studio.photoPage;
  // Where a turn or a flip moves the picture under painted layers, masks or the selection, which stay where they are.
  const moved = words.hint.studio.lens['Painted layers, masks and the selection stay where they are while the picture under them moves.'];
  const [width, setWidth] = useState(String(tool.custom[0]));
  const [height, setHeight] = useState(String(tool.custom[1]));
  useEffect(() => { setWidth(String(tool.custom[0])); setHeight(String(tool.custom[1])); }, [tool.custom[0], tool.custom[1]]);
  const commitCustom = () => {
    const pair: [number, number] = [Number(width), Number(height)];
    if (pair.every(each => Number.isFinite(each) && each > 0)) tool.setCustom(pair);
    else { setWidth(String(tool.custom[0])); setHeight(String(tool.custom[1])); }
  };
  const named = (aspect: Aspect) => (aspect === 'free' ? labels.free : aspect === 'original' ? labels.original : aspect === 'custom' ? labels.custom
    : aspect.replace(':', ' : '));
  const disabled = tool.frame === null || tool.canvas === null;
  return <div className="photo-crop" role="group" aria-label={labels.tool} data-test="crop-panel">
    <label className="photo-crop-field">
      <span>{labels.aspect}</span>
      <select className="field" value={tool.aspect} disabled={disabled} onChange={event => tool.setAspect(event.target.value as Aspect)}
        data-test="crop-aspect">
        {ASPECTS.map(aspect => <option key={aspect} value={aspect}>{named(aspect)}</option>)}
      </select>
    </label>
    {tool.aspect === 'custom' && <span className="photo-crop-ratio">
      <input type="number" className="field" min={0} step="any" aria-label={labels.ratioWidth} value={width} disabled={disabled}
        onChange={event => setWidth(event.target.value)} onBlur={commitCustom}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === 'Enter') commitCustom();
        }} data-test="crop-ratio-width" />
      <span aria-hidden="true">:</span>
      <input type="number" className="field" min={0} step="any" aria-label={labels.ratioHeight} value={height} disabled={disabled}
        onChange={event => setHeight(event.target.value)} onBlur={commitCustom}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === 'Enter') commitCustom();
        }} data-test="crop-ratio-height" />
    </span>}
    <button type="button" className="icon-btn" aria-label={labels.swap} title={labels.swap} aria-pressed={tool.swapped}
      disabled={disabled || tool.aspect === 'free'} onClick={tool.swap} data-test="crop-swap">
      <RectangleHorizontal size={14} aria-hidden="true" style={tool.swapped ? { transform: 'rotate(90deg)' } : undefined} />
    </button>
    <button type="button" className="photo-tool" aria-pressed={tool.straightening} title={`${labels.straighten} (${modifier()})`} disabled={disabled}
      onClick={() => tool.setStraightening(!tool.straightening)} data-test="crop-straighten">
      <Ruler size={14} aria-hidden="true" /><span>{labels.straighten}</span>
    </button>
    <label className="photo-crop-field photo-crop-angle">
      <span>{labels.angle}</span>
      <input type="range" min={-MOST_PHOTO_ANGLE} max={MOST_PHOTO_ANGLE} step={0.1} value={tool.angle} disabled={disabled}
        onChange={event => tool.slide(Number(event.target.value))} onPointerUp={tool.slideEnd} onKeyUp={tool.slideEnd} onBlur={tool.slideEnd}
        data-test="crop-angle" />
      <output className="caption" data-test="crop-angle-value">{`${tool.angle.toFixed(1)}°`}</output>
    </label>
    <button type="button" className="icon-btn" aria-label={labels.turnLeft} title={labels.turnLeft} disabled={disabled}
      onClick={() => tool.turn(-1)} data-test="crop-turn-left"><RotateCcwSquare size={14} aria-hidden="true" /></button>
    <button type="button" className="icon-btn" aria-label={labels.turnRight} title={labels.turnRight} disabled={disabled}
      onClick={() => tool.turn(1)} data-test="crop-turn-right"><RotateCwSquare size={14} aria-hidden="true" /></button>
    <button type="button" className="icon-btn" aria-label={labels.flipHorizontal} title={labels.flipHorizontal} disabled={disabled}
      onClick={() => tool.flip('horizontal')} data-test="crop-flip-horizontal"><FlipHorizontal2 size={14} aria-hidden="true" /></button>
    <button type="button" className="icon-btn" aria-label={labels.flipVertical} title={labels.flipVertical} disabled={disabled}
      onClick={() => tool.flip('vertical')} data-test="crop-flip-vertical"><FlipVertical2 size={14} aria-hidden="true" /></button>
    {tool.moves && <span className="photo-keys" title={moved} data-test="crop-moved-hint">
      <TriangleAlert size={14} aria-hidden="true" /><span className="sr-only">{moved}</span>
    </span>}
    <button type="button" className="icon-btn" aria-label={labels.reset} title={labels.reset} disabled={disabled} onClick={() => { if (window.confirm(words.label.studio.confirmPhotoReset.replace('{name}', labels.reset).replace('{n}', '1'))) tool.reset(); }}
      data-test="crop-reset"><RotateCcw size={14} aria-hidden="true" /></button>
    <span className="photo-gap" />
    <span className="photo-keys" title={said.crop(modifier())} aria-hidden="true"><Keyboard size={14} /></span>
    <p className="sr-only">{said.crop(modifier())}</p>
    <button type="button" className="btn btn-quiet" onClick={tool.cancel} data-test="crop-cancel">{words.label.cancel}</button>
    <button type="button" className="btn btn-main" onClick={tool.apply} data-test="crop-done"><Check size={13} aria-hidden="true" />{labels.done}</button>
  </div>;
}

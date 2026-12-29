import { contextClick } from '../clicks';
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import { RotateCcw } from 'lucide-react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import type { LensText } from '../../messages/lens';
import { callEngine, type Photo, type PhotoLensFact, type PhotoLensInfo, type PhotoUpright } from '../engine';
import type { PhotoJobSpec } from '../photoEngine';
import { setPhotoLens } from '../photos';
import type { Change } from '../timeline/commands';
import { useAudioGesture } from '../timeline/useAudioGesture';
import {
  factText, holdsBitmaps, isLensInfo, keptShown, keyedShown, LENS_FACTS, LENS_GROUPS, LENS_SLIDERS, lensOf, lensStatus, profileChoices,
  profileKey, profileName, profileOfKey, readShown, shownOf, shownText, UPRIGHT_MODES, withConstrain, withoutUpright, withShown,
  type LensGroup, type LensSetting, type LensStatus,
} from './lens';

/** How much finer a drag or an arrow key goes with Shift held, as the sliders of the Basic panel go. */
const FINE = 0.1;

const GROUP_WORDS: Readonly<Record<LensGroup, LensText>> = { profile: 'Profile corrections', manual: 'Manual', transform: 'Transform' };
const SLIDER_WORDS: Readonly<Record<LensSetting, LensText>> = {
  distortion: 'Distortion', tca: 'Chromatic aberration', vignetting: 'Vignetting', manual_distortion: 'Distortion',
  manual_vignetting: 'Vignetting', vertical: 'Vertical', horizontal: 'Horizontal', rotate: 'Rotate', aspect: 'Aspect', scale: 'Scale',
};
const FACT_WORDS: Readonly<Record<PhotoLensFact, LensText>> = {
  camera: 'Camera', lens: 'Lens', focal_length: 'Focal length', aperture: 'Aperture', distance: 'Focus distance',
};
const STATUS_WORDS: Readonly<Record<Exclude<LensStatus['kind'], 'found' | 'none'>, LensText>> = {
  embedded: 'The corrections that the DNG file holds are used.',
  'no-database': 'No lens profile database is installed, so no profile can be found.',
  'not-found': 'No profile was found for this lens.',
  failed: 'What the file says of the lens could not be read.',
};
const UPRIGHT_WORDS: Readonly<Record<PhotoUpright, LensText>> = { auto: 'Auto', level: 'Level', vertical: 'Vertical', full: 'Full' };
/** What the section says where a change of it moves the picture under painted layers, masks or the selection (spec §14.4.3). */
const MOVED: LensText = 'Painted layers, masks and the selection stay where they are while the picture under them moves.';

/** The words of the section in the language in use: its labels and its sentences, as one. */
function useLensText() {
  const words = useWords();
  const labels = words.label.studio.lens;
  const sentences = words.hint.studio.lens;
  return useMemo(() => {
    const all: Record<LensText, string> = { ...labels, ...sentences };
    return (key: LensText) => all[key];
  }, [labels, sentences]);
}

/**
 * What `photo.lens` tells of a photo whose still is `media`, asked again where either changes: null while it is not known (or where
 * the engine answers with something else), `'failed'` where it could not be asked.
 */
function useLensInfo(bridge: Pick<EngineBridge, 'call'>, session: number, photo: string | null, media: string | null): PhotoLensInfo | 'failed' | null {
  const [told, setTold] = useState<{ key: string; info: PhotoLensInfo | 'failed' | null } | null>(null);
  const key = photo === null ? null : `${photo}/${media ?? ''}`;
  useEffect(() => {
    if (photo === null || key === null) return undefined;
    let over = false;
    callEngine(bridge, 'photo.lens', { photo }, { expectedSession: session }).then((answer) => {
      if (!over) setTold({ key, info: isLensInfo(answer) ? answer : null });
    }, () => { if (!over) setTold({ key, info: 'failed' }); });
    return () => { over = true; };
  }, [bridge, session, photo, key]);
  return told !== null && told.key === key ? told.info : null;
}

/**
 * A slider of the Lens section, as a slider of the Basic panel is (`PhotoTab`): its name, a field with its value, and a track. The
 * track is dragged (finer with Shift held) or clicked where the value is to go; the arrow keys step it (a tenth with Shift), Page Up
 * and Page Down ten steps, Home and End to its ends; a double click on the name or the track puts it back to where it starts, and
 * the field takes a value typed (Enter sets it, Escape puts it back). A drag, or a run of keys, is one step to undo.
 */
function LensSliderView({ name, label, value, onStart, onPreview, onEnd, onCancel, onCommit }: {
  name: LensSetting; label: string; value: number;
  onStart: () => boolean; onPreview: (value: number) => void; onEnd: () => void; onCancel: () => void; onCommit: (value: number) => void;
}) {
  const words = useWords();
  const id = useId();
  const { low, high, neutral } = LENS_SLIDERS[name];
  const track = useRef<HTMLDivElement>(null);
  const drag = useRef<{ pointer: number; x: number; value: number } | null>(null);
  const keys = useRef<{ value: number } | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const shown = draft ?? shownText(name, value);
  const share = (each: number) => (Math.min(high, Math.max(low, each)) - low) / (high - low);
  const fromX = (x: number) => {
    const box = track.current?.getBoundingClientRect();
    return box === undefined || box.width <= 0 ? value : keptShown(name, low + ((x - box.left) / box.width) * (high - low));
  };
  const perPixel = () => (high - low) / Math.max(1, track.current?.getBoundingClientRect().width || 200);
  const down = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || contextClick(event) || drag.current !== null) return;
    event.preventDefault();
    event.currentTarget.focus();
    if (!onStart()) return;
    // A click on the track away from the thumb puts the value there; a drag goes on from it.
    const onThumb = event.target instanceof Element && event.target.closest('.photo-slider-thumb') !== null;
    const start = onThumb ? value : fromX(event.clientX);
    drag.current = { pointer: event.pointerId, x: event.clientX, value: start };
    event.currentTarget.setPointerCapture?.(event.pointerId);
    if (start !== value) onPreview(start);
  };
  const move = (event: PointerEvent<HTMLDivElement>) => {
    const now = drag.current;
    if (now === null || now.pointer !== event.pointerId) return;
    const next = keptShown(name, now.value + (event.clientX - now.x) * perPixel() * (event.shiftKey ? FINE : 1));
    drag.current = { ...now, x: event.clientX, value: next };
    if (next !== value) onPreview(next);
  };
  const up = (event: PointerEvent<HTMLDivElement>) => {
    const now = drag.current;
    if (now === null || now.pointer !== event.pointerId) return;
    drag.current = null;
    if (event.currentTarget.hasPointerCapture?.(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    onEnd();
  };
  // The pointer taken away otherwise (another window, a touch that stopped) ends the drag where it is.
  const lost = () => {
    if (drag.current === null) return;
    drag.current = null;
    onEnd();
  };
  const cancel = () => {
    if (drag.current === null && keys.current === null) return;
    drag.current = null;
    keys.current = null;
    onCancel();
  };
  const keyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === 'Escape' && (drag.current !== null || keys.current !== null)) {
      event.preventDefault();
      event.stopPropagation();
      cancel();
      return;
    }
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    const next = keyedShown(name, keys.current?.value ?? value, event.key, event.shiftKey);
    if (next === null) return;
    // The key is the slider's: the arrows and Home and End do not go along the videostrip meanwhile.
    event.preventDefault();
    if (keys.current === null) {
      if (drag.current !== null || !onStart()) return;
      keys.current = { value };
    }
    keys.current.value = next;
    onPreview(next);
  };
  const keyUp = () => {
    if (keys.current === null) return;
    keys.current = null;
    onEnd();
  };
  const send = () => {
    if (draft === null) return;
    const read = readShown(name, draft);
    setDraft(null);
    if (read !== null && read !== value) onCommit(read);
  };
  const back = () => { if (value !== neutral) onCommit(neutral); };
  const from = share(neutral);
  const to = share(value);
  return <div className="photo-slider" data-slider={name} data-changed={value !== neutral || undefined} data-test={`lens-${name}`}>
    <label className="photo-slider-name" htmlFor={`${id}-value`} onDoubleClick={(event) => { event.preventDefault(); back(); }}>
      <span>{label}</span>
    </label>
    <input id={`${id}-value`} className="photo-slider-value mono" type="text" inputMode="decimal" autoComplete="off" spellCheck={false}
      aria-label={`${label} ${words.label.studio.photoPage.basic.value}`} value={shown}
      onFocus={event => event.currentTarget.select()} onChange={event => setDraft(event.target.value)} onBlur={send}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (event.key === 'Enter' && !event.nativeEvent.isComposing) { event.preventDefault(); event.currentTarget.blur(); }
        else if (event.key === 'Escape' && draft !== null) { event.preventDefault(); event.stopPropagation(); setDraft(null); }
      }} data-test={`lens-value-${name}`} />
    <div ref={track} className="photo-slider-track" role="slider" tabIndex={0} aria-label={label}
      aria-valuemin={low} aria-valuemax={high} aria-valuenow={value} aria-valuetext={shownText(name, value)}
      onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={cancel} onLostPointerCapture={lost}
      onKeyDown={keyDown} onKeyUp={keyUp} onBlur={keyUp}
      onDoubleClick={(event) => { event.preventDefault(); back(); }}
      data-test={`lens-slider-${name}`}>
      <span className="photo-slider-fill" style={{ left: `${Math.min(from, to) * 100}%`, width: `${Math.abs(to - from) * 100}%` }} />
      <span className="photo-slider-thumb" style={{ left: `${to * 100}%` }} />
    </div>
  </div>;
}

/**
 * The Lens section of the Photo tab of the Photo page (photo plan P10), as Lightroom's Lens Corrections and Transform panels: the
 * profile that corrects the lens (Automatic, None, or a lens of the Lensfun database) and what is said of it (the profile found, the
 * corrections of a DNG, that none was found, or that no database is installed); the amounts of its distortion, chromatic aberration
 * and vignetting (0 to 200); a distortion and a vignetting of one's own (−100 to 100); and the Transform (Vertical, Horizontal and
 * Aspect −100 to 100, Rotate −10 to 10 degrees, Scale 50 to 150). What the file says of the camera and the lens (`photo.lens`) is
 * shown small. The settings shown are those of the current version of the current photo, or those that a first change makes; a
 * change goes to every photo chosen, each with its own lens otherwise as it was, by `set_photo_lens` with the whole lens: a drag, or
 * a run of keys, is one gesture and one step to undo. Reset takes the lens corrections of the photos chosen away.
 *
 * Under the Transform's heading are Lightroom's Upright buttons: Auto, Level, Vertical and Full each ask the engine for the job
 * `upright` of each photo chosen, which finds the lines of its own picture and sets its Transform from them (the page's jobs show
 * it), the mode pressed being the one that set the Transform last; Off sets the Transform back to rest. Under its sliders is
 * Constrain crop, which enlarges the corrected picture until no edge of nothing shows. Where a version chosen holds painted layers,
 * masks or a selection, the section says that they stay where they are while the picture under them moves (spec §14.4.3).
 */
export function LensSection({ bridge, session, revision, photo, chosen, onProblem, jobs }: {
  jobs?: import('./jobs/useJobs').PhotoJobs;
  bridge: Pick<EngineBridge, 'call'>;
  session: number;
  revision: number;
  /** The current photo, whose settings and file are shown. */
  photo: Photo | null;
  /** The photos that a change goes to: those chosen, or the current one. */
  chosen: readonly Photo[];
  /** Say that a change was refused. */
  onProblem: (failure: unknown) => void;
}) {
  const text = useLensText();
  const id = useId();
  const version = photo === null ? undefined : photo.versions[photo.version];
  const lens = lensOf(version);
  const info = useLensInfo(bridge, session, photo?.id ?? null, photo === null ? null : version?.media ?? photo.media);
  const targets = useMemo(() => (chosen.length > 0 ? chosen : photo === null ? [] : [photo]), [chosen, photo]);
  // The values dragged or typed, shown until the copy is told of them.
  const [live, setLive] = useState<Partial<Record<LensSetting, number>>>({});
  const holding = useRef(false);
  useEffect(() => { if (!holding.current) setLive({}); }, [revision, photo?.id]);
  const gesture = useAudioGesture({
    bridge, session, revision, identity: `photo-lens/${targets.map(each => each.id).join(',')}`, locked: targets.length === 0,
    onFailure: (failure) => { setLive({}); onProblem(failure); },
  });
  useEffect(() => {
    if (holding.current && !gesture.active()) { holding.current = false; setLive({}); }
  });
  const lensOfPhoto = (each: Photo) => lensOf(each.versions[each.version]);
  const restore = (): Change[] => targets.map(each => setPhotoLens(each.id, each.versions[each.version]?.lens ?? null) as unknown as Change);
  const edits = (name: LensSetting, shown: number): Change[] =>
    targets.map(each => setPhotoLens(each.id, withShown(lensOfPhoto(each), name, shown)) as unknown as Change);
  const withLens = targets.filter(each => each.versions[each.version]?.lens !== undefined);
  const [starting, setStarting] = useState(false);
  const studio = useWords().label.studio;
  const cancelLabel = useWords().label.cancel;
  const targetIds = useMemo(() => new Set(targets.map(each => each.id)), [targets]);
  const aligning = jobs?.jobs.filter(job => job.photo && targetIds.has(job.photo) && job.kind === 'upright' && job.outcome === null) ?? [];
  const aligningNow = starting || !!aligning.length;
  if (photo === null) return null;
  const status = lensStatus(info, lens.profile);
  const choices = profileChoices(info === 'failed' ? null : info, lens.profile);
  const choose = (key: string) => {
    const profile = profileOfKey(key);
    gesture.commit(targets.map(each => setPhotoLens(each.id, { ...lensOfPhoto(each), profile }) as unknown as Change));
  };
  const reset = () => {
    if (!window.confirm(studio.confirmPhotoReset.replace('{name}', text('Reset lens corrections')).replace('{n}', String(withLens.length)))) return;
    setLive({});
    gesture.commit(withLens.map(each => setPhotoLens(each.id, null) as unknown as Change));
  };
  // Upright: a job of each photo chosen, which finds the lines of its own picture (the page's jobs show it); Off sets the Transform
  // back to rest at once, with no mode.
  const upright = (mode: PhotoUpright) => {
    const job: PhotoJobSpec = { kind: 'upright', mode };
    if (aligningNow) return;
    setStarting(true);
    void Promise.all(targets.map(each => jobs ? jobs.start(each.id, job)
      : callEngine(bridge, 'photo.job', { photo: each.id, job }, { expectedSession: session }).catch(onProblem)))
      .finally(() => setStarting(false));
  };
  const resting = targets.flatMap((each) => {
    const was = each.versions[each.version]?.lens;
    const next = was === undefined ? null : withoutUpright(was);
    return next === null ? [] : [setPhotoLens(each.id, next) as unknown as Change];
  });
  const off = () => {
    setLive({});
    gesture.commit(resting);
  };
  // Constrain Crop, sent where it is not as asked: a photo with no lens corrections gets those that a first change makes.
  const constrain = (on: boolean) => {
    gesture.commit(targets.filter(each => (lensOfPhoto(each).constrain === true) !== on)
      .map(each => setPhotoLens(each.id, withConstrain(lensOfPhoto(each), on)) as unknown as Change));
  };
  // A change here moves the picture under the painted layers, the masks and the selection of a version that has some.
  const moved = targets.some(each => holdsBitmaps(each.versions[each.version]));
  const mode = lens.transform.upright;
  return <section className="photo-lens" aria-labelledby={`${id}-title`} data-test="lens-section">
    <h3 id={`${id}-title`} className="overline">{text('Lens corrections')}</h3>
    {moved && <p className="caption photo-lens-status" role="note" data-test="lens-moved-hint">{text(MOVED)}</p>}
    <p id={`${id}-keys`} className="sr-only">
      {text('Drag a slider, with Shift held for finer steps, or use the arrow keys. Double-click a slider or its name to set it back to where it starts.')}
    </p>
    <label className="photo-lens-choice">
      <span className="caption">{text('Lens profile')}</span>
      <select value={profileKey(lens.profile)} onChange={event => choose(event.target.value)} data-test="lens-profile">
        <option value="auto">{text('Automatic')}</option>
        <option value="none">{text('None')}</option>
        {choices.map((each) => {
          const key = profileKey({ kind: 'named', maker: each.maker, model: each.model });
          return <option key={key} value={key}>{profileName(each.maker, each.model)}</option>;
        })}
      </select>
    </label>
    {status.kind === 'found'
      ? <p className="photo-lens-status" data-test="lens-status" data-status="found">
        <span className="caption">{text('Profile found')}</span>
        <span className="photo-lens-found">{profileName(status.maker, status.model)}</span>
      </p>
      : status.kind !== 'none' && <p className="caption photo-lens-status" data-test="lens-status" data-status={status.kind}>{text(STATUS_WORDS[status.kind])}</p>}
    {LENS_GROUPS.filter(group => group.id !== 'profile' || lens.profile.kind !== 'none').map(group => <section key={group.id} className="photo-basic-group" aria-labelledby={`${id}-${group.id}`}
      aria-describedby={`${id}-keys`} data-test={`lens-group-${group.id}`}>
      <h4 id={`${id}-${group.id}`} className="overline">{text(GROUP_WORDS[group.id])}</h4>
      {group.id === 'transform' && <div className="photo-choices" role="group" aria-label={text('Upright')} data-test="lens-upright">
        <span className="caption">{text('Upright')}</span>
            {starting && <span role="status">{studio.jobStarting}</span>}
            {aligning.length > 0 && <><progress aria-label={text('Upright')} max={aligning.length}
              value={aligning.reduce((sum, item) => sum + item.share, 0)} />
              <button type="button" disabled={aligning.every(job => job.cancelling)}
                onClick={() => aligning.forEach(item => { if (!item.cancelling) jobs?.cancel(item.job); })}>
                {cancelLabel}
              </button></>}
        <button type="button" className="photo-tool" aria-pressed={mode === undefined} disabled={aligningNow || resting.length === 0} onClick={off}
          data-test="lens-upright-off">{text('Off')}</button>
        {UPRIGHT_MODES.map(each => <button key={each} type="button" className="photo-tool" aria-pressed={mode === each}
          disabled={aligningNow} onClick={() => upright(each)} data-test={`lens-upright-${each}`}>{text(UPRIGHT_WORDS[each])}</button>)}
      </div>}
      {group.sliders.map((name) => {
        const value = live[name] ?? shownOf(lens, name);
        return <LensSliderView key={name} name={name} label={text(SLIDER_WORDS[name])} value={value}
          onStart={() => {
            const started = gesture.start(restore());
            holding.current = started;
            return started;
          }}
          onPreview={(next) => { if (!gesture.active()) return; setLive(old => ({ ...old, [name]: next })); gesture.preview(edits(name, next)); }}
          onEnd={() => { holding.current = false; gesture.end(); }}
          onCancel={() => { holding.current = false; gesture.cancel(); setLive((old) => { const rest = { ...old }; delete rest[name]; return rest; }); }}
          onCommit={(next) => { setLive(old => ({ ...old, [name]: next })); gesture.commit(edits(name, next)); }} />;
      })}
      {group.id === 'transform' && <label className="photo-check" data-test="lens-constrain-row">
        <input type="checkbox" checked={lens.constrain === true} onChange={event => constrain(event.target.checked)} data-test="lens-constrain" />
        <span>{text('Constrain crop')}</span>
      </label>}
    </section>)}
    <button type="button" className="btn photo-lens-reset" disabled={withLens.length === 0} onClick={reset} data-test="lens-reset">
      <RotateCcw size={14} aria-hidden="true" /><span>{text('Reset lens corrections')}</span>
    </button>
    {info !== null && info !== 'failed' && <section className="photo-lens-file" aria-labelledby={`${id}-file`} data-test="lens-file">
      <h4 id={`${id}-file`} className="overline">{text('From the file')}</h4>
      <dl className="photo-lens-facts">
        {LENS_FACTS.map((fact) => {
          const said = factText(info, fact);
          return <div key={fact} className="photo-lens-fact" data-test={`lens-fact-${fact}`} data-missing={said === null || undefined}>
            <dt>{text(FACT_WORDS[fact])}</dt>
            <dd>{said ?? text('Not in the file')}</dd>
          </div>;
        })}
      </dl>
    </section>}
  </section>;
}

import { pageState, usePageState } from '../pageState';
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { List, Play, Plus, ScanSearch, Scissors, SkipBack, SkipForward, Square, StepBack, StepForward, Trash2, ZoomIn, type LucideIcon } from 'lucide-react';
import { Sheet } from '../../app/Sheet';
import { ariaShortcutOf, deletingKey } from '../../app/system';
import { SCENE_FOUND_BY, type ScenesSentence } from '../../messages/scenes';
import { useWords } from '../../app/locale';
import { refusalText as editRefusal } from '../inspector/refusal';
import { problemOf, type AiContext, type AiWindowProps } from '../ai/context';
import { reasonHint, reasonOf } from '../ai/reasons';
import type { Media } from '../engine';
import { writing } from '../keys';
import { CutList } from './CutList';
import {
  centredOn, clampFrame, cutFileName, cutFileText, cutList, decisionsOfLoaded, DEFAULT_THRESHOLD, frameCount, framesIn, frameTimecode,
  lastCutWithin, mediaClock, mediaToDetect, MOST_CUTS, nextCut, pictureRate, previousCut, pruned, readCutFile, shownSpan, startFor, withCut,
  withoutCut, ZOOM_STEPS, type CutFileRefusal, type Decisions, type Probabilities,
} from './model';
import { addCutsToPool, FramePictures } from './rpc';
import { SceneGraph, type SceneMarks } from './SceneGraph';
import { JobEnded, JobProgress, ModelNote, OptionsMenu, type OptionItem } from './SceneParts';
import { ScenePictures } from './ScenePictures';
import { SCENE_MODEL, useModelInstalled, useSceneJob, useSceneValues } from './useScene';
import { counted, pageLanguage, useSceneWords, type SceneWords } from './words';
import './scenes.css';

/** What the windows of the AI tools give the Scene Detect window: the media whose cuts it finds, or a timeline whose first media of a moving picture it shows. */
export type SceneDetectWindowProps = AiWindowProps & { media?: string; timeline?: string };

/** The sentence of each reason that a file of a cut list is not taken. */
const REFUSED: Readonly<Record<CutFileRefusal, ScenesSentence>> = {
  not_cuts: 'This file is not a cut list of the Scene Detect window.',
  other_media: 'This cut list belongs to another media item.',
  other_rate: 'This cut list was made at another frame rate.',
};

/** The fastest that the window plays its frames: each step asks the engine for its pictures. */
const MOST_PLAYED_RATE = 30;

/** Something that the window says under its controls: what it did, or what went wrong. */
interface Notice { problem: boolean; text: string }

/** What a refusal of the engine says: the sentence of its reason where the video jobs have one, else the engine's own words. */
function refusalText(failure: unknown, words: SceneWords, studio: ReturnType<typeof useWords>['hint']['studio']): string {
  const hint = reasonHint(reasonOf(failure));
  return hint === reasonHint('failed') ? editRefusal(failure, studio) : words.jobHints[hint];
}

/** What the window says of a reading of the series that failed: the sentence of its reason, else that the analysis could not be read. */
function unreadText(failure: unknown, words: SceneWords): string {
  const hint = reasonHint(reasonOf(failure));
  return hint === reasonHint('failed') ? words.hints['The analysis of this media could not be read.'] : words.jobHints[hint];
}

/** A button of the window that is an icon, named by its label; its key is told by the names that `ariaShortcutOf` gives the keys. */
function IconButton({ label, Icon, onClick, disabled = false, pressed, keys, flip = false, test }: {
  label: string; Icon: LucideIcon; onClick: () => void; disabled?: boolean; pressed?: boolean; keys?: string; flip?: boolean; test: string;
}) {
  return <button type="button" className="icon-btn" aria-label={label} title={label} aria-pressed={pressed}
    aria-keyshortcuts={keys === undefined ? undefined : ariaShortcutOf(keys)} disabled={disabled}
    onClick={onClick} data-test={test}>
    <Icon size={15} aria-hidden="true" className={flip ? 'scene-flipped' : undefined} />
  </button>;
}

/**
 * The Scene Detect window of the Media page (spec of the video AI round, §13.1 and §17.6; Reference Manual 20, pp. 459–464), on
 * media with a moving picture: its three viewers, the transport, In, Out, Prune and Show Cut List; the graph of the probabilities of
 * a cut with its threshold; Auto Scene Detect, Add, Delete and Zoom; the cut list; Options (Reset Zoom, Reset Marks, Prune Scene
 * Cuts, Save and Load of the cut list, Auto Cue); and Add Cuts to Media Pool. Media that is not there, or has no moving picture, is
 * said so.
 */
export function SceneDetectWindow({ ctx, onClose, media, timeline }: SceneDetectWindowProps) {
  const words = useSceneWords();
  const shown = mediaToDetect(ctx.project, media, timeline);
  const count = shown === null ? 0 : frameCount(shown);
  if (shown === null || count <= 0) {
    const said = shown === null && media !== undefined ? words.hints['This media is not in the project.'] : words.hints['Video media is needed to find scene cuts.'];
    return <Sheet title={words.labels['Scene Detect']} onClose={onClose}
      foot={<button type="button" className="btn" onClick={onClose} data-first data-test="scene-detect-close">{words.close}</button>}>
      <div className="scene-detect scene-detect-empty" data-media={media} data-timeline={timeline} data-test="scene-detect-window">
        <p className="scene-note scene-note-problem" role="alert" data-test="scene-detect-none">{said}</p>
      </div>
    </Sheet>;
  }
  return <SceneDetector key={`${shown.id}/${count}`} ctx={ctx} media={shown} count={count} onClose={onClose} />;
}

/** The window on media of `count` frames, which has a moving picture. */
function SceneDetector({ ctx, media, count, onClose }: { ctx: AiContext; media: Media; count: number; onClose: () => void }) {
  const words = useSceneWords();
  const { labels, hints } = words;
  const studio = useWords().hint.studio;
  const clock = mediaClock(media);
  const rate = pictureRate(media);
  const job = useSceneJob(ctx, media.id);
  const scene = useSceneValues(ctx.bridge, ctx.session, media.id, count, job.told, job.shown?.result?.method);
  const installed = useModelInstalled(ctx, SCENE_MODEL);
  const pictures = useMemo(() => new FramePictures(ctx.bridge, ctx.session, media.id), [ctx.bridge, ctx.session, media.id]);
  const retained = pageState(ctx.bridge, ctx.session, 'scene-cuts', media.id);
  const [threshold, setThreshold] = usePageState(retained, 'threshold', DEFAULT_THRESHOLD);
  const [decided, setDecided] = usePageState<Decisions>(retained, 'cuts', () => new Map());
  const [frame, setFrame] = useState(0);
  const [view, setView] = useState({ zoom: 0, start: 0 });
  const [marks, setMarks] = useState<SceneMarks>({ in: null, out: null });
  const [listShown, setListShown] = useState(true);
  const [autoCue, setAutoCue] = useState(true);
  const [playing, setPlaying] = useState<-1 | 0 | 1>(0);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [adding, setAdding] = useState(false);
  const cuts = useMemo(() => cutList(scene.found, count, threshold, decided), [scene.found, count, threshold, decided]);
  const cutSet = useMemo(() => new Set(cuts), [cuts]);
  const span = shownSpan(count, view.zoom);
  const start = Math.min(Math.max(0, count - span), Math.max(0, view.start));
  // What the handlers that run later (the player, a file read) read: the playhead and the series as they are by then.
  const frameNow = useRef(frame);
  frameNow.current = frame;
  const foundNow = useRef<Probabilities>(scene.found);
  foundNow.current = scene.found;

  const seek = useCallback((to: number) => {
    const next = clampFrame(to, count);
    frameNow.current = next;
    setFrame(next);
    setView(old => ({ ...old, start: startFor(old.start, shownSpan(count, old.zoom), count, next) }));
  }, [count]);
  const zoomTo = (zoom: number) => setView({ zoom, start: centredOn(frameNow.current, shownSpan(count, zoom), count) });

  // Play Forward and Play Reverse step the playhead at the media's rate (at most `MOST_PLAYED_RATE`), to an end, where they stop.
  useEffect(() => {
    if (playing === 0) return undefined;
    const fps = Math.min(MOST_PLAYED_RATE, Math.max(1, rate.num / rate.den));
    const timer = setInterval(() => {
      const next = frameNow.current + playing;
      if (next < 0 || next >= count) setPlaying(0);
      else seek(next);
    }, 1000 / fps);
    return () => clearInterval(timer);
  }, [playing, count, rate.num, rate.den, seek]);

  // Auto Cue (p. 463): as cuts are found, the playhead goes to the last that a job's newest frames hold.
  const cueNow = useRef({ autoCue, busy: job.busy, cuts });
  cueNow.current = { autoCue, busy: job.busy, cuts };
  const { fresh } = scene;
  useEffect(() => {
    const at = cueNow.current;
    if (!at.autoCue || !at.busy || fresh.runs.length === 0) return;
    const last = lastCutWithin(at.cuts, fresh.runs);
    if (last !== null) seek(last);
  }, [fresh, seek]);

  const atCut = cutSet.has(frame);
  const add = () => { if (frame >= 1 && !atCut) setDecided(old => withCut(old, frame)); };
  const remove = () => { if (atCut) setDecided(old => withoutCut(old, frame)); };
  const prune = () => {
    const from = marks.in ?? 0;
    const to = marks.out ?? count - 1;
    setDecided(old => pruned(old, cuts, scene.found.values, from, to));
  };
  const detect = () => {
    setNotice(null);
    void job.ask({ kind: 'scene_cuts', media: media.id });
  };

  const save = async () => {
    if (ctx.bridge.saveTextFile === undefined) {
      setNotice({ problem: true, text: hints['Files cannot be chosen or saved here.'] });
      return;
    }
    try {
      const answer = await ctx.bridge.saveTextFile({ language: pageLanguage(), kind: 'scene_cuts', name: cutFileName(media), text: cutFileText(media, threshold, cuts) });
      if (!answer.ok) setNotice({ problem: true, text: answer.error.message });
      else if (answer.result !== null) setNotice({ problem: false, text: hints['The cut list was saved.'] });
    } catch (failure) {
      setNotice({ problem: true, text: problemOf(failure) });
    }
  };

  const load = async () => {
    if (ctx.bridge.chooseTextFile === undefined) {
      setNotice({ problem: true, text: hints['Files cannot be chosen or saved here.'] });
      return;
    }
    try {
      const answer = await ctx.bridge.chooseTextFile({ language: pageLanguage(), kind: 'scene_cuts' });
      if (!answer.ok) {
        setNotice({ problem: true, text: answer.error.message });
        return;
      }
      if (answer.result === null) return;
      const read = readCutFile(answer.result.text, media, count);
      if (!read.ok) {
        setNotice({ problem: true, text: hints[REFUSED[read.why]] });
        return;
      }
      setThreshold(read.threshold);
      setDecided(decisionsOfLoaded(foundNow.current, count, read.threshold, read.cuts));
      setNotice({ problem: false, text: hints['The cut list was loaded.'] });
      if (read.cuts.length > 0) seek(read.cuts[0]);
    } catch (failure) {
      setNotice({ problem: true, text: problemOf(failure) });
    }
  };

  const addToPool = async () => {
    if (cuts.length === 0 || adding) return;
    if (cuts.length > MOST_CUTS) {
      setNotice({ problem: true, text: hints['At most 4095 cuts are added to the media pool at once.'] });
      return;
    }
    setAdding(true);
    try {
      const answer = await addCutsToPool(ctx.bridge, ctx.session, media.id, cuts);
      const made = Array.isArray(answer?.added) ? answer.added.length : 0;
      setNotice({ problem: false, text: counted(hints['{n} clips were added to the media pool.'], made) });
    } catch (failure) {
      setNotice({ problem: true, text: refusalText(failure, words, studio) });
    } finally {
      setAdding(false);
    }
  };

  // The keys of the window (pp. 460–462): N and P, and the Up and Down Arrows, along the cut list; the Left and Right Arrows a frame
  // back and on; Home and End the first and last frames; I and O the marks of Prune; Delete the cut at the playhead.
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || (writing(event.target)
      && !(event.target instanceof HTMLButtonElement)
      && !(event.target instanceof HTMLInputElement && (event.target.type === 'range' || event.target.type === 'checkbox')))) return;
    const go = (to: number | null) => {
      event.preventDefault();
      if (to !== null) seek(to);
    };
    const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
    if (key === ' ') {
      event.preventDefault();
      if (!event.repeat) setPlaying(previous => previous === 0 ? 1 : 0);
    } else if (key === 'n' || key === 'ArrowDown') go(nextCut(cuts, frame));
    else if (key === 'p' || key === 'ArrowUp') go(previousCut(cuts, frame));
    else if (key === 'ArrowLeft') go(frame - 1);
    else if (key === 'ArrowRight') go(frame + 1);
    else if (key === 'Home') go(0);
    else if (key === 'End') go(count - 1);
    else if (key === 'i') { event.preventDefault(); setMarks(old => ({ ...old, in: frame })); }
    else if (key === 'o') { event.preventDefault(); setMarks(old => ({ ...old, out: frame })); }
    else if ((key === 'Delete' || key === 'Backspace') && atCut) { event.preventDefault(); remove(); }
  };

  const options: OptionItem[] = [
    { id: 'reset-zoom', label: labels['Reset Zoom'], disabled: view.zoom === 0, run: () => setView({ zoom: 0, start: 0 }) },
    { id: 'reset-marks', label: labels['Reset Marks'], disabled: marks.in === null && marks.out === null, run: () => setMarks({ in: null, out: null }) },
    { id: 'prune', label: labels['Prune Scene Cuts'], disabled: cuts.length < 2, run: prune },
    { id: 'save', label: labels['Save Scene Cuts…'], disabled: ctx.bridge.saveTextFile === undefined, run: () => { void save(); } },
    { id: 'load', label: labels['Load Scene Cuts…'], disabled: ctx.bridge.chooseTextFile === undefined, run: () => { void load(); } },
    { id: 'auto-cue', label: labels['Auto Cue'], checked: autoCue, run: () => setAutoCue(on => !on) },
  ];
  const held = framesIn(scene.found.held);
  const analysed = Math.round((held / count) * 100);
  const openModels = () => ctx.openSettings('ai', 'transnetv2');
  const shownJob = job.shown;
  const ended = shownJob !== null && shownJob.outcome !== null ? shownJob : null;
  const nothingYet = scene.state === 'read' && held === 0 && !job.busy;
  const noneFound = scene.state === 'read' && held >= count && cuts.length === 0 && !job.busy;

  return <Sheet title={labels['Scene Detect']} onClose={onClose}>
    <div className="scene-detect" onPointerUp={event => {
      if (event.target instanceof HTMLInputElement && event.target.type === 'range') event.currentTarget.focus({ preventScroll: true });
      else if (event.target instanceof Element && event.target.closest('button')) event.currentTarget.focus({ preventScroll: true });
    }} tabIndex={-1} data-first onKeyDown={onKey} data-media={media.id} data-test="scene-detect-window">
      <div className="scene-detect-head">
        <span className="scene-detect-media" title={media.name} data-test="scene-detect-media">{media.name}</span>
        {scene.method !== null && <span className="caption" data-test="scene-detect-method">{labels[SCENE_FOUND_BY[scene.method]]}</span>}
        <span className="caption" data-test="scene-detect-analysed">{`${labels.Analyzed} ${analysed}%`}</span>
        <span className="scene-detect-gap" />
        <OptionsMenu label={labels.Options} items={options} />
      </div>
      <ModelNote installed={installed} words={words} onDownload={openModels} test="scene-detect" />
      <ScenePictures pictures={pictures} frame={frame} count={count} words={words} />
      <div className="scene-transport" role="toolbar" aria-label={labels.Playhead} data-test="scene-transport">
        <IconButton label={labels['First Frame']} Icon={SkipBack} keys="Home" onClick={() => seek(0)} test="scene-first" />
        <IconButton label={labels['Step Back']} Icon={StepBack} keys="ArrowLeft" onClick={() => seek(frame - 1)} test="scene-back" />
        <IconButton label={labels['Play Reverse']} Icon={Play} flip pressed={playing === -1} onClick={() => setPlaying(-1)} test="scene-reverse" />
        <IconButton label={labels.Stop} Icon={Square} onClick={() => setPlaying(0)} test="scene-stop" />
        <IconButton label={labels['Play Forward']} Icon={Play} pressed={playing === 1} onClick={() => setPlaying(1)} test="scene-play" />
        <IconButton label={labels['Step Forward']} Icon={StepForward} keys="ArrowRight" onClick={() => seek(frame + 1)} test="scene-forward" />
        <IconButton label={labels['Last Frame']} Icon={SkipForward} keys="End" onClick={() => seek(count - 1)} test="scene-last" />
        <span className="scene-transport-at" data-test="scene-playhead">
          <span className="caption">{labels.Frame}</span> {frame} <span className="scene-transport-timecode">{frameTimecode(frame, clock)}</span>
        </span>
        <span className="scene-detect-gap" />
        <button type="button" className="btn btn-quiet" aria-keyshortcuts="I" aria-pressed={marks.in !== null} title={marks.in === null ? labels.In : `${labels.In} ${marks.in}`}
          onClick={() => setMarks(old => ({ ...old, in: frame }))} data-test="scene-in">{labels.In}</button>
        <button type="button" className="btn btn-quiet" aria-keyshortcuts="O" aria-pressed={marks.out !== null} title={marks.out === null ? labels.Out : `${labels.Out} ${marks.out}`}
          onClick={() => setMarks(old => ({ ...old, out: frame }))} data-test="scene-out">{labels.Out}</button>
        <button type="button" className="btn btn-quiet" disabled={cuts.length < 2} title={hints['Cuts within one frame of each other between In and Out are pruned to the most likely one.']}
          onClick={prune} data-test="scene-prune"><Scissors size={14} aria-hidden="true" />{labels.Prune}</button>
        <IconButton label={labels['Show Cut List']} Icon={List} pressed={listShown} onClick={() => setListShown(on => !on)} test="scene-show-list" />
      </div>
      <div className="scene-detect-body">
        <div className="scene-detect-graph">
          <SceneGraph found={scene.found} count={count} cuts={cuts} cutSet={cutSet} threshold={threshold} frame={frame} start={start} span={span}
            marks={marks} words={words} onSeek={seek} onThreshold={setThreshold}
            onScroll={to => setView(old => ({ ...old, start: Math.min(Math.max(0, count - span), Math.max(0, to)) }))} />
          <div className="scene-tools" data-test="scene-tools">
            {job.busy ? <JobProgress job={shownJob} words={words} onCancel={shownJob === null ? undefined : () => ctx.jobs.cancel(shownJob.job)} test="scene-detect-job" />
              : <button type="button" className="btn" onClick={detect} data-test="scene-auto-detect">
                <ScanSearch size={14} aria-hidden="true" />{labels['Auto Scene Detect']}
              </button>}
            <button type="button" className="btn btn-quiet" disabled={frame < 1 || atCut} onClick={add} data-test="scene-add">
              <Plus size={14} aria-hidden="true" />{labels.Add}
            </button>
            <button type="button" className="btn btn-quiet" disabled={!atCut} aria-keyshortcuts={ariaShortcutOf(deletingKey())} onClick={remove} data-test="scene-delete">
              <Trash2 size={14} aria-hidden="true" />{labels.Delete}
            </button>
            <label className="scene-zoom">
              <ZoomIn size={14} aria-hidden="true" />
              <span className="sr-only">{labels.Zoom}</span>
              <input type="range" min={0} max={ZOOM_STEPS} step={1} value={view.zoom} aria-label={labels.Zoom}
                onChange={event => zoomTo(Number(event.target.value))} data-test="scene-zoom" />
            </label>
            <span className="caption scene-threshold-value" data-test="scene-threshold-value">{`${labels.Threshold} ${threshold.toFixed(2)}`}</span>
          </div>
          {scene.state === 'failed' && <p className="scene-note scene-note-problem" role="alert" title={problemOf(scene.failure)} data-test="scene-detect-unread">
            {unreadText(scene.failure, words)}</p>}
          {nothingYet && <p className="scene-note" data-test="scene-detect-not-analysed">
            {hints['This media has not been analyzed yet. Press Auto Scene Detect to find its cuts.']}</p>}
          {noneFound && <p className="scene-note" data-test="scene-detect-none-found">{hints['No cuts were found in this media.']}</p>}
          {ended !== null && <JobEnded job={ended} words={words} onDownload={openModels} test="scene-detect-job" />}
          {notice !== null && <p className={notice.problem ? 'scene-note scene-note-problem' : 'scene-note'} role={notice.problem ? 'alert' : 'status'}
            data-test="scene-detect-notice">{notice.text}</p>}
        </div>
        {listShown && <CutList cuts={cuts} frame={frame} clock={clock} words={words} onSeek={seek} />}
      </div>
      <div className="scene-detect-foot">
        <button type="button" className="btn" onClick={onClose} data-test="scene-detect-close">{words.close}</button>
        <button type="button" className="btn btn-main" disabled={cuts.length === 0 || adding} onClick={() => { void addToPool(); }}
          data-test="scene-add-to-pool">{labels['Add Cuts to Media Pool']}</button>
      </div>
    </div>
  </Sheet>;
}

import { ModelSetup } from '../../ai/ModelSetup';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useWords } from '../../../app/locale';
import { useAiContext, type AiPaletteProps } from '../../ai/context';
import { jobStageLabel, reasonHint } from '../../ai/reasons';
import type { VideoJobQuery } from '../../ai/useVideoJobs';
import type { VideoJobTarget } from '../../videoAiEngine';
import type { FinesseShape, MaskQuality, PersonPart } from '../../videoAiModel';
import type { EditedNode, Edits } from '../useNodeEdit';
import { ClickList, type ListedClick } from './magicMask/ClickList';
import { PARTS_MODELS, QUALITY_MODELS, spanOf, useInstalledModels, useMaskJobs } from './magicMask/jobs';
import {
  DEFAULT_FINESSE, clicksOn, maskPatch, readMask, seriesKey, strokesOn, withClick, withClickMoved, withoutClick, withoutFrame, withoutObject, withQuality,
  withStroke, type Mask, type PlacedClick, type Refusal,
} from './magicMask/mask';
import { FIRST_UI, useMaskPage, type MaskPage } from './magicMask/page';
import { maskable, sourceFrameOf, sourceRangeOf, timelineFrameOf } from './magicMask/place';
import { sourceDirection } from './sourceDirection';
import { holds, runNear } from './magicMask/runs';
import { FinesseControls, PartsControls, QualityControls, type MaskHints, type NumberSends } from './magicMask/Settings';
import { MaskToolbar, type MaskLabels, type MaskOption, type TrackButton } from './magicMask/Toolbar';
import { isPaint, useMaskOverlay, useMaskTool, type Done, type MaskTool, type MaskWhere, type Unseen } from './magicMask/viewer';
import './magicMask/magicMask.css';

/** Why the palette works on nothing: no page, photos, no corrector, a grade that is not a clip's, no clip, or a clip of no media. */
type Why = 'outside' | 'photo' | 'node' | 'level' | 'clip' | 'media';
/** What the palette works on: the clip on the viewer and the node edited. */
interface Working { where: MaskWhere; edited: EditedNode }

/** What the palette works on, or why it works on nothing (video spec §3.9: Magic Mask is of a clip's grade, and of no photo's). */
export function workingOf(page: MaskPage | null, corrector: boolean): Working | Why {
  if (page === null) return 'outside';
  if (page.photo) return 'photo';
  const edited = page.edited;
  if (!corrector || edited === null || edited.node.kind !== 'corrector') return 'node';
  if (edited.target.level !== 'clip') return 'level';
  const { timeline, clip, media } = page;
  if (timeline === null || clip === null) return 'clip';
  if (!maskable(clip, media)) return 'media';
  return { where: { timeline, clip, media, frame: page.frame }, edited };
}

/** The sentence of why the palette works on nothing. */
function whySaid(why: Why, hints: MaskHints, noCorrector: string): string {
  switch (why) {
    case 'photo': return hints['Photos are not masked by Magic Mask.'];
    case 'node': return noCorrector;
    case 'level': return hints['Magic Mask works on the grade of a clip, not on that of a timeline or a group.'];
    case 'media': return hints['Magic Mask works on clips of media, not on titles, colors or nested timelines.'];
    default: return hints['There is no clip at the playhead.'];
  }
}

/** The sentence of a change of the clicks that was not made. */
function refusalSaid(refusal: Refusal, hints: MaskHints): string {
  if (refusal === 'objects') return hints['A mask has at most 8 objects.'];
  if (refusal === 'clicks') return hints['An object has at most 64 clicks.'];
  if (refusal === 'frames') return hints['The clicks of a mask are on at most 64 frames.'];
  return hints['Paint fixes the mask of an object: click on the viewer to add one first.'];
}

/** The click of the list that is chosen, with the click itself, where it is still there. */
function placedOf(mask: Mask | null, selected: ListedClick | null): PlacedClick | null {
  if (mask === null || selected === null) return null;
  const click = mask.objects.find(object => object.id === selected.object)?.clicks[selected.index];
  return click === undefined ? null : { ...selected, click };
}

/**
 * The Magic Mask palette of the Color page (Reference Manual 20, pp. 3201–3228; video spec §14.1, §14.2, §17.6), on the current node
 * of the current clip's grade. Its objects are made and changed by clicks on the viewer (the click tools, blue adds and red takes away;
 * a click is dragged where it is, and chosen in the list) and fixed frame by frame by the paint tools; each change is the mask put
 * whole into the node (`set_node`, one step), after which the frame at the playhead is asked of the engine at once (the job
 * `magic_mask` with `direction: "frame"`), so that the matte under the pointer is shown. The tracking controls ask the job in their
 * direction from the playhead's source frame and Stop cancels it; the click list shows the frames tracked (`video.series`), the
 * reference frames of the clicks, and the playhead. Faster and Better, Smart Refine, Invert, Matte Finesse and the parts of a person
 * are settings of the node, sent as the palettes send theirs (a slider in a gesture, one step). Mask Overlay is the viewer's
 * Highlight. On a clip with a composition of its own the controls stay, and a sentence says to use the Fusion page's node.
 */
export function MagicMaskPalette({ edit, bridge, session }: AiPaletteProps) {
  const words = useWords();
  const labels: MaskLabels = words.label.studio.magicMask;
  const hints: MaskHints = words.hint.studio.magicMask;
  const ctx = useAiContext();
  const page = useMaskPage();
  const working = workingOf(page, edit.enabled);
  const why = typeof working === 'string' ? working : null;
  const where = typeof working === 'string' ? null : working.where;
  const edited = typeof working === 'string' ? null : working.edited;
  const on = why === null;
  // The mask as the palette shows it, as it is sent (what the engine is to have), and as the copy of the project has it now.
  const mask = readMask(edit.corrector);
  const base = readMask(edit.base);
  const landed = readMask(edited?.node.params);
  const landedKey = seriesKey(landed);
  const frame = where === null ? null : sourceFrameOf(where.clip, where.media, where.timeline.rate, where.frame);
  const range: readonly [number, number] = where === null ? [0, 0] : sourceRangeOf(where.clip, where.media, where.timeline.rate);
  const target: VideoJobTarget | null = edited === null ? null : { grade: edited.target, node: edited.node.id };
  const subject: VideoJobQuery | null = edited === null || where === null ? null : { timeline: where.timeline.id, clip: where.clip.id, node: edited.node.id };
  const jobs = useMaskJobs({ ctx, bridge, session, target, subject, frame, key: landedKey, parts: landed?.parts != null });
  const installed = useInstalledModels(bridge, session);

  // What the controls are left at, kept by the page (the palette is drawn anew as the playhead moves): the tool on the viewer, the
  // object that takes the clicks (one of the mask, the first where it is none of them, or a new one, `new`) of the node it was chosen
  // in, the brush, and the quality that the first object is made with, before the node has a mask.
  const ui = page?.ui ?? FIRST_UI;
  const setUi = page?.setUi;
  const place = edited === null ? '' : `${JSON.stringify(edited.target)}/${edited.node.id}`;
  const tool = ui.tool;
  const choice = ui.place === place ? ui.choice : null;
  const setTool = (next: MaskTool | null) => setUi?.({ tool: next });
  const setChoice = (next: string | null) => setUi?.({ choice: next, place });
  const setBrush = (size: number) => setUi?.({ brush: size });
  const brush = ui.brush;
  const firstQuality = ui.quality;
  const [selected, setSelected] = useState<ListedClick | null>(null);
  const [said, setSaid] = useState<string | null>(null);
  // The frame asked at once once the copy of the project has the mask of `key`: the change has been made.
  const [wanted, setWanted] = useState<{ key: string; frame: number } | null>(null);
  const chosen = base === null || choice === 'new' ? null : base.objects.find(object => object.id === choice)?.id ?? base.objects[0].id;

  const now = useRef({ edit, base });
  now.current = { edit, base };
  /** Put the mask whole into the node (none: take it away), and ask the frame `askAt` once it is there, where the tracks change. */
  const send = useCallback((next: Mask | null, askAt: number | null) => {
    const at = now.current;
    const before = at.base;
    at.edit.commit([['magic_mask', { whole: maskPatch(next, before) }]]);
    if (next !== null && askAt !== null && seriesKey(next) !== seriesKey(before)) setWanted({ key: seriesKey(next), frame: askAt });
  }, []);
  const askFrame = jobs.askFrame;
  useEffect(() => {
    if (wanted === null || wanted.key !== landedKey) return;
    setWanted(null);
    askFrame(wanted.frame);
  }, [wanted, landedKey, askFrame]);
  // Another node or clip: the click chosen of the one before goes, and so does what was said of it.
  useEffect(() => { setSelected(null); setSaid(null); setWanted(null); }, [place]);

  const onDone = (done: Done) => {
    setSaid(null);
    if (done.kind === 'click') {
      const changed = withClick(base, chosen, done.click, base?.quality ?? firstQuality);
      if ('refused' in changed) { setSaid(refusalSaid(changed.refused, hints)); return; }
      setChoice(changed.object);
      setSelected(null);
      send(changed.mask, done.click.frame);
    } else if (done.kind === 'moved') {
      if (base === null) return;
      const clickFrame = base.objects.find(object => object.id === done.object)?.clicks[done.index]?.frame ?? frame;
      send(withClickMoved(base, done.object, done.index, done.x, done.y), clickFrame);
      setSelected({ object: done.object, index: done.index });
    } else if (done.kind === 'chose') {
      setChoice(done.object);
      setSelected({ object: done.object, index: done.index });
    } else {
      const changed = withStroke(base, chosen, done.stroke);
      if ('refused' in changed) { setSaid(refusalSaid(changed.refused, hints)); return; }
      send(changed.mask, null);
    }
  };
  const onUnseen = (unseen: Unseen) => setSaid(unseen === 'outside' ? hints['A click outside the picture is not taken.']
    : hints['The picture shown is not of this clip, so the click was not taken.']);
  const live = useMaskTool({ page, where, on: on && tool !== null && !page?.suspended, tool: tool ?? 'click_add', mask: base, chosen, brush, onDone, onUnseen });
  const chosenClick = placedOf(base, selected);
  useMaskOverlay({ bridge, session, where, mask, frame, live, chosen: chosenClick, suspended: page?.suspended });

  // The tracking controls (p. 3206): the frames they go to are of the clip's source, which the playhead is moved to.
  const running = jobs.running !== null;
  const hasMask = landed !== null;
  const reference = (mask?.objects.find(object => object.id === chosen) ?? mask?.objects[0])?.clicks[0]?.frame ?? null;
  const near = frame === null ? null : runNear(jobs.runs, frame);
  const toTimeline = (source: number | null): number | null => (source === null || where === null ? null
    : timelineFrameOf(where.clip, where.media, where.timeline.rate, source));
  const can = (button: TrackButton): boolean => {
    if (button === 'stop') return running;
    if (button === 'reference') return toTimeline(reference) !== null;
    if (button === 'first' || button === 'last') return near !== null && toTimeline(button === 'first' ? near[0] : near[1]) !== null;
    return hasMask && !running && frame !== null;
  };
  const onTrack = (button: TrackButton) => {
    if (page === null || where === null) return;
    if (button === 'stop') { jobs.stop(); return; }
    if (button === 'reference' || button === 'first' || button === 'last') {
      const to = toTimeline(button === 'reference' ? reference : near === null ? null : button === 'first' ? near[0] : near[1]);
      if (to !== null) page.onSeek(to);
      return;
    }
    if (frame === null) return;
    jobs.track(sourceDirection(where.clip, where.frame, button), frame);
    // One frame tracked, the playhead goes to it to show it.
    const end = where.clip.start + where.clip.length;
    if (button === 'one_forward' && where.frame + 1 < end) page.onSeek(where.frame + 1);
    if (button === 'one_reverse' && where.frame - 1 >= where.clip.start) page.onSeek(where.frame - 1);
  };

  // The options menu (p. 3227).
  const options = new Set<MaskOption>();
  if (base !== null) {
    options.add('clear_all');
    options.add('clear_tracking');
    if (frame !== null && clicksOn(base, frame).length > 0) options.add('clear_clicks');
    if (frame !== null && strokesOn(base, frame).length > 0) options.add('clear_paint');
  }
  const onOption = (option: MaskOption) => {
    if (base === null) return;
    setSelected(null);
    if (option === 'clear_all') { send(null, null); setChoice(null); return; }
    if (option === 'clear_tracking') {
      const next = { ...base, generation: base.generation + 1 };
      edit.commit([['magic_mask.generation', next.generation]]);
      if (frame !== null) setWanted({ key: seriesKey(next), frame });
      return;
    }
    if (frame === null) return;
    send(withoutFrame(base, frame, option === 'clear_clicks' ? 'clicks' : 'strokes'), frame);
  };

  // The settings of the node: a number in a gesture as it is dragged, one step when it is let go; a choice, one step.
  const sends: NumberSends = {
    preview: (path, value) => edit.preview([[path, value]]),
    commit: (path, value) => edit.commit([[path, value]]),
    cancel: () => edit.cancel(),
  };
  const onQuality = (quality: MaskQuality) => {
    if (base === null) { setUi?.({ quality }); return; }
    const next = withQuality(base, quality);
    const edits: Edits = next.refine === base.refine ? [['magic_mask.quality', { whole: quality }]]
      : [['magic_mask.quality', { whole: quality }], ['magic_mask.refine', next.refine]];
    edit.commit(edits);
    if (frame !== null) setWanted({ key: seriesKey(next), frame });
  };
  const onParts = (parts: PersonPart[] | null) => {
    if (base === null) return;
    edit.commit([['magic_mask.parts', { whole: parts }]]);
    // The parts are made of the frames tracked (or of the playhead's), as they are first asked for.
    const frames = spanOf(jobs.runs) ?? (frame === null ? null : [frame, frame] as [number, number]);
    if (parts !== null && base.parts === null && frames !== null) jobs.askParts(frames);
  };
  const onShape = (shape: FinesseShape) => edit.commit([['magic_mask.finesse.shape', { whole: shape }]]);

  const shownQuality = mask?.quality ?? firstQuality;
  const modelMissing = on && installed !== null && !installed.has(QUALITY_MODELS[shownQuality]);
  const partsMissing = on && installed !== null && mask?.parts != null && PARTS_MODELS.some(model => !installed.has(model));
  const failure = jobs.failure;
  const openModels = () => ctx?.openSettings('ai', modelMissing ? QUALITY_MODELS[shownQuality]
    : PARTS_MODELS.find(id => !installed?.has(id)) ?? QUALITY_MODELS[shownQuality]);
  const composition = where !== null && where.clip.fusion !== undefined;
  const disabled = !on;
  const progress = jobs.running === null ? null
    : `${words.label.studio.videoAi[jobStageLabel(jobs.running.stage)]} ${Math.round(jobs.running.share * 100)}%`;

  return <div className="magic-mask" data-test="magic-mask-palette" data-enabled={on} data-quality={shownQuality}>
    {why !== null && <p className="caption color-empty" data-test="magic-mask-why">{whySaid(why, hints, words.hint.studio.colorPage.noCorrector)}</p>}
    {on && <>
      {/* A model that the palette needs and that is not installed is said above its controls (spec §17.2). */}
      {(modelMissing || partsMissing) && <p className="magic-mask-note" data-kind="warn" role="status" data-test="magic-mask-model">
        {modelMissing ? hints['The model of this quality is not installed.'] : hints['The models of the parts of a person are not installed.']}
        <ModelSetup ids={[...(modelMissing ? [QUALITY_MODELS[shownQuality]] : []),
          ...(partsMissing ? PARTS_MODELS.filter(id => !installed?.has(id)) : [])]} open={id => ctx?.openSettings('ai', id)} /></p>}
      <MaskToolbar labels={labels} can={can} onTrack={onTrack} tool={tool} onTool={setTool} brush={brush} onBrush={setBrush}
        invert={mask?.invert ?? false} onInvert={() => { if (base !== null) edit.commit([['magic_mask.invert', { whole: !base.invert }]]); }}
        overlay={page?.highlight ?? false} onOverlay={() => { if (page !== null) page.onHighlight(!page.highlight); }}
        options={options} onOption={onOption} disabled={disabled} />
      {composition && <p className="magic-mask-note" data-kind="warn" role="note" data-test="magic-mask-composition">
        {hints['This clip has a composition of its own, so the AI nodes of the Color page do nothing on it. Use the Magic Mask node of the Fusion page.']}</p>}
      {failure !== null && <p className="magic-mask-note" data-kind="warn" role="status" data-test="magic-mask-failure" onClick={jobs.dismiss}>
        {words.hint.studio.videoAi[reasonHint(failure.reason)]}
        {failure.reason === 'model' && <button type="button" className="btn" onClick={openModels}>{labels['AI Models']}</button>}</p>}
      {said !== null && <p className="magic-mask-note" role="status" data-test="magic-mask-said">{said}</p>}
      {progress !== null && <p className="magic-mask-note magic-mask-progress" role="status" data-test="magic-mask-progress">{progress}</p>}
      {mask === null && <p className="magic-mask-note" data-test="magic-mask-empty">{hints['Click on the viewer to add an object.']}</p>}
      {mask !== null && tool !== null && isPaint(tool) && <p className="magic-mask-note" data-test="magic-mask-paint">
        {hints['Paint fixes the mask of the current frame only.']}</p>}
      {hasMask && jobs.known && !running && frame !== null && !holds(jobs.runs, frame) && <p className="magic-mask-note" data-test="magic-mask-untracked">
        {hints['Frames that were not tracked have no mask: track the clicks to follow the subject.']}</p>}
      <div className="magic-mask-body">
        <ClickList labels={labels} mask={mask} chosen={chosen} adding={chosen === null} selected={selected} runs={jobs.runs} range={range} frame={frame}
          disabled={disabled} onChoose={(object) => { setChoice(object); setSelected(null); }} onAdd={() => { setChoice('new'); setSelected(null); }}
          onDelete={(object) => { if (base !== null) { send(withoutObject(base, object), frame); setChoice(null); setSelected(null); } }}
          onSelect={(click) => { setChoice(click.object); setSelected(click); }}
          onDeleteClick={(click) => { if (base !== null) { send(withoutClick(base, click.object, click.index), frame); setSelected(null); } }}
          onSeek={(source) => { const to = toTimeline(source); if (to !== null) page?.onSeek(to); }} />
        <div className="magic-mask-settings">
          <QualityControls labels={labels} hints={hints} quality={shownQuality} refine={mask?.refine ?? 0} hasMask={mask !== null} disabled={disabled}
            onQuality={onQuality} sends={sends} />
          <FinesseControls labels={labels} finesse={mask?.finesse ?? DEFAULT_FINESSE} disabled={disabled || mask === null}
            onShape={onShape} onReset={() => edit.commit([['magic_mask.finesse', { whole: null }]])} sends={sends} />
          <PartsControls labels={labels} hints={hints} parts={mask?.parts ?? null} disabled={disabled || mask === null} onParts={onParts} />
        </div>
      </div>
    </>}
  </div>;
}

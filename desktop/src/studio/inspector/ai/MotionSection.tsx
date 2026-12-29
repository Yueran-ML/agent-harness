import { useSetting } from './useSetting';
import { useWords } from '../../../app/locale';
import { useAiContext, type AiClipProps } from '../../ai/context';
import type { MotionEstimation, MotionRange } from '../../videoAiModel';
import { ChoiceField } from '../fields';
import {
  ESTIMATION_WORDS, MOTION_ESTIMATIONS, MOTION_RANGES, RANGE_WORDS, SPEED_WARP_MODEL, drawnBySpeedWarp, mediaOfClip, motionWith, moving,
  sameMotion, standingOf, type MotionChange,
} from './picture';
import { JobLines, ModelNotice, jobsOf, useAiModels } from './PictureParts';

/** What a menu of the section says of a clip that follows the project: Project Settings. */
const PROJECT = 'project';
type EstimationChoice = MotionEstimation | typeof PROJECT;
type RangeChoice = MotionRange | typeof PROJECT;

/**
 * Motion Estimation and Motion Range of a clip, in Retime and Scaling of the inspector's Video tab (spec of the video AI round, §3.7,
 * §10.2, §17.6; Reference Manual 20, pp. 1081–1082): each Project Settings (the project's Frame Interpolation, which the Master
 * Settings set) or one of the clip's own, sent as `set_clip_ai {motion}`, none once the clip follows the project in both. The Retime
 * Process stays the clip's own, in its field above (D32): the two are used where it is Optical Flow, and the section says so where it
 * is not. Where Speed Warp draws the clip, the section says that the viewer shows optical flow until Speed Warp has made a frame,
 * that its model is missing where it is, and how far a job of Speed Warp of the clip has come.
 *
 * Shown for a clip of media whose picture lasts, as the Retime Process is: a title, a colour and a still show one picture however
 * they are played.
 */
export function MotionSection({ bridge, session, project, timeline, clip, onApply }: AiClipProps) {
  const words = useWords();
  const labels = words.label.studio.pictureAi;
  const said = words.hint.studio.pictureAi;
  const ctx = useAiContext();
  const media = mediaOfClip(project, clip);
  const shown = media !== null && moving(media);
  const warped = shown && drawnBySpeedWarp(project, clip);
  const models = useAiModels(bridge, session, warped);
  const [motion, give] = useSetting(session + '/' + clip.id, clip.ai?.motion);
  if (!shown) return null;

  const send = (change: MotionChange) => {
    const next = motionWith(motion, change);
    if (sameMotion(motion, next)) return;
    give(next ?? undefined, onApply([{ op: 'set_clip_ai', timeline: timeline.id, clip: clip.id, motion: next }]));
  };
  const estimations: { value: EstimationChoice; label: string }[] = [
    { value: PROJECT, label: labels['Project Settings'] }, ...MOTION_ESTIMATIONS.map(each => ({ value: each, label: labels[ESTIMATION_WORDS[each]] })),
  ];
  const ranges: { value: RangeChoice; label: string }[] = [
    { value: PROJECT, label: labels['Project Settings'] }, ...MOTION_RANGES.map(each => ({ value: each, label: labels[RANGE_WORDS[each]] })),
  ];
  const flowing = clip.retime_process === 'optical_flow';
  return <section className="inspector-ai picture-ai-section" aria-label={labels['Motion Estimation']} data-clip={clip.id} data-test="motion-section">
    <h3 className="inspector-section">{words.label.studio.inspector.retimeProcesses.optical_flow}</h3>
    <ChoiceField<EstimationChoice> name="motion-estimation" label={labels['Motion Estimation']} value={motion?.estimation ?? PROJECT} options={estimations}
      onCommit={chosen => send({ estimation: chosen === PROJECT ? null : chosen })} />
    <ChoiceField<RangeChoice> name="motion-range" label={labels['Motion Range']} value={motion?.range ?? PROJECT} options={ranges}
      onCommit={chosen => send({ range: chosen === PROJECT ? null : chosen })} />
    {!flowing && <p className="caption picture-ai-hint" data-test="motion-not-flow">
      {said['Motion Estimation and Motion Range are used where the Retime Process is Optical Flow.']}
    </p>}
    {warped && <>
      <p className="caption picture-ai-hint" data-test="motion-speed-warp">
        {said['Until Speed Warp has made a frame, the viewer shows the frame of optical flow in its place.']}
      </p>
      <ModelNotice standing={standingOf(models, SPEED_WARP_MODEL)} ctx={ctx} />
      <JobLines jobs={jobsOf(ctx, { timeline: timeline.id, clip: clip.id }, 'speed_warp')} ctx={ctx} />
    </>}
  </section>;
}

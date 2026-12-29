import { useSetting } from './useSetting';
import { useContext, useId } from 'react';
import { useWords } from '../../../app/locale';
import type { Op, Timeline, Transition } from '../../engine';
import { useAiContext, type AiBridge } from '../../ai/context';
import type { SmoothMode } from '../../videoAiModel';
import { ChoiceField, FieldsLocked } from '../fields';
import { SPEED_WARP_MODEL, sameSmooth, smoothOf, smoothWith, standingOf } from './picture';
import { JobLines, ModelNotice, jobsOf, useAiModels } from './PictureParts';

/** What the transition's panel of the inspector gives the section of a Smooth Cut. */
export interface SmoothCutSectionProps {
  bridge: AiBridge;
  session: number;
  revision: number;
  /** The timeline as the copy has it, and the Smooth Cut chosen on it. */
  timeline: Timeline;
  transition: Transition;
  /** Send operations as one transaction: whether the engine took it. */
  onApply(ops: Op[]): Promise<boolean>;
  onProblem(problem: string): void;
}

/** The modes of a Smooth Cut, as its menu lists them. */
const MODES: readonly SmoothMode[] = ['faster', 'better'];

/**
 * The section of a Smooth Cut in the transition's panel of the inspector (spec of the video AI round, §3.7, §10.3, §17.6; Reference
 * Manual 20, pp. 619–622, 1027), under its kind, length and alignment: Mode, Faster (a morph between the last picture before the cut
 * and the first after it) or Better (the default, which keeps the motion of what is filmed), and Speed Warp (on by default: the
 * in-betweens made by a model; off, by optical flow as they are drawn). Each change is one `set_transition {smooth}`; settings that
 * are those of a Smooth Cut that sets none (Better, by Speed Warp) are taken away (`smooth: null`), as the engine reads such a one so.
 *
 * With Speed Warp on, it says that its model is missing where it is, and how far a job of the Smooth Cuts of the timeline has come.
 */
export function SmoothCutSection({ bridge, session, timeline, transition, onApply }: SmoothCutSectionProps) {
  const words = useWords();
  const labels = words.label.studio.pictureAi;
  const said = words.hint.studio.pictureAi;
  const ctx = useAiContext();
  const id = useId();
  const locked = useContext(FieldsLocked);
  const [smooth, give] = useSetting(session + '/' + transition.id, transition.smooth ?? null);
  const settings = smoothOf({ smooth: smooth ?? undefined });
  const models = useAiModels(bridge, session, settings.speed_warp);
  const send = (change: { mode?: SmoothMode; speed_warp?: boolean }) => {
    const next = smoothWith(settings, change);
    if (sameSmooth(smooth, next)) return;
    give(next, onApply([{ op: 'set_transition', timeline: timeline.id, id: transition.id, smooth: next }]));
  };
  return <section className="inspector-ai picture-ai-section" aria-label={words.label.studio.timeline.smooth_cut} data-transition={transition.id}
    data-test="smooth-cut-section">
    <ChoiceField<SmoothMode> name="smooth-mode" label={labels.Mode} value={settings.mode}
      options={MODES.map(mode => ({ value: mode, label: mode === 'faster' ? labels.Faster : labels.Better }))} onCommit={mode => send({ mode })} />
    <div className="inspector-row inspector-flag" data-field="smooth-speed-warp">
      <label htmlFor={`${id}-speed-warp`} className="inspector-label">{labels['Speed Warp']}</label>
      <span className="inspector-value">
        <input id={`${id}-speed-warp`} type="checkbox" checked={settings.speed_warp} disabled={locked}
          onChange={event => send({ speed_warp: event.target.checked })} data-test="smooth-speed-warp" />
      </span>
    </div>
    <p className="caption picture-ai-hint">
      {said['Faster morphs between the last picture before the cut and the first after it; Better keeps the motion of what is filmed.']}
    </p>
    {!settings.speed_warp && <p className="caption picture-ai-hint" data-test="smooth-by-flow">
      {said['Off, the frames of the Smooth Cut are made by optical flow as they are drawn.']}
    </p>}
    <p className="caption picture-ai-hint">{said['Smooth Cut works best when it is short: two to six frames.']}</p>
    {settings.speed_warp && <>
      <ModelNotice standing={standingOf(models, SPEED_WARP_MODEL)} ctx={ctx} />
      <JobLines jobs={jobsOf(ctx, { timeline: timeline.id }, 'smooth_cut')} ctx={ctx} />
    </>}
  </section>;
}

import { useSetting } from './useSetting';
import { useContext, useId, type ReactNode } from 'react';
import { useWords } from '../../../app/locale';
import { useAiContext, type AiClipProps } from '../../ai/context';
import { ChoiceField, FieldsLocked, NumberField } from '../fields';
import {
  FACTORS, FACTOR_WORDS, LEVELS, SUPER_SCALE_MODEL, isCameraRaw, mediaOfClip, moving, nearestLevel, sameSuperScale, standingOf, superScaleWith,
  type ScaleChange,
} from './picture';
import { JobLines, ModelNotice, ProcessorWarning, jobsOf, useAiModels } from './PictureParts';

/** What the menu of Super Scale says of media that has none: None. */
const NONE = 'none';
type FactorChoice = '2' | '3' | '4' | typeof NONE;

/**
 * Super Scale of the media of a clip, in the inspector's Video tab as Clip Attributes > Video has it (spec of the video AI round, §3.6,
 * §10.4, §17.6; Reference Manual 20, pp. 286, 428–429): None, 2x, 3x or 4x; Enhanced; and Sharpness and Noise Reduction, Low, Medium
 * or High, or any share of them with Enhanced. Each change is one `set_media_ai {super_scale}` of the media, which every clip of it
 * takes. A new Super Scale is of Medium Sharpness and Noise Reduction, and a level taken off Enhanced goes to the nearest fixed one.
 *
 * The engine makes the file of Super Scale by itself while the user is there and idle, or for an export: until it is made the viewer
 * scales the picture as it scales any, which the section says, with how far a job of Super Scale of the media has come, that its
 * model is missing where it is, and that on the processor it takes minutes for each second of the clip. Camera raw is not scaled:
 * the section says so in place of its fields. Nothing is shown of a clip that is not of media of a moving picture.
 */
export function SuperScaleSection(props: AiClipProps) {
  const media = mediaOfClip(props.project, props.clip);
  return media === null ? null : <ClipAttributesSuperScale bridge={props.bridge} session={props.session} project={props.project}
    media={media} clipId={props.clip.id} onApply={props.onApply} />;
}

export function ClipAttributesSuperScale({ bridge, session, project, media, clipId, onApply }: Pick<AiClipProps, 'bridge' | 'session' | 'project' | 'onApply'> & {
  media: import('../../engine').Media; clipId?: string;
}) {
  const words = useWords();
  const labels = words.label.studio.pictureAi;
  const said = words.hint.studio.pictureAi;
  const ctx = useAiContext();
  const id = useId();
  const locked = useContext(FieldsLocked);
  const shown = media !== null && moving(media);
  const raw = media !== null && isCameraRaw(media);
  const [scale, give] = useSetting(session + '/' + media.id, media.ai?.super_scale ?? null);
  const models = useAiModels(bridge, session, shown && !raw && scale !== null);
  if (media === null || !shown) return null;

  const section = (body: ReactNode) => <section className="inspector-ai picture-ai-section" aria-label={labels['Super Scale']} data-clip={clipId}
    data-media={media.id} data-test="super-scale-section">
    <h3 className="inspector-section">{labels['Super Scale']}</h3>
    {body}
  </section>;
  if (raw) return section(<p className="caption picture-ai-hint" data-test="super-scale-raw">{said['Camera raw is not scaled by Super Scale.']}</p>);

  const send = (change: ScaleChange) => {
    const next = superScaleWith(scale, change);
    if (sameSuperScale(scale, next)) return;
    give(next, onApply([{ op: 'set_media_ai', id: media.id, super_scale: next }]));
  };
  const factors: { value: FactorChoice; label: string }[] = [
    { value: NONE, label: labels.None }, ...FACTORS.map(factor => ({ value: String(factor) as FactorChoice, label: labels[FACTOR_WORDS[factor]] })),
  ];
  const levels = LEVELS.map(each => ({ value: String(each.value), label: labels[each.label] }));
  const enhanced = scale?.enhanced === true;
  /** Sharpness or Noise Reduction: a share with Enhanced, else one of the three levels. */
  const level = (key: 'sharpness' | 'noise', name: string, label: string) => {
    if (scale === null) return null;
    const set = (value: number) => send(key === 'sharpness' ? { sharpness: value } : { noise: value });
    return enhanced
      ? <NumberField name={name} label={label} value={scale[key]} fallback={0.5} min={0} max={1} digits={2} scrub={0.005}
        slider={{ min: 0, max: 1, step: 0.01 }} onCommit={set} />
      : <ChoiceField name={name} label={label} value={String(nearestLevel(scale[key]))} options={levels} onCommit={value => set(Number(value))} />;
  };
  const outputOnly = scale === null && project.ai?.output_super_scale !== undefined;
  const jobs = jobsOf(ctx, { media: media.id }, 'super_scale');
  // The viewer scales the picture itself while no file is made, or while a job makes one anew (the file of other settings is not read).
  const pending = media.ai?.scaled === undefined || jobs.some(job => job.outcome === null);
  return section(<>
    <ChoiceField<FactorChoice> name="super-scale" label={labels['Super Scale']} value={scale === null ? NONE : String(scale.factor) as FactorChoice}
      options={factors} onCommit={chosen => send({ factor: chosen === NONE ? null : Number(chosen) })} />
    <div className="inspector-row inspector-flag" data-field="super-scale-enhanced">
      <label htmlFor={`${id}-enhanced`} className="inspector-label">{labels.Enhanced}</label>
      <span className="inspector-value">
        <input id={`${id}-enhanced`} type="checkbox" checked={enhanced} disabled={locked || scale === null}
          onChange={event => send({ enhanced: event.target.checked })} data-test="super-scale-enhanced" />
      </span>
    </div>
    {level('sharpness', 'super-scale-sharpness', labels.Sharpness)}
    {level('noise', 'super-scale-noise', labels['Noise Reduction'])}
    <p className="caption picture-ai-hint">{said['Super Scale is set on the media: every clip of it is scaled.']}</p>
    {outputOnly && <p className="caption picture-ai-hint" data-test="super-scale-output">
      {said["The project's Output Scaling gives Super Scale to media that sets none of its own."]}
    </p>}
    {scale !== null && <>
      {pending && <p className="caption picture-ai-hint" data-test="super-scale-pending">
        {said['Until the file of Super Scale is made, the viewer scales the picture as it scales any.']}
      </p>}
      <ModelNotice standing={standingOf(models, SUPER_SCALE_MODEL)} ctx={ctx} />
      <ProcessorWarning standing={standingOf(models, SUPER_SCALE_MODEL)} />
      {ctx && scale !== null && <button type="button" className="btn" disabled={locked || jobs.some(job => !job.own && job.outcome === null)}
        onClick={() => { void ctx.jobs.ask({ kind: 'super_scale', media: media.id }); }}>{labels['Generate now']}</button>}
      <JobLines jobs={jobs} ctx={ctx} />
    </>}
  </>);
}

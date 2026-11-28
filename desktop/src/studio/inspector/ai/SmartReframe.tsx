import { useContext, useEffect, useId, useState } from 'react';
import { Crosshair, Download } from 'lucide-react';
import { useWords } from '../../../app/locale';
import type { EditAiSentence } from '../../../messages/editAi';
import { REFRAME_FINDERS, reframeJob, useAskedJob, useInstalledModels, type ReframeObject } from '../../ai/actions/editTools';
import { useAiContext, type AiClipProps } from '../../ai/context';
import { jobStageLabel, reasonHint } from '../../ai/reasons';
import { keyClockOf } from '../../color/keyFrames';
import { mediaOf } from '../clipKeys';
import { FieldsLocked } from '../fields';
import {
  FIRST_BOX, changeReframeBox, hasTimelineShape, isBoxOf, reframeBoxState, setReframeBox, uprightSize, useReframeBoxState, type BoxKey, type BoxView,
} from './reframeBox';
import '../../ai/editAi.css';

/** What Smart Reframe frames: the subject that it finds itself (Auto), or the box drawn around it (Reference Point). */
type ObjectOfInterest = 'auto' | 'reference';

/** What the section says of a box that the viewer is to show, by what the viewer tells of it. */
const BOX_SAID: Readonly<Record<BoxView, EditAiSentence>> = {
  shown: 'Drag the box around the subject on the viewer, then choose Reframe.',
  off_clip: 'Move the playhead onto this clip to place the box.',
  covered: 'Turn the Transform controls off to place the box.',
  playing: 'The box shows again once the timeline stops.',
  hidden: 'The timeline viewer cannot show the box now.',
};

/** Whether a job of Smart Reframe that is done keyed a clip, by the clips that its result names; none where it names none. */
export function keyedBy(result: unknown, clip: string): boolean | null {
  const clips = result !== null && typeof result === 'object' ? (result as { clips?: unknown }).clips : undefined;
  return Array.isArray(clips) ? clips.includes(clip) : null;
}

/**
 * Smart Reframe in the Video tab of the Inspector (spec of the video AI round, §13.6 and §17.6; Reference Manual 20, pp. 599 and
 * 811–812), on the one clip of picture chosen: the Object of Interest, Auto (the subject that the job finds) or Reference Point (a
 * box drawn around it on the viewer of the Edit page), and Reframe, which asks the job `reframe` of the clip.
 *
 * - With Reference Point the box of the page is the clip's (`reframeBox.ts`): it begins in the middle of the picture, shown on the
 *   viewer at once; the target button beside the choice shows it and puts it away, as Resolve's sets the Viewer mode to Smart
 *   Reframe; what the viewer can do of it is said under the choice. Reframe asks the job with the box and the source frame of the
 *   picture it was placed on (the clip's first where it was placed on none). Without a viewer that can show the box (the Cut page),
 *   only Auto is offered. Another clip chosen, or the section put away, takes the box from the viewer.
 * - Auto needs one of the models that find the subject: where `ai.models` says none of them is there, the section says so above
 *   Reframe, with Download, which opens the AI models panel.
 * - A clip whose picture has the shape of the timeline is not moved by reframing: the section says so, and Reframe is off. So it is
 *   for a clip on a locked track, and while the job of the section waits or runs, which the section shows with its stage, how far
 *   it has come and Cancel; one that failed says why, and one that left the clip as it was says that.
 * - A clip of a title, of a colour, of another timeline or of a still has no moving picture to follow: the section says so.
 */
export function SmartReframe({ bridge, session, project, timeline, clip }: AiClipProps) {
  const words = useWords();
  const labels = words.label.studio.editAi;
  const hints = words.hint.studio.editAi;
  const jobLabels = words.label.studio.videoAi;
  const jobHints = words.hint.studio.videoAi;
  const ai = useAiContext();
  const locked = useContext(FieldsLocked);
  const id = useId();
  const media = mediaOf(clip, project.media);
  const video = media?.facts.video;
  const moving = video !== undefined && video !== null && video.still !== true;
  const upright = media === undefined ? null : uprightSize(media);
  const whole = upright !== null && hasTimelineShape([timeline.width, timeline.height], upright);
  const key: BoxKey = { session, timeline: timeline.id, clip: clip.id };
  const named = `${session}/${timeline.id}/${clip.id}`;
  // The choice is of the clip that it was made on: another clip begins with Auto.
  const [choice, setChoice] = useState<{ of: string; object: ObjectOfInterest }>({ of: named, object: 'auto' });
  const object: ObjectOfInterest = choice.of === named ? choice.object : 'auto';
  const store = useReframeBoxState();
  const box = isBoxOf(store.box, key) ? store.box : null;
  const viewer = store.viewers > 0;
  const installed = useInstalledModels(bridge, session);
  const finders = installed === null || REFRAME_FINDERS.some(model => installed.has(model));
  const asked = useAskedJob(ai);
  const job = asked.job;
  const running = asked.asking || (job !== null && job.outcome === null);

  // The box is of the clip that the section is on: another clip chosen, or the section put away, takes it from the viewer.
  useEffect(() => {
    const of: BoxKey = { session, timeline: timeline.id, clip: clip.id };
    return () => { if (isBoxOf(reframeBoxState().box, of)) setReframeBox(null); };
  }, [session, timeline.id, clip.id]);

  const choose = (next: ObjectOfInterest) => {
    setChoice({ of: named, object: next });
    if (next === 'reference') {
      if (box === null) setReframeBox({ ...key, box: FIRST_BOX, frame: null, shown: viewer });
    } else if (box !== null) setReframeBox(null);
  };
  const toggle = () => { if (box !== null) changeReframeBox(key, { shown: !box.shown }); };
  const reframe = () => {
    const framed: ReframeObject | null = object === 'auto' ? { auto: {} }
      : box === null ? null : { box: box.box, frame: box.frame ?? keyClockOf(clip, timeline.rate, media)(clip.start) };
    const wanted = framed === null ? null : reframeJob(timeline.id, [clip.id], framed);
    if (wanted !== null) asked.ask(wanted);
  };
  const off = locked || ai === null || !moving || whole || running || (object === 'reference' && box === null);
  const boxSaid: EditAiSentence | null = object !== 'reference' || box === null ? null
    : box.shown ? BOX_SAID[store.view] : 'Show the box on the viewer to place it around the subject.';

  return <div className="inspector-ai smart-reframe" data-section="smart-reframe" data-clip={clip.id} data-test="smart-reframe">
    <h3 className="inspector-section">{labels['Smart Reframe']}</h3>
    {!moving ? <p className="caption smart-reframe-line" data-test="smart-reframe-unusable">{hints['Smart Reframe works on clips of moving pictures.']}</p> : <>
      <div className="inspector-row" data-field="smart-reframe-object">
        <label htmlFor={`${id}-object`} className="inspector-label">{labels['Object of Interest']}</label>
        <span className="inspector-value smart-reframe-object">
          <select id={`${id}-object`} className="field inspector-select" value={object} disabled={locked || running}
            title={viewer ? undefined : hints['Reference Point needs the viewer of the Edit page.']}
            onChange={event => choose(event.target.value === 'reference' ? 'reference' : 'auto')} data-test="smart-reframe-object">
            <option value="auto">{labels.Auto}</option>
            <option value="reference" disabled={!viewer}>{labels['Reference Point']}</option>
          </select>
          {object === 'reference' && <button type="button" className="icon-btn" aria-pressed={box?.shown === true}
            aria-label={labels['Show the box on the viewer']} title={labels['Show the box on the viewer']} disabled={locked || box === null}
            onClick={toggle} data-test="smart-reframe-target"><Crosshair size={13} aria-hidden="true" /></button>}
        </span>
      </div>
      {whole && <p className="caption smart-reframe-line" role="note" data-test="smart-reframe-whole">
        {hints['The picture of this clip has the shape of the timeline: give the timeline another size to reframe it.']}
      </p>}
      {object === 'auto' && !finders && <p className="caption smart-reframe-line" role="note" data-test="smart-reframe-models">
        {hints['None of the models that find the subject is installed.']}
        <button type="button" className="btn btn-quiet" onClick={() => ai?.openSettings('ai')} data-test="smart-reframe-download">
          <Download size={13} aria-hidden="true" />{words.label.studio.photoAi.Download}
        </button>
      </p>}
      {boxSaid !== null && <p className="caption smart-reframe-line" data-view={box?.shown === true ? store.view : 'off'} data-test="smart-reframe-box">
        {hints[boxSaid]}
      </p>}
      <div className="smart-reframe-actions">
        <button type="button" className="btn btn-quiet" disabled={off} onClick={reframe} data-test="smart-reframe-run">{labels.Reframe}</button>
        {job !== null && job.outcome === null && <>
          <span className="caption" data-test="smart-reframe-stage">{jobLabels[jobStageLabel(job.stage)]}</span>
          <progress max={1} value={job.share} aria-label={labels['Smart Reframe']} data-test="smart-reframe-progress" />
          <button type="button" className="btn btn-quiet" disabled={job.cancelling} onClick={() => ai?.jobs.cancel(job.job)}
            data-test="smart-reframe-cancel">{jobLabels.Cancel}</button>
        </>}
      </div>
      {job !== null && job.outcome === 'failed' && <p className="caption smart-reframe-line" role="alert" title={job.message} data-test="smart-reframe-failed">
        {jobHints[reasonHint(job.reason)]}
      </p>}
      {job !== null && job.outcome === 'done' && keyedBy(job.result, clip.id) === false && <p className="caption smart-reframe-line" role="status"
        data-test="smart-reframe-left">{hints['This clip has the shape of the timeline already, so it was left as it is.']}</p>}
    </>}
  </div>;
}

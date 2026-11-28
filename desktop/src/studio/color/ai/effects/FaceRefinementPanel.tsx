import type { EffectPanelProps } from './parts';

/**
 * The props of the panel of Face Refinement, as the Effects palette gives them (`EffectPanelProps<'face_refinement'>` of `./parts`,
 * fixed by V3-10):
 *
 * - `edit: NodeEdit`: the current node's editing; a control sends its change as `edit.commit(effectEdit(path, value))` (one step),
 *   or a number dragged as `edit.preview(…)` and then `edit.commit(…)` (one gesture), `effectEdit` of `./settings` (a group of
 *   numbers, `texture` or `eyes`, is sent whole with one of them changed: `ListNumberRow`);
 * - `effect: EffectOf<'face_refinement'>`: the node's Face Refinement as it holds it, read whole by `fullFaceRefinement`;
 * - `place: EffectPlace | null`: where the node is (`place.target`, which `face_track {target, direction, frame}` takes; the
 *   timeline and the clip, which `face.detect {timeline, clip, frame}` takes; the source frame at the playhead, `place.frame`);
 *   null where the palette was not told, and then nothing is asked of the engine of it;
 * - `bridge: AiBridge` and `session: number`: the engine of the session (`face.detect`, `video.series {job}` of the `face` series);
 * - `ctx: AiContext | null`: the AI context of the studio, whose `jobs` ask the tracking; null outside the studio;
 * - `disabled: boolean`: the controls take no change (the node's grade is not of a clip).
 *
 * `./parts` has the rows of the controls (`Group`, `NumberRow`, `ListNumberRow`, `SwitchRow`, `ChoiceRow`, `SelectRow`), the
 * models line (`ModelsWanted`) and the runs of a series; `./settings` the settings of a new one (`newFaceRefinement`).
 */
export type FaceRefinementPanelProps = EffectPanelProps<'face_refinement'>;

/**
 * The panel of Face Refinement in the Effects palette (video spec §16.2, §17.6; Reference Manual 20, pp. 3535–3542): a placeholder
 * that V4-02 rewrites whole, with Detect Faces in Frame, the face picked on the viewer, the tracking buttons and its groups, keeping
 * the props above.
 */
export function FaceRefinementPanel({ effect }: FaceRefinementPanelProps) {
  return <div className="effects-panel" data-kind={effect.kind} data-test="face-refinement-panel" />;
}

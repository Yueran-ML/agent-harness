import type { EffectPanelProps } from './parts';

/**
 * The props of the panel of Object Removal, as the Effects palette gives them (`EffectPanelProps<'object_removal'>` of `./parts`,
 * fixed by V3-10):
 *
 * - `edit: NodeEdit`: the current node's editing; a control sends its change as `edit.commit(effectEdit(path, value))` (one step),
 *   or a number dragged as `edit.preview(…)` and then `edit.commit(…)` (one gesture), `effectEdit` of `./settings`;
 * - `effect: EffectOf<'object_removal'>`: the node's Object Removal as it holds it, read whole by `fullObjectRemoval`;
 * - `place: EffectPlace | null`: where the node is (`place.target`, which `object_removal {target}` takes; the timeline, the clip,
 *   its media, the source frames that the clip shows and the one at the playhead, which an External clean plate takes); null where
 *   the palette was not told, and then nothing is asked of the engine of it;
 * - `bridge: AiBridge` and `session: number`: the engine of the session (`video.series {job}` of the `fill` series);
 * - `ctx: AiContext | null`: the AI context of the studio, whose `jobs` ask Scene Analysis; null outside the studio;
 * - `disabled: boolean`: the controls take no change (the node's grade is not of a clip).
 *
 * `./parts` has the rows of the controls (`Group`, `NumberRow`, `SwitchRow`, `ChoiceRow`, `SelectRow`), the models line
 * (`ModelsWanted`) and the runs of a series; `./settings` the settings of a new one (`newObjectRemoval`).
 */
export type ObjectRemovalPanelProps = EffectPanelProps<'object_removal'>;

/**
 * The panel of Object Removal in the Effects palette (video spec §16.1, §17.6; Reference Manual 20, pp. 3567–3569): a placeholder
 * that V4-02 rewrites whole, with Scene Analysis and every control of the effect, keeping the props above.
 */
export function ObjectRemovalPanel({ effect }: ObjectRemovalPanelProps) {
  return <div className="effects-panel" data-kind={effect.kind} data-test="object-removal-panel" />;
}

import { useWords } from '../../../../app/locale';
import type { ColorAiLabel } from '../../../../messages/colorAi';
import type { Blanking, Quality } from '../../../videoAiModel';
import { Analysis, ChoiceRow, Group, ListNumberRow, ModelsWanted, NumberRow, SelectRow, SwitchRow, type EffectPanelProps } from './parts';
import { CROP_NUMBER, DEPTH_NUMBERS, ISOLATE_NUMBERS, LEVEL_GAP, effectEdit, fullDepthMap, newIsolate } from './settings';

/** The qualities of the models, by their names. */
export const QUALITIES: readonly (readonly [Quality, ColorAiLabel])[] = [['faster', 'Faster'], ['better', 'Better']];
/** The Blanking Regions, by their names in DaVinci Resolve's order (p. 3533). */
export const BLANKINGS: readonly (readonly [Blanking, ColorAiLabel])[] = [
  ['entire', 'Process Entire Frame'], ['automatic', 'Handle Automatically'], ['automatic_crop', 'Auto + Extra Crop'], ['manual', 'Manual Cropping'],
];
/** The sides of the crop, in the order of `crop`: left, right, top and bottom. */
const CROP_SIDES: readonly ColorAiLabel[] = ['Crop Left', 'Crop Right', 'Crop Top', 'Crop Bottom'];

/** Whether the Blanking Regions crop the picture: Auto + Extra Crop and Manual Cropping take the four sides. */
export const cropsWith = (blanking: Blanking): boolean => blanking === 'automatic_crop' || blanking === 'manual';

/**
 * The panel of a Depth Map in the Effects palette (Reference Manual 20, pp. 3531–3534; video spec §3.9, §14.3), every setting of
 * the effect in DaVinci Resolve's groups:
 *
 * - Main Controls: Quality (Faster, Better), Depth Map Preview, Invert;
 * - Resulting Map Adjustment: Far Limit and Near Limit (Near above Far: each control stops short of the other), Gamma;
 * - Isolate Specific Depth: Isolation, which turns it on (the band about the middle depth) or off, and Target Depth, Tolerance and
 *   Softness while it is on;
 * - Map Finesse: Post Filter, Contract/Expand, Blur;
 * - Advanced Options: Blanking Regions, and the four sides of the crop with Auto + Extra Crop and Manual Cropping;
 *
 * and beneath them the analysis of the depth (`Analysis`): what is analysed of the clip, and Generate. Its numbers drag as one
 * gesture each (a double click on a name puts its value as a new effect has it back); its switches and choices are a step each.
 */
export function DepthMapPanel({ edit, effect, place, bridge, session, ctx, disabled }: EffectPanelProps<'depth_map'>) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const depth = fullDepthMap(effect);
  const put = (path: string, value: unknown) => edit.commit(effectEdit(path, value));
  const isolate = depth.isolate ?? null;
  return <div className="effects-panel" data-kind="depth_map" data-test="depth-map-panel">
    <ModelsWanted effect={effect} bridge={bridge} session={session} ctx={ctx} />
    <Group title={labels['Main Controls']} test="depth-main">
      <ChoiceRow name={labels.Quality} value={depth.quality} choices={QUALITIES.map(([each, name]) => [each, labels[name]] as const)}
        disabled={disabled} onChange={quality => put('quality', quality)} test="depth-quality" />
      <SwitchRow name={labels['Depth Map Preview']} checked={depth.preview} disabled={disabled} onChange={on => put('preview', on)} test="depth-preview" />
      <SwitchRow name={labels.Invert} checked={depth.invert} disabled={disabled} onChange={on => put('invert', on)} test="depth-invert" />
    </Group>
    <Group title={labels['Resulting Map Adjustment']} test="depth-levels">
      <NumberRow edit={edit} path="far" name={labels['Far Limit']} spec={DEPTH_NUMBERS.far} value={depth.far} disabled={disabled}
        high={Math.max(DEPTH_NUMBERS.far.low, depth.near - LEVEL_GAP)} />
      <NumberRow edit={edit} path="near" name={labels['Near Limit']} spec={DEPTH_NUMBERS.near} value={depth.near} disabled={disabled}
        low={Math.min(DEPTH_NUMBERS.near.high, depth.far + LEVEL_GAP)} />
      <NumberRow edit={edit} path="gamma" name={labels.Gamma} spec={DEPTH_NUMBERS.gamma} value={depth.gamma} disabled={disabled} />
    </Group>
    <Group title={labels['Isolate Specific Depth']} test="depth-isolate">
      <SwitchRow name={labels.Isolation} checked={isolate !== null} disabled={disabled} onChange={on => put('isolate', on ? newIsolate() : null)}
        test="depth-isolation" />
      {isolate !== null && <>
        <NumberRow edit={edit} path="isolate.target" name={labels['Target Depth']} spec={ISOLATE_NUMBERS.target} value={isolate.target} disabled={disabled} />
        <NumberRow edit={edit} path="isolate.tolerance" name={labels.Tolerance} spec={ISOLATE_NUMBERS.tolerance} value={isolate.tolerance} disabled={disabled} />
        <NumberRow edit={edit} path="isolate.softness" name={labels.Softness} spec={ISOLATE_NUMBERS.softness} value={isolate.softness} disabled={disabled} />
      </>}
    </Group>
    <Group title={labels['Map Finesse']} test="depth-finesse">
      <NumberRow edit={edit} path="post_filter" name={labels['Post Filter']} spec={DEPTH_NUMBERS.post_filter} value={depth.post_filter} disabled={disabled} />
      <NumberRow edit={edit} path="contract" name={labels['Contract/Expand']} spec={DEPTH_NUMBERS.contract} value={depth.contract} disabled={disabled} />
      <NumberRow edit={edit} path="blur" name={labels.Blur} spec={DEPTH_NUMBERS.blur} value={depth.blur} disabled={disabled} />
    </Group>
    <Group title={labels['Advanced Options']} test="depth-advanced">
      <SelectRow name={labels['Blanking Regions']} value={depth.blanking} choices={BLANKINGS.map(([each, name]) => [each, labels[name]] as const)}
        disabled={disabled} onChange={blanking => put('blanking', blanking)} test="depth-blanking" />
      {cropsWith(depth.blanking) && CROP_SIDES.map((side, index) => <ListNumberRow key={side} edit={edit} path="crop" index={index}
        values={depth.crop} name={labels[side]} spec={CROP_NUMBER} disabled={disabled} />)}
    </Group>
    <Analysis effect={effect} place={place} edit={edit} bridge={bridge} session={session} ctx={ctx} />
  </div>;
}

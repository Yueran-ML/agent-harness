import { useWords } from '../../../../app/locale';
import type { ColorAiLabel } from '../../../../messages/colorAi';
import type { LightKind, Relight, SurfaceSource } from '../../../videoAiModel';
import { QUALITIES } from './DepthMapPanel';
import { Analysis, ChoiceRow, Group, ListNumberRow, ModelsWanted, NumberRow, SwitchRow, type EffectPanelProps } from './parts';
import { POSITION_NUMBERS, RELIGHT_NUMBERS, TARGET_NUMBERS, effectEdit, fullRelight } from './settings';

/** Where the surface map comes from, by its name: the model of surfaces (of the depth with Faster), or the depth always. */
export const SURFACES: readonly (readonly [SurfaceSource, ColorAiLabel])[] = [['internal', 'Use Internal'], ['depth', 'From Depth']];
/** The kinds of light, by their names (p. 3544). */
export const LIGHTS: readonly (readonly [LightKind, ColorAiLabel])[] = [['directional', 'Directional'], ['point', 'Point Source'], ['spot', 'Spotlight']];
/** Light Source X, Y and Z, in the order of `position`. */
const POSITION_NAMES: readonly ColorAiLabel[] = ['Light Source X', 'Light Source Y', 'Light Source Z'];
/** Spot Target X and Y, in the order of `target`. */
const TARGET_NAMES: readonly ColorAiLabel[] = ['Spot Target X', 'Spot Target Y'];

/** The numbers of a Relight that a group shows, by their names in it. */
type RelightNumber = keyof typeof RELIGHT_NUMBERS;
const DIFFUSE: readonly (readonly [RelightNumber, ColorAiLabel])[] = [
  ['diffuse_brightness', 'Brightness'], ['diffuse_softness', 'Softness'], ['falloff', 'Distance Falloff'],
];
const LIGHT: readonly (readonly [RelightNumber, ColorAiLabel])[] = [['brightness', 'Brightness'], ['reach', 'Reach'], ['contrast', 'Contrast']];
const SURFACE: readonly (readonly [RelightNumber, ColorAiLabel])[] = [
  ['glossiness', 'Glossiness'], ['specularity', 'Specularity'], ['shadow_softness', 'Shadow Softness'],
];
const SPOT: readonly (readonly [RelightNumber, ColorAiLabel])[] = [['beam_angle', 'Beam Angle'], ['edge_softness', 'Edge Softness']];
const DIRECTION: readonly (readonly [RelightNumber, ColorAiLabel])[] = [['azimuth', 'Azimuth'], ['elevation', 'Elevation']];

/**
 * The panel of a Relight in the Effects palette (Reference Manual 20, pp. 3542–3549; video spec §3.9, §14.4), every setting of the
 * effect in DaVinci Resolve's groups:
 *
 * - Main Controls: Quality, Surface Map (Use Internal, or From Depth), Output Surface Map, and, while the node lights, the kind of
 *   light (Directional, Point Source, Spotlight) and Relighting Map Preview;
 * - Diffuse Reflection Properties (Brightness, Softness, Distance Falloff), Light Properties (Brightness, Reach, Contrast) and Surface
 *   Properties (Glossiness, Specularity, Shadow Softness);
 * - Spotlight (Beam Angle, Edge Softness) of a spot light alone;
 * - Light Position: Azimuth and Elevation of a directional light; of a point or a spot light, Source (or Spot) Follows FX Tracker,
 *   Light Source XYZ, and of a spot Spot Target XY.
 *
 * With Output Surface Map on, the node shows the surface map and lights nothing, so the controls of the light are not shown (p. 3543:
 * "the plugin goes into analysis-only mode and other options disappear"). Beneath them is the analysis: the surfaces, and the depth
 * where the light reads it. The light's on-screen controls of the viewer are not drawn here.
 */
export function RelightPanel({ edit, effect, place, bridge, session, ctx, disabled }: EffectPanelProps<'relight'>) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  const relight: Relight = fullRelight(effect);
  const put = (path: string, value: unknown) => edit.commit(effectEdit(path, value));
  const numbers = (rows: readonly (readonly [RelightNumber, ColorAiLabel])[]) => rows.map(([path, name]) => <NumberRow key={path} edit={edit}
    path={path} name={labels[name]} spec={RELIGHT_NUMBERS[path]} value={relight[path]} disabled={disabled} />);
  const lit = !relight.output_surface_map;
  const placed = relight.light !== 'directional';
  const spot = relight.light === 'spot';
  return <div className="effects-panel" data-kind="relight" data-light={relight.light} data-test="relight-panel">
    <ModelsWanted effect={effect} bridge={bridge} session={session} ctx={ctx} />
    <Group title={labels['Main Controls']} test="relight-main">
      <ChoiceRow name={labels.Quality} value={relight.quality} choices={QUALITIES.map(([each, name]) => [each, labels[name]] as const)}
        disabled={disabled} onChange={quality => put('quality', quality)} test="relight-quality" />
      <ChoiceRow name={labels['Surface Map']} value={relight.surface} choices={SURFACES.map(([each, name]) => [each, labels[name]] as const)}
        disabled={disabled} onChange={surface => put('surface', surface)} test="relight-surface" />
      <SwitchRow name={labels['Output Surface Map']} checked={relight.output_surface_map} disabled={disabled}
        onChange={on => put('output_surface_map', on)} test="relight-output" />
      {lit && <ChoiceRow name={labels['Light Type']} value={relight.light} choices={LIGHTS.map(([each, name]) => [each, labels[name]] as const)}
        disabled={disabled} onChange={light => put('light', light)} test="relight-light" />}
      {lit && <SwitchRow name={labels['Relighting Map Preview']} checked={relight.preview} disabled={disabled} onChange={on => put('preview', on)}
        test="relight-preview" />}
    </Group>
    {lit ? <>
      <p className="caption effects-note" data-test="relight-alpha">{hints['The light is the alpha of the node: its corrections are done through it.']}</p>
      <Group title={labels['Diffuse Reflection Properties']} test="relight-diffuse">{numbers(DIFFUSE)}</Group>
      <Group title={labels['Light Properties']} test="relight-light-properties">{numbers(LIGHT)}</Group>
      <Group title={labels['Surface Properties']} test="relight-surface-properties">{numbers(SURFACE)}</Group>
      {spot && <Group title={labels.Spotlight} test="relight-spot">{numbers(SPOT)}</Group>}
      <Group title={labels['Light Position']} test="relight-position">
        {placed ? <>
          <SwitchRow name={labels[spot ? 'Spot Follows FX Tracker' : 'Source Follows FX Tracker']} checked={relight.follows_tracker} disabled={disabled}
            onChange={on => put('follows_tracker', on)} test="relight-follows" />
          {POSITION_NAMES.map((name, index) => <ListNumberRow key={name} edit={edit} path="position" index={index} values={relight.position}
            name={labels[name]} spec={POSITION_NUMBERS[index]} disabled={disabled} />)}
          {spot && TARGET_NAMES.map((name, index) => <ListNumberRow key={name} edit={edit} path="target" index={index} values={relight.target}
            name={labels[name]} spec={TARGET_NUMBERS[index]} disabled={disabled} />)}
        </> : numbers(DIRECTION)}
      </Group>
    </> : <p className="caption effects-note" data-test="relight-output-note">
      {hints['With Output Surface Map on, the node shows the surface map and lights nothing.']}
    </p>}
    <Analysis effect={effect} place={place} edit={edit} bridge={bridge} session={session} ctx={ctx} />
  </div>;
}

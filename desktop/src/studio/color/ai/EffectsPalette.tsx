import { useState } from 'react';
import { Check, Trash2 } from 'lucide-react';
import { useWords } from '../../../app/locale';
import { useAiContext, type AiPaletteProps } from '../../ai/context';
import type { NodeEffect } from '../../videoAiModel';
import type { EditedNode } from '../useNodeEdit';
import { DepthMapPanel } from './effects/DepthMapPanel';
import { FaceRefinementPanel } from './effects/FaceRefinementPanel';
import { ObjectRemovalPanel } from './effects/ObjectRemovalPanel';
import type { EffectPanelProps } from './effects/parts';
import { RelightPanel } from './effects/RelightPanel';
import {
  EFFECT_ABOUT, EFFECT_CATEGORIES, EFFECT_NAMES, REMOVAL, categoryOf, choiceOf, effectOf, placeOf, type EffectKind,
} from './effects/settings';
import './effects/effects.css';

/** What the palette shows: the Library of the effects, or the Settings of the node's effect (p. 3420: "switch to the Library by clicking the Library button"). */
export type EffectsView = 'library' | 'settings';

/** The view chosen last, for the engine of a bridge: the palettes draw the palette anew as the playhead moves, and it keeps the view. */
const viewsChosen = new WeakMap<object, EffectsView>();

/** What the palettes give the Effects palette (`AiPaletteProps`), and the current node with where it is. */
export interface EffectsPaletteProps extends AiPaletteProps {
  /**
   * The current node and where it is, as the page gives the palettes (`edited` of `Palettes`): the grade that it is of, its clip and
   * the playhead, which the jobs of an effect and the palette's sentences of its grade and its clip need. Without it the library and
   * the settings work as ever, and the analysis says that it is not asked from here.
   */
  edited?: EditedNode | null;
}

/** What a panel of an effect is given, whatever its kind. */
type AnyPanelProps = Omit<EffectPanelProps<EffectKind>, 'effect'> & { effect: NodeEffect };

/** The panel of the node's effect, by its kind. */
function EffectPanel({ effect, ...given }: AnyPanelProps) {
  switch (effect.kind) {
    case 'depth_map': return <DepthMapPanel {...given} effect={effect} />;
    case 'relight': return <RelightPanel {...given} effect={effect} />;
    case 'object_removal': return <ObjectRemovalPanel {...given} effect={effect} />;
    case 'face_refinement': return <FaceRefinementPanel {...given} effect={effect} />;
  }
}

/**
 * The Library (pp. 3418–3421): the four effects of nodes under their categories of Resolve FX, each with what it does, the one that
 * the node holds marked. A click puts one on the node, in place of the one it holds (p. 3420: "the previous plugin will be
 * overwritten"); a node holds one effect (p. 3421).
 */
function Library({ effect, disabled, onPut }: { effect: NodeEffect | null; disabled: boolean; onPut: (kind: EffectKind) => void }) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  return <div className="effects-library" data-test="effects-library">
    <p className="caption" data-test="effects-library-hint">
      {hints[effect === null ? 'The node has no effect yet: choose one below.' : 'An effect chosen here takes the place of the one on the node.']}
    </p>
    {EFFECT_CATEGORIES.map(category => <section key={category.name} className="effects-category" aria-label={labels[category.name]}>
      <h4 className="overline">{labels[category.name]}</h4>
      <ul className="effects-items">
        {category.kinds.map((kind) => {
          const on = effect?.kind === kind;
          return <li key={kind}>
            <button type="button" className="color-effects-item" aria-pressed={on} disabled={disabled} onClick={() => onPut(kind)} data-effect={kind}
              data-test={`effects-item-${kind}`}>
              <span className="effects-item-name">{labels[EFFECT_NAMES[kind]]}</span>
              <span className="caption">{hints[EFFECT_ABOUT[kind]]}</span>
              {on && <span className="caption effects-item-on" data-test="effects-on-node"><Check size={11} aria-hidden="true" />{labels['On this node']}</span>}
            </button>
          </li>;
        })}
      </ul>
    </section>)}
    <p className="caption">{hints['A node holds one effect.']}</p>
  </div>;
}

/** The Settings of the node's effect: its name and category, the trash can that takes it away (p. 3420), and its panel. */
function Settings(props: AnyPanelProps) {
  const labels = useWords().label.studio.colorAi;
  const { effect, edit, disabled } = props;
  return <>
    <div className="effects-head" data-test="effects-head">
      <span className="effects-name" data-test="effects-name">{labels[EFFECT_NAMES[effect.kind]]}</span>
      <span className="caption">{labels[categoryOf(effect.kind)]}</span>
      <span className="color-gap" />
      <button type="button" className="icon-btn" aria-label={labels['Remove Effect']} title={labels['Remove Effect']} disabled={disabled}
        onClick={() => edit.commit(REMOVAL)} data-test="effects-remove"><Trash2 size={13} aria-hidden="true" /></button>
    </div>
    <EffectPanel {...props} />
  </>;
}

/**
 * The Effects palette of the Color page (video spec §17.6; Reference Manual 20, pp. 3418–3422), at the right of the palettes: the
 * Effects Library of the four effects of nodes (Depth Map, Face Refinement, Relight, Object Removal), one per node, and the Settings
 * of the current node's effect, its panel by its kind. An effect is put on the node, taken away and set by `set_node` of the node's
 * `effect`: a click of the library is one step (two where it takes the place of an effect of another kind: the one there is taken
 * away first, as a change of a node's settings is merged into what is there), and a number of a panel dragged is one gesture.
 *
 * Its sentences: a node of a grade that is not a clip's (a timeline's, a group's, a photo's) takes no effect, so the library and the
 * controls take no change there; and on a clip with a Fusion composition of its own the controls stay, and a sentence says that the
 * AI effects of the Color page do nothing on it and to use the Fusion page's node (§11.4).
 */
export function EffectsPalette({ edit, bridge, session, edited = null }: EffectsPaletteProps) {
  const words = useWords();
  const labels = words.label.studio.colorAi;
  const hints = words.hint.studio.colorAi;
  const ctx = useAiContext();
  const [chosen, setChosen] = useState<EffectsView>(() => viewsChosen.get(bridge) ?? 'settings');
  const choose = (view: EffectsView) => { viewsChosen.set(bridge, view); setChosen(view); };
  if (!edit.enabled) {
    return <div className="color-ai-palette effects-palette" data-test="effects-palette">
      <p className="caption color-empty" data-test="no-corrector">{words.hint.studio.colorPage.noCorrector}</p>
    </div>;
  }
  const effect = effectOf(edit.corrector);
  const level = edited?.target.level ?? null;
  const ofClip = level === null || level === 'clip';
  const place = placeOf(edited, ctx?.project ?? null);
  const view: EffectsView = effect === null ? 'library' : chosen;
  const put = (kind: EffectKind) => {
    for (const step of choiceOf(effect, kind)) edit.commit(step);
    choose('settings');
  };
  return <div className="color-ai-palette effects-palette" data-enabled data-view={view} data-test="effects-palette">
    <div className="color-palette-head">
      <span className="color-modes" role="radiogroup" aria-label={labels['Effects Library']}>
        <button type="button" role="radio" aria-checked={view === 'library'} className="color-mode" onClick={() => choose('library')}
          data-test="effects-view-library">{labels.Library}</button>
        <button type="button" role="radio" aria-checked={view === 'settings'} className="color-mode" disabled={effect === null}
          onClick={() => choose('settings')} data-test="effects-view-settings">{labels.Settings}</button>
      </span>
    </div>
    {!ofClip && <p className="caption effects-note" role="note" data-test="effects-not-clip">
      {hints['Effects of nodes work on the grade of a clip, not on that of a timeline, a group or a photo.']}
    </p>}
    {place?.composed === true && <p className="caption effects-note" role="note" data-test="effects-composed">
      {hints['This clip has a Fusion composition of its own, so the AI effects of the Color page do nothing on it: use the node of the Fusion page instead.']}
    </p>}
    {view === 'library' || effect === null
      ? <Library effect={effect} disabled={!ofClip} onPut={put} />
      : <Settings effect={effect} edit={edit} place={place} bridge={bridge} session={session} ctx={ctx} disabled={!ofClip} />}
  </div>;
}

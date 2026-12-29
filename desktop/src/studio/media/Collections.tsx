/**
 * The Collections of the media pool, below its bins (spec of the video AI round, §13.3, §17.1 and §17.6; Reference Manual 20,
 * pp. 413–416): the smart bins of the project, each made and edited by its rules (`people/SmartBinEditor.tsx`), and the automatic
 * collections that the Automatic Smart Bins of the Master Settings turn on: one for each named person, each category of sound held
 * (Dialogue, Effect, Music, Silence, Uncategorized) and each subcategory held. The engine works out the media of each
 * (`smart_bins.members`), asked again at each revision where the project has any; choosing one shows its media alone in the pool,
 * and it is told again as its media change, and let go where it is no more. Choosing it again shows the bins.
 *
 * The Collections also hold the question of Clear Classification (`people/asks.tsx`), which the pool's AI Tools ask.
 */
import { useRevisionQuery } from '../useRevisionQuery';
import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type SyntheticEvent } from 'react';
import { AudioLines, Filter, Plus, Tags, UserRound, type LucideIcon } from 'lucide-react';
import { useWords } from '../../app/locale';
import { deletingKey } from '../../app/system';
import { PEOPLE_SOUND_CATEGORIES, soundLabel } from '../../messages/people';
import { applyWith, type AiBridge } from '../ai/context';
import type { Menu } from '../color/ColorMenu';
import { CoveringMenu } from '../color/CoveringMenu';
import { callEngine, type Op, type Project } from '../engine';
import type { SmartBinsMembers } from '../videoAiEngine';
import type { SmartBin } from '../videoAiModel';
import { ClearClassificationAsk } from '../people/asks';
import { asksMembers, autoCollections, membersKey, membersOf, type AutoCollection, type AutoKind } from '../people/collections';
import { addBinOp, newBinName, setBinOps, type BinDraft } from '../people/rules';
import { SmartBinEditor } from '../people/SmartBinEditor';
import '../people/people.css';

/** What the media pool gives its Collections, below the bins. */
export interface CollectionsProps {
  bridge: AiBridge;
  session: number;
  revision: number;
  project: Project;
  /** The smart bin or automatic collection chosen (`smart_bins.members` names them), or null where the pool shows its bins. */
  chosen: string | null;
  /** Choose a collection with its media, which the pool then shows alone; or none (null, null), and the pool shows its bins again. */
  onChoose(id: string | null, members: ReadonlySet<string> | null): void;
  onProblem(problem: string): void;
}

const NO_BINS: readonly SmartBin[] = [];

/** The mark of each kind of automatic collection. */
const AUTO_ICONS: Readonly<Record<AutoKind, LucideIcon>> = { people: UserRound, sound: AudioLines, sound_label: Tags };

/** What the editor of smart bins is open on: a new smart bin, or one of the project's. */
type Editing = { kind: 'new' } | { kind: 'edit'; bin: SmartBin };

/** Keep what is done in a menu of the Collections to the menu: a portal's events reach the parts it is drawn in. */
const kept = (event: SyntheticEvent) => event.stopPropagation();

/** The members of the collections as the engine told them at a revision of a session, or nothing yet. */
function useMembers(bridge: AiBridge, session: number, revision: number, asks: boolean): { told: SmartBinsMembers | null; failed: boolean } {
  const [told, setTold] = useState<{ session: number; members: SmartBinsMembers } | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => { if (!asks || session <= 0) setFailed(false); }, [asks, session]);
  useRevisionQuery(bridge, session, asks && session > 0 ? 'members' : null, revision, async current => {
    try {
      const members = await callEngine(bridge, 'smart_bins.members', {}, { expectedSession: session });
      if (current()) { setTold({ session, members }); setFailed(false); }
    } catch { if (current()) setFailed(true); }
  });
  return { told: asks && told !== null && told.session === session ? told.members : null, failed: asks && failed };
}

/**
 * The Collections of the pool. Each collection is an option of a list: a click (or Enter or Space) chooses it, or puts it away
 * where it is chosen; a smart bin is edited by F2 or its right click, and deleted by Delete or its right click.
 */
export function Collections({ bridge, session, revision, project, chosen, onChoose, onProblem }: CollectionsProps) {
  const words = useWords();
  const labels = words.label.studio.people;
  const hints = words.hint.studio.people;
  const bins = project.ai?.smart_bins ?? NO_BINS;
  const asks = asksMembers(project);
  const { told, failed } = useMembers(bridge, session, revision, asks);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  const list = useRef<HTMLDivElement>(null);
  // The collection chosen follows its media: told again where they changed, let go where the project holds it no more.
  const choose = useRef(onChoose);
  choose.current = onChoose;
  const toldOf = useRef<{ id: string; key: string } | null>(null);
  useEffect(() => {
    if (chosen === null) {
      toldOf.current = null;
      return;
    }
    if (!asks) {
      toldOf.current = null;
      choose.current(null, null);
      return;
    }
    if (told === null) return;
    const media = membersOf(told, chosen);
    if (media === null) {
      toldOf.current = null;
      choose.current(null, null);
      return;
    }
    const key = membersKey(media);
    if (toldOf.current?.id === chosen && toldOf.current.key === key) return;
    toldOf.current = { id: chosen, key };
    choose.current(chosen, new Set(media));
  }, [chosen, told, asks]);

  const pick = (id: string) => {
    if (chosen === id) {
      toldOf.current = null;
      onChoose(null, null);
      return;
    }
    const media = membersOf(told, id);
    toldOf.current = media === null ? null : { id, key: membersKey(media) };
    onChoose(id, new Set(media ?? []));
  };
  const apply = (ops: Op[]) => applyWith(bridge, session, revision, ops, onProblem);
  const save = async (draft: BinDraft): Promise<boolean> => {
    if (editing === null) return false;
    const ops = editing.kind === 'new' ? [addBinOp(draft)] : setBinOps(editing.bin, draft);
    return ops.length === 0 ? true : apply(ops);
  };
  const remove = (bin: SmartBin) => {
    if (chosen === bin.id) {
      toldOf.current = null;
      onChoose(null, null);
    }
    void apply([{ op: 'remove_smart_bin', id: bin.id }]);
  };
  const binMenu = (bin: SmartBin, event: MouseEvent) => {
    event.preventDefault();
    setMenu({ x: event.clientX, y: event.clientY, label: bin.name, items: [
      { id: 'smart-bin-edit', label: labels['Edit Smart Bin'], keys: 'F2', run: () => setEditing({ kind: 'edit', bin }) },
      { id: 'smart-bin-delete', label: labels['Delete Smart Bin'], keys: deletingKey(), run: () => remove(bin) },
    ] });
  };
  /** The keys of an option: Enter and Space choose it, the arrows go from one to the next, F2 and Delete edit and delete a smart bin. */
  const keys = (id: string, bin: SmartBin | null) => (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      pick(id);
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const options = [...(list.current?.querySelectorAll<HTMLElement>('[role="option"]') ?? [])];
      const at = options.indexOf(event.currentTarget);
      options[Math.max(0, Math.min(options.length - 1, at + (event.key === 'ArrowDown' ? 1 : -1)))]?.focus();
    } else if (bin !== null && event.key === 'F2') {
      event.preventDefault();
      setEditing({ kind: 'edit', bin });
    } else if (bin !== null && (event.key === 'Delete' || event.key === 'Backspace')) {
      event.preventDefault();
      remove(bin);
    }
  };
  const auto = autoCollections(told);
  // The keyboard enters the list at the collection chosen, else at its first.
  const firstId = bins[0]?.id ?? auto.people[0]?.id ?? auto.sound[0]?.id ?? auto.sound_label[0]?.id ?? null;
  const entered = (id: string) => (chosen !== null ? chosen === id : firstId === id);
  const option = (id: string, name: string, Icon: LucideIcon, bin: SmartBin | null) => {
    const count = membersOf(told, id)?.length;
    return <div key={id} className="pool-bin pool-collection" role="option" aria-selected={chosen === id} tabIndex={entered(id) ? 0 : -1}
      data-collection={id} data-test="collection" title={name} onClick={() => pick(id)} onKeyDown={keys(id, bin)}
      onContextMenu={bin === null ? undefined : event => binMenu(bin, event)}>
      <Icon size={14} aria-hidden="true" />
      <span className="pool-bin-name">{name}</span>
      {count !== undefined && <span className="caption pool-collection-count" data-test="collection-count">{count}</span>}
    </div>;
  };
  const autoName = (each: AutoCollection) => (each.category === null ? each.name : labels[PEOPLE_SOUND_CATEGORIES[each.category]]);
  const group = (kind: AutoKind, heading: string) => (auto[kind].length === 0 ? null
    : <div role="group" aria-label={heading} className="pool-collection-group" data-group={kind} data-test="collection-group">
      <span className="caption pool-collection-heading">{heading}</span>
      {auto[kind].map(each => option(each.id, kind === 'sound_label' ? soundLabel(each.name, labels) : autoName(each), AUTO_ICONS[kind], null))}
    </div>);
  const empty = bins.length === 0 && auto.people.length + auto.sound.length + auto.sound_label.length === 0;
  return <section className="pool-collections" aria-label={labels.Collections} data-chosen={chosen ?? undefined} data-test="collections">
    <div className="pool-collections-head">
      <span className="overline" title={hints['Automatic collections of people and of sounds are made where Automatic Smart Bins are on in the Master Settings.']}>
        {labels.Collections}
      </span>
      <button type="button" className="icon-btn" aria-label={labels['New Smart Bin']} title={labels['New Smart Bin']} onClick={() => setEditing({ kind: 'new' })}
        data-test="new-smart-bin"><Plus size={14} aria-hidden="true" /></button>
    </div>
    <div ref={list} role="listbox" aria-label={labels.Collections} className="pool-collection-list">
      {bins.length > 0 && <div role="group" aria-label={labels['Smart Bins']} className="pool-collection-group" data-group="smart" data-test="collection-group">
        <span className="caption pool-collection-heading">{labels['Smart Bins']}</span>
        {bins.map(bin => option(bin.id, bin.name, Filter, bin))}
      </div>}
      {group('people', labels.People)}
      {group('sound', labels['Audio Category'])}
      {group('sound_label', labels['Audio Subcategory'])}
    </div>
    {empty && <p className="caption pool-collections-empty">{hints['Smart bins collect the media whose fields match their rules.']}</p>}
    {failed && <p className="caption people-problem" role="alert" data-test="collections-failed">{hints['The collections could not be worked out.']}</p>}
    {editing !== null && <SmartBinEditor bin={editing.kind === 'edit' ? editing.bin : null} name={newBinName(bins, labels['Smart Bin {n}'])}
      onSave={save} onClose={() => setEditing(null)} />}
    {menu !== null && <span className="pool-sound-menu" onClick={kept} onDoubleClick={kept} onContextMenu={kept} onKeyDown={kept} onPointerDown={kept}>
      <CoveringMenu menu={menu} onClose={() => setMenu(null)} />
    </span>}
    <ClearClassificationAsk />
  </section>;
}

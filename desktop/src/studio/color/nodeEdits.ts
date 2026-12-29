/**
 * What the node editor of the Color page asks of the engine, as DaVinci Resolve's node editor does
 * it (Reference Manual 20, Chapter 143, pp. 3308–3322; the interaction reference, §2 and §9.4):
 * which grade a level of the current clip is, the edits and operations of each command, and the
 * keys that ask for them. Pure, so that the editor, the page and the tests work from the same rules.
 *
 * Every command is one transaction, which one undo takes back (the one history of the engine).
 * The engine expands the edits (`add_serial` …) into the operations it broadcasts; the editor
 * sends operations itself only where no edit says what it wants (a link, a label, a mixer's inputs).
 */
import { redoesByY, type Key } from '../../app/keys';
import { onMac } from '../../app/system';
import {
  emptyGrade, sortLinks, type Clip, type Composite, type Corrector, type Grade, type GradeNode, type KeyInput, type Link, type LinkKind, type NodePos, type Op,
  type PowerWindow, type Target, type Timeline,
} from '../engine';
import type { GradeLevel } from './clips';
import { neutralCorrector } from './corrector';
import { newWindow, type WindowKind } from './windowEdits';

/** The edits of grades (PROTOCOL.md, "Grades", "Edits"): the engine works them out into operations. */
export type GradeEdit =
  // `windows`: the new corrector's Power Windows, in the same operation (Add Serial Node + CPW and the others, p. 3187).
  | { edit: 'add_serial'; grade: Target; node: string; windows?: PowerWindow[] }
  | { edit: 'add_serial_before' | 'add_parallel' | 'add_layer' | 'add_outside' | 'extract_node' | 'reset_node'; grade: Target; node: string }
  | { edit: 'append_node'; grade: Target }
  /** `keep_photo_node`: a photo of `to` keeps its own node of the Photo tab, the copy going after it without one (the Color page grading photos). */
  | { edit: 'copy_grade'; from: Target; to: Target[]; preserve_nodes?: number; keep_photo_node?: boolean }
  | { edit: 'append_node_graph'; from: Target; to: Target[] }
  | { edit: 'paste_node'; from: Target; from_node: string; to: Target; to_node: string }
  | { edit: 'collapse_group_grades'; timeline: string; clips: string[] };
/** What one transaction of the Color page sends. */
export type GradeChange = Op | GradeEdit;

/**
 * Why the editor sends nothing: a refusal of its own, in the words of the engine's (`hint.studio.edit`),
 * where it knows the engine would refuse.
 */
export interface Refused { refused: 'wrong_node' | 'missing' | 'node_locked' | 'photo_node' }
/** A command worked out: the changes of one transaction, or why there are none to send, or nothing to do. */
export type Worked = GradeChange[] | Refused | null;
export const isRefused = (worked: Worked): worked is Refused => worked !== null && !Array.isArray(worked);

/** The grade that a level names, for the current clip of a timeline (PROTOCOL.md, "Grades"). */
export function targetOf(level: GradeLevel, timeline: Timeline | null, clip: Clip | null): Target | null {
  if (timeline === null) return null;
  if (level === 'timeline') return { level: 'timeline', timeline: timeline.id };
  if (clip === null) return null;
  if (level === 'clip') return { level: 'clip', timeline: timeline.id, clip: clip.id };
  return clip.group === null ? null : { level, group: clip.group };
}

/** A corrector as the engine makes a new one: every setting at its default (PROTOCOL.md, "A grade"). */
export function newCorrector(): Corrector {
  return neutralCorrector();
}

/** A new input of a key mixer, as the engine makes one: Mask mode, gain 1 (pp. 3358–3363). */
const newKeyInput = (): KeyInput => ({ invert: false, matte: false, gain: 1, offset: 0 });

const nodeOf = (grade: Grade, id: string | null): GradeNode | undefined => (id === null ? undefined : grade.nodes.find(node => node.id === id));

/**
 * How a node is added (p. 3318): after the current one, before it, at the end, in parallel or as a
 * layer with it, or as its Outside node.
 */
export type AddHow = 'serial' | 'before' | 'append' | 'parallel' | 'layer' | 'outside';

const ADD_EDITS = { parallel: 'add_parallel', layer: 'add_layer', outside: 'add_outside' } as const;

/** The shapes that a node can be added with (p. 3187): Alt+C circular, Alt+Q linear, Alt+G polygonal, Alt+B Curve; Gradient has none. */
export type NodeWindow = Exclude<WindowKind, 'gradient'>;

/**
 * Add a corrector as Alt+S, Shift+S, Alt+K, Alt+P, Alt+L and Alt+O do (p. 3318), about the current
 * node. A grade with no node yet takes its first after the source (Alt+S) or before the output
 * (Shift+S); a parallel, a layer or an Outside node needs a current corrector (the engine refuses
 * others as `wrong_node`). An Outside node (pp. 3341–3342) is a corrector after the node, on its
 * picture and its key, with Key Input Invert on, which the engine makes as one `add_node`.
 * With `window`, a serial node with that window already turned on, its first, `w1` (Add Serial Node + CPW, LPW,
 * PPW or PCW, Alt+C, Q, G or B, p. 3187): one edit, so one step to undo.
 */
export function addNode(how: AddHow, grade: Target, current: string | null, window?: NodeWindow): Worked {
  switch (how) {
    case 'serial': return [{ edit: 'add_serial', grade, node: current ?? 'source', ...(window ? { windows: [newWindow('w1', window)] } : {}) }];
    case 'before': return [{ edit: 'add_serial_before', grade, node: current ?? 'output' }];
    case 'append': return [{ edit: 'append_node', grade }];
    default:
      if (current === null) return { refused: 'wrong_node' };
      return [{ edit: ADD_EDITS[how], grade, node: current }];
  }
}

/** A corrector as the engine makes a new one, with its id: unlocked, where the editor lays it out, every setting at its default. */
export function newCorrectorNode(id: string, pos: NodePos | null = null): GradeNode {
  return { id, kind: 'corrector', label: '', enabled: true, locked: false, pos, params: newCorrector() };
}

/** A place as the editor keeps it: to a whole pixel, which is as near as a pointer puts a node. */
const placeAt = (at: NodePos): NodePos => ({ x: Math.round(at.x), y: Math.round(at.y) });

/**
 * A corrector that nothing is linked to (p. 3318: Add Node › Corrector in the background of the
 * editor), lying where the menu was opened, which the project keeps (PROTOCOL.md, "A grade").
 */
export function addLoose(grade: Target, at?: NodePos): GradeChange[] {
  return [{ op: 'add_node', grade, node: newCorrectorNode('', at ? placeAt(at) : null) }];
}

/** Whether a node is locked (Lock Node, p. 3382): its settings are not changed. */
export const isLocked = (node: GradeNode | undefined): boolean => node?.locked === true;

/**
 * Nodes dragged to new places (p. 3321): one `set_node` of `pos` each, in one transaction, so that a
 * drag is one step to undo; the project keeps where nodes lie, for the colourist who comes back to
 * the grade and for another (p. 3321). A node put where it is sends nothing.
 */
export function moveNodes(grade: Target, of: Grade, moved: Readonly<Record<string, NodePos>>): GradeChange[] {
  return of.nodes.flatMap((node): GradeChange[] => {
    const to = moved[node.id];
    if (to === undefined) return [];
    const at = placeAt(to);
    return node.pos?.x === at.x && node.pos.y === at.y ? [] : [{ op: 'set_node', grade, id: node.id, pos: at }];
  });
}

/**
 * Cleanup Node Graph (p. 3321): every node of the grade where the editor lays it out, in one
 * `set_grade`, so one step to undo; a grade whose nodes all lie so sends nothing.
 */
export function cleanupNodes(grade: Target, of: Grade): Worked {
  if (!of.nodes.some(node => node.pos != null)) return null;
  return [{ op: 'set_grade', grade, value: { nodes: of.nodes.map(node => ({ ...node, pos: null })), links: of.links } }];
}

/** Lock Node, or unlock it (the right-click menu of a node, p. 3382): its label, links and place stay its to change. */
export function toggleLock(grade: Target, of: Grade, id: string): Worked {
  const node = nodeOf(of, id);
  return node ? [{ op: 'set_node', grade, id, locked: !isLocked(node) }] : null;
}

/** The id of the corrector that a transaction added, which becomes the current node. */
export function addedCorrector(done: readonly Op[] | null | undefined): string | null {
  const added = (done ?? []).filter((op): op is Extract<Op, { op: 'add_node' }> => op.op === 'add_node' && op.node.kind === 'corrector');
  return added.at(-1)?.node.id ?? null;
}

/**
 * Delete nodes (Delete, or Delete Node, p. 3318). The engine links the nodes on either side of a
 * corrector, as DaVinci does; a mixer is taken out with nothing linked in its place, as the manual
 * says nothing of joining the many inputs of one (the interaction reference, §2.3).
 */
export function deleteNodes(grade: Target, of: Grade, ids: readonly string[]): Worked {
  const nodes = of.nodes.filter(node => ids.includes(node.id));
  if (nodes.length === 0) return null;
  return nodes.map(node => (node.kind === 'corrector' ? { op: 'remove_node', grade, id: node.id } : { op: 'remove_node', grade, id: node.id, links: [] }));
}

/** Take the current node out of the tree, the nodes on either side linked, and leave it there unlinked (E, p. 3319). */
export function extractNode(grade: Target, current: string | null): Worked {
  return current === null ? null : [{ edit: 'extract_node', grade, node: current }];
}

/**
 * Enable or disable the nodes chosen, each the other way (Ctrl+D, or a click on a node's number,
 * p. 3315); the current node is always among those chosen.
 */
export function toggleNodes(grade: Target, of: Grade, ids: readonly string[]): Worked {
  const nodes = of.nodes.filter(node => ids.includes(node.id));
  return nodes.length === 0 ? null : nodes.map(node => ({ op: 'set_node', grade, id: node.id, enabled: !node.enabled }));
}

/**
 * Enable/Disable All Nodes (Alt+D, p. 3315): all off, or, where all are off, all on, "even nodes
 * that had previously been individually disabled".
 */
export function toggleAll(grade: Target, of: Grade): Worked {
  // The node of the Photo tab is the Photo page's (`isPhotoNode`): it stays as it is.
  const nodes = of.nodes.filter(node => !isPhotoNode(node));
  if (nodes.length === 0) return null;
  const on = nodes.every(node => !node.enabled);
  return nodes.filter(node => node.enabled !== on).map(node => ({ op: 'set_node', grade, id: node.id, enabled: on }));
}

/** The three resets of p. 3316: the current node (Shift+Home), every node (Ctrl+Shift+Home), or the whole grade (Ctrl+Home). */
export type ResetHow = 'node' | 'keepNodes' | 'all';

/**
 * Reset a node, every node, or the grade. Reset All Grades and Nodes "restores a single node set to
 * the default"; the project's grade of a new clip has no node (it is DaVinci's single node at its
 * default, the clip ungraded), so the grade becomes that one again.
 */
export function reset(how: ResetHow, grade: Target, of: Grade, current: string | null): Worked {
  if (how === 'node') {
    if (current === null) return null;
    return isLocked(nodeOf(of, current)) ? { refused: 'node_locked' } : [{ edit: 'reset_node', grade, node: current }];
  }
  // A locked node keeps its settings; the others are reset (p. 3382). So does the node of the Photo tab, the Photo page's.
  if (how === 'keepNodes') {
    const nodes = of.nodes.filter(node => !isPhotoNode(node));
    if (nodes.length === 0) return null;
    const open = nodes.filter(node => !isLocked(node));
    return open.length === 0 ? { refused: 'node_locked' } : open.map(node => ({ edit: 'reset_node', grade, node: node.id }));
  }
  // A photo's grade keeps its node of the Photo tab, alone between the source and the output.
  const photo = photoNodeOf(of);
  const empty = photo === null ? emptyGrade() : photoAlone(photo);
  if (JSON.stringify(of.nodes) === JSON.stringify(empty.nodes) && JSON.stringify(sortLinks(of.links)) === JSON.stringify(sortLinks(empty.links))) return null;
  return [{ op: 'set_grade', grade, value: empty }];
}

/**
 * Original Memory (Alt+Shift+O, p. 3317): the grade as it was when its clip was chosen; a clip
 * chosen again after another has its original taken anew.
 */
export function restoreOriginal(grade: Target, of: Grade, original: Grade): Worked {
  // The node of the Photo tab stays as the Photo page left it.
  const photo = photoNodeOf(of);
  const value = photo === null ? original : { ...original, nodes: original.nodes.map(node => (node.id === photo.id && isPhotoNode(node) ? photo : node)) };
  return JSON.stringify(of) === JSON.stringify(value) ? null : [{ op: 'set_grade', grade, value }];
}

/** Change a node's label (Change Label, or a double-click on the label, p. 3313); an empty one takes it away. */
export function relabel(grade: Target, of: Grade, id: string, label: string): Worked {
  const node = nodeOf(of, id);
  if (!node || node.label === label) return null;
  return [{ op: 'set_node', grade, id, label }];
}

/** Take away the shot match of a corrector (p. 3048; the interaction reference, §11). */
export function resetShotMatch(grade: Target, id: string): GradeChange[] {
  return [{ op: 'set_node', grade, id, params: { shot_match: null } }];
}

/** Link an output into an input of the same kind; a link that the input had is put out of its place (p. 3319). */
export function connect(grade: Target, link: Link): GradeChange[] {
  return [{ op: 'connect', grade, link }];
}

/** Take a link away (a click on its second half, Delete with it chosen, or Delete Link, p. 3319). */
export function disconnect(grade: Target, link: Link): GradeChange[] {
  return [{ op: 'disconnect', grade, to: link.to, kind: link.kind, input: link.input }];
}

/** Take the end of a link to another input (its second half dragged, p. 3319): the old link goes, the new one comes. */
export function reconnect(grade: Target, old: Link, into: { to: string; input: number }): Worked {
  if (old.to === into.to && old.input === into.input) return null;
  return [...disconnect(grade, old), ...connect(grade, { from: old.from, to: into.to, kind: old.kind, input: into.input })];
}

/** How many inputs of `kind` a mixer has now, and the patch that gives it one more (Add One Input, pp. 3335, 3360). */
function oneMoreInput(node: GradeNode, kind: LinkKind): { count: number; params: Record<string, unknown> } | null {
  if ((node.kind === 'parallel_mixer' || node.kind === 'layer_mixer') && kind === 'rgb') return { count: node.params.inputs, params: { inputs: node.params.inputs + 1 } };
  if (node.kind === 'key_mixer' && kind === 'key') return { count: node.params.inputs.length, params: { inputs: [...node.params.inputs, newKeyInput()] } };
  return null;
}

/** Add One Input to a mixer (the right-click menu of a Parallel, Layer or Key Mixer). */
export function addInput(grade: Target, of: Grade, id: string): Worked {
  const node = nodeOf(of, id);
  if (isLocked(node)) return { refused: 'node_locked' };
  const more = node && oneMoreInput(node, node.kind === 'key_mixer' ? 'key' : 'rgb');
  return more ? [{ op: 'set_node', grade, id, params: more.params }] : null;
}

/** A link dropped on a mixer, not on one of its inputs: the mixer takes one more input for it (pp. 3319, 3335). */
export function linkIntoNewInput(grade: Target, of: Grade, id: string, from: string, kind: LinkKind): Worked {
  const node = nodeOf(of, id);
  if (isLocked(node)) return { refused: 'node_locked' };
  const more = node && oneMoreInput(node, kind);
  if (!more) return null;
  return [{ op: 'set_node', grade, id, params: more.params }, ...connect(grade, { from, to: id, kind, input: more.count })];
}

/** Morph Into Layer Mixer Node, or Into Parallel Node (pp. 3336–3337): the mixer keeps its id, label, inputs and links. */
export function morph(grade: Target, of: Grade, id: string): Worked {
  const node = nodeOf(of, id);
  if (!node || (node.kind !== 'parallel_mixer' && node.kind !== 'layer_mixer')) return null;
  if (isLocked(node)) return { refused: 'node_locked' };
  const kept = { id: node.id, label: node.label, enabled: node.enabled, locked: false, pos: node.pos ?? null };
  const into: GradeNode = node.kind === 'parallel_mixer'
    ? { ...kept, kind: 'layer_mixer', params: { inputs: node.params.inputs, composite: 'normal' } }
    : { ...kept, kind: 'parallel_mixer', params: { inputs: node.params.inputs } };
  return [{ op: 'set_grade', grade, value: { nodes: of.nodes.map(each => (each.id === id ? into : each)), links: of.links } }];
}

/** The composite mode of a Layer Mixer (pp. 1055–1058, 3337). */
export function composite(grade: Target, of: Grade, id: string, mode: Composite): Worked {
  const node = nodeOf(of, id);
  if (!node || node.kind !== 'layer_mixer' || node.params.composite === mode) return null;
  if (isLocked(node)) return { refused: 'node_locked' };
  return [{ op: 'set_node', grade, id, params: { composite: mode } }];
}

/**
 * Copy one node's settings onto another's (Alt+drag, or Ctrl+C and Ctrl+V in the node editor,
 * pp. 3286, 3320); `onto`, the grade of the node pasted onto where the editor has it, tells a locked
 * one, which the engine would refuse.
 */
export function pasteNode(from: Target, fromNode: string, to: Target, toNode: string, onto?: Grade): Worked {
  if (fromNode === toNode && JSON.stringify(from) === JSON.stringify(to)) return null;
  if (onto && isLocked(nodeOf(onto, toNode))) return { refused: 'node_locked' };
  return [{ edit: 'paste_node', from, from_node: fromNode, to, to_node: toNode }];
}

/**
 * Swap what two correctors do (Ctrl+drag one onto the other, p. 3320): each takes the settings of
 * the other, and both stay where they are. The engine merges a patch of `params` object by object,
 * so the whole settings of one, given as a patch, replace the other's.
 */
export function swapNodes(grade: Target, of: Grade, a: string, b: string): Worked {
  const one = nodeOf(of, a);
  const other = nodeOf(of, b);
  if (!one || !other || a === b) return null;
  if (one.kind !== 'corrector' || other.kind !== 'corrector') return { refused: 'wrong_node' };
  if (isLocked(one) || isLocked(other)) return { refused: 'node_locked' };
  return [
    { op: 'set_node', grade, id: a, params: { motion: null, magic_mask: null, effect: null, ...other.params } as unknown as Record<string, unknown> },
    { op: 'set_node', grade, id: b, params: { motion: null, magic_mask: null, effect: null, ...one.params } as unknown as Record<string, unknown> },
  ];
}

/**
 * A loose corrector dropped on a link goes into it (p. 3319): the link's output feeds the node,
 * and the node feeds the input that the link went into, in its place.
 */
export function insertOnLink(grade: Target, of: Grade, id: string, link: Link): Worked {
  const node = nodeOf(of, id);
  if (!node || node.kind !== 'corrector' || link.from === id || link.to === id) return null;
  if (of.links.some(each => each.from === id || each.to === id)) return null;
  return [
    ...connect(grade, { from: link.from, to: id, kind: link.kind, input: 0 }),
    ...connect(grade, { from: id, to: link.to, kind: link.kind, input: link.input }),
  ];
}

/**
 * Apply Grade From One Clip Prior (=) or Two Clips Prior (-) (p. 3288): the grade of the clip one
 * or two before the current one, in the order of the thumbnail timeline, copied onto it.
 */
export function applyPrior(timeline: string, clips: readonly Clip[], current: string | null, back: 1 | 2): Worked {
  const at = current === null ? -1 : clips.findIndex(clip => clip.id === current);
  if (at < back) return null;
  const from: Target = { level: 'clip', timeline, clip: clips[at - back].id };
  return [{ edit: 'copy_grade', from, to: [{ level: 'clip', timeline, clip: clips[at].id }] }];
}

/** Paste a whole grade, copied with Ctrl+C in the thumbnail timeline, onto the selected clips (Ctrl+V, p. 3286). */
export function pasteGrade(from: Target, to: readonly Target[], keepPhotoNode = false): Worked {
  const others = to.filter(each => JSON.stringify(each) !== JSON.stringify(from));
  return others.length === 0 ? null : [{ edit: 'copy_grade', from, to: others, ...(keepPhotoNode ? { keep_photo_node: true } : {}) }];
}

/** Collapse Group Grades on clips (pp. 3306–3307): those in no group are left out, as the engine would refuse them. */
export function collapseGroups(timeline: string, clips: readonly Clip[]): Worked {
  const grouped = clips.filter(clip => clip.group !== null);
  return grouped.length === 0 ? null : [{ edit: 'collapse_group_grades', timeline, clips: grouped.map(clip => clip.id) }];
}

/** What a key asks of the node editor (the interaction reference, §2.2–2.5 and §9.4). */
export type NodeCommand =
  | { kind: 'add'; how: AddHow; window?: NodeWindow }
  | { kind: 'delete'; key: 'Delete' | 'Backspace' }
  | { kind: 'extract' | 'enable' | 'enableAll' | 'copy' | 'paste' | 'tool' | 'cancel' | 'original' }
  | { kind: 'reset'; how: ResetHow }
  | { kind: 'step'; direction: -1 | 1 };

/**
 * The keys of the node editor, as DaVinci Resolve has them on Windows (pp. 3314–3319): Alt+S,
 * Shift+S, Alt+K, Alt+P, Alt+L and Alt+O add a node; Delete deletes the nodes chosen (Backspace only a
 * link chosen); E extracts; Ctrl+D enables or disables the nodes chosen and Alt+D all of them;
 * Shift+Home, Ctrl+Shift+Home and Ctrl+Home reset; Alt+Shift+O goes back to the grade as it was
 * when the clip was chosen (Original Memory, p. 3317); Alt+Shift+; and Alt+Shift+' go to the
 * previous and the next node; Ctrl+C and Ctrl+V copy and paste a node; H changes between the
 * selection tool and the hand. Alt+C, Alt+Q, Alt+G and Alt+B add a serial node with a circular, linear,
 * polygonal or Curve window (p. 3187). A letter is known by where it lies, as Alt changes what it types on
 * some layouts. On a Mac ⌘ is held in the place of Ctrl; elsewhere these keys stay with Ctrl alone.
 */
export function nodeKey(key: Key): NodeCommand | null {
  if (key.composing || (key.meta && !onMac())) return null;
  const letter = /^Key([A-Z])$/.exec(key.code ?? '')?.[1]?.toLowerCase() ?? (key.key.length === 1 ? key.key.toLowerCase() : '');
  const only = (ctrl: boolean, alt: boolean, shift: boolean) => (key.ctrl || key.meta) === ctrl && key.alt === alt && key.shift === shift;
  if (key.key === 'Home') {
    if (only(false, false, true)) return { kind: 'reset', how: 'node' };
    if (only(true, false, true)) return { kind: 'reset', how: 'keepNodes' };
    if (only(true, false, false)) return { kind: 'reset', how: 'all' };
    return null;
  }
  if (key.repeat) return null;
  if (only(false, true, true)) {
    if (key.code === 'Semicolon' || key.key === ';' || key.key === ':') return { kind: 'step', direction: -1 };
    if (key.code === 'Quote' || key.key === "'" || key.key === '"') return { kind: 'step', direction: 1 };
    return letter === 'o' ? { kind: 'original' } : null;
  }
  if (only(false, true, false)) {
    switch (letter) {
      case 's': return { kind: 'add', how: 'serial' };
      case 'c': return { kind: 'add', how: 'serial', window: 'circular' };
      case 'q': return { kind: 'add', how: 'serial', window: 'linear' };
      case 'g': return { kind: 'add', how: 'serial', window: 'polygon' };
      case 'b': return { kind: 'add', how: 'serial', window: 'curve' };
      case 'k': return { kind: 'add', how: 'append' };
      case 'p': return { kind: 'add', how: 'parallel' };
      case 'l': return { kind: 'add', how: 'layer' };
      case 'o': return { kind: 'add', how: 'outside' };
      case 'd': return { kind: 'enableAll' };
      default: return null;
    }
  }
  if (only(false, false, true)) return letter === 's' ? { kind: 'add', how: 'before' } : null;
  if (only(true, false, false)) {
    if (letter === 'd') return { kind: 'enable' };
    if (letter === 'c') return { kind: 'copy' };
    if (letter === 'v') return { kind: 'paste' };
    return null;
  }
  if (!only(false, false, false)) return null;
  if (key.key === 'Delete' || key.key === 'Backspace') return { kind: 'delete', key: key.key };
  if (key.key === 'Escape') return { kind: 'cancel' };
  if (letter === 'e') return { kind: 'extract' };
  if (letter === 'h') return { kind: 'tool' };
  return null;
}

/** What a key asks of the Color page as a whole: undo and redo, a grade from a clip before, a grade copied or pasted. */
export type PageCommand =
  | { kind: 'history'; method: 'history.undo' | 'history.redo' }
  | { kind: 'prior'; back: 1 | 2 }
  | { kind: 'copy' | 'paste' };

/**
 * The keys of the page: Ctrl+Z and Ctrl+Shift+Z undo and redo, in the one history of the engine
 * (as on the Edit page), and Ctrl+Y redoes too except on macOS; = and - apply the grade of the clip one or two before (p. 3288); Ctrl+C
 * and Ctrl+V copy and paste whole grades where the thumbnail timeline has the focus (p. 3286). On a Mac ⌘ is held in the place
 * of Ctrl, so that ⌘Z and ⇧⌘Z undo and redo there; elsewhere these keys stay with Ctrl alone.
 */
export function pageKey(key: Key): PageCommand | null {
  if (key.composing || key.repeat || (key.meta && !onMac())) return null;
  const letter = /^Key([A-Z])$/.exec(key.code ?? '')?.[1]?.toLowerCase() ?? (key.key.length === 1 ? key.key.toLowerCase() : '');
  const ctrl = key.ctrl || key.meta;
  if (ctrl && !key.alt) {
    if (letter === 'z') return { kind: 'history', method: key.shift ? 'history.redo' : 'history.undo' };
    if (redoesByY(key, letter)) return { kind: 'history', method: 'history.redo' };
    if (key.shift) return null;
    if (letter === 'c') return { kind: 'copy' };
    if (letter === 'v') return { kind: 'paste' };
    return null;
  }
  if (ctrl || key.alt) return null;
  if (key.key === '=' || (!key.shift && key.code === 'Equal')) return { kind: 'prior', back: 1 };
  if (key.shift) return null;
  if (key.key === '-') return { kind: 'prior', back: 2 };
  return null;
}

/** The nodes in the order of their numbers, the one before or after `current`, round from the last to the first (p. 3314). */
export function stepNode(of: Grade, current: string | null, direction: -1 | 1): string | null {
  if (of.nodes.length === 0) return null;
  const at = of.nodes.findIndex(node => node.id === current);
  if (at < 0) return of.nodes[direction > 0 ? 0 : of.nodes.length - 1].id;
  return of.nodes[(at + direction + of.nodes.length) % of.nodes.length].id;
}

/** The composite modes of a Layer Mixer, in the order of its menu (pp. 1055–1058). */
export const COMPOSITES: readonly Composite[] = [
  'normal', 'add', 'color', 'color_burn', 'color_dodge', 'darken', 'darker_color', 'difference', 'divide', 'exclusion', 'hard_mix',
  'hardlight', 'hue', 'lighten', 'lighter_color', 'linear_burn', 'linear_dodge', 'linear_light', 'luminosity', 'multiply', 'overlay',
  'pin_light', 'saturation', 'screen', 'softlight', 'subtract', 'vivid_light',
];

/**
 * DaVinci's default node (Reference Manual 20, pp. 3309, 3312): a clip new to the Color page has one
 * corrector, 01, ungraded, between the source and the output. The project's grade of a new clip has
 * no node, which colours the picture as that one does; so the editor shows such a grade with a node
 * 01 that is not in it, and the first change to that node makes it, in the transaction of the
 * change: `add_serial` after the source, which the engine gives the id `n` and the project's
 * `next_id` (it passes over only the ids that the grade holds, and it holds none), and then the
 * change, which names that id. Undone, the grade has no node again.
 */
export interface DefaultNode {
  /** The grade, without nodes, as the edits name it. */
  target: Target;
  /** The id that the engine will give the node. */
  id: string;
  /** The node that it is made after: the node of the Photo tab of a photo's grade that has no other; the source where none. */
  after?: string;
}

/**
 * The default node of a grade, where it has no node and its source goes to its output, or where it is a photo's whose node of the
 * Photo tab is alone between them (Resolve 21's Color page then grades after the Photo page's node); null where it has other
 * nodes, or `next_id` is not known.
 */
export function defaultNodeOf(grade: Grade | null, target: Target | null, nextId: number | undefined): DefaultNode | null {
  if (grade === null || target === null || nextId === undefined) return null;
  const alone = aloneAfter(grade);
  if (alone === undefined) return null;
  return alone === null ? { target, id: `n${nextId}` } : { target, id: `n${nextId}`, after: alone.id };
}

/**
 * A grade as the editor shows it: one without nodes with its default node `id` between the source and the output, and one whose
 * node of the Photo tab is alone with it after that node.
 */
export function withDefaultNode(grade: Grade, id: string | null): Grade {
  if (id === null) return grade;
  const alone = aloneAfter(grade);
  if (alone === undefined) return grade;
  const from = alone === null ? 'source' : alone.id;
  return {
    nodes: [...(alone === null ? [] : [alone]), newCorrectorNode(id)],
    links: sortLinks([...(alone === null ? [] : [{ from: 'source', to: alone.id, kind: 'rgb' as const, input: 0 }]),
      { from, to: id, kind: 'rgb', input: 0 }, { from: id, to: 'output', kind: 'rgb', input: 0 }]),
  };
}

/** The change that makes the default node of a grade: Add Serial after its source, or after the node of the Photo tab. */
export const makeDefaultNode = (target: Target, after = 'source'): GradeChange => ({ edit: 'add_serial', grade: target, node: after });

/**
 * Whether a grade is shown with a default node, and after what: null where it has no node and its source goes to its output,
 * the node of the Photo tab where it is a photo's that has that node alone between them; undefined where it is neither.
 */
function aloneAfter(grade: Grade): GradeNode | null | undefined {
  if (grade.nodes.length === 0) return JSON.stringify(sortLinks(grade.links)) === JSON.stringify(emptyGrade().links) ? null : undefined;
  const photo = grade.nodes.length === 1 && isPhotoNode(grade.nodes[0]) ? grade.nodes[0] : null;
  if (photo === null) return undefined;
  return JSON.stringify(sortLinks(grade.links)) === JSON.stringify(photoAlone(photo).links) ? photo : undefined;
}

/** Whether a node is the node of the Photo tab of a photo's grade (PROTOCOL.md, "The Photo tab"): the Photo page's sliders. */
export const isPhotoNode = (node: GradeNode | undefined): boolean => node?.kind === 'photo';
/** The node of the Photo tab of a grade, where it has one. */
export const photoNodeOf = (grade: Grade | null): GradeNode | null => grade?.nodes.find(isPhotoNode) ?? null;
/** A photo's grade of its node of the Photo tab alone, between the source and the output. */
function photoAlone(photo: GradeNode): Grade {
  return { nodes: [photo], links: sortLinks([{ from: 'source', to: photo.id, kind: 'rgb', input: 0 }, { from: photo.id, to: 'output', kind: 'rgb', input: 0 }]) };
}

/**
 * A command of the node editor as it may be sent where the grade shown (`of`, named `target`) has a node of the Photo tab, which the
 * Color page does not change (Resolve 21: the Photo page's adjustments cannot be changed on the Color page; only where it lies may
 * change): the deletions and the turnings on and off of nodes chosen with it go without it; any other change of it (its settings,
 * label, lock, its input, a node added before it or pasted onto it, the whole grade put in place with it otherwise) is
 * `photo_node`. A grade without one, and the changes of other grades, are kept as they are.
 */
export function sparingPhotoNode(worked: Worked, of: Grade | null, target: Target | null): Worked {
  const photo = photoNodeOf(of);
  if (photo === null || target === null || worked === null || isRefused(worked)) return worked;
  const id = photo.id;
  const here = (change: GradeChange) => sameTarget('op' in change || change.edit !== 'paste_node' ? (change as { grade?: Target }).grade ?? null : change.to, target);
  const spared = worked.filter(change => !(here(change) && 'op' in change && ((change.op === 'remove_node' && change.id === id)
    || (change.op === 'set_node' && change.id === id && change.enabled != null && change.params == null && change.label == null
      && change.locked == null && change.pos == null))));
  const touched = spared.some((change) => {
    if (!here(change)) return false;
    if ('op' in change) {
      switch (change.op) {
        case 'set_node': return change.id === id && (change.params != null || change.label != null || change.enabled != null || change.locked != null);
        case 'connect': return change.link.to === id;
        case 'disconnect': return change.to === id;
        case 'add_node': return (change.links ?? []).some(link => link.to === id);
        case 'set_grade': {
          const kept = change.value.nodes[0];
          return kept === undefined || kept.id !== id || JSON.stringify({ ...kept, pos: null }) !== JSON.stringify({ ...photo, pos: null });
        }
        default: return false;
      }
    }
    switch (change.edit) {
      case 'add_serial_before': case 'add_parallel': case 'add_layer': case 'add_outside': case 'extract_node': case 'reset_node': return change.node === id;
      case 'paste_node': return change.to_node === id;
      default: return false;
    }
  });
  if (touched || (spared.length === 0 && worked.length > 0)) return { refused: 'photo_node' };
  return spared;
}

const sameTarget = (a: Target | null, b: Target | null) => a !== null && b !== null && JSON.stringify(a) === JSON.stringify(b);

/** Whether a change is to the grade as the editor shows it with its default node: its nodes or links, or the node itself. */
function onShown(change: GradeChange, shown: DefaultNode): boolean {
  if ('op' in change) {
    switch (change.op) {
      case 'add_node': case 'remove_node': case 'connect': case 'disconnect': case 'set_node': return sameTarget(change.grade, shown.target);
      // The keys of a setting of a node (the Keyframe Editor): a keyframe put on the default node makes it first.
      case 'set_keys': case 'splice_keys': return sameTarget(change.grade, shown.target);
      default: return false;
    }
  }
  switch (change.edit) {
    case 'paste_node': return sameTarget(change.to, shown.target) || (sameTarget(change.from, shown.target) && change.from_node === shown.id);
    case 'copy_grade': case 'append_node_graph': case 'collapse_group_grades': return false;
    default: return sameTarget(change.grade, shown.target);
  }
}

/**
 * A command worked out on a grade shown with its default node (`withDefaultNode`), as the engine is
 * to be asked for it: where it changes that grade's nodes or links, the default node is made first,
 * in the same transaction; taking the default node away, or resetting it, changes nothing, as it is
 * a node of no settings that the grade does not have yet. A whole grade put in place (Reset All
 * Grades and Nodes, Original Memory, a copied grade) is sent as it is.
 */
export function onDefaultNode(worked: Worked, shown: DefaultNode | null): Worked {
  if (shown === null || worked === null || isRefused(worked)) return worked;
  const own = (change: GradeChange) => ('op' in change && change.op === 'remove_node' && sameTarget(change.grade, shown.target) && change.id === shown.id)
    || ('edit' in change && change.edit === 'reset_node' && sameTarget(change.grade, shown.target) && change.node === shown.id);
  const kept = worked.filter(change => !own(change));
  if (kept.length === 0) return null;
  return kept.some(change => onShown(change, shown)) ? [makeDefaultNode(shown.target, shown.after), ...kept] : kept;
}

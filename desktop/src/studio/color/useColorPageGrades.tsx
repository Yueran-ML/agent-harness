/**
 * What the Color page does with grades besides the node editor (the interaction reference, §2.7
 * and §9.4): undo and redo in the one history (Ctrl+Z, Ctrl+Shift+Z); the grade of the clip one or
 * two before (= and -, p. 3288); whole grades copied and pasted where the thumbnail timeline has
 * the focus (Ctrl+C, Ctrl+V, p. 3286); and the right-click menu of a thumbnail, with Collapse Group
 * Grades (pp. 3306–3307). It also keeps, for the page, how grades are sent and what the node
 * editor's view remembers.
 */
import { useCallback, useEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from 'react';
import { keyOf } from '../../app/keys';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import type { Clip, Grade, Target, Timeline } from '../engine';
import { editingAllowed, inStudio } from '../keys';
import { ColorMenu, type Menu, type MenuItem } from './ColorMenu';
import { NodeViews } from './NodeEditor';
import type { GradeLevel } from './clips';
import { applyPrior, collapseGroups, defaultNodeOf, pageKey, pasteGrade, targetOf, withDefaultNode, type DefaultNode } from './nodeEdits';
import { useGradeEditing, type GradeEditing } from './useGradeEditing';

/** The grade that the page shows of a photo: that of its adjustment layer `layer` where one is named, else that of its current version. */
function photosTarget(photo: string | null, layer: string | null): Target | null {
  if (photo === null) return null;
  return layer === null ? { level: 'photo', photo } : { level: 'layer', photo, layer };
}

export interface ColorPageGrades {
  /** The grade that the node editor shows, as the engine names it; null where there is none. */
  target: Target | null;
  /**
   * The default node 01 that the grade is shown with where it has no node (pp. 3309, 3312), which the
   * first change to it makes (`onDefaultNode`); null where it has nodes.
   */
  defaultNode: DefaultNode | null;
  /** The grade as the node editor and the palettes show it: with its default node where it has none. */
  shown: Grade | null;
  editing: GradeEditing;
  views: NodeViews;
  /** The right-click of a thumbnail. */
  onThumbnailMenu: (event: ReactMouseEvent) => void;
  /** The menu that is open, to be drawn by the page. */
  menu: ReactNode;
}

export function useColorPageGrades({ bridge, revision, session, area, level, timeline, clips, current, chosen, grade = null, nextId, thumbnailItems,
  photos = null }: {
  bridge: Pick<EngineBridge, 'call'>;
  revision: number;
  session: number;
  /** The part of the page that has the focus (p. 2967). */
  area: string;
  /** The level of the grade that the node editor shows. */
  level: GradeLevel;
  timeline: Timeline | null;
  /** The clips of the thumbnail timeline, in its order. */
  clips: readonly Clip[];
  current: Clip | null;
  /** The selected clips in the thumbnail timeline. */
  chosen: ReadonlySet<string>;
  /** The grade of the level shown, as the project has it. */
  grade?: Grade | null;
  /** The project's `next_id`, which names the default node that a grade without nodes is shown with. */
  nextId?: number;
  /** More items of a thumbnail's menu, for the clip right-clicked: Wipe Timeline Clip (T27). */
  thumbnailItems?: (clip: string) => MenuItem[];
  /**
   * Where the page grades photos (Resolve 21): the photo whose grade is shown, and those chosen in the strip, in place of the clips.
   * Its grade is the one shown; = and - do nothing, and Ctrl+C and Ctrl+V copy and paste grades between photos, each photo keeping
   * its own node of the Photo tab (`keep_photo_node`). Where `layer` names an adjustment layer of the current photo, the grade shown is
   * that layer's (`{"level": "layer"}`): it is the one copied, and the one that the current photo's paste goes to.
   */
  photos?: { current: string | null; chosen: ReadonlySet<string>; layer?: string | null } | null;
}): ColorPageGrades {
  const labels = useWords().label.studio.colorPage.nodeMenu;
  const empty = useWords().label.studio.gradeNothing;
  const target: Target | null = photos !== null ? photosTarget(photos.current, photos.layer ?? null) : targetOf(level, timeline, current);
  const stable = useMemo(() => target, [JSON.stringify(target)]);
  const found = defaultNodeOf(grade, stable, nextId);
  const defaultNode = useMemo(() => found, [JSON.stringify(found)]);
  const shown = useMemo(() => (grade === null ? null : withDefaultNode(grade, defaultNode?.id ?? null)), [grade, defaultNode]);
  const editing = useGradeEditing({ bridge, revision, session, defaultNode, grade, target: stable });
  const views = useMemo(() => new NodeViews(), [session]);
  const copied = useRef<Target | null>(null);
  const copiedGrade = useRef<Grade | null>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  useEffect(() => { copied.current = null; copiedGrade.current = null; setMenu(null); }, [session, photos === null]);
  useEffect(() => { setMenu(null); }, [timeline?.id]);

  const now = useRef({ editing, area, timeline, clips, current, chosen, thumbnailItems, photos, level });
  now.current = { editing, area, timeline, clips, current, chosen, thumbnailItems, photos, level };
  /** The clips that a command of the thumbnail timeline is for: those chosen, where `clip` is one of them, else it alone. */
  const chosenWith = (clip: string): Clip[] => {
    const { clips: all, chosen: picked } = now.current;
    return picked.has(clip) ? all.filter(each => picked.has(each.id)) : all.filter(each => each.id === clip);
  };

  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !inStudio(event.target)) return;
      const key = keyOf(event);
      if (!editingAllowed(event.target, key)) return;
      const command = pageKey(key);
      if (command === null) return;
      const state = now.current;
      if (command.kind === 'history') { event.preventDefault(); state.editing.step(command.method); return; }
      if (state.photos !== null) {
        // Of photos: whole grades copied from the current photo and pasted onto those chosen, where the strip has the focus.
        const shown = state.photos.current;
        const layer = state.photos.layer ?? null;
        if (command.kind === 'prior' || state.area !== 'thumbnails' || shown === null) return;
        event.preventDefault();
        if (command.kind === 'copy') { copied.current = photosTarget(shown, layer); return; }
        if (copied.current === null) { state.editing.setProblem(empty); return; }
        const onto = state.photos.chosen.has(shown) ? [...state.photos.chosen] : [shown];
        // The Color page never changes the node of the Photo tab (Resolve 21): each photo keeps its own sliders. The current photo
        // takes the paste on the grade shown of it, its adjustment layer's where that is shown.
        state.editing.run(pasteGrade(copied.current, onto.map((photo): Target => (photo === shown && layer !== null
          ? { level: 'layer', photo, layer } : { level: 'photo', photo })), true));
        return;
      }
      if (state.timeline === null) return;
      if (command.kind === 'prior') {
      if (state.level !== 'clip' || !state.clips.some(clip => clip.id === state.current?.id)) return;
        event.preventDefault();
        state.editing.run(applyPrior(state.timeline.id, state.clips, state.current?.id ?? null, command.back));
        return;
      }
      // Ctrl+C and Ctrl+V copy and paste whole grades where the thumbnail timeline has the focus (p. 3286).
      if (state.area !== 'thumbnails' || state.current === null) return;
      event.preventDefault();
      if (command.kind === 'copy') { copiedGrade.current = state.current.grade; copied.current = { level: 'clip', timeline: state.timeline.id, clip: state.current.id }; return; }
      if (copied.current === null) { state.editing.setProblem(empty); return; }
      const to = (state.chosen.has(state.current.id) ? chosenWith(state.current.id) : [state.current])
        .map((clip): Target => ({ level: 'clip', timeline: state.timeline!.id, clip: clip.id }));
      const source = copied.current, original = copiedGrade.current;
    const present = source.level === 'clip' && state.timeline.id === source.timeline ? state.timeline.tracks
      .flatMap(track => track.kind === 'video' ? track.clips : []).find(clip => clip.id === source.clip)?.grade : undefined;
    if (original && present !== original) {
      state.editing.run(to.map(grade => ({ op: 'set_grade', grade, value: original })));
    } else state.editing.run(pasteGrade(source, to));
    };
    window.addEventListener('keydown', down);
    return () => window.removeEventListener('keydown', down);
  }, [empty]);

  const onThumbnailMenu = useCallback((event: ReactMouseEvent) => {
    const clip = (event.target as Element).closest<HTMLElement>('[data-clip]')?.dataset.clip;
    const timelineId = now.current.timeline?.id;
    if (!clip || !timelineId) return;
    event.preventDefault();
    const of = chosenWith(clip);
    const collapse = collapseGroups(timelineId, of);
    setMenu({ x: event.clientX, y: event.clientY, label: labels.thumbMenu, items: [
      ...(now.current.thumbnailItems?.(clip) ?? []),
      { id: 'collapse', label: labels.collapse, disabled: collapse === null, run: () => now.current.editing.run(collapse) },
    ] });
  }, [labels]);

  const close = useCallback(() => setMenu(null), []);
  return { target: stable, defaultNode, shown, editing, views, onThumbnailMenu, menu: menu && <ColorMenu menu={menu} onClose={close} /> };
}

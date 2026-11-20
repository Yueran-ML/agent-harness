import { useCallback, useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { Download, Ellipsis, Plus, Upload } from 'lucide-react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { EngineBridge } from '../../bridge';
import {
  callEngine, currentLook, presetIsLive, setPhotoPresetAmount, type Media, type Photo, type PhotoPreset,
} from '../engine';
import type { Change } from '../timeline/commands';
import { useAudioGesture } from '../timeline/useAudioGesture';
import { lookKey } from './library';
import { PhotoPicture, type PictureRequest } from './PhotoPicture';
import {
  appliedName, copyName, PRESET_CATEGORIES, PRESET_FILTERS, presetName, presetNameValid, presetProblem, PresetPreviews, presetsShown,
  type PresetFilter,
} from './presets';

/** The size that the cards' thumbnails are drawn within. */
export const PREVIEW_SIZE = { width: 128, height: 88 };
/** How long the pointer rests on a card before the viewer shows its preset on the photo. */
export const HOVER_MS = 300;

export type PresetsBridge = Pick<EngineBridge, 'call' | 'onEvent' | 'importPhotoPresets' | 'exportPhotoPresets'>;

/** The presets of the studio and of the user, listed as the panel is first shown, again whenever the engine says `photo_presets.changed`, and when another engine is opened. */
export function usePhotoPresets(bridge: Pick<EngineBridge, 'call' | 'onEvent'>, session: number): PhotoPreset[] {
  const [presets, setPresets] = useState<PhotoPreset[]>([]);
  const asking = useRef(0);
  const list = useCallback(async () => {
    const asked = ++asking.current;
    try {
      const answer = await callEngine(bridge, 'photo_presets.list', undefined, { expectedSession: session });
      if (asked === asking.current) setPresets(Array.isArray(answer?.presets) ? answer.presets : []);
    } catch {
      if (asked === asking.current) setPresets([]);
    }
  }, [bridge, session]);
  useEffect(() => {
    void list();
    return bridge.onEvent((event) => {
      if ((event.kind === 'notification' && event.method === 'photo_presets.changed') || event.kind === 'opened') void list();
    });
  }, [bridge, list]);
  return presets;
}

/** A menu of the actions of a preset, under its card: the arrows go along it, and Escape closes it. */
function PresetMenu({ label, items, onClose }: { label: string; items: { id: string; label: string; run: () => void }[]; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => { box.current?.querySelector<HTMLElement>('[role="menuitem"]')?.focus(); }, []);
  const key = (event: KeyboardEvent) => {
    const all = [...(box.current?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
    const at = all.indexOf(document.activeElement as HTMLElement);
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      all[(at + (event.key === 'ArrowDown' ? 1 : all.length - 1)) % all.length]?.focus();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      onClose();
    }
  };
  return <div ref={box} className="photo-preset-menu" role="menu" aria-label={label} onKeyDown={key} data-test="preset-menu"
    onBlur={(event) => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) onClose(); }}>
    {items.map(item => <button key={item.id} type="button" role="menuitem" onClick={() => { onClose(); item.run(); }}
      data-test={`preset-${item.id}`}>{item.label}</button>)}
  </div>;
}

/**
 * The Presets panel of the Photo page, beside the albums (PROTOCOL.md, "Presets of the Photo page"): the presets of the studio in
 * their groups and the user's own, each a card with the current photo on which it is drawn; a click applies it to the photos chosen
 * (one step to undo), the pointer resting on a card shows it on the viewer (`onTry`), and the amount of the last preset applied to
 * the current version is moved under the group (a drag is one step). The current look is saved as a preset of the user's, which is
 * renamed, duplicated, exported or deleted (once that is confirmed); the studio's are duplicated or exported. The library is the
 * user's, apart from every project, and none of its changes is a step of the project's history.
 */
export function PresetsPanel({ bridge, session, revision, language, photo, picture, colour, targets, onTry, onProblem }: {
  bridge: PresetsBridge;
  session: number;
  revision: number;
  language: string;
  /** The current photo, whose look the cards are drawn with and whose last preset the amount moves; the still that it shows. */
  photo: Photo | null;
  picture: Media | undefined;
  /** The project's colour management, part of what a thumbnail is kept by. */
  colour: string;
  /** The photos that a click applies a preset to: those chosen, or the current one. */
  targets: readonly Photo[];
  /** The preset that the pointer rests on, for the viewer to show it on the photo, or null. */
  onTry: (preset: string | null) => void;
  onProblem: (said: string, failure: unknown) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage.presets;
  const said = words.hint.studio.photoPage.presets;
  const id = useId();
  const presets = usePhotoPresets(bridge, session);
  const [filter, setFilter] = useState<PresetFilter>('all');
  const [menu, setMenu] = useState<string | null>(null);
  const [saving, setSaving] = useState<{ name: string; sliders: boolean; grade: boolean } | null>(null);
  const [renaming, setRenaming] = useState<{ preset: string; name: string } | null>(null);
  const [deleting, setDeleting] = useState<PhotoPreset | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const previews = useMemo(() => new PresetPreviews(bridge, PREVIEW_SIZE), [bridge]);
  const live = useRef(true);
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);
  const told = useRef({ onProblem, said });
  told.current = { onProblem, said };
  const problem = useCallback((failure: unknown) => {
    if (live.current) told.current.onProblem(presetProblem(told.current.said, failure), failure);
  }, []);

  // The look of the current photo, which each card's thumbnail is drawn with.
  const key = photo === null ? null : lookKey(photo, picture, colour);
  const request = (preset: string): PictureRequest | null => (photo === null || key === null ? null : {
    of: `${photo.id}\u0000${preset}`, key, load: () => previews.picture(photo.id, key, preset),
  });

  // The last preset applied to the current version, and whether its amount can still be moved; the photos chosen whose last
  // preset is that one, as it left them, move with it.
  const version = photo === null ? null : currentLook(photo);
  const applied = version?.preset ?? null;
  const movable = version !== null && applied !== null && presetIsLive(version.grade, applied);
  const moved = useMemo(() => {
    if (!movable || photo === null || applied === null) return [];
    const [current, last] = [photo, applied];
    const others = targets.filter((each) => {
      const look = each.versions[each.version];
      const kept = look?.preset;
      return each.id !== current.id && look !== undefined && kept !== undefined && kept.preset === last.preset && presetIsLive(look.grade, kept);
    });
    return [current, ...others];
  }, [movable, photo, applied, targets]);
  const gesture = useAudioGesture({
    bridge, session, revision, identity: `photo-presets/${moved.map(each => each.id).join(',')}`, locked: !movable,
    onFailure: problem,
  });
  const dragging = useRef(false);
  const [dragged, setDragged] = useState<number | null>(null);
  useEffect(() => { if (!dragging.current) setDragged(null); }, [revision]);
  const amount = dragged ?? applied?.amount ?? 100;
  const edit = (value: number): Change[] => [setPhotoPresetAmount(moved.map(each => each.id), value) as unknown as Change];
  const restore = (): Change[] => moved.map(each => setPhotoPresetAmount([each.id], each.versions[each.version]?.preset?.amount ?? 100) as unknown as Change);
  const endDrag = () => {
    if (!dragging.current) return;
    dragging.current = false;
    gesture.end();
  };

  const apply = (preset: PhotoPreset) => {
    if (targets.length === 0) return;
    setNote(null);
    void callEngine(bridge, 'photo_presets.apply', { preset: preset.id, photos: targets.map(each => each.id) }, { expectedSession: session })
      .catch(problem);
  };
  const library = async (method: 'photo_presets.save' | 'photo_presets.rename' | 'photo_presets.delete' | 'photo_presets.duplicate',
    params: Record<string, unknown>) => {
    try {
      await callEngine(bridge, method, params, { expectedSession: session });
      return true;
    } catch (failure) {
      problem(failure);
      return false;
    }
  };
  const duplicate = (preset: PhotoPreset) => {
    void library('photo_presets.duplicate', { preset: preset.id, name: copyName(presetName(preset, labels.names), labels.copy, presets) });
  };
  const exportPresets = async (ids: string[], name: string) => {
    if (!bridge.exportPhotoPresets || ids.length === 0) return;
    setNote(null);
    try {
      const answer = await bridge.exportPhotoPresets({ language, presets: ids, name });
      if (!answer.ok) throw new Error(answer.error.message);
      if (live.current && answer.result !== null) setNote(said.exported);
    } catch (failure) {
      problem(failure);
    }
  };
  const importPresets = async () => {
    if (!bridge.importPhotoPresets) return;
    setNote(null);
    try {
      const answer = await bridge.importPhotoPresets({ language });
      if (!answer.ok) {
        const reason = (answer.error.data as { reason?: string } | null)?.reason;
        if (live.current) told.current.onProblem(reason === 'photo_presets' ? said.notAFile : answer.error.message, answer.error);
        return;
      }
      if (live.current && answer.result !== null) {
        setNote(said.imported);
        setFilter('user');
      }
    } catch (failure) {
      problem(failure);
    }
  };

  // The pointer resting on a card shows its preset on the viewer, and leaving it the photo as it is.
  const resting = useRef<ReturnType<typeof setTimeout> | null>(null);
  const trying = useRef<string | null>(null);
  const tryPreset = (preset: string | null) => {
    if (resting.current !== null) clearTimeout(resting.current);
    resting.current = null;
    if (preset === null) {
      if (trying.current !== null) { trying.current = null; onTry(null); }
      return;
    }
    resting.current = setTimeout(() => {
      resting.current = null;
      trying.current = preset;
      onTry(preset);
    }, HOVER_MS);
  };
  const tryRef = useRef(onTry);
  tryRef.current = onTry;
  useEffect(() => () => {
    if (resting.current !== null) clearTimeout(resting.current);
    if (trying.current !== null) tryRef.current(null);
  }, []);
  // Another photo is shown as it is.
  useEffect(() => { tryPreset(null); }, [photo?.id]);

  const mine = presets.filter(preset => !preset.builtin);
  const groups: { id: PresetFilter; presets: PhotoPreset[] }[] = (filter === 'all' ? [...PRESET_CATEGORIES, 'user' as const] : [filter])
    .map(group => ({ id: group, presets: presetsShown(presets, group) }));
  const canSaveGrade = version !== null && version.grade.nodes.some(node => node.kind !== 'photo');
  const card = (preset: PhotoPreset) => {
    const name = presetName(preset, labels.names);
    const current = applied?.preset === preset.id;
    const items = [
      { id: 'duplicate', label: labels.duplicate, run: () => duplicate(preset) },
      ...(preset.builtin ? [] : [{ id: 'rename', label: labels.rename, run: () => setRenaming({ preset: preset.id, name: preset.name }) }]),
      ...(bridge.exportPhotoPresets ? [{ id: 'export', label: labels.export, run: () => void exportPresets([preset.id], name) }] : []),
      ...(preset.builtin ? [] : [{ id: 'delete', label: labels.delete, run: () => setDeleting(preset) }]),
    ];
    return <li key={preset.id} className="photo-preset" data-current={current || undefined}>
      <button type="button" className="photo-preset-card" disabled={targets.length === 0} aria-pressed={current}
        aria-describedby={`${id}-apply`} title={preset.builtin ? `${name} · ${labels.builtin}` : name}
        onClick={() => apply(preset)} onMouseEnter={() => tryPreset(preset.id)} onMouseLeave={() => tryPreset(null)}
        data-test="preset-card" data-preset={preset.id}>
        <PhotoPicture request={request(preset.id)} className="photo-preset-picture" iconSize={16} />
        <span className="photo-preset-name">{name}</span>
      </button>
      <button type="button" className="icon-btn photo-preset-more" aria-label={`${labels.more}: ${name}`} title={labels.more}
        aria-haspopup="menu" aria-expanded={menu === preset.id} onClick={() => setMenu(open => (open === preset.id ? null : preset.id))}
        data-test="preset-more">
        <Ellipsis size={14} aria-hidden="true" />
      </button>
      {menu === preset.id && <PresetMenu label={`${labels.more}: ${name}`} items={items} onClose={() => setMenu(null)} />}
    </li>;
  };

  return <section className="photo-presets" aria-label={labels.title} data-test="photo-presets">
    <div className="photo-panel-head">
      <label className="photo-preset-filter">
        <span className="sr-only">{labels.category}</span>
        <select value={filter} onChange={event => setFilter(event.target.value as PresetFilter)} data-test="preset-filter">
          {PRESET_FILTERS.map(each => <option key={each} value={each}>{each === 'all' ? labels.all : labels.categories[each]}</option>)}
        </select>
      </label>
      <div className="photo-tools">
        {bridge.importPhotoPresets && <button type="button" className="icon-btn" aria-label={labels.import} title={labels.import}
          onClick={() => void importPresets()} data-test="preset-import"><Download size={14} aria-hidden="true" /></button>}
        {bridge.exportPhotoPresets && <button type="button" className="icon-btn" aria-label={labels.exportMine} title={labels.exportMine}
          disabled={mine.length === 0} onClick={() => void exportPresets(mine.map(each => each.id), labels.categories.user)}
          data-test="preset-export-mine"><Upload size={14} aria-hidden="true" /></button>}
      </div>
    </div>
    <p id={`${id}-apply`} className="sr-only">{said.apply}</p>
    {applied !== null && <div className="photo-preset-amount" data-test="preset-amount-row">
      <div className="photo-preset-amount-head">
        <span className="caption">{labels.last}</span>
        <span className="photo-preset-applied" data-test="preset-applied">{appliedName(applied.preset, applied.name, labels.names)}</span>
        <output htmlFor={`${id}-amount`} data-test="preset-amount-value">{Math.round(amount)}%</output>
      </div>
      <input id={`${id}-amount`} type="range" min={0} max={100} step={1} value={amount} disabled={!movable}
        aria-label={labels.amount} aria-valuetext={`${Math.round(amount)}%`} aria-describedby={`${id}-amount-said`}
        onPointerDown={() => { dragging.current = gesture.start(restore()); }}
        onPointerUp={endDrag} onPointerCancel={endDrag} onLostPointerCapture={endDrag} onBlur={endDrag}
        onKeyDown={(event) => {
          if (event.key === 'Escape' && dragging.current) { event.preventDefault(); dragging.current = false; gesture.cancel(); setDragged(null); }
        }}
        onChange={(event) => {
          const value = Number(event.target.value);
          setDragged(value);
          if (dragging.current) gesture.preview(edit(value));
          else gesture.commit(edit(value));
        }}
        data-test="preset-amount" />
      <p id={`${id}-amount-said`} className="caption" data-test="preset-amount-said">{movable ? said.amount : said.changed}</p>
    </div>}
    {photo === null && <p className="caption photo-preset-none" data-test="preset-no-photo">{said.noPhoto}</p>}
    {note !== null && <p className="caption" role="status" data-test="preset-note">{note}</p>}
    <div className="photo-preset-list">
      {groups.map(group => <div key={group.id} className="photo-preset-group">
        {(filter === 'all' || group.id === 'user') && <h3 className="photo-preset-group-name">{group.id === 'all' ? labels.all : labels.categories[group.id]}</h3>}
        {group.presets.length === 0 && group.id === 'user'
          ? <p className="caption" data-test="preset-none-mine">{said.noneMine}</p>
          : <ul className="photo-preset-grid" aria-label={group.id === 'all' ? labels.all : labels.categories[group.id]}>{group.presets.map(card)}</ul>}
      </div>)}
    </div>
    <button type="button" className="btn photo-add" disabled={photo === null}
      onClick={() => setSaving({ name: '', sliders: true, grade: canSaveGrade })} data-test="preset-save">
      <Plus size={14} aria-hidden="true" /><span>{labels.save}</span>
    </button>
    {saving !== null && photo !== null && <Sheet title={labels.saveTitle} onClose={() => setSaving(null)} foot={<>
      <button type="button" className="btn" onClick={() => setSaving(null)}>{words.label.cancel}</button>
      <button type="button" className="btn btn-main" disabled={!presetNameValid(saving.name) || (!saving.sliders && !saving.grade)}
        onClick={() => {
          const asked = saving;
          void library('photo_presets.save', { name: asked.name.trim(), photo: photo.id, parts: { sliders: asked.sliders, grade: asked.grade } })
            .then((done) => { if (done && live.current) { setSaving(null); setFilter(old => (old === 'all' ? old : 'user')); } });
        }} data-test="preset-save-confirm">{labels.saveConfirm}</button>
    </>}>
      <p className="caption">{said.save}</p>
      <label className="setting-name" htmlFor={`${id}-save-name`}>{labels.name}</label>
      <input id={`${id}-save-name`} type="text" className="field" value={saving.name} maxLength={200} data-first autoComplete="off"
        spellCheck={false} onChange={event => setSaving({ ...saving, name: event.target.value })} data-test="preset-save-name" />
      <fieldset className="photo-preset-parts">
        <legend>{labels.keep}</legend>
        <label><input type="checkbox" checked={saving.sliders} onChange={event => setSaving({ ...saving, sliders: event.target.checked })}
          data-test="preset-save-sliders" />{labels.sliders}</label>
        <label><input type="checkbox" checked={saving.grade} disabled={!canSaveGrade}
          onChange={event => setSaving({ ...saving, grade: event.target.checked })} data-test="preset-save-grade" />{labels.grade}</label>
      </fieldset>
    </Sheet>}
    {renaming !== null && <Sheet title={labels.renameTitle} onClose={() => setRenaming(null)} foot={<>
      <button type="button" className="btn" onClick={() => setRenaming(null)}>{words.label.cancel}</button>
      <button type="button" className="btn btn-main" disabled={!presetNameValid(renaming.name)} onClick={() => {
        const asked = renaming;
        void library('photo_presets.rename', { preset: asked.preset, name: asked.name.trim() })
          .then((done) => { if (done && live.current) setRenaming(null); });
      }} data-test="preset-rename-confirm">{labels.renameConfirm}</button>
    </>}>
      <label className="setting-name" htmlFor={`${id}-rename-name`}>{labels.name}</label>
      <input id={`${id}-rename-name`} type="text" className="field" value={renaming.name} maxLength={200} data-first autoComplete="off"
        spellCheck={false} onChange={event => setRenaming({ ...renaming, name: event.target.value })} data-test="preset-rename-name" />
    </Sheet>}
    {deleting !== null && <Sheet title={labels.deleteTitle} onClose={() => setDeleting(null)} foot={<>
      <button type="button" className="btn" onClick={() => setDeleting(null)} data-first>{words.label.cancel}</button>
      <button type="button" className="btn btn-bad" onClick={() => {
        const asked = deleting;
        setDeleting(null);
        void library('photo_presets.delete', { preset: asked.id });
      }} data-test="preset-delete-confirm">{labels.deleteConfirm}</button>
    </>}>
      <p data-test="preset-delete-words"><strong>{deleting.name}</strong></p>
      <p>{said.deleteAsk}</p>
    </Sheet>}
  </section>;
}

import { useEffect, useRef, useState } from 'react';
import { ChevronDown, Cloud, CloudSun, Focus, ImageUpscale, MousePointerClick, Puzzle, Sparkles, Users, X } from 'lucide-react';
import { useWords } from '../../../app/locale';
import type { PhotoAiLabel, PhotoAiSentence } from '../../../messages/photoAi';
import type { Menu } from '../../color/ColorMenu';
import { CoveringMenu } from '../../color/CoveringMenu';
import type { Media } from '../../engine';
import type { PeoplePart, PhotoJobResult, PhotoJobSpec, SelectMode } from '../../photoEngine';
import type { PhotoJob, PhotoJobs } from '../jobs/useJobs';
import { isCameraRaw } from '../raw';
import { optionOf } from './tools';
import type { PhotoTool } from './usePhotoTool';
import './tools.css';

/** The parts of a person that Select People selects (§11 `people`), in the order of its menu. */
export const PEOPLE_PARTS: readonly PeoplePart[] = ['person', 'face_skin', 'body_skin', 'hair', 'clothes', 'others', 'background'];
const PART_WORDS: Readonly<Record<PeoplePart, PhotoAiLabel>> = {
  person: 'Person', face_skin: 'Face skin', body_skin: 'Body skin', hair: 'Hair', clothes: 'Clothes', others: 'Others', background: 'Background',
};
/** The factors of Super Resolution (§11 `upscale`). */
export const UPSCALE_FACTORS: readonly (2 | 4)[] = [2, 4];

/** The job of Select Subject or Select Sky (the sky found by the engine), combined with the selection by `mode`. */
export function selectionJob(kind: 'subject' | 'sky', mode: SelectMode): PhotoJobSpec {
  return kind === 'subject' ? { kind: 'subject', mode } : { kind: 'sky', mode };
}

/** The job of Select People of one part of the people, combined with the selection by `mode`. */
export function peopleJob(part: PeoplePart, mode: SelectMode): PhotoJobSpec {
  return { kind: 'people', parts: [part], mode };
}

/** The job of Super Resolution by a factor. */
export function upscaleJob(factor: 2 | 4): PhotoJobSpec {
  return { kind: 'upscale', factor };
}

/** Whether a job failed because a model that it needs is not installed (§11: reason `model`). */
export function modelMissing(job: Pick<PhotoJob, 'outcome' | 'reason'>): boolean {
  return job.outcome === 'failed' && job.reason === 'model';
}

/** What the page says of Super Resolution refused as too large (§11 `too_large`): the largest factor that fits, or that none does. */
export function tooLargeHint(result: PhotoJobResult | undefined): PhotoAiSentence {
  return result?.most_factor === 2 ? 'At most ×2 fits this photo.' : 'Neither ×2 nor ×4 fits this photo.';
}

/**
 * A job of the page that failed because a model that it needs is not installed (reason `model`) opens the AI models of the
 * settings (spec of 2026-11-27 §17.4: `onOpenSettings('ai')`), once for each such job, however it was asked: by a button, by a
 * tool (the AI select tool, AI remove), or by another tab of the page. Where the studio gives no way to the settings, nothing opens.
 */
export function useModelPrompt(jobs: readonly PhotoJob[], onOpenSettings: ((panel: 'ai', model?: string) => void) | undefined): void {
  const prompted = useRef(new Set<string>());
  const open = useRef(onOpenSettings);
  open.current = onOpenSettings;
  useEffect(() => {
    const fresh = jobs.filter(each => modelMissing(each) && !prompted.current.has(each.job));
    if (fresh.length === 0) return;
    for (const each of fresh) prompted.current.add(each.job);
    const model = fresh[0].result?.model;
    open.current?.('ai', typeof model === 'string' ? model : undefined);
  }, [jobs]);
}

/** Where a menu opened by a button lies: beneath it, from its left. */
function below(button: HTMLElement | null): { x: number; y: number } {
  const box = button?.getBoundingClientRect();
  return { x: box?.left ?? 0, y: box?.bottom ?? 0 };
}

/**
 * The AI selections in the options of the selection tools (spec of 2026-11-27 §17.4, §11): Select Subject, Select Sky and Select
 * People (of a part, from its menu), each a job of the current photo combined with the selection by the tool's mode; Object and
 * Sky by a click, which choose the AI select tool for what it selects (a click on the photo, or a drag of a box for an object);
 * and, of the selection, Content-Aware Fill and Remove (AI), which paint into the Retouch layer (named in the page's language).
 */
export function AiSelectActions({ control, jobs, mode }: {
  control: PhotoTool;
  jobs: Pick<PhotoJobs, 'start'>;
  /** How the selections made here are combined with the one there is: the tool's mode. */
  mode: SelectMode;
}) {
  const words = useWords();
  const ai = words.label.studio.photoAi;
  const named = words.label.studio.photoJobs;
  const tools = words.label.studio.photoTools;
  const photo = control.photo;
  const people = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  const start = (job: PhotoJobSpec, name?: string) => {
    if (photo === null) return;
    void jobs.start(photo, job, name === undefined ? {} : { name });
  };
  const chosen = control.chosen;
  const picking = (what: 'object' | 'sky') => chosen?.kind === 'ai_select' && optionOf(chosen.options, 'what') === what;
  const byClick = (what: 'object' | 'sky') => control.pick('ai_select', { options: { what, mode } });
  const openPeople = () => setMenu({
    ...below(people.current), label: named['Select People'],
    items: PEOPLE_PARTS.map(part => ({ id: `people-${part}`, label: ai[PART_WORDS[part]], run: () => start(peopleJob(part, mode)) })),
  });
  const off = photo === null;
  // A click on the photo needs the photo shown as it is, where the AI select tool can be bound.
  const clickOff = off || !control.available;
  return <span className="tool-ai" role="group" aria-label={tools['AI select']} data-test="ai-actions">
    <button type="button" className="btn btn-quiet tool-ai-button" disabled={off} onClick={() => start(selectionJob('subject', mode))}
      data-test="ai-subject"><Focus size={13} aria-hidden="true" />{named['Select Subject']}</button>
    <button type="button" className="btn btn-quiet tool-ai-button" disabled={off} onClick={() => start(selectionJob('sky', mode))}
      data-test="ai-sky"><CloudSun size={13} aria-hidden="true" />{named['Select Sky']}</button>
    <button ref={people} type="button" className="btn btn-quiet tool-ai-button" disabled={off} aria-haspopup="menu" aria-expanded={menu !== null}
      onClick={openPeople} data-test="ai-people"><Users size={13} aria-hidden="true" />{named['Select People']}<ChevronDown size={11} aria-hidden="true" /></button>
    <button type="button" className="btn btn-quiet tool-ai-button" disabled={clickOff} aria-pressed={picking('object')} onClick={() => byClick('object')}
      data-test="ai-object-click"><MousePointerClick size={13} aria-hidden="true" />{ai['Object by a click']}</button>
    <button type="button" className="btn btn-quiet tool-ai-button" disabled={clickOff} aria-pressed={picking('sky')} onClick={() => byClick('sky')}
      data-test="ai-sky-click"><Cloud size={13} aria-hidden="true" />{ai['Sky by a click']}</button>
    <span className="tool-separator" aria-hidden="true" />
    <button type="button" className="btn btn-quiet tool-ai-button" disabled={off} onClick={() => start({ kind: 'fill' }, tools.Retouch)}
      data-test="ai-fill"><Puzzle size={13} aria-hidden="true" />{named['Content-Aware Fill']}</button>
    <button type="button" className="btn btn-quiet tool-ai-button" disabled={off} onClick={() => start({ kind: 'remove' }, tools.Retouch)}
      data-test="ai-remove"><Sparkles size={13} aria-hidden="true" />{ai['Remove (AI)']}</button>
    <button type="button" className="btn btn-quiet tool-ai-button" disabled={off} onClick={() => start({ kind: 'skin' }, named['Skin smoothing'])}
      data-test="ai-skin"><Sparkles size={13} aria-hidden="true" />{named['Skin smoothing']}</button>
    {menu !== null && <CoveringMenu menu={menu} onClose={() => setMenu(null)} />}
  </span>;
}

/**
 * The photo menu of the Photo page's bar (spec of 2026-11-27 §17.4): Super Resolution ×2 and ×4 of the current photo, each a job
 * that makes a new version of the photo from a still of that many times its size, and makes it current (§11 `upscale`). Where the
 * photo is camera raw it says that the highlights brighter than white are clipped; where the result would be larger than the
 * engine takes, the job is refused and the menu says the largest factor that fits (`most_factor`), or that none does.
 */
export function PhotoMenu({ photo, picture, jobs, disabled = false }: {
  /** The current photo. */
  photo: string | null;
  /** The still that its current version shows: whether it is camera raw. */
  picture: Media | undefined;
  jobs: Pick<PhotoJobs, 'jobs' | 'start'>;
  disabled?: boolean;
}) {
  const words = useWords();
  const ai = words.label.studio.photoAi;
  const hints = words.hint.studio.photoAi;
  const title = words.label.studio.photoPage.tabs.photo;
  const button = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  // The job of Super Resolution asked last, until it has ended; and what is said of it, until it is put away.
  const [asked, setAsked] = useState<string | null>(null);
  const [note, setNote] = useState<PhotoAiSentence | null>(null);
  const raw = isCameraRaw(picture);
  useEffect(() => { setNote(null); setAsked(null); }, [photo]);
  useEffect(() => {
    if (asked === null) return;
    const job = jobs.jobs.find(each => each.job === asked);
    if (job === undefined || job.outcome === null) return;
    setAsked(null);
    if (job.outcome === 'failed' && job.reason === 'too_large') setNote(tooLargeHint(job.result));
  }, [asked, jobs.jobs]);
  const upscale = async (factor: 2 | 4) => {
    if (photo === null) return;
    setNote(raw ? 'Highlights brighter than white are clipped in the enlarged photo.' : null);
    const job = await jobs.start(photo, upscaleJob(factor));
    if (job !== null) setAsked(job);
  };
  const open = () => setMenu({
    ...below(button.current), label: title,
    items: [...UPSCALE_FACTORS.map(factor => ({
      id: `upscale-${factor}`, label: ai[factor === 2 ? 'Super Resolution ×2' : 'Super Resolution ×4'], disabled: photo === null,
      run: () => { void upscale(factor); },
    })), {
      id: 'skin', label: words.label.studio.photoJobs['Skin smoothing'], disabled: photo === null,
      run: () => { if (photo !== null) void jobs.start(photo, { kind: 'skin' }, { name: words.label.studio.photoJobs['Skin smoothing'] }); },
    }],
  });
  return <>
    <button ref={button} type="button" className="photo-tool" disabled={disabled || photo === null} aria-haspopup="menu" aria-expanded={menu !== null}
      onClick={open} data-test="photo-menu">
      <ImageUpscale size={14} aria-hidden="true" /><span>{title}</span><ChevronDown size={12} aria-hidden="true" />
    </button>
    {menu !== null && <CoveringMenu menu={menu} onClose={() => setMenu(null)} />}
    {note !== null && <span className="photo-note photo-upscale-note" role="status" data-test="upscale-note">
      <span>{hints[note]}</span>
      <button type="button" className="icon-btn" aria-label={words.label.close} title={words.label.close} onClick={() => setNote(null)}>
        <X size={12} aria-hidden="true" />
      </button>
    </span>}
  </>;
}

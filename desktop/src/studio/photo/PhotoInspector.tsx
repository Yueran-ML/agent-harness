import { useId, useRef, type KeyboardEvent } from 'react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import type { Media, Op, Photo } from '../engine';
import { FileTab } from './FileTab';
import type { MetadataReader } from './metadata';
import { LensSection } from './LensSection';
import { PhotoTab } from './PhotoTab';
import { RawTab } from './RawTab';

/** The tabs of the inspector of the Photo page, as Resolve 21 has them. */
export type InspectorTab = 'raw' | 'photo' | 'effects' | 'file';
export const INSPECTOR_TABS: readonly InspectorTab[] = ['raw', 'photo', 'effects', 'file'];

/**
 * The inspector at the right of the Photo page, with the four tabs of Resolve 21: Raw, Photo, Effects and File. Raw sets how the
 * current version develops the camera raw that it starts from (`RawTab`); Effects comes with its task and says what it will hold;
 * Photo has the basic sliders of the photo (`PhotoTab`) and its lens corrections (`LensSection`); File tells of the photo, its
 * file and what the EXIF of the file says, and sets what is kept of the photo (`FileTab`).
 */
export function PhotoInspector({ tab, onTab, bridge, session, revision, look, photo, media, picture, mediaById, chosen, reader, onEdit, onApply, onProblem }: {
  tab: InspectorTab; onTab: (tab: InspectorTab) => void;
  /** The engine, the revision of the project as the copy has it, and what tells the look of the current photo from another. */
  bridge: Pick<EngineBridge, 'call'>; session: number; revision: number; look: string | null;
  /** The current photo, which File tells of, its own still, and the still that its current version shows. */
  photo: Photo | null; media: Media | undefined; picture: Media | undefined;
  mediaById: ReadonlyMap<string, Media>;
  /** The photos that the settings of File go to: those chosen, or the current one. */
  chosen: readonly Photo[];
  reader: MetadataReader;
  onEdit: (ops: Op[]) => void;
  onApply: (ops: Op[]) => Promise<boolean>;
  /** Say that a change of the Photo tab was refused. */
  onProblem: (failure: unknown) => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  const id = useId();
  const tabs = useRef<HTMLDivElement>(null);
  // The tabs as a keyboard knows them: the arrows go from one to the other, and are not the filmstrip's then.
  const tabKey = (event: KeyboardEvent) => {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight' && event.key !== 'Home' && event.key !== 'End') return;
    event.preventDefault();
    const at = INSPECTOR_TABS.indexOf(tab);
    const next = event.key === 'Home' ? INSPECTOR_TABS[0] : event.key === 'End' ? INSPECTOR_TABS[INSPECTOR_TABS.length - 1]
      : INSPECTOR_TABS[(at + (event.key === 'ArrowRight' ? 1 : INSPECTOR_TABS.length - 1)) % INSPECTOR_TABS.length];
    onTab(next);
    tabs.current?.querySelector<HTMLElement>(`[data-tab="${next}"]`)?.focus();
  };
  return <aside className="photo-inspector" aria-label={labels.inspector} data-test="photo-inspector">
    <div ref={tabs} className="photo-tabs" role="tablist" aria-label={labels.inspector} onKeyDown={tabKey}>
      {INSPECTOR_TABS.map(each => <button key={each} type="button" role="tab" id={`${id}-${each}`} aria-selected={tab === each}
        aria-controls={`${id}-panel`} tabIndex={tab === each ? 0 : -1} onClick={() => onTab(each)} data-tab={each} data-test={`inspector-tab-${each}`}>
        {labels.tabs[each]}
      </button>)}
    </div>
    <div className="photo-tab-panel" role="tabpanel" id={`${id}-panel`} aria-labelledby={`${id}-${tab}`} data-test={`inspector-panel-${tab}`}>
      {tab === 'file'
        ? <FileTab photo={photo} media={media} picture={picture} mediaById={mediaById} chosen={chosen} reader={reader} onEdit={onEdit}
          onApply={onApply} />
        : tab === 'photo'
          ? <><PhotoTab bridge={bridge} session={session} revision={revision} photo={photo} look={look} chosen={chosen} onApply={onApply}
            onProblem={onProblem} layer={layer} onOpenInColor={onOpenInColor} />
            <LensSection bridge={bridge} session={session} revision={revision} photo={photo} chosen={chosen} onProblem={onProblem} /></>
          : tab === 'raw'
            ? <RawTab bridge={bridge} session={session} revision={revision} photo={photo} media={mediaById} onProblem={onProblem} />
            : <p className="caption photo-tab-later" data-test="inspector-later">{said[tab]}</p>}
    </div>
  </aside>;
}

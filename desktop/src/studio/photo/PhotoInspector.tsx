import { useId, useRef, type KeyboardEvent } from 'react';
import { useWords } from '../../app/locale';
import type { EngineBridge } from '../../bridge';
import type { Media, Op, Photo } from '../engine';
import { BeautyTab } from './beauty/BeautyTab';
import { EffectsTab } from './effects/EffectsTab';
import { FileTab } from './FileTab';
import type { PhotoJobs } from './jobs/useJobs';
import type { MetadataReader } from './metadata';
import { LensSection } from './LensSection';
import { PhotoTab } from './PhotoTab';
import { RawTab } from './RawTab';
import type { PhotoTool } from './tools/usePhotoTool';

/** The tabs of the inspector of the Photo page, as Resolve 21 has them, with the beauty items beside the Photo tab. */
export type InspectorTab = 'raw' | 'photo' | 'beauty' | 'effects' | 'file';
export const INSPECTOR_TABS: readonly InspectorTab[] = ['raw', 'photo', 'beauty', 'effects', 'file'];

/**
 * The inspector at the right of the Photo page, with the tabs of Resolve 21, Raw, Photo, Effects and File, and Beauty beside Photo.
 * Raw sets how the current version develops the camera raw that it starts from (`RawTab`); Photo has the basic sliders of the photo
 * (`PhotoTab`) and its lens corrections (`LensSection`); Beauty its one-click beauty and its beauty items (`BeautyTab`); Effects
 * its detail and effects (`EffectsTab`); File tells of the photo, its file and what the EXIF of the file says, and sets what is
 * kept of the photo (`FileTab`). The layer chosen in the Layers panel and Open in Color page are given to it for the Photo tab.
 */
export function PhotoInspector({
  tab, onTab, bridge, session, revision, look, photo, media, picture, mediaById, chosen, reader, onEdit, onApply, onProblem, layer, onOpenInColor,
  tool, jobs, onLayer,
}: {
  tab: InspectorTab; onTab: (tab: InspectorTab) => void;
  /** The engine, the revision of the project as the copy has it, and what tells the look of the current photo from another. */
  bridge: Pick<EngineBridge, 'call' | 'onEvent'>; session: number; revision: number; look: string | null;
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
  /**
   * The layer chosen in the Layers panel, which the page keeps; and Open in Color page, where the studio has the Color page: of the
   * photo, or of its adjustment layer `layer` (the Photo tab of one).
   */
  layer: string | null;
  onLayer?: (layer: string) => void;
  onOpenInColor?: (photo: string, album: string | null, layer?: string) => void;
  /** The tool and the jobs of the page, for the Beauty tab. */
  tool: PhotoTool;
  jobs: PhotoJobs;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const toolWords = words.label.studio.photoTools;
  const id = useId();
  const tabs = useRef<HTMLDivElement>(null);
  const named = (each: InspectorTab) => (each === 'beauty' ? toolWords.Beauty : labels.tabs[each]);
  // The tabs as a keyboard knows them: the arrows go from one to the other, and are not the videostrip's then.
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
        {named(each)}
      </button>)}
    </div>
    <div className="photo-tab-panel" role="tabpanel" id={`${id}-panel`} aria-labelledby={`${id}-${tab}`} data-test={`inspector-panel-${tab}`}>
      {chosen.length > 1 && (tab === 'raw' || tab === 'beauty') &&
        <p role="note">{words.label.studio.currentPhotoOnly} · {media?.name}</p>}
      {tab === 'file'
        ? <FileTab photo={photo} media={media} picture={picture} mediaById={mediaById} chosen={chosen} reader={reader} onEdit={onEdit}
          onApply={onApply} />
        : tab === 'photo'
          ? <><PhotoTab bridge={bridge} session={session} revision={revision} photo={photo} look={look} chosen={chosen} onApply={onApply}
            onProblem={onProblem} layer={layer} onOpenInColor={onOpenInColor} />
            <LensSection jobs={jobs} bridge={bridge} session={session} revision={revision} photo={photo} chosen={chosen} onProblem={onProblem} /></>
          : tab === 'raw'
            ? <RawTab bridge={bridge} session={session} revision={revision} photo={photo} media={mediaById} onProblem={onProblem} />
            : tab === 'beauty'
              ? <BeautyTab bridge={bridge} session={session} revision={revision} photo={photo} look={look} onApply={onApply}
                onProblem={onProblem} tool={tool} jobs={jobs} layer={layer} onLayer={onLayer} />
              : <EffectsTab bridge={bridge} session={session} revision={revision} photo={photo} look={look} chosen={chosen}
                onProblem={onProblem} />}
    </div>
  </aside>;
}

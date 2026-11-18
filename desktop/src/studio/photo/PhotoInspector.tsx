import { useId, useRef, type KeyboardEvent } from 'react';
import { Copy, Flag, FlagOff, Minus, Trash2 } from 'lucide-react';
import { useWords } from '../../app/locale';
import { MOST_STARS, PHOTO_FLAGS, PHOTO_LABELS, type Media, type Op, type Photo, type PhotoFlag, type PhotoLabel } from '../engine';
import { addVersion, chooseVersion, removeVersion } from '../photos';
import { fileSize, photoSize, settingOps, uprightSize } from './library';
import { LabelSwatch } from './PhotoCard';

/** The tabs of the inspector of the Photo page, as Resolve 21 has them. */
export type InspectorTab = 'raw' | 'photo' | 'effects' | 'file';
export const INSPECTOR_TABS: readonly InspectorTab[] = ['raw', 'photo', 'effects', 'file'];

/**
 * The inspector at the right of the Photo page, with the four tabs of Resolve 21: Raw, Photo, Effects and File. Raw (P9), Photo
 * (P6) and Effects come with their tasks and say what they will hold; File tells of the photo and its media, sets the rating,
 * the flag and the label of the photos chosen, and lists the versions of the current one.
 */
export function PhotoInspector({ tab, onTab, photo, media, chosen, onEdit }: {
  tab: InspectorTab; onTab: (tab: InspectorTab) => void;
  /** The current photo, which File tells of, and its media. */
  photo: Photo | null; media: Media | undefined;
  /** The photos that the settings of File go to: those chosen, or the current one. */
  chosen: readonly Photo[];
  onEdit: (ops: Op[]) => void;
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
      {tab === 'file' ? <FileTab photo={photo} media={media} chosen={chosen} onEdit={onEdit} />
        : <p className="caption photo-tab-later" data-test="inspector-later">{said[tab]}</p>}
    </div>
  </aside>;
}

/** The File tab: what the photo and its media are, its rating, flag and label, and its versions. */
function FileTab({ photo, media, chosen, onEdit }: { photo: Photo | null; media: Media | undefined; chosen: readonly Photo[]; onEdit: (ops: Op[]) => void }) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const mediaLabels = words.label.studio.media;
  const said = words.hint.studio.photoPage;
  if (photo === null) return <p className="caption" data-test="file-empty">{said.noPhoto}</p>;
  const set = (settings: { rating?: number; flag?: PhotoFlag; label?: PhotoLabel | null }) => onEdit(settingOps(chosen, settings));
  // What the photos chosen share; a setting that they do not share is shown as none of its choices.
  const shared = <T,>(of: (each: Photo) => T): T | undefined => (chosen.every(each => of(each) === of(chosen[0])) ? of(chosen[0]) : undefined);
  const rating = chosen.length > 0 ? shared(each => each.rating) : photo.rating;
  const flag = chosen.length > 0 ? shared(each => each.flag) : photo.flag;
  const label = chosen.length > 0 ? shared(each => each.label) : photo.label;
  const size = photoSize(photo, media);
  const upright = uprightSize(media);
  const video = media?.facts.video;
  const facts: [string, string, string][] = media === undefined ? [] : [
    ['file-name', labels.fileName, media.name],
    ...(size ? [['file-size-pixels', labels.size, `${size.width} × ${size.height}`]] as [string, string, string][] : []),
    ...(upright ? [['file-source-size', labels.sourceSize, `${upright.width} × ${upright.height}`]] as [string, string, string][] : []),
    ...(video ? [['file-codec', mediaLabels.videoCodec, video.codec], ['file-depth', mediaLabels.depth, words.label.studio.bits(video.bits)]] as [string, string, string][] : []),
    ['file-bytes', labels.fileSize, fileSize(media.identity.size)],
    ['file-path', mediaLabels.path, media.path],
  ];
  return <div className="photo-file" data-test="file-tab">
    <h3 className="photo-file-name">{media?.name ?? photo.id}</h3>
    {chosen.length > 1 && <p className="caption" data-test="file-chosen">{mediaLabels.selected(chosen.length)}</p>}
    <dl className="photo-facts">
      {facts.map(([test, name, value]) => <div key={test}><dt>{name}</dt><dd title={value} data-test={test}>{value}</dd></div>)}
    </dl>
    <div className="photo-setting">
      <span className="photo-setting-name" id={`${photo.id}-rating`}>{labels.rating}</span>
      <div className="photo-choices" role="group" aria-labelledby={`${photo.id}-rating`}>
        <button type="button" className="icon-btn" aria-pressed={rating === 0} aria-label={labels.noRating} title={`${labels.noRating} (0)`}
          onClick={() => set({ rating: 0 })} data-test="rating-0"><Minus size={13} aria-hidden="true" /></button>
        {Array.from({ length: MOST_STARS }, (_, at) => at + 1).map(stars => <button key={stars} type="button" className="icon-btn photo-star"
          aria-pressed={rating === stars} aria-label={`${labels.rating} ${stars}`} title={`${labels.rating} ${stars} (${stars})`}
          data-lit={rating !== undefined && stars <= rating ? '' : undefined} onClick={() => set({ rating: stars })} data-test={`rating-${stars}`}>★</button>)}
      </div>
    </div>
    <div className="photo-setting">
      <span className="photo-setting-name" id={`${photo.id}-flag`}>{labels.flag}</span>
      <div className="photo-choices" role="group" aria-labelledby={`${photo.id}-flag`}>
        {PHOTO_FLAGS.map(each => <button key={each} type="button" className="btn btn-quiet photo-flag-choice" aria-pressed={flag === each}
          data-flag={each} title={`${labels.flags[each]} (${FLAG_KEYS[each]})`} onClick={() => set({ flag: each })} data-test={`flag-${each}`}>
          {each === 'pick' ? <Flag size={12} aria-hidden="true" /> : each === 'reject' ? <FlagOff size={12} aria-hidden="true" /> : null}
          {labels.flags[each]}
        </button>)}
      </div>
    </div>
    <label className="photo-setting">
      <span className="photo-setting-name">{labels.label}</span>
      <span className="photo-label-field">
        {label ? <LabelSwatch label={label} title={labels.colors[label]} /> : <span className="photo-swatch" data-label="none" aria-hidden="true" />}
        <select className="field" aria-label={labels.label} value={label === undefined ? '' : label ?? 'none'} data-test="label-select"
          onChange={event => set({ label: event.target.value === 'none' ? null : event.target.value as PhotoLabel })}>
          {label === undefined && <option value="" disabled>—</option>}
          <option value="none">{labels.noLabel}</option>
          {PHOTO_LABELS.map(each => <option key={each} value={each}>{labels.colors[each]}</option>)}
        </select>
      </span>
    </label>
    <section className="photo-versions" aria-label={labels.versions}>
      <h4 className="overline">{labels.versions}</h4>
      <ol className="photo-version-list" data-test="versions">
        {photo.versions.map((look, index) => {
          const current = index === photo.version;
          return <li key={index} className="photo-version" data-current={current || undefined} aria-current={current || undefined} data-test="version">
            <button type="button" className="photo-version-name" aria-pressed={current} disabled={current}
              title={current ? labels.currentVersion : labels.useVersion} onClick={() => onEdit([chooseVersion(photo.id, index)])}
              data-test="version-choose">{look.name}</button>
            <button type="button" className="icon-btn" aria-label={`${labels.removeVersion} ${look.name}`} title={labels.removeVersion}
              disabled={current} onClick={() => onEdit([removeVersion(photo.id, index)])} data-test="version-remove"><Trash2 size={13} /></button>
          </li>;
        })}
      </ol>
      <button type="button" className="btn btn-quiet" onClick={() => onEdit([addVersion(photo.id)])} data-test="version-add">
        <Copy size={13} aria-hidden="true" />{labels.addVersion}
      </button>
    </section>
  </div>;
}

/** The key of each flag, as the button says it. */
const FLAG_KEYS: Readonly<Record<PhotoFlag, string>> = { none: 'U', pick: 'P', reject: 'X' };

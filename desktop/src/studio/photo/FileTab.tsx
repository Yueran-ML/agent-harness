import { useEffect, useId, useState, type KeyboardEvent, type ReactNode } from 'react';
import { Copy, Flag, FlagOff, Minus, Pencil, RotateCcw, Trash2, X } from 'lucide-react';
import { useWords } from '../../app/locale';
import {
  LONGEST_CAPTION, LONGEST_KEYWORD, LONGEST_TITLE, MOST_PHOTO_ALTITUDE, MOST_STARS, PHOTO_FLAGS, PHOTO_LABELS, type Media, type Op, type Photo,
  type PhotoFlag, type PhotoLabel,
} from '../engine';
import { NameField } from '../media/NameField';
import { addVersion, chooseVersion, removeVersion, renameVersion, type PhotoSettings } from '../photos';
import {
  addKeywordsOps, apertureText, cameraText, clockOf, clockOfExif, exposureText, fileSize, focalText, keywordsOf, offsetText, OFFSETS,
  parsedKeywords, photoSize, placeOf, placeText, removeKeywordOps, settingOps, takenText, timeOf, timeText, uprightSize,
} from './library';
import { useMetadata, type MetadataReader } from './metadata';
import { LabelSwatch } from './PhotoCard';

/** The key of each flag, as the button says it. */
const FLAG_KEYS: Readonly<Record<PhotoFlag, string>> = { none: 'U', pick: 'P', reject: 'X' };

/**
 * The File tab of the inspector of the Photo page: what the photo and its file are and what the EXIF of the file says, when and
 * where it was taken (as set by hand, which wins over the file, or as the file says it), its rating, flag and label, its title,
 * caption and keywords, and its versions. The settings go to the photos chosen, the time and the place to the current one.
 */
export function FileTab({ photo, media, picture, mediaById, chosen, reader, onEdit, onApply }: {
  /** The current photo, its own still, and the still that its current version shows. */
  photo: Photo | null; media: Media | undefined; picture: Media | undefined;
  mediaById: ReadonlyMap<string, Media>;
  /** The photos that the settings go to: those chosen, or the current one. */
  chosen: readonly Photo[];
  reader: MetadataReader;
  onEdit: (ops: Op[]) => void;
  /** Send operations, and tell whether the engine did them. */
  onApply: (ops: Op[]) => Promise<boolean>;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const mediaLabels = words.label.studio.media;
  const said = words.hint.studio.photoPage;
  const id = useId();
  const metadata = useMetadata(reader, photo === null ? null : photo.media);
  if (photo === null) return <p className="caption" data-test="file-empty">{said.noPhoto}</p>;
  const set = (settings: PhotoSettings) => onEdit(settingOps(chosen, settings));
  // What the photos chosen share; a setting that they do not share is shown as none of its choices.
  const shared = <T,>(of: (each: Photo) => T): T | undefined => (chosen.every(each => of(each) === of(chosen[0])) ? of(chosen[0]) : undefined);
  const rating = chosen.length > 0 ? shared(each => each.rating) : photo.rating;
  const flag = chosen.length > 0 ? shared(each => each.flag) : photo.flag;
  const label = chosen.length > 0 ? shared(each => each.label) : photo.label;
  const title = chosen.length > 0 ? shared(each => each.title ?? '') : photo.title ?? '';
  const caption = chosen.length > 0 ? shared(each => each.caption ?? '') : photo.caption ?? '';
  const size = photoSize(photo, picture ?? media);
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
  const live = photo.live_video === undefined ? undefined : mediaById.get(photo.live_video);
  return <div className="photo-file" data-test="file-tab">
    <h3 className="photo-file-name">
      <span>{media?.name ?? photo.id}</span>
      {photo.live_video !== undefined && <span className="photo-live" title={`${labels.livePhoto} ${live?.name ?? photo.live_video}`}
        data-test="file-live">{labels.live}</span>}
    </h3>
    {chosen.length > 1 && <p className="caption" data-test="file-chosen">{mediaLabels.selected(chosen.length)}</p>}
    <dl className="photo-facts">
      {facts.map(([test, name, value]) => <div key={test}><dt>{name}</dt><dd title={value} data-test={test}>{value}</dd></div>)}
    </dl>
    <Metadata photo={photo} state={metadata} onEdit={onEdit} />
    <div className="photo-setting">
      <span className="photo-setting-name" id={`${id}-rating`}>{labels.rating}</span>
      <div className="photo-choices" role="group" aria-labelledby={`${id}-rating`}>
        <button type="button" className="icon-btn" aria-pressed={rating === 0} aria-label={labels.noRating} title={`${labels.noRating} (0)`}
          onClick={() => set({ rating: 0 })} data-test="rating-0"><Minus size={13} aria-hidden="true" /></button>
        {Array.from({ length: MOST_STARS }, (_, at) => at + 1).map(stars => <button key={stars} type="button" className="icon-btn photo-star"
          aria-pressed={rating === stars} aria-label={`${labels.rating} ${stars}`} title={`${labels.rating} ${stars} (${stars})`}
          data-lit={rating !== undefined && stars <= rating ? '' : undefined} onClick={() => set({ rating: stars })} data-test={`rating-${stars}`}>★</button>)}
      </div>
    </div>
    <div className="photo-setting">
      <span className="photo-setting-name" id={`${id}-flag`}>{labels.flag}</span>
      <div className="photo-choices" role="group" aria-labelledby={`${id}-flag`}>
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
    <TextSetting name={labels.title} value={title ?? ''} mixed={title === undefined} most={LONGEST_TITLE} test="photo-title"
      onCommit={text => set({ title: text })} />
    <TextSetting name={labels.caption} value={caption ?? ''} mixed={caption === undefined} most={LONGEST_CAPTION} multiline test="photo-caption"
      onCommit={text => set({ caption: text })} />
    <Keywords photos={chosen.length > 0 ? chosen : [photo]} onEdit={onEdit} />
    <Versions photo={photo} mediaById={mediaById} onEdit={onEdit} onApply={onApply} />
  </div>;
}

/**
 * What the EXIF of the photo's own file says, and when and where it was taken: as set by hand where it is, marked so, with what
 * the file says beside it and a button that gives the photo the file's again (`null`), else as the file says it. Each is set by
 * hand with its pencil: the time as a date and a clock with how far that clock is off UTC (or not known), the place as a latitude,
 * a longitude and, if known, an altitude, each kept within what the project takes; they start from what is set, else from the file.
 */
function Metadata({ photo, state, onEdit }: { photo: Photo; state: ReturnType<typeof useMetadata>; onEdit: (ops: Op[]) => void }) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  const [setting, setSetting] = useState<'time' | 'place' | null>(null);
  useEffect(() => setSetting(null), [photo.id]);
  const read = state.state === 'read' ? state.metadata : null;
  const rows: [string, string, string][] = read === null ? [] : [
    ...(read.make !== null || read.model !== null ? [['exif-camera', labels.camera, cameraText(read.make, read.model)]] as [string, string, string][] : []),
    ...(read.lens !== null ? [['exif-lens', labels.lens, read.lens]] as [string, string, string][] : []),
    ...(read.exposure !== null ? [['exif-exposure', labels.exposure, exposureText(read.exposure)]] as [string, string, string][] : []),
    ...(read.aperture !== null ? [['exif-aperture', labels.aperture, apertureText(read.aperture)]] as [string, string, string][] : []),
    ...(read.focal_length !== null ? [['exif-focal', labels.focalLength, focalText(read.focal_length)]] as [string, string, string][] : []),
    ...(read.iso !== null ? [['exif-iso', labels.iso, String(read.iso)]] as [string, string, string][] : []),
  ];
  const fileTime = read?.taken ? takenText(read.taken) : null;
  const filePlace = read?.gps ? placeText(read.gps) : null;
  const reset = (setting: 'time' | 'place') => onEdit(settingOps([photo], setting === 'time' ? { time: null } : { place: null }));
  return <section className="photo-metadata" aria-label={labels.metadata} data-test="metadata">
    <h4 className="overline">{labels.metadata}</h4>
    {state.state === 'reading' && <p className="caption" role="status" data-test="metadata-reading">{labels.reading}</p>}
    {state.state === 'failed' && <p className="caption" data-test="metadata-failed">{said.metadataFailed}</p>}
    {read !== null && !read.exif && <p className="caption" data-test="metadata-none">{said.noExif}</p>}
    <dl className="photo-facts">
      {rows.map(([test, name, value]) => <div key={test}><dt>{name}</dt><dd title={value} data-test={test}>{value}</dd></div>)}
      <Overridden name={labels.time} test="photo-time" hand={photo.time === undefined ? null : timeText(photo.time)} file={fileTime}
        onReset={() => reset('time')} setWords={labels.setTime} onSet={() => setSetting(setting === 'time' ? null : 'time')}
        editor={setting === 'time' ? <SetTime photo={photo} file={read?.taken ?? null} onEdit={onEdit} onClose={() => setSetting(null)} /> : null} />
      <Overridden name={labels.place} test="photo-place" hand={photo.place === undefined ? null : placeText(photo.place)} file={filePlace}
        onReset={() => reset('place')} setWords={labels.setPlace} onSet={() => setSetting(setting === 'place' ? null : 'place')}
        editor={setting === 'place' ? <SetPlace photo={photo} file={read?.gps ?? null} onEdit={onEdit} onClose={() => setSetting(null)} /> : null} />
    </dl>
  </section>;
}

/** Enter in a field of a setter sets what it says, and Esc closes it; neither goes further. */
function setterKeys(save: () => void, close: () => void) {
  return (event: KeyboardEvent<HTMLElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === 'Enter' && !(event.target instanceof HTMLButtonElement)) {
      event.preventDefault();
      event.stopPropagation();
      save();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      close();
    }
  };
}

/** The time of a photo set by hand: a date and a clock, and how far the clock is off UTC, or not known (the clock is then UTC). */
function SetTime({ photo, file, onEdit, onClose }: {
  photo: Photo; file: { date: string; offset: number | null } | null; onEdit: (ops: Op[]) => void; onClose: () => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  const [clock, setClock] = useState(() => (photo.time !== undefined ? clockOf(photo.time) : file !== null ? clockOfExif(file.date) : ''));
  const [offset, setOffset] = useState(() => {
    const known = photo.time !== undefined ? photo.time.offset : file?.offset ?? undefined;
    return known === undefined || known === null ? '' : String(known);
  });
  const [wrong, setWrong] = useState(false);
  const save = () => {
    const time = timeOf(clock, offset === '' ? null : Number(offset));
    if (time === null) { setWrong(true); return; }
    onEdit(settingOps([photo], { time }));
    onClose();
  };
  const chosen = offset === '' ? null : Number(offset);
  const offsets = chosen === null || OFFSETS.includes(chosen) ? OFFSETS : [...OFFSETS, chosen].sort((a, b) => a - b);
  return <div className="photo-set" onKeyDown={setterKeys(save, onClose)} data-test="set-time">
    <label><span>{labels.dateTime}</span>
      <input type="datetime-local" step={1} className="field" value={clock} aria-invalid={wrong || undefined}
        onChange={(event) => { setClock(event.target.value); setWrong(false); }} data-test="set-time-clock" />
    </label>
    <label><span>{labels.offset}</span>
      <select className="field" value={offset} onChange={(event) => { setOffset(event.target.value); setWrong(false); }} data-test="set-time-offset">
        <option value="">{labels.offsetUnknown}</option>
        {offsets.map(minutes => <option key={minutes} value={String(minutes)}>{offsetText(minutes)}</option>)}
      </select>
    </label>
    <button type="button" className="btn btn-quiet" onClick={onClose} data-test="set-time-cancel">{words.label.cancel}</button>
    <button type="button" className="btn btn-main" onClick={save} data-test="set-time-save">{labels.setValue}</button>
    {wrong && <p className="photo-set-error" role="alert" data-test="set-time-wrong">{said.timeInvalid}</p>}
  </div>;
}

/** The place of a photo set by hand: its latitude and longitude in degrees, and its altitude in metres where it is known. */
function SetPlace({ photo, file, onEdit, onClose }: {
  photo: Photo; file: { latitude: number; longitude: number; altitude: number | null } | null; onEdit: (ops: Op[]) => void; onClose: () => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage;
  const said = words.hint.studio.photoPage;
  const start = photo.place ?? file;
  const [latitude, setLatitude] = useState(start === null ? '' : String(start.latitude));
  const [longitude, setLongitude] = useState(start === null ? '' : String(start.longitude));
  const [altitude, setAltitude] = useState(start?.altitude === undefined || start.altitude === null ? '' : String(start.altitude));
  const [wrong, setWrong] = useState(false);
  const save = () => {
    const place = placeOf(latitude, longitude, altitude);
    if (place === null) { setWrong(true); return; }
    onEdit(settingOps([photo], { place }));
    onClose();
  };
  const field = (name: string, value: string, set: (text: string) => void, most: number, test: string) => <label><span>{name}</span>
    <input type="number" step="any" min={-most} max={most} className="field" value={value} aria-invalid={wrong || undefined}
      onChange={(event) => { set(event.target.value); setWrong(false); }} data-test={test} />
  </label>;
  return <div className="photo-set" onKeyDown={setterKeys(save, onClose)} data-test="set-place">
    {field(labels.latitude, latitude, setLatitude, 90, 'set-place-latitude')}
    {field(labels.longitude, longitude, setLongitude, 180, 'set-place-longitude')}
    {field(labels.altitude, altitude, setAltitude, MOST_PHOTO_ALTITUDE, 'set-place-altitude')}
    <button type="button" className="btn btn-quiet" onClick={onClose} data-test="set-place-cancel">{words.label.cancel}</button>
    <button type="button" className="btn btn-main" onClick={save} data-test="set-place-save">{labels.setValue}</button>
    {wrong && <p className="photo-set-error" role="alert" data-test="set-place-wrong">{said.placeInvalid}</p>}
  </div>;
}

/**
 * The time or the place of a photo: what is set by hand, which wins, marked so, with what the file says struck beside it and a
 * button that gives the photo the file's again; else what the file says, marked so; else nothing.
 */
function Overridden({ name, test, hand, file, onReset, setWords, onSet, editor }: {
  name: string; test: string; hand: string | null; file: string | null; onReset: () => void;
  /** What the button that sets it by hand says, what it does, and the setter while it is open. */
  setWords: string; onSet: () => void; editor: ReactNode;
}) {
  const labels = useWords().label.studio.photoPage;
  const source = hand !== null ? 'hand' : file !== null ? 'file' : 'none';
  return <div data-test={test} data-source={source}>
    <dt>{name}</dt>
    <dd>
      <span data-test={`${test}-value`}>{hand ?? file ?? '—'}</span>
      {source !== 'none' && <span className="photo-source" data-source={source} data-test={`${test}-source`}>
        {source === 'hand' ? labels.setByHand : labels.fromFile}
      </span>}
      {hand !== null && file !== null && <s className="photo-overridden caption" title={labels.fromFile} data-test={`${test}-file`}>{file}</s>}
      <button type="button" className="icon-btn" aria-label={setWords} title={setWords} aria-expanded={editor !== null} onClick={onSet}
        data-test={`${test}-set`}><Pencil size={12} aria-hidden="true" /></button>
      {hand !== null && <button type="button" className="icon-btn" aria-label={labels.resetToFile} title={labels.resetToFile}
        onClick={onReset} data-test={`${test}-reset`}><RotateCcw size={13} aria-hidden="true" /></button>}
      {editor}
    </dd>
  </div>;
}

/**
 * A title or a caption, written in place: given to the photos chosen as it is let go (Enter, or Ctrl+Enter in a caption, or the
 * field left), Esc putting back what it was. Where the photos chosen differ, it is empty and says so, and is given only once
 * something is written.
 */
function TextSetting({ name, value, mixed, most, multiline = false, test, onCommit }: {
  name: string; value: string; mixed: boolean; most: number; multiline?: boolean; test: string; onCommit: (text: string) => void;
}) {
  const labels = useWords().label.studio.photoPage;
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const commit = () => {
    const text = draft.trim();
    if (text !== value && !(mixed && text === '')) onCommit(text);
  };
  const key = (event: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === 'Enter' && (!multiline || event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      commit();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      setDraft(value);
    }
  };
  const field = {
    className: 'field photo-text', 'aria-label': name, value: draft, maxLength: most, placeholder: mixed ? labels.mixed : undefined,
    onChange: (event: { target: { value: string } }) => setDraft(event.target.value), onBlur: commit, onKeyDown: key,
    'data-test': test,
  };
  return <label className="photo-setting">
    <span className="photo-setting-name">{name}</span>
    {multiline ? <textarea rows={3} {...field} /> : <input type="text" {...field} />}
  </label>;
}

/**
 * The keywords of the photos chosen, as chips: one that only some of them have is marked, and the cross of a chip takes it from
 * each that has it. Written in the field (several at once, with commas between), Enter puts them on each photo that lacks them,
 * at the end of its own; Backspace in the empty field takes the last chip away.
 */
function Keywords({ photos, onEdit }: { photos: readonly Photo[]; onEdit: (ops: Op[]) => void }) {
  const labels = useWords().label.studio.photoPage;
  const id = useId();
  const [draft, setDraft] = useState('');
  const shown = keywordsOf(photos);
  const add = () => {
    const added = parsedKeywords(draft);
    setDraft('');
    if (added.length > 0) onEdit(addKeywordsOps(photos, added));
  };
  return <div className="photo-setting">
    <span className="photo-setting-name" id={`${id}-keywords`}>{labels.keywords}</span>
    {shown.length > 0 && <ul className="photo-keywords" aria-labelledby={`${id}-keywords`} data-test="keywords">
      {shown.map(({ keyword, every }) => <li key={keyword} className="photo-keyword" data-partial={!every || undefined} data-test="keyword">
        <span className="photo-keyword-text" title={every ? keyword : `${keyword} (${labels.mixed})`}>{keyword}</span>
        <button type="button" className="photo-keyword-remove" aria-label={`${labels.removeKeyword} ${keyword}`} title={labels.removeKeyword}
          onClick={() => onEdit(removeKeywordOps(photos, keyword))} data-test="keyword-remove"><X size={11} aria-hidden="true" /></button>
      </li>)}
    </ul>}
    <input type="text" className="field photo-text" aria-label={labels.addKeyword} placeholder={labels.addKeyword} value={draft}
      maxLength={LONGEST_KEYWORD * 4} onChange={event => setDraft(event.target.value)} onBlur={add} data-test="keyword-input"
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (event.key === 'Enter') {
          event.preventDefault();
          add();
        } else if (event.key === 'Backspace' && !event.repeat && draft === '' && shown.length > 0) {
          event.preventDefault();
          onEdit(removeKeywordOps(photos, shown[shown.length - 1].keyword));
        }
      }} />
  </div>;
}

/**
 * The versions of the current photo: chosen with their name, renamed in place (the pencil), taken away (not the current one), and
 * a copy of the current one added. A version that starts from another file than the photo's (an edit of Apple Photos, the JPEG
 * of a pair) says which; one that plays its own live video is marked.
 */
function Versions({ photo, mediaById, onEdit, onApply }: {
  photo: Photo; mediaById: ReadonlyMap<string, Media>; onEdit: (ops: Op[]) => void; onApply: (ops: Op[]) => Promise<boolean>;
}) {
  const labels = useWords().label.studio.photoPage;
  const studio = useWords().label.studio;
  const [renaming, setRenaming] = useState<number | null>(null);
  const duplicate = () => {
    const taken = new Set(photo.versions.map(version => version.name));
    let number = 1;
    let name = studio.versionDefaultName.replace('{n}', String(number));
    while (taken.has(name)) name = studio.versionDefaultName.replace('{n}', String(++number));
    onEdit([addVersion(photo.id), renameVersion(photo.id, photo.versions.length, name)]);
  };
  useEffect(() => setRenaming(null), [photo.id]);
  return <section className="photo-versions" aria-label={labels.versions}>
    <h4 className="overline">{labels.versions}</h4>
    <ol className="photo-version-list" data-test="versions">
      {photo.versions.map((look, index) => {
        const current = index === photo.version;
        const file = look.media === undefined ? undefined : mediaById.get(look.media)?.name ?? look.media;
        return <li key={index} className="photo-version" data-current={current || undefined} aria-current={current || undefined} data-test="version">
          {renaming === index
            ? <NameField name={look.name} onCommit={name => onApply([renameVersion(photo.id, index, name)])} onCancel={() => setRenaming(null)} />
            : <button type="button" className="photo-version-name" aria-pressed={current} disabled={current}
              title={current ? labels.currentVersion : labels.useVersion} onClick={() => onEdit([chooseVersion(photo.id, index)])}
              data-test="version-choose">{look.name}</button>}
          {file !== undefined && <span className="photo-version-file" title={`${labels.versionFile} ${file}`} data-test="version-file">{file}</span>}
          {look.live_video !== undefined && <span className="photo-live" title={labels.livePhoto} data-test="version-live">{labels.live}</span>}
          <button type="button" className="icon-btn" aria-label={`${labels.renameVersion} ${look.name}`} title={labels.renameVersion}
            onClick={() => setRenaming(index)} data-test="version-rename"><Pencil size={12} /></button>
          <button type="button" className="icon-btn" aria-label={`${labels.removeVersion} ${look.name}`} title={labels.removeVersion}
            disabled={current} onClick={() => { if (window.confirm(studio.versionRemoveConfirm.replace('{name}', look.name))) onEdit([removeVersion(photo.id, index)]); }} data-test="version-remove"><Trash2 size={13} /></button>
        </li>;
      })}
    </ol>
    <button type="button" className="btn btn-quiet" onClick={duplicate} data-test="version-add">
      <Copy size={13} aria-hidden="true" />{labels.addVersion}
    </button>
  </section>;
}

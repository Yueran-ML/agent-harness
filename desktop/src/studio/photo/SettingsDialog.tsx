import { useEffect, useId, useRef } from 'react';
import { useWords } from '../../app/locale';
import { Sheet } from '../../app/Sheet';
import type { Photo } from '../engine';
import {
  ALL_SLIDERS, anyPart, everyPart, presetComes, SLIDER_GROUPS, WRITTEN_PARTS, type PartsDialog, type SettingPart, type SettingsParts,
} from './settings';

/** A box that is checked, not, or checked for some of what it stands for. */
function Check({ checked, mixed = false, disabled = false, onChange, label, test, describedBy }: {
  checked: boolean; mixed?: boolean; disabled?: boolean; onChange: (checked: boolean) => void; label: string; test: string; describedBy?: string;
}) {
  const box = useRef<HTMLInputElement>(null);
  useEffect(() => { if (box.current) box.current.indeterminate = mixed; }, [mixed]);
  return <label className="photo-settings-check" data-disabled={disabled || undefined}>
    <input ref={box} type="checkbox" checked={checked} disabled={disabled} aria-checked={mixed ? 'mixed' : checked}
      aria-describedby={describedBy} onChange={event => onChange(event.target.checked)} data-test={test} />
    <span>{label}</span>
  </label>;
}

/**
 * The dialog of Copy Settings, Sync Settings and Reset Settings of the Photo page, as Lightroom's Copy Settings dialog and Resolve's
 * Paste Attributes have it: a box for each part of the settings of a photo (its frame; each slider of the Photo tab, in their
 * groups, and all of them; the nodes after the Photo tab; the last preset; how its camera raw is developed; its lens corrections; its
 * effects; its beauty and its reshaping, named Deformation, which come only where they are ticked; its rating, flag, label, keywords,
 * title and caption), with Check All and Check None. Of Copy and Sync, the last preset can be chosen only where the photo copied has
 * one as it left it and the parts that it set are chosen too, so that its amount can be moved where it is pasted.
 */
export function SettingsDialog({ kind, parts, onParts, photo, onConfirm, onClose }: {
  kind: PartsDialog;
  parts: SettingsParts;
  onParts: (parts: SettingsParts) => void;
  /** The photo whose settings are copied (of Copy and Sync). */
  photo: Photo | null;
  onConfirm: (parts: SettingsParts) => void;
  onClose: () => void;
}) {
  const words = useWords();
  const labels = words.label.studio.photoPage.settings;
  const sliders = words.label.studio.photoPage.basic;
  const said = words.hint.studio.photoPage.settings;
  // The parts of the lens corrections, the effects, the beauty and the reshaping are named by the words of their own tabs.
  const lens = words.label.studio.lens;
  const effects = words.label.studio.photoEffects;
  const beauty = words.label.studio.photoBeauty;
  const id = useId();
  // The last preset of the photo copied comes only with what it set; a reset takes it away whatever else is chosen.
  const look = photo === null ? undefined : photo.versions[photo.version];
  const presetPossible = kind === 'reset' || presetComes(photo, parts);
  const presetSaid = kind === 'reset' ? null : look?.preset === undefined || !presetComes(photo, { ...parts, sliders: [...ALL_SLIDERS], grade: true })
    ? said.presetNone : presetPossible ? null : said.presetNeeds;
  const chosen: SettingsParts = { ...parts, preset: parts.preset && presetPossible };
  const set = (part: SettingPart, on: boolean) => onParts({ ...parts, [part]: on });
  const all = parts.sliders.length === ALL_SLIDERS.length;
  const title = kind === 'copy' ? labels.copyTitle : kind === 'sync' ? labels.syncTitle : labels.resetTitle;
  const confirm = kind === 'copy' ? labels.copyConfirm : kind === 'sync' ? labels.syncConfirm : labels.resetConfirm;
  const ok = anyPart(chosen);
  return <Sheet title={title} wide onClose={onClose} foot={<>
    <button type="button" className="btn btn-quiet" onClick={() => onParts(everyPart(true))} data-test="settings-all">{labels.checkAll}</button>
    <button type="button" className="btn btn-quiet" onClick={() => onParts(everyPart(false))} data-test="settings-none">{labels.checkNone}</button>
    <span className="photo-gap" />
    <button type="button" className="btn" onClick={onClose} data-first>{words.label.cancel}</button>
    <button type="button" className={kind === 'reset' ? 'btn btn-bad' : 'btn btn-main'} disabled={!ok} onClick={() => onConfirm(chosen)}
      data-test="settings-confirm">{confirm}</button>
  </>}>
    <div className="photo-settings" data-kind={kind} data-test="settings-dialog">
      <p className="caption" data-test="settings-said">{said[kind]}</p>
      {kind !== 'copy' && <p className="caption">{said.step}</p>}
      <fieldset className="photo-settings-group">
        <legend>{labels.frame}</legend>
        <Check checked={parts.frame} onChange={on => set('frame', on)} label={labels.frameParts} test="settings-frame" />
      </fieldset>
      <fieldset className="photo-settings-group">
        <legend>{labels.sliders}</legend>
        <Check checked={all} mixed={!all && parts.sliders.length > 0} onChange={on => onParts({ ...parts, sliders: on ? [...ALL_SLIDERS] : [] })}
          label={labels.allSliders} test="settings-sliders" />
        <div className="photo-settings-sliders">
          {SLIDER_GROUPS.map(group => <div key={group.id} className="photo-settings-slider-group" role="group" aria-labelledby={`${id}-${group.id}`}>
            <span id={`${id}-${group.id}`} className="photo-setting-name">{sliders.groups[group.id]}</span>
            {group.sliders.map(slider => <Check key={slider} checked={parts.sliders.includes(slider)} label={sliders.sliders[slider]}
              test={`settings-slider-${slider}`} onChange={on => onParts({
                ...parts, sliders: ALL_SLIDERS.filter(each => (each === slider ? on : parts.sliders.includes(each))),
              })} />)}
          </div>)}
        </div>
      </fieldset>
      <fieldset className="photo-settings-group">
        <legend>{labels.grade}</legend>
        <Check checked={parts.grade} onChange={on => set('grade', on)} label={labels.gradeParts} test="settings-grade" />
        <Check checked={chosen.preset} disabled={!presetPossible} onChange={on => set('preset', on)} label={labels.preset} test="settings-preset"
          describedBy={presetSaid === null ? undefined : `${id}-preset`} />
        {presetSaid !== null && <p id={`${id}-preset`} className="caption" data-test="settings-preset-said">{presetSaid}</p>}
      </fieldset>
      <fieldset className="photo-settings-group">
        <legend>{labels.raw}</legend>
        <Check checked={parts.raw} onChange={on => set('raw', on)} label={labels.rawParts} test="settings-raw" />
      </fieldset>
      <fieldset className="photo-settings-group">
        <legend>{lens['Lens corrections']}</legend>
        <Check checked={parts.lens} onChange={on => set('lens', on)} label={lens['Profile, manual corrections and Transform']}
          test="settings-lens" />
      </fieldset>
      <fieldset className="photo-settings-group">
        <legend>{effects.Effects}</legend>
        <Check checked={parts.effects} onChange={on => set('effects', on)} label={effects['Sharpening, noise reduction, vignetting and grain']}
          test="settings-effects" />
      </fieldset>
      <fieldset className="photo-settings-group">
        <legend>{beauty.Beauty}</legend>
        <Check checked={parts.beauty} onChange={on => set('beauty', on)} label={beauty.Beauty} test="settings-beauty" />
        <Check checked={parts.reshape} onChange={on => set('reshape', on)} label={beauty.Deformation} test="settings-reshape"
          describedBy={`${id}-reshape`} />
        <p id={`${id}-reshape`} className="caption" data-test="settings-reshape-said">
          {words.hint.studio.photoBeauty['Deformation is copied with the settings of a photo only where it is ticked.']}
        </p>
      </fieldset>
      <fieldset className="photo-settings-group">
        <legend>{labels.written}</legend>
        <div className="photo-settings-written">
          {WRITTEN_PARTS.map(part => <Check key={part} checked={parts[part]} onChange={on => set(part, on)}
            label={labels[part as 'rating' | 'flag' | 'label' | 'keywords' | 'title' | 'caption']} test={`settings-${part}`} />)}
        </div>
      </fieldset>
      {!ok && <p className="caption" role="status" data-test="settings-nothing">{said.nothing}</p>}
    </div>
  </Sheet>;
}

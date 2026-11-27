/**
 * What the Raw tab of the Photo page makes of a photo (PROTOCOL.md, "Camera raw" and "Photos"): whether the picture that its current
 * version starts from is camera raw, what that version sets of its developing (`raw` of its look), and the operation that sets it
 * whole (`set_photo_raw`). The values are shown as the Camera Raw palette shows those of a clip (`../color/cameraRaw`): a photo has
 * one place of its own, its version, in the place of a clip's; neither its media nor the project sets anything of it.
 */
import type { CameraRaw, Media, Op, Photo, PhotoLook, PluginSettingValue } from '../engine';
import { withValue, type RawPlaces } from '../color/cameraRaw';

/** The codec that the engine gives the raw file of a camera taken in as a still (`columbina_media::raw_still::CODEC`). */
export const RAW_STILL_CODEC = 'camera_raw';
/** The source that develops such a file (`columbina_media::raw_still::ID`). */
export const RAW_STILL_SOURCE = 'camera-raw';

/** The current version of a photo, where it has one. */
export function currentVersion(photo: Photo | null): PhotoLook | undefined {
  return photo === null ? undefined : photo.versions[photo.version];
}

/** The id of the media whose picture the current version of `photo` starts from: its own still, or the photo's. */
export function pictureOf(photo: Photo): string {
  return currentVersion(photo)?.media ?? photo.media;
}

/** Whether media is the raw file of a camera, taken in as a still. */
export function isCameraRaw(media: Media | undefined): boolean {
  return media !== undefined && (media.facts.video?.codec === RAW_STILL_CODEC || media.read_by === RAW_STILL_SOURCE);
}

/** What the current version of `photo` sets of its developing: none where it sets nothing. */
export function photoRawOf(photo: Photo | null): CameraRaw | null {
  const raw = currentVersion(photo)?.raw;
  return raw === undefined || Object.keys(raw).length === 0 ? null : raw;
}

/** The places of the palette for a photo: its version where a clip's settings would be, nothing at the others. */
export function photoPlaces(photo: Photo | null): RawPlaces {
  return { clip: photoRawOf(photo), media: null, project: null };
}

/** The operation that sets how the current version of `photo` is developed, whole: `null` for as its file says. */
export function photoRawOp(photo: string, raw: CameraRaw | null): Op {
  return { op: 'set_photo_raw', photo, raw: raw === null || Object.keys(raw).length === 0 ? null : { ...raw } };
}

/** The operation that sets the setting `id` of the current version of `photo` to `value`, or takes it away (undefined), from `raw`. */
export function photoSettingOp(photo: string, raw: CameraRaw | null, id: string, value: PluginSettingValue | undefined): Op {
  return photoRawOp(photo, withValue(raw, id, value));
}

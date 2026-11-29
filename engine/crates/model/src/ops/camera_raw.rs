//! The operations that set the developing of camera raw (see [`crate::raw`]): of a clip of a
//! timeline, of media, of the project for the files that a source reads, and of the current
//! version of a photo. Each sets the settings of its place whole, and its inverse puts back those
//! that were there.

use super::{clip_at, missing, timeline_at, Op, OpError};
use crate::project::Project;
use crate::raw::{valid_id, CameraRaw};

/// The settings as they are kept: refused where they may not be ([`CameraRaw::valid`]), and none
/// where they set nothing.
fn kept(raw: Option<CameraRaw>) -> Result<Option<CameraRaw>, OpError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    if !raw.valid() {
        return Err(OpError::OutOfRange { what: "raw" });
    }
    Ok(Some(raw).filter(|raw| !raw.is_empty()))
}

/// Set what a clip of a timeline sets of the developing of the camera raw that it shows.
pub(super) fn set_clip(
    project: &mut Project,
    timeline_id: &str,
    clip_id: &str,
    raw: Option<CameraRaw>,
) -> Result<Op, OpError> {
    let raw = kept(raw)?;
    let t = timeline_at(project, timeline_id)?;
    let (r, at) = clip_at(&project.timelines[t], clip_id)?;
    let clip = &mut project.timelines[t].tracks[r].clips[at];
    let old = std::mem::replace(&mut clip.raw, raw);
    Ok(Op::SetClipRaw {
        timeline: timeline_id.into(),
        clip: clip_id.into(),
        raw: old,
    })
}

/// Set what media sets of the developing of its camera raw. Media that has a Super Scale of its
/// own is refused settings (`super_scale`); they may be taken away from any media.
pub(super) fn set_media(
    project: &mut Project,
    id: &str,
    raw: Option<CameraRaw>,
) -> Result<Op, OpError> {
    let raw = kept(raw)?;
    let media = project
        .media
        .iter_mut()
        .find(|media| media.id == id)
        .ok_or_else(|| missing("media", id))?;
    // Camera raw has no Super Scale (`crate::super_scale::scalable`): a project whose media had
    // both would not be read again.
    if raw.is_some() && media.ai.super_scale.is_some() {
        return Err(OpError::OutOfRange {
            what: "super_scale",
        });
    }
    let old = std::mem::replace(&mut media.raw, raw);
    Ok(Op::SetMediaRaw {
        id: id.into(),
        raw: old,
    })
}

/// Set how the current version of a photo develops the camera raw that it starts from.
pub(super) fn set_photo(
    project: &mut Project,
    id: &str,
    raw: Option<CameraRaw>,
) -> Result<Op, OpError> {
    let raw = kept(raw)?;
    let at = super::photo::photo_at(project, id)?;
    let look = project.photos[at]
        .current_mut()
        .ok_or(OpError::OutOfRange { what: "versions" })?;
    let old = std::mem::replace(&mut look.raw, raw);
    Ok(Op::SetPhotoRaw {
        photo: id.into(),
        raw: old,
    })
}

/// Set what the project sets of the developing of the files that a source reads.
pub(super) fn set_default(
    project: &mut Project,
    source: String,
    raw: Option<CameraRaw>,
) -> Result<Op, OpError> {
    if !valid_id(&source) {
        return Err(OpError::OutOfRange { what: "raw_source" });
    }
    let old = if let Some(raw) = kept(raw)? {
        project.raw.insert(source.clone(), raw)
    } else {
        project.raw.remove(&source)
    };
    Ok(Op::SetRawDefault { source, raw: old })
}

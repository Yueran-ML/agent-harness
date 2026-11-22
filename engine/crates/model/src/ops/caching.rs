//! The operations that set what the render cache is asked to keep (see
//! [`crate::render_cache`]): the marks of a clip, and the settings of the project. Each sets
//! its place whole, and its inverse puts back what was there.

use super::{clip_at, timeline_at, Op, OpError};
use crate::project::Project;
use crate::render_cache::{CacheSettings, ClipCache};

/// Set the marks of a clip of a timeline for the render cache.
pub(super) fn set_clip(
    project: &mut Project,
    timeline_id: &str,
    clip_id: &str,
    cache: ClipCache,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let (r, at) = clip_at(&project.timelines[t], clip_id)?;
    let clip = &mut project.timelines[t].tracks[r].clips[at];
    let old = std::mem::replace(&mut clip.cache, cache);
    Ok(Op::SetClipCache {
        timeline: timeline_id.into(),
        clip: clip_id.into(),
        cache: old,
    })
}

/// Set the settings of the render cache of the project.
pub(super) fn set_settings(project: &mut Project, settings: CacheSettings) -> Op {
    let old = std::mem::replace(&mut project.cache, settings);
    Op::SetCacheSettings { settings: old }
}

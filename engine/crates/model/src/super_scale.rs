/// The Super Scale in force for `media`: its own, else the project's. Auto takes, of the largest
/// timeline (by area) that holds a clip of the media, the least factor of 2, 3, 4 at which the
/// media is as wide and as high as that timeline, where the media is at most half its width and
/// half its height; else none. A still, a title or media of sound alone has none.
///
/// A timeline holds a clip of the media where one of its tracks of picture has a clip cut from
/// it, on or off; of timelines of the same area, the first in the project's order. The media is
/// measured upright (turned by a quarter, its width is its height). Where even 4 does not make
/// it as large as the timeline, 4 is taken: it is the most that Super Scale does. Media of
/// camera raw has none either, as its own is refused (its `raw` or its `read_by` is some).
#[must_use]
pub fn in_force(
    project: &crate::project::Project,
    media: &crate::project::Media,
) -> Option<SuperScale> {
    scale_with(project, media, || largest_holding(project, &media.id))
}

/// `in_force` of every media of the project that has one, by media id, in one pass over the
/// clips of every timeline (what the cache's key and the fill read: never `in_force` per clip).
#[must_use]
pub fn in_force_all(
    project: &crate::project::Project,
) -> std::collections::BTreeMap<crate::project::Id, SuperScale> {
    let auto = project
        .ai
        .output_super_scale
        .as_ref()
        .is_some_and(|output| output.mode == OutputScale::Auto);
    // The pass over the clips is made only where Auto may ask for it.
    let largest = if auto {
        largest_of_each(project)
    } else {
        std::collections::BTreeMap::new()
    };
    project
        .media
        .iter()
        .filter_map(|media| {
            let scale = scale_with(project, media, || largest.get(media.id.as_str()).copied())?;
            Some((media.id.clone(), scale))
        })
        .collect()
}

/// The Super Scale in force for `media`, the size of the largest timeline that holds a clip of
/// it asked of `largest` only where Auto needs it.
fn scale_with(
    project: &crate::project::Project,
    media: &crate::project::Media,
    largest: impl FnOnce() -> Option<(u32, u32)>,
) -> Option<SuperScale> {
    let picture = scalable(media)?;
    if let Some(own) = &media.ai.super_scale {
        return Some(own.clone());
    }
    let output = project.ai.output_super_scale.as_ref()?;
    let factor = match output.mode {
        OutputScale::X2 => 2,
        OutputScale::X3 => 3,
        OutputScale::X4 => 4,
        OutputScale::Auto => auto_factor(picture, largest()?)?,
    };
    Some(SuperScale {
        factor,
        enhanced: output.enhanced,
        sharpness: output.sharpness,
        noise: output.noise,
    })
}

/// The width and the height of the upright picture of media that Super Scale may make larger:
/// none of a still, of sound alone, of camera raw, or of a picture of no pixels.
fn scalable(media: &crate::project::Media) -> Option<(u32, u32)> {
    let video = media.facts.video.as_ref()?;
    if video.still || media.raw.is_some() || media.read_by.is_some() {
        return None;
    }
    if video.width == 0 || video.height == 0 {
        return None;
    }
    Some(if video.rotation.rem_euclid(180) == 90 {
        (video.height, video.width)
    } else {
        (video.width, video.height)
    })
}

/// The factor that Auto takes for an upright picture of `media` shown on a timeline of
/// `timeline` (both width and height): none where the picture is more than half as wide or half
/// as high as the timeline; else the least of 2, 3 and 4 at which it is as wide and as high as
/// the timeline, and 4 where none is.
fn auto_factor(media: (u32, u32), timeline: (u32, u32)) -> Option<u8> {
    let (width, height) = (u64::from(media.0), u64::from(media.1));
    let (wide, high) = (u64::from(timeline.0), u64::from(timeline.1));
    if 2 * width > wide || 2 * height > high {
        return None;
    }
    let reaches =
        |factor: u8| width * u64::from(factor) >= wide && height * u64::from(factor) >= high;
    Some(
        [2, 3]
            .into_iter()
            .find(|&factor| reaches(factor))
            .unwrap_or(4),
    )
}

/// Whether `track` is one of picture with a clip cut from the media `media`.
fn holds(track: &crate::project::Track, media: &str) -> bool {
    track.kind == crate::project::TrackKind::Video
        && track
            .clips
            .iter()
            .any(|clip| clip.media().is_some_and(|id| id == media))
}

/// The width and the height of the largest timeline (by area) of `project` that holds a clip of
/// the media `media`, the first of the largest in the project's order; none where none does.
fn largest_holding(project: &crate::project::Project, media: &str) -> Option<(u32, u32)> {
    let mut largest: Option<(u64, (u32, u32))> = None;
    for timeline in &project.timelines {
        if !timeline.tracks.iter().any(|track| holds(track, media)) {
            continue;
        }
        let area = u64::from(timeline.width) * u64::from(timeline.height);
        if largest.is_none_or(|(most, _)| area > most) {
            largest = Some((area, (timeline.width, timeline.height)));
        }
    }
    largest.map(|(_, size)| size)
}

/// For each media that a timeline of `project` holds a clip of, the width and the height of
/// the largest such timeline, as [`largest_holding`] finds it: of one pass over the clips of
/// every timeline.
fn largest_of_each(
    project: &crate::project::Project,
) -> std::collections::BTreeMap<&str, (u32, u32)> {
    let mut largest: std::collections::BTreeMap<&str, (u64, (u32, u32))> =
        std::collections::BTreeMap::new();
    for timeline in &project.timelines {
        let area = u64::from(timeline.width) * u64::from(timeline.height);
        let size = (timeline.width, timeline.height);
        let tracks = timeline
            .tracks
            .iter()
            .filter(|track| track.kind == crate::project::TrackKind::Video);
        for clip in tracks.flat_map(|track| &track.clips) {
            let Some(media) = clip.media() else {
                continue;
            };
            let entry = largest.entry(media.as_str()).or_insert((area, size));
            // Only a larger timeline replaces the first of its area that was met.
            if area > entry.0 {
                *entry = (area, size);
            }
        }
    }
    largest
        .into_iter()
        .map(|(media, (_, size))| (media, size))
        .collect()
}

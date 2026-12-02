//! The regions of pictures (video spec §14, §16): Magic Mask and the parts of people, Depth Map
//! and Relight, Object Removal, Face Refinement, `IntelliTrack` and Audio Panning to Video. A parent
//! of the region modules and their shared enumeration of the source frames actually shown.

pub mod depth;
pub mod face;
pub mod intellitrack;
pub mod magic_mask;
pub mod pan;
pub mod removal;

use columbina_ai::ranges::Ranges;
use columbina_model::resolve::Content;
use columbina_model::{Clip, Media, Project, Timeline};

/// The frames of the timeline at which `clip` may be seen: its own, and those of the transitions
/// about it that show it past its ends.
fn shown_span(timeline: &Timeline, clip: &Clip) -> (i64, i64) {
    let (mut before, mut after) = (0_i64, 0_i64);
    let tracks = timeline
        .tracks
        .iter()
        .filter(|track| track.clips.iter().any(|each| each.id == clip.id));
    for transition in tracks.flat_map(|track| &track.transitions) {
        let (left, right) = transition.handles();
        if transition.left == clip.id {
            after = after.max(left);
        }
        if transition.right == clip.id {
            before = before.max(right);
        }
    }
    (
        clip.start.saturating_sub(before),
        clip.end().saturating_add(after),
    )
}

/// The source frames of `media` that `clip` of `timeline` shows: of each frame where it may be
/// seen, the picture of its layer and, between two, the second too; frame 0 of a still.
pub(super) fn shown_frames(
    project: &Project,
    timeline: &Timeline,
    clip: &Clip,
    media: &Media,
) -> Ranges {
    let mut frames = Ranges::new();
    let Some(video) = media.facts.video.as_ref() else {
        return frames;
    };
    if video.still {
        frames.add(0, 0);
        return frames;
    }
    let frame_of =
        |tick: i64| columbina_model::span::media_frame(tick, video.rate, media.facts.duration);
    let (from, to) = shown_span(timeline, clip);
    for at in from..to {
        for layer in crate::render::clip_layers(project, timeline, &clip.id, at) {
            let Content::Media { media: of, tick } = &layer.content else {
                continue;
            };
            if *of != media.id {
                continue;
            }
            let frame = frame_of(*tick);
            frames.add(frame, frame);
            if let Some(blend) = layer.blend {
                let second = frame_of(blend.tick);
                frames.add(second, second);
            }
        }
    }
    frames
}

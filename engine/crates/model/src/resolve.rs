//! What is seen at a frame of a timeline and heard between two of its samples, worked out from
//! the timeline alone: the player and the renderer both ask this, so that what is played is what
//! is rendered.
//!
//! # Picture
//!
//! The tracks of picture that are on are stacked in their order, the first at the bottom; a
//! track shows the clip that covers the frame, if it is on. A clip shows the place in its media
//! that [`span::source_tick`] gives, at its transform, at its opacity times its fades: it fades in
//! from nothing at its first frame over `fade_in` frames, and out to nothing at its last over
//! `fade_out`. A clip with speed points ([`crate::retime`]) shows the places of their path: one
//! picture all through a freeze, and its pictures the other way where a segment plays backward.
//!
//! The place of a frame may lie between two pictures of the media: of a clip that plays slower
//! than its media, or whose media has another rate of frames than the timeline. A clip shows
//! there what its Retime Process says ([`crate::retime::RetimeProcess`]): the picture that the
//! place is in, alone, or, with Frame Blend, that picture mixed with the one after it by how
//! far between them the place lies ([`Blend`], counted by [`span::Reading::between`]); with
//! Optical Flow, the same two pictures by the same weight, each moved along the motion between
//! them before they are mixed ([`Blend::flow`]). The two are mixed as the media has them, before
//! the transform, the crop and the grade of the clip, which are done to the mixed picture as
//! they are to one. A frame whose place is where a picture begins, a frame of a freeze, and a
//! clip of a still give the layer that they always gave, with nothing to mix.
//!
//! A clip that has a composition ([`crate::fusion`]) gives it with its layer, as it is at the
//! frame ([`Fused`]): the nodes that its picture is made of, each with its settings as numbers,
//! at the frame of the keys of the clip. The content of the layer is then what a `media_in` of
//! the composition shows, the source of the clip as a clip without a composition shows it, and
//! the picture of the layer is what comes out of the composition, to which the transform, the
//! crop, the composite mode and the opacity of the layer are done as they are to a source. A
//! layer of a clip without a composition has none, and is as it always was.
//!
//! A clip that has a stabilizer with an analysis ([`crate::stabilize`]) gives with its layer
//! where the stabilizer puts each point of its picture at the frame ([`Layer::stabilize`]),
//! worked out from the frame of its source that the frame shows. Where that moves the picture,
//! the layer has a composition: the clip's own, or the one that a clip has at first, in which
//! what comes out of the composition is drawn through the stabilizer ([`Fused::stabilized`]):
//! the stabilizer reads what the `media_out` read, and the `media_out` reads the stabilizer. So
//! the picture is stabilized after the composition, and before the grade, the transform, the
//! crop and the composite mode of the clip; the `media_in` shows the source as it is, and so
//! does the composition of the clip made for the Fusion page ([`fused_for`]). Where the
//! stabilizer moves nothing, as at every frame of a clip at no Strength, the composition of the
//! layer is as it would be without it.
//!
//! A clip of Optical Flow or of camera raw that has no composition, and that its stabilizer
//! does not move, is drawn through an intermediate picture of its source where its mark and the
//! mode of the render cache ask for it to be cached ([`crate::render_cache::held`], RC16): its
//! layer has the composition that a clip has at first, with what comes out of it held as a
//! picture of its own ([`Fused::held`]), so that its source is drawn by itself, as the source of
//! a composition is, and the cache keeps what it draws. The route is the model's, as every part
//! of a layer is, so that preview and export draw such a clip alike, whether a picture of it is
//! in the cache or not.
//!
//! A clip that is cut from a track of another timeline ([`Source::Nested`]) shows what that
//! track shows, as a picture of its own ([`Nested`]): the frame of that timeline that its frame
//! shows is found as the place in media is, from where it begins and at its speed or along its
//! speed points ([`span::Reading::tick`], in the ticks of that timeline's frames), and the layers
//! of the track there are those that [`video_of_track_at`] gives of that timeline, each of a
//! clip of it with all that it has: its grade, transform, crop, composition, stabilizer, fades
//! and speed, and the transitions of the track. They are put together on a picture of the size
//! of that timeline, which is then the picture of the layer of the clip, to which its own
//! transform, crop, composite mode, opacity, fades, composition, stabilizer and grade are done
//! as they are to a picture of media. Where the frame lies before the first of that timeline,
//! or the track holds nothing there or is off, the picture is black; a clip that is come to
//! deeper than [`DEEPEST`] timelines shows a black picture, of nothing below it. It shows one
//! picture of that timeline at a frame, whatever its Retime Process: no two are mixed.
//!
//! A transition lies over the frames that [`Transition::handles`] gives about its cut, and there
//! both of its clips are shown, each going on beyond its end with frames of its media. Over a
//! transition of `length` frames, frame `i` of it is `(i + 1) / (length + 1)` of the way through
//! it. A dissolve pairs the graded layers and interpolates their premultiplied colour and
//! alpha before laying the pair over the lower tracks, which are hidden where both are opaque
//! throughout. A dip shows the left clip with a colour over it that comes up to opaque by the middle,
//! and then the right clip with the colour over it going away; the colour is a layer of its own,
//! named by the transition. So a track shows two layers at most, at a transition.
//!
//! A Smooth Cut shows the two layers of a dissolve, of its opacities and handles, but for their
//! pictures: each shows one morph, from the picture of the left clip to that of the right one,
//! as far of the way as the transition is through ([`Morph`]), each graded by its own clip; so
//! where the two grades are the same, the frame is that morph graded. Its mode says which
//! pictures are morphed: of Faster, the last picture of the left clip before the cut and the
//! first of the right clip after it, at every frame of it; of Better, those that the dissolve
//! shows. Whoever draws the layers morphs only two pictures laid out and coded alike, and
//! dissolves the two as they are otherwise.
//!
//! # Sound
//!
//! Each clip of a track of sound that is heard, if it is on, sounds from the sample that its
//! first frame starts at to the one that the frame after its last starts at, each rounded down;
//! and further at a crossfade, as far as the transition goes on beyond it. A track is heard if it
//! is on, is not muted, and is soloed or solo-safe while any track of sound of its timeline is
//! soloed (p. 3885). It is given as a piece: where in its media it is read from, at what speed
//! and which way (see [`span::source_sample`]), its pan, and its gain over the samples of the
//! piece. The gain is that of the clip, at the time of its source that the sample is read from
//! where it has keyframes, times its fades, which rise from nothing at its first sample and fall
//! to nothing at the end of its last frame along their curves ([`crate::audio::AudioFade`]), times
//! the crossfades at its ends, which mix the two clips at their levels: at +3 dB, the left clip
//! by the cosine and the right by the sine of how far through the crossfade a sample is, a
//! quarter turn at the end (see [`CrossfadeLevel`]). The gain is drawn as straight lines between
//! points, eight to a crossfade.
//!
//! A piece is read at one speed, one way. A clip with speed points ([`crate::retime`]) sounds
//! along their path, and gives a piece for each of its segments that plays, at the speed and the
//! direction of the segment; a freeze gives none, and is silent. The pieces of such a clip
//! follow one another with no sample between them where its segments do, and what they read has
//! no jump at a speed point ([`crate::retime::Sounding`]). Its gain is one, over the whole of
//! the clip, and each of its pieces has it: its fades rise from its first sample and fall to
//! its last, whatever speed points lie between, and its keyframes are read at the time of its
//! source, which rises, stands still or falls as its segments go.
//!
//! A clip of sound that is cut from a track of another timeline ([`Source::Nested`]) gives the
//! pieces of the clips of that track over the samples of that timeline that it reads, each of a
//! clip of that timeline by its own id, with all of its own (its media, speed, pan, gain, fades
//! and the crossfades of that track), moved onto the samples of this timeline, with the gain of
//! the clip itself (its loudness, fades and crossfades) on top ([`AudioPiece::outer`],
//! [`Envelope::at`]). So far only a clip that plays at its own speed, forward and with no speed
//! points, cut from a timeline of the rate of samples of its own, gives any; and nothing is
//! followed deeper than [`DEEPEST`] timelines. The strips, buses and automation of that
//! timeline are not heard: they are its mixer's.
//!
//! The strips, buses and automation of the timeline are not here: they are the mixer's.

use std::collections::HashMap;
use std::sync::Arc;

use crate::audio::{gain_of_db, AudioFade, AudioParam, CrossfadeLevel};
use crate::footage::DEEPEST;
use crate::fusion::{size_of, Composition, Fused};
use crate::grade::Composite;
use crate::keyframes::KeyClock;
use crate::motion::{SmoothCut, SmoothMode};
use crate::project::{
    Clip, Cropped, Cue, Id, Media, Placed, Project, Rgba, Source, Styled, Timeline, Track,
    TrackKind, Transition, TransitionKind,
};
use crate::retime::{RetimeProcess, Sounding};
use crate::shared::Shared;
use crate::span::{self, Reading, Share};
use crate::stabilize::{self, Matrix};
use crate::time::Rate;

mod index;

use index::TrackLookup;
pub use index::{Indexed, Snapshot};

/// What a layer shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// A frame of media: the one at `tick`, in ticks of the scale of its duration.
    Media {
        /// The media.
        media: Id,
        /// The place of the frame in it.
        tick: i64,
    },
    /// A title.
    Title {
        /// What it says.
        text: String,
        /// How it is drawn at the frame: the settings of its style that have keys are the
        /// numbers that they are there.
        style: Styled,
    },
    /// A colour over the whole picture.
    Color {
        /// The colour.
        rgba: Rgba,
    },
    /// What a track of another timeline shows, put together on a picture of its own: that of a
    /// clip cut from that track ([`Source::Nested`]).
    Nested(Box<Nested>),
}

/// What a clip that is cut from a track of another timeline shows at a frame
/// ([`Content::Nested`]): the layers of that track at a frame of its timeline, which are put
/// together, from the bottom up, on a picture of `size` that is black at first, as the picture
/// of a timeline is. That picture is the picture of the layer, as one of media is.
#[derive(Clone, Debug, PartialEq)]
pub struct Nested {
    /// The other timeline.
    pub timeline: Id,
    /// Its track.
    pub track: Id,
    /// The frame of that timeline that is shown, which may lie before its first or after its
    /// last.
    pub frame: i64,
    /// The width and the height of the picture: those of that timeline.
    pub size: (u32, u32),
    /// What the track shows at `frame`, from the bottom up, as [`video_of_track_at`] gives it
    /// of that timeline: one layer, two at a transition, or none. Each is of a clip of that
    /// timeline, by its own id, or of the colour of a transition of the track; one may be
    /// another such picture, of a clip of that track that is cut from a third timeline. None
    /// where the clip is come to deeper than [`DEEPEST`] timelines.
    pub layers: Vec<Layer>,
}

/// A picture to be put on the picture of a timeline at a frame, over those before it.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// The clip that it is of, or the transition whose colour it is.
    pub clip: Id,
    /// The track that it is on.
    pub track: Id,
    /// What it shows.
    pub content: Content,
    /// Where it is put: the transform of the clip.
    pub transform: Placed,
    /// How much of it is cut away at each side, at the frame.
    pub crop: Cropped,
    /// How it is laid over the layers below it.
    pub composite: Composite,
    /// How opaque it is, from 0 to 1: the opacity of the clip times its fades and the
    /// transition that it is in.
    pub opacity: f32,
    /// On the incoming layer, the outgoing clip and incoming weight. Its opacity
    /// includes this weight so an unavailable left side fades from clear.
    pub dissolve: Option<(Id, f32)>,
    /// The picture of its media that the one of its content is mixed with, where its clip
    /// shows two (Frame Blend, Optical Flow) and the frame lies between them; none of any
    /// other layer.
    pub blend: Option<Blend>,
    /// The composition of its clip at the frame, where the clip has one: the picture of the
    /// layer is then what comes out of it, made of its content. Where the stabilizer moves the
    /// picture ([`Layer::stabilize`]) it is that composition, or the one that a clip has at
    /// first, with what comes out of it drawn through the stabilizer ([`Fused::stabilized`]).
    /// Of a clip that is drawn through an intermediate picture of its source
    /// ([`crate::render_cache::held`]), the one that a clip has at first, with what comes out of
    /// it held as a picture of its own ([`Fused::held`]). None of a clip that has none of these,
    /// and of the colour of a transition.
    pub fusion: Option<Fused>,
    /// Where the stabilizer of its clip puts each point of the picture that its composition
    /// makes (of its content, where it has none) at the frame
    /// ([`crate::stabilize::transform_of`]), in shares of the picture. None of a clip that has
    /// no stabilizer or no analysis, of a title, a colour and a still, and of the colour of a
    /// transition.
    pub stabilize: Option<Matrix>,
    /// Of a layer of a Smooth Cut, the picture of the other clip that its own is morphed with;
    /// none of any other layer. A layer with one has no [`Layer::blend`].
    pub morph: Option<Morph>,
}

/// The second picture of a layer of media whose clip is retimed by Frame Blend
/// ([`RetimeProcess::FrameBlend`]) or Optical Flow ([`RetimeProcess::OpticalFlow`]), at a frame
/// whose place lies between two pictures: the layer shows `(1 - weight)` of the picture of its
/// content and `weight` of this one, mixed as the media has them, before anything else is done
/// to the layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blend {
    /// The place of the second picture in the media, in ticks of the scale of its duration:
    /// where the picture after that of the content begins.
    pub tick: i64,
    /// How much of the second picture is shown: above 0 and below 1.
    pub weight: f32,
    /// Whether the two are put together along the motion between them (Optical Flow): each
    /// moved to where it would be at the place, `weight` of the way from the first to the
    /// second, before they are mixed. Else they are mixed as they are (Frame Blend).
    pub flow: bool,
}

/// Of a layer of a Smooth Cut: the picture of the other clip that it is morphed with. The two
/// layers of the transition show one morph, from the picture of the left clip to that of the
/// right one, `weight` of the way, made of the picture of the layer's content and this one.
#[derive(Clone, Debug, PartialEq)]
pub struct Morph {
    /// The other clip, by its id.
    pub clip: Id,
    /// The media of the other side's picture.
    pub media: Id,
    /// The place of the other side's picture in its media, in ticks of the scale of its
    /// duration.
    pub tick: i64,
    /// How far from the left clip's picture to the right's the morph is at this frame:
    /// `(k + 1) / (n + 1)` at frame `k` of a Smooth Cut of `n` frames.
    pub weight: f32,
    /// Whether this layer is the left clip's.
    pub left: bool,
    /// The settings of the Smooth Cut: its mode, and whether its in-betweens are made by Speed
    /// Warp.
    pub settings: SmoothCut,
}

/// What is seen at frame `frame` of a timeline of `project`: the layers of its tracks of picture
/// that are on, from the bottom up. A track shows one layer, or two at a transition.
#[must_use]
pub fn video_at(t: &Timeline, project: &Project, frame: i64) -> Vec<Layer> {
    let mut layers = vec![];
    for track in &t.tracks {
        if track.kind == TrackKind::Video && track.enabled {
            track_at(t, project, track, frame, &mut layers);
        }
    }
    layers
}

/// What one track of picture of a timeline shows at a frame, as [`video_at`] has it for that
/// track: one layer, two at a transition, or none. It reads no other track, so that a reader of
/// one track need not copy the timeline to ask.
#[must_use]
pub fn video_of_track_at(t: &Timeline, project: &Project, track: &Track, frame: i64) -> Vec<Layer> {
    let mut layers = vec![];
    if track.kind == TrackKind::Video && track.enabled {
        track_at(t, project, track, frame, &mut layers);
    }
    layers
}

/// The composition of `clip`, a clip of timeline `t` of `project`, as it is at frame `frame`
/// of the timeline, made for the picture of its node `node`: what a viewer of that node shows
/// ([`Composition::at_node`]). With no node, or with its `media_out`, it is what comes out of
/// the composition, as the layer of a clip without a stabilizer has it ([`Layer::fusion`]), but
/// for the hold that the composition of the layer of a clip drawn through an intermediate
/// picture of its source ends in ([`Fused::held`]), which the Fusion page does not show.
///
/// It is at the frame of the keys of the clip, as the layer has it. A clip that has no
/// composition is taken to have the one that a clip has at first, a `media_in` linked to a
/// `media_out` (by their ids there, [`crate::fusion::MEDIA_IN`] and
/// [`crate::fusion::MEDIA_OUT`]), which shows its source. It is not stabilized: the stabilizer
/// of the clip is done after the composition ([`Layer::fusion`]), and the Fusion page shows
/// the picture as it was shot, its source and each node as the composition makes it of that.
/// None where the composition has no such node.
#[must_use]
pub fn fused_for(
    t: &Timeline,
    project: &Project,
    clip: &Clip,
    frame: i64,
    node: Option<&str>,
) -> Option<Fused> {
    let first = Composition::default();
    let composition = clip.fusion.as_ref().unwrap_or(&first);
    // A composition with no keys is the same at every frame: the clock is not asked.
    let at = if composition.is_animated() {
        KeyClock::of(clip, project, t.rate).at(frame)
    } else {
        0
    };
    #[allow(
        clippy::cast_precision_loss,
        reason = "a frame of keys is within 2^53 of 0"
    )]
    let at = at as f64;
    // The size of its pictures, which a Tracker and a centre that follows one read.
    let size = size_of(clip, project, t);
    match node {
        Some(node) => composition.at_node_size(node, at, size),
        None => Some(composition.at_size(at, size)),
    }
}

/// The layers of a track at a frame, found by looking through its transitions and its clips: the
/// first of its transitions, in their order, that has both its clips and lies over the frame,
/// or else the first of its clips that covers the frame. An index of the timeline
/// ([`Indexed`], [`Snapshot`]) gives the same without looking through them.
fn track_at(t: &Timeline, project: &Project, track: &Track, frame: i64, layers: &mut Vec<Layer>) {
    track_deep(t, project, track, frame, layers, 0);
}

/// The layers of a track at a frame, as [`track_at`] finds them, of a timeline that is come to
/// `depth` timelines deep: 0 for the timeline asked of, and one more for the timeline of a
/// track that a clip of it is cut from ([`Nested`]).
fn track_deep(
    t: &Timeline,
    project: &Project,
    track: &Track,
    frame: i64,
    layers: &mut Vec<Layer>,
    depth: u8,
) {
    for transition in &track.transitions {
        let Some((left, right)) = clips_of(track, transition) else {
            continue;
        };
        let (start, end) = lies_over(transition, right.start);
        if !(start..end).contains(&frame) {
            continue;
        }
        across(
            t,
            project,
            track,
            (transition, left, right),
            (frame, start, depth),
            layers,
        );
        return;
    }
    if let Some(clip) = track.clips.iter().find(|c| {
        crate::count::looked();
        c.start <= frame && frame < c.end()
    }) {
        layers.extend(layer(t, project, track, clip, frame, (1.0, depth)));
    }
}

/// The layers of a track at `frame`, which a transition of it lies over from frame `start`:
/// the transition, the clip that ends at its cut and the clip that starts there; of a timeline
/// come to `depth` timelines deep ([`track_deep`]).
fn across(
    t: &Timeline,
    project: &Project,
    track: &Track,
    (transition, left, right): (&Transition, &Clip, &Clip),
    (frame, start, depth): (i64, i64, u8),
    layers: &mut Vec<Layer>,
) {
    let through = ratio(apart(frame, start) + 1, i128::from(transition.length) + 1);
    let colour = match transition.kind {
        TransitionKind::DipBlack => Rgba([0, 0, 0, 255]),
        TransitionKind::DipWhite => Rgba([255, 255, 255, 255]),
        TransitionKind::Dissolve | TransitionKind::Crossfade => {
            let first = layer(t, project, track, left, frame, (1.0, depth));
            let second = layer(t, project, track, right, frame, (through, depth));
            dissolve(first, second, through, layers);
            return;
        }
        TransitionKind::SmoothCut => {
            let ends = (transition, left, right);
            smooth_cut(t, project, track, ends, (frame, through, depth), layers);
            return;
        }
    };
    let (shown, dipped) = if through < 0.5 {
        (left, through * 2.0)
    } else {
        (right, (1.0 - through) * 2.0)
    };
    layers.extend(layer(t, project, track, shown, frame, (1.0, depth)));
    layers.push(Layer {
        dissolve: None,
        clip: transition.id.clone(),
        track: track.id.clone(),
        content: Content::Color { rgba: colour },
        transform: Placed::NONE,
        crop: Cropped::NONE,
        composite: Composite::Normal,
        opacity: unit(dipped),
        blend: None,
        fusion: None,
        stabilize: None,
        morph: None,
    });
}

fn dissolve(
    mut first: Option<Layer>,
    mut second: Option<Layer>,
    through: f64,
    layers: &mut Vec<Layer>,
) {
    if let Some(left) = &mut first {
        if let Some(right) = &mut second {
            right.dissolve = Some((left.clip.clone(), unit(through)));
        } else {
            left.opacity *= unit(1.0 - through);
        }
    }
    layers.extend(first);
    layers.extend(second);
}

/// The layers of a Smooth Cut at `frame`, `through` of the way through it, on a timeline come
/// to `depth` timelines deep: those of a dissolve, of its opacities, handles and all, but for
/// their pictures. Each shows the same morph ([`Morph`]), from the picture of the left clip to
/// that of the right clip: with [`SmoothMode::Faster`], the left clip's last picture before the
/// cut and the right clip's first after it, at every frame of it; with [`SmoothMode::Better`],
/// the pictures that the dissolve shows. Neither has a second picture to mix: a clip retimed by
/// Frame Blend or Optical Flow shows the picture that the place is in. Where either clip is off,
/// or does not show a picture of media there, they are the layers of a dissolve.
fn smooth_cut(
    t: &Timeline,
    project: &Project,
    track: &Track,
    (transition, left, right): (&Transition, &Clip, &Clip),
    (frame, through, depth): (i64, f64, u8),
    layers: &mut Vec<Layer>,
) {
    let (mut first, mut second) = match (
        layer(t, project, track, left, frame, (1.0, depth)),
        layer(t, project, track, right, frame, (through, depth)),
    ) {
        (Some(first), Some(second)) => (first, second),
        (first, second) => {
            dissolve(first, second, through, layers);
            return;
        }
    };
    let settings = transition.smooth.unwrap_or(SmoothCut::DEFAULT);
    if settings.mode == SmoothMode::Faster {
        let cut = right.start;
        first.content = picture_at(t, project, left, cut - 1).unwrap_or(first.content);
        second.content = picture_at(t, project, right, cut).unwrap_or(second.content);
        for (target, clip, at) in [(&mut first, left, cut - 1), (&mut second, right, cut)] {
            if let Some(frozen) = layer(t, project, track, clip, at, (1.0, depth)) {
                target.stabilize = frozen.stabilize;
                target.fusion = frozen.fusion;
            }
        }
    }
    let ends = match (&first.content, &second.content) {
        (
            Content::Media {
                media: of_left,
                tick: at_left,
            },
            Content::Media {
                media: of_right,
                tick: at_right,
            },
        ) => Some(((of_left.clone(), *at_left), (of_right.clone(), *at_right))),
        _ => None,
    };
    if let Some(((of_left, at_left), (of_right, at_right))) = ends {
        let weight = unit(through);
        first.morph = Some(Morph {
            clip: right.id.clone(),
            media: of_right,
            tick: at_right,
            weight,
            left: true,
            settings,
        });
        second.morph = Some(Morph {
            clip: left.id.clone(),
            media: of_left,
            tick: at_left,
            weight,
            left: false,
            settings,
        });
        first.blend = None;
        second.blend = None;
    }
    dissolve(Some(first), Some(second), through, layers);
}

/// The picture of media that `clip`, a clip of timeline `t`, shows at `frame`: the one that the
/// place of the frame is in, as Nearest shows it, beyond the ends of the clip too. None of a
/// clip that is not of media.
fn picture_at(t: &Timeline, project: &Project, clip: &Clip, frame: i64) -> Option<Content> {
    let Source::Media { media, source_in } = &clip.source else {
        return None;
    };
    let found = project.media.iter().find(|m| m.id == *media)?;
    let tick = visible_tick(
        &Reading::of(clip),
        found,
        frame - clip.start,
        t.rate,
        source_in.scale,
    );
    Some(Content::Media {
        media: media.clone(),
        tick,
    })
}

fn visible_tick(reading: &Reading, media: &Media, k: i64, rate: Rate, scale: u32) -> i64 {
    let duration = media.facts.duration;
    if let Some(video) = media
        .facts
        .video
        .as_ref()
        .filter(|v| !v.still && duration.scale == scale)
    {
        reading.picture_tick(k, rate, video.rate, duration)
    } else {
        reading.tick(k, rate, scale)
    }
}

/// A clip as it is seen at a frame, which may be beyond its ends at a transition, at `share` of
/// its opacity, on a timeline come to `depth` timelines deep ([`track_deep`]); or none if it
/// is off.
fn layer(
    t: &Timeline,
    project: &Project,
    track: &Track,
    clip: &Clip,
    frame: i64,
    (share, depth): (f64, u8),
) -> Option<Layer> {
    if !clip.enabled {
        return None;
    }
    let k = frame - clip.start;
    let mut blend = None;
    // A transform, a crop, the style of a title and a composition with no keys are the same
    // at every frame: the clock is not asked.
    let keyed = clip.transform.is_animated()
        || clip.crop.is_animated()
        || matches!(&clip.source, Source::Title { style, .. } if style.is_animated())
        || clip.fusion.as_ref().is_some_and(Composition::is_animated);
    let at = if keyed {
        KeyClock::of(clip, project, t.rate).at(frame)
    } else {
        0
    };
    #[allow(
        clippy::cast_precision_loss,
        reason = "a frame of keys is within 2^53 of 0"
    )]
    let at = at as f64;
    // Whether it is drawn through an intermediate picture of its source, which only a clip of
    // media may be (RC16).
    let mut held = false;
    let content = match &clip.source {
        Source::Media { media, source_in } => {
            let found = project.media.iter().find(|m| {
                crate::count::looked();
                m.id == *media
            })?;
            held = crate::render_cache::held_with(project.cache, clip, found);
            // The place that the frame shows, as `span::source_tick` counts it.
            let reading = Reading::of(clip);
            let tick = if clip.retime_process.shows_two() {
                let flow = clip.retime_process == RetimeProcess::OpticalFlow;
                match second_picture(&reading, found, k, t.rate, source_in.scale, flow) {
                    // The place is where the picture after begins: that one is shown, alone.
                    Some(second) if second.weight >= 1.0 => second.tick,
                    second => {
                        blend = second;
                        reading.tick(k, t.rate, source_in.scale)
                    }
                }
            } else {
                visible_tick(&reading, found, k, t.rate, source_in.scale)
            };
            Content::Media {
                media: media.clone(),
                tick,
            }
        }
        Source::Title { text, style } => Content::Title {
            text: text.clone(),
            style: style.at(at),
        },
        Source::Color { color } => Content::Color { rgba: *color },
        Source::Nested {
            timeline,
            track: named,
            source_in,
        } => Content::Nested(Box::new(nested(
            project,
            (timeline, named),
            (
                Reading::of(clip).tick(k, t.rate, source_in.scale),
                source_in.scale,
            ),
            depth,
        )?)),
    };
    let (placed, cropped) = (clip.transform.at(at), clip.crop.at(at));
    let stabilize = stabilize::transform_of(clip, project, t.rate, frame);
    Some(Layer {
        dissolve: None,
        clip: clip.id.clone(),
        track: track.id.clone(),
        content,
        transform: placed,
        crop: cropped,
        composite: clip.composite,
        opacity: unit(placed.opacity * faded(clip, k) * share),
        blend,
        fusion: composed(clip, (at, size_of(clip, project, t)), stabilize, held),
        stabilize,
        morph: None,
    })
}

/// What track `named` of timeline `timeline` of `project` shows at place `tick` of that
/// timeline, in ticks of `scale`, to a clip of it on a timeline come to `depth` timelines deep:
/// the frame that the place is in (rounded down: in the scale of a project, a frame of that
/// timeline is a whole number of ticks, [`crate::footage::nested_scale`]), and the layers of
/// the track there, found as a timeline asked of finds them, one timeline deeper. None where
/// the project has not that timeline or that track, as a clip of media that it has not gives
/// no layer. A track that is off shows nothing, and nothing is followed deeper than
/// [`DEEPEST`]: the picture is then black.
fn nested(
    project: &Project,
    (timeline, named): (&str, &str),
    (tick, scale): (i64, u32),
    depth: u8,
) -> Option<Nested> {
    let other = project.timelines.iter().find(|o| {
        crate::count::looked();
        o.id == timeline
    })?;
    let track = other.tracks.iter().find(|r| r.id == named)?;
    let frame = frame_of(tick, other.rate, scale);
    let mut layers = vec![];
    if depth < DEEPEST && track.kind == TrackKind::Video && track.enabled {
        track_deep(other, project, track, frame, &mut layers, depth + 1);
    }
    Some(Nested {
        timeline: other.id.clone(),
        track: track.id.clone(),
        frame,
        size: (other.width, other.height),
        layers,
    })
}

/// The frame of a timeline of `rate` that place `tick` of it, in ticks of `scale`, is in:
/// counted from its first, and rounded down.
fn frame_of(tick: i64, rate: Rate, scale: u32) -> i64 {
    let whole = i128::from(scale) * i128::from(rate.den);
    if whole == 0 {
        return 0;
    }
    let frame = (i128::from(tick) * i128::from(rate.num)).div_euclid(whole);
    let most = if frame < 0 { i64::MIN } else { i64::MAX };
    i64::try_from(frame).unwrap_or(most)
}

/// The composition of `clip` at `at`, a frame of its keys, its pictures of `size` pixels:
/// the clip's own, or, where `stabilize` moves the picture and the clip has none, the one that
/// a clip has at first; and in either, what comes out of it drawn through `stabilize`
/// ([`Fused::stabilized`]). Of a clip that has none and is not moved, where it is `held`
/// ([`crate::render_cache::held`]), the one that a clip has at first, what comes out of it held
/// as a picture of its own ([`Fused::held`]); and else none.
fn composed(
    clip: &Clip,
    (at, size): (f64, (u32, u32)),
    stabilize: Option<Matrix>,
    held: bool,
) -> Option<Fused> {
    let moved = stabilize.filter(stabilize::moves);
    let first = Composition::default();
    let composition = match (&clip.fusion, moved) {
        (Some(composition), _) => composition,
        (None, Some(_)) => &first,
        (None, None) if held => return Some(first.at_size(at, size).held()),
        (None, None) => return None,
    };
    let fused = composition.at_size(at, size);
    Some(match moved {
        Some(matrix) => fused.stabilized(matrix),
        None => fused,
    })
}

/// The picture of `media` after the one that frame `k` of a clip shows, and how much of it a
/// clip that shows two pictures shows there ([`RetimeProcess::FrameBlend`],
/// [`RetimeProcess::OpticalFlow`] where `flow`), on a timeline of `rate`: none where the place
/// of the frame lies between no two pictures of the media ([`Reading::between`]), and none of
/// media whose picture is a still, or whose places are not counted in `scale`, that of where
/// the clip begins. A weight of 1 is the picture after alone.
fn second_picture(
    reading: &Reading,
    media: &Media,
    k: i64,
    rate: Rate,
    scale: u32,
    flow: bool,
) -> Option<Blend> {
    let video = media.facts.video.as_ref().filter(|video| !video.still)?;
    let duration = media.facts.duration;
    if duration.scale != scale {
        return None;
    }
    let between = reading.between(k, rate, video.rate, duration)?;
    let Share { num, den } = between.share;
    Some(Blend {
        tick: between.tick,
        weight: single(ratio(num.into(), den.into())),
        flow,
    })
}

/// How far a clip is faded in and out at its frame `k`: from 0, at its first frame and its last,
/// to 1.
fn faded(clip: &Clip, k: i64) -> f64 {
    let rise = |frames: i64, over: i64| {
        if over > 0 {
            ratio(frames.into(), over.into()).clamp(0.0, 1.0)
        } else {
            1.0
        }
    };
    rise(k, clip.fade_in) * rise(clip.length - 1 - k, clip.fade_out)
}

/// A share as an `f32` from 0 to 1.
fn unit(share: f64) -> f32 {
    single(share.clamp(0.0, 1.0))
}

/// A number of frames or samples over another, as near as doubles hold them.
#[allow(clippy::cast_precision_loss, reason = "a share, which needs no more")]
fn ratio(part: i128, whole: i128) -> f64 {
    part as f64 / whole as f64
}

/// How far `b` is before `a`, which an `i64` may not hold.
fn apart(a: i64, b: i64) -> i128 {
    i128::from(a) - i128::from(b)
}

/// An opacity, a gain or a pan as the compositor and the mixer take it.
#[allow(clippy::cast_possible_truncation, reason = "a factor near 1")]
fn single(value: f64) -> f32 {
    value as f32
}

/// The two clips of a transition, on its track.
fn clips_of<'a>(track: &'a Track, transition: &Transition) -> Option<(&'a Clip, &'a Clip)> {
    let find = |id: &str| {
        track
            .clips
            .iter()
            .find(|c| {
                crate::count::looked();
                c.id == id
            })
            .map(|c| &**c)
    };
    Some((find(&transition.left)?, find(&transition.right)?))
}

/// The frames that a transition lies over, from the first to the one after the last, about its
/// cut.
fn lies_over(transition: &Transition, cut: i64) -> (i64, i64) {
    let (after_left, before_right) = transition.handles();
    (cut - before_right, cut + after_left)
}

/// The gain of a piece of sound over its samples. Points describe its shape for display;
/// playback evaluates the curves at each sample, independent of the requested block size.
/// Before the first point the gain is that of the first, and after the last that of the last.
///
/// A piece of a clip with speed points has the points that lie on its own samples, and the gain
/// of the whole of its clip: before the first sample that the clip sounds on the gain is that
/// of that sample, and after the last that of the last.
#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    /// Points for drawing the envelope; use [`Self::at`] for sample-accurate gain.
    pub points: Vec<(i64, f32)>,
    loudness: Loudness,
    curves: Vec<GainCurve>,
    /// The first and the last sample that the gain is worked out at, where they are not those
    /// of the first point and the last: the samples that a clip with speed points sounds on.
    whole: Option<(i64, i64)>,
    /// Of a piece of a clip of another timeline that a clip of this one is cut from
    /// ([`AudioPiece::outer`]): the gain of that piece on the samples of that timeline, and how
    /// many samples of this one a sample of it lies before (`shift` of [`Outer`]). It
    /// multiplies this gain, which is that of the clip of this timeline.
    inside: Option<Box<(Envelope, i64)>>,
}

/// The gain of a clip, apart from its fades: one factor, or keyframes of decibels read at the
/// time of its source.
#[derive(Clone, Debug, PartialEq)]
enum Loudness {
    Fixed(f64),
    Keys(SourceClock, AudioParam),
}

/// How the time of the source of a clip is found from a sample of its timeline: as
/// [`span::source_sample`] finds the sample of its media, in seconds; or, for a clip with speed
/// points, along their path ([`Sounding::seconds`]).
#[derive(Clone, Debug, PartialEq)]
struct SourceClock {
    /// The sample of the timeline that its first frame starts at.
    first: i64,
    /// The sample of the timeline that the frame after its last starts at.
    end: i64,
    reverse: bool,
    /// Where it begins in its media, in seconds.
    begins: f64,
    /// The seconds of its media that a sample of the timeline lasts.
    per_sample: f64,
    /// How the sound of a clip with speed points is read: the time is found by it, and not by
    /// the speed. The pieces of the clip share it.
    along: Option<Arc<Sounding>>,
}

impl SourceClock {
    fn of(clip: &Clip, rate: Rate, sample_rate: u32) -> Self {
        let samples = |frame: i64| samples_at(frame, rate, sample_rate);
        let begins = clip.source_in().map_or(0.0, crate::audio::param::seconds);
        Self {
            first: samples(clip.start),
            end: samples(clip.end()),
            reverse: clip.reverse,
            begins,
            per_sample: f64::from(clip.speed.num)
                / f64::from(clip.speed.den)
                / f64::from(sample_rate),
            along: None,
        }
    }

    /// The clock of a clip with speed points, whose sound is read as `sounding` has it.
    fn along(clip: &Clip, rate: Rate, sample_rate: u32, sounding: &Arc<Sounding>) -> Self {
        Self {
            along: Some(Arc::clone(sounding)),
            ..Self::of(clip, rate, sample_rate)
        }
    }

    /// The time of the source, in seconds, that sample `sample` of the timeline is read from.
    #[allow(clippy::cast_precision_loss, reason = "a time to read keys at")]
    fn seconds(&self, sample: i64) -> f64 {
        if let Some(sounding) = &self.along {
            return self.begins + sounding.seconds(sample);
        }
        let mut d = apart(sample, self.first);
        if self.reverse {
            d = apart(self.end, self.first) - 1 - d;
        }
        self.begins + d as f64 * self.per_sample
    }

    /// The sample of the timeline that reads time `seconds` of the source, rounded down.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "a place to draw a key at"
    )]
    fn sample(&self, seconds: f64) -> i64 {
        let d = ((seconds - self.begins) / self.per_sample).floor() as i64;
        if self.reverse {
            self.end.saturating_sub(1).saturating_sub(d)
        } else {
            self.first.saturating_add(d)
        }
    }

    /// The samples of the timeline that read time `seconds` of the source, into `into`: one
    /// for a clip of one speed, and for a clip with speed points one for each segment that
    /// comes by the time.
    fn samples(&self, seconds: f64, into: &mut Vec<i64>) {
        match &self.along {
            Some(sounding) => into.extend(sounding.samples_reading(seconds - self.begins)),
            None => into.push(self.sample(seconds)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct GainCurve {
    from: i64,
    to: i64,
    shape: Shape,
}

/// The shape of a fade or of a side of a crossfade.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    /// A fade, rising or falling along a curve of a skew.
    Fade {
        falling: bool,
        curve: f64,
        skew: f64,
    },
    /// A side of a crossfade, rising or falling at a level.
    Crossfade {
        falling: bool,
        level: CrossfadeLevel,
    },
}

impl Envelope {
    /// The gain at a sample of the timeline: of a piece of a clip of another timeline, that of
    /// the clip of this one times that of the clip inside, at the sample of the other timeline
    /// that it is read at.
    #[must_use]
    pub fn at(&self, sample: i64) -> f32 {
        let own = self.own_at(sample);
        match &self.inside {
            Some(inside) => own * inside.0.at(sample.saturating_sub(inside.1)),
            None => own,
        }
    }

    /// The gain of the clip of this timeline at a sample of it.
    fn own_at(&self, sample: i64) -> f32 {
        if let Some((first, last)) = self.whole {
            return self.value(sample.clamp(first, last));
        }
        match (self.points.first(), self.points.last()) {
            (Some(&(first, _)), Some(&(last, _))) => self.value(sample.clamp(first, last)),
            _ => self.value(sample),
        }
    }

    fn value(&self, sample: i64) -> f32 {
        let mut gain = match &self.loudness {
            Loudness::Fixed(gain) => *gain,
            Loudness::Keys(clock, keys) => gain_of_db(keys.value_at(clock.seconds(sample))),
        };
        for curve in &self.curves {
            let along = ratio(
                apart(sample, curve.from),
                apart(curve.to, curve.from).max(1),
            )
            .clamp(0.0, 1.0);
            gain *= match curve.shape {
                Shape::Crossfade {
                    falling: true,
                    level,
                } => level.fall(along),
                Shape::Crossfade {
                    falling: false,
                    level,
                } => level.rise(along),
                Shape::Fade {
                    falling: true,
                    curve,
                    skew,
                } => crate::audio::fade_curve(1.0 - along, curve, skew),
                Shape::Fade {
                    falling: false,
                    curve,
                    skew,
                } => crate::audio::fade_curve(along, curve, skew),
            };
        }
        single(gain.max(0.0))
    }
}

/// A clip of sound as it is heard between two samples of a timeline; or, of a clip with speed
/// points, one of its segments that plays.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioPiece {
    /// The clip.
    pub clip: Id,
    /// The track that it is on.
    pub track: Id,
    /// The media that it is read from.
    pub media: Id,
    /// The first sample of the timeline that it sounds on.
    pub from: i64,
    /// The sample of the timeline after the last that it sounds on.
    pub to: i64,
    /// The samples of the timeline that the whole of its clip sounds on between the two that
    /// were asked for, from the first to the one after the last: `from` and `to` for a clip of
    /// one speed. The pieces of a clip with speed points all have those of the clip, its
    /// freezes and all, and whatever is of the clip as a whole (its equalizer, its effects, its
    /// gain) goes on over them from piece to piece.
    pub sounds: (i64, i64),
    /// The sample of the media, at the rate of its sound, that sample `from` is read from. The
    /// samples after it are read forward, or backward if `reverse`, at `speed`.
    pub source_start: i64,
    /// How fast it plays, as the numbers of its speed.
    pub speed: (u32, u32),
    /// Whether it plays backward.
    pub reverse: bool,
    /// Where its sound is put between the left, -1, and the right, 1, at sample `from`; where
    /// its pan has keyframes, [`AudioPiece::pan_at`] gives it at each sample.
    pub pan: f32,
    /// Its gain, as a factor of the loudness of the media.
    pub gain: Envelope,
    /// Its pan where it has keyframes.
    pans: Option<(SourceClock, AudioParam)>,
    outer_pan: Option<(SourceClock, AudioParam, f32)>,
    /// Of a piece of a clip of another timeline: the clip of this timeline, cut from a track of
    /// it, that it sounds within. `clip` is then the clip of the other timeline, by its own id,
    /// whose media, speed, pan and channels it has; `track` is the track of this timeline that
    /// it sounds on; and its gain is that of both clips. None of a piece of a clip of this
    /// timeline.
    pub outer: Option<Outer>,
}

/// What a piece of a clip of another timeline is within ([`AudioPiece::outer`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Outer {
    /// The clip of the timeline asked of, cut from a track of another timeline, that the piece
    /// sounds within.
    pub clip: Id,
    /// The timeline that the clip of the piece is on: the other timeline, or one inside it.
    pub timeline: Id,
    /// How many samples of the timeline asked of a sample of that timeline lies before: the
    /// piece reads at sample `s` of the one what the clip of the piece reads at `s - shift` of
    /// its own.
    pub shift: i64,
}

impl AudioPiece {
    /// Where its sound is put between the left, -1, and the right, 1, at a sample of the
    /// timeline.
    #[must_use]
    pub fn pan_at(&self, sample: i64) -> f32 {
        // The keys of a clip of another timeline are read at the sample of that timeline.
        let inner = sample.saturating_sub(self.outer.as_ref().map_or(0, |outer| outer.shift));
        let base = match &self.pans {
            Some((clock, keys)) => single(keys.value_at(clock.seconds(inner))),
            None => self
                .outer_pan
                .as_ref()
                .map_or(self.pan, |(_, _, fixed)| *fixed),
        };
        self.outer_pan.as_ref().map_or(base, |(clock, keys, _)| {
            (base + single(keys.value_at(clock.seconds(sample)))).clamp(-1.0, 1.0)
        })
    }
}

/// The buses that a strip's sound reaches, through outputs and sends that are on and buses that
/// are not muted, and whether one of them is a main output (a bus that outputs to none) and one
/// is soloed.
fn reaches(t: &Timeline, strip: &crate::audio::Strip) -> (bool, bool) {
    let feeds = |strip: &crate::audio::Strip| -> Vec<String> {
        strip
            .outputs
            .iter()
            .filter(|o| o.on)
            .map(|o| o.bus.clone())
            .chain(strip.sends.iter().filter(|s| s.on).map(|s| s.bus.clone()))
            .collect()
    };
    let (mut main, mut soloed) = (false, false);
    let mut seen = std::collections::HashSet::new();
    let mut next = feeds(strip);
    while let Some(id) = next.pop() {
        let Some(bus) = t.buses.iter().find(|b| b.id == id) else {
            continue;
        };
        if bus.mute || !seen.insert(id) {
            continue;
        }
        soloed |= bus.solo;
        main |= bus.strip.outputs.is_empty();
        next.extend(feeds(&bus.strip));
    }
    (main, soloed)
}

/// Whether a track of sound is heard at a main output (p. 3885): it is on and not muted; its
/// sound reaches a main output through outputs and sends that are on and buses that are not
/// muted; and while any track that is on, or any bus, is soloed, it is soloed, solo-safe, or
/// feeds a soloed bus. A track that is off is not soloed, whatever it says.
///
/// This decides which tracks the mixer of the transport plays. What each path of buses does to
/// the sound (levels, a muted bus on one of two paths, a solo-safe bus of returns) is the graph's
/// (T4b).
#[must_use]
pub fn heard(t: &Timeline, track: &Track) -> bool {
    if track.kind != TrackKind::Audio || !track.enabled || track.audio.mute {
        return false;
    }
    let soloing = t
        .tracks
        .iter()
        .any(|r| r.kind == TrackKind::Audio && r.enabled && r.audio.solo)
        || t.buses.iter().any(|b| b.solo);
    let (main, feeds_soloed) = reaches(t, &track.audio.strip);
    main && (!soloing || track.audio.solo || track.audio.solo_safe || feeds_soloed)
}

/// What is heard from sample `from` of a timeline of `project` to the sample before `to`, at its
/// rate of sound: a piece of each clip that sounds then, of the tracks that are [`heard`], track
/// by track in their order and on a track in the order of their start. On a track the pieces
/// follow one another, and overlap only at a crossfade. A clip with speed points gives a piece
/// for each of its segments that plays then, in their order.
#[must_use]
pub fn audio_between(t: &Timeline, project: &Project, from: i64, to: i64) -> Vec<AudioPiece> {
    pieces_between(t, project, from, to, |track| heard(t, track))
}

/// What every track of sound that is on gives from sample `from` to the sample before `to`,
/// muted, soloed away or routed nowhere as it may be: the sound that drives a sidechain or a
/// Ducker, taken before the fader and the mute of its track (C-D5). As [`audio_between`], with no
/// track left out but those that are off.
#[must_use]
pub fn sources_between(t: &Timeline, project: &Project, from: i64, to: i64) -> Vec<AudioPiece> {
    pieces_between(t, project, from, to, |track| {
        track.kind == TrackKind::Audio && track.enabled
    })
}

/// The pieces of sound of the tracks that `taken` takes.
fn pieces_between(
    t: &Timeline,
    project: &Project,
    from: i64,
    to: i64,
    taken: impl Fn(&Track) -> bool,
) -> Vec<AudioPiece> {
    pieces_deep(t, project, (from, to), taken, 0)
}

/// The pieces of sound of the tracks of `t` that `taken` takes, from sample `from` to the one
/// before `to`, of a timeline come to `depth` timelines deep: 0 for the timeline asked of, and
/// one more for one that a clip of it is cut from a track of ([`nested_pieces`]).
fn pieces_deep(
    t: &Timeline,
    project: &Project,
    (from, to): (i64, i64),
    taken: impl Fn(&Track) -> bool,
    depth: u8,
) -> Vec<AudioPiece> {
    let mut pieces = vec![];
    // The media of the project by its id, made once, when the first clip that sounds then asks
    // for its media: a clip that does not sound then asks for none.
    let mut media_by_id: Option<HashMap<&str, &Media>> = None;
    for track in &t.tracks {
        if !taken(track) {
            continue;
        }
        // Where the transitions of the track lie, worked out once for all its clips. A track
        // with no transition has nothing to work out, and one on which two clips share an id
        // is looked through for each clip, as it always was.
        let lookup = (!track.transitions.is_empty()).then(|| TrackLookup::of(track));
        let lookup = lookup.as_ref().filter(|lookup| lookup.by_place());
        for (at, clip) in track.clips.iter().enumerate() {
            if !clip.enabled {
                continue;
            }
            let known: Known<'_> = lookup.map(|lookup| (lookup, at));
            let (before, after) = beyond(track, clip, known);
            let samples = |frame: i64| samples_at(frame, t.rate, t.sample_rate);
            let start = samples(clip.start.saturating_sub(before)).max(from);
            let end = samples(clip.end().saturating_add(after)).min(to);
            if start >= end {
                continue;
            }
            if clip.nested().is_some() {
                let asked = (t, project, depth);
                nested_pieces(asked, (track, clip, known), (start, end), &mut pieces);
                continue;
            }
            let Some(media) = clip.media() else {
                continue;
            };
            let Some(sound) = media_by_id
                .get_or_insert_with(|| first_by_id(&project.media))
                .get(media.as_str())
                .copied()
                .and_then(|m| m.facts.audio.as_ref())
            else {
                continue;
            };
            if clip.retime.is_some() {
                // A piece plays at one speed: a clip with speed points gives one for each of
                // its segments.
                pieces_along(t, track, clip, known, sound.rate, (start, end), &mut pieces);
                continue;
            }
            let pans = match &clip.pan {
                AudioParam::Fixed(_) => None,
                keys @ AudioParam::Keys(_) => {
                    Some((SourceClock::of(clip, t.rate, t.sample_rate), keys.clone()))
                }
            };
            let pan = match (&clip.pan, &pans) {
                (AudioParam::Fixed(pan), _) => single(*pan),
                (_, Some((clock, keys))) => single(keys.value_at(clock.seconds(start))),
                (_, None) => 0.0,
            };
            pieces.push(AudioPiece {
                clip: clip.id.clone(),
                track: track.id.clone(),
                media: media.clone(),
                from: start,
                to: end,
                sounds: (start, end),
                source_start: span::source_sample(clip, t.rate, start, t.sample_rate, sound.rate),
                speed: (clip.speed.num, clip.speed.den),
                reverse: clip.reverse,
                pan,
                gain: envelope(t, track, clip, known, start, end),
                pans,
                outer_pan: None,
                outer: None,
            });
        }
    }
    pieces
}
/// Enabled nested sound clips that the mixer cannot map onto this timeline.
/// The range is half-open in timeline frames, so export can inspect just its selection.
#[must_use]
pub fn unsupported_nested_audio(
    timeline: &Timeline,
    project: &Project,
    from: i64,
    to: i64,
) -> Vec<Id> {
    let mut missing = Vec::new();
    for track in &timeline.tracks {
        if track.kind != TrackKind::Audio || !track.enabled || track.audio.mute {
            continue;
        }
        for clip in &track.clips {
            if !clip.enabled || clip.start >= to || clip.end() <= from {
                continue;
            }
            let Some((id, angle)) = clip.nested() else {
                continue;
            };
            let Some(inner) = project.timelines.iter().find(|t| t.id == *id) else {
                continue;
            };
            if !inner
                .tracks
                .iter()
                .any(|t| t.id == *angle && t.enabled && t.kind == TrackKind::Audio)
            {
                continue;
            }
            if clip.retime.is_some()
                || clip.reverse
                || clip.speed.num != clip.speed.den
                || inner.sample_rate != timeline.sample_rate
            {
                missing.push(clip.id.clone());
            }
        }
    }
    missing
}

/// The pieces of `clip`, a clip of track `track` of `t` cut from a track of another timeline
/// ([`Source::Nested`]), which sounds from sample `start` of `t` to the one before `end` (its
/// crossfades taken in), on a timeline come to `depth` timelines deep, into `pieces`: those
/// that the clips of that track give over the samples of that timeline that the clip reads,
/// moved onto those of `t`, each with the gain of `clip` over its samples on top of its own
/// ([`AudioPiece::outer`]). The track of that timeline is taken where it is a track of sound
/// that is on; its mute, solo and fader are its mixer's, and are not heard here.
///
/// So far a clip gives pieces only where it plays at its own speed, forward and with no speed
/// points, and that timeline has the rate of samples of `t`: a sample of `t` then reads the
/// sample of that timeline a whole number of samples before it. Any other is not heard yet;
/// nor is anything deeper than [`DEEPEST`] timelines.
fn nested_pieces(
    (t, project, depth): (&Timeline, &Project, u8),
    (track, clip, known): (&Track, &Clip, Known<'_>),
    (start, end): (i64, i64),
    pieces: &mut Vec<AudioPiece>,
) {
    let (Some((timeline, named)), Some(_)) = (clip.nested(), clip.source_in()) else {
        return;
    };
    let one = clip.speed.num == clip.speed.den;
    if depth >= DEEPEST || clip.retime.is_some() || clip.reverse || !one {
        return;
    }
    let Some(other) = project.timelines.iter().find(|o| o.id == *timeline) else {
        return;
    };
    if other.sample_rate != t.sample_rate {
        return;
    }
    // The sample of the other timeline that sample `start` of this one reads.
    let first = span::source_sample(clip, t.rate, start, t.sample_rate, other.sample_rate);
    let shift = start.saturating_sub(first);
    let taken = |r: &Track| r.id == *named && r.kind == TrackKind::Audio && r.enabled;
    let inside = pieces_deep(
        other,
        project,
        (first, end.saturating_sub(shift)),
        taken,
        depth + 1,
    );
    if inside.is_empty() {
        return;
    }
    let gain = gain_of(t, track, clip, known, || {
        SourceClock::of(clip, t.rate, t.sample_rate)
    });
    for piece in inside {
        let (from, to) = (
            piece.from.saturating_add(shift),
            piece.to.saturating_add(shift),
        );
        // Of a piece within a clip of the other timeline in its turn, the timeline of its
        // clip is the deepest, and the samples are moved by both.
        let outer = match &piece.outer {
            Some(within) => Outer {
                clip: clip.id.clone(),
                timeline: within.timeline.clone(),
                shift: within.shift.saturating_add(shift),
            },
            None => Outer {
                clip: clip.id.clone(),
                timeline: other.id.clone(),
                shift,
            },
        };
        let mut envelope = gain.drawn(from, to, None);
        envelope.inside = Some(Box::new((piece.gain, shift)));
        pieces.push(AudioPiece {
            clip: piece.clip,
            track: track.id.clone(),
            media: piece.media,
            from,
            to,
            sounds: (
                piece.sounds.0.saturating_add(shift),
                piece.sounds.1.saturating_add(shift),
            ),
            source_start: piece.source_start,
            speed: piece.speed,
            reverse: piece.reverse,
            pan: (piece.pan
                + single(
                    clip.pan
                        .value_at(SourceClock::of(clip, t.rate, t.sample_rate).seconds(from)),
                ))
            .clamp(-1.0, 1.0),
            outer_pan: Some((
                SourceClock::of(clip, t.rate, t.sample_rate),
                clip.pan.clone(),
                piece.pan,
            )),
            gain: envelope,
            pans: piece.pans,
            outer: Some(outer),
        });
    }
}

/// The media of a list by its id: of two of one id the first, which is the one that a search
/// from the first finds.
fn first_by_id(media: &[Shared<Media>]) -> HashMap<&str, &Media> {
    let mut found = HashMap::with_capacity(media.len());
    for each in media {
        found.entry(each.id.as_str()).or_insert(&**each);
    }
    found
}

/// The place of a clip on its track with where the transitions of the track lie
/// ([`TrackLookup`]), where that was worked out and the clips of the track are known apart by
/// their ids. With none, the transitions at a clip and the clips of a transition are looked for
/// among all those of the track; both give the same.
type Known<'a> = Option<(&'a TrackLookup, usize)>;

/// The transitions of a track that are at a clip of it, by their places, in their order.
fn at_clip(track: &Track, clip: &Clip, known: Known<'_>) -> Vec<usize> {
    if let Some((lookup, at)) = known {
        lookup.touching(at).collect()
    } else {
        track
            .transitions
            .iter()
            .enumerate()
            .filter(|(_, x)| x.left == clip.id || x.right == clip.id)
            .map(|(at, _)| at)
            .collect()
    }
}

/// The two clips of the transition at place `at` among those of a track.
fn pair<'a>(track: &'a Track, at: usize, known: Known<'_>) -> Option<(&'a Clip, &'a Clip)> {
    if let Some((lookup, _)) = known {
        let (left, right) = lookup.ends(at)?;
        Some((&*track.clips[left], &*track.clips[right]))
    } else {
        clips_of(track, &track.transitions[at])
    }
}

/// The pieces of a clip with speed points, which sounds from sample `start` of its timeline to
/// `end` (its crossfades and what was asked for taken in), into `pieces`: one for each of its
/// segments that plays, on the samples that are of the segment ([`Sounding::parts`]), read
/// along the path of the clip at the speed and the direction of the segment. A freeze gives
/// none. Each has the gain and the pan of the whole clip. Speed points that are not those of
/// the clip, which no operation leaves so, give nothing: the clip is not heard.
fn pieces_along(
    t: &Timeline,
    track: &Track,
    clip: &Clip,
    known: Known<'_>,
    media_rate: u32,
    (start, end): (i64, i64),
    pieces: &mut Vec<AudioPiece>,
) {
    let (Some(media), Some(begins)) = (clip.media(), clip.source_in()) else {
        return;
    };
    let Some(course) = clip
        .retime
        .as_ref()
        .and_then(|retime| retime.course(clip.length).ok())
    else {
        return;
    };
    let sounding = Arc::new(course.sounding(clip.start, t.rate, t.sample_rate));
    let clock = SourceClock::along(clip, t.rate, t.sample_rate, &sounding);
    let gain = gain_of(t, track, clip, known, || clock.clone());
    let pans = match &clip.pan {
        AudioParam::Fixed(_) => None,
        keys @ AudioParam::Keys(_) => Some((clock, keys.clone())),
    };
    for part in sounding.parts() {
        let (from, to) = (part.from.max(start), part.to.min(end));
        let Some(speed) = part.speed.magnitude().filter(|_| from < to) else {
            continue;
        };
        let pan = match (&clip.pan, &pans) {
            (AudioParam::Fixed(pan), _) => single(*pan),
            (_, Some((clock, keys))) => single(keys.value_at(clock.seconds(from))),
            (_, None) => 0.0,
        };
        pieces.push(AudioPiece {
            clip: clip.id.clone(),
            track: track.id.clone(),
            media: media.clone(),
            from,
            to,
            sounds: (start, end),
            source_start: sounding.source_sample(begins, from, media_rate),
            speed: (speed.num, speed.den),
            reverse: part.speed.is_backward(),
            pan,
            gain: gain.drawn(from, to, Some((start, end))),
            pans: pans.clone(),
            outer_pan: None,
            outer: None,
        });
    }
}

/// The frames that the crossfades at a clip show of it before its start and after its end.
fn beyond(track: &Track, clip: &Clip, known: Known<'_>) -> (i64, i64) {
    let mut before = 0;
    let mut after = 0;
    for at in at_clip(track, clip, known) {
        let transition = &track.transitions[at];
        let (after_left, before_right) = transition.handles();
        if transition.left == clip.id {
            after = after_left;
        }
        if transition.right == clip.id {
            before = before_right;
        }
    }
    (before, after)
}

/// The sample of a timeline of `rate` and `sample_rate` that frame `frame` starts at, rounded
/// down.
#[must_use]
pub fn samples_at(frame: i64, rate: Rate, sample_rate: u32) -> i64 {
    let whole = i128::from(frame) * i128::from(sample_rate) * i128::from(rate.den);
    let samples = whole.div_euclid(i128::from(rate.num));
    i64::try_from(samples).unwrap_or(if samples < 0 { i64::MIN } else { i64::MAX })
}

/// The gain of a clip from sample `from` of its timeline to `to`.
fn envelope(
    t: &Timeline,
    track: &Track,
    clip: &Clip,
    known: Known<'_>,
    from: i64,
    to: i64,
) -> Envelope {
    let clock = || SourceClock::of(clip, t.rate, t.sample_rate);
    gain_of(t, track, clip, known, clock).drawn(from, to, None)
}

/// The gain of a clip over the whole of it, before it is drawn over some of its samples: its
/// loudness, its fades and the crossfades at its ends, and the samples of the timeline that it
/// turns at, where points are drawn.
struct Gain {
    loudness: Loudness,
    curves: Vec<GainCurve>,
    knots: Vec<i64>,
}

impl Gain {
    /// The gain from sample `from` of the timeline to `to`, with the points that lie there;
    /// worked out from the first to the last of the samples `whole`, where they are given, and
    /// else from the first point to the last.
    fn drawn(&self, from: i64, to: i64, whole: Option<(i64, i64)>) -> Envelope {
        let mut at = vec![from, to];
        at.extend(&self.knots);
        at.retain(|sample| (from..=to).contains(sample));
        at.sort_unstable();
        at.dedup();
        let mut envelope = Envelope {
            points: Vec::new(),
            loudness: self.loudness.clone(),
            curves: self.curves.clone(),
            whole,
            inside: None,
        };
        envelope.points = at
            .into_iter()
            .map(|sample| (sample, envelope.value(sample)))
            .collect();
        envelope
    }
}

/// The gain of a clip over the whole of it; `clock` gives how the time of its source is found,
/// if its loudness has keyframes.
fn gain_of(
    t: &Timeline,
    track: &Track,
    clip: &Clip,
    known: Known<'_>,
    clock: impl FnOnce() -> SourceClock,
) -> Gain {
    let samples = |frame: i64| samples_at(frame, t.rate, t.sample_rate);
    let loudness = match &clip.gain_db {
        AudioParam::Fixed(gain_db) => Loudness::Fixed(10f64.powf(gain_db / 20.0)),
        keys @ AudioParam::Keys(_) => Loudness::Keys(clock(), keys.clone()),
    };
    let (first, end) = (samples(clip.start), samples(clip.end()));
    // The samples of the timeline that a fade of sound lasts.
    let lasts = |fade: &AudioFade| {
        let whole = i128::from(fade.length.ticks) * i128::from(t.sample_rate);
        i64::try_from(whole.div_euclid(i128::from(fade.length.scale.max(1)))).unwrap_or(i64::MAX)
    };
    let (risen, has_rise) = match &clip.audio_fade_in {
        None => (
            samples(clip.start.saturating_add(clip.fade_in)),
            clip.fade_in > 0,
        ),
        Some(fade) => (first.saturating_add(lasts(fade)), fade.length.ticks > 0),
    };
    let (falling, has_fall) = match &clip.audio_fade_out {
        None => (
            samples(clip.end().saturating_sub(clip.fade_out)),
            clip.fade_out > 0,
        ),
        Some(fade) => (end.saturating_sub(lasts(fade)), fade.length.ticks > 0),
    };
    let shape_of = |fade: &Option<AudioFade>, falling| {
        let (curve, skew) = fade.map_or((0.0, 0.0), |f| (f.curve, f.skew));
        Shape::Fade {
            falling,
            curve,
            skew,
        }
    };
    // The crossfades at its ends: the samples that each lies over, whether the clip is the left
    // one, which falls, or the right one, which rises, and the level of its side.
    let crossfades: Vec<(i64, i64, bool, CrossfadeLevel)> = at_clip(track, clip, known)
        .into_iter()
        .filter_map(|at| {
            let x = &track.transitions[at];
            let (_, right) = pair(track, at, known)?;
            let (start, end) = lies_over(x, right.start);
            let falling = x.left == clip.id;
            let level = if falling {
                x.fade_out_level_db
            } else {
                x.fade_in_level_db
            };
            Some((samples(start), samples(end), falling, level))
        })
        .collect();
    let mut curves: Vec<_> = crossfades
        .iter()
        .map(|&(from, to, falling, level)| GainCurve {
            from,
            to,
            shape: Shape::Crossfade { falling, level },
        })
        .collect();
    if has_rise {
        curves.push(GainCurve {
            from: first,
            to: risen,
            shape: shape_of(&clip.audio_fade_in, false),
        });
    }
    if has_fall {
        curves.push(GainCurve {
            from: falling,
            to: end,
            shape: shape_of(&clip.audio_fade_out, true),
        });
    }
    let mut knots = vec![first, risen, falling, end];
    if let Loudness::Keys(clock, AudioParam::Keys(keys)) = &loudness {
        for key in keys {
            clock.samples(crate::audio::param::seconds(key.at), &mut knots);
        }
    }
    for &(start, end, _, _) in &crossfades {
        knots.extend((0..=8).map(|eighth| {
            let along = i128::from(start) + apart(end, start) * eighth / 8;
            // Between start and end, so an i64 holds it.
            i64::try_from(along).unwrap_or(end)
        }));
    }
    Gain {
        loudness,
        curves,
        knots,
    }
}

/// The subtitles shown at frame `frame` of a timeline: those of its tracks of subtitles that are
/// on, which cover it, a track at a time in their order.
#[must_use]
pub fn cues_at(t: &Timeline, frame: i64) -> Vec<&Cue> {
    t.tracks
        .iter()
        .filter(|r| r.kind == TrackKind::Subtitle && r.enabled)
        .flat_map(|r| &r.cues)
        .filter(|q| {
            crate::count::looked();
            q.start <= frame && frame < q.start.saturating_add(q.length)
        })
        .collect()
}

/// How many frames a timeline lasts: to the end of its last clip or subtitle, whether it is on or
/// not; 0 if it has none.
#[must_use]
pub fn duration(t: &Timeline) -> i64 {
    let clips = t.tracks.iter().flat_map(|r| &r.clips).map(|c| c.end());
    let cues = t
        .tracks
        .iter()
        .flat_map(|r| &r.cues)
        .map(|q| q.start.saturating_add(q.length));
    clips.chain(cues).max().unwrap_or(0).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Alignment, Track};
    use crate::time::Time;

    fn at(ticks: i64) -> Time {
        Time {
            ticks,
            scale: 15360,
        }
    }

    /// A transition of 10 frames about its cut: a crossfade at +3 dB, as before schema 4.
    fn transition(id: &str, kind: TransitionKind, left: &str, right: &str) -> Transition {
        let level = if kind == TransitionKind::Crossfade {
            CrossfadeLevel::Plus3
        } else {
            CrossfadeLevel::Zero
        };
        Transition {
            id: id.into(),
            kind,
            left: left.into(),
            right: right.into(),
            length: 10,
            align: Alignment::Center,
            fade_in_level_db: level,
            fade_out_level_db: level,
            smooth: None,
        }
    }

    /// The sample, with timeline t1 at 25 a second: on V1, c1 on [0, 50), c2 on [50, 100) from
    /// 4 seconds into m1 with a dissolve x4 of 10 frames between them, and c3 on [100, 150) that
    /// fades in and out over 10; on V2, which is off, c5 on [0, 150); on A1, c6 on [0, 50) at -6 dB that
    /// fades in over 10, and c7 on [50, 100) from 2 seconds in with a crossfade x8 of 10 frames
    /// between them; and subtitles on S1, and on S2, which is off.
    fn project() -> Project {
        let mut project = Project::sample();
        let timeline = &mut project.timelines[0];
        let mut c3 = Clip::of_media("c3", "m1", at(0), 100, 50);
        (c3.fade_in, c3.fade_out) = (10, 10);
        let mut v1 = Track::new("V1", TrackKind::Video).with_clips(vec![
            Clip::of_media("c1", "m1", at(0), 0, 50),
            Clip::of_media("c2", "m1", at(61440), 50, 50),
            c3,
        ]);
        v1.transitions = vec![transition("x4", TransitionKind::Dissolve, "c1", "c2")];
        let mut v2 = Track::new("V2", TrackKind::Video).with_clips(vec![Clip::of_media(
            "c5",
            "m1",
            at(0),
            0,
            150,
        )]);
        v2.enabled = false;
        let mut c6 = Clip::of_media("c6", "m1", at(0), 0, 50);
        c6.gain_db = (-6.0).into();
        c6.fade_in = 10;
        let mut a1 = Track::new("A1", TrackKind::Audio)
            .with_clips(vec![c6, Clip::of_media("c7", "m1", at(30720), 50, 50)]);
        a1.transitions = vec![transition("x8", TransitionKind::Crossfade, "c6", "c7")];
        let mut s1 = Track::new("S1", TrackKind::Subtitle);
        s1.cues = vec![Cue {
            id: "q9".into(),
            start: 10,
            length: 10,
            text: "你好".into(),
            words: Vec::new(),
        }];
        let mut s2 = s1.clone();
        s2.id = "S2".into();
        s2.enabled = false;
        s2.cues[0].id = "q10".into();
        timeline.tracks = crate::shared::shared(vec![v1, v2, a1, s1, s2]);
        project.validate().unwrap();
        project
    }

    /// The clip, the place in m1 and the opacity of each layer at a frame of t1.
    fn seen(project: &Project, frame: i64) -> Vec<(String, i64, f32)> {
        video_at(&project.timelines[0], project, frame)
            .into_iter()
            .map(|layer| {
                let Content::Media { tick, .. } = layer.content else {
                    panic!("{layer:?}")
                };
                (layer.clip, tick, layer.opacity)
            })
            .collect()
    }

    fn layer(clip: &str, tick: i64, opacity: f32) -> (String, i64, f32) {
        (clip.into(), tick, opacity)
    }

    #[test]
    fn a_frame_shows_the_clips_of_the_tracks_that_are_on_mixed_at_a_dissolve() {
        let project = project();
        // A frame of m1 lasts 614.4 ticks at 25 a second.
        assert_eq!(seen(&project, 10), [layer("c1", 6144, 1.0)]);
        assert_eq!(seen(&project, 44), [layer("c1", 27033, 1.0)]);
        // The dissolve lies over [45, 55): c2 comes up over c1, each beyond its end.
        assert_eq!(
            seen(&project, 45),
            [layer("c1", 27648, 1.0), layer("c2", 58368, 1.0 / 11.0)]
        );
        assert_eq!(
            seen(&project, 50),
            [layer("c1", 30720, 1.0), layer("c2", 61440, 6.0 / 11.0)]
        );
        assert_eq!(
            seen(&project, 54),
            [layer("c1", 33177, 1.0), layer("c2", 63897, 10.0 / 11.0)]
        );
        assert_eq!(seen(&project, 55), [layer("c2", 64512, 1.0)]);
        // c3 fades in from nothing at its first frame, and out to nothing at its last.
        assert_eq!(seen(&project, 100), [layer("c3", 0, 0.0)]);
        assert_eq!(seen(&project, 105), [layer("c3", 3072, 0.5)]);
        assert_eq!(seen(&project, 110), [layer("c3", 6144, 1.0)]);
        assert_eq!(seen(&project, 140), [layer("c3", 24576, 0.9)]);
        assert_eq!(seen(&project, 149), [layer("c3", 30105, 0.0)]);
        assert_eq!(seen(&project, 150), []);
        assert_eq!(seen(&project, -1), []);
        assert_eq!(duration(&project.timelines[0]), 150);
    }

    #[test]
    fn a_transition_of_an_odd_length_lies_after_its_cut_or_before_it_as_it_is_aligned() {
        let mut project = project();
        let set = |project: &mut Project, align| {
            for track in [0, 2] {
                let x = &mut project.timelines[0].tracks[track].transitions[0];
                (x.length, x.align) = (5, align);
            }
            project.validate().unwrap();
        };
        // Starting at the cut, it lies over [50, 55): c1 goes on beyond its end.
        set(&mut project, Alignment::Start);
        assert_eq!(seen(&project, 49), [layer("c1", 30105, 1.0)]);
        assert_eq!(
            seen(&project, 50),
            [layer("c1", 30720, 1.0), layer("c2", 61440, 1.0 / 6.0)]
        );
        assert_eq!(
            seen(&project, 54),
            [layer("c1", 33177, 1.0), layer("c2", 63897, 5.0 / 6.0)]
        );
        assert_eq!(seen(&project, 55), [layer("c2", 64512, 1.0)]);
        // Sound: c6 sounds to the end of frame 54, and c7 rises from frame 50.
        let timeline = &project.timelines[0];
        let pieces = audio_between(timeline, &project, 0, 192_000);
        let spans: Vec<(&str, i64, i64, i64)> = pieces
            .iter()
            .map(|p| (&*p.clip, p.from, p.to, p.source_start))
            .collect();
        assert_eq!(
            spans,
            [("c6", 0, 105_600, 0), ("c7", 96_000, 192_000, 96_000)]
        );
        let half = 10f32.powf(-6.0 / 20.0);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        let root = std::f32::consts::FRAC_1_SQRT_2;
        assert!(near(pieces[0].gain.at(96_000), half));
        assert!(near(pieces[0].gain.at(100_800), half * root));
        assert!(near(pieces[1].gain.at(96_000), 0.0));
        assert!(near(pieces[1].gain.at(100_800), root));

        // Ending at the cut, it lies over [45, 50): c2 begins before its start.
        set(&mut project, Alignment::End);
        assert_eq!(seen(&project, 44), [layer("c1", 27033, 1.0)]);
        assert_eq!(
            seen(&project, 45),
            [layer("c1", 27648, 1.0), layer("c2", 58368, 1.0 / 6.0)]
        );
        assert_eq!(
            seen(&project, 49),
            [layer("c1", 30105, 1.0), layer("c2", 60825, 5.0 / 6.0)]
        );
        assert_eq!(seen(&project, 50), [layer("c2", 61440, 1.0)]);
        let timeline = &project.timelines[0];
        let pieces = audio_between(timeline, &project, 0, 192_000);
        let spans: Vec<(&str, i64, i64, i64)> = pieces
            .iter()
            .map(|p| (&*p.clip, p.from, p.to, p.source_start))
            .collect();
        assert_eq!(
            spans,
            [("c6", 0, 96_000, 0), ("c7", 86_400, 192_000, 86_400)]
        );
        assert!(near(pieces[0].gain.at(91_200), half * root));
        assert!(near(pieces[1].gain.at(91_200), root));
        assert!(near(pieces[1].gain.at(96_000), 1.0));
    }

    #[test]
    fn a_dip_shows_a_colour_over_the_one_clip_and_then_the_other() {
        let mut project = project();
        project.timelines[0].tracks[0].transitions[0].kind = TransitionKind::DipBlack;
        let timeline = &project.timelines[0];
        let at = |frame| {
            video_at(timeline, &project, frame)
                .into_iter()
                .map(|l| (l.clip, l.content, l.opacity))
                .collect::<Vec<_>>()
        };
        let black = Content::Color {
            rgba: Rgba([0, 0, 0, 255]),
        };
        let c1 = |tick| Content::Media {
            media: "m1".into(),
            tick,
        };
        assert_eq!(
            at(46),
            [
                ("c1".into(), c1(28262), 1.0),
                ("x4".into(), black.clone(), 4.0 / 11.0)
            ]
        );
        assert_eq!(
            at(52),
            [
                ("c2".into(), c1(62668), 1.0),
                ("x4".into(), black.clone(), 6.0 / 11.0)
            ]
        );
        // A dip of five frames from the cut is all black at its middle frame, over the clip
        // after it.
        let x = &mut project.timelines[0].tracks[0].transitions[0];
        (x.length, x.align) = (5, Alignment::Start);
        project.validate().unwrap();
        let middle: Vec<_> = video_at(&project.timelines[0], &project, 52)
            .into_iter()
            .map(|l| (l.clip, l.content, l.opacity))
            .collect();
        assert_eq!(
            middle,
            [("c2".into(), c1(62668), 1.0), ("x4".into(), black, 1.0)]
        );
    }

    #[test]
    fn a_clip_of_sound_rises_through_its_fade_and_its_crossfade_is_drawn_at_its_eighths() {
        let project = project();
        let pieces = audio_between(&project.timelines[0], &project, 0, 192_000);
        let c6 = &pieces[0].gain;
        let half = 10f32.powf(-6.0 / 20.0);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        // c6 fades in over its first 10 frames, 19200 samples.
        assert!(near(c6.at(0), 0.0));
        assert!(near(c6.at(9600), half / 2.0));
        assert!(near(c6.at(19_200), half));
        // The crossfade lies over frames [45, 55), samples [86400, 105600).
        let drawn: Vec<i64> = c6
            .points
            .iter()
            .map(|&(sample, _)| sample)
            .filter(|sample| (86_400..=105_600).contains(sample))
            .collect();
        let eighths: Vec<i64> = (0..=8).map(|eighth| 86_400 + 2400 * eighth).collect();
        assert_eq!(drawn, eighths);
    }

    #[test]
    fn a_clip_of_sound_falls_through_its_fade_out() {
        let mut project = project();
        project.timelines[0].tracks[2].clips[1].fade_out = 10;
        project.validate().unwrap();
        let pieces = audio_between(&project.timelines[0], &project, 0, 192_000);
        let c7 = &pieces[1].gain;
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        // c7 ends at frame 100, sample 192000, and fades out over its last 10 frames.
        assert!(near(c7.at(172_800), 1.0));
        assert!(near(c7.at(182_400), 0.5));
        assert!(near(c7.at(192_000), 0.0));
    }

    #[test]
    fn the_gain_before_and_after_the_points_is_that_of_the_first_and_the_last() {
        let project = project();
        // From halfway through the fade in of c6.
        let pieces = audio_between(&project.timelines[0], &project, 9600, 192_000);
        let c6 = &pieces[0].gain;
        assert_eq!(c6.points[0].0, 9600);
        assert_eq!(c6.at(0), c6.at(9600));
        assert!(c6.at(9600) > 0.0);
    }

    #[test]
    fn a_frame_too_far_starts_at_the_most_or_the_least_sample() {
        let rate = Rate { num: 25, den: 1 };
        assert_eq!(samples_at(i64::MAX, rate, 48000), i64::MAX);
        assert_eq!(samples_at(i64::MIN, rate, 48000), i64::MIN);
        assert_eq!(samples_at(-1, rate, 48000), -1920);
    }

    #[test]
    fn the_composition_of_a_clip_for_a_node_is_at_the_frame_of_the_keys_of_the_clip() {
        use crate::fusion::{FusedKind, Input, Kind, Link, Node, NodeKind};
        use crate::grade::{Interp, Key, Param};
        let mut project = project();
        // c2 shows m1 from its frame 100: a Background whose alpha rises over the frames 100
        // to 120 of the media, under the picture of the clip, and a mask that is not linked.
        let mut behind = Node::new("bg", Kind::Background);
        if let NodeKind::Background(background) = &mut behind.kind {
            background.color.a = Param::Keys(
                [(100, 0.0), (120, 1.0)]
                    .into_iter()
                    .map(|(frame, value)| Key {
                        frame,
                        value,
                        interp: Interp::Linear,
                    })
                    .collect(),
            );
        }
        let mut composition = Composition {
            nodes: vec![
                Node::new("in", Kind::MediaIn),
                behind,
                Node::new("over", Kind::Merge),
                Node::new("r", Kind::Rectangle),
                Node::new("out", Kind::MediaOut),
            ],
            links: vec![
                Link::new("bg", "over", Input::Background),
                Link::new("in", "over", Input::Foreground),
                Link::new("over", "out", Input::Input),
            ],
        };
        composition.sort_links();
        project.timelines[0].tracks[0].clips[1].fusion = Some(composition);
        project.validate().unwrap();
        let timeline = &project.timelines[0];
        let clip = &timeline.tracks[0].clips[1];
        let layer_at = |frame: i64| {
            video_at(timeline, &project, frame)
                .into_iter()
                .find(|layer| layer.clip == "c2")
                .unwrap()
        };
        // With no node, and with the MediaOut, it is the composition that the layer has.
        let whole = layer_at(60).fusion;
        assert!(whole.is_some());
        assert_eq!(fused_for(timeline, &project, clip, 60, None), whole);
        assert_eq!(fused_for(timeline, &project, clip, 60, Some("out")), whole);
        // A node alone is as the layer has it at that frame: at the frame of the keys.
        let whole = whole.unwrap();
        let alpha = |frame: i64| {
            let alone = fused_for(timeline, &project, clip, frame, Some("bg")).unwrap();
            assert_eq!(alone.nodes.len(), 1);
            assert_eq!(alone.output, Some(0));
            let FusedKind::Background { rgba, .. } = &alone.nodes[0].kind else {
                panic!("the node is the Background")
            };
            (rgba[3], alone)
        };
        let (at_60, alone) = alpha(60);
        assert_eq!(alone.nodes[0], whole.nodes[0]);
        assert!(at_60 > 0.0 && at_60 < 1.0, "{at_60}");
        assert!(alpha(62).0 > at_60);
        // A node that the MediaOut does not read, and one that is not there.
        let mask = fused_for(timeline, &project, clip, 60, Some("r")).unwrap();
        assert_eq!(mask.nodes.len(), 1);
        assert_eq!(mask.nodes[0].id, "r");
        assert_eq!(fused_for(timeline, &project, clip, 60, Some("n404")), None);
        // A clip without a composition has the one that a clip has at first.
        let plain = &timeline.tracks[0].clips[0];
        let first = Composition::default().at(0.0);
        assert_eq!(plain.fusion, None);
        assert_eq!(
            fused_for(timeline, &project, plain, 10, None),
            Some(first.clone())
        );
        for node in [crate::fusion::MEDIA_IN, crate::fusion::MEDIA_OUT] {
            assert_eq!(
                fused_for(timeline, &project, plain, 10, Some(node)),
                Some(first.clone())
            );
        }
        assert_eq!(fused_for(timeline, &project, plain, 10, Some("bg")), None);
    }

    #[test]
    fn a_title_and_a_clip_that_is_off_are_seen_as_they_are() {
        let mut project = project();
        let timeline = &mut project.timelines[0];
        timeline.tracks[0].clips[2].enabled = false;
        let mut title = Clip::new(
            "c11",
            Source::Title {
                text: "Hello".into(),
                style: crate::project::TitleStyle {
                    font: String::new(),
                    size: 96.0.into(),
                    color: Rgba([255, 255, 255, 255]),
                    x: 0.5.into(),
                    y: 0.5.into(),
                    align: crate::project::TextAlign::Center,
                    stroke: None,
                    shadow: None,
                    background: None,
                    spans: Vec::new(),
                },
            },
            100,
            50,
        );
        title.transform.opacity = 0.5.into();
        timeline.tracks.insert(
            1,
            crate::Shared::new(Track::new("V3", TrackKind::Video).with_clips(vec![title])),
        );
        let layers = video_at(&project.timelines[0], &project, 120);
        assert_eq!(layers.len(), 1);
        assert_eq!((&*layers[0].clip, &*layers[0].track), ("c11", "V3"));
        assert!(matches!(&layers[0].content, Content::Title { text, .. } if text == "Hello"));
        assert!((layers[0].opacity - 0.5).abs() < f32::EPSILON);
    }

    #[test]
    fn the_sound_of_two_clips_is_mixed_at_equal_power_across_a_crossfade() {
        let project = project();
        let timeline = &project.timelines[0];
        // 1920 samples a frame: c6 sounds to frame 55, and c7 from frame 45.
        let pieces = audio_between(timeline, &project, 0, 192_000);
        let spans: Vec<(&str, i64, i64, i64)> = pieces
            .iter()
            .map(|p| (&*p.clip, p.from, p.to, p.source_start))
            .collect();
        assert_eq!(
            spans,
            [("c6", 0, 105_600, 0), ("c7", 86_400, 192_000, 86_400)]
        );
        let half = 10f32.powf(-6.0 / 20.0);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        let (c6, c7) = (&pieces[0].gain, &pieces[1].gain);
        // c6 rises over its first 10 frames, and falls by the cosine across the crossfade.
        assert!(near(c6.at(0), 0.0));
        assert!(near(c6.at(9600), half / 2.0));
        assert!(near(c6.at(19_200), half));
        assert!(near(c6.at(86_400), half));
        assert!(near(c6.at(96_000), half * std::f32::consts::FRAC_1_SQRT_2));
        assert!(near(c6.at(105_600), 0.0));
        assert!(near(c7.at(86_400), 0.0));
        assert!(near(c7.at(96_000), std::f32::consts::FRAC_1_SQRT_2));
        assert!(near(c7.at(105_600), 1.0));
        assert!(near(c7.at(150_000), 1.0));
        assert_eq!((pieces[1].speed, pieces[1].reverse), ((1, 1), false));

        // A window of the timeline gives the pieces within it.
        let window = audio_between(timeline, &project, 100_000, 100_010);
        let spans: Vec<(&str, i64, i64)> =
            window.iter().map(|p| (&*p.clip, p.from, p.to)).collect();
        assert_eq!(spans, [("c6", 100_000, 100_010), ("c7", 100_000, 100_010)]);
        assert_eq!(window[1].source_start, 100_000);
        assert_eq!(audio_between(timeline, &project, 192_000, 200_000), []);
    }

    #[test]
    fn crossfade_gains_match_the_formula_between_knots_and_do_not_depend_on_block_size() {
        let project = project();
        let timeline = &project.timelines[0];
        let whole = audio_between(timeline, &project, 86_400, 105_600);
        for sample in (86_401..105_600).step_by(137) {
            let turn = f64::from(i32::try_from(sample - 86_400).unwrap()) / 19_200.0
                * std::f64::consts::FRAC_PI_2;
            let expected = [10f64.powf(-6.0 / 20.0) * turn.cos(), turn.sin()];
            let small = audio_between(timeline, &project, sample - 1, sample + 2);
            for (i, gain) in expected.into_iter().enumerate() {
                assert!(
                    (f64::from(whole[i].gain.at(sample)) - gain).abs() < 1e-5,
                    "sample {sample}, clip {i}: {} != {gain}",
                    whole[i].gain.at(sample)
                );
                assert!(
                    (whole[i].gain.at(sample) - small[i].gain.at(sample)).abs() < 1e-6,
                    "block-dependent gain at {sample}"
                );
            }
        }
    }

    #[test]
    fn the_sound_of_clips_as_long_as_a_project_holds_is_worked_out_without_overflowing() {
        // A frame is a tick of media that lasts 2^48 ticks, and two clips of 2^46 frames meet
        // with a crossfade of 2^45: eight times its samples are past what an i64 holds.
        let mut project = Project::sample();
        let media = &mut project.media[0];
        media.facts.duration = Time {
            ticks: 1 << 48,
            scale: 1,
        };
        media.facts.video = None;
        let long = 1_i64 << 46;
        let mut timeline = Timeline::new("t1", "Long", Rate { num: 1, den: 1 });
        let from = Time {
            ticks: long,
            scale: 1,
        };
        let mut a1 = Track::new("A1", TrackKind::Audio).with_clips(vec![
            Clip::of_media("c1", "m1", from, 0, long),
            Clip::of_media("c2", "m1", from, long, long),
        ]);
        a1.transitions = vec![Transition {
            length: long / 2,
            ..transition("x3", TransitionKind::Crossfade, "c1", "c2")
        }];
        timeline.tracks = crate::shared::shared(vec![a1]);
        project.timelines = crate::shared::shared(vec![timeline]);
        project.validate().unwrap();
        let timeline = &project.timelines[0];
        let pieces = audio_between(timeline, &project, 0, i64::MAX / 2);
        assert_eq!(pieces.len(), 2);
        for piece in &pieces {
            for sample in [piece.from, piece.from / 2 + piece.to / 2, piece.to - 1] {
                let gain = piece.gain.at(sample);
                assert!(gain.is_finite() && (0.0..=1.0).contains(&gain), "{gain}");
            }
        }
    }

    #[test]
    fn the_subtitles_of_the_tracks_that_are_on_are_shown_while_they_last() {
        let project = project();
        let timeline = &project.timelines[0];
        let ids = |frame| -> Vec<&str> {
            cues_at(timeline, frame)
                .into_iter()
                .map(|q| q.id.as_str())
                .collect()
        };
        assert_eq!(ids(9), Vec::<&str>::new());
        assert_eq!(ids(10), ["q9"]);
        assert_eq!(ids(19), ["q9"]);
        assert_eq!(ids(20), Vec::<&str>::new());
    }

    /// Speed points, each a frame and the `num` and `den` of its speed.
    fn speed_points(points: &[(i64, i64, u32)]) -> crate::retime::Retime {
        crate::retime::Retime {
            points: points
                .iter()
                .map(|&(frame, num, den)| crate::retime::SpeedPoint {
                    frame,
                    speed: crate::retime::SignedSpeed { num, den },
                })
                .collect(),
        }
    }

    #[test]
    fn a_clip_with_speed_points_shows_the_places_of_their_path_and_its_keys_there() {
        use crate::grade::{Interp, Key, Param};
        // c3, on frames [100, 150), plays 10 frames of m1, holds a picture for 10, goes back
        // over the 10, and then on at twice the speed.
        let mut project = project();
        let c3 = &mut project.timelines[0].tracks[0].clips[2];
        (c3.fade_in, c3.fade_out) = (0, 0);
        c3.set_mapping(Some(speed_points(&[
            (0, 1, 1),
            (10, 0, 1),
            (20, -1, 1),
            (30, 2, 1),
        ])));
        // The keys of how far it is moved right count the frames of m1: at frame n, n.
        let key = |frame, value| Key {
            frame,
            value,
            interp: Interp::Linear,
        };
        c3.transform.x = Param::Keys(vec![key(0, 0.0), key(40, 40.0)]);
        project.validate().unwrap();
        // The frame of m1 that each of its frames shows: one picture all through the freeze,
        // and on the way back the pictures of the way up, the last first.
        let pictures: Vec<i64> = (0..10)
            .chain([10; 10])
            .chain((0..10).rev())
            .chain((0..20).map(|n| 2 * n))
            .collect();
        let timeline = &project.timelines[0];
        for (frame, &picture) in (100..150).zip(&pictures) {
            let layers = video_at(timeline, &project, frame);
            let [layer] = layers.as_slice() else {
                panic!("{layers:?}")
            };
            let Content::Media { tick, .. } = &layer.content else {
                panic!("{layer:?}")
            };
            assert_eq!(&*layer.clip, "c3");
            assert_eq!(
                *tick,
                timeline.rate.ticks_of(picture, 15360),
                "frame {frame}"
            );
            // Its keys are read at the picture that the frame shows.
            let moved = f64::from(i32::try_from(picture).unwrap());
            assert!((layer.transform.x - moved).abs() < 1e-9, "frame {frame}");
        }
        assert_eq!(pictures.len(), 50);
    }

    #[test]
    fn a_clip_of_sound_with_speed_points_gives_a_piece_of_each_segment_that_plays() {
        let mut project = project();
        // c7, on A1 on frames [50, 100) from 2 seconds into m1, plays 20 frames, holds for 10,
        // and goes back for 20 at half the speed: 1920 samples to a frame, from sample 96000.
        let points = speed_points(&[(0, 1, 1), (20, 0, 1), (30, -1, 2)]);
        project.timelines[0].tracks[2].clips[1].set_mapping(Some(points));
        project.validate().unwrap();
        let timeline = &project.timelines[0];
        let pieces = audio_between(timeline, &project, 0, 192_000);
        let spans = |pieces: &[AudioPiece]| -> Vec<(String, i64, i64, i64)> {
            pieces
                .iter()
                .map(|p| (p.clip.clone(), p.from, p.to, p.source_start))
                .collect()
        };
        let span = |clip: &str, from, to, source| (clip.to_owned(), from, to, source);
        // The first piece begins before the clip, where the crossfade does, and reads on as
        // the first segment goes; the freeze gives none; the last begins half a sample below
        // the 20 frames that the first went up, where its first sample ends.
        assert_eq!(
            spans(&pieces),
            [
                span("c6", 0, 105_600, 0),
                span("c7", 86_400, 134_400, 86_400),
                span("c7", 153_600, 192_000, 134_399)
            ]
        );
        let ways: Vec<((u32, u32), bool)> = pieces.iter().map(|p| (p.speed, p.reverse)).collect();
        assert_eq!(ways, [((1, 1), false), ((1, 1), false), ((1, 2), true)]);
        let whole: Vec<(i64, i64)> = pieces.iter().map(|p| p.sounds).collect();
        assert_eq!(whole, [(0, 105_600), (86_400, 192_000), (86_400, 192_000)]);
        // The gain is that of the whole clip in each of its pieces: it rises through the
        // crossfade once, and not again after a speed point.
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        for piece in &pieces[1..] {
            assert!(near(piece.gain.at(86_400), 0.0));
            assert!(near(piece.gain.at(96_000), std::f32::consts::FRAC_1_SQRT_2));
            assert!(near(piece.gain.at(105_600), 1.0));
            assert!(near(piece.gain.at(140_000), 1.0));
            assert!(near(piece.gain.at(153_600), 1.0));
            assert!(near(piece.gain.at(191_999), 1.0));
        }
        // Each is drawn on its own samples.
        let ends = |piece: &AudioPiece| {
            let points = &piece.gain.points;
            (points[0].0, points[points.len() - 1].0)
        };
        assert_eq!(ends(&pieces[1]), (86_400, 134_400));
        assert_eq!(ends(&pieces[2]), (153_600, 192_000));
        // What drives a sidechain is the same.
        assert_eq!(sources_between(timeline, &project, 0, 192_000), pieces);
        // A window of the timeline gives the pieces within it: none in the freeze, and the
        // last piece from where the window begins, 100 samples and so 50 of the media on.
        let window = audio_between(timeline, &project, 140_000, 160_000);
        assert_eq!(spans(&window), [span("c7", 153_600, 160_000, 134_399)]);
        let window = audio_between(timeline, &project, 153_700, 153_800);
        assert_eq!(spans(&window), [span("c7", 153_700, 153_800, 134_349)]);
        assert_eq!(window[0].sounds, (153_700, 153_800));
        assert_eq!(audio_between(timeline, &project, 135_000, 150_000), []);
        // Back at one speed it is one piece, as it was.
        let mut project = project.clone();
        project.timelines[0].tracks[2].clips[1].set_mapping(None);
        let pieces = audio_between(&project.timelines[0], &project, 0, 192_000);
        assert_eq!(
            spans(&pieces),
            [
                span("c6", 0, 105_600, 0),
                span("c7", 86_400, 192_000, 86_400)
            ]
        );
    }

    #[test]
    fn speed_points_of_one_speed_give_the_piece_that_a_clip_of_that_speed_gives() {
        use crate::time::Speed;
        for ((num, den), reverse) in [
            ((1, 1), false),
            ((2, 1), false),
            ((1, 2), true),
            ((137, 250), true),
        ] {
            let speed = Speed { num, den };
            let mut plain = project();
            let c7 = &mut plain.timelines[0].tracks[2].clips[1];
            (c7.speed, c7.reverse) = (speed, reverse);
            c7.gain_db = (-3.0).into();
            c7.fade_out = 10;
            // A clip keeps one speed as its speed: here it is given as a speed point, which
            // the operations never leave, to be read the other way.
            let mut pointed = plain.clone();
            let c7 = &mut pointed.timelines[0].tracks[2].clips[1];
            (c7.speed, c7.reverse) = (Speed::ONE, false);
            c7.retime = Some(crate::retime::Retime::constant(speed, reverse));
            for (from, to) in [(0, 192_000), (100_000, 150_000)] {
                let was = audio_between(&plain.timelines[0], &plain, from, to);
                let now = audio_between(&pointed.timelines[0], &pointed, from, to);
                assert_eq!(now.len(), was.len());
                for (now, was) in now.iter().zip(&was) {
                    let what = format!("{} at {speed:?}, backward {reverse}", was.clip);
                    assert_eq!(
                        (&now.clip, &now.track, &now.media),
                        (&was.clip, &was.track, &was.media)
                    );
                    assert_eq!(
                        (now.from, now.to, now.sounds, now.source_start),
                        (was.from, was.to, was.sounds, was.source_start),
                        "{what}"
                    );
                    assert_eq!((now.speed, now.reverse), (was.speed, was.reverse));
                    assert_eq!(now.pan.to_bits(), was.pan.to_bits());
                    assert_eq!(now.gain.points, was.gain.points, "{what}");
                    for sample in (from - 500..to + 500).step_by(977) {
                        assert_eq!(
                            now.gain.at(sample).to_bits(),
                            was.gain.at(sample).to_bits(),
                            "{what}, sample {sample}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_keys_of_a_clip_with_speed_points_are_read_at_the_time_of_its_source() {
        use crate::audio::{AudioKey, KeyInterp};
        let mut project = project();
        project.timelines[0].tracks[2].transitions.clear();
        // c7 plays from 2 seconds into m1 to 2.8, holds there, and goes back to 2.4 at half
        // the speed; its gain falls from 0 dB at 2 seconds of m1 to -20 dB at 2.8.
        let c7 = &mut project.timelines[0].tracks[2].clips[1];
        c7.set_mapping(Some(speed_points(&[(0, 1, 1), (20, 0, 1), (30, -1, 2)])));
        let key = |ticks, value| AudioKey {
            at: Time { ticks, scale: 10 },
            value,
            interp: KeyInterp::Linear,
        };
        c7.gain_db = AudioParam::Keys(vec![key(20, 0.0), key(28, -20.0)]);
        c7.pan = AudioParam::Keys(vec![key(20, -1.0), key(28, 1.0)]);
        project.validate().unwrap();
        let pieces = audio_between(&project.timelines[0], &project, 0, 192_000);
        let [_, up, down] = pieces.as_slice() else {
            panic!("{pieces:?}")
        };
        let near = |gain: f32, db: f64| (f64::from(gain) - gain_of_db(db)).abs() < 1e-4;
        for piece in [up, down] {
            // Up through 0.4 seconds of the source in 0.4 of the timeline.
            assert!(near(piece.gain.at(96_000), 0.0));
            assert!(near(piece.gain.at(115_200), -10.0));
            // The time of the source stands still all through the freeze.
            assert!(near(piece.gain.at(134_400), -20.0));
            assert!(near(piece.gain.at(150_000), -20.0));
            // Down through 0.2 seconds of the source in 0.4 of the timeline, and through 0.4
            // by the end of the clip.
            assert!(near(piece.gain.at(172_800), -15.0));
            assert!(near(piece.gain.at(191_999), -10.0));
            // Its pan goes with it: from the left to the right, and half the way back.
            assert!((piece.pan_at(96_000) + 1.0).abs() < 1e-4);
            assert!(piece.pan_at(115_200).abs() < 1e-4);
            assert!((piece.pan_at(150_000) - 1.0).abs() < 1e-4);
            assert!(piece.pan_at(191_999).abs() < 1e-4);
        }
        // Each piece is put where it begins, and the key at 2 seconds is drawn where the way
        // up reads it.
        assert!((up.pan + 1.0).abs() < 1e-4);
        assert!((down.pan - 1.0).abs() < 1e-4);
        assert_eq!(up.gain.points[0], (96_000, 1.0));
    }

    /// The rate of t1, and of the picture of m1.
    const PAL: Rate = Rate { num: 25, den: 1 };

    /// The one layer of t1 at a frame.
    fn one_layer(project: &Project, frame: i64) -> Layer {
        let mut layers = video_at(&project.timelines[0], project, frame);
        assert_eq!(layers.len(), 1, "{layers:?}");
        layers.remove(0)
    }

    /// The sample of [`project`] with c3 changed by `change`, without its fades; and the same
    /// with the Retime Process of c3 Frame Blend.
    fn nearest_and_mixed(change: impl FnOnce(&mut Clip)) -> (Project, Project) {
        let mut nearest = project();
        let c3 = &mut nearest.timelines[0].tracks[0].clips[2];
        (c3.fade_in, c3.fade_out) = (0, 0);
        change(c3);
        nearest.validate().unwrap();
        let mut mixed = nearest.clone();
        mixed.timelines[0].tracks[0].clips[2].retime_process = RetimeProcess::FrameBlend;
        mixed.validate().unwrap();
        (nearest, mixed)
    }

    /// The second picture of a layer: the one that begins `picture` frames into m1, of which
    /// half is shown.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "held to what a layer has, which may be none"
    )]
    fn half_of(picture: i64) -> Option<Blend> {
        Some(Blend {
            tick: PAL.ticks_of(picture, 15360),
            weight: 0.5,
            flow: false,
        })
    }

    #[test]
    fn optical_flow_shows_the_two_pictures_that_frame_blend_mixes_and_one_where_it_shows_one() {
        use crate::time::Speed;
        // c3 at half its speed; held and turned backward; and from where the tick of a place is
        // rounded down twice: every way that a clip comes between two pictures, or does not.
        let changes: [fn(&mut Clip); 3] = [
            |c3| c3.speed = Speed { num: 1, den: 2 },
            |c3| {
                c3.length = 30;
                c3.set_mapping(Some(speed_points(&[(0, 1, 2), (11, 0, 1), (20, -1, 2)])));
            },
            |c3| *c3.source_in_mut().unwrap() = at(1843),
        ];
        let mut between = 0;
        for change in changes {
            let (_, mixed) = nearest_and_mixed(change);
            let mut flowing = mixed.clone();
            flowing.timelines[0].tracks[0].clips[2].retime_process = RetimeProcess::OpticalFlow;
            // With the render cache off, as a clip of Optical Flow is drawn directly: else it
            // is drawn through an intermediate picture (RC16), which is its composition alone.
            flowing.cache.mode = crate::render_cache::CacheMode::Off;
            flowing.validate().unwrap();
            let c3 = &mixed.timelines[0].tracks[0].clips[2];
            for frame in c3.start..c3.end() {
                let (blended, flowed) = (one_layer(&mixed, frame), one_layer(&flowing, frame));
                // The same layer, its second picture and its weight, put together by flow.
                let blend = blended.blend.map(|blend| Blend {
                    flow: true,
                    ..blend
                });
                between += usize::from(blend.is_some());
                assert_eq!(flowed, Layer { blend, ..blended }, "frame {frame}");
            }
        }
        assert!(between > 0, "no frame lies between two pictures");
        // A still shows one picture with Optical Flow too.
        let (_, mut still) = nearest_and_mixed(|c3| c3.speed = Speed { num: 1, den: 2 });
        still.timelines[0].tracks[0].clips[2].retime_process = RetimeProcess::OpticalFlow;
        still.media[0].facts.video.as_mut().unwrap().still = true;
        for frame in 100..150 {
            assert_eq!(one_layer(&still, frame).blend, None, "frame {frame}");
        }
    }

    #[test]
    fn a_clip_of_optical_flow_comes_out_of_the_composition_of_a_clip_at_first_held_as_it_is() {
        use crate::time::Speed;
        // c3 at half its speed, retimed by Optical Flow, in a project whose cache is as it is at
        // first (Smart mode, the clip marked Auto).
        let (_, mixed) = nearest_and_mixed(|c3| c3.speed = Speed { num: 1, den: 2 });
        let mut flowing = mixed.clone();
        flowing.timelines[0].tracks[0].clips[2].retime_process = RetimeProcess::OpticalFlow;
        let size = size_of(
            &flowing.timelines[0].tracks[0].clips[2],
            &flowing,
            &flowing.timelines[0],
        );
        let held = Composition::default().at_size(0.0, size).held();
        let mut direct = flowing.clone();
        direct.cache.mode = crate::render_cache::CacheMode::Off;
        for frame in 100..150 {
            let (routed, alone) = (one_layer(&flowing, frame), one_layer(&direct, frame));
            assert_eq!(routed.fusion.as_ref(), Some(&held), "frame {frame}");
            // Its source is what it shows drawn directly, with the cache off.
            assert_eq!(alone.fusion, None, "frame {frame}");
            assert_eq!(
                Layer {
                    fusion: None,
                    ..routed
                },
                alone,
                "frame {frame}"
            );
        }
        // Frame Blend is drawn directly, whatever the cache.
        for frame in 100..150 {
            assert_eq!(one_layer(&mixed, frame).fusion, None, "frame {frame}");
        }
    }

    #[test]
    fn a_clip_that_mixes_two_pictures_gives_the_second_and_its_weight_where_it_lies_between() {
        use crate::time::Speed;
        // c3, on frames [100, 150) from the start of m1, at half its speed: every second frame
        // lies halfway between two pictures of m1.
        let (nearest, mixed) = nearest_and_mixed(|c3| c3.speed = Speed { num: 1, den: 2 });
        for frame in 100..150 {
            let (was, now) = (one_layer(&nearest, frame), one_layer(&mixed, frame));
            let k = frame - 100;
            // Nearest shows one picture at every frame, as it always did.
            assert_eq!(was.blend, None, "frame {frame}");
            let tick = span::source_tick(&nearest.timelines[0].tracks[0].clips[2], k, PAL, 15360);
            let content = Content::Media {
                media: "m1".into(),
                tick,
            };
            assert_eq!(was.content, content, "frame {frame}");
            if k % 2 == 0 {
                // On a picture: the layer that Nearest gives, with nothing more.
                assert_eq!(now, was, "frame {frame}");
            } else {
                // Between two: the picture of Nearest, and half of the one after it.
                assert_eq!(now.blend, half_of(k / 2 + 1), "frame {frame}");
                let alone = Layer { blend: None, ..now };
                assert_eq!(alone, was, "frame {frame}");
            }
        }
        // One track alone gives the same layers.
        let timeline = &mixed.timelines[0];
        let track = &timeline.tracks[0];
        assert_eq!(
            video_of_track_at(timeline, &mixed, track, 101),
            video_at(timeline, &mixed, 101)
        );
        // A still shows one picture however it is played: nothing is mixed.
        let mut still = mixed.clone();
        still.media[0].facts.video.as_mut().unwrap().still = true;
        for frame in 100..150 {
            assert_eq!(one_layer(&still, frame).blend, None, "frame {frame}");
        }
        // A clip that is not seen gives no layer either way.
        let mut off = mixed;
        off.timelines[0].tracks[0].clips[2].enabled = false;
        assert_eq!(video_at(&off.timelines[0], &off, 101), [] as [Layer; 0]);
    }

    #[test]
    fn a_freeze_mixes_nothing_and_a_segment_that_goes_backward_mixes_as_it_goes() {
        // c3 lasts 30 frames: 11 at half the speed, up to 5.5 pictures into m1; that place held
        // for 9; and 10 back at half the speed, down to half a picture.
        let (nearest, mixed) = nearest_and_mixed(|c3| {
            c3.length = 30;
            c3.set_mapping(Some(speed_points(&[(0, 1, 2), (11, 0, 1), (20, -1, 2)])));
        });
        for k in 0..30 {
            let frame = 100 + k;
            let (was, now) = (one_layer(&nearest, frame), one_layer(&mixed, frame));
            // The place of the frame, in halves of a picture; a frame of the way back shows
            // where it ends.
            let (halves, held) = match k {
                0..=10 => (k, false),
                11..=19 => (11, true),
                _ => (30 - k, false),
            };
            // A half of a picture lasts 307.2 ticks, and the tick of a place is rounded down.
            let content = Content::Media {
                media: "m1".into(),
                tick: halves * 15360 / 50,
            };
            assert_eq!(was.content, content, "frame {frame}");
            assert_eq!(was.blend, None, "frame {frame}");
            let blend = if halves % 2 == 1 && !held {
                half_of(halves / 2 + 1)
            } else {
                None
            };
            assert_eq!(now, Layer { blend, ..was }, "frame {frame}");
        }
    }

    #[test]
    fn a_place_that_has_come_to_the_next_picture_shows_that_picture_alone() {
        // c3 from the fourth picture of m1, which begins at tick 1843 (1843.2, rounded down),
        // at the speed of m1. At every fifth frame from its third, the tick is rounded down
        // twice by naive tick arithmetic. Both Nearest and a clip that mixes two
        // must show the picture beginning there, never its predecessor.
        let (nearest, mixed) = nearest_and_mixed(|c3| *c3.source_in_mut().unwrap() = at(1843));
        for k in 0..50 {
            let frame = 100 + k;
            let (was, now) = (one_layer(&nearest, frame), one_layer(&mixed, frame));
            let begins = PAL.ticks_of(3 + k, 15360);
            if k % 5 == 2 {
                assert_eq!(
                    was.content,
                    Content::Media {
                        media: "m1".into(),
                        tick: begins,
                    },
                    "frame {frame}"
                );
            }
            assert_eq!(now, was, "frame {frame}");
        }
    }

    /// The pieces of sound of the tracks that `taken` takes, found as they were before the
    /// places of a track were worked out once for all its clips: each clip looks through the
    /// media of the project for its own, and through the transitions of its track for those at
    /// it.
    fn pieces_looked_through(
        t: &Timeline,
        project: &Project,
        from: i64,
        to: i64,
        taken: impl Fn(&Track) -> bool,
    ) -> Vec<AudioPiece> {
        let mut pieces = vec![];
        for track in &t.tracks {
            if !taken(track) {
                continue;
            }
            for clip in track.clips.iter().filter(|c| c.enabled) {
                let Some(media) = clip.media() else {
                    continue;
                };
                let Some(sound) = project
                    .media
                    .iter()
                    .find(|m| m.id == *media)
                    .and_then(|m| m.facts.audio.as_ref())
                else {
                    continue;
                };
                let (before, after) = beyond(track, clip, None);
                let samples = |frame: i64| samples_at(frame, t.rate, t.sample_rate);
                let start = samples(clip.start.saturating_sub(before)).max(from);
                let end = samples(clip.end().saturating_add(after)).min(to);
                if start >= end {
                    continue;
                }
                if clip.retime.is_some() {
                    pieces_along(t, track, clip, None, sound.rate, (start, end), &mut pieces);
                    continue;
                }
                let pans = match &clip.pan {
                    AudioParam::Fixed(_) => None,
                    keys @ AudioParam::Keys(_) => {
                        Some((SourceClock::of(clip, t.rate, t.sample_rate), keys.clone()))
                    }
                };
                let pan = match (&clip.pan, &pans) {
                    (AudioParam::Fixed(pan), _) => single(*pan),
                    (_, Some((clock, keys))) => single(keys.value_at(clock.seconds(start))),
                    (_, None) => 0.0,
                };
                pieces.push(AudioPiece {
                    clip: clip.id.clone(),
                    track: track.id.clone(),
                    media: media.clone(),
                    from: start,
                    to: end,
                    sounds: (start, end),
                    source_start: span::source_sample(
                        clip,
                        t.rate,
                        start,
                        t.sample_rate,
                        sound.rate,
                    ),
                    speed: (clip.speed.num, clip.speed.den),
                    reverse: clip.reverse,
                    pan,
                    gain: envelope(t, track, clip, None, start, end),
                    pans,
                    outer_pan: None,
                    outer: None,
                });
            }
        }
        pieces
    }

    /// Numbers that follow from a seed, the same each time.
    struct Numbers(u64);

    impl Numbers {
        /// The next of them, from 0 to below `most`.
        fn below(&mut self, most: i64) -> i64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            i64::try_from(self.0 >> 33).unwrap_or(0) % most
        }

        /// One of `these`, by the next of them.
        fn one<T: Copy>(&mut self, these: &[T]) -> T {
            let most = i64::try_from(these.len()).unwrap_or(1);
            these[usize::try_from(self.below(most)).unwrap_or(0)]
        }
    }

    /// The sample with tracks of sound made from `seed`: A1 and A2, and A3, which is off. Each
    /// has clips that meet or lie apart, of m1, of media without sound, of media that the
    /// project has not, and of a colour; some off, faded, louder, backward, at half the speed
    /// or with speed points; and crossfades at some of its cuts, some naming a clip that is not
    /// there. The project has a second media of the id of m1, without sound. Where it is not
    /// `tidy`, each track is besides left as no operation leaves one: its clips out of order,
    /// two of them of one id, its transitions out of order, or two of them at one cut.
    fn sounding(seed: u64, tidy: bool) -> Project {
        use crate::time::Speed;
        let mut numbers = Numbers(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut project = Project::sample();
        let mut silent = project.media[0].clone();
        silent.id = "m2".into();
        silent.facts.audio = None;
        let mut twin = silent.clone();
        twin.id = "m1".into();
        project.media.extend([silent, twin]);
        let mut tracks = vec![];
        for id in ["A1", "A2", "A3"] {
            let mut track = Track::new(id, TrackKind::Audio);
            track.enabled = id != "A3";
            let mut start = 0;
            for k in 0..=numbers.below(12) {
                start += numbers.one(&[0, 0, 0, 3]);
                let length = 5 + numbers.below(30);
                let name = format!("{id}c{k}");
                let mut clip = if numbers.below(10) == 0 {
                    let color = Rgba([0, 0, 0, 255]);
                    Clip::new(name, Source::Color { color }, start, length)
                } else {
                    let media = numbers.one(&["m1", "m1", "m1", "m2", "gone"]);
                    let begins = at(15360 * numbers.below(3));
                    Clip::of_media(name, media, begins, start, length)
                };
                clip.enabled = numbers.below(8) != 0;
                clip.fade_in = numbers.below(3) * 2;
                clip.fade_out = numbers.below(3) * 2;
                clip.gain_db = numbers.one(&[0.0, -6.0, 6.0]).into();
                clip.reverse = numbers.below(5) == 0;
                if numbers.below(6) == 0 {
                    clip.speed = Speed { num: 1, den: 2 };
                }
                if numbers.below(9) == 0 {
                    let points = speed_points(&[(0, 1, 1), (length / 2, -1, 2)]);
                    clip.set_mapping(Some(points));
                }
                if k > 0 && numbers.below(2) == 0 {
                    let left = if numbers.below(9) == 0 {
                        "gone".to_owned()
                    } else {
                        format!("{id}c{}", k - 1)
                    };
                    track.transitions.push(Transition {
                        id: format!("{id}x{k}"),
                        kind: TransitionKind::Crossfade,
                        left,
                        right: clip.id.clone(),
                        length: 2 + numbers.below(6),
                        align: numbers.one(&[Alignment::Center, Alignment::Start, Alignment::End]),
                        fade_in_level_db: numbers
                            .one(&[CrossfadeLevel::Zero, CrossfadeLevel::Plus3]),
                        fade_out_level_db: numbers
                            .one(&[CrossfadeLevel::Zero, CrossfadeLevel::Plus3]),
                        smooth: None,
                    });
                }
                start += length;
                track.clips.push(crate::Shared::new(clip));
            }
            if !tidy {
                let last = track.clips.len() - 1;
                match numbers.below(4) {
                    0 => track.clips.swap(0, last),
                    1 => track.clips[last].id = track.clips[0].id.clone(),
                    2 => track.transitions.reverse(),
                    _ => {
                        let again = track.transitions.first().cloned();
                        track.transitions.extend(again);
                    }
                }
            }
            tracks.push(crate::Shared::new(track));
        }
        project.timelines[0].tracks = tracks;
        project
    }

    #[test]
    fn the_sound_of_generated_tracks_is_what_looking_through_them_for_each_clip_gives() {
        let on = |track: &Track| track.kind == TrackKind::Audio && track.enabled;
        for seed in 1..=300 {
            for tidy in [true, false] {
                let project = sounding(seed, tidy);
                let timeline = &project.timelines[0];
                let asked = [
                    (i64::MIN, i64::MAX),
                    (0, 96_000),
                    (50_000, 51_000),
                    (300_000, 100_000),
                ];
                for (from, to) in asked {
                    let said = format!("seed {seed}, tidy {tidy}, from {from} to {to}");
                    assert_eq!(
                        sources_between(timeline, &project, from, to),
                        pieces_looked_through(timeline, &project, from, to, on),
                        "{said}"
                    );
                    assert_eq!(
                        audio_between(timeline, &project, from, to),
                        pieces_looked_through(timeline, &project, from, to, |track| {
                            heard(timeline, track)
                        }),
                        "{said}"
                    );
                }
            }
        }
    }

    #[test]
    fn of_two_media_of_one_id_a_clip_of_sound_reads_the_first_as_a_search_finds_it() {
        // A second media of the id of m1, without sound, after it: the clips read the first.
        let mut project = project();
        let mut silent = project.media[0].clone();
        silent.facts.audio = None;
        project.media.push(silent);
        let by_id = first_by_id(&project.media);
        assert_eq!(by_id.len(), 1);
        assert!(by_id["m1"].facts.audio.is_some());
        let clips = |project: &Project| -> Vec<String> {
            sources_between(&project.timelines[0], project, i64::MIN, i64::MAX)
                .into_iter()
                .map(|piece| piece.clip)
                .collect()
        };
        assert_eq!(clips(&project), ["c6", "c7"]);
        // The one without sound before the other: no clip of it sounds.
        project.media.swap(0, 1);
        assert_eq!(clips(&project), [] as [&str; 0]);
        // Past the end of the last clip, nothing sounds, whatever its media.
        project.media.swap(0, 1);
        assert_eq!(
            sources_between(&project.timelines[0], &project, 192_000, 400_000),
            [] as [AudioPiece; 0]
        );
    }

    /// [`project`] with its dissolve x4, of 10 frames over [45, 55), made a Smooth Cut of
    /// `settings` (none: the settings of a new one).
    fn smoothed(settings: Option<SmoothCut>) -> Project {
        let mut project = project();
        let x4 = &mut project.timelines[0].tracks[0].transitions[0];
        x4.kind = TransitionKind::SmoothCut;
        x4.smooth = settings;
        project
    }

    /// The place in its media of the picture that the layer of `clip` shows at `frame` of t1.
    fn tick_of(project: &Project, frame: i64, clip: &str) -> i64 {
        let layers = video_at(&project.timelines[0], project, frame);
        let found = layers.into_iter().find(|layer| layer.clip == clip);
        match found.map(|layer| layer.content) {
            Some(Content::Media { tick, .. }) => tick,
            other => panic!("{clip} at {frame}: {other:?}"),
        }
    }

    #[test]
    fn a_smooth_cut_shows_one_morph_on_the_two_layers_of_a_dissolve() {
        let dissolved = project();
        let smooth = smoothed(None);
        for frame in 45..55 {
            let was = video_at(&dissolved.timelines[0], &dissolved, frame);
            let now = video_at(&smooth.timelines[0], &smooth, frame);
            // The layers of the dissolve, of its opacities, pictures and all, but for the morph.
            let bare: Vec<Layer> = now
                .iter()
                .map(|layer| Layer {
                    morph: None,
                    ..layer.clone()
                })
                .collect();
            assert_eq!(bare, was, "frame {frame}");
            // Frame k of the 10 is (k + 1) / 11 of the way from c1's picture to c2's.
            let weight = single(ratio(i128::from(frame - 45) + 1, 11));
            let (left, right) = (tick_of(&smooth, frame, "c1"), tick_of(&smooth, frame, "c2"));
            let morph = |clip: &str, tick: i64, of_left: bool| Morph {
                clip: clip.into(),
                media: "m1".into(),
                tick,
                weight,
                left: of_left,
                settings: SmoothCut::DEFAULT,
            };
            assert_eq!(
                now[0].morph,
                Some(morph("c2", right, true)),
                "frame {frame}"
            );
            assert_eq!(
                now[1].morph,
                Some(morph("c1", left, false)),
                "frame {frame}"
            );
        }
        // Before it and after it, one layer, of no morph.
        for frame in [44, 55] {
            assert_eq!(
                video_at(&smooth.timelines[0], &smooth, frame),
                video_at(&dissolved.timelines[0], &dissolved, frame),
                "frame {frame}"
            );
        }
    }

    #[test]
    fn a_faster_smooth_cut_morphs_the_last_picture_before_the_cut_with_the_first_after_it() {
        let dissolved = project();
        let settings = SmoothCut {
            mode: SmoothMode::Faster,
            speed_warp: false,
        };
        let smooth = smoothed(Some(settings));
        // The cut is at frame 50: c1's last picture is the one at 49, c2's first the one at 50.
        let (last, first) = (tick_of(&dissolved, 49, "c1"), tick_of(&dissolved, 50, "c2"));
        for frame in 45..55 {
            let now = video_at(&smooth.timelines[0], &smooth, frame);
            let was = video_at(&dissolved.timelines[0], &dissolved, frame);
            let shown = |tick: i64| Content::Media {
                media: "m1".into(),
                tick,
            };
            assert_eq!(
                (&now[0].content, &now[1].content),
                (&shown(last), &shown(first)),
                "frame {frame}"
            );
            let other = |layer: &Layer| layer.morph.as_ref().map(|morph| (morph.tick, morph.left));
            assert_eq!(
                (other(&now[0]), other(&now[1])),
                (Some((first, true)), Some((last, false))),
                "frame {frame}"
            );
            // Of the opacities of the dissolve.
            assert_eq!(
                (now[0].opacity, now[1].opacity),
                (was[0].opacity, was[1].opacity),
                "frame {frame}"
            );
        }
    }

    #[test]
    fn a_smooth_cut_of_a_side_that_is_no_picture_of_media_is_a_dissolve() {
        let mut smooth = smoothed(None);
        let mut dissolved = project();
        for each in [&mut smooth, &mut dissolved] {
            let c2 = &mut each.timelines[0].tracks[0].clips[1];
            c2.source = Source::Color {
                color: Rgba([10, 20, 30, 255]),
            };
        }
        for frame in 45..55 {
            let now = video_at(&smooth.timelines[0], &smooth, frame);
            assert!(now.iter().all(|layer| layer.morph.is_none()), "{frame}");
            assert_eq!(now, video_at(&dissolved.timelines[0], &dissolved, frame));
        }
        // A side that is off: the other alone, as a dissolve shows it.
        let mut off = smoothed(None);
        off.timelines[0].tracks[0].clips[1].enabled = false;
        let now = video_at(&off.timelines[0], &off, 50);
        assert_eq!(now.len(), 1);
        assert_eq!(now[0].morph, None);
    }
}

//! The one seam through which the pictures that models make reach every picture drawn (video
//! spec §10.1, §10.6): the timeline monitor (its frames, its nested timelines and its
//! comparisons), an export, the render cache's renderer and the probe each make a layer of media
//! by [`source`], in the place of `render::picture_source` and `render::layer_color`, with the
//! hooks and the [`Wanted`] that its readers were given (`play::sources::Sources::video`).
//!
//! - **What a layer shows.** The picture as it was read, unless models make it: `UltraNR`'s
//!   denoised picture first, where the clip's source node has it (§10.5); then Speed Warp's
//!   in-between, where the clip is drawn by Speed Warp and its frame lies between two pictures
//!   that follow one another (§10.2); or the morph of a Smooth Cut (§10.3). A clip of Standard or
//!   Enhanced motion estimation, or of none of these, is drawn as it always was, to the bit.
//! - **Preview and export.** A made picture that the derived cache holds is drawn. One that it
//!   lacks is, in a preview ([`Wanted::Preview`]), drawn by its stand-in (the picture as read,
//!   the in-between or morph of the compositor's optical flow), the layer flagged so
//!   ([`Drawn::stand_in`]), and the job that makes it is asked as the engine's own; in an export
//!   ([`Wanted::Export`]) it is made there and then, on the export's thread, and kept. Where the
//!   hooks are off (no parts attached) a layer that models make is its stand-in, flagged: the
//!   hooks being off is never taken for a clip of no models.
//! - **Super Scale.** A picture read from the original where Super Scale is in force and its
//!   file is not made yet (`Read::scaled_pending`) is a stand-in too: the compositor fits the
//!   smaller picture as it fits any.
//! - **Smooth Cut.** The two sides are morphed only where they are alike ([`morphable`]): the
//!   same layout, coding, input space and rotation of their pictures, and `UltraNR` in force on
//!   both or on neither, so that the two pictures mixed are of one kind. Else each layer shows
//!   its own picture and the two are dissolved, with Speed Warp or without: that is what the
//!   transition is then, no stand-in.
//! - **Read ahead.** While a monitor plays, the items of the series that the frames about to be
//!   shown read are read into the derived cache's memory on its own thread ([`ahead`]).

use std::cell::RefCell;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use clavilux_compose::flow::Pair;
use clavilux_compose::yuv::Layout;
use clavilux_compose::{LayerColor, Source, YuvCoding};
use clavilux_infer::Cancel;
use clavilux_media::NativePicture;
use clavilux_model::color_management::{self, MediaInput};
use clavilux_model::fusion::Kind as NodeKind;
use clavilux_model::project::{Clip, Media, Project, Timeline, TrackKind, TransitionKind};
use clavilux_model::resolve::{self, Blend, Content, Layer, Morph};
use clavilux_model::{color, footage, grade, motion, span, super_scale, InputSpace};
use serde_json::{json, Value};

use super::made::{speed_warp, ultra_nr, Picture};
use super::store::{Encoding, Series, SeriesId};
use super::{Hooks, VideoParts};
use crate::play::sources::Read;
use crate::render::{self, Second};

/// Whom a picture is drawn for: a preview draws a stand-in where a result is not cached yet (and
/// asks the job that makes it as the engine's own), an export makes it there and then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wanted {
    /// The timeline monitor, the render cache's renderer unasked, the probe, the comparisons.
    #[default]
    Preview,
    /// An export, and the render cache's renderer where a client asked it to render.
    Export,
}

/// What a lookup of what a model makes found: the result, one that is not made yet (a preview
/// draws a stand-in, and the frame is provisional), or nothing there (no model is in force, or a
/// frame that a track did not reach).
#[derive(Clone, Debug)]
pub enum Found<T> {
    Ready(T),
    Pending,
    Off,
}

/// What a layer of media shows: its source and how its colour is made, and whether that is a
/// stand-in for what a model makes, which makes the frame provisional (never written to the
/// render cache, and drawn again once the result is there).
pub struct Drawn {
    pub source: Source,
    pub color: LayerColor,
    pub stand_in: bool,
}

/// How long the draw paths wait before they ask again, as the engine's own, a job that they
/// asked: a picture missing at every frame drawn asks its job once in so long at most (the
/// queue would answer the one that waits or runs anyway).
const ASK_EVERY: Duration = Duration::from_secs(2);

/// How many of the jobs asked are remembered for [`ASK_EVERY`].
const ASKED_MOST: usize = 64;

/// How `UltraNR` keeps the items of its series (§6.3): one made picture a chunk, as it is.
const NR_CHUNK: u32 = 1;

/// The kind of the series and of the jobs of `UltraNR` (§6.3, §7.2).
const NR_KIND: &str = "ultra_nr";

/// The jobs that the draw paths asked last as the engine's own, by the address of the parts of
/// their engine and their fields, with when: only what spaces the asks out, never a way to the
/// hooks or the parts.
static ASKED: Mutex<Vec<(usize, String, Instant)>> = Mutex::new(Vec::new());

thread_local! {
    /// Why the last picture that models make, asked on this thread for an export, could not be
    /// made ([`failure`]).
    static FAILED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// What a layer of media shows, for the monitor and the export alike (§10.1): the picture that
/// was read (`first`, and `second` with how it is mixed where the clip shows two), as
/// `render::picture_source` and `render::layer_color` make it, unless models make its picture:
/// `UltraNR`'s denoised pictures where the clip's source node has it, then Speed Warp's
/// in-between where the clip is drawn by Speed Warp and the frame lies between two pictures that
/// follow one another, or, of a layer of a Smooth Cut, the morph with the other side's picture
/// (`morph`: that picture, read by the reader of the clip's track, with the layer's
/// [`Morph`]). In a preview a picture not made yet is drawn by its stand-in and its job asked
/// as the engine's own; in an export it is made there and then, and kept. Where the hooks are
/// off and models make the picture, it is the stand-in, flagged.
#[must_use]
#[allow(
    clippy::too_many_arguments,
    reason = "the seam's signature (§10.1): what is drawn, what was read of it, and for whom"
)]
pub fn source(
    hooks: &Hooks,
    project: &Project,
    clip: &Clip,
    media: &Media,
    first: &Read,
    second: Option<(&Read, Blend)>,
    morph: Option<(&Read, &Morph)>,
    wanted: Wanted,
) -> Drawn {
    let denoised = grade::ai::source_nr(clip).is_some();
    let warped = second.is_some_and(|(read, blend)| warps(project, clip, first, read, blend));
    // A picture of the original read where Super Scale's file is not made yet is the plain
    // upscale that the compositor makes of it: a stand-in.
    let pending = first.scaled_pending || morph.is_some_and(|(partner, _)| partner.scaled_pending);
    if !denoised && !warped && morph.is_none() && !pending {
        return plain(first, second);
    }
    let parts = hooks.parts();
    let mut drawing = Drawing {
        hooks,
        parts: parts.as_ref(),
        project,
        wanted,
        stand_in: pending,
    };
    if let Some((partner, morph)) = morph {
        return drawing.morphed((clip, media), first, (partner, morph));
    }
    let picture = drawing.denoised(clip, media, first);
    let second = second.map(|(read, blend)| {
        let after = drawing.denoised(clip, media, read);
        (read, blend, after)
    });
    match second {
        Some(second) if warped => drawing.warped((clip, media), (first, picture), second),
        second => drawing.mixed(first, picture, second),
    }
}

/// Why the last picture that models make, asked on this thread for an export, could not be made
/// (its model is not installed, or its run failed): the layer was then its stand-in. None where
/// every one was made. Taken: it is none afterwards until another fails.
#[must_use]
pub(crate) fn failure() -> Option<String> {
    FAILED.with(|failed| failed.borrow_mut().take())
}

/// Preserve the original export failure across stand-in decisions.
pub(crate) fn record_failure(message: String) {
    FAILED.with(|failed| {
        failed.borrow_mut().get_or_insert(message);
    });
}

/// What a layer of media shows of what was read, as it always did: the picture, or the two that
/// a clip retimed by Frame Blend or Optical Flow mixes, as `render::picture_source` makes them.
fn plain(first: &Read, second: Option<(&Read, Blend)>) -> Drawn {
    let second = second.map(|(read, blend)| Second::of(first, read.clone(), blend));
    Drawn {
        color: render::layer_color(&first.picture),
        source: render::picture_source(Arc::clone(&first.picture), second, first.rotation),
        stand_in: false,
    }
}

/// Whether a clip of `project` drawn by Speed Warp shows the in-between of `first` and
/// `second` (§10.2): it mixes them along the motion between them, and they follow one another.
fn warps(project: &Project, clip: &Clip, first: &Read, second: &Read, blend: Blend) -> bool {
    blend.flow
        && first.picture.alpha == clavilux_media::Alpha::Opaque
        && second.picture.alpha == clavilux_media::Alpha::Opaque
        && first.provenance.decoded_frame + 1 == second.provenance.decoded_frame
        && motion::speed_warp(project, clip)
}

/// A layer being drawn: the hooks and the parts behind them, the project, for whom, and whether
/// a picture of it was a stand-in so far.
struct Drawing<'a> {
    hooks: &'a Hooks,
    parts: Option<&'a Arc<VideoParts>>,
    project: &'a Project,
    wanted: Wanted,
    stand_in: bool,
}

/// What the derived cache holds of an item of a made picture.
enum Made {
    /// The made picture.
    Picture(Picture),
    /// An empty item: none was made, of two pictures across a cut.
    Empty,
    /// Nothing: it is not made yet, or cannot be read.
    Missing,
}

impl Drawing<'_> {
    /// The picture of `read`, of `clip` of `media`, denoised where `UltraNR` is in force for
    /// the clip (§10.5), else as it was read; a stand-in where the denoised picture is not made
    /// yet or the hooks are off.
    fn denoised(&mut self, clip: &Clip, media: &Media, read: &Read) -> Arc<NativePicture> {
        if grade::ai::source_nr(clip).is_none() {
            return Arc::clone(&read.picture);
        }
        if self.parts.is_none() {
            self.stand_in = true;
            return Arc::clone(&read.picture);
        }
        match ultra_nr::denoised(self.hooks, self.project, clip, media, read, self.wanted) {
            Found::Ready(picture) => picture,
            Found::Pending => {
                self.unmade(&clip.id, "UltraNR cannot prepare the requested frame");
                Arc::clone(&read.picture)
            }
            Found::Off => Arc::clone(&read.picture),
        }
    }

    /// The layer of `picture`, the first picture of `first` (or what was made of it), with the
    /// second of a clip that shows two, as the compositor mixes them (by its optical flow where
    /// the clip is retimed by Optical Flow): today's drawing of what was read, of pictures that
    /// may be denoised.
    fn mixed(
        self,
        first: &Read,
        picture: Arc<NativePicture>,
        second: Option<(&Read, Blend, Arc<NativePicture>)>,
    ) -> Drawn {
        let second =
            second.map(|(read, blend, after)| second_of((first, &picture), read, blend, after));
        Drawn {
            color: render::layer_color(&picture),
            source: render::picture_source(picture, second, first.rotation),
            stand_in: self.stand_in,
        }
    }

    /// The layer of `picture` alone, where `first` was read.
    fn alone(self, first: &Read, picture: Arc<NativePicture>) -> Drawn {
        Drawn {
            color: render::layer_color(&picture),
            source: Source::Picture(picture, first.rotation),
            stand_in: self.stand_in,
        }
    }

    /// The layer of `made`, a made picture, drawn where `like` was read: of the original's size,
    /// which the compositor fits as it fits any picture, a proxy's place too.
    fn shown(self, made: &Picture, like: &Read) -> Drawn {
        let native = Arc::new(made.native(&like.picture));
        Drawn {
            color: render::layer_color(&native),
            source: Source::Picture(native, like.rotation),
            stand_in: self.stand_in,
        }
    }

    /// What models make of `clip` could not be made where it was to be, for the reason
    /// `message`: the layer is its stand-in, which an export tells ([`failure`]).
    fn unmade(&mut self, clip: &str, message: &str) {
        self.stand_in = true;
        told_once(clip, message);
        if self.wanted == Wanted::Export {
            record_failure(format!("clip {clip}: {message}"));
        }
    }

    /// The layer of a clip drawn by Speed Warp at a frame between `first` and `second` (§10.2):
    /// the in-between that the series of the clip holds; the first picture alone where they are
    /// across a cut; else, in a preview, the in-between of the compositor's optical flow, a
    /// stand-in, its job asked; in an export, the in-between made now and kept.
    fn warped(
        mut self,
        (clip, media): (&Clip, &Media),
        (first, picture): (&Read, Arc<NativePicture>),
        (read, blend, after): (&Read, Blend, Arc<NativePicture>),
    ) -> Drawn {
        let Some(parts) = self.parts else {
            self.stand_in = true;
            return self.mixed(first, picture, Some((read, blend, after)));
        };
        let device = parts.ai.device_of(speed_warp::MODEL);
        let id = speed_warp::warp_id(self.project, clip, media, device);
        let item = speed_warp::warp_item(first.provenance.decoded_frame, blend.weight);
        match found(parts, &id, item) {
            Made::Picture(made) => self.shown(&made, first),
            Made::Empty => self.alone(first, picture),
            Made::Missing if self.wanted == Wanted::Export => {
                let scale = speed_warp::scale_of(self.project, clip, media);
                let pictures = (&*picture, &*after);
                let cancel = Cancel::new();
                match speed_warp::between(&parts.ai, pictures, blend.weight, scale, true, &cancel) {
                    Ok(made) => {
                        keep(parts, &id, item, made.as_ref());
                        match made {
                            Some(made) => self.shown(&made, first),
                            None => self.alone(first, picture),
                        }
                    }
                    Err(error) => {
                        self.unmade(&clip.id, &error.to_string());
                        self.mixed(first, picture, Some((read, blend, after)))
                    }
                }
            }
            Made::Missing => {
                ask_for_clip(parts, self.project, speed_warp::WARP_JOB, &clip.id);
                self.stand_in = true;
                self.mixed(first, picture, Some((read, blend, after)))
            }
        }
    }

    /// The layer of a Smooth Cut (§10.3): the morph from the left clip's picture to the right's
    /// at the morph's weight, of `first`, the picture of this layer's clip, and `partner`, the
    /// other side's, each denoised by its own clip; the layer's own picture alone, as a dissolve
    /// shows it, where the two sides are not alike ([`morphable`]). Without Speed Warp the morph
    /// is the compositor's optical flow, live; with it, the made picture of the series of the
    /// transition, or, not made yet, the morph of the optical flow as its stand-in in a preview,
    /// and made now and kept in an export.
    fn morphed(
        mut self,
        (clip, media): (&Clip, &Media),
        first: &Read,
        (partner, morph): (&Read, &Morph),
    ) -> Drawn {
        let other =
            clip_named(self.project, &morph.clip).zip(media_named(self.project, &morph.media));
        let alike = other.is_some_and(|(other_clip, other_media)| {
            morphable(
                self.project,
                (clip, media, &*first.picture, first.rotation),
                (other_clip, other_media, &*partner.picture, partner.rotation),
            )
        });
        let picture = self.denoised(clip, media, first);
        let Some((other_clip, other_media)) = other.filter(|_| alike) else {
            return self.alone(first, picture);
        };
        let other = self.denoised(other_clip, other_media, partner);
        let sides = if morph.left {
            Sides {
                left: (first, picture, clip),
                right: (partner, other, other_clip),
            }
        } else {
            Sides {
                left: (partner, other, other_clip),
                right: (first, picture, clip),
            }
        };
        let flowed = sides.flowed(morph.weight, first.rotation);
        let color = render::layer_color(&first_of(&sides, morph.left));
        if !morph.settings.speed_warp
            || first.picture.alpha != clavilux_media::Alpha::Opaque
            || partner.picture.alpha != clavilux_media::Alpha::Opaque
        {
            return self.flowing(flowed, color);
        }
        let Some(parts) = self.parts else {
            self.stand_in = true;
            return self.flowing(flowed, color);
        };
        // The series of the transition, its frame `k`, and the scale that it is made at: of
        // the left clip's media, as the series says it.
        let pictures = [
            sides.left.0.provenance.decoded_frame,
            sides.right.0.provenance.decoded_frame,
        ];
        let ids = (sides.left.2.id.as_str(), sides.right.2.id.as_str());
        let device = parts.ai.device_of(speed_warp::MODEL);
        let Some((cut, frames, item)) = smooth_cut_of(self.project, ids, morph.weight, pictures)
        else {
            self.unmade(&clip.id, "Smooth Cut cannot resolve its source frame pair");
            return self.flowing(flowed, color);
        };
        let made = speed_warp::smooth_id(self.project, &cut, &frames, device).zip(
            speed_warp::media_of(self.project, cut.left)
                .map(|left| speed_warp::scale_of(self.project, cut.left, left)),
        );
        let Some((id, scale)) = made else {
            self.unmade(
                &clip.id,
                "Smooth Cut has no source or scale for this transition",
            );
            return self.flowing(flowed, color);
        };
        match found(parts, &id, item) {
            Made::Picture(made) => self.shown(&made, first),
            // An empty item: none was made of it, and the morph of the optical flow is shown.
            Made::Empty => self.flowing(flowed, color),
            Made::Missing if self.wanted == Wanted::Export => {
                let pictures = (&*sides.left.1, &*sides.right.1);
                let cancel = Cancel::new();
                match speed_warp::between(&parts.ai, pictures, morph.weight, scale, false, &cancel)
                {
                    Ok(Some(made)) => {
                        keep(parts, &id, item, Some(&made));
                        self.shown(&made, first)
                    }
                    Ok(None) => self.flowing(flowed, color),
                    Err(error) => {
                        self.unmade(&clip.id, &error.to_string());
                        self.flowing(flowed, color)
                    }
                }
            }
            Made::Missing => {
                let asked = json!({
                    "kind": speed_warp::SMOOTH_JOB,
                    "timeline": cut.timeline.id,
                    "transition": cut.transition.id,
                });
                ask_own(parts, &asked);
                self.stand_in = true;
                self.flowing(flowed, color)
            }
        }
    }

    /// The layer of the morph of the optical flow, `flowed`, decoded as `color` says.
    fn flowing(self, flowed: Source, color: LayerColor) -> Drawn {
        Drawn {
            source: flowed,
            color,
            stand_in: self.stand_in,
        }
    }
}

/// The two sides of a Smooth Cut being morphed: of each, what was read, its picture (denoised
/// where `UltraNR` is in force for it), and its clip.
struct Sides<'r> {
    left: (&'r Read, Arc<NativePicture>, &'r Clip),
    right: (&'r Read, Arc<NativePicture>, &'r Clip),
}

impl Sides<'_> {
    /// The morph of the compositor's optical flow, from the left picture to the right one,
    /// `weight` of the way, turned `rotation` degrees: the two known by the files of both sides
    /// and the frame of each, so that the flows between them are kept apart from those of any
    /// other two (and, where `UltraNR` made them, from those of the pictures as read).
    fn flowed(&self, weight: f32, rotation: i16) -> Source {
        let (left, of_left, _) = &self.left;
        let (right, of_right, _) = &self.right;
        let mut named = format!("{}+{}", render::file_of(left), render::file_of(right));
        let denoised =
            !Arc::ptr_eq(of_left, &left.picture) || !Arc::ptr_eq(of_right, &right.picture);
        if denoised {
            named.push_str(" ultra_nr");
        }
        Source::Between {
            first: Arc::clone(of_left),
            second: Arc::clone(of_right),
            weight,
            rotation,
            flow: Some(Pair {
                media: named,
                first: left.provenance.decoded_frame,
                second: right.provenance.decoded_frame,
            }),
        }
    }
}

/// The picture of the layer whose sides are `sides`: the left one's where it is the left
/// clip's layer.
fn first_of(sides: &Sides<'_>, left: bool) -> Arc<NativePicture> {
    if left {
        Arc::clone(&sides.left.1)
    } else {
        Arc::clone(&sides.right.1)
    }
}

/// The second picture of a clip that shows two, `after`, the picture of `read` or what was made
/// of it, mixed with `picture`, the first's, by `blend`: as `render::Second::of` knows the two
/// for the flows between them, and, where either was denoised, known apart from the two as read,
/// whose flows are not theirs.
fn second_of(
    (first, picture): (&Read, &Arc<NativePicture>),
    read: &Read,
    blend: Blend,
    after: Arc<NativePicture>,
) -> Second {
    let mut second = Second::of(first, read.clone(), blend);
    let denoised = !Arc::ptr_eq(picture, &first.picture) || !Arc::ptr_eq(&after, &read.picture);
    second.picture = after;
    if let (true, Some(flow)) = (denoised, second.flow.as_mut()) {
        flow.media.push_str(" ultra_nr");
    }
    second
}

/// The Smooth Cut whose morph a layer shows, the source frames of the two pictures that it
/// morphs at each of its frames, and the frame `k` of it at the morph's `weight`: of the Smooth
/// Cuts from clip `left` to clip `right` (a project may hold copies of one timeline, of the
/// same clips), the one that morphs `pictures` (the left's and the right's source frames) at
/// `k`; else the first of them.
fn smooth_cut_of<'p>(
    project: &'p Project,
    (left, right): (&str, &str),
    weight: f32,
    pictures: [i64; 2],
) -> Option<(speed_warp::Cut<'p>, Vec<[i64; 2]>, i64)> {
    let mut first = None;
    for cut in speed_warp::cuts_between(project, left, right) {
        let Some(frames) = speed_warp::smooth_frames(project, &cut) else {
            continue;
        };
        let k = speed_warp::smooth_item(weight, cut.transition.length);
        let at = usize::try_from(k).ok().and_then(|at| frames.get(at));
        if at == Some(&pictures) {
            return Some((cut, frames, k));
        }
        if first.is_none() {
            first = Some((cut, frames, k));
        }
    }
    first
}

/// What the series `id` holds of `item`, in the derived cache of `parts`.
fn found(parts: &VideoParts, id: &SeriesId, item: i64) -> Made {
    let Ok(series) = Series::open(&parts.stores, id, speed_warp::CHUNK, speed_warp::ENCODING)
    else {
        return Made::Missing;
    };
    match series.get(item) {
        Ok(Some(bytes)) if bytes.is_empty() => Made::Empty,
        Ok(Some(bytes)) => Picture::from_bytes(&bytes).map_or(Made::Missing, Made::Picture),
        Ok(None) | Err(_) => Made::Missing,
    }
}

/// Keep `made`, the picture made of item `item` of the series `id`, or none of it (an empty
/// item), in the derived cache of `parts`: what an export made is kept for the next.
fn keep(parts: &VideoParts, id: &SeriesId, item: i64, made: Option<&Picture>) {
    let kept = Series::open(&parts.stores, id, speed_warp::CHUNK, speed_warp::ENCODING).and_then(
        |series| {
            series.put(item, &speed_warp::bytes_of(made))?;
            series.flush()
        },
    );
    if let Err(error) = kept {
        crate::log::log(
            "made_not_kept",
            &json!({"kind": id.kind, "item": item, "error": error.to_string()}),
        );
    }
}

/// Tell, once a session, that a picture of `clip` could not be made where it was to be: it is
/// drawn by its stand-in.
fn told_once(clip: &str, error: &str) {
    static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !TOLD.swap(true, std::sync::atomic::Ordering::Relaxed) {
        crate::log::log("made_not_made", &json!({"clip": clip, "error": error}));
    }
}

/// Ask the job of kind `kind` of clip `clip` of `project`, on the first timeline that holds the
/// clip, as the engine's own job of `parts`.
fn ask_for_clip(parts: &Arc<VideoParts>, project: &Project, kind: &str, clip: &str) {
    if let Some(timeline) = timeline_of(project, clip) {
        ask_own(
            parts,
            &json!({"kind": kind, "timeline": timeline, "clip": clip}),
        );
    }
}

/// Ask `params` as the engine's own job of `parts`, unless the draw paths asked it in the last
/// [`ASK_EVERY`]. It never waits.
fn ask_own(parts: &Arc<VideoParts>, params: &Value) {
    let engine = Arc::as_ptr(parts).addr();
    let said = params.to_string();
    let now = Instant::now();
    {
        let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
        let recent = asked.iter().any(|(of, what, when)| {
            *of == engine && *what == said && now.saturating_duration_since(*when) < ASK_EVERY
        });
        if recent {
            return;
        }
        asked.retain(|(of, what, _)| !(*of == engine && *what == said));
        asked.push((engine, said, now));
        if asked.len() > ASKED_MOST {
            asked.remove(0);
        }
    }
    let _job = parts.jobs.ask_own(params.clone());
}

/// The id of the first timeline of `project` that holds a clip of id `clip`.
fn timeline_of<'p>(project: &'p Project, clip: &str) -> Option<&'p str> {
    project
        .timelines
        .iter()
        .find(|timeline| {
            timeline
                .tracks
                .iter()
                .any(|track| track.clips.iter().any(|each| each.id == clip))
        })
        .map(|timeline| timeline.id.as_str())
}

/// The clip of id `clip` of `project`: the first of the timelines in their order, and of their
/// tracks of picture.
fn clip_named<'p>(project: &'p Project, clip: &str) -> Option<&'p Clip> {
    project
        .timelines
        .iter()
        .find_map(|timeline| clip_in(timeline, clip))
}

/// The clip of id `clip` of the tracks of picture of `timeline`: the first in their order.
fn clip_in<'t>(timeline: &'t Timeline, clip: &str) -> Option<&'t Clip> {
    timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .flat_map(|track| &track.clips)
        .find(|each| each.id == clip)
        .map(|each| &**each)
}

/// The media of id `media` of `project`: the first of its id.
fn media_named<'p>(project: &'p Project, media: &str) -> Option<&'p Media> {
    project
        .media
        .iter()
        .find(|each| each.id == media)
        .map(|each| &**each)
}

/// The input space of media as colour management takes it: what colour management decides of
/// it where the project is managed, else the space that its facts say.
#[derive(Debug, PartialEq)]
enum Space {
    Managed(MediaInput),
    Said(InputSpace),
    Unknown,
}

/// The input space of `media` in `project`.
fn space_of(project: &Project, media: &Media) -> Space {
    if let Some((input, _)) = color_management::media_input(&project.color, media) {
        return Space::Managed(input);
    }
    media.facts.video.as_ref().map_or(Space::Unknown, |video| {
        Space::Said(color::input_space(video, None, InputSpace::REC709).0)
    })
}

/// Whether two pictures, `picture` of `media` turned by `rotation` and `its` of `other` turned
/// by `turned`, may be mixed into one (§10.3): laid out alike (size, sampling, depth, alpha),
/// coded alike (matrix and range), turned alike, and their media of one input space. The
/// compositor mixes two pictures in the codes of their files, as one layer's colour decodes
/// them, and RIFE works on the codes too.
#[must_use]
pub(crate) fn alike(
    project: &Project,
    (media, picture, rotation): (&Media, &NativePicture, i16),
    (other, its, turned): (&Media, &NativePicture, i16),
) -> bool {
    Layout::of(picture) == Layout::of(its)
        && YuvCoding::of_native(picture) == YuvCoding::of_native(its)
        && rotation == turned
        && space_of(project, media) == space_of(project, other)
}

/// Whether the two sides of a Smooth Cut are morphed (§10.3): their pictures as read (or as
/// their files hold them) are [`alike`], and `UltraNR` is in force for both clips or for
/// neither, so that the two mixed are pictures of one kind. Else the transition is a dissolve.
#[must_use]
pub(crate) fn morphable(
    project: &Project,
    (clip, media, picture, rotation): (&Clip, &Media, &NativePicture, i16),
    (other, its, picture_of_other, turned): (&Clip, &Media, &NativePicture, i16),
) -> bool {
    alike(
        project,
        (media, picture, rotation),
        (its, picture_of_other, turned),
    ) && grade::ai::source_nr(clip).is_some() == grade::ai::source_nr(other).is_some()
}

/// Whether a node of a composition is one of a model (§3.11).
fn of_a_model(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::MagicMask | NodeKind::DepthMap | NodeKind::Relight | NodeKind::ObjectRemoval
    )
}

/// Whether a Smooth Cut whose in-betweens are made by Speed Warp lies at either end of `clip`,
/// on a track of picture of `timeline`.
fn smooth_at(timeline: &Timeline, clip: &Clip) -> bool {
    timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .filter(|track| track.clips.iter().any(|each| each.id == clip.id))
        .flat_map(|track| &track.transitions)
        .any(|transition| {
            transition.kind == TransitionKind::SmoothCut
                && (transition.left == clip.id || transition.right == clip.id)
                && transition
                    .smooth
                    .unwrap_or(motion::SmoothCut::DEFAULT)
                    .speed_warp
        })
}

/// Whether models make the picture of `clip`, a clip of `timeline` of `project`, before its
/// composition and grade: Speed Warp draws it (`motion::speed_warp`), `UltraNR` is in force for
/// it (`grade::ai::source_nr`), a Smooth Cut with Speed Warp is at either end of it, Super Scale
/// is in force for its media, or its composition holds a node of a model.
#[must_use]
#[allow(
    dead_code,
    reason = "what the pages and the paths of later waves ask; the draw decides by what it reads"
)]
pub fn models_make_source(project: &Project, timeline: &Timeline, clip: &Clip) -> bool {
    let scaled = || {
        clip.media()
            .and_then(|media| media_named(project, media))
            .is_some_and(|media| super_scale::in_force(project, media).is_some())
    };
    let composed = || {
        clip.fusion.as_ref().is_some_and(|composition| {
            composition
                .nodes
                .iter()
                .any(|node| of_a_model(node.kind.kind()))
        })
    };
    motion::speed_warp(project, clip)
        || grade::ai::source_nr(clip).is_some()
        || smooth_at(timeline, clip)
        || composed()
        || scaled()
}

/// Whether the grade of `clip` reads a plane (§11): a corrector of it holds a Magic Mask or an
/// effect.
#[must_use]
#[allow(
    dead_code,
    reason = "what the pages and the paths of later waves ask; the grade asks its planes itself"
)]
pub fn models_grade(clip: &Clip) -> bool {
    !grade::ai::ai_nodes(&clip.grade).is_empty()
}

/// The items of each series that the frames about to be shown read: what [`ahead`] hands to
/// the derived cache, each series once.
type Wants = Vec<(SeriesId, Vec<i64>)>;

/// While a monitor plays: the items of the series that the layers of `frames` (the frames about
/// to be shown, the nearest first) will read, handed to the derived cache to read into its
/// memory on its own thread (`Stores::prefetch`), so that the draw finds them there: Speed
/// Warp's in-betweens, the morphs of Smooth Cuts with Speed Warp, and `UltraNR`'s denoised
/// pictures, of the clips of `timeline` and of those of the timelines that its clips are cut
/// from. It never waits, and does nothing where the hooks are off or nothing of `timeline` is
/// made by models.
pub fn ahead(hooks: &Hooks, project: &Project, timeline: &Timeline, frames: &[i64]) {
    let Some(parts) = hooks.parts() else {
        return;
    };
    if frames.is_empty() || !made_in(project, timeline, 0) {
        return;
    }
    let indexed = resolve::Indexed::of(timeline);
    let mut wants = Wants::new();
    for &frame in frames {
        let layers = indexed.video_at(project, frame);
        wanted_of(
            &parts,
            project,
            (timeline, Some(&indexed)),
            &layers,
            (0, &mut wants),
        );
    }
    for (id, items) in wants {
        let chunk = if id.kind == NR_KIND {
            NR_CHUNK
        } else {
            speed_warp::CHUNK
        };
        parts.stores.prefetch(&id, chunk, Encoding::Raw, items);
    }
}

/// Whether models make the pictures of any clip of picture of `timeline` of `project`, or of a
/// clip of a timeline that one of its clips is cut from, come to `depth` timelines deep: one
/// drawn by Speed Warp, one with `UltraNR` in force, or a Smooth Cut with Speed Warp. It looks
/// at the clips alone, and reads nothing.
fn made_in(project: &Project, timeline: &Timeline, depth: u8) -> bool {
    let tracks = timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video && track.enabled);
    for track in tracks {
        let smooth = track.transitions.iter().any(|transition| {
            transition.kind == TransitionKind::SmoothCut
                && transition
                    .smooth
                    .unwrap_or(motion::SmoothCut::DEFAULT)
                    .speed_warp
        });
        if smooth {
            return true;
        }
        for clip in track.clips.iter().filter(|clip| clip.enabled) {
            // Of a clip none of whose correctors has Motion Effects, no `UltraNR` is in force:
            // its grade's links are not looked through.
            let effects = clip.grade.nodes.iter().any(|node| {
                node.as_corrector()
                    .is_some_and(|corrector| corrector.motion.is_some())
            });
            if motion::speed_warp(project, clip)
                || (effects && grade::ai::source_nr(clip).is_some())
            {
                return true;
            }
            let inside = clip
                .nested()
                .and_then(|(other, _)| project.timelines.iter().find(|each| each.id == *other));
            if let Some(inside) = inside.filter(|_| depth < footage::DEEPEST) {
                if made_in(project, inside, depth + 1) {
                    return true;
                }
            }
        }
    }
    false
}

/// `item` of the series `id` put among `wants`, once.
fn want(wants: &mut Wants, id: SeriesId, item: i64) {
    match wants.iter_mut().find(|(of, _)| *of == id) {
        Some((_, items)) => {
            if !items.contains(&item) {
                items.push(item);
            }
        }
        None => wants.push((id, vec![item])),
    }
}

/// The items of the series that `layers`, layers of `timeline` (with its index, where it has
/// one), read, put among `wants`; of a layer of a clip cut from a track of another timeline,
/// those that the layers inside it read, as deep as such a clip is drawn.
fn wanted_of(
    parts: &Arc<VideoParts>,
    project: &Project,
    (timeline, indexed): (&Timeline, Option<&resolve::Indexed<'_>>),
    layers: &[Layer],
    (depth, wants): (u8, &mut Wants),
) {
    for layer in layers {
        match &layer.content {
            Content::Media { media, tick } => {
                let clip = match indexed {
                    Some(indexed) => indexed.clip(&layer.clip),
                    None => clip_in(timeline, &layer.clip),
                };
                let (Some(clip), Some(media)) = (clip, media_named(project, media)) else {
                    continue;
                };
                wanted_of_media(
                    parts,
                    project,
                    (timeline, clip, media),
                    (layer, *tick),
                    wants,
                );
            }
            Content::Nested(nested) if depth < footage::DEEPEST => {
                let inside = project
                    .timelines
                    .iter()
                    .find(|each| each.id == nested.timeline);
                if let Some(inside) = inside {
                    let within: (&Timeline, Option<&resolve::Indexed<'_>>) = (inside, None);
                    wanted_of(parts, project, within, &nested.layers, (depth + 1, wants));
                }
            }
            Content::Nested(_) | Content::Title { .. } | Content::Color { .. } => {}
        }
    }
}

/// The items of the series that `layer`, a layer of `clip` of `timeline`, of `media` at `tick`,
/// reads, put among `wants`.
fn wanted_of_media(
    parts: &Arc<VideoParts>,
    project: &Project,
    (timeline, clip, media): (&Timeline, &Clip, &Media),
    (layer, tick): (&Layer, i64),
    wants: &mut Wants,
) {
    let Some(video) = media.facts.video.as_ref() else {
        return;
    };
    let frame_of = |tick: i64| span::media_frame(tick, video.rate, media.facts.duration);
    let first = frame_of(tick);
    let second = layer.blend.map(|blend| (frame_of(blend.tick), blend));
    let device = parts.ai.device_of(speed_warp::MODEL);
    if let Some((next, blend)) = second {
        if blend.flow && next == first + 1 && motion::speed_warp(project, clip) {
            let id = speed_warp::warp_id(project, clip, media, device);
            want(wants, id, speed_warp::warp_item(first, blend.weight));
        }
    }
    if let Some(morph) = layer
        .morph
        .as_ref()
        .filter(|morph| morph.settings.speed_warp)
    {
        let other = media_named(project, &morph.media)
            .and_then(|other| other.facts.video.as_ref().map(|video| (other, video)));
        if let Some((other, its)) = other {
            let partner = span::media_frame(morph.tick, its.rate, other.facts.duration);
            let (ids, pictures) = if morph.left {
                ((clip.id.as_str(), morph.clip.as_str()), [first, partner])
            } else {
                ((morph.clip.as_str(), clip.id.as_str()), [partner, first])
            };
            if let Some((cut, frames, item)) = smooth_cut_of(project, ids, morph.weight, pictures) {
                if let Some(id) = speed_warp::smooth_id(project, &cut, &frames, device) {
                    want(wants, id, item);
                }
            }
        }
    }
    if grade::ai::source_nr(clip).is_some() {
        let asked = json!({"kind": NR_KIND, "timeline": timeline.id, "clip": clip.id});
        let ids = ultra_nr::series_ids(parts, project, &asked).unwrap_or_default();
        for (_, id) in ids {
            want(wants, id.clone(), first);
            if let Some((next, _)) = second {
                want(wants, id, next);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! The seam drawn of synthetic pictures, with no card and no model file: what it draws as it
    //! always did, the stand-ins where the hooks are off, the made pictures that the derived
    //! cache holds, what an export makes there and then (by a fake run of RIFE), the sides of a
    //! Smooth Cut that are morphed or dissolved, and what models make of a clip.

    use std::sync::atomic::AtomicBool;

    use clavilux_media::{PictureFormat, YuvMatrix};
    use clavilux_model::motion::{Motion, MotionEstimation, SmoothCut, SmoothMode};
    use clavilux_model::retime::RetimeProcess;
    use clavilux_model::{ColorRange, Time};
    use clavilux_pixels::Plane;

    use super::*;
    use crate::play::sources::Provenance;
    use crate::video_ai::jobs::VideoJobs;

    /// A picture of 4:2:0 of 8 bits of `width` × `height`, its frame `frame`, coded as `matrix`.
    fn picture(frame: i64, (width, height): (u32, u32), matrix: YuvMatrix) -> Arc<NativePicture> {
        let (w, h) = (width as usize, height as usize);
        Arc::new(NativePicture {
            frame,
            width,
            height,
            format: PictureFormat::Nv12,
            bits: 8,
            matrix,
            range: ColorRange::Limited,
            luma: vec![128; w * h],
            chroma: vec![128; w * h / 2],
            luma_stride: w,
            chroma_stride: w,
            ..NativePicture::default()
        })
    }

    /// What a reader gives of `picture`, source frame `frame` of m1 of the sample, for `clip`.
    fn read(clip: &str, picture: Arc<NativePicture>, frame: i64) -> Read {
        let tick = Time {
            ticks: frame * 614,
            scale: 15360,
        };
        Read {
            picture,
            exact: true,
            source: crate::transport::Source::Original,
            rotation: 0,
            provenance: Provenance {
                clip: clip.into(),
                media: "m1".into(),
                identity: Project::sample().media[0].identity.clone(),
                source: crate::transport::Source::Original,
                proxy_version: 0,
                requested_tick: tick,
                requested_frame: frame,
                decoded_frame: frame,
                decoded_tick: tick,
            },
            raw: None,
            scaled_pending: false,
        }
    }

    /// The sample with c1 retimed by Optical Flow, of the motion estimation `estimation`.
    fn flowing(estimation: Option<MotionEstimation>) -> Project {
        let mut project = Project::sample();
        let clip = &mut project.timelines[0].tracks[0].clips[0];
        clip.retime_process = RetimeProcess::OpticalFlow;
        clip.ai.motion = estimation.map(|estimation| Motion {
            estimation: Some(estimation),
            range: None,
        });
        project
    }

    /// The two pictures that c1 shows halfway between, its pictures 4 and 5.
    fn four_and_five() -> (Read, Read) {
        (
            read("c1", picture(4, (64, 36), YuvMatrix::Bt709), 4),
            read("c1", picture(5, (64, 36), YuvMatrix::Bt709), 5),
        )
    }

    /// How c1 mixes `second` with its first picture: halfway, along the motion.
    fn halfway(second: &Read) -> Blend {
        Blend {
            tick: second.provenance.requested_tick.ticks,
            weight: 0.5,
            flow: true,
        }
    }

    /// What `source` draws of c1 of `project` between pictures 4 and 5, halfway, through
    /// `hooks`, for `wanted`.
    fn drawn_with(hooks: &Hooks, project: &Project, wanted: Wanted) -> Drawn {
        let clip = &project.timelines[0].tracks[0].clips[0];
        let media = &project.media[0];
        let (first, second) = four_and_five();
        let blend = halfway(&second);
        source(
            hooks,
            project,
            clip,
            media,
            &first,
            Some((&second, blend)),
            None,
            wanted,
        )
    }

    /// What `source` draws of c1 of `project` between pictures 4 and 5, halfway, with no hooks.
    fn drawn_between(project: &Project, wanted: Wanted) -> Drawn {
        drawn_with(&Hooks::default(), project, wanted)
    }

    /// The flow pair and the weight of a source between two pictures; none of any other.
    fn mixed_of(source: &Source) -> Option<(Option<Pair>, f32)> {
        match source {
            Source::Between { flow, weight, .. } => Some((flow.clone(), *weight)),
            _ => None,
        }
    }

    /// The picture of a source of one picture; none of any other.
    fn picture_of(source: &Source) -> Option<&Arc<NativePicture>> {
        match source {
            Source::Picture(picture, _) => Some(picture),
            _ => None,
        }
    }

    /// The parts of an engine of the sample in `dir`, their jobs never run, and hooks attached
    /// to them; with the runtime that the parts hand work to, kept as long as they are.
    fn attached(dir: &std::path::Path) -> (Arc<VideoParts>, Hooks, tokio::runtime::Runtime) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let playing = Arc::new(AtomicBool::new(false));
        let parts = VideoParts::for_tests(dir, Arc::new(VideoJobs::new()), &runtime, &playing);
        let hooks = Hooks::default();
        hooks.attach(&parts);
        (parts, hooks, runtime)
    }

    /// A made picture of `width` × `height`, every R', G' and B' `value`.
    fn made(width: u32, height: u32, value: f32) -> Picture {
        Picture::of(&Plane::new(width, height, [value, value, value, 1.0]))
    }

    /// The kinds of the jobs that `parts` were asked, as the engine's own or not.
    fn kinds_asked(parts: &VideoParts) -> Vec<String> {
        parts
            .jobs
            .list()
            .iter()
            .filter_map(|job| job.get("kind").and_then(Value::as_str).map(str::to_owned))
            .collect()
    }

    #[test]
    fn standard_and_enhanced_estimation_draw_the_optical_flow_of_today_as_no_estimation_does() {
        let today = drawn_between(&flowing(None), Wanted::Preview);
        assert!(!today.stand_in);
        let flowed = mixed_of(&today.source).expect("two pictures mixed");
        assert_eq!(
            flowed.0.as_ref().map(|pair| (pair.first, pair.second)),
            Some((4, 5))
        );
        let dir = tempfile::tempdir().unwrap();
        let (_parts, hooks, _runtime) = attached(dir.path());
        for estimation in [
            MotionEstimation::StandardFaster,
            MotionEstimation::StandardBetter,
            MotionEstimation::EnhancedFaster,
            MotionEstimation::EnhancedBetter,
        ] {
            for wanted in [Wanted::Preview, Wanted::Export] {
                // With the hooks off and on alike: no model is asked of it.
                for hooks in [&Hooks::default(), &hooks] {
                    let now = drawn_with(hooks, &flowing(Some(estimation)), wanted);
                    assert!(!now.stand_in, "{estimation:?}");
                    assert_eq!(
                        mixed_of(&now.source),
                        Some(flowed.clone()),
                        "{estimation:?}"
                    );
                    assert_eq!(now.color.coding, today.color.coding, "{estimation:?}");
                }
            }
        }
    }

    #[test]
    fn a_clip_drawn_by_speed_warp_is_its_stand_in_where_the_hooks_are_off() {
        for estimation in [
            MotionEstimation::SpeedWarpFaster,
            MotionEstimation::SpeedWarpBetter,
        ] {
            for wanted in [Wanted::Preview, Wanted::Export] {
                let drawn = drawn_between(&flowing(Some(estimation)), wanted);
                // The in-between of the optical flow, flagged as a stand-in.
                assert!(drawn.stand_in, "{estimation:?}");
                let today = drawn_between(&flowing(None), Wanted::Preview);
                assert_eq!(mixed_of(&drawn.source), mixed_of(&today.source));
            }
        }
        // Not between two pictures that follow one another: drawn as it is, no stand-in.
        let project = flowing(Some(MotionEstimation::SpeedWarpBetter));
        let clip = &project.timelines[0].tracks[0].clips[0];
        let first = read("c1", picture(4, (64, 36), YuvMatrix::Bt709), 4);
        let drawn = source(
            &Hooks::default(),
            &project,
            clip,
            &project.media[0],
            &first,
            None,
            None,
            Wanted::Preview,
        );
        assert!(!drawn.stand_in);
        assert!(matches!(drawn.source, Source::Picture(..)));
    }

    #[test]
    fn a_picture_whose_super_scale_is_not_made_is_its_stand_in() {
        let project = Project::sample();
        let clip = &project.timelines[0].tracks[0].clips[0];
        let mut first = read("c1", picture(4, (64, 36), YuvMatrix::Bt709), 4);
        first.scaled_pending = true;
        let drawn = source(
            &Hooks::default(),
            &project,
            clip,
            &project.media[0],
            &first,
            None,
            None,
            Wanted::Preview,
        );
        assert!(drawn.stand_in);
        assert!(matches!(drawn.source, Source::Picture(..)));
    }

    #[test]
    fn an_in_between_that_the_derived_cache_holds_is_drawn_and_one_across_a_cut_is_the_first_picture(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (parts, hooks, _runtime) = attached(dir.path());
        let project = flowing(Some(MotionEstimation::SpeedWarpBetter));
        let clip = &project.timelines[0].tracks[0].clips[0];
        let media = &project.media[0];
        let device = parts.ai.device_of(speed_warp::MODEL);
        let id = speed_warp::warp_id(&project, clip, media, device);
        let item = speed_warp::warp_item(4, 0.5);
        assert_eq!(item, 4 * 1024 + 512);
        let series =
            Series::open(&parts.stores, &id, speed_warp::CHUNK, speed_warp::ENCODING).unwrap();
        series.put(item, &made(64, 36, 0.25).to_bytes()).unwrap();
        series.flush().unwrap();
        // Held: the made picture, of half floats, opaque, no stand-in, in a preview and an
        // export alike.
        for wanted in [Wanted::Preview, Wanted::Export] {
            let drawn = drawn_with(&hooks, &project, wanted);
            assert!(!drawn.stand_in, "{wanted:?}");
            let shown = picture_of(&drawn.source).expect("one picture");
            assert_eq!(shown.format, PictureFormat::RgbaF16);
            assert_eq!((shown.width, shown.height, shown.frame), (64, 36, 4));
        }
        // An empty item: the two are across a cut, and the first is shown alone, as read.
        series.put(item, &[]).unwrap();
        series.flush().unwrap();
        let drawn = drawn_with(&hooks, &project, Wanted::Preview);
        assert!(!drawn.stand_in);
        let shown = picture_of(&drawn.source).expect("the first picture");
        assert_eq!((shown.format, shown.frame), (PictureFormat::Nv12, 4));
    }

    #[test]
    fn a_missing_in_between_is_its_stand_in_in_a_preview_and_its_job_is_asked_as_the_engines_own() {
        let dir = tempfile::tempdir().unwrap();
        let (parts, hooks, _runtime) = attached(dir.path());
        let project = flowing(Some(MotionEstimation::SpeedWarpFaster));
        let drawn = drawn_with(&hooks, &project, Wanted::Preview);
        assert!(drawn.stand_in);
        let today = drawn_between(&flowing(None), Wanted::Preview);
        assert_eq!(mixed_of(&drawn.source), mixed_of(&today.source));
        assert!(kinds_asked(&parts).contains(&"speed_warp".to_owned()));
        assert!(parts.jobs.list().iter().all(|job| job["own"] == true));
    }

    #[test]
    fn an_export_makes_a_missing_in_between_there_and_then_and_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let (parts, hooks, _runtime) = attached(dir.path());
        let _faked = speed_warp::fakes::set(&parts.ai, speed_warp::fakes::flat(0.25));
        let project = flowing(Some(MotionEstimation::SpeedWarpBetter));
        let drawn = drawn_with(&hooks, &project, Wanted::Export);
        assert!(!drawn.stand_in);
        assert_eq!(failure(), None);
        let shown = picture_of(&drawn.source).expect("the made in-between");
        assert_eq!(shown.format, PictureFormat::RgbaF16);
        // Kept: the series holds it now, and nothing was asked of the jobs.
        let clip = &project.timelines[0].tracks[0].clips[0];
        let device = parts.ai.device_of(speed_warp::MODEL);
        let id = speed_warp::warp_id(&project, clip, &project.media[0], device);
        let series =
            Series::open(&parts.stores, &id, speed_warp::CHUNK, speed_warp::ENCODING).unwrap();
        let kept = series
            .get(speed_warp::warp_item(4, 0.5))
            .unwrap()
            .expect("kept");
        let kept = Picture::from_bytes(&kept).expect("a made picture");
        assert_eq!((kept.width, kept.height), (64, 36));
        assert_eq!(kinds_asked(&parts), [] as [String; 0]);
    }

    #[test]
    fn an_export_whose_model_cannot_run_draws_the_stand_in_and_tells_why() {
        let dir = tempfile::tempdir().unwrap();
        let (parts, hooks, _runtime) = attached(dir.path());
        // A run of RIFE that fails, as one whose file is not installed does.
        let _faked = speed_warp::fakes::set(&parts.ai, speed_warp::fakes::failing());
        let project = flowing(Some(MotionEstimation::SpeedWarpBetter));
        let drawn = drawn_with(&hooks, &project, Wanted::Export);
        assert!(drawn.stand_in);
        assert!(failure().is_some_and(|why| why.contains("c1")));
        assert_eq!(failure(), None);
    }

    /// The sample with c9 after c1 on V1, of m1, and a Smooth Cut `x1` of 4 frames between them,
    /// of `settings`.
    fn smoothed(settings: SmoothCut) -> Project {
        use clavilux_model::{Alignment, CrossfadeLevel, Transition};
        let mut project = Project::sample();
        let track = &mut project.timelines[0].tracks[0];
        track.clips[0].length = 50;
        let mut second = (*track.clips[0]).clone();
        second.id = "c9".into();
        second.start = 50;
        track.clips.push(second.into());
        track.transitions = vec![Transition {
            id: "x1".into(),
            kind: TransitionKind::SmoothCut,
            left: "c1".into(),
            right: "c9".into(),
            length: 4,
            align: Alignment::Center,
            fade_in_level_db: CrossfadeLevel::Zero,
            fade_out_level_db: CrossfadeLevel::Zero,
            smooth: Some(settings),
        }];
        project
    }

    /// What the left layer of the Smooth Cut of [`smoothed`] of `settings` draws through
    /// `hooks`, of `left` and `right`, the two sides' pictures, at its first frame (48), where
    /// the morph is a fifth of the way.
    fn morphed_of(
        hooks: &Hooks,
        settings: SmoothCut,
        (left, right): (Arc<NativePicture>, Arc<NativePicture>),
        wanted: Wanted,
    ) -> Drawn {
        let project = smoothed(settings);
        let layers = resolve::video_at(&project.timelines[0], &project, 48);
        let layer = layers.iter().find(|layer| layer.clip == "c1").expect("c1");
        let morph = layer.morph.clone().expect("a morph");
        let (at_left, at_right) = (left.frame, right.frame);
        let (first, partner) = (read("c1", left, at_left), read("c9", right, at_right));
        let clip = &project.timelines[0].tracks[0].clips[0];
        source(
            hooks,
            &project,
            clip,
            &project.media[0],
            &first,
            None,
            Some((&partner, &morph)),
            wanted,
        )
    }

    /// The source frames that the left and the right layers of the Smooth Cut of [`smoothed`]
    /// show at its first frame.
    fn sides_at_first(settings: SmoothCut) -> (i64, i64) {
        let project = smoothed(settings);
        let cut = speed_warp::cuts_between(&project, "c1", "c9")
            .into_iter()
            .next()
            .expect("the cut");
        let frames = speed_warp::smooth_frames(&project, &cut).expect("its frames");
        (frames[0][0], frames[0][1])
    }

    #[test]
    fn the_sides_of_a_smooth_cut_alike_are_morphed_and_others_are_dissolved() {
        let faster = SmoothCut {
            mode: SmoothMode::Faster,
            speed_warp: false,
        };
        let (left, right) = sides_at_first(faster);
        let size = (64, 36);
        // Alike: the morph of the optical flow, from the left's picture to the right's, live.
        let drawn = morphed_of(
            &Hooks::default(),
            faster,
            (
                picture(left, size, YuvMatrix::Bt709),
                picture(right, size, YuvMatrix::Bt709),
            ),
            Wanted::Preview,
        );
        assert!(!drawn.stand_in);
        let (flow, weight) = mixed_of(&drawn.source).expect("a morph");
        assert!((weight - 0.2).abs() < 1e-6, "{weight}");
        let pair = flow.expect("known by the files of both sides");
        assert_eq!((pair.first, pair.second), (left, right));
        assert!(pair.media.contains('+'), "{}", pair.media);
        // Coded otherwise, or of another size: a dissolve of the layer's own picture.
        let others = [
            (
                picture(left, size, YuvMatrix::Bt709),
                picture(right, size, YuvMatrix::Bt601),
            ),
            (
                picture(left, size, YuvMatrix::Bt709),
                picture(right, (32, 18), YuvMatrix::Bt709),
            ),
        ];
        for sides in others {
            let drawn = morphed_of(&Hooks::default(), faster, sides, Wanted::Preview);
            assert!(!drawn.stand_in);
            let shown = picture_of(&drawn.source).expect("its own picture");
            assert_eq!(shown.frame, left);
        }
        // With Speed Warp and no hooks: the morph of the optical flow, as a stand-in.
        let warped = SmoothCut {
            mode: SmoothMode::Better,
            speed_warp: true,
        };
        let (left, right) = sides_at_first(warped);
        let drawn = morphed_of(
            &Hooks::default(),
            warped,
            (
                picture(left, size, YuvMatrix::Bt709),
                picture(right, size, YuvMatrix::Bt709),
            ),
            Wanted::Preview,
        );
        assert!(drawn.stand_in);
        assert!(mixed_of(&drawn.source).is_some());
    }

    #[test]
    fn a_smooth_cut_with_speed_warp_shows_its_made_morph_and_asks_for_it_where_it_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let (parts, hooks, _runtime) = attached(dir.path());
        let settings = SmoothCut::DEFAULT;
        let (left, right) = sides_at_first(settings);
        let size = (64, 36);
        let sides = || {
            (
                picture(left, size, YuvMatrix::Bt709),
                picture(right, size, YuvMatrix::Bt709),
            )
        };
        // Missing: the morph of the optical flow stands in, and its job is asked.
        let drawn = morphed_of(&hooks, settings, sides(), Wanted::Preview);
        assert!(drawn.stand_in);
        assert!(mixed_of(&drawn.source).is_some());
        assert!(kinds_asked(&parts).contains(&"smooth_cut".to_owned()));
        // Held, at the item of the cut's first frame: the made morph.
        let project = smoothed(settings);
        let cut = speed_warp::cuts_between(&project, "c1", "c9")
            .into_iter()
            .next()
            .unwrap();
        let frames = speed_warp::smooth_frames(&project, &cut).unwrap();
        let device = parts.ai.device_of(speed_warp::MODEL);
        let id = speed_warp::smooth_id(&project, &cut, &frames, device).unwrap();
        let series =
            Series::open(&parts.stores, &id, speed_warp::CHUNK, speed_warp::ENCODING).unwrap();
        series.put(0, &made(64, 36, 0.5).to_bytes()).unwrap();
        series.flush().unwrap();
        let drawn = morphed_of(&hooks, settings, sides(), Wanted::Preview);
        assert!(!drawn.stand_in);
        let shown = picture_of(&drawn.source).expect("the made morph");
        assert_eq!(shown.format, PictureFormat::RgbaF16);
    }

    #[test]
    fn two_sides_of_one_coding_layout_rotation_and_space_are_alike() {
        let project = Project::sample();
        let media = &project.media[0];
        let size = (64, 36);
        let (a, b) = (
            picture(0, size, YuvMatrix::Bt709),
            picture(1, size, YuvMatrix::Bt709),
        );
        assert!(alike(&project, (media, &a, 0), (media, &b, 0)));
        assert!(!alike(&project, (media, &a, 0), (media, &b, 90)));
        let full = Arc::new(NativePicture {
            range: ColorRange::Full,
            ..(*b).clone()
        });
        assert!(!alike(&project, (media, &a, 0), (media, &full, 0)));
        // Media of another input space, as its facts say.
        let mut other = media.clone();
        if let Some(video) = other.facts.video.as_mut() {
            video.color = Some(clavilux_model::ColorFacts {
                primaries: 9,
                transfer: 16,
                matrix: 9,
                ..clavilux_model::ColorFacts::default()
            });
        }
        assert!(!alike(&project, (media, &a, 0), (&other, &b, 0)));
    }

    #[test]
    fn two_sides_are_morphed_only_where_ultra_nr_is_in_force_on_both_or_on_neither() {
        use clavilux_model::grade::ai::{MotionEffects, NrRadius, SpatialMode, SpatialNr};
        use clavilux_model::grade::{Grade, Kind, Link, Node, NodeKind as GradeNode};
        let project = Project::sample();
        let media = &project.media[0];
        let plain: Clip = (*project.timelines[0].tracks[0].clips[0]).clone();
        let mut denoised = plain.clone();
        let mut node = Node::new("n1", Kind::Corrector);
        if let GradeNode::Corrector(settings) = &mut node.kind {
            settings.motion = Some(MotionEffects {
                spatial: Some(SpatialNr {
                    mode: SpatialMode::Ultra,
                    radius: NrRadius::Medium,
                    luma: 50.0,
                    chroma: 50.0,
                    linked: true,
                    blend: 0.0,
                    patch: None,
                }),
            });
        }
        denoised.grade = Grade {
            nodes: vec![node],
            links: vec![Link::rgb("source", "n1"), Link::rgb("n1", "output")],
        };
        assert!(grade::ai::source_nr(&denoised).is_some());
        let size = (64, 36);
        let (a, b) = (
            picture(0, size, YuvMatrix::Bt709),
            picture(1, size, YuvMatrix::Bt709),
        );
        let pairs = [
            ((&plain, &plain), true),
            ((&denoised, &denoised), true),
            ((&plain, &denoised), false),
            ((&denoised, &plain), false),
        ];
        for ((one, two), wanted) in pairs {
            let found = morphable(&project, (one, media, &*a, 0), (two, media, &*b, 0));
            assert_eq!(
                found,
                wanted,
                "{} with {}",
                one.grade.nodes.len(),
                two.grade.nodes.len()
            );
        }
    }

    #[test]
    fn models_make_the_source_of_a_clip_of_speed_warp_and_not_of_one_of_optical_flow() {
        let project = flowing(Some(MotionEstimation::SpeedWarpBetter));
        let timeline = &project.timelines[0];
        let clip = &timeline.tracks[0].clips[0];
        assert!(models_make_source(&project, timeline, clip));
        assert!(!models_grade(clip));
        let plain = flowing(Some(MotionEstimation::EnhancedBetter));
        let timeline = &plain.timelines[0];
        assert!(!models_make_source(
            &plain,
            timeline,
            &timeline.tracks[0].clips[0]
        ));
        // A Smooth Cut with Speed Warp at an end of a clip: of both of its clips.
        let smooth = smoothed(SmoothCut::DEFAULT);
        let timeline = &smooth.timelines[0];
        for clip in &timeline.tracks[0].clips {
            assert!(models_make_source(&smooth, timeline, clip), "{}", clip.id);
        }
        let live = smoothed(SmoothCut {
            mode: SmoothMode::Better,
            speed_warp: false,
        });
        let timeline = &live.timelines[0];
        assert!(!models_make_source(
            &live,
            timeline,
            &timeline.tracks[0].clips[0]
        ));
    }

    #[test]
    fn nothing_is_read_ahead_without_parts_nor_of_a_timeline_that_models_make_nothing_of() {
        // No parts: nothing is asked, and nothing waits.
        let project = flowing(Some(MotionEstimation::SpeedWarpBetter));
        ahead(
            &Hooks::default(),
            &project,
            &project.timelines[0],
            &[1, 2, 3, 4],
        );
        assert!(made_in(&project, &project.timelines[0], 0));
        let plain = flowing(Some(MotionEstimation::StandardBetter));
        assert!(!made_in(&plain, &plain.timelines[0], 0));
        let smooth = smoothed(SmoothCut::DEFAULT);
        assert!(made_in(&smooth, &smooth.timelines[0], 0));
    }

    #[test]
    fn the_frames_ahead_of_a_clip_of_speed_warp_ask_the_derived_cache_for_its_in_betweens() {
        let dir = tempfile::tempdir().unwrap();
        let (parts, hooks, _runtime) = attached(dir.path());
        // c1 at half its speed from the start of m1: every second frame lies halfway.
        let mut project = flowing(Some(MotionEstimation::SpeedWarpBetter));
        project.timelines[0].tracks[0].clips[0].speed = clavilux_model::Speed { num: 1, den: 2 };
        let clip = &project.timelines[0].tracks[0].clips[0];
        let device = parts.ai.device_of(speed_warp::MODEL);
        let id = speed_warp::warp_id(&project, clip, &project.media[0], device);
        let item = speed_warp::warp_item(1, 0.5);
        let series =
            Series::open(&parts.stores, &id, speed_warp::CHUNK, speed_warp::ENCODING).unwrap();
        series.put(item, &made(8, 8, 0.5).to_bytes()).unwrap();
        series.flush().unwrap();
        // Frame 3 lies halfway between pictures 1 and 2.
        ahead(&hooks, &project, &project.timelines[0], &[3]);
        let until = Instant::now() + Duration::from_secs(10);
        while !parts.stores.in_memory_cache(&id, item) {
            assert!(Instant::now() < until, "the in-between read ahead");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

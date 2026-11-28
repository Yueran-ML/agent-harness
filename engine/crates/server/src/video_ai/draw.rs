//! The one seam through which the pictures that models make reach every picture drawn (video
//! spec §10.1, §10.6): the timeline monitor (its frames, its nested timelines and its
//! comparisons), an export, the render cache's renderer and the probe each make a layer of media
//! by [`source`], in the place of `render::picture_source` and `render::layer_color`.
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
//! - **Read ahead.** While a monitor plays, the items of the series that the frames about to be
//!   shown read are read into the derived cache's memory on its own thread ([`ahead`]).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use columbina_compose::flow::Pair;
use columbina_compose::yuv::Layout;
use columbina_compose::{LayerColor, Source, YuvCoding};
use columbina_infer::Cancel;
use columbina_media::NativePicture;
use columbina_model::color_management::{self, MediaInput};
use columbina_model::fusion::Kind as NodeKind;
use columbina_model::project::{Clip, Media, Project, Timeline, TrackKind, TransitionKind};
use columbina_model::resolve::{self, Blend, Content, Morph};
use columbina_model::{color, grade, motion, span, super_scale, InputSpace};
use serde_json::{json, Value};

use super::made::{speed_warp, ultra_nr, Picture};
use super::store::{Series, SeriesId};
use super::{Hooks, VideoParts};
use crate::play::sources::Read;
use crate::render::{self, Second};

/// Whom a picture is drawn for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wanted {
    /// A preview: what is not made is drawn by its stand-in, and asked for.
    #[default]
    Preview,
    /// An export, or a render of the cache that a client asked for: what is not made is made
    /// there and then, and kept.
    Export,
}

/// What a lookup of a result of a model found.
#[derive(Clone, Debug)]
pub enum Found<T> {
    /// It is there.
    Ready(T),
    /// It is not made yet, or the hooks are off: a stand-in is drawn, and the frame is
    /// provisional.
    Pending,
    /// There is none to find: nothing of the model is in force there.
    Off,
}

/// What a layer of media shows.
pub struct Drawn {
    pub source: Source,
    pub color: LayerColor,
    /// Whether a picture of it is a stand-in: the frame is then provisional, never written to
    /// the render cache, and drawn again once the result is there.
    pub stand_in: bool,
}

/// How long the draw paths wait before they ask again, as the engine's own, a job that they
/// asked: a picture missing at every frame drawn asks its job once in so long at most (the
/// queue would answer the one that waits or runs anyway).
const ASK_EVERY: Duration = Duration::from_secs(2);

/// How many of the jobs asked are remembered for [`ASK_EVERY`].
const ASKED_MOST: usize = 64;

/// The jobs that the draw paths asked last as the engine's own, by the address of the parts of
/// their engine and their fields, with when: only what spaces the asks out, never a way to the
/// hooks or the parts.
static ASKED: Mutex<Vec<(usize, String, Instant)>> = Mutex::new(Vec::new());

/// What a layer of media shows, for the monitor and the export alike (§10.1): the picture that
/// was read (`first`, and `second` with how it is mixed where the clip shows two), as
/// `render::picture_source` and `render::layer_color` make it, unless models make its picture:
/// `UltraNR`'s denoised pictures where the clip's source node has it, then Speed Warp's
/// in-between where the clip is drawn by Speed Warp and the frame lies between two pictures that
/// follow one another, or, of a layer of a Smooth Cut, the morph with the other side's picture
/// (`morph`: that picture, read, with the layer's [`Morph`]). In a preview a picture not made
/// yet is drawn by its stand-in and its job asked as the engine's own; in an export it is made
/// there and then, and kept. Where the hooks are off and models make the picture, it is the
/// stand-in, flagged.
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
    if !denoised && !warped && morph.is_none() && !first.scaled_pending {
        return plain(first, second);
    }
    let parts = hooks.parts();
    let mut drawing = Drawing {
        hooks,
        parts: parts.as_ref(),
        project,
        wanted,
        stand_in: first.scaled_pending,
    };
    let picture = drawing.denoised(clip, media, first);
    if let Some((partner, morph)) = morph {
        return drawing.morphed((clip, media), (first, picture), (partner, morph));
    }
    let second = second.map(|(read, blend)| {
        let after = drawing.denoised(clip, media, read);
        (read, blend, after)
    });
    match second {
        Some(second) if warped => drawing.warped((clip, media), (first, picture), second),
        second => drawing.mixed(first, picture, second),
    }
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
                self.stand_in = true;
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

    /// The layer of `made`, a made picture, drawn where `like` was read.
    fn shown(self, made: &Picture, like: &Read) -> Drawn {
        let native = Arc::new(made.native(&like.picture));
        Drawn {
            color: render::layer_color(&native),
            source: Source::Picture(native, like.rotation),
            stand_in: self.stand_in,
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
        let id = speed_warp::warp_id(
            self.project,
            clip,
            media,
            parts.ai.device_of(speed_warp::MODEL),
        );
        let item = speed_warp::warp_item(first.provenance.decoded_frame, blend.weight);
        match found(parts, &id, item) {
            Made::Picture(made) => self.shown(&made, first),
            Made::Empty => self.alone(first, picture),
            Made::Missing if self.wanted == Wanted::Export => {
                let scale = speed_warp::scale_of(self.project, clip, media);
                let made = speed_warp::between(
                    &parts.ai,
                    (&*picture, &*after),
                    blend.weight,
                    scale,
                    true,
                    &Cancel::new(),
                );
                match made {
                    Ok(made) => {
                        keep(parts, &id, item, made.as_ref());
                        match made {
                            Some(made) => self.shown(&made, first),
                            None => self.alone(first, picture),
                        }
                    }
                    Err(error) => {
                        told_once(&clip.id, &error.to_string());
                        self.stand_in = true;
                        self.mixed(first, picture, Some((read, blend, after)))
                    }
                }
            }
            Made::Missing => {
                if let Some(timeline) = timeline_of(self.project, &clip.id) {
                    let asked =
                        json!({"kind": "speed_warp", "timeline": timeline, "clip": clip.id});
                    ask_own(parts, &asked);
                }
                self.stand_in = true;
                self.mixed(first, picture, Some((read, blend, after)))
            }
        }
    }

    /// The layer of a Smooth Cut (§10.3): the morph from the left clip's picture to the right's
    /// at the morph's weight, of `first`, the picture of this layer's clip, and `partner`, the
    /// other side's, each denoised by its own clip; the layer's own picture alone, as a
    /// dissolve shows it, where the two are not laid out, coded or turned alike or are not of
    /// one input space. Without Speed Warp the morph is the compositor's optical flow, live;
    /// with it, the made picture of the series of the transition, or, not made yet, the morph of
    /// the optical flow as its stand-in in a preview, and made now and kept in an export.
    fn morphed(
        mut self,
        (clip, media): (&Clip, &Media),
        (first, picture): (&Read, Arc<NativePicture>),
        (partner, morph): (&Read, &Morph),
    ) -> Drawn {
        let other_clip = clip_named(self.project, &morph.clip);
        let other_media = media_named(self.project, &morph.media);
        let other = match (other_clip, other_media) {
            (Some(of), Some(its)) => self.denoised(of, its, partner),
            _ => Arc::clone(&partner.picture),
        };
        let alike_sides = other_media.is_some_and(|its| {
            alike(
                self.project,
                (media, &*picture, first.rotation),
                (its, &*other, partner.rotation),
            )
        });
        if !alike_sides {
            return self.alone(first, picture);
        }
        let denoised =
            !Arc::ptr_eq(&picture, &first.picture) || !Arc::ptr_eq(&other, &partner.picture);
        let ((left, of_left), (right, of_right)) = if morph.left {
            ((first, Arc::clone(&picture)), (partner, Arc::clone(&other)))
        } else {
            ((partner, Arc::clone(&other)), (first, Arc::clone(&picture)))
        };
        let mut named = format!("{}+{}", render::file_of(left), render::file_of(right));
        if denoised {
            named.push_str(" ultra_nr");
        }
        let flowed = Source::Between {
            first: Arc::clone(&of_left),
            second: Arc::clone(&of_right),
            weight: morph.weight,
            rotation: first.rotation,
            flow: Some(Pair {
                media: named,
                first: left.provenance.decoded_frame,
                second: right.provenance.decoded_frame,
            }),
        };
        let color = render::layer_color(&picture);
        let (left_clip, right_clip) = if morph.left {
            (clip.id.as_str(), morph.clip.as_str())
        } else {
            (morph.clip.as_str(), clip.id.as_str())
        };
        let made = self
            .parts
            .filter(|_| morph.settings.speed_warp)
            .map(|parts| {
                let cut = speed_warp::cut_between(self.project, left_clip, right_clip);
                let device = parts.ai.device_of(speed_warp::MODEL);
                // The series of the transition, its frame, and the scale that it is made
                // at: of the left clip's media, as the series says it.
                let id = cut.as_ref().and_then(|cut| {
                    let item = speed_warp::smooth_item(morph.weight, cut.transition.length);
                    let scale = media_named(self.project, cut.left.media()?)
                        .map(|left| speed_warp::scale_of(self.project, cut.left, left))?;
                    speed_warp::smooth_id(self.project, cut, device).map(|id| (id, item, scale))
                });
                let asked = cut.as_ref().map(|cut| {
                    json!({
                        "kind": "smooth_cut",
                        "timeline": cut.timeline.id,
                        "transition": cut.transition.id,
                    })
                });
                (parts, id, asked)
            });
        let flowing = |stand_in: bool| Drawn {
            source: flowed,
            color,
            stand_in,
        };
        if !morph.settings.speed_warp {
            return flowing(self.stand_in);
        }
        // With Speed Warp: the made picture of the series of the transition, by its frame.
        let Some((parts, Some((id, item, scale)), asked)) = made else {
            return flowing(true);
        };
        match found(parts, &id, item) {
            Made::Picture(made) => self.shown(&made, first),
            Made::Missing if self.wanted == Wanted::Export => {
                let pictures = (&*of_left, &*of_right);
                let cancel = Cancel::new();
                match speed_warp::between(&parts.ai, pictures, morph.weight, scale, false, &cancel)
                {
                    Ok(Some(made)) => {
                        keep(parts, &id, item, Some(&made));
                        self.shown(&made, first)
                    }
                    Ok(None) => flowing(self.stand_in),
                    Err(error) => {
                        told_once(&clip.id, &error.to_string());
                        flowing(true)
                    }
                }
            }
            Made::Missing => {
                if let Some(asked) = &asked {
                    ask_own(parts, asked);
                }
                flowing(true)
            }
            // An empty item: none was made of it, and the morph of the optical flow is shown.
            Made::Empty => flowing(self.stand_in),
        }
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
    project.timelines.iter().find_map(|timeline| {
        timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video)
            .flat_map(|track| &track.clips)
            .find(|each| each.id == clip)
            .map(|each| &**each)
    })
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

/// Whether the two sides of a Smooth Cut may be morphed (§10.3): their pictures, of `media` and
/// `other` turned by `rotation` and `turned`, laid out alike (size, sampling, depth, alpha),
/// coded alike (matrix and range), turned alike, and their media of one input space; the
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

/// Whether a node of a composition is one of a model (§3.11).
fn of_a_model(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::MagicMask | NodeKind::DepthMap | NodeKind::Relight | NodeKind::ObjectRemoval
    )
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
    let smooth = timeline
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
        });
    let scaled = || {
        clip.media()
            .and_then(|media| media_named(project, media))
            .is_some_and(|media| super_scale::in_force(project, media).is_some())
    };
    let composed = clip.fusion.as_ref().is_some_and(|composition| {
        composition
            .nodes
            .iter()
            .any(|node| of_a_model(node.kind.kind()))
    });
    motion::speed_warp(project, clip)
        || grade::ai::source_nr(clip).is_some()
        || smooth
        || composed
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

/// While a monitor plays: the items of the series that the layers of `frames` (the frames about
/// to be shown, the nearest first) will read, handed to the derived cache to read into its
/// memory on its own thread (`Stores::prefetch`), so that the draw finds them there: Speed
/// Warp's in-betweens, the morphs of Smooth Cuts with Speed Warp, and `UltraNR`'s denoised
/// pictures. It never waits, and does nothing where the hooks are off.
pub fn ahead(hooks: &Hooks, project: &Project, timeline: &Timeline, frames: &[i64]) {
    let Some(parts) = hooks.parts() else {
        return;
    };
    let device = parts.ai.device_of(speed_warp::MODEL);
    let indexed = resolve::Indexed::of(timeline);
    let mut wanted: Vec<(SeriesId, Vec<i64>)> = Vec::new();
    let mut want = |id: SeriesId, item: i64| match wanted.iter_mut().find(|(of, _)| *of == id) {
        Some((_, items)) if !items.contains(&item) => items.push(item),
        Some(_) => {}
        None => wanted.push((id, vec![item])),
    };
    for &frame in frames {
        for layer in indexed.video_at(project, frame) {
            let (Content::Media { media, tick }, Some(clip)) =
                (&layer.content, indexed.clip(&layer.clip))
            else {
                continue;
            };
            let Some(media) = media_named(project, media) else {
                continue;
            };
            let Some(video) = media.facts.video.as_ref() else {
                continue;
            };
            let frame_of = |tick: i64| span::media_frame(tick, video.rate, media.facts.duration);
            let first = frame_of(*tick);
            let second = layer.blend.map(|blend| (frame_of(blend.tick), blend));
            if let Some((next, blend)) = second {
                if blend.flow && next == first + 1 && motion::speed_warp(project, clip) {
                    let id = speed_warp::warp_id(project, clip, media, device);
                    want(id, speed_warp::warp_item(first, blend.weight));
                }
            }
            if let Some(morph) = layer
                .morph
                .as_ref()
                .filter(|morph| morph.settings.speed_warp)
            {
                let (left, right) = if morph.left {
                    (clip.id.as_str(), morph.clip.as_str())
                } else {
                    (morph.clip.as_str(), clip.id.as_str())
                };
                if let Some(cut) = speed_warp::cut_between(project, left, right) {
                    let item = speed_warp::smooth_item(morph.weight, cut.transition.length);
                    if let Some(id) = speed_warp::smooth_id(project, &cut, device) {
                        want(id, item);
                    }
                }
            }
            if grade::ai::source_nr(clip).is_some() {
                let asked = json!({"kind": "ultra_nr", "timeline": timeline.id, "clip": clip.id});
                let ids = ultra_nr::series_ids(&parts, project, &asked).unwrap_or_default();
                for (_, id) in ids {
                    want(id.clone(), first);
                    if let Some((next, _)) = second {
                        want(id, next);
                    }
                }
            }
        }
    }
    for (id, items) in wanted {
        parts
            .stores
            .prefetch(&id, speed_warp::CHUNK, speed_warp::ENCODING, items);
    }
}

#[cfg(test)]
mod tests {
    //! The seam drawn of synthetic pictures, with no card and no model: what it draws as it
    //! always did, the stand-ins where the hooks are off, the sides of a Smooth Cut that are
    //! morphed or dissolved, and what models make of a clip.

    use columbina_media::{PictureFormat, YuvMatrix};
    use columbina_model::motion::{Motion, MotionEstimation, SmoothCut, SmoothMode};
    use columbina_model::retime::RetimeProcess;
    use columbina_model::{ColorRange, Time};

    use super::*;
    use crate::play::sources::Provenance;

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

    /// What `source` draws of c1 of `project` between pictures 4 and 5, halfway, with no hooks.
    fn drawn_between(project: &Project, wanted: Wanted) -> Drawn {
        let clip = &project.timelines[0].tracks[0].clips[0];
        let media = &project.media[0];
        let (first, second) = (
            read("c1", picture(4, (64, 36), YuvMatrix::Bt709), 4),
            read("c1", picture(5, (64, 36), YuvMatrix::Bt709), 5),
        );
        let blend = Blend {
            tick: second.provenance.requested_tick.ticks,
            weight: 0.5,
            flow: true,
        };
        source(
            &Hooks::default(),
            project,
            clip,
            media,
            &first,
            Some((&second, blend)),
            None,
            wanted,
        )
    }

    /// The flow pair and the weight of a source between two pictures; none of any other.
    fn mixed_of(source: &Source) -> Option<(Option<Pair>, f32)> {
        match source {
            Source::Between { flow, weight, .. } => Some((flow.clone(), *weight)),
            _ => None,
        }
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
        for estimation in [
            MotionEstimation::StandardFaster,
            MotionEstimation::StandardBetter,
            MotionEstimation::EnhancedFaster,
            MotionEstimation::EnhancedBetter,
        ] {
            for wanted in [Wanted::Preview, Wanted::Export] {
                let now = drawn_between(&flowing(Some(estimation)), wanted);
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

    #[test]
    fn a_clip_drawn_by_speed_warp_is_its_stand_in_where_the_hooks_are_off() {
        for estimation in [
            MotionEstimation::SpeedWarpFaster,
            MotionEstimation::SpeedWarpBetter,
        ] {
            let drawn = drawn_between(&flowing(Some(estimation)), Wanted::Preview);
            // The in-between of the optical flow, flagged as a stand-in.
            assert!(drawn.stand_in, "{estimation:?}");
            let today = drawn_between(&flowing(None), Wanted::Preview);
            assert_eq!(mixed_of(&drawn.source), mixed_of(&today.source));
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

    /// What the left layer of a Smooth Cut from c1 to c9, of `settings`, draws of `left` and
    /// `right`, the two sides' pictures, with no hooks.
    fn morphed_of(
        settings: SmoothCut,
        (left, right): (Arc<NativePicture>, Arc<NativePicture>),
    ) -> Drawn {
        let project = Project::sample();
        let clip = &project.timelines[0].tracks[0].clips[0];
        let (first, partner) = (read("c1", left, 49), read("c9", right, 0));
        let morph = Morph {
            clip: "c9".into(),
            media: "m1".into(),
            tick: 0,
            weight: 0.25,
            left: true,
            settings,
        };
        source(
            &Hooks::default(),
            &project,
            clip,
            &project.media[0],
            &first,
            None,
            Some((&partner, &morph)),
            Wanted::Preview,
        )
    }

    #[test]
    fn the_sides_of_a_smooth_cut_alike_are_morphed_and_others_are_dissolved() {
        let faster = SmoothCut {
            mode: SmoothMode::Faster,
            speed_warp: false,
        };
        let size = (64, 36);
        // Alike: the morph of the optical flow, from the left's picture to the right's, live.
        let drawn = morphed_of(
            faster,
            (
                picture(49, size, YuvMatrix::Bt709),
                picture(0, size, YuvMatrix::Bt709),
            ),
        );
        assert!(!drawn.stand_in);
        let (flow, weight) = mixed_of(&drawn.source).expect("a morph");
        assert!((weight - 0.25).abs() < 1e-6);
        let pair = flow.expect("known by the files of both sides");
        assert_eq!((pair.first, pair.second), (49, 0));
        assert!(pair.media.contains('+'), "{}", pair.media);
        // Coded otherwise, of another size, or turned otherwise: a dissolve of the layer's own.
        let others = [
            (
                picture(49, size, YuvMatrix::Bt709),
                picture(0, size, YuvMatrix::Bt601),
            ),
            (
                picture(49, size, YuvMatrix::Bt709),
                picture(0, (32, 18), YuvMatrix::Bt709),
            ),
        ];
        for sides in others {
            let drawn = morphed_of(faster, sides);
            assert!(!drawn.stand_in);
            assert!(matches!(drawn.source, Source::Picture(..)));
        }
        // With Speed Warp and no hooks: the morph of the optical flow, as a stand-in.
        let warped = SmoothCut {
            mode: SmoothMode::Better,
            speed_warp: true,
        };
        let drawn = morphed_of(
            warped,
            (
                picture(49, size, YuvMatrix::Bt709),
                picture(0, size, YuvMatrix::Bt709),
            ),
        );
        assert!(drawn.stand_in);
        assert!(mixed_of(&drawn.source).is_some());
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
            video.color = Some(columbina_model::ColorFacts {
                primaries: 9,
                transfer: 16,
                matrix: 9,
                ..columbina_model::ColorFacts::default()
            });
        }
        assert!(!alike(&project, (media, &a, 0), (&other, &b, 0)));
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
    }

    #[test]
    fn a_draw_that_asks_nothing_of_a_project_without_parts_reads_nothing_ahead() {
        // No parts: nothing is asked, and nothing waits.
        let project = flowing(Some(MotionEstimation::SpeedWarpBetter));
        ahead(
            &Hooks::default(),
            &project,
            &project.timelines[0],
            &[1, 2, 3, 4],
        );
    }
}

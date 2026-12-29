//! The grades of a timeline on the card, for its monitor and its export alike: each clip's grade
//! between the pre-clip and post-clip grades of its group, on its layer, and the timeline's grade
//! over the canvas (p. 3330 of the Reference Manual of `DaVinci Resolve` 20).
//!
//! # When a grade is made again
//!
//! A grade is made ready once ([`Prepared`]): its graph made into code, its LUTs read and put on
//! the card. A frame then takes only the parameters of each grade at that frame, keyframes and
//! all, and the compositor writes them into its buffer; the code is the same from frame to frame,
//! so nothing is compiled while a clip plays or a keyframe moves a setting. A grade is made again
//! only when the project given is another ([`Grading::update`], which is cheap when it is the
//! same project on the same card) and that grade is not equal to the one it was made of, when one
//! of its LUTs could not be read (it is looked for again at each change of the project, so that a
//! LUT put in its place is found), or when the card is another (a card that was lost and made
//! again): LUTs are textures of a card.
//!
//! # The frame of a key
//!
//! The keys of a clip's grade, and of the grades of its group as they apply to that clip, are on
//! the frames of its source, as `DaVinci` ties them (pp. 3383, 3393; the model's `keyframes`): a
//! clip of media is graded at the frame of its media whose picture its layer shows, found by the
//! model's `KeyClock` from the same place in the media that the picture is read at (the model's
//! `span::source_tick` and `span::media_frame`, which the readers of pictures use), so the
//! picture and its grade are of one frame, whatever the clip's trim, slip, speed or direction,
//! and in a transition, where a clip is seen beyond its ends. A title, a colour or a still is
//! graded at the frame of the clip from its first, 0. The keys of the timeline's grade count the
//! frames of the timeline.
//!
//! # What is graded
//!
//! Every clip of a track of picture that has a grade or a group: of media, and titles and
//! colours too, as the model lets any clip carry one. `DaVinci` grades a Text+ title "like any
//! other clip" (p. 1047) and others once made into a compound clip; the compositor grades a
//! title or a colour unpremultiplied, as it does its picture. The colour that a dip of a
//! transition goes through is no clip and is not graded by a clip's grade. The timeline's grade
//! is over everything laid on the canvas, and under the subtitles, which come after it (p.
//! 3330); an export burns no subtitles in.
//!
//! # Colour management
//!
//! The grades are done in the timeline space of the project's colour management, whose
//! primaries give their luma, with the project's S-curve of contrast and interpolation of LUTs;
//! each layer is given its input transform and the scene its output transform
//! ([`crate::managed`]). A change of those settings makes every grade ready again.
//!
//! An export makes the colour management of its project before its first frame, and waits for
//! it. A monitor ([`Grading::monitor`]) makes the first of a timeline that it loads so too; a
//! later change (of the settings, of the input space or levels of media) is made on a thread of
//! its own, which then draws the frame that the monitor last showed, by the new transforms and
//! grades, small, with a compositor of its own: the shaders that the monitor will need are so
//! compiled there, off its thread (Direct3D 12 keeps what it compiled for the device, by the
//! text of the shader). Until that is done the monitor goes on with the colour it had, so that
//! playing never waits on a compiler (an output transform of ACES 2.0 takes it up to a second);
//! then it takes the new colour and is told to draw again.
//!
//! # LUTs
//!
//! A LUT that a corrector names is looked for in the folder of the project, then in the library
//! of LUTs ([`library`]). One that cannot be read leaves its node as though it named none, and is
//! told ([`Grading::missing`]): in the state of the timeline monitor and in the progress of an
//! export (`missing_luts`), as `DaVinci` shows "Missing LUT" (p. 3413).
//!
//! The LUTs of the project's Lookup Tables (Input, Output and Color Viewer, pp. 151–152) are of
//! its colour management ([`crate::managed`]), made with it, and told with those of the nodes
//! where they cannot be read; such a colour management is made again at the next change of the
//! project, so that a LUT put in its place is found. The Color Viewer LUT is done by the
//! monitor over the frame it shows, into a picture of its own for its view
//! ([`Grading::viewed`]): the frame itself, which the scopes measure, is without it, and an
//! export never has it.
//!
//! # Planes
//!
//! A node of a clip's grade may have a Magic Mask and an effect, whose codes read bitmaps of the
//! clip's source at the frame that its layer shows (video spec §11). Those are asked of the
//! planes of video AI ([`crate::video_ai::planes`]) through the hooks that the Grading is given
//! ([`Grading::set_video`]), as a preview or an export wants them, by [`Grading::grade_layers`],
//! which tells whether one of them was not made yet (the frame is then provisional); it keeps
//! the media, the source frame and the stabilizer's matrix that each such clip was last drawn
//! with, so that Highlight ([`Grading::layer_showing`]) shows its Magic Mask too. [`Grading::grade`]
//! asks none: there a Magic Mask keys nothing and an effect does nothing.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use clavilux_compose::grade::effects::{Codes, PlaneKind};
use clavilux_compose::grade::{CardLuts, GradeOptions, Look, LutCache, Prepared, Roots};
use clavilux_compose::ocio::CardOps;
use clavilux_compose::plane::Plane;
use clavilux_compose::{
    ColorOp, Compositor, Gpu, Inner, Interpolation, LayerColor, Scene, Source, Stage, Target,
};
use clavilux_model::color_management::LutInterpolation;
use clavilux_model::grade::{Grade, NodeKind};
use clavilux_model::keyframes::KeyClock;
use clavilux_model::project::{Source as ClipSource, TrackKind};
use clavilux_model::stabilize::Matrix;
use clavilux_model::{Clip, Media, Project, Shared, Timeline};
use serde::Serialize;
use serde_json::json;

use crate::managed::{Colour, Key, Output};
use crate::video_ai::draw::{Found, Wanted};
use crate::video_ai::planes::PlaneAsk;
use crate::video_ai::Hooks;

/// How many bytes of tables of LUTs are kept read, for all the monitors and exports of an
/// engine.
const LUT_BUDGET: usize = 256 << 20;

/// The environment variable naming the folders of the library of LUTs, as a list of paths
/// (separated by `;` on Windows, `:` elsewhere).
pub const LUTS_VARIABLE: &str = "CLAVILUX_LUTS";

/// Where the LUTs of a project are read from: the folder of the project and the library, through
/// one cache for the whole engine.
#[derive(Clone)]
pub struct LutPlaces {
    pub cache: Arc<LutCache>,
    pub roots: Roots,
}

impl LutPlaces {
    /// The LUTs of the project in `dir`, and of the library ([`library`]).
    pub fn new(dir: &Path) -> LutPlaces {
        LutPlaces::with_library(dir, library())
    }

    /// The LUTs of the project in `dir`, and of the folders of `library`.
    pub fn with_library(dir: &Path, library: Vec<PathBuf>) -> LutPlaces {
        LutPlaces {
            cache: Arc::new(LutCache::new(LUT_BUDGET)),
            roots: Roots {
                project: Some(dir.to_owned()),
                library,
            },
        }
    }
}

/// The folders of the library of LUTs, the app's: those that [`LUTS_VARIABLE`] names, absolute
/// paths only; where it is not set, `luts` in `CLAVILUX_HOME`, the folder of the app's own
/// files that the desktop gives its programs, or else in `.clavilux` in the user's home (or the
/// `.columbina` of an older version, see [`crate::gallery::clavilux_home`]).
pub fn library() -> Vec<PathBuf> {
    let named = std::env::var_os(LUTS_VARIABLE).filter(|value| !value.is_empty());
    let home = crate::gallery::clavilux_home();
    library_of(named.as_deref(), home.as_deref())
}

/// The folders of the library, given what [`LUTS_VARIABLE`] says and the folder of the app.
fn library_of(named: Option<&std::ffi::OsStr>, home: Option<&Path>) -> Vec<PathBuf> {
    match named {
        Some(named) => std::env::split_paths(named)
            .filter(|path| path.is_absolute())
            .collect(),
        None => home.map(|home| home.join("luts")).into_iter().collect(),
    }
}

/// A LUT that a grade of the timeline names and that cannot be read: its name, as the node
/// gives it, and why.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct MissingLut {
    pub name: String,
    pub message: String,
}

/// `scene` without its grades, as Bypass Color shows it (`viewer.bypass`; p. 2987): each layer's
/// grades and the timeline's left out, the input and output transforms of colour management
/// and the project's LUTs kept.
pub fn bypass(scene: &mut clavilux_compose::Scene) {
    for layer in &mut scene.layers {
        layer.color.grade = Stage::default();
        // And the grades of the clips of another timeline that a picture is made of.
        if let Source::Scene(inner) = layer.source.own_mut() {
            bypass(&mut inner.scene);
        }
    }
    scene.grade = Stage::default();
}

/// Which of the grades of a clip's layer: its group's pre-clip grade, its own, or its group's
/// post-clip grade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Pre,
    Own,
    Post,
}

/// A layer of a frame as [`Grading::grade_layers`] grades it (video spec §11.5).
#[allow(
    dead_code,
    reason = "made by every path that draws a clip, which V2-09 has grade its layers so"
)]
#[derive(Clone, Copy, Debug)]
pub struct GradedLayer<'a> {
    /// The clip whose layer it is.
    pub clip: &'a str,
    /// The media and the source frame that the layer shows (of the picture nearer to it, where its
    /// frame lies between two), none for a title or a colour.
    pub media: Option<(&'a Media, i64)>,
    /// The layer's stabilize matrix (`resolve::Layer.stabilize`), where its stabilizer moves the
    /// picture.
    pub stabilize: Option<Matrix>,
}

/// The grades that apply to a clip.
#[derive(Clone)]
struct ClipGrades {
    /// How the frame of its keys is found from a frame of the timeline.
    clock: KeyClock,
    pre: Option<Arc<Prepared>>,
    own: Option<Arc<Prepared>>,
    post: Option<Arc<Prepared>>,
    /// Where its own grade reads planes: the clip, as the project holds it, and the id of the
    /// timeline that it is on, which they are asked with.
    planes: Option<(Arc<Clip>, String)>,
}

/// What a clip whose grade reads planes was last drawn with ([`Grading::grade_layers`]): the
/// media and the source frame that its layer showed, and its stabilizer's matrix.
#[derive(Clone, Debug)]
struct Shown {
    media: String,
    frame: i64,
    stabilize: Option<Matrix>,
}

/// What the planes of a layer are asked with: of its clip, its media and its frame.
struct Asking<'a> {
    project: &'a Project,
    timeline: &'a str,
    clip: &'a Clip,
    media: &'a Media,
    frame: i64,
    stabilize: Option<Matrix>,
}

/// The pre-clip and post-clip grades of a group, ready.
type GroupGrades = (Option<Arc<Prepared>>, Option<Arc<Prepared>>);

/// What a monitor's colour management is made on a thread of its own by.
struct Background {
    /// Tells the monitor to draw again: its colour is ready.
    wake: Arc<dyn Fn() + Send + Sync>,
    /// What the colour is to be made of, where it is not being made yet.
    wanted: Option<Key>,
    /// What is being made, and what came of it.
    job: Option<(Key, Arc<Mutex<Option<Made>>>)>,
    /// What could not be made, not to be tried again until the project changes it.
    failed: Option<Key>,
}

/// What a thread made of colour management: the colour, or why not.
type Made = Result<Arc<Colour>, String>;

/// The size that the frame is drawn at to compile its shaders: small, as only its shaders count.
const WARM: (u32, u32) = (64, 36);

/// The grades of one timeline of a project, ready on one card.
pub struct Grading {
    lut_generation: u64,
    places: LutPlaces,
    options: GradeOptions,
    /// The interpolation of the LUTs of the grades.
    interpolation: LutInterpolation,
    /// The card, its LUTs, and its operations of colour management.
    card: Option<(Arc<Gpu>, CardLuts, Arc<CardOps>)>,
    /// The colour management in force.
    colour: Arc<Colour>,
    /// A monitor's: the colour management made on a thread of its own; none for an export.
    background: Option<Background>,
    /// The media of each clip of media of the timeline, by the clip.
    media: HashMap<String, String>,
    /// The project and the timeline that the grades are of.
    of: Option<(Arc<Project>, usize)>,
    clips: HashMap<String, ClipGrades>,
    /// The pre-clip and post-clip grades of each group that a clip of the timeline is in.
    groups: HashMap<String, GroupGrades>,
    timeline: Option<Arc<Prepared>>,
    missing: Vec<MissingLut>,
    /// The pictures that the Color Viewer LUT is done into for the view.
    viewed: Vec<Arc<Target>>,
    /// The pictures that the words of the view are written over (`crate::notice`).
    noticed: Vec<Arc<Target>>,
    /// The plate of those words last drawn (`crate::notice::Plates`).
    plates: crate::notice::Plates,
    /// How many grades were made ready, for the tests.
    made: u64,
    /// Why the colour management that the project asks for could not be made, while it cannot.
    colour_error: Option<String>,
    /// The project that a Live Preview draws (`crate::viewer_preview`).
    previewed: crate::viewer_preview::Previewed,
    /// The hooks that the planes of grades are asked through, and whether it grades for a
    /// preview or an export ([`Grading::set_video`]): off, for a preview, until it is given them.
    video: (Hooks, Wanted),
    /// Of each clip whose grade reads planes, what [`Grading::grade_layers`] last drew it with,
    /// by the clip: behind a lock of its own, as it takes `&self` (the comparison grades with the
    /// monitor's `&Grading`).
    shown: Mutex<HashMap<String, Shown>>,
    /// What makes the codes of the Magic Masks and the effects of nodes: those of their kinds,
    /// or the tests' own.
    codes: Codes,
}

impl Grading {
    /// Where the LUTs of the grades are read from.
    pub(crate) fn places(&self) -> &LutPlaces {
        &self.places
    }

    /// The grades of an export: its colour management made before its first frame.
    pub fn new(places: LutPlaces) -> Grading {
        Grading {
            lut_generation: places.cache.generation(),
            places,
            options: GradeOptions::default(),
            interpolation: LutInterpolation::default(),
            card: None,
            colour: Arc::new(Colour::unmanaged()),
            background: None,
            media: HashMap::new(),
            of: None,
            clips: HashMap::new(),
            groups: HashMap::new(),
            timeline: None,
            missing: Vec::new(),
            viewed: Vec::new(),
            noticed: Vec::new(),
            plates: crate::notice::Plates::default(),
            made: 0,
            colour_error: None,
            previewed: crate::viewer_preview::Previewed::default(),
            video: (Hooks::default(), Wanted::Preview),
            shown: Mutex::new(HashMap::new()),
            codes: Codes::default(),
        }
    }

    /// The hooks that the planes of its grades are asked through, and whether it grades for a
    /// preview (a plane not made yet is a stand-in, and the job that makes it is asked) or an
    /// export (it is made there and then).
    #[allow(
        dead_code,
        reason = "called by every path that draws a clip, which V2-09 gives its hooks"
    )]
    pub fn set_video(&mut self, hooks: Hooks, wanted: Wanted) {
        self.video = (hooks, wanted);
    }

    /// The grades of a monitor, whose colour management, once it has some, is made again on a
    /// thread of its own; `wake` tells it to draw again when that is ready.
    pub fn monitor(places: LutPlaces, wake: Arc<dyn Fn() + Send + Sync>) -> Grading {
        let mut grading = Grading::new(places);
        grading.background = Some(Background {
            wake,
            wanted: None,
            job: None,
            failed: None,
        });
        grading
    }

    /// Make ready the grades of timeline `index` of `project` on `gpu`, and its colour
    /// management: nothing to do where they are of that project and card already. Gives whether
    /// anything was made again.
    #[allow(
        clippy::too_many_lines,
        reason = "the card, the colour, then each grade, in the order they depend on each other"
    )]
    pub fn update(&mut self, gpu: &Arc<Gpu>, project: &Arc<Project>, index: usize) -> bool {
        let generation = self.places.cache.generation();
        if generation != self.lut_generation {
            self.lut_generation = generation;
            self.card = None;
        }
        let same_card = self
            .card
            .as_ref()
            .is_some_and(|(card, _, _)| Arc::ptr_eq(card, gpu));
        let changed = !self
            .of
            .as_ref()
            .is_some_and(|(of, _)| Arc::ptr_eq(of, project));
        let ready = self.ready_colour(project);
        if same_card
            && !ready
            && self
                .of
                .as_ref()
                .is_some_and(|(of, at)| Arc::ptr_eq(of, project) && *at == index)
        {
            return false;
        }
        if !same_card {
            self.card = Some((
                Arc::clone(gpu),
                CardLuts::new(
                    Arc::clone(gpu),
                    Arc::clone(&self.places.cache),
                    self.places.roots.clone(),
                ),
                Arc::new(CardOps::new(Arc::clone(gpu))),
            ));
            self.clips.clear();
            self.groups.clear();
            self.timeline = None;
        }
        self.update_colour(project, same_card, changed);
        // The options of the grades, by the colour in force: another luma, S-curve or
        // interpolation makes every grade again.
        let settings = self.colour.key().settings();
        let options = GradeOptions {
            luma: self.colour.luma(),
            s_curve_contrast: settings.s_curve_contrast,
        };
        let interpolation = settings.lut_interpolation;
        let fresh = options != self.options || interpolation != self.interpolation;
        if fresh {
            self.options = options;
            self.interpolation = interpolation;
            if let Some((_, luts, _)) = &mut self.card {
                luts.set_interpolation(match interpolation {
                    LutInterpolation::Trilinear => Interpolation::Trilinear,
                    LutInterpolation::Tetrahedral => Interpolation::Tetrahedral,
                });
            }
        }
        let made = self.made;
        let timeline = &project.timelines[index];
        // The clips of the timeline, and those of the tracks of other timelines that its clips
        // are cut from, as deep as they are drawn: the layers of those are graded by their
        // own clips, inside the pictures that they make (`Source::Scene`).
        let shown = shown_clips(project, timeline);
        self.media = shown
            .iter()
            .filter_map(|(clip, _)| match &clip.source {
                ClipSource::Media { media, .. } => Some((clip.id.clone(), media.clone())),
                // Drawn by the engine: coloured as graphics, with no media to read as.
                // Each kind of source is named here, so that one that is added is given
                // the media of its picture, and is not coloured as one that has none.
                //
                // A clip of a track of another timeline shows a picture made of the layers
                // of that track, each coloured by the media of its own clip, in this table
                // too; the picture itself is in the working space already.
                ClipSource::Title { .. } | ClipSource::Color { .. } | ClipSource::Nested { .. } => {
                    None
                }
            })
            .collect();
        let mut missing = BTreeMap::new();
        let mut old_groups = std::mem::take(&mut self.groups);
        let mut old_clips = std::mem::take(&mut self.clips);
        let mut old_timeline = self.timeline.take();
        if fresh {
            old_groups.clear();
            old_clips.clear();
            old_timeline = None;
        }
        self.timeline = self.ready(&timeline.grade, old_timeline.as_ref(), &mut missing);
        for &(clip, of) in &shown {
            let group = clip
                .group
                .as_ref()
                .and_then(|id| project.groups.iter().find(|group| group.id == *id));
            let (pre, post) = match group {
                Some(group) => {
                    if let Some(made) = self.groups.get(&group.id) {
                        made.clone()
                    } else {
                        let old = old_groups.get(&group.id);
                        let made = (
                            self.ready(
                                &group.pre,
                                old.and_then(|old| old.0.as_ref()),
                                &mut missing,
                            ),
                            self.ready(
                                &group.post,
                                old.and_then(|old| old.1.as_ref()),
                                &mut missing,
                            ),
                        );
                        self.groups.insert(group.id.clone(), made.clone());
                        made
                    }
                }
                None => (None, None),
            };
            let own = self.ready(
                &clip.grade,
                old_clips.get(&clip.id).and_then(|old| old.own.as_ref()),
                &mut missing,
            );
            if pre.is_some() || own.is_some() || post.is_some() {
                // Where its own grade reads planes, they are asked of the clip as the project
                // holds it, on the timeline that it is on.
                let planes = own
                    .as_ref()
                    .filter(|own| own.reads_planes())
                    .map(|_| (Arc::clone(Shared::arc(clip)), of.id.clone()));
                self.clips.insert(
                    clip.id.clone(),
                    ClipGrades {
                        // Of the timeline that the clip is on: a clip of another timeline
                        // is graded at the frame of that timeline that its picture shows.
                        clock: KeyClock::of(clip, project, of.rate),
                        pre,
                        own,
                        post,
                        planes,
                    },
                );
            }
        }
        for lut in self.colour.missing() {
            missing
                .entry(lut.name.clone())
                .or_insert_with(|| lut.message.clone());
        }
        self.missing = missing
            .into_iter()
            .map(|(name, message)| MissingLut { name, message })
            .collect();
        self.of = Some((Arc::clone(project), index));
        self.made != made
    }

    /// `grade` made ready: `old` where it was made of the same grade and all its LUTs were read;
    /// none where it changes nothing. The LUTs that it names and that cannot be read are put in
    /// `missing`.
    fn ready(
        &mut self,
        grade: &Grade,
        old: Option<&Arc<Prepared>>,
        missing: &mut BTreeMap<String, String>,
    ) -> Option<Arc<Prepared>> {
        let names = lut_names(grade);
        if grade.nodes.is_empty() {
            return None;
        }
        let (_, luts, _) = self
            .card
            .as_ref()
            .expect("a card is had before grades are made");
        let unread = |missing: &mut BTreeMap<String, String>| {
            let mut any = false;
            for name in &names {
                if let Some(error) = luts.error(name) {
                    missing.insert(name.clone(), error);
                    any = true;
                }
            }
            any
        };
        if let Some(old) = old.filter(|old| old.grade() == grade) {
            if names.is_empty() || !unread(&mut BTreeMap::new()) {
                return (!old.is_identity()).then(|| Arc::clone(old));
            }
        }
        luts.prepare(grade);
        unread(missing);
        let prepared = Prepared::with_codes(grade, &self.options, luts, self.codes);
        self.made += 1;
        (!prepared.is_identity()).then(|| Arc::new(prepared))
    }

    /// The grades of the layers of `scene` and of its timeline at `frame` of the timeline, each
    /// layer that of the clip named at its place in `clips` (one that is no clip, as the colour
    /// of a dip, has none).
    pub fn grade<S: AsRef<str>>(&self, scene: &mut Scene, clips: &[S], frame: i64) {
        let media: Vec<Option<&str>> = clips
            .iter()
            .map(|clip| self.media.get(clip.as_ref()).map(String::as_str))
            .collect();
        self.colour.apply(scene, &media);
        // The luma that the composite modes of the layers go by: that of the grades.
        scene.luma = self.options.luma;
        for (layer, clip) in scene.layers.iter_mut().zip(clips) {
            layer.color.grade = self.layer(clip.as_ref(), frame);
            if let Source::Scene(inner) = layer.source.own_mut() {
                self.grade_inner(inner);
            }
        }
        scene.grade = Stage {
            ops: self
                .timeline
                .iter()
                .flat_map(|grade| grade.ops_at(at(frame)))
                .collect(),
        };
    }

    /// Grade the layers of a picture made of what a track of another timeline shows
    /// (`Source::Scene`): each by the media and the grades of its own clip, at the frame of
    /// that timeline that it shows, as the layers of a frame are, first the layers of the
    /// pictures within it. It has no timeline grade and no output transform: its canvas stays
    /// in the working space, and the grade of the clip that shows it is done to it after.
    fn grade_inner(&self, inner: &mut Inner) {
        let Inner {
            scene,
            clips,
            frame,
            ..
        } = inner;
        let media: Vec<Option<&str>> = clips
            .iter()
            .map(|clip| self.media.get(clip.as_str()).map(String::as_str))
            .collect();
        self.colour.apply(scene, &media);
        scene.luma = self.options.luma;
        scene.output = Stage::default();
        scene.grade = Stage::default();
        for (layer, clip) in scene.layers.iter_mut().zip(clips.iter()) {
            layer.color.grade = self.layer(clip, *frame);
            if let Source::Scene(deeper) = layer.source.own_mut() {
                self.grade_inner(deeper);
            }
        }
    }

    /// Grade `scene` as [`Grading::grade`] does, each layer's nodes given their planes at the
    /// source frame that the layer shows, as `layers` says of it, one at the place of each layer
    /// (video spec §11.5): true where a plane was pending, the frame then provisional (a preview
    /// draws it without that plane, and draws it again once the plane is made). It keeps, of each
    /// clip whose grade reads planes, the media, source frame and matrix that it was given, which
    /// [`Grading::layer_showing`] reads.
    #[allow(
        dead_code,
        reason = "called by every path that draws a clip, which V2-09 has grade its layers so"
    )]
    pub fn grade_layers(&self, scene: &mut Scene, layers: &[GradedLayer<'_>], frame: i64) -> bool {
        let clips: Vec<&str> = layers.iter().map(|layer| layer.clip).collect();
        self.grade(scene, &clips, frame);
        let pending = Cell::new(false);
        self.with_planes(scene, layers, frame, &pending);
        pending.get()
    }

    /// Supply planes after the common colour/grade pass, including every nested scene.
    /// The nested timeline frame and source metadata belong to that scene, not its parent.
    fn with_planes(
        &self,
        scene: &mut Scene,
        layers: &[GradedLayer<'_>],
        frame: i64,
        pending: &Cell<bool>,
    ) {
        let Some((project, _)) = &self.of else {
            return;
        };
        for (drawn, layer) in scene.layers.iter_mut().zip(layers) {
            if let Source::Scene(inner) = drawn.source.own_mut() {
                let nested: Vec<GradedLayer<'_>> = inner
                    .clips
                    .iter()
                    .zip(&inner.sources)
                    .zip(&inner.stabilize)
                    .map(|((clip, shown), stabilize)| GradedLayer {
                        clip,
                        media: shown.as_ref().and_then(|(id, at)| {
                            project
                                .media
                                .iter()
                                .find(|media| media.id == *id)
                                .map(|media| (&**media, *at))
                        }),
                        stabilize: *stabilize,
                    })
                    .collect();
                self.with_planes(&mut inner.scene, &nested, inner.frame, pending);
            }
            let Some(grades) = self.clips.get(layer.clip) else {
                continue;
            };
            let (Some((clip, timeline)), Some((media, frame_shown))) =
                (&grades.planes, layer.media)
            else {
                continue;
            };
            self.shown
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(
                    layer.clip.to_owned(),
                    Shown {
                        media: media.id.clone(),
                        frame: frame_shown,
                        stabilize: layer.stabilize,
                    },
                );
            let asking = Asking {
                project,
                timeline,
                clip,
                media,
                frame: frame_shown,
                stabilize: layer.stabilize,
            };
            let planes = |node: &str, kind: PlaneKind| self.plane_of(&asking, node, kind, pending);
            drawn.color.grade = layer_with(grades, frame, &planes);
        }
    }

    /// The plane of `kind` of node `node` of the layer that `asking` says, through the hooks of
    /// the Grading; `pending` set where it is not made yet.
    fn plane_of(
        &self,
        asking: &Asking<'_>,
        node: &str,
        kind: PlaneKind,
        pending: &Cell<bool>,
    ) -> Option<Arc<Plane>> {
        let (hooks, wanted) = &self.video;
        let ask = PlaneAsk {
            project: asking.project,
            timeline: asking.timeline,
            clip: asking.clip,
            node,
            fusion: false,
            media: asking.media,
            frame: asking.frame,
            stabilize: asking.stabilize,
            kind,
            wanted: *wanted,
        };
        match crate::video_ai::planes::plane(hooks, &ask) {
            Found::Ready(plane) => Some(plane),
            Found::Pending => {
                pending.set(true);
                None
            }
            Found::Off => {
                if crate::video_ai::planes::watch_off(&ask) {
                    pending.set(true);
                }
                None
            }
        }
    }

    /// What the planes of clip `clip` are asked with, from what [`Grading::grade_layers`] last
    /// drew it with: none where its grade reads none, or it was not drawn so, or its media is
    /// gone.
    fn asking_of<'a>(&'a self, clip: &str, grades: &'a ClipGrades) -> Option<Asking<'a>> {
        let (shown_clip, timeline) = grades.planes.as_ref()?;
        let (project, _) = self.of.as_ref()?;
        let shown = self
            .shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(clip)
            .cloned()?;
        let media = project.media.iter().find(|media| media.id == shown.media)?;
        Some(Asking {
            project,
            timeline,
            clip: shown_clip,
            media,
            frame: shown.frame,
            stabilize: shown.stabilize,
        })
    }

    /// Colour `scene`, what is burned into the pictures of an export after their output
    /// transform, by the colour management in force ([`Colour::apply_over`]): no grade is done
    /// to it.
    pub fn colour_over(&self, scene: &mut Scene) {
        self.colour.apply_over(scene);
        scene.luma = self.options.luma;
    }

    /// The grade of the layer of clip `clip` at `frame` of the timeline: its group's pre-clip
    /// grade, its own and its group's post-clip grade, each at the frame of its keys there, that
    /// of the picture of its source shown.
    pub fn layer(&self, clip: &str, frame: i64) -> Stage {
        let Some(grades) = self.clips.get(clip) else {
            return Stage::default();
        };
        let frame = at(grades.clock.at(frame));
        let ops: Vec<ColorOp> = [&grades.pre, &grades.own, &grades.post]
            .into_iter()
            .flatten()
            .flat_map(|grade| grade.ops_at(frame))
            .collect();
        Stage { ops }
    }

    /// The grade of the layer of clip `clip` at `frame` as [`Grading::layer`] gives it, but with
    /// its grade of `level` showing what `look` asks of one of its nodes (the Highlight modes,
    /// `crate::highlight`), and, where `alone`, without the grades after that one; none where the
    /// clip has no such grade or the node is not one that it runs through. The nodes of a grade
    /// that reads planes are given them as [`Grading::grade_layers`] last drew the clip, so that
    /// Highlight shows a Magic Mask.
    pub fn layer_showing(
        &self,
        clip: &str,
        frame: i64,
        level: Level,
        look: &Look,
        alone: bool,
    ) -> Option<Stage> {
        let grades = self.clips.get(clip)?;
        let asking = self.asking_of(clip, grades);
        // A plane not made yet is left out here: the frame that it is shown in was told
        // provisional as its layers were graded.
        let pending = Cell::new(false);
        let planes = |node: &str, kind: PlaneKind| {
            let asking = asking.as_ref()?;
            self.plane_of(asking, node, kind, &pending)
        };
        let frame = at(grades.clock.at(frame));
        let mut ops: Vec<ColorOp> = Vec::new();
        let mut shown = false;
        for (here, grade) in [
            (Level::Pre, &grades.pre),
            (Level::Own, &grades.own),
            (Level::Post, &grades.post),
        ] {
            let Some(grade) = grade else { continue };
            if here == level {
                ops.extend(grade.ops_showing_with(frame, look, &planes)?);
                shown = true;
            } else if !(alone && shown) {
                ops.extend(grade.ops_with(frame, &planes));
            }
        }
        shown.then_some(Stage { ops })
    }

    /// The timeline's grade at `frame` showing what `look` asks of one of its nodes; none where it
    /// has no grade or the node is not one that it runs through.
    pub fn timeline_showing(&self, frame: i64, look: &Look) -> Option<Stage> {
        let ops = self.timeline.as_ref()?.ops_showing(at(frame), look)?;
        Some(Stage { ops })
    }

    /// What the frames are put out as, by the colour management in force.
    pub fn output(&self) -> Output {
        self.colour.output()
    }

    /// Background colour preparation can leave the old colour in force. A successful render
    /// of that colour is not evidence that this project's requested colour was displayed.
    pub fn colour_matches(&self, project: &Project) -> bool {
        *self.colour.key() == Key::of(project)
    }

    /// The luma coefficients of the timeline space, which the grades take.
    pub fn luma(&self) -> [f32; 3] {
        self.colour.luma()
    }

    /// What the view of a monitor shows of `shown`, a frame that `compositor` drew: that frame
    /// through the project's Color Viewer LUT (p. 152), in a picture of its own, where it has
    /// one; else `shown` itself.
    ///
    /// # Errors
    /// The picture cannot be made, or the LUT done (the card was lost).
    pub fn viewed(
        &mut self,
        compositor: &mut Compositor,
        shown: &Arc<Target>,
    ) -> Result<Arc<Target>, String> {
        let stage = self.colour.viewer();
        if stage.is_identity() {
            self.viewed.clear();
            return Ok(Arc::clone(shown));
        }
        let gpu = Arc::clone(compositor.gpu());
        let size = shown.size();
        self.viewed
            .retain(|target| target.size() == size && Arc::ptr_eq(target.gpu(), &gpu));
        // One that the view no longer holds.
        let free = self
            .viewed
            .iter()
            .find(|target| {
                Arc::strong_count(target) == 1 && Arc::strong_count(target.texture()) == 1
            })
            .cloned();
        let into = if let Some(free) = free {
            free
        } else {
            let made = Arc::new(Target::preview(&gpu, size.0, size.1).map_err(|e| e.to_string())?);
            self.viewed.push(Arc::clone(&made));
            made
        };
        let done = compositor
            .apply(&stage, shown, &into)
            .map_err(|error| error.to_string())?;
        Ok(if done { into } else { Arc::clone(shown) })
    }

    /// `viewed`, a frame that the view is handed, with `words` written over it at its lower right
    /// (`crate::notice`), in a picture of its own; `viewed` itself where they cannot be written.
    pub fn noticed(&mut self, viewed: &Arc<Target>, words: &str, white: f32) -> Arc<Target> {
        let gpu = Arc::clone(viewed.gpu());
        let size = viewed.size();
        self.noticed
            .retain(|target| target.size() == size && Arc::ptr_eq(target.gpu(), &gpu));
        // One that the view no longer holds.
        let free = self
            .noticed
            .iter()
            .find(|target| {
                Arc::strong_count(target) == 1 && Arc::strong_count(target.texture()) == 1
            })
            .cloned();
        let into = match free {
            Some(free) => free,
            None => match Target::preview(&gpu, size.0, size.1) {
                Ok(made) => {
                    let made = Arc::new(made);
                    self.noticed.push(Arc::clone(&made));
                    made
                }
                Err(_) => return Arc::clone(viewed),
            },
        };
        match crate::notice::write(&mut self.plates, &gpu, viewed, &into, words, white) {
            Ok(()) => into,
            Err(_) => Arc::clone(viewed),
        }
    }

    /// The colour management of `project`: made here for an export, for the first project of a
    /// monitor, and on a new card (`same_card` false); else wanted of a thread of its own
    /// ([`Grading::make_ahead`]), the colour in force kept meanwhile. One with a LUT that could
    /// not be read is made again where the project is another (`changed`).
    fn update_colour(&mut self, project: &Project, same_card: bool, changed: bool) {
        let key = Key::of(project);
        if let Some(background) = &mut self.background {
            if background
                .failed
                .as_ref()
                .is_some_and(|failed| *failed != key)
            {
                background.failed = None;
                self.colour_error = None;
            }
            if background
                .wanted
                .as_ref()
                .is_some_and(|wanted| *wanted != key)
            {
                background.wanted = None;
            }
        }
        let first = self.of.is_none() && !self.colour.key().managed();
        let again = changed && !self.colour.missing().is_empty();
        if same_card && key == *self.colour.key() && !again {
            if let Some(background) = &mut self.background {
                // Back to what is in force: nothing more is wanted.
                background.wanted = None;
            }
            self.colour_error = None;
            return;
        }
        if let Some(background) = &mut self.background {
            if same_card && !first {
                if background.failed.as_ref() != Some(&key)
                    && background.job.as_ref().map(|(made, _)| made) != Some(&key)
                {
                    background.wanted = Some(key);
                }
                return;
            }
        }
        let ops = Arc::clone(&self.card.as_ref().expect("a card is had").2);
        let since = Instant::now();
        match Colour::make(&ops, &self.places, key) {
            Ok(colour) => {
                crate::log::log(
                    "colour_made",
                    &json!({"ms": since.elapsed().as_secs_f64() * 1e3, "waited": true}),
                );
                self.colour = Arc::new(colour);
                self.colour_error = None;
            }
            Err(message) => {
                crate::log::log("colour_error", &json!({ "message": message }));
                self.colour_error = Some(message);
            }
        }
    }

    /// Whether a colour management made on a thread of its own is ready, and taken in place of
    /// the one in force.
    fn ready_colour(&mut self, project: &Project) -> bool {
        let Some(background) = &mut self.background else {
            return false;
        };
        let made = match &background.job {
            Some((_, done)) => done.lock().unwrap_or_else(PoisonError::into_inner).take(),
            None => None,
        };
        let Some(made) = made else {
            return false;
        };
        let (key, _) = background.job.take().expect("looked at above");
        if key != Key::of(project) {
            return false;
        }
        match made {
            Ok(colour) => {
                self.colour = colour;
                self.colour_error = None;
                true
            }
            Err(message) => {
                crate::log::log("colour_error", &json!({ "message": message }));
                background.failed = Some(key);
                self.colour_error = Some(message);
                false
            }
        }
    }

    /// Whether a colour management is being made, or wanted, on a thread of its own: the
    /// monitor shows the colour in force meanwhile (`color_pending` of the timeline state).
    pub fn making(&self) -> bool {
        self.background
            .as_ref()
            .is_some_and(|background| background.job.is_some() || background.wanted.is_some())
    }

    /// Why the colour management that the project asks for could not be made (OCIO's message),
    /// while it cannot: the colour in force is shown meanwhile (`color_error` of the timeline
    /// state).
    pub fn colour_error(&self) -> Option<&str> {
        self.colour_error.as_deref()
    }

    /// `project` as a Live Preview shows it (`crate::viewer_preview`), made once for each project
    /// and preview; `project` itself where there is none.
    pub fn previewed(
        &mut self,
        project: &Arc<Project>,
        preview: Option<&crate::viewer_preview::Preview>,
    ) -> Arc<Project> {
        self.previewed.of(project, preview)
    }

    /// Where another colour management is wanted and none is being made, make it on a thread of
    /// its own, and draw `scene` (the frame just drawn, of the clips `clips` at `frame` of
    /// timeline `index` of `project`) small by it there, so that its shaders are compiled off the
    /// monitor's thread. A monitor calls it after each frame it grades.
    pub fn make_ahead<S: AsRef<str>>(
        &mut self,
        project: &Arc<Project>,
        index: usize,
        (scene, clips, frame): (&Scene, &[S], i64),
    ) {
        let Some(background) = &mut self.background else {
            return;
        };
        if background.job.is_some() {
            return;
        }
        let Some(key) = background.wanted.take() else {
            return;
        };
        let Some((gpu, _, ops)) = &self.card else {
            return;
        };
        let done = Arc::new(Mutex::new(None));
        background.job = Some((key.clone(), Arc::clone(&done)));
        let warm = Warm {
            gpu: Arc::clone(gpu),
            ops: Arc::clone(ops),
            places: self.places.clone(),
            project: Arc::clone(project),
            index,
            scene: stripped(scene),
            clips: clips.iter().map(|clip| clip.as_ref().to_owned()).collect(),
            frame,
        };
        let wake = Arc::clone(&background.wake);
        let finished = Arc::clone(&done);
        let started = std::thread::Builder::new()
            .name("clavilux-colour".into())
            .spawn(move || {
                let since = Instant::now();
                let made = warm.make(key);
                crate::log::log(
                    "colour_made",
                    &json!({"ms": since.elapsed().as_secs_f64() * 1e3, "waited": false,
                        "ok": made.is_ok()}),
                );
                *finished.lock().unwrap_or_else(PoisonError::into_inner) = Some(made);
                wake();
            });
        if let Err(error) = started {
            *done.lock().unwrap_or_else(PoisonError::into_inner) = Some(Err(format!(
                "the thread of colour cannot be started: {error}"
            )));
        }
    }

    /// Let go of the project and its grades (the LUTs read stay, on the card).
    pub fn clear(&mut self) {
        self.of = None;
        self.clips.clear();
        self.groups.clear();
        self.timeline = None;
        self.missing.clear();
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Have the codes of the Magic Masks and the effects of its nodes made by `codes`, for the
    /// grades made ready from now on: for the tests, which give codes that read planes.
    #[cfg(test)]
    pub(crate) fn set_codes(&mut self, codes: Codes) {
        self.codes = codes;
    }

    /// The LUTs that the grades of the timeline name and that cannot be read, by name.
    pub fn missing(&self) -> &[MissingLut] {
        &self.missing
    }

    /// How many grades were made ready since it was made.
    #[cfg(test)]
    pub fn made(&self) -> u64 {
        self.made
    }
}

/// What a thread of its own makes a monitor's colour management by.
struct Warm {
    gpu: Arc<Gpu>,
    ops: Arc<CardOps>,
    places: LutPlaces,
    project: Arc<Project>,
    index: usize,
    scene: Scene,
    clips: Vec<String>,
    frame: i64,
}

impl Warm {
    /// The colour management of `key`, its shaders and those of the grades by it compiled by
    /// drawing the frame small.
    fn make(mut self, key: Key) -> Made {
        let colour = Arc::new(Colour::make(&self.ops, &self.places, key)?);
        let mut grading = Grading::new(self.places.clone());
        grading.card = Some((
            Arc::clone(&self.gpu),
            CardLuts::new(
                Arc::clone(&self.gpu),
                Arc::clone(&self.places.cache),
                self.places.roots.clone(),
            ),
            Arc::clone(&self.ops),
        ));
        grading.colour = Arc::clone(&colour);
        grading.update(&self.gpu, &self.project, self.index);
        grading.grade(&mut self.scene, &self.clips, self.frame);
        if let Err(message) = self.prewarm(&colour) {
            crate::log::log("colour_prewarm_error", &json!({"message": message}));
        }
        Ok(colour)
    }

    fn prewarm(&self, colour: &Colour) -> Result<(), String> {
        let target = Target::preview(&self.gpu, WARM.0, WARM.1).map_err(|e| e.to_string())?;
        let mut compositor = Compositor::new(Arc::clone(&self.gpu));
        compositor
            .render(&self.scene, &target)
            .map_err(|error| error.to_string())?;
        // And the Color Viewer LUT that the view will have the frame through.
        let viewed = Target::preview(&self.gpu, WARM.0, WARM.1).map_err(|e| e.to_string())?;
        compositor
            .apply(&colour.viewer(), &target, &viewed)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

/// A scene as it was before it was graded, small: its layers with their decoding only.
fn stripped(scene: &Scene) -> Scene {
    Scene {
        width: WARM.0,
        height: WARM.1,
        layers: scene
            .layers
            .iter()
            .map(|layer| {
                let mut layer = layer.clone();
                layer.color = LayerColor {
                    coding: layer.color.coding,
                    ..LayerColor::default()
                };
                layer
            })
            .collect(),
        ..Scene::default()
    }
}

/// A frame as a grade takes it.
#[allow(clippy::cast_precision_loss, reason = "frames are within 2^53")]
fn at(frame: i64) -> f64 {
    frame as f64
}

/// The grade of the layer of a clip whose grades are `grades` at `frame` of the timeline, as
/// [`Grading::layer`] gives it, each node's Magic Mask and effect given its planes by `planes`.
fn layer_with(
    grades: &ClipGrades,
    frame: i64,
    planes: &dyn Fn(&str, PlaneKind) -> Option<Arc<Plane>>,
) -> Stage {
    let frame = at(grades.clock.at(frame));
    let ops: Vec<ColorOp> = [&grades.pre, &grades.own, &grades.post]
        .into_iter()
        .flatten()
        .flat_map(|grade| grade.ops_with(frame, planes))
        .collect();
    Stage { ops }
}

/// The clips of the tracks of picture of `timeline`, each with the timeline that it is on; and,
/// after them, those of every track of another timeline that a clip among them is cut from,
/// followed as deep as `resolve` follows it ([`clavilux_model::footage::DEEPEST`]), each
/// track once.
fn shown_clips<'p>(
    project: &'p Project,
    timeline: &'p Timeline,
) -> Vec<(&'p Shared<Clip>, &'p Timeline)> {
    let mut shown: Vec<(&Shared<Clip>, &Timeline)> =
        video_clips(timeline).map(|clip| (clip, timeline)).collect();
    let mut seen: std::collections::HashSet<(&str, &str)> = std::collections::HashSet::new();
    let mut from = 0;
    for _ in 0..clavilux_model::footage::DEEPEST {
        let to = shown.len();
        let mut found = Vec::new();
        for &(clip, _) in &shown[from..to] {
            let Some((other, track)) = clip.nested() else {
                continue;
            };
            if !seen.insert((other.as_str(), track.as_str())) {
                continue;
            }
            let Some(of) = project.timelines.iter().find(|t| t.id == *other) else {
                continue;
            };
            let named = of.tracks.iter().filter(|r| r.id == *track);
            found.extend(named.flat_map(|r| &r.clips).map(|clip| (clip, &**of)));
        }
        if found.is_empty() {
            break;
        }
        shown.extend(found);
        from = to;
    }
    shown
}

/// The clips of the tracks of picture of a timeline, as the project holds them.
fn video_clips(timeline: &Timeline) -> impl Iterator<Item = &Shared<Clip>> {
    timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .flat_map(|track| &track.clips)
}

/// The names of the LUTs of the correctors of `grade`.
fn lut_names(grade: &Grade) -> Vec<String> {
    grade
        .nodes
        .iter()
        .filter_map(|node| match &node.kind {
            NodeKind::Corrector(corrector) => corrector.lut.clone(),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_is_the_folders_named_or_the_apps_own() {
        let home = Path::new(if cfg!(windows) { r"C:\h" } else { "/h" });
        assert_eq!(library_of(None, Some(home)), vec![home.join("luts")]);
        assert_eq!(library_of(None, None), Vec::<PathBuf>::new());
        let (a, b) = if cfg!(windows) {
            (r"C:\a", r"D:\b c")
        } else {
            ("/a", "/b c")
        };
        let list = std::env::join_paths([a, "relative", b]).unwrap();
        assert_eq!(
            library_of(Some(&list), Some(home)),
            vec![PathBuf::from(a), PathBuf::from(b)]
        );
    }

    /// The sample with another timeline, `t2`, of 50 frames a second, whose track `V2` holds
    /// `c3` of the sample's media and whose track `V3` holds `c5`; and, on the sample's
    /// timeline, `c4`, cut from `V2` of `t2`.
    fn with_nested() -> Project {
        use clavilux_model::project::{Clip, Track};
        use clavilux_model::{Rate, Time};
        let mut project = Project::sample();
        let mut other = Timeline::new("t2", "Angles", Rate { num: 50, den: 1 });
        let media = Time {
            ticks: 0,
            scale: 15360,
        };
        other.tracks = clavilux_model::shared::shared(vec![
            Track::new("V2", TrackKind::Video)
                .with_clips(vec![Clip::of_media("c3", "m1", media, 0, 100)]),
            Track::new("V3", TrackKind::Video)
                .with_clips(vec![Clip::of_media("c5", "m1", media, 0, 100)]),
        ]);
        project.timelines.push(other.into());
        let begins = Time {
            ticks: 0,
            scale: 50 * 1024,
        };
        let nested = Clip::of_nested("c4", "t2", "V2", begins, 200, 50);
        project.timelines[0].tracks[0].clips.push(nested.into());
        project
    }

    #[test]
    fn the_clips_graded_are_those_of_the_timeline_and_those_inside_the_tracks_that_it_shows() {
        let project = with_nested();
        let shown = shown_clips(&project, &project.timelines[0]);
        let ids: Vec<(&str, &str)> = shown
            .iter()
            .map(|(clip, of)| (clip.id.as_str(), of.id.as_str()))
            .collect();
        let mine: Vec<(&str, &str)> = video_clips(&project.timelines[0])
            .map(|clip| (clip.id.as_str(), "t1"))
            .collect();
        // Those of the timeline first, then `c3` of `V2`, with the timeline that it is on,
        // whose rate its grade is kept by; `c5`, of a track that no clip shows, is not.
        assert_eq!(ids[..mine.len()], mine[..]);
        assert_eq!(ids[mine.len()..], [("c3", "t2")]);
    }

    /// A Magic Mask whose matte is its plane at the pixel, as the code of a later wave reads it
    /// (the code of this wave reads none).
    fn mask_code(
        _: &clavilux_model::grade::ai::MagicMask,
        _: f64,
    ) -> clavilux_compose::grade::effects::EffectCode {
        clavilux_compose::grade::effects::EffectCode {
            body: "magic_key = textureSampleLevel($U0, $S, pos, 0.0).r;",
            planes: vec![PlaneKind::Mask],
            ..clavilux_compose::grade::effects::EffectCode::default()
        }
    }

    /// The sample, its clip `c1` graded by a corrector `n1` that raises red, with a Magic Mask
    /// where `masked`.
    fn with_mask(masked: bool) -> Project {
        use clavilux_model::grade::ai::{MagicMask, MaskClick, MaskObject};
        use clavilux_model::grade::{Link, Node, Port, OUTPUT, SOURCE};
        let mut node = Node::corrector("n1");
        if let NodeKind::Corrector(corrector) = &mut node.kind {
            corrector.primaries.offset.r = 40.0.into();
            corrector.magic_mask = masked.then(|| MagicMask {
                objects: vec![MaskObject {
                    id: "o1".into(),
                    clicks: vec![MaskClick {
                        frame: 0,
                        x: 0.5,
                        y: 0.5,
                        add: true,
                    }],
                    strokes: Vec::new(),
                }],
                ..MagicMask::default()
            });
        }
        let link = |from: &str, to: &str| Link {
            from: from.into(),
            to: to.into(),
            kind: Port::Rgb,
            input: 0,
        };
        let mut project = Project::sample();
        project.timelines[0].tracks[0].clips[0].grade = Grade {
            nodes: vec![node],
            links: vec![link(SOURCE, "n1"), link("n1", OUTPUT)],
        };
        project
    }

    #[test]
    fn layers_graded_with_their_planes_tell_where_one_is_pending() {
        use clavilux_compose::grade::Show;
        use clavilux_compose::{SceneLayer, Transform};
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let scene = || Scene {
            layers: vec![SceneLayer {
                source: Source::Color([0.4, 0.4, 0.4, 1.0]),
                transform: Transform::NONE,
                opacity: 1.0,
                color: LayerColor::default(),
                crop: clavilux_compose::Crop::default(),
                composite: clavilux_model::grade::Composite::Normal,
            }],
            ..Scene::default()
        };
        let graded = |masked: bool| {
            let project = Arc::new(with_mask(masked));
            let mut grading = Grading::new(LutPlaces::with_library(dir.path(), vec![]));
            grading.set_codes(Codes {
                mask: mask_code,
                effect: clavilux_compose::grade::effects::code_tracked,
            });
            grading.update(&gpu, &project, 0);
            (grading, project)
        };
        let (grading, project) = graded(true);
        let media: &Media = &project.media[0];
        // The hooks are off, as before the engine's video parts are attached: the matte is
        // pending, and the node reads the plane of nothing meanwhile.
        let mut drawn = scene();
        let shown = [GradedLayer {
            clip: "c1",
            media: Some((media, 12)),
            stabilize: None,
        }];
        assert!(grading.grade_layers(&mut drawn, &shown, 0));
        let op = drawn.layers[0]
            .color
            .grade
            .ops
            .last()
            .expect("the clip's grade");
        assert_eq!(op.planes.len(), 1);
        // Highlight of its node, as its layer was last drawn, is given the plane too.
        let look = Look {
            node: "n1".into(),
            show: Show::Matte,
        };
        let highlit = grading
            .layer_showing("c1", 0, Level::Own, &look, false)
            .expect("the node's key");
        assert_eq!(highlit.ops.last().map(|op| op.planes.len()), Some(1));
        // A layer that shows no media, as a title or a colour, asks for none.
        let mut drawn = scene();
        let titled = [GradedLayer {
            clip: "c1",
            media: None,
            stabilize: None,
        }];
        assert!(!grading.grade_layers(&mut drawn, &titled, 0));
        // Nor does a grade without a Magic Mask or an effect.
        let (grading, project) = graded(false);
        let media: &Media = &project.media[0];
        let mut drawn = scene();
        let shown = [GradedLayer {
            clip: "c1",
            media: Some((media, 12)),
            stabilize: None,
        }];
        assert!(!grading.grade_layers(&mut drawn, &shown, 0));
    }

    #[test]
    fn bypass_takes_away_the_grades_of_the_clips_inside_a_picture_of_another_timeline_too() {
        use clavilux_compose::{SceneLayer, Transform};
        let graded = Stage {
            ops: vec![ColorOp::default()],
        };
        let layer = |source: Source| SceneLayer {
            source,
            transform: Transform::NONE,
            opacity: 1.0,
            color: LayerColor {
                grade: graded.clone(),
                ..LayerColor::default()
            },
            crop: clavilux_compose::Crop::default(),
            composite: clavilux_model::grade::Composite::Normal,
        };
        let inner = Scene {
            layers: vec![layer(Source::Color([0.0, 0.0, 0.0, 1.0]))],
            ..Scene::default()
        };
        let nested = Source::Scene(Box::new(Inner {
            scene: inner,
            clips: vec!["c3".into()],
            sources: vec![None],
            stabilize: vec![None],
            frame: 0,
        }));
        let mut scene = Scene {
            layers: vec![layer(nested)],
            ..Scene::default()
        };
        bypass(&mut scene);
        assert_eq!(scene.layers[0].color.grade.ops.len(), 0);
        let Source::Scene(inner) = &scene.layers[0].source else {
            panic!("the picture of the other timeline is kept");
        };
        assert_eq!(inner.scene.layers[0].color.grade.ops.len(), 0);
    }
}

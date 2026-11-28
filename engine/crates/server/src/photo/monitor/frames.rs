//! The frames of a photo that the photo monitor hands the view of the timeline monitor, as the
//! timeline's worker hands its own (`crate::presentation`): each registered before it is handed,
//! so that a pointer on the view is told the frame that it was on and its native evidence holds
//! that frame; handed tagged with what it was registered by; and with the controls of the
//! windows of the photo's grade that are bound on the view (`window.bind`) evaluated for it, so
//! that the Window controls of the Color page are drawn and edited on photos (spec §7.10).
//!
//! A frame of a photo says where the windows of its grade lie on the picture that the view lays
//! out ([`PhotoShown::upright_to_grid`]). They lie on the upright picture (the picture as its
//! media puts it upright, before its frame), as the compositor places them on the whole of a
//! photo drawn in parts (`columbina_compose::Part`, `colour_window_at` of `yuv.wgsl`); the frame
//! turns, flips, straightens and crops that picture into the photo, which the view is handed
//! `shown_scale` times as large.
//!
//! Only a picture of the photo shown as it is is a frame of it. Uncropped for the crop tool,
//! compared with a look before it, or tried a preset on, what the view is handed is no picture
//! that a window is drawn or edited on: it is handed untagged, and the controls are not drawn.

use std::sync::Arc;

use columbina_compose::{Gpu, Target};
use columbina_model::Project;
use columbina_view::window_overlay::WindowOverlay;
use columbina_view::{Region, ViewError};
use serde_json::json;
use tokio::sync::oneshot;

use super::{lock, Worker};
use crate::log::log;
use crate::photo::draw::{photo_of, upright_of};
use crate::photo::geometry::{Dihedral, Framing};
use crate::photo::still::{Library, Wanted};
use crate::presentation::{FrameSnapshot, PhotoShown, Registry};
use crate::rpc::Fault;
use crate::view::{Monitor as ViewMonitor, ViewSlot};
use crate::window::Update;

/// What the photo monitor keeps of the frames that it hands the view, and of the controls of the
/// windows drawn over them.
pub(super) struct Windows {
    /// Where the frames handed to the view are registered (`viewer.frames`).
    frames: Registry,
    /// The selection of the windows bound on the view, as its newest update has it.
    window: Update,
    /// The capture of a window control that the frames handed are frozen for, the last asked (0
    /// for none): what arming a capture on a photo waits to see presented.
    frozen: u64,
    /// The picture last handed to the view tagged, to be handed to it again.
    presented: Option<Presented>,
    /// How many pictures have been handed to the view tagged.
    presents: u64,
}

/// A picture handed to the view tagged: what it holds of the grid of the photo, and the frame
/// that it is.
struct Presented {
    target: Arc<Target>,
    gpu: Arc<Gpu>,
    region: Region,
    frame: Arc<FrameSnapshot>,
}

/// What a view was handed: the tag that its frame was registered by (none where there was no
/// frame, or the registry is of another view), and how the view took it (none where the view
/// was gone or replaced).
type Handed = (Option<u64>, Option<Result<(), ViewError>>);

impl Windows {
    pub(super) fn new(frames: Registry) -> Windows {
        Windows {
            frames,
            window: Update::default(),
            frozen: 0,
            presented: None,
            presents: 0,
        }
    }

    /// Freeze the frames handed from now on for capture `capture` of a window control.
    pub(super) fn freeze(&mut self, capture: u64) {
        self.frozen = capture;
    }

    /// How many pictures have been handed to the view tagged.
    pub(super) fn presents(&self) -> u64 {
        self.presents
    }

    /// Forget the picture handed last: the view is handed one that is no frame of the photo, or
    /// none.
    pub(super) fn forget(&mut self) {
        self.presented = None;
    }

    /// The frame that the picture handed last was, frozen for the capture asked last: what a
    /// copy of that picture that a stroke draws over in part is too (of the same project,
    /// revision and placement); none where the picture handed last was no frame.
    pub(super) fn last_frame(&self) -> Option<FrameSnapshot> {
        self.presented.as_ref().map(|last| FrameSnapshot {
            frozen: self.frozen,
            ..(*last.frame).clone()
        })
    }

    /// Take `update` where it is newer than the one held; whether the controls are to be handed
    /// to the view again now, without a new picture of the photo: where a frame of the photo is
    /// shown and the selection is of the revision `drawn` that the photo is drawn at. A drag
    /// sends its selection before the project that it makes, and the picture of that project
    /// brings the controls with it.
    fn take(&mut self, update: Update, drawn: u64) -> bool {
        if update.sequence <= self.window.sequence {
            return false;
        }
        self.window = update;
        self.presented.is_some()
            && self
                .window
                .selection
                .as_ref()
                .is_none_or(|selection| selection.revision == drawn)
    }

    /// `frame` with the controls of the windows of the selection bound drawn over it, where
    /// they are drawn on it; none otherwise.
    fn overlaid(&self, mut frame: FrameSnapshot) -> FrameSnapshot {
        frame.selection = None;
        frame.overlay = None;
        if let Some(selection) = &self.window.selection {
            frame.overlay = selection.overlay(&frame, None);
            if frame.overlay.is_some() {
                frame.selection = Some(Arc::clone(selection));
            }
        }
        frame
    }

    /// Hand the view of `view` the picture `target`, which holds `region` of the grid of the
    /// photo shown: tagged with `frame` where there is one, registered first with the controls
    /// of the selection bound evaluated for it, and untagged where there is none. What is handed
    /// tagged is kept, to be handed again ([`Windows::present_again`]).
    ///
    /// No guard of the view is held while the registry is called, and none of the registry
    /// while the view is.
    ///
    /// # Errors
    /// The view cannot take it (`-32004`, `draw`).
    pub(super) fn present(
        &mut self,
        view: &ViewSlot,
        gpu: &Arc<Gpu>,
        target: &Arc<Target>,
        region: Region,
        frame: Option<FrameSnapshot>,
    ) -> Result<(), Fault> {
        let attached = {
            let slot = lock(view);
            slot.as_ref()
                .map(|view| (view.instance, view.presentation()))
        };
        let Some((instance, shown)) = attached else {
            self.presented = None;
            return Ok(());
        };
        // What the view shows now is noted before another frame is registered, as the timeline's
        // worker notes it (`submit_frame`).
        self.frames.observe(ViewMonitor::Timeline, instance, shown);
        let frame = frame.map(|frame| Arc::new(self.overlaid(frame)));
        let (tag, result) = hand_tagged(&self.frames, instance, frame.as_ref(), |tag, overlay| {
            let slot = lock(view);
            slot.as_ref()
                .filter(|view| view.instance == instance)
                .map(|view| match tag {
                    Some(tag) => view.present_texture_region_overlay(
                        Arc::clone(target.texture()),
                        Arc::clone(gpu),
                        tag,
                        region,
                        overlay,
                    ),
                    None => view.present_texture_region(
                        Arc::clone(target.texture()),
                        Arc::clone(gpu),
                        None,
                        region,
                    ),
                })
        });
        let handed = matches!(result, Some(Ok(()))) && tag.is_some();
        self.presented = frame.filter(|_| handed).map(|frame| Presented {
            target: Arc::clone(target),
            gpu: Arc::clone(gpu),
            region,
            frame,
        });
        if self.presented.is_some() {
            self.presents += 1;
        }
        if let Some(Err(error)) = result {
            return Err(crate::probe::drawing(&error.to_string()));
        }
        Ok(())
    }

    /// Hand the view the picture that it was handed last again, under a tag of its own: with the
    /// controls of the selection bound now, and frozen for the capture asked last.
    ///
    /// # Errors
    /// No picture of the photo shown as it is was handed (`refused`, `monitor`), or the view
    /// cannot take it.
    fn present_again(&mut self, view: &ViewSlot) -> Result<(), Fault> {
        let last = self
            .presented
            .as_ref()
            .ok_or_else(|| crate::window::refused("monitor"))?;
        let (target, gpu, region) = (Arc::clone(&last.target), Arc::clone(&last.gpu), last.region);
        let frame = FrameSnapshot {
            frozen: self.frozen,
            ..(*last.frame).clone()
        };
        self.present(view, &gpu, &target, region, Some(frame))
    }
}

/// Register `frame`, where there is one, for the view `instance`, and hand the view the picture
/// by `hand`, with the tag that it was registered by and the controls drawn over it; a frame that
/// the view did not take is let go of (`Registry::discard`), and a view whose window is gone
/// forgotten (`Registry::gone`), as the timeline's worker does (`submit_frame`). No guard of the
/// registry is held while `hand` runs.
fn hand_tagged(
    frames: &Registry,
    instance: u64,
    frame: Option<&Arc<FrameSnapshot>>,
    hand: impl FnOnce(Option<u64>, Option<Arc<WindowOverlay>>) -> Option<Result<(), ViewError>>,
) -> Handed {
    let tag =
        frame.and_then(|frame| frames.register(ViewMonitor::Timeline, instance, Arc::clone(frame)));
    let result = hand(tag, frame.and_then(|frame| frame.overlay.clone()));
    if !matches!(result, Some(Ok(()))) {
        if let Some(tag) = tag {
            frames.discard(ViewMonitor::Timeline, instance, tag);
        }
    }
    if matches!(result, Some(Err(ViewError::Gone))) {
        frames.gone(ViewMonitor::Timeline, instance);
    }
    (tag, result)
}

/// How the current version of photo `photo` of `project` is framed where the monitor draws it:
/// over its grown picture (`stack::canvas_size`: taller than its picture by the rows that the
/// legs of a visible reshape layer add), as the drawer frames it.
///
/// # Errors
/// There is no such photo or version, or its picture cannot be read.
fn framing_shown(library: &Library, project: &Project, photo: &str) -> Result<Framing, Fault> {
    let (found, media) = photo_of(project, photo)?;
    let look = found.current().ok_or_else(|| {
        Fault::params(format!("photo {photo} has no version {}", found.version))
            .with_data(json!({"reason": "version"}))
    })?;
    let picture = library.picture(&Wanted::any(media, look.raw.as_ref()))?;
    let upright = upright_of(media);
    let canvas = crate::photo::stack::canvas_size(picture.still.size(), upright, look);
    Ok(Framing::new(canvas, upright, &look.frame))
}

/// From normalised coordinates of the upright picture of `framing` (0 to 1 across and down) to
/// pixels of its grid shown `scale` times as large ([`PhotoShown::upright_to_grid`]): the upright
/// picture turned and flipped by the frame onto its canvas (`Dihedral::of_frame`), straightened
/// and cropped there (`Framing::output_of_shown`), and made `scale` times as large. Each of these
/// is affine, and so is the whole, which three points tell.
fn upright_to_grid(framing: &Framing, scale: f64) -> [f64; 6] {
    let upright = framing.upright_size();
    let turned = Dihedral::of_frame(
        framing.turns,
        framing.flip_horizontal,
        framing.flip_vertical,
    );
    let grid = |at: (f64, f64)| {
        let shown = turned.apply((at.0 * upright.0, at.1 * upright.1), upright);
        let output = framing.output_of_shown(shown);
        (output.0 * scale, output.1 * scale)
    };
    let origin = grid((0.0, 0.0));
    let across = grid((1.0, 0.0));
    let down = grid((0.0, 1.0));
    [
        across.0 - origin.0,
        down.0 - origin.0,
        across.1 - origin.1,
        down.1 - origin.1,
        origin.0,
        origin.1,
    ]
}

impl Worker {
    /// The revision of the project that the monitor holds and draws, as `Order::Project` tells
    /// it (spec §7.9b).
    fn drawn_revision(&self) -> u64 {
        self.revision
    }

    /// The frame that a picture of `area` of the grid (`grid` pixels, `scale` times the photo's
    /// own) of photo `photo` drawn of `project` is: `project` as the session holds it, before a
    /// Live Preview changes what is drawn. None where the photo is not shown as it is, or its
    /// picture cannot be read.
    pub(super) fn photo_frame(
        &self,
        project: &Arc<Project>,
        photo: &str,
        grid: (u32, u32),
        scale: f64,
        area: [f64; 4],
    ) -> Option<FrameSnapshot> {
        let shows = &self.shows;
        if shows.uncropped || shows.compare.is_some() || shows.tried.is_some() {
            return None;
        }
        let framing = framing_shown(&self.library, project, photo).ok()?;
        let version = project
            .photos
            .iter()
            .find(|found| found.id == photo)?
            .version;
        Some(FrameSnapshot {
            revision: self.drawn_revision(),
            project: Arc::clone(project),
            timeline: 0,
            timeline_frame: 0,
            canvas: grid,
            layers: Vec::new(),
            comparison: json!({"mode": "off"}),
            ready: true,
            selection: None,
            overlay: None,
            frozen: self.windows.frozen,
            // A Highlight mode of another node hides the controls (`Selection::placement`).
            highlight: if self.bypass {
                None
            } else {
                self.highlight.clone()
            },
            fusion: false,
            photo: Some(PhotoShown {
                photo: photo.to_owned(),
                version,
                grid,
                upright: framing.upright.size(framing.stored),
                upright_to_grid: upright_to_grid(&framing, scale),
                area,
            }),
        })
    }

    /// Take an update of the selection of the windows bound; whether the controls are to be
    /// handed to the view again without a new picture of the photo ([`Windows::take`]).
    pub(super) fn take_window(&mut self, update: Update) -> bool {
        let drawn = self.drawn_revision();
        self.windows.take(update, drawn)
    }

    /// After a turn of orders that took `overlaid` controls and asked `frozen` freezes: where no
    /// picture was handed to the view tagged in the turn (as many were handed before it as
    /// `presents`), the one handed last is handed again, with the controls and frozen; then the
    /// freezes are answered.
    pub(super) fn answer_window(
        &mut self,
        presents: u64,
        overlaid: bool,
        frozen: Vec<oneshot::Sender<Result<(), Fault>>>,
    ) {
        if !overlaid && frozen.is_empty() {
            return;
        }
        let result = if self.photo.is_none() {
            Err(crate::window::refused("monitor"))
        } else if self.windows.presents() == presents {
            self.windows.present_again(&self.view)
        } else {
            Ok(())
        };
        if frozen.is_empty() {
            if let Err(error) = &result {
                log(
                    "transport_error",
                    &json!({"monitor": "photo", "message": error.message}),
                );
            }
        }
        for reply in frozen {
            let _ = reply.send(result.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use columbina_model::photo::{Frame, Rect};
    use columbina_view::window_overlay::Style;
    use columbina_view::{Presentation, Viewport};

    fn near(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
    }

    fn placed(affine: [f64; 6], at: (f64, f64)) -> (f64, f64) {
        let [xx, xy, yx, yy, tx, ty] = affine;
        (xx * at.0 + xy * at.1 + tx, yx * at.0 + yy * at.1 + ty)
    }

    /// Where a point of the whole as it is shown (0 to 1 across and down) lies on the picture
    /// that the windows are placed on, as the shader of a photo drawn in parts has it
    /// (`colour_window_at` of `compose/src/yuv.wgsl`): the flips of the frame undone, then its
    /// turns.
    fn window_at(at: (f64, f64), framing: &Framing) -> (f64, f64) {
        let (mut x, mut y) = at;
        if framing.flip_horizontal {
            x = 1.0 - x;
        }
        if framing.flip_vertical {
            y = 1.0 - y;
        }
        match framing.turns % 4 {
            1 => (y, 1.0 - x),
            2 => (1.0 - x, 1.0 - y),
            3 => (1.0 - y, x),
            _ => (x, y),
        }
    }

    #[test]
    fn the_upright_picture_of_a_photo_as_it_is_fills_its_grid() {
        let framing = Framing::new((128, 72), Dihedral::IDENTITY, &Frame::default());
        assert_eq!(
            upright_to_grid(&framing, 1.0),
            [128.0, 0.0, 0.0, 72.0, 0.0, 0.0]
        );
        // Of a photo longer than the view takes, shown half as large.
        assert_eq!(
            upright_to_grid(&framing, 0.5),
            [64.0, 0.0, 0.0, 36.0, 0.0, 0.0]
        );
    }

    #[test]
    fn the_windows_of_a_photo_are_placed_where_its_frame_puts_its_picture_and_its_grade_draws_them()
    {
        let uprights = [
            Dihedral::IDENTITY,
            Dihedral::turned(90, false),
            Dihedral::turned(270, true),
        ];
        let flips = [(false, false), (true, false), (false, true), (true, true)];
        let points = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.3, 0.7)];
        for upright in uprights {
            for turns in 0..4 {
                for (flip_horizontal, flip_vertical) in flips {
                    let frame = Frame {
                        crop: Some(Rect {
                            x: 40.0,
                            y: 30.0,
                            width: 200.0,
                            height: 120.0,
                        }),
                        angle: 5.0,
                        turns,
                        flip_horizontal,
                        flip_vertical,
                    };
                    let framing = Framing::new((400, 300), upright, &frame);
                    let affine = upright_to_grid(&framing, 0.5);
                    let size = framing.upright_size();
                    for at in points {
                        let got = placed(affine, at);
                        // The same point of the picture as it is stored, framed into the photo.
                        let stored = framing
                            .upright
                            .inverse()
                            .apply((at.0 * size.0, at.1 * size.1), size);
                        let output = framing.output_of_stored(stored);
                        let wanted = (output.0 * 0.5, output.1 * 0.5);
                        assert!(
                            near(got, wanted),
                            "{upright:?} {turns} {flip_horizontal} {flip_vertical} {at:?}: \
                             {got:?} != {wanted:?}"
                        );
                        // And the point of the grid lies where the grade draws that point of its
                        // windows.
                        let shown = framing.shown_of_output((got.0 / 0.5, got.1 / 0.5));
                        let back = window_at(
                            (shown.0 / framing.canvas.0, shown.1 / framing.canvas.1),
                            &framing,
                        );
                        assert!(
                            near(back, at),
                            "{upright:?} {turns} {flip_horizontal} {flip_vertical} {at:?}: \
                             {back:?}"
                        );
                    }
                }
            }
        }
    }

    fn controls() -> Arc<WindowOverlay> {
        Arc::new(WindowOverlay {
            shapes: Box::default(),
            selected: None,
            style: Style::default(),
            coverage: None,
            points: vec![],
            band: None,
        })
    }

    fn photo_frame(overlay: Option<Arc<WindowOverlay>>) -> Arc<FrameSnapshot> {
        Arc::new(FrameSnapshot {
            revision: 3,
            project: Arc::new(Project::new()),
            timeline: 0,
            timeline_frame: 0,
            canvas: (128, 72),
            layers: vec![],
            comparison: json!({"mode": "off"}),
            ready: true,
            selection: None,
            overlay,
            frozen: 0,
            highlight: None,
            fusion: false,
            photo: Some(PhotoShown {
                photo: "p1".into(),
                version: 0,
                grid: (128, 72),
                upright: (128, 72),
                upright_to_grid: [128.0, 0.0, 0.0, 72.0, 0.0, 0.0],
                area: [0.0, 0.0, 128.0, 72.0],
            }),
        })
    }

    fn shown(serial: u64, tag: Option<u64>) -> Presentation {
        Presentation {
            serial,
            tag,
            map: Viewport::Fit.map((128, 72), (128, 72), 0),
        }
    }

    #[test]
    fn a_frame_of_a_photo_is_handed_with_the_tag_that_it_is_registered_by_and_its_controls() {
        let frames = Registry::default();
        frames.activate(ViewMonitor::Timeline, Some(1));
        let overlay = controls();
        let frame = photo_frame(Some(Arc::clone(&overlay)));
        let mut handed = None;
        let (tag, result) = hand_tagged(&frames, 1, Some(&frame), |tag, controls| {
            handed = Some((tag, controls));
            Some(Ok(()))
        });
        assert!(matches!(result, Some(Ok(()))));
        let (given, controls) = handed.expect("handed");
        assert_eq!(given, tag);
        assert!(tag.is_some());
        assert!(Arc::ptr_eq(&controls.expect("its controls"), &overlay));
        // The view's presentation of that tag is the frame, which a pointer on it is told.
        let resolved = frames
            .observe(ViewMonitor::Timeline, 1, Some(shown(1, tag)))
            .expect("registered");
        assert!(Arc::ptr_eq(&resolved, &frame));
        assert_eq!(
            frames
                .current(ViewMonitor::Timeline, 1)
                .map(|(_, current)| Arc::ptr_eq(&current, &frame)),
            Some(true)
        );
    }

    #[test]
    fn a_picture_that_is_no_frame_is_handed_untagged_and_registers_nothing() {
        let frames = Registry::default();
        frames.activate(ViewMonitor::Timeline, Some(1));
        let mut handed = None;
        let (tag, result) = hand_tagged(&frames, 1, None, |tag, controls| {
            handed = Some((tag, controls.is_some()));
            Some(Ok(()))
        });
        assert_eq!(tag, None);
        assert!(matches!(result, Some(Ok(()))));
        assert_eq!(handed, Some((None, false)));
        // A registry of another view registers nothing: the picture is handed untagged.
        let frame = photo_frame(None);
        let (tag, _) = hand_tagged(&frames, 2, Some(&frame), |tag, _| {
            assert_eq!(tag, None);
            Some(Ok(()))
        });
        assert_eq!(tag, None);
    }

    #[test]
    fn the_newest_selection_is_taken_and_nothing_is_handed_again_before_a_frame_was() {
        let mut windows = Windows::new(Registry::default());
        let update = |sequence| Update {
            sequence,
            selection: None,
        };
        // Taken, but no picture of the photo was handed tagged to hand again.
        assert!(!windows.take(update(2), 0));
        assert_eq!(windows.window.sequence, 2);
        // An older one, delayed, is not taken.
        assert!(!windows.take(update(1), 0));
        assert_eq!(windows.window.sequence, 2);
        assert!(!windows.take(update(3), 0));
        assert_eq!(windows.window.sequence, 3);
        // Frozen for a capture, the frames handed from now on say so.
        windows.freeze(7);
        assert_eq!(windows.frozen, 7);
        assert_eq!(windows.presents(), 0);
    }

    #[test]
    fn a_frame_that_the_view_did_not_take_is_let_go_and_a_view_gone_is_forgotten() {
        let frames = Registry::default();
        frames.activate(ViewMonitor::Timeline, Some(1));
        let frame = photo_frame(Some(controls()));
        let weak = Arc::downgrade(&frame);
        let (tag, result) = hand_tagged(&frames, 1, Some(&frame), |_, _| {
            Some(Err(ViewError::Gpu("another card".into())))
        });
        assert!(matches!(result, Some(Err(ViewError::Gpu(_)))));
        assert!(frames
            .observe(ViewMonitor::Timeline, 1, Some(shown(1, tag)))
            .is_none());
        drop(frame);
        assert!(weak.upgrade().is_none(), "the registry let the frame go");
        // A view whose window is gone: the registry forgets it, and registers no more for it.
        let frame = photo_frame(None);
        let (_, result) = hand_tagged(&frames, 1, Some(&frame), |_, _| Some(Err(ViewError::Gone)));
        assert!(matches!(result, Some(Err(ViewError::Gone))));
        assert_eq!(
            frames.register(ViewMonitor::Timeline, 1, Arc::clone(&frame)),
            None
        );
    }
}

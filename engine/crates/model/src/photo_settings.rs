//! Settings of a photo pasted onto others: Copy Settings and Paste Settings of Lightroom's
//! Develop module (and its Sync Settings, which pastes those of the photo chosen first onto the
//! others), and Paste Attributes of `DaVinci Resolve`, for the Photo page. Reset Settings is the
//! same edit with the settings of a photo that nobody touched.
//!
//! The settings ([`Settings`]) are of these parts, each given or not, and each part given is
//! pasted whole:
//!
//! - **the frame** (`frame`): the quarter turns, the flips, the straightening and the crop of the
//!   current version of the photo copied, with the size of the canvas that its crop is of. A crop
//!   goes onto a photo of another size where it lay on the one copied, of the same shape: its
//!   middle at the same share of the canvas, as large as it was in its share of the canvas
//!   where the shapes of the canvases are the same, and else made as large as that share allows
//!   along one side and of its own shape along the other ([`crop_on`]), as Lightroom pastes a
//!   crop of a set aspect.
//! - **sliders of the Photo tab** (`basic`): any of the thirteen, each set to its value on the
//!   node of the Photo tab of each photo, as `set_photo_basic` sets them.
//! - **the rest of the grade** (`grade`): the nodes after the node of the Photo tab, a grade from
//!   the source to the output with no node of the Photo tab, put in place of those of each photo,
//!   whose own node of the Photo tab stays first ([`with_grade`]).
//! - **the last preset applied** (`preset`): kept by the current version of each photo as it is
//!   given, its nodes named as the nodes of `grade` are where they had to be named anew, so that its
//!   amount can be moved there as on the photo copied, which it can where the sliders that it sets
//!   and its nodes are pasted with it; or, `null`, taken away, as the last preset of each photo is
//!   taken away before another is applied where its parts are as it left them.
//! - **how its camera raw is developed** (`raw`): the settings of the Raw tab of the current
//!   version, whole, as `set_photo_raw` sets them; or, `null`, none, as the file says.
//! - **its lens corrections** (`lens`): whole, as `set_photo_lens` sets them; or, `null`, none.
//! - **its effects** (`effects`): whole, as `set_photo_effects` sets them; or, `null`, none.
//! - **its beauty layer** (`beauty`) and **its reshape layer** (`reshape`): their settings
//!   ([`BeautyCopy`], [`ReshapeCopy`]), which each photo's own layer of the kind takes, keeping what
//!   is of its own picture (the analysis and the faces; of the reshaping, the band and the person
//!   too), or a new layer is added of; or, `null`, the photo's layer of the kind is taken away.
//! - **what is written of it**: its rating, flag and label, its keywords, title and caption.

use serde::{Deserialize, Serialize};

use crate::beauty::{Beauty, BeautyCopy, Reshape, ReshapeCopy};
use crate::grade::{check_off_photos, Basic, BasicChange, Grade, Link, Port, SOURCE};
use crate::lens::Lens;
use crate::ops::OpError;
use crate::photo::{
    check_caption, check_grade, check_keywords, check_title, Flag, Frame, Label, Rect, CROP_SLACK,
    MOST_ANGLE, MOST_STARS,
};
use crate::photo_effects::Effects;
use crate::photo_preset::AppliedPreset;
use crate::project::present;
use crate::raw::CameraRaw;

/// The size of a canvas, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
    /// How wide it is.
    pub width: f64,
    /// How high it is.
    pub height: f64,
}

/// The frame of a photo as it is copied: its frame ([`Frame`]), and the size of the canvas that
/// its crop is a rectangle of (the upright picture turned by its quarter turns), given where it
/// has a crop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopiedFrame {
    /// The crop, in pixels of `canvas`, or `null` for the whole canvas. It must be written.
    #[serde(deserialize_with = "present")]
    pub crop: Option<Rect>,
    /// How far the picture is straightened clockwise, in degrees.
    pub angle: f64,
    /// How many quarter turns clockwise the picture is turned.
    pub turns: u8,
    /// Whether it is flipped left for right.
    pub flip_horizontal: bool,
    /// Whether it is flipped top for bottom.
    pub flip_vertical: bool,
    /// The size of the canvas that `crop` is of. Written only where there is a crop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<Size>,
}

impl CopiedFrame {
    /// The frame of a photo whose upright picture is `width` by `height`, copied with the size of
    /// its canvas.
    #[must_use]
    pub fn of(frame: &Frame, width: u32, height: u32) -> Self {
        let (canvas_width, canvas_height) = frame.canvas(width, height);
        Self {
            crop: frame.crop,
            angle: frame.angle,
            turns: frame.turns,
            flip_horizontal: frame.flip_horizontal,
            flip_vertical: frame.flip_vertical,
            canvas: frame.crop.map(|_| Size {
                width: canvas_width,
                height: canvas_height,
            }),
        }
    }

    /// Check it: a straightening from −45 to 45 degrees, 0 to 3 quarter turns, and a crop of
    /// finite numbers, a pixel each way at least, within its canvas, which is of finite sides of
    /// a pixel at least and given where there is a crop.
    ///
    /// # Errors
    /// It is not so (`out_of_range`, `photo_frame`).
    pub fn check(&self) -> Result<(), OpError> {
        let wrong = || OpError::OutOfRange {
            what: "photo_frame",
        };
        if !self.angle.is_finite() || self.angle.abs() > MOST_ANGLE || self.turns > 3 {
            return Err(wrong());
        }
        let Some(crop) = self.crop else {
            return Ok(());
        };
        let canvas = self.canvas.ok_or_else(wrong)?;
        let finite = [
            crop.x,
            crop.y,
            crop.width,
            crop.height,
            canvas.width,
            canvas.height,
        ]
        .iter()
        .all(|n| n.is_finite());
        let within = canvas.width >= 1.0
            && canvas.height >= 1.0
            && crop.x >= 0.0
            && crop.y >= 0.0
            && crop.width >= 1.0
            && crop.height >= 1.0
            && crop.x + crop.width <= canvas.width + CROP_SLACK
            && crop.y + crop.height <= canvas.height + CROP_SLACK;
        if finite && within {
            Ok(())
        } else {
            Err(wrong())
        }
    }

    /// The frame that it makes of a photo whose upright picture is `width` by `height`: its
    /// turns, flips and straightening, and its crop put on the canvas of that picture
    /// ([`crop_on`]).
    #[must_use]
    pub fn on(&self, width: u32, height: u32) -> Frame {
        let mut frame = Frame {
            crop: None,
            angle: self.angle,
            turns: self.turns,
            flip_horizontal: self.flip_horizontal,
            flip_vertical: self.flip_vertical,
        };
        if let (Some(crop), Some(canvas)) = (self.crop, self.canvas) {
            let size = frame.canvas(width, height);
            let mapped = crop_on(crop, canvas, size);
            frame.crop = Some(if self.angle != 0.0 && mapped != crop {
                fitted_crop(mapped, size, self.angle)
            } else {
                mapped
            });
        }
        frame
    }
}
// Project the box onto the two rotated axes and reduce it until all four corners fit.
fn fitted_crop(crop: Rect, (width, height): (f64, f64), angle: f64) -> Rect {
    let (sin, cos) = angle.to_radians().sin_cos();
    let x = crop.x + crop.width / 2.0;
    let y = crop.y + crop.height / 2.0;
    let fit = |x: f64, y: f64| {
        let mut factor = 1.0_f64;
        for (ax, ay, reach) in [(cos, sin, width / 2.0), (-sin, cos, height / 2.0)] {
            let offset = ((x - width / 2.0) * ax + (y - height / 2.0) * ay).abs();
            let radius = f64::midpoint(crop.width * ax.abs(), crop.height * ay.abs());
            factor = factor.min((reach - offset) / radius);
        }
        factor
    };
    let scale = fit(x, y);
    let (x, y, scale) = if scale * crop.width.min(crop.height) >= 1.0 {
        (x, y, scale)
    } else {
        (width / 2.0, height / 2.0, fit(width / 2.0, height / 2.0))
    };
    let width = (crop.width * scale).max(1.0);
    let height = (crop.height * scale).max(1.0);
    Rect {
        x: x - width / 2.0,
        y: y - height / 2.0,
        width,
        height,
    }
}

/// The crop `crop` of a canvas of the size `from` put on a canvas of `width` by `height`: itself
/// where the canvases are of one size; else of its own shape, its middle at the same share of the
/// canvas, as large as its share of the canvas along the side where that share is the smaller,
/// within the canvas and a pixel each way at least.
#[must_use]
pub fn crop_on(crop: Rect, from: Size, (width, height): (f64, f64)) -> Rect {
    if (from.width - width).abs() <= CROP_SLACK && (from.height - height).abs() <= CROP_SLACK {
        return crop;
    }
    let (across, down) = (width / from.width, height / from.height);
    let middle = (
        (crop.x + crop.width / 2.0) * across,
        (crop.y + crop.height / 2.0) * down,
    );
    let (mut wide, mut high) = (crop.width * across, crop.height * down);
    let shape = crop.width / crop.height;
    if wide / high > shape {
        wide = high * shape;
    } else {
        high = wide / shape;
    }
    let wide = wide.clamp(1.0, width.max(1.0));
    let high = high.clamp(1.0, height.max(1.0));
    Rect {
        x: (middle.0 - wide / 2.0).clamp(0.0, (width - wide).max(0.0)),
        y: (middle.1 - high / 2.0).clamp(0.0, (height - high).max(0.0)),
        width: wide,
        height: high,
    }
}

/// `given`, the nodes that go after the node of the Photo tab, in place of those of `grade`:
/// `given` itself where `grade` has no node of the Photo tab; else `given` after that node, which
/// takes the picture from the source and gives it to what the source gave it to in `given`.
#[must_use]
pub fn with_grade(grade: &Grade, given: &Grade) -> Grade {
    let Some(tab) = grade.photo_node() else {
        return given.clone();
    };
    let mut made = given.clone();
    for link in &mut made.links {
        if link.from == SOURCE && link.kind == Port::Rgb {
            tab.id.clone_into(&mut link.from);
        }
    }
    made.links.push(Link::rgb(SOURCE, tab.id.as_str()));
    made.nodes.insert(0, tab.clone());
    made.sort_links();
    made
}

/// The settings of a photo that are pasted onto others (see the module): each part that is
/// given, the others left as they are.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Its frame, with the size of its canvas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<CopiedFrame>,
    /// Sliders of the Photo tab, one at least.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basic: Option<BasicChange>,
    /// The nodes after the node of the Photo tab: a grade from the source to the output with no
    /// node of the Photo tab, no keys and no tracked window, of no node to take them away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<Grade>,
    /// The last preset applied, kept as it is given; or `null` to take it away.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[allow(clippy::option_option, reason = "left out and null are told apart")]
    pub preset: Option<Option<AppliedPreset>>,
    /// How its camera raw is developed, whole; or `null` for as its file says.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[allow(clippy::option_option, reason = "left out and null are told apart")]
    pub raw: Option<Option<CameraRaw>>,
    /// Its lens corrections, whole; or `null` for none.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[allow(clippy::option_option, reason = "left out and null are told apart")]
    pub lens: Option<Option<Lens>>,
    /// Its effects, whole; or `null` for none.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[allow(clippy::option_option, reason = "left out and null are told apart")]
    pub effects: Option<Option<Effects>>,
    /// The settings of its beauty layer; or `null` for none.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[allow(clippy::option_option, reason = "left out and null are told apart")]
    pub beauty: Option<Option<BeautyCopy>>,
    /// The settings of its reshape layer; or `null` for none.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[allow(clippy::option_option, reason = "left out and null are told apart")]
    pub reshape: Option<Option<ReshapeCopy>>,
    /// Its rating, from 0 to 5 stars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    /// Its flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<Flag>,
    /// Its colour label, or `null` for none.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[allow(clippy::option_option, reason = "left out and null are told apart")]
    pub label: Option<Option<Label>>,
    /// Its keywords, whole, in order; `[]` for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keywords: Option<Vec<String>>,
    /// Its title; empty for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Its caption; empty for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

impl Settings {
    /// Whether it gives no part.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self == &Settings::default()
    }

    /// Check it, the links of its grade and of the grade of its preset put in order first: one
    /// part at least; its frame ([`CopiedFrame::check`]); one slider at least, each within its
    /// bounds; a grade of nodes that a grade has, with no node of the Photo tab, no keys and no
    /// tracked window; a preset as a version keeps it; lens corrections, effects and the settings
    /// of a beauty and of a reshape layer within their bounds; a rating of 5 stars at most;
    /// keywords, a title and a caption as a photo has them.
    ///
    /// # Errors
    /// It gives no part, or no slider where it gives sliders (`out_of_range`, `settings`); a part
    /// is not as it is to be (`out_of_range`: `photo_frame`, the name of a slider, `photo_node`,
    /// `photo_keys`, `photo_tracking`, those of [`AppliedPreset::check`], `raw`, `lens`,
    /// `effects`, `beauty`, `reshape`, `rating`, `keywords`, `title`, `caption`; or as a grade
    /// refuses a node).
    pub fn check(&mut self) -> Result<(), OpError> {
        if self.is_empty() {
            return Err(OpError::OutOfRange { what: "settings" });
        }
        if let Some(frame) = &self.frame {
            frame.check()?;
        }
        if let Some(basic) = &self.basic {
            if basic.is_empty() {
                return Err(OpError::OutOfRange { what: "settings" });
            }
            basic.applied_to(&Basic::default()).check()?;
        }
        if let Some(grade) = &mut self.grade {
            grade.sort_links();
            grade.check()?;
            check_off_photos(grade)?;
            check_grade(grade)?;
        }
        if let Some(Some(preset)) = &mut self.preset {
            preset.look.sort_links();
            preset.check()?;
        }
        if let Some(Some(raw)) = &self.raw {
            if !raw.valid() {
                return Err(OpError::OutOfRange { what: "raw" });
            }
        }
        if let Some(Some(lens)) = &self.lens {
            lens.check()?;
        }
        if let Some(Some(effects)) = &self.effects {
            effects.check()?;
        }
        if let Some(Some(beauty)) = &self.beauty {
            Beauty::from_copy(beauty).check()?;
        }
        if let Some(Some(reshape)) = &self.reshape {
            Reshape::from_copy(reshape).check()?;
        }
        if self.rating.is_some_and(|rating| rating > MOST_STARS) {
            return Err(OpError::OutOfRange { what: "rating" });
        }
        if let Some(keywords) = &self.keywords {
            check_keywords(keywords)?;
        }
        if let Some(title) = &self.title {
            check_title(title)?;
        }
        if let Some(caption) = &self.caption {
            check_caption(caption)?;
        }
        Ok(())
    }
}

/// Read a field that may be `null` as well as left out: one that is there is read as `Some`.
#[allow(clippy::option_option, reason = "left out and null are told apart")]
fn nullable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grade::{Kind, Node, NodeKind, OUTPUT};

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_crop_goes_onto_a_canvas_of_its_size_as_it_is() {
        let crop = rect(100.25, 50.5, 3000.75, 2000.125);
        let from = Size {
            width: 6000.0,
            height: 4000.0,
        };
        assert_eq!(crop_on(crop, from, (6000.0, 4000.0)), crop);
    }

    #[test]
    fn a_crop_goes_onto_a_canvas_of_another_size_by_its_share_and_of_its_own_shape() {
        let from = Size {
            width: 6000.0,
            height: 4000.0,
        };
        // Half the size each way, of the same shape: half as large, where it was.
        let half = crop_on(rect(600.0, 400.0, 3000.0, 2000.0), from, (3000.0, 2000.0));
        assert_eq!(half, rect(300.0, 200.0, 1500.0, 1000.0));
        // Onto an upright canvas: of its own shape (3:2), as wide as its share allows, its
        // middle where it was.
        let upright = crop_on(rect(1500.0, 1000.0, 3000.0, 2000.0), from, (4000.0, 6000.0));
        assert!((upright.width / upright.height - 1.5).abs() < 1e-12);
        assert!((upright.width - 2000.0).abs() < 1e-9);
        assert!((upright.x + upright.width / 2.0 - 2000.0).abs() < 1e-9);
        assert!((upright.y + upright.height / 2.0 - 3000.0).abs() < 1e-9);
        // Within the canvas, a pixel each way at least.
        let tiny = crop_on(rect(5999.0, 0.0, 1.0, 4000.0), from, (60.0, 40.0));
        assert!(tiny.width >= 1.0 && tiny.height >= 1.0);
        assert!(tiny.x + tiny.width <= 60.0 && tiny.y + tiny.height <= 40.0);
        assert!(tiny.x >= 0.0 && tiny.y >= 0.0);
    }

    #[test]
    fn a_frame_copied_is_put_on_a_picture_with_its_turns_flips_and_angle() {
        let frame = Frame {
            crop: Some(rect(0.0, 0.0, 2000.0, 3000.0)),
            angle: -3.5,
            turns: 1,
            flip_horizontal: true,
            flip_vertical: false,
        };
        let copied = CopiedFrame::of(&frame, 6000, 4000);
        assert_eq!(
            copied.canvas,
            Some(Size {
                width: 4000.0,
                height: 6000.0
            })
        );
        copied.check().unwrap();
        assert_eq!(copied.on(6000, 4000), frame);
        let smaller = copied.on(3000, 2000);
        assert_eq!(smaller.turns, 1);
        assert_eq!(smaller.angle.to_bits(), (-3.5f64).to_bits());
        assert!(smaller.flip_horizontal);
        // The crop keeps its centre and aspect. Its corners must remain
        // within the straightened picture, touching at least one edge.
        let crop = smaller.crop.unwrap();
        assert!((crop.x + crop.width / 2.0 - 500.0).abs() < 1e-9);
        assert!((crop.y + crop.height / 2.0 - 750.0).abs() < 1e-9);
        assert!((crop.width / crop.height - 2.0 / 3.0).abs() < 1e-9);
        let (sin, cos) = smaller.angle.to_radians().sin_cos();
        let mut extent = 0.0_f64;
        for x in [crop.x, crop.x + crop.width] {
            for y in [crop.y, crop.y + crop.height] {
                let (dx, dy) = (x - 1000.0, y - 1500.0);
                extent = extent
                    .max((dx * cos + dy * sin).abs() / 1000.0)
                    .max((dy * cos - dx * sin).abs() / 1500.0);
            }
        }
        assert!((extent - 1.0).abs() < 1e-9, "{extent}");
        smaller.check(3000, 2000).unwrap();
        // The whole picture stays the whole picture.
        let whole = CopiedFrame::of(&Frame::default(), 6000, 4000);
        assert_eq!(whole.canvas, None);
        assert_eq!(whole.on(10, 20), Frame::default());
    }

    #[test]
    fn a_frame_copied_is_checked() {
        let good = CopiedFrame::of(
            &Frame {
                crop: Some(rect(10.0, 10.0, 100.0, 100.0)),
                ..Frame::default()
            },
            200,
            200,
        );
        good.check().unwrap();
        let wrong = OpError::OutOfRange {
            what: "photo_frame",
        };
        for broken in [
            CopiedFrame {
                canvas: None,
                ..good.clone()
            },
            CopiedFrame {
                angle: 46.0,
                ..good.clone()
            },
            CopiedFrame {
                turns: 4,
                ..good.clone()
            },
            CopiedFrame {
                crop: Some(rect(150.0, 0.0, 100.0, 100.0)),
                ..good.clone()
            },
            CopiedFrame {
                crop: Some(rect(0.0, 0.0, 0.5, 100.0)),
                ..good.clone()
            },
            CopiedFrame {
                canvas: Some(Size {
                    width: f64::NAN,
                    height: 200.0,
                }),
                ..good.clone()
            },
        ] {
            assert_eq!(broken.check(), Err(wrong.clone()), "{broken:?}");
        }
    }

    #[test]
    fn the_rest_of_a_grade_goes_after_the_node_of_the_photo_tab() {
        let mut tab = Node::new("n3", Kind::Photo);
        if let NodeKind::Photo(basic) = &mut tab.kind {
            basic.exposure = 0.5;
        }
        let photo = Grade {
            nodes: vec![tab.clone(), Node::corrector("n4")],
            links: vec![
                Link::rgb(SOURCE, "n3"),
                Link::rgb("n3", "n4"),
                Link::rgb("n4", OUTPUT),
            ],
        };
        let given = Grade {
            nodes: vec![Node::corrector("n9")],
            links: vec![Link::rgb(SOURCE, "n9"), Link::rgb("n9", OUTPUT)],
        };
        let made = with_grade(&photo, &given);
        let ids: Vec<&str> = made.nodes.iter().map(|node| node.id.as_str()).collect();
        assert_eq!(ids, ["n3", "n9"]);
        assert_eq!(made.nodes[0], tab);
        assert!(made.is_complete());
        crate::grade::check_photo_node(&made).unwrap();
        // Of no node: the node of the Photo tab alone.
        let alone = with_grade(&photo, &Grade::default());
        assert_eq!(alone.nodes, vec![tab]);
        assert!(alone.is_complete());
        // A grade with no node of the Photo tab takes the given one as it is.
        assert_eq!(with_grade(&given, &Grade::default()), Grade::default());
    }

    #[test]
    fn settings_are_read_as_they_are_written_and_checked() {
        let text = r#"{"preset": null, "label": null, "rating": 3, "basic": {"exposure": 0.5}}"#;
        let mut settings: Settings = serde_json::from_str(text).unwrap();
        assert_eq!(settings.preset, Some(None));
        assert_eq!(settings.label, Some(None));
        settings.check().unwrap();
        assert_eq!(
            serde_json::to_value(&settings).unwrap(),
            serde_json::json!({"basic": {"exposure": 0.5}, "preset": null, "rating": 3, "label": null})
        );
        let range = |what| Err(OpError::OutOfRange { what });
        assert_eq!(Settings::default().check(), range("settings"));
        let mut none = Settings {
            basic: Some(BasicChange::default()),
            ..Settings::default()
        };
        assert_eq!(none.check(), range("settings"));
        let mut stars = Settings {
            rating: Some(6),
            ..Settings::default()
        };
        assert_eq!(stars.check(), range("rating"));
        let mut twice = Settings {
            keywords: Some(vec!["a".into(), "a".into()]),
            ..Settings::default()
        };
        assert_eq!(twice.check(), range("keywords"));
        let mut tabbed = Settings {
            grade: Some(with_grade(
                &Grade {
                    nodes: vec![Node::new("n3", Kind::Photo)],
                    links: vec![Link::rgb(SOURCE, "n3"), Link::rgb("n3", OUTPUT)],
                },
                &Grade::default(),
            )),
            ..Settings::default()
        };
        assert_eq!(tabbed.check(), range("photo_node"));
        assert!(serde_json::from_str::<Settings>(r#"{"frame": {"angle": 0, "turns": 0, "flip_horizontal": false, "flip_vertical": false}}"#).is_err());
        assert!(serde_json::from_str::<Settings>(r#"{"stars": 3}"#).is_err());
    }
}

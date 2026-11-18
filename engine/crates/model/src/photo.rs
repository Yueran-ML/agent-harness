//! Photos and albums (schema 6), as the Photo page of `DaVinci Resolve` 21 keeps them: each photo
//! is a still of the media pool with looks of its own, and albums list photos in an order, as a
//! filmstrip shows them.
//!
//! A photo names its media, which is a still ([`crate::project::VideoFacts::still`]). It keeps
//! one look or more, its versions, of which one is current: what the Color page grades and what
//! the photo shows. A look is a grade, as a clip has one ([`crate::grade`]), and a frame: how
//! the photo is turned, flipped, straightened and cropped in its own pixels. A photo has a
//! rating of 0 to 5 stars, a flag (picked, rejected or none) and a colour label, or none.
//!
//! An album has a name and a list of photos, each once; a photo may be in any number of
//! albums, or in none. Taking a photo away from the project takes it out of every album.
//!
//! A photo has no frames of a clock as a clip has: the settings of the grades of its looks are
//! numbers, never keys, and none of its windows is tracked.

use serde::{Deserialize, Serialize};

use crate::grade::{Grade, NodeKind};
use crate::ops::OpError;
use crate::project::{present, Id, Media};

/// The most stars that a photo is rated.
pub const MOST_STARS: u8 = 5;

/// The most that a photo is straightened either way, in degrees.
pub const MOST_ANGLE: f64 = 45.0;

/// How far over the edge of the picture a crop may go, in pixels, as the sum of a place and a
/// size that a client works out in other units may come to.
pub const CROP_SLACK: f64 = 1e-6;

/// The name of the first version of a photo, as `DaVinci` names the first version of a grade.
pub const FIRST_VERSION: &str = "Version 1";

/// A photo: a still of the media pool, graded and framed by the current one of its looks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Photo {
    /// What it is known by: `p` and a number where the engine made it.
    pub id: Id,
    /// The media that it is of, a still.
    pub media: Id,
    /// Its versions, one at least: each a look of the photo, in the order that a version list
    /// shows them.
    pub versions: Vec<Look>,
    /// The place of its current version in `versions`, from 0: the look that it shows and that
    /// the Color page grades.
    pub version: usize,
    /// How many stars it is rated: from 0, unrated, to [`MOST_STARS`].
    pub rating: u8,
    /// Whether it is picked or rejected.
    pub flag: Flag,
    /// Its colour label, or none. It must be written, as `null` where there is none.
    #[serde(deserialize_with = "present")]
    pub label: Option<Label>,
}

impl Photo {
    /// A photo of `media` with one version, [`FIRST_VERSION`], whose look changes nothing:
    /// unrated, not flagged and with no label.
    #[must_use]
    pub fn new(id: impl Into<Id>, media: impl Into<Id>) -> Self {
        Self {
            id: id.into(),
            media: media.into(),
            versions: vec![Look::new(FIRST_VERSION)],
            version: 0,
            rating: 0,
            flag: Flag::None,
            label: None,
        }
    }

    /// Its current look, if `version` is the place of one.
    #[must_use]
    pub fn current(&self) -> Option<&Look> {
        self.versions.get(self.version)
    }

    /// Its current look, to be changed.
    pub fn current_mut(&mut self) -> Option<&mut Look> {
        self.versions.get_mut(self.version)
    }
}

/// A version of a photo: its name, its grade and its frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// The name that it is shown by: at most [`crate::grade::LONGEST_LABEL`] characters.
    pub name: String,
    /// Its grade, the graph of nodes that colours the photo, as that of a clip does. Its
    /// settings are numbers, not keys, and no window of it is tracked.
    pub grade: Grade,
    /// How the photo is framed in its own pixels.
    pub frame: Frame,
}

impl Look {
    /// A look named `name` that changes nothing: a grade with no node, and the whole picture.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            grade: Grade::default(),
            frame: Frame::default(),
        }
    }
}

/// How a photo is framed in the pixels of its media: turned by quarter turns, flipped,
/// straightened and cropped, in that order, as Lightroom and the Photo page of `DaVinci` frame a
/// photo.
///
/// 1. The picture is taken upright, as its media is shown (turned by the `rotation` of the
///    facts of its picture).
/// 2. It is turned clockwise by `turns` quarter turns: after one or three its width and its
///    height change places.
/// 3. It is flipped, left for right (`flip_horizontal`) and top for bottom (`flip_vertical`), as
///    it is seen once turned.
/// 4. It is straightened: turned clockwise by `angle` degrees about its middle, on a canvas of
///    the size of the turned picture. The corners that the turn brings into the canvas are
///    empty; nothing keeps the crop off them.
/// 5. It is cropped to `crop`, a rectangle of that canvas in its pixels, from its top left; or
///    to the whole canvas where there is none.
///
/// The photo is of the size of its crop, each side rounded to a whole pixel
/// ([`Frame::output_size`]). The crop is checked to lie within the canvas
/// ([`Frame::check`]); nothing else of it is, and the pixels are worked out where the photo is
/// drawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    /// The rectangle of the turned, flipped and straightened picture that is kept, in its
    /// pixels; or none, written `null`, for the whole of it. It must be written.
    #[serde(deserialize_with = "present")]
    pub crop: Option<Rect>,
    /// How far the picture is straightened clockwise, in degrees: from -[`MOST_ANGLE`] to
    /// [`MOST_ANGLE`].
    pub angle: f64,
    /// How many quarter turns clockwise the picture is turned: from 0 to 3.
    pub turns: u8,
    /// Whether it is flipped left for right, as it is seen once turned.
    pub flip_horizontal: bool,
    /// Whether it is flipped top for bottom, as it is seen once turned.
    pub flip_vertical: bool,
}

impl Default for Frame {
    /// The whole picture, upright, not flipped and not straightened.
    fn default() -> Self {
        Self {
            crop: None,
            angle: 0.0,
            turns: 0,
            flip_horizontal: false,
            flip_vertical: false,
        }
    }
}

/// A rectangle, in pixels from the top left of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    /// How far its left side is from the left of the picture.
    pub x: f64,
    /// How far its top is from the top of the picture.
    pub y: f64,
    /// How wide it is.
    pub width: f64,
    /// How high it is.
    pub height: f64,
}

impl Frame {
    /// The size of the canvas that the crop is a rectangle of: the upright picture of
    /// `width` by `height` pixels, turned by the quarter turns.
    #[must_use]
    pub fn canvas(&self, width: u32, height: u32) -> (f64, f64) {
        let (width, height) = (f64::from(width), f64::from(height));
        if self.turns % 2 == 1 {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// The rectangle of the canvas that is kept: the crop, or the whole canvas.
    #[must_use]
    pub fn kept(&self, width: u32, height: u32) -> Rect {
        self.crop.unwrap_or_else(|| {
            let (width, height) = self.canvas(width, height);
            Rect {
                x: 0.0,
                y: 0.0,
                width,
                height,
            }
        })
    }

    /// The size of the photo, in whole pixels, of an upright picture of `width` by `height`:
    /// that of its crop, each side rounded to the nearest pixel, and 1 at least.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a crop that is checked is from 1 to the side of a picture, a u32"
    )]
    pub fn output_size(&self, width: u32, height: u32) -> (u32, u32) {
        let kept = self.kept(width, height);
        let side = |length: f64| length.round().max(1.0) as u32;
        (side(kept.width), side(kept.height))
    }

    /// Check the frame of a picture of `width` by `height` pixels, upright: a straightening
    /// from -45 to 45 degrees, from 0 to 3 quarter turns, and a crop of finite numbers, one
    /// pixel each way at least, within the canvas (within [`CROP_SLACK`] of its edges).
    ///
    /// # Errors
    /// It is not so (`out_of_range`, `photo_frame`).
    pub fn check(&self, width: u32, height: u32) -> Result<(), OpError> {
        let wrong = || OpError::OutOfRange {
            what: "photo_frame",
        };
        if !self.angle.is_finite() || self.angle.abs() > MOST_ANGLE || self.turns > 3 {
            return Err(wrong());
        }
        let Some(crop) = self.crop else {
            return Ok(());
        };
        let (canvas_width, canvas_height) = self.canvas(width, height);
        let finite = [crop.x, crop.y, crop.width, crop.height]
            .iter()
            .all(|n| n.is_finite());
        let within = crop.x >= 0.0
            && crop.y >= 0.0
            && crop.width >= 1.0
            && crop.height >= 1.0
            && crop.x + crop.width <= canvas_width + CROP_SLACK
            && crop.y + crop.height <= canvas_height + CROP_SLACK;
        if finite && within {
            Ok(())
        } else {
            Err(wrong())
        }
    }
}

/// Whether a photo is picked or rejected, as Lightroom flags a photo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flag {
    /// Neither.
    #[default]
    None,
    /// Picked.
    Pick,
    /// Rejected.
    Reject,
}

/// A colour label: one of the sixteen clip colours of `DaVinci Resolve`, Orange to Chocolate
/// (Timeline > Select Clips By Clip Color, Reference Manual 20, p. 756), written in lowercase.
/// The project gives clips no colour of this set, so photos have it of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Label {
    /// Orange.
    Orange,
    /// Apricot.
    Apricot,
    /// Yellow.
    Yellow,
    /// Lime.
    Lime,
    /// Olive.
    Olive,
    /// Green.
    Green,
    /// Teal.
    Teal,
    /// Navy.
    Navy,
    /// Blue.
    Blue,
    /// Purple.
    Purple,
    /// Violet.
    Violet,
    /// Pink.
    Pink,
    /// Tan.
    Tan,
    /// Beige.
    Beige,
    /// Brown.
    Brown,
    /// Chocolate.
    Chocolate,
}

impl Label {
    /// Every label, in the order of the menu.
    pub const ALL: [Label; 16] = [
        Label::Orange,
        Label::Apricot,
        Label::Yellow,
        Label::Lime,
        Label::Olive,
        Label::Green,
        Label::Teal,
        Label::Navy,
        Label::Blue,
        Label::Purple,
        Label::Violet,
        Label::Pink,
        Label::Tan,
        Label::Beige,
        Label::Brown,
        Label::Chocolate,
    ];
}

/// An album: a name, and photos in the order that a filmstrip shows them, each once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Album {
    /// What it is known by: `l` and a number where the engine made it.
    pub id: Id,
    /// The name that it is shown by: at most [`crate::grade::LONGEST_LABEL`] characters.
    pub name: String,
    /// Its photos, by their ids, each once.
    pub photos: Vec<Id>,
}

impl Album {
    /// An album named `name` with no photo.
    #[must_use]
    pub fn new(id: impl Into<Id>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            photos: vec![],
        }
    }
}

/// The size of the picture of media as it is shown upright, if it is a still: its width and
/// its height, changed places where it is turned by a quarter turn.
#[must_use]
pub fn upright_still(media: &Media) -> Option<(u32, u32)> {
    let video = media.facts.video.as_ref().filter(|video| video.still)?;
    Some(if video.rotation.rem_euclid(180) == 90 {
        (video.height, video.width)
    } else {
        (video.width, video.height)
    })
}

/// Check the grade of a look of a photo, which has no frames: no setting of it has keys, and no
/// window of it is tracked.
///
/// # Errors
/// A setting has keys (`out_of_range`, `photo_keys`), or a window is tracked (`out_of_range`,
/// `photo_tracking`).
pub fn check_grade(grade: &Grade) -> Result<(), OpError> {
    if grade.has_keys() {
        return Err(OpError::OutOfRange { what: "photo_keys" });
    }
    let tracked = grade.nodes.iter().any(|node| match &node.kind {
        NodeKind::Corrector(corrector) => corrector.windows.iter().any(|w| w.tracking.is_some()),
        _ => false,
    });
    if tracked {
        return Err(OpError::OutOfRange {
            what: "photo_tracking",
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cropped(x: f64, y: f64, width: f64, height: f64) -> Frame {
        Frame {
            crop: Some(Rect {
                x,
                y,
                width,
                height,
            }),
            ..Frame::default()
        }
    }

    #[test]
    fn a_photo_is_written_with_the_names_that_other_languages_read() {
        let mut photo = Photo::new("p1", "m2");
        photo.label = Some(Label::Chocolate);
        photo.flag = Flag::Reject;
        photo.rating = 4;
        photo.versions[0].frame = cropped(1.0, 2.0, 30.0, 40.0);
        let written = serde_json::to_value(&photo).unwrap();
        assert_eq!(
            written,
            serde_json::json!({
                "id": "p1",
                "media": "m2",
                "versions": [{
                    "name": "Version 1",
                    "grade": { "nodes": [], "links": [{ "from": "source", "to": "output", "kind": "rgb", "input": 0 }] },
                    "frame": {
                        "crop": { "x": 1.0, "y": 2.0, "width": 30.0, "height": 40.0 },
                        "angle": 0.0,
                        "turns": 0,
                        "flip_horizontal": false,
                        "flip_vertical": false,
                    },
                }],
                "version": 0,
                "rating": 4,
                "flag": "reject",
                "label": "chocolate",
            })
        );
        assert_eq!(serde_json::from_value::<Photo>(written).unwrap(), photo);
    }

    #[test]
    fn a_label_and_a_crop_that_are_none_are_written_as_null_and_must_be() {
        let photo = Photo::new("p1", "m1");
        let mut written = serde_json::to_value(&photo).unwrap();
        assert_eq!(written["label"], serde_json::Value::Null);
        assert_eq!(
            written["versions"][0]["frame"]["crop"],
            serde_json::Value::Null
        );
        written.as_object_mut().unwrap().remove("label");
        let error = serde_json::from_value::<Photo>(written).unwrap_err();
        assert!(error.to_string().contains("label"), "{error}");
        let mut frame = serde_json::to_value(Frame::default()).unwrap();
        frame.as_object_mut().unwrap().remove("crop");
        let error = serde_json::from_value::<Frame>(frame).unwrap_err();
        assert!(error.to_string().contains("crop"), "{error}");
    }

    #[test]
    fn every_label_is_written_as_its_name_in_lowercase() {
        let names: Vec<String> = Label::ALL
            .iter()
            .map(|label| {
                serde_json::to_value(label)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(names.first().map(String::as_str), Some("orange"));
        assert_eq!(names.last().map(String::as_str), Some("chocolate"));
        assert!(names
            .iter()
            .all(|name| name.chars().all(|c| c.is_ascii_lowercase())));
        assert_eq!(serde_json::to_value(Flag::Pick).unwrap(), "pick");
        assert_eq!(serde_json::to_value(Flag::None).unwrap(), "none");
    }

    #[test]
    fn the_canvas_is_the_picture_turned_and_the_photo_is_of_the_size_of_its_crop() {
        let mut frame = Frame::default();
        assert_eq!(frame.canvas(6000, 4000), (6000.0, 4000.0));
        assert_eq!(frame.output_size(6000, 4000), (6000, 4000));
        for (turns, canvas) in [
            (1, (4000.0, 6000.0)),
            (2, (6000.0, 4000.0)),
            (3, (4000.0, 6000.0)),
        ] {
            frame.turns = turns;
            assert_eq!(frame.canvas(6000, 4000), canvas, "{turns}");
        }
        frame.crop = Some(Rect {
            x: 10.25,
            y: 0.0,
            width: 1999.5,
            height: 0.4,
        });
        // Rounded to the nearest pixel, and one at least.
        assert_eq!(frame.output_size(6000, 4000), (2000, 1));
    }

    #[test]
    fn a_crop_lies_within_the_picture_as_it_is_turned() {
        // A picture of 300 by 200, upright.
        assert!(cropped(0.0, 0.0, 300.0, 200.0).check(300, 200).is_ok());
        assert!(cropped(100.0, 50.0, 200.0, 150.0).check(300, 200).is_ok());
        // Within a millionth of a pixel of the edge, as a sum worked out in shares comes to.
        assert!(cropped(0.1 * 300.0, 0.0, 0.9 * 300.0, 200.0)
            .check(300, 200)
            .is_ok());
        let refused = |frame: &Frame| frame.check(300, 200).unwrap_err();
        let photo_frame = OpError::OutOfRange {
            what: "photo_frame",
        };
        for wrong in [
            cropped(0.0, 0.0, 300.5, 200.0),
            cropped(0.0, 0.0, 300.0, 200.001),
            cropped(-0.5, 0.0, 10.0, 10.0),
            cropped(0.0, -0.5, 10.0, 10.0),
            cropped(0.0, 0.0, 0.5, 10.0),
            cropped(0.0, 0.0, 10.0, 0.0),
            cropped(f64::NAN, 0.0, 10.0, 10.0),
            cropped(0.0, 0.0, f64::INFINITY, 10.0),
        ] {
            assert_eq!(refused(&wrong), photo_frame, "{wrong:?}");
        }
        // Turned a quarter, the picture is 200 wide and 300 high.
        let mut turned = cropped(0.0, 0.0, 200.0, 300.0);
        turned.turns = 1;
        assert!(turned.check(300, 200).is_ok());
        turned.turns = 2;
        assert_eq!(refused(&turned), photo_frame);
        turned.turns = 3;
        assert!(turned.check(300, 200).is_ok());
        turned.turns = 4;
        assert_eq!(refused(&turned), photo_frame);
    }

    #[test]
    fn a_photo_is_straightened_from_minus_45_to_45_degrees_and_its_corners_may_be_empty() {
        // The whole canvas is kept, its corners empty once it is straightened.
        let mut frame = cropped(0.0, 0.0, 300.0, 200.0);
        for angle in [-45.0, -0.001, 12.5, 45.0] {
            frame.angle = angle;
            assert!(frame.check(300, 200).is_ok(), "{angle}");
        }
        for angle in [-45.001, 46.0, f64::NAN, f64::INFINITY] {
            frame.angle = angle;
            assert!(frame.check(300, 200).is_err(), "{angle}");
        }
        frame.flip_horizontal = true;
        frame.flip_vertical = true;
        frame.angle = 0.0;
        assert!(frame.check(300, 200).is_ok());
    }

    #[test]
    fn the_upright_size_of_a_still_is_turned_with_its_media() {
        let mut media = crate::Project::sample().media[0].clone();
        assert_eq!(
            upright_still(&media),
            None,
            "a picture that lasts is no still"
        );
        let video = media.facts.video.as_mut().unwrap();
        video.still = true;
        assert_eq!(upright_still(&media), Some((1920, 1080)));
        for (rotation, size) in [(90, (1080, 1920)), (180, (1920, 1080)), (270, (1080, 1920))] {
            media.facts.video.as_mut().unwrap().rotation = rotation;
            assert_eq!(upright_still(&media), Some(size), "{rotation}");
        }
        media.facts.video = None;
        assert_eq!(upright_still(&media), None);
    }
}

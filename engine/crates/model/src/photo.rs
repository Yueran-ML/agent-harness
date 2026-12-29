//! Photos and albums (schema 6), as the Photo page of `DaVinci Resolve` 21 keeps them: each photo
//! is a still of the media pool with looks of its own, and albums list photos in an order, as a
//! filmstrip shows them.
//!
//! A photo names its media, which is a still ([`crate::project::VideoFacts::still`]), and, for a
//! live photo, the video that plays as its live part. It keeps one look or more, its versions,
//! of which one is current: what the Color page grades and what the photo shows. A look is a
//! grade, as a clip has one ([`crate::grade`]), and a frame: how the photo is turned, flipped,
//! straightened and cropped in its own pixels. A look may start from another still than the
//! photo's own, and play another live video: Apple's render of an edit is a version of its own
//! so, and so is the JPEG of a pair of RAW and JPEG. A photo has a rating of 0 to 5 stars, a flag
//! (picked, rejected or none) and a colour label, or none; and what a person writes of it:
//! keywords, a title and a caption, and when and where it was taken, set by hand over what its
//! file says, as Apple Photos lets them be put right.
//!
//! An album has a name and a list of photos, each once; a photo may be in any number of
//! albums, or in none. Taking a photo away from the project takes it out of every album. An
//! album may be inside another (its `parent`), as the folders of Apple Photos hold albums, to
//! at most [`MOST_ALBUM_DEPTH`] levels; one may hold photos and albums both. The albums of a
//! project are listed in the order of their tree: each album before the albums inside it, and
//! those right after it, before the next album beside it (see [`order_albums`]).
//!
//! A photo has no frames of a clock as a clip has: the settings of the grades of its looks are
//! numbers, never keys, and none of its windows is tracked.
//!
//! The grade of a look may have the node of the Photo tab ([`crate::grade::basic`]): the basic
//! sliders of the Photo page (Temperature to Saturation, as Lightroom's Basic panel has them),
//! which `DaVinci Resolve` 21 puts on the first node of a photo. It is made the first time a slider
//! is moved (the edit `set_photo_basic`), so that a photo that nobody adjusted has a grade of no
//! node, as a new one has; it is kept first, and a copy of the look (a version added as a copy, a
//! grade copied from another photo) keeps it first.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::grade::{Grade, NodeKind};
use crate::ops::OpError;
use crate::photo_preset::AppliedPreset;
use crate::project::{present, Id, Media};
use crate::raw::CameraRaw;

/// The most stars that a photo is rated.
pub const MOST_STARS: u8 = 5;

/// The most that a photo is straightened either way, in degrees.
pub const MOST_ANGLE: f64 = 45.0;

/// How far over the edge of the picture a crop may go, in pixels, as the sum of a place and a
/// size that a client works out in other units may come to.
pub const CROP_SLACK: f64 = 1e-6;

/// The name of the first version of a photo, as `DaVinci` names the first version of a grade.
pub const FIRST_VERSION: &str = "Version 1";

/// The most levels of albums inside one another: an album at the top is at level 1.
pub const MOST_ALBUM_DEPTH: usize = 16;

/// The most keywords of a photo.
pub const MOST_KEYWORDS: usize = 1000;

/// The most characters of a keyword.
pub const LONGEST_KEYWORD: usize = 255;

/// The most characters of the title of a photo.
pub const LONGEST_TITLE: usize = 1000;

/// The most characters of the caption of a photo.
pub const LONGEST_CAPTION: usize = 10_000;

/// The earliest time that a photo is taken at, in seconds of UTC since the start of 1970: the
/// start of the year 1.
pub const EARLIEST_TIME: i64 = -62_135_596_800;

/// The latest time that a photo is taken at: the last second of the year 9999.
pub const LATEST_TIME: i64 = 253_402_300_799;

/// The most minutes that the clock of a place is off UTC either way: 18 hours.
pub const MOST_OFFSET: i32 = 18 * 60;

/// The most metres that a place is above or below the level of the sea.
pub const MOST_ALTITUDE: f64 = 1_000_000.0;

/// A photo: a still of the media pool, graded and framed by the current one of its looks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Photo {
    /// What it is known by: `p` and a number where the engine made it.
    pub id: Id,
    /// The media that it is of, a still.
    pub media: Id,
    /// The video that plays as the live part of a live photo: media whose picture moves, not a
    /// still. A version may play another ([`Look::live_video`]). It is written only where it is
    /// there, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_video: Option<Id>,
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
    /// Its keywords, in their order, each once: at most [`MOST_KEYWORDS`], each of 1 to
    /// [`LONGEST_KEYWORD`] characters, compared as they are written (an import puts them in
    /// Unicode's form NFC). Written only where there is one, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    /// Its title: at most [`LONGEST_TITLE`] characters, none where it is empty. Written only
    /// where there is one, and may be left out, as none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Its caption: at most [`LONGEST_CAPTION`] characters, none where it is empty. Written only
    /// where there is one, and may be left out, as none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
    /// When it was taken, set by hand, in place of what its file says; none for that. Written
    /// only where it is there, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<Taken>,
    /// Where it was taken, set by hand, in place of what its file says; none for that. Written
    /// only where it is there, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Location>,
}

impl Photo {
    /// A photo of `media` with one version, [`FIRST_VERSION`], whose look changes nothing:
    /// unrated, not flagged and with no label.
    #[must_use]
    pub fn new(id: impl Into<Id>, media: impl Into<Id>) -> Self {
        Self {
            id: id.into(),
            media: media.into(),
            live_video: None,
            versions: vec![Look::new(FIRST_VERSION)],
            version: 0,
            rating: 0,
            flag: Flag::None,
            label: None,
            keywords: vec![],
            title: String::new(),
            caption: String::new(),
            time: None,
            place: None,
        }
    }

    /// Check what is written of it: its keywords, its title, its caption, and when and where it
    /// was taken.
    ///
    /// # Errors
    /// One of them is not within its bounds (`out_of_range`, `keywords`, `title`, `caption`,
    /// `photo_time` or `photo_place`).
    pub fn check_details(&self) -> Result<(), OpError> {
        check_keywords(&self.keywords)?;
        check_title(&self.title)?;
        check_caption(&self.caption)?;
        if let Some(time) = &self.time {
            time.check()?;
        }
        if let Some(place) = &self.place {
            place.check()?;
        }
        Ok(())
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

/// A version of a photo: its name, the still that it starts from where it is not the photo's
/// own, its grade, its frame, and the live video that it plays where it is not the photo's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// The name that it is shown by: at most [`crate::grade::LONGEST_LABEL`] characters.
    pub name: String,
    /// The media that it starts from in place of the photo's own, a still: Apple's render of an
    /// edit, or the JPEG of a pair of RAW and JPEG. Its grade and its frame work on that
    /// picture. Written only where it is there, and may be left out, as the photo's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<Id>,
    /// Its grade, the graph of nodes that colours the photo, as that of a clip does. Its
    /// settings are numbers, not keys, and no window of it is tracked.
    pub grade: Grade,
    /// How the photo is framed in the pixels of the picture that it starts from.
    pub frame: Frame,
    /// The video that it plays as the live part in place of the photo's, media whose picture
    /// moves: Apple's render of the edit of a live photo goes with the render of its picture.
    /// Written only where it is there, and may be left out, as the photo's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_video: Option<Id>,
    /// The last preset of the Photo page applied to it, kept so that its amount can be moved
    /// again ([`crate::photo_preset`]). Written only where there is one, and may be left out, as
    /// none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<AppliedPreset>,
    /// How the camera raw that it starts from is developed, where that picture is camera raw
    /// (`clavilux_media::raw_still`): settings by the ids of the settings of that source, as a
    /// clip's are ([`crate::raw`]), each one that is not there developed as the file says. Each
    /// version has its own, as the Raw tab of the Photo page sets them; a copy of the look keeps
    /// them. Written only where something is set, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<CameraRaw>,
    /// Its lens corrections and the Transform of its perspective ([`crate::lens`]), done to the
    /// picture that it starts from before its frame. Written only where they are set, and may be
    /// left out, as none: the picture as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<crate::lens::Lens>,
    /// Its layers, from the bottom (just above the picture that it starts from) to the top
    /// ([`crate::layers`]): none, and then not written, for a version without layers; else
    /// exactly one of them is the grade layer, where its grade is done.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<crate::layers::Layer>,
    /// What is selected of its picture ([`crate::layers::Selection`]), or none. Written only where
    /// there is something, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<crate::layers::Selection>,
    /// Its effects and its detail ([`crate::photo_effects`]), or none. Written only where they are
    /// set, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<crate::photo_effects::Effects>,
    /// Whether its picture holds pixels that a generative model made (as the version that Super
    /// Resolution makes does); false, and not written, unless set. A copy of the look keeps it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub generated: bool,
}

impl Look {
    /// A look named `name` of the photo's own picture that changes nothing: a grade with no
    /// node, the whole picture, and no layer, selection or effect.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            media: None,
            grade: Grade::default(),
            frame: Frame::default(),
            live_video: None,
            preset: None,
            raw: None,
            lens: None,
            layers: vec![],
            selection: None,
            effects: None,
            generated: false,
        }
    }
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

/// When a photo was taken: a second of UTC, and how far the clock of the place was off UTC,
/// where that is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Taken {
    /// Seconds since the start of 1970 in UTC, as Unix counts them (leap seconds left out):
    /// from [`EARLIEST_TIME`] to [`LATEST_TIME`].
    pub utc: i64,
    /// Minutes east of UTC of the clock of the place (60 for UTC+01:00), from -[`MOST_OFFSET`]
    /// to [`MOST_OFFSET`]; or none where it is not known. Written only where it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<i32>,
}

impl Taken {
    /// Check that it is within its bounds.
    ///
    /// # Errors
    /// It is not (`out_of_range`, `photo_time`).
    pub fn check(&self) -> Result<(), OpError> {
        let offset = self.offset.unwrap_or(0);
        if (EARLIEST_TIME..=LATEST_TIME).contains(&self.utc)
            && (-MOST_OFFSET..=MOST_OFFSET).contains(&offset)
        {
            Ok(())
        } else {
            Err(OpError::OutOfRange { what: "photo_time" })
        }
    }
}

/// Where a photo was taken, on the WGS 84 ellipsoid as GPS gives it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Location {
    /// Degrees north, from -90 to 90.
    pub latitude: f64,
    /// Degrees east, from -180 to 180.
    pub longitude: f64,
    /// Metres above the level of the sea (below it where it is less than 0), at most
    /// [`MOST_ALTITUDE`] either way; or none where it is not known. Written only where it is
    /// there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub altitude: Option<f64>,
}

impl Location {
    /// Check that it is within its bounds.
    ///
    /// # Errors
    /// It is not, or not of finite numbers (`out_of_range`, `photo_place`).
    pub fn check(&self) -> Result<(), OpError> {
        let within = |value: f64, most: f64| value.is_finite() && value.abs() <= most;
        if within(self.latitude, 90.0)
            && within(self.longitude, 180.0)
            && self
                .altitude
                .is_none_or(|altitude| within(altitude, MOST_ALTITUDE))
        {
            Ok(())
        } else {
            Err(OpError::OutOfRange {
                what: "photo_place",
            })
        }
    }
}

/// Check the keywords of a photo: at most [`MOST_KEYWORDS`], each of 1 to [`LONGEST_KEYWORD`]
/// characters, none twice.
///
/// # Errors
/// They are not so (`out_of_range`, `keywords`).
pub fn check_keywords(keywords: &[String]) -> Result<(), OpError> {
    let mut seen = HashSet::new();
    let fits = keywords.len() <= MOST_KEYWORDS
        && keywords.iter().all(|keyword| {
            (1..=LONGEST_KEYWORD).contains(&keyword.chars().count()) && seen.insert(keyword)
        });
    if fits {
        Ok(())
    } else {
        Err(OpError::OutOfRange { what: "keywords" })
    }
}

/// Check the title of a photo: at most [`LONGEST_TITLE`] characters.
///
/// # Errors
/// It is longer (`out_of_range`, `title`).
pub fn check_title(title: &str) -> Result<(), OpError> {
    if title.chars().count() <= LONGEST_TITLE {
        Ok(())
    } else {
        Err(OpError::OutOfRange { what: "title" })
    }
}

/// Check the caption of a photo: at most [`LONGEST_CAPTION`] characters.
///
/// # Errors
/// It is longer (`out_of_range`, `caption`).
pub fn check_caption(caption: &str) -> Result<(), OpError> {
    if caption.chars().count() <= LONGEST_CAPTION {
        Ok(())
    } else {
        Err(OpError::OutOfRange { what: "caption" })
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

/// An album: a name, the album that it is in, if any, and photos in the order that a filmstrip
/// shows them, each once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Album {
    /// What it is known by: `l` and a number where the engine made it.
    pub id: Id,
    /// The name that it is shown by: at most [`crate::grade::LONGEST_LABEL`] characters.
    pub name: String,
    /// The album that it is inside, or none for the top level. It is written only where it is
    /// there, and may be left out or `null`, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Id>,
    /// Its photos, by their ids, each once.
    pub photos: Vec<Id>,
}

impl Album {
    /// An album named `name` at the top level, with no photo.
    #[must_use]
    pub fn new(id: impl Into<Id>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            parent: None,
            photos: vec![],
        }
    }
}

/// Put albums in the order of their tree, keeping the order of the albums beside one another:
/// each album, then the albums inside it in this way, then the next album beside it, from the
/// first album at the top level. An album whose parent is not among them is taken to be at the
/// top level, and one that is in a loop of parents comes last, as it was: a project of such is
/// refused all the same (see [`check_album_place`]).
///
/// # Panics
/// Never: every place that it takes is one of `albums`.
pub fn order_albums(albums: &mut Vec<Album>) {
    let order = {
        let ids: HashSet<&str> = albums.iter().map(|a| a.id.as_str()).collect();
        let mut inside: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut tops = vec![];
        for (at, album) in albums.iter().enumerate() {
            match album.parent.as_deref() {
                Some(parent) if ids.contains(parent) => inside.entry(parent).or_default().push(at),
                _ => tops.push(at),
            }
        }
        let mut seen = vec![false; albums.len()];
        let mut order = Vec::with_capacity(albums.len());
        let mut stack: Vec<usize> = tops.into_iter().rev().collect();
        while let Some(at) = stack.pop() {
            if std::mem::replace(&mut seen[at], true) {
                continue;
            }
            order.push(at);
            if let Some(below) = inside.get(albums[at].id.as_str()) {
                stack.extend(below.iter().rev());
            }
        }
        order.extend((0..albums.len()).filter(|&at| !seen[at]));
        order
    };
    if order.iter().enumerate().all(|(place, &at)| place == at) {
        return;
    }
    let mut taken: Vec<Option<Album>> = std::mem::take(albums).into_iter().map(Some).collect();
    *albums = order
        .into_iter()
        .map(|at| taken[at].take().expect("each album is put once"))
        .collect();
}

/// The level of the album `id` among `albums`: 1 for one at the top level, one more for each
/// album that it is inside. None where it is not there, or a parent of it is not, or it is in
/// a loop of parents.
#[must_use]
pub fn album_depth(albums: &[Album], id: &str) -> Option<usize> {
    let mut depth = 0;
    let mut at = Some(id);
    while let Some(id) = at {
        depth += 1;
        if depth > albums.len() {
            return None;
        }
        at = albums.iter().find(|a| a.id == id)?.parent.as_deref();
    }
    Some(depth)
}

/// The end of the albums inside the album at `at` of `albums`, which are in the order of their
/// tree: they are right after it, and end where an album that is not inside it is.
#[must_use]
pub fn album_subtree_end(albums: &[Album], at: usize) -> usize {
    let mut inside: HashSet<&str> = HashSet::from([albums[at].id.as_str()]);
    let mut end = at + 1;
    while let Some(next) = albums.get(end) {
        match next.parent.as_deref() {
            Some(parent) if inside.contains(parent) => {
                inside.insert(next.id.as_str());
                end += 1;
            }
            _ => break,
        }
    }
    end
}

/// The place of the album at `at` of `albums` among the albums beside it, those of its parent:
/// how many of them are before it.
#[must_use]
pub fn album_sibling_index(albums: &[Album], at: usize) -> usize {
    let parent = &albums[at].parent;
    albums[..at].iter().filter(|a| a.parent == *parent).count()
}

/// Check where an album of `albums` is: its parent is one of them, it is not inside itself, and
/// it is at most [`MOST_ALBUM_DEPTH`] levels down.
///
/// # Errors
/// Its parent or one above it is not there (`missing`, `album`), it is inside itself
/// (`out_of_range`, `album_cycle`), or it is too deep (`out_of_range`, `album_depth`).
pub fn check_album_place(albums: &[Album], album: &Album) -> Result<(), OpError> {
    let mut seen = HashSet::from([album.id.as_str()]);
    let mut depth = 1;
    let mut parent = album.parent.as_deref();
    while let Some(id) = parent {
        if !seen.insert(id) {
            return Err(OpError::OutOfRange {
                what: "album_cycle",
            });
        }
        let up = albums
            .iter()
            .find(|a| a.id == id)
            .ok_or_else(|| OpError::Missing {
                what: "album",
                id: id.into(),
            })?;
        depth += 1;
        parent = up.parent.as_deref();
    }
    if depth > MOST_ALBUM_DEPTH {
        return Err(OpError::OutOfRange {
            what: "album_depth",
        });
    }
    Ok(())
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
/// window of it is tracked; and its node of the Photo tab, where it has one, is its first node,
/// once, fed by the source alone ([`crate::grade::check_photo_node`]).
///
/// # Errors
/// A setting has keys (`out_of_range`, `photo_keys`), a window is tracked (`out_of_range`,
/// `photo_tracking`), or the node of the Photo tab is not where it is to be (`out_of_range`,
/// `photo_node_place`).
pub fn check_grade(grade: &Grade) -> Result<(), OpError> {
    crate::grade::check_photo_node(grade)?;
    // A clip-only mask or plate has frame references of its own. Report the
    // unsupported effect before testing for ordinary animated settings.
    crate::grade::ai::check_none(grade, "photo")?;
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
    fn what_is_written_of_a_photo_is_left_out_where_it_is_none_and_read_back() {
        let mut photo = Photo::new("p1", "m2");
        let bare = serde_json::to_value(&photo).unwrap();
        for field in [
            "live_video",
            "keywords",
            "title",
            "caption",
            "time",
            "place",
        ] {
            assert!(bare.get(field).is_none(), "{field}");
        }
        assert!(bare["versions"][0].get("media").is_none());
        assert!(bare["versions"][0].get("live_video").is_none());
        photo.live_video = Some("m3".into());
        photo.keywords = vec!["Paris".into(), "人物/Ada".into()];
        photo.title = "Tower".into();
        photo.caption = "From the river".into();
        photo.time = Some(Taken {
            utc: 1_700_000_000,
            offset: Some(60),
        });
        photo.place = Some(Location {
            latitude: 48.858,
            longitude: 2.294,
            altitude: None,
        });
        photo.versions.push(Look {
            media: Some("m4".into()),
            live_video: Some("m5".into()),
            ..Look::new("Apple edit")
        });
        let written = serde_json::to_value(&photo).unwrap();
        assert_eq!(written["live_video"], "m3");
        assert_eq!(
            written["keywords"],
            serde_json::json!(["Paris", "人物/Ada"])
        );
        assert_eq!(
            written["time"],
            serde_json::json!({"utc": 1_700_000_000, "offset": 60})
        );
        assert_eq!(
            written["place"],
            serde_json::json!({"latitude": 48.858, "longitude": 2.294})
        );
        assert_eq!(written["versions"][1]["media"], "m4");
        assert_eq!(written["versions"][1]["live_video"], "m5");
        assert_eq!(serde_json::from_value::<Photo>(written).unwrap(), photo);
        assert_eq!(photo.check_details(), Ok(()));
    }

    #[test]
    fn keywords_titles_captions_times_and_places_are_held_to_their_bounds() {
        let range = |what| Err(OpError::OutOfRange { what });
        let words = |list: &[&str]| list.iter().map(|&w| w.to_owned()).collect::<Vec<_>>();
        assert_eq!(check_keywords(&words(&["a", "b"])), Ok(()));
        assert_eq!(check_keywords(&words(&["a", "a"])), range("keywords"));
        assert_eq!(check_keywords(&words(&[""])), range("keywords"));
        assert_eq!(check_keywords(&["é".repeat(LONGEST_KEYWORD)]), Ok(()));
        assert_eq!(
            check_keywords(&["x".repeat(LONGEST_KEYWORD + 1)]),
            range("keywords")
        );
        let many: Vec<String> = (0..=MOST_KEYWORDS).map(|k| format!("k{k}")).collect();
        assert_eq!(check_keywords(&many[..MOST_KEYWORDS]), Ok(()));
        assert_eq!(check_keywords(&many), range("keywords"));
        assert_eq!(check_title(&"t".repeat(LONGEST_TITLE)), Ok(()));
        assert_eq!(check_title(&"t".repeat(LONGEST_TITLE + 1)), range("title"));
        assert_eq!(
            check_caption(&"c".repeat(LONGEST_CAPTION + 1)),
            range("caption")
        );
        let at = |utc, offset| Taken { utc, offset }.check();
        assert_eq!(at(EARLIEST_TIME, Some(-MOST_OFFSET)), Ok(()));
        assert_eq!(at(LATEST_TIME, None), Ok(()));
        assert_eq!(at(LATEST_TIME + 1, None), range("photo_time"));
        assert_eq!(at(EARLIEST_TIME - 1, None), range("photo_time"));
        assert_eq!(at(0, Some(MOST_OFFSET + 1)), range("photo_time"));
        assert_eq!(at(0, Some(i32::MIN)), range("photo_time"));
        let place = |latitude, longitude, altitude| {
            Location {
                latitude,
                longitude,
                altitude,
            }
            .check()
        };
        assert_eq!(place(-90.0, 180.0, Some(-430.5)), Ok(()));
        assert_eq!(place(90.5, 0.0, None), range("photo_place"));
        assert_eq!(place(0.0, -180.5, None), range("photo_place"));
        assert_eq!(place(f64::NAN, 0.0, None), range("photo_place"));
        assert_eq!(
            place(0.0, 0.0, Some(MOST_ALTITUDE * 2.0)),
            range("photo_place")
        );
        assert_eq!(place(0.0, 0.0, Some(f64::INFINITY)), range("photo_place"));
    }

    fn album(id: &str, parent: Option<&str>) -> Album {
        Album {
            parent: parent.map(Into::into),
            ..Album::new(id, id)
        }
    }

    fn ids(albums: &[Album]) -> Vec<&str> {
        albums.iter().map(|a| a.id.as_str()).collect()
    }

    #[test]
    fn albums_are_put_in_the_order_of_their_tree_keeping_the_order_beside_one_another() {
        // l2 and l5 inside l1, l4 inside l2, l3 at the top after l1.
        let mut albums = vec![
            album("l4", Some("l2")),
            album("l1", None),
            album("l5", Some("l1")),
            album("l3", None),
            album("l2", Some("l1")),
        ];
        order_albums(&mut albums);
        assert_eq!(ids(&albums), ["l1", "l5", "l2", "l4", "l3"]);
        let ordered = albums.clone();
        order_albums(&mut albums);
        assert_eq!(albums, ordered, "an order of the tree is kept as it is");
        assert_eq!(album_subtree_end(&albums, 0), 4);
        assert_eq!(album_subtree_end(&albums, 2), 4);
        assert_eq!(album_subtree_end(&albums, 1), 2);
        assert_eq!(album_subtree_end(&albums, 4), 5);
        assert_eq!(
            (0..5)
                .map(|at| album_sibling_index(&albums, at))
                .collect::<Vec<_>>(),
            [0, 0, 1, 0, 1]
        );
        assert_eq!(album_depth(&albums, "l4"), Some(3));
        assert_eq!(album_depth(&albums, "l3"), Some(1));
        assert_eq!(album_depth(&albums, "l9"), None);
        // One whose parent is not there is at the top; a loop comes last, as it was.
        let mut odd = vec![
            album("l7", Some("l8")),
            album("l1", None),
            album("l8", Some("l7")),
            album("l2", Some("l9")),
        ];
        order_albums(&mut odd);
        assert_eq!(ids(&odd), ["l1", "l2", "l7", "l8"]);
        assert_eq!(album_depth(&odd, "l7"), None);
    }

    #[test]
    fn an_album_is_inside_one_that_is_there_never_inside_itself_and_at_most_16_deep() {
        let mut albums = vec![album("l1", None)];
        for level in 2..=MOST_ALBUM_DEPTH {
            let parent = format!("l{}", level - 1);
            albums.push(album(&format!("l{level}"), Some(parent.as_str())));
        }
        for one in &albums {
            assert_eq!(check_album_place(&albums, one), Ok(()), "{}", one.id);
        }
        let last = format!("l{MOST_ALBUM_DEPTH}");
        let deepest = album("l99", Some(last.as_str()));
        assert_eq!(
            check_album_place(&albums, &deepest),
            Err(OpError::OutOfRange {
                what: "album_depth"
            })
        );
        let stray = album("l50", Some("l60"));
        assert_eq!(
            check_album_place(&albums, &stray),
            Err(OpError::Missing {
                what: "album",
                id: "l60".into()
            })
        );
        let looped = [album("l1", Some("l2")), album("l2", Some("l1"))];
        for one in &looped {
            assert_eq!(
                check_album_place(&looped, one),
                Err(OpError::OutOfRange {
                    what: "album_cycle"
                })
            );
        }
        let itself = album("l1", Some("l1"));
        assert_eq!(
            check_album_place(std::slice::from_ref(&itself), &itself),
            Err(OpError::OutOfRange {
                what: "album_cycle"
            })
        );
    }

    #[test]
    fn an_album_at_the_top_is_written_without_a_parent_and_read_with_none_or_null() {
        let top = Album::new("l1", "Trip");
        let written = serde_json::to_value(&top).unwrap();
        assert_eq!(
            written,
            serde_json::json!({"id": "l1", "name": "Trip", "photos": []})
        );
        let inside = album("l2", Some("l1"));
        assert_eq!(serde_json::to_value(&inside).unwrap()["parent"], "l1");
        let null = serde_json::json!({"id": "l1", "name": "Trip", "parent": null, "photos": []});
        assert_eq!(serde_json::from_value::<Album>(null).unwrap(), top);
        assert_eq!(serde_json::from_value::<Album>(written).unwrap(), top);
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

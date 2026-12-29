//! What is burned into the pictures of an export: the subtitles of the tracks chosen, a
//! watermark (a picture or a line of text) and a line of data (the record timecode, the name of
//! the clip, the number of the frame, a text).
//!
//! All of it is one scene of its own for each frame, of the size of the pictures of the file,
//! composed over the picture once it is of that size and went through its output transform
//! (`Target::export_over`): so the letters are drawn at the size that they are written at,
//! whatever the size of the timeline, and are as sharp as that size has them. The watermark and
//! the data are layers of that scene, a picture and titles, drawn as those of a timeline are;
//! the subtitles are its subtitles, drawn as a preview draws them. Their colours are those of
//! titles: white is the Graphics White Level of the project, not the peak of an output of HDR
//! (`Colour::apply_over`). The subtitles of a track chosen that has a style are its captions
//! (AI Animated Subtitles), made at the frame by the functions that the preview makes them by
//! (`clavilux_compose::captions`), on a canvas of the size of the pictures of the file, and
//! drawn as the preview draws them, their words as they are said; those of a track without one
//! are burned in as they always were.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use clavilux_compose::geometry::fit;
use clavilux_compose::{Composite, Crop, Scene, SceneLayer, Source, Text, Transform};
use clavilux_media::{Converter, Hardware, NativePicture, Timecode, VideoDecoder};
use clavilux_model::project::{Rgba, Styled, TextAlign, TitleBackground};
use clavilux_model::{Project, Rate, Timeline};
use serde::Deserialize;
use serde_json::json;

use crate::rpc::Fault;

/// The `burn_in` of `render.start`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BurnRequest {
    #[serde(default)]
    watermark: Option<WatermarkRequest>,
    #[serde(default)]
    data: Option<DataRequest>,
}

/// The `watermark` of `burn_in`: a picture of a file, or a line of text, and where it is put.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatermarkRequest {
    #[serde(default)]
    image: Option<PathBuf>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    anchor: Option<Anchor>,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    size: Option<f64>,
    #[serde(default)]
    opacity: Option<f64>,
}

/// The `data` of `burn_in`: which of its parts the line holds, and where it is put.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each part of the line is there or is not"
)]
struct DataRequest {
    #[serde(default)]
    timecode: bool,
    #[serde(default)]
    source_timecode: bool,
    #[serde(default)]
    clip_name: bool,
    #[serde(default)]
    frame: bool,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    background: Option<bool>,
    #[serde(default)]
    anchor: Option<Anchor>,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    size: Option<f64>,
    #[serde(default)]
    opacity: Option<f64>,
}

/// One of the nine places of a picture that what is burned in is put by: a corner, the middle
/// of a side, or the middle.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

/// Where a place lies down the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Down {
    Top,
    Middle,
    Bottom,
}

impl Anchor {
    /// Where it lies across the picture: at the left, in the middle or at the right.
    fn across(self) -> TextAlign {
        match self {
            Self::TopLeft | Self::Left | Self::BottomLeft => TextAlign::Left,
            Self::Top | Self::Center | Self::Bottom => TextAlign::Center,
            Self::TopRight | Self::Right | Self::BottomRight => TextAlign::Right,
        }
    }

    /// Where it lies down the picture.
    fn down(self) -> Down {
        match self {
            Self::TopLeft | Self::Top | Self::TopRight => Down::Top,
            Self::Left | Self::Center | Self::Right => Down::Middle,
            Self::BottomLeft | Self::Bottom | Self::BottomRight => Down::Bottom,
        }
    }
}

/// How far what is put at an edge of the picture stays from that edge, as a share of the
/// height of the picture.
pub(super) const MARGIN: f64 = 0.025;

/// The longest text that is burned in, in characters.
const MOST_TEXT: usize = 256;

/// Where a thing that is burned in is put, how large it is and how opaque: the same place of
/// the thing as of the picture (its bottom right corner at the bottom right corner), a margin
/// in from the edges that the place lies on, moved `x` of the width right and `y` of the
/// height down; `size` is the height of the letters of a text as a share of the height of the
/// picture, and the width of a picture as a share of its width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub(super) anchor: Anchor,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) size: f64,
    pub(super) opacity: f64,
}

/// What a request says of a place, each part where it says it: its anchor, its `x` and `y`,
/// its size and its opacity.
type Asked = (
    Option<Anchor>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
);

impl Place {
    /// The place that a request names, what it leaves out being `anchor` and `size`, not moved
    /// and opaque; none where a number of it is beyond what it may be: `x` and `y` from -1 to
    /// 1, `size` within `sizes`, `opacity` above 0 and at most 1.
    fn of(asked: Asked, anchor: Anchor, size: f64, sizes: (f64, f64)) -> Option<Place> {
        let place = Place {
            anchor: asked.0.unwrap_or(anchor),
            x: asked.1.unwrap_or(0.0),
            y: asked.2.unwrap_or(0.0),
            size: asked.3.unwrap_or(size),
            opacity: asked.4.unwrap_or(1.0),
        };
        let moved = |by: f64| (-1.0..=1.0).contains(&by);
        let fits = moved(place.x)
            && moved(place.y)
            && (sizes.0..=sizes.1).contains(&place.size)
            && place.opacity > 0.0
            && place.opacity <= 1.0;
        fits.then_some(place)
    }

    /// Where the middle of a thing `across` pixels wide and `down` high lies on a picture of
    /// `size`, in its pixels.
    fn middle(&self, size: (f64, f64), (across, down): (f64, f64)) -> (f64, f64) {
        let margin = MARGIN * size.1;
        let x = match self.anchor.across() {
            TextAlign::Left => margin + across / 2.0,
            TextAlign::Center => size.0 / 2.0,
            TextAlign::Right => size.0 - margin - across / 2.0,
        };
        let y = match self.anchor.down() {
            Down::Top => margin + down / 2.0,
            Down::Middle => size.1 / 2.0,
            Down::Bottom => size.1 - margin - down / 2.0,
        };
        (x + self.x * size.0, y + self.y * size.1)
    }
}

/// What a watermark shows.
#[derive(Clone, Debug)]
enum Mark {
    /// A picture, with its alpha where its file has one.
    Image(Arc<NativePicture>),
    /// A line of text.
    Text(String),
}

/// The line of data that is burned in: which parts it holds, in this order, two spaces between
/// them, and whether a box lies behind it.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each part of the line is there or is not"
)]
struct Data {
    timecode: bool,
    source_timecode: bool,
    clip_name: bool,
    frame: bool,
    text: Option<String>,
    background: bool,
    place: Place,
}

/// What is burned into the pictures of an export, checked.
#[derive(Clone, Debug)]
pub(super) struct Burn {
    watermark: Option<(Mark, Place)>,
    data: Option<Data>,
    /// The tracks of subtitles whose cues are burned in, shown or hidden.
    subtitles: Vec<String>,
}

/// A frame of a film, for what is burned into it.
pub(super) struct Frame<'a> {
    pub(super) project: &'a Project,
    pub(super) timeline: &'a Timeline,
    /// The clips of the layers of the frame, from the bottom up.
    pub(super) clips: &'a [String],
    /// The frame of the timeline that it shows.
    pub(super) shown: i64,
    /// Its number in the film, from 0.
    pub(super) number: i64,
    /// The frames a second of the film.
    pub(super) rate: Rate,
    /// The timecode of the first frame of the film, where it has one.
    pub(super) start: Option<Timecode>,
}

/// A refusal of the `burn_in` of `render.start`.
fn refused(message: impl Into<String>) -> Fault {
    Fault::params(message).with_data(json!({"reason": "burn_in"}))
}

/// A text that is burned in: one line, of 1 to [`MOST_TEXT`] characters.
fn line_of(text: &str, what: &str) -> Result<String, Fault> {
    let count = text.chars().count();
    if count == 0 || count > MOST_TEXT || text.chars().any(char::is_control) {
        return Err(refused(format!(
            "burn_in: {what} is one line of 1 to {MOST_TEXT} characters"
        )));
    }
    Ok(text.to_owned())
}

/// The picture of the file at `path`, as a still is read: its first frame, with its alpha; of
/// camera raw, through its source, as the file and its sidecar say
/// ([`crate::raw_frames::still_of_path`]).
fn picture_of(path: &Path) -> Result<Arc<NativePicture>, Fault> {
    let unread = |error: clavilux_media::MediaError| {
        refused(format!(
            "burn_in: the picture {} of the watermark cannot be read: {error}",
            path.display()
        ))
    };
    if !path.is_absolute() {
        return Err(refused(
            "burn_in: the picture of the watermark is named by an absolute path",
        ));
    }
    if let Some(raw) = crate::raw_frames::still_of_path(path) {
        return raw.map(Arc::new).map_err(unread);
    }
    let mut reader = VideoDecoder::open(path, Hardware::Off).map_err(unread)?;
    let first = reader.decoded_at(0).map_err(unread)?;
    Converter::new()
        .native(&first)
        .map(Arc::new)
        .map_err(unread)
}

impl Burn {
    /// What `request` asks to be burned in, with the subtitles of the tracks `subtitles`
    /// (those chosen, where `subtitle_formats` has `burned`); none where nothing is.
    ///
    /// # Errors
    /// A watermark that is neither a picture nor a text, or both; a picture that cannot be
    /// read; a text that is no one line; a line of data without a part; a place, a size or an
    /// opacity beyond what it may be (`-32602`, `{"reason": "burn_in"}`).
    pub(super) fn new(
        request: Option<BurnRequest>,
        subtitles: Vec<String>,
    ) -> Result<Option<Burn>, Fault> {
        let request = request.unwrap_or_default();
        let wrong = || {
            refused(
                "burn_in: x and y are from -1 to 1, opacity above 0 to 1, the size of a text \
                 0.01 to 0.5 of the height and of a picture 0.01 to 1 of the width",
            )
        };
        let watermark = match request.watermark {
            None => None,
            Some(asked) => {
                let place = (asked.anchor, asked.x, asked.y, asked.size, asked.opacity);
                Some(match (&asked.image, &asked.text) {
                    (Some(path), None) => (
                        Mark::Image(picture_of(path)?),
                        Place::of(place, Anchor::BottomRight, 0.15, (0.01, 1.0))
                            .ok_or_else(wrong)?,
                    ),
                    (None, Some(text)) => (
                        Mark::Text(line_of(text, "the text of the watermark")?),
                        Place::of(place, Anchor::BottomRight, 0.04, (0.01, 0.5))
                            .ok_or_else(wrong)?,
                    ),
                    _ => {
                        return Err(refused(
                            "burn_in: a watermark is an image or a text, one of the two",
                        ))
                    }
                })
            }
        };
        let data = match request.data {
            None => None,
            Some(asked) => {
                let text = match &asked.text {
                    Some(text) => Some(line_of(text, "the text of the data")?),
                    None => None,
                };
                let any = asked.timecode
                    || asked.source_timecode
                    || asked.clip_name
                    || asked.frame
                    || text.is_some();
                if !any {
                    return Err(refused(
                        "burn_in: the data are the timecode, the source timecode, the name of \
                         the clip, the frame or a text, one at the least",
                    ));
                }
                let place = (asked.anchor, asked.x, asked.y, asked.size, asked.opacity);
                Some(Data {
                    timecode: asked.timecode,
                    source_timecode: asked.source_timecode,
                    clip_name: asked.clip_name,
                    frame: asked.frame,
                    text,
                    background: asked.background.unwrap_or(true),
                    place: Place::of(place, Anchor::Bottom, 0.035, (0.01, 0.5))
                        .ok_or_else(wrong)?,
                })
            }
        };
        if watermark.is_none() && data.is_none() && subtitles.is_empty() {
            return Ok(None);
        }
        Ok(Some(Burn {
            watermark,
            data,
            subtitles,
        }))
    }

    /// The scene of what is burned into a frame of a film whose pictures are of `size`: the
    /// watermark, the line of data over it, and the subtitles over both, not yet coloured.
    pub(super) fn scene(&self, size: (u32, u32), frame: &Frame<'_>) -> Scene {
        let mut scene = Scene {
            width: size.0,
            height: size.1,
            ..Scene::default()
        };
        match &self.watermark {
            Some((Mark::Image(picture), place)) => {
                scene.layers.push(pictured(picture, place, size));
            }
            Some((Mark::Text(text), place)) => {
                scene.layers.push(lettered(text, place, size, false));
            }
            None => {}
        }
        if let Some(data) = &self.data {
            let line = data.line(frame);
            if !line.is_empty() {
                scene
                    .layers
                    .push(lettered(&line, &data.place, size, data.background));
            }
        }
        if !self.subtitles.is_empty() {
            let (plain, captions) =
                styled_apart(frame.timeline, &self.subtitles, frame.shown, size);
            scene.subtitles = crate::srt::burned(frame.timeline, &plain, frame.shown);
            scene.captions = captions;
        }
        scene
    }
}

/// Of the tracks of subtitles `chosen` (by their ids) of `timeline`: the ids of those without a
/// style, whose subtitles are burned in as subtitles always were; and the captions at frame
/// `frame` of those with one, on a picture of `size`, in the order of the tracks, as the
/// preview makes them ([`clavilux_compose::captions::of_track`]). Where none has a style, all
/// that are chosen, as they always were.
fn styled_apart(
    timeline: &Timeline,
    chosen: &[String],
    frame: i64,
    size: (u32, u32),
) -> (Vec<String>, Vec<clavilux_compose::captions::Caption>) {
    let styled: Vec<&clavilux_model::Track> = timeline
        .tracks
        .iter()
        .map(|track| &**track)
        .filter(|track| {
            track.kind == clavilux_model::TrackKind::Subtitle
                && track.caption_style.is_some()
                && chosen.contains(&track.id)
        })
        .collect();
    let plain = chosen
        .iter()
        .filter(|id| !styled.iter().any(|track| track.id == **id))
        .cloned()
        .collect();
    let captions = styled
        .iter()
        .flat_map(|track| clavilux_compose::captions::of_track(track, frame, timeline.rate, size))
        .collect();
    (plain, captions)
}

impl Data {
    /// The line at a frame of the film: its parts that are there, two spaces between them.
    fn line(&self, frame: &Frame<'_>) -> String {
        let mut parts = Vec::new();
        if self.timecode {
            let start = frame.start.unwrap_or(Timecode {
                hours: 0,
                minutes: 0,
                seconds: 0,
                frames: 0,
                drop_frame: false,
            });
            let after = u64::try_from(frame.number).unwrap_or(0);
            parts.push(start.after(after, frame.rate).to_string());
        }
        // The clip that is seen on top of the others, of those that have a name.
        let top = |of: fn(&Project, &Timeline, &str, i64) -> Option<String>| {
            frame
                .clips
                .iter()
                .rev()
                .find_map(|clip| of(frame.project, frame.timeline, clip, frame.shown))
        };
        if self.source_timecode {
            parts.extend(top(source_timecode));
        }
        if self.clip_name {
            parts.extend(top(clip_name));
        }
        if self.frame {
            parts.push(frame.number.to_string());
        }
        parts.extend(self.text.clone());
        parts.join("  ")
    }
}

/// The name of clip `clip` of `timeline`, as it is burned in: its own name where it has one,
/// else the name of its media ([`clavilux_model::Clip::name_in`]); none of a title or a colour
/// without a name of its own, and of what is no clip.
pub(super) fn clip_name(
    project: &Project,
    timeline: &Timeline,
    clip: &str,
    _frame: i64,
) -> Option<String> {
    let found = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|each| each.id == clip)?;
    found
        .name_in(project)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

/// The timecode of the source of clip `clip` at frame `frame` of the timeline, as it is burned
/// in: the timecode that its media says of its first frame (`facts.timecode`), counted on by
/// the frames of the media that the clip has come to at the frame. None of a clip whose media
/// says no timecode, of a title or a colour, and of what is no clip.
fn source_timecode(
    project: &Project,
    timeline: &Timeline,
    clip: &str,
    frame: i64,
) -> Option<String> {
    let found = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|each| each.id == clip)?;
    let media = found.media()?;
    let facts = &project.media.iter().find(|item| item.id == *media)?.facts;
    let (first, rate) = (facts.timecode?, facts.video.as_ref()?.rate);
    let tick = clavilux_model::span::source_tick(
        found,
        frame - found.start,
        timeline.rate,
        facts.duration.scale,
    );
    let shown = clavilux_model::span::media_frame(tick, rate, facts.duration);
    Some(first.after(shown, rate).text(rate))
}

/// A layer of a line of text burned in at `place` of a picture of `size`: white letters, as
/// high as `place.size` of the height of the picture, with a box of half-opaque black behind
/// them where `boxed`, a third of their height about them.
fn lettered(text: &str, place: &Place, size: (u32, u32), boxed: bool) -> SceneLayer {
    let whole = (f64::from(size.0), f64::from(size.1));
    let requested = (place.size * whole.1).max(1.0);
    // Budget one full em for wide glyphs and the capitals that occupy most of an em.
    let ems = text
        .chars()
        .map(|ch| match ch {
            ' ' | '.' | ':' | ',' | 'i' | 'l' => 0.4,
            '0'..='9' | 'a'..='z' if ch != 'm' && ch != 'w' => 0.68,
            _ => 1.05,
        })
        .sum::<f64>()
        + if boxed { 0.8 } else { 0.0 };
    let usable = whole.0 - 2.0 * MARGIN * whole.1;
    let letters = requested.min(usable / ems.max(1.0)).max(1.0);
    let pad = if boxed { (letters / 3.0).round() } else { 0.0 };
    // A line is a quarter higher than its letters, as the text is laid out; its width is not
    // known before it is, so it is put by the side of it that its place lies on.
    let high = (letters * 1.25).ceil() + 2.0 * pad;
    let (_, y) = place.middle(whole, (0.0, high));
    let margin = MARGIN * whole.1 + pad;
    let align = place.anchor.across();
    let x = match align {
        TextAlign::Left => margin,
        TextAlign::Center => whole.0 / 2.0,
        TextAlign::Right => whole.0 - margin,
    } + place.x * whole.0;
    let style = Styled {
        font: String::new(),
        size: letters,
        color: Rgba([255, 255, 255, 255]),
        x: x / whole.0,
        y: y / whole.1,
        align,
        stroke: None,
        shadow: None,
        background: boxed.then_some(TitleBackground {
            color: Rgba([0, 0, 0, 128]),
            padding: pad,
            radius: 0.0,
        }),
        spans: Vec::new(),
    };
    #[allow(clippy::cast_possible_truncation, reason = "an opacity of 0 to 1")]
    let opacity = place.opacity as f32;
    SceneLayer {
        source: Source::Title(Text {
            text: text.to_owned(),
            style,
        }),
        transform: Transform::NONE,
        opacity,
        color: clavilux_compose::LayerColor::default(),
        crop: Crop::NONE,
        composite: Composite::Normal,
    }
}

/// A layer of the picture of a watermark at `place` of a picture of `size`: as wide as
/// `place.size` of the width, its shape kept.
fn pictured(picture: &Arc<NativePicture>, place: &Place, size: (u32, u32)) -> SceneLayer {
    let whole = (f64::from(size.0), f64::from(size.1));
    let own = (f64::from(picture.width), f64::from(picture.height));
    // A picture is fitted to the canvas first, and made larger or smaller about its middle.
    let fitted = fit(whole, own);
    let wide = place.size * whole.0;
    let scale = if fitted.0 > 0.0 { wide / fitted.0 } else { 1.0 };
    let (x, y) = place.middle(whole, (wide, fitted.1 * scale));
    #[allow(clippy::cast_possible_truncation, reason = "an opacity of 0 to 1")]
    let opacity = place.opacity as f32;
    SceneLayer {
        color: super::layer_color(picture),
        source: Source::Picture(Arc::clone(picture), 0),
        transform: Transform {
            x: x / whole.0 - 0.5,
            y: y / whole.1 - 0.5,
            scale,
            rotation: 0.0,
        },
        opacity,
        crop: Crop::NONE,
        composite: Composite::Normal,
    }
}

#[cfg(test)]
mod tests {
    use clavilux_model::{Cue, Track, TrackKind};

    use super::*;

    #[allow(
        clippy::unnecessary_wraps,
        reason = "a request as a plan takes it, which may be none"
    )]
    fn request(asked: serde_json::Value) -> Option<BurnRequest> {
        Some(serde_json::from_value(asked).unwrap())
    }

    fn reason(asked: serde_json::Value) -> String {
        match Burn::new(request(asked), Vec::new()) {
            Ok(_) => "taken".into(),
            Err(fault) => fault.data.unwrap()["reason"].as_str().unwrap().to_owned(),
        }
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn what_is_burned_in_is_checked_and_nothing_asked_is_nothing() {
        assert!(Burn::new(None, Vec::new()).unwrap().is_none());
        assert!(Burn::new(request(json!({})), Vec::new()).unwrap().is_none());
        assert!(Burn::new(None, vec!["S1".into()]).unwrap().is_some());
        for (asked, said) in [
            (json!({"watermark": {"text": "Draft"}}), "taken"),
            (json!({"watermark": {}}), "burn_in"),
            (
                json!({"watermark": {"text": "a", "image": "C:/logo.png"}}),
                "burn_in",
            ),
            (json!({"watermark": {"text": ""}}), "burn_in"),
            (json!({"watermark": {"text": "two\nlines"}}), "burn_in"),
            (json!({"watermark": {"image": "logo.png"}}), "burn_in"),
            (
                json!({"watermark": {"text": "a", "opacity": 0.0}}),
                "burn_in",
            ),
            (
                json!({"watermark": {"text": "a", "opacity": 1.5}}),
                "burn_in",
            ),
            (json!({"watermark": {"text": "a", "size": 0.6}}), "burn_in"),
            (json!({"watermark": {"text": "a", "x": -1.5}}), "burn_in"),
            (json!({"data": {}}), "burn_in"),
            (json!({"data": {"background": false}}), "burn_in"),
            (json!({"data": {"timecode": true}}), "taken"),
            (
                json!({"data": {"text": "Reel 1", "anchor": "top_left", "y": 0.1}}),
                "taken",
            ),
        ] {
            assert_eq!(reason(asked.clone()), said, "{asked}");
        }
        // A field that it has not, and a place that is none of the nine, are not read.
        for asked in [
            json!({"logo": {}}),
            json!({"watermark": {"text": "a", "anchor": "middle"}}),
            json!({"data": {"timecode": 1}}),
        ] {
            assert!(serde_json::from_value::<BurnRequest>(asked).is_err());
        }
        // What is left out: a text at the bottom right, letters 0.04 of the height, opaque;
        // the data in the middle at the bottom, with their box.
        let burn = Burn::new(
            request(json!({"watermark": {"text": "Draft"}, "data": {"frame": true}})),
            Vec::new(),
        )
        .unwrap()
        .unwrap();
        let (_, place) = burn.watermark.unwrap();
        let unmoved = |anchor, size| Place {
            anchor,
            x: 0.0,
            y: 0.0,
            size,
            opacity: 1.0,
        };
        assert_eq!(place, unmoved(Anchor::BottomRight, 0.04));
        let data = burn.data.unwrap();
        assert_eq!(data.place, unmoved(Anchor::Bottom, 0.035));
        assert!(data.background && data.frame && !data.timecode);
    }

    #[test]
    fn a_thing_is_put_by_the_same_place_of_itself_as_of_the_picture() {
        let whole = (1920.0, 1080.0);
        let at = |anchor, x, y| Place {
            anchor,
            x,
            y,
            size: 0.1,
            opacity: 1.0,
        };
        // A margin of 27 pixels (0.025 of 1080) in from the edges that the place lies on.
        for (anchor, middle) in [
            (Anchor::TopLeft, (27.0 + 100.0, 27.0 + 50.0)),
            (Anchor::Top, (960.0, 77.0)),
            (Anchor::TopRight, (1920.0 - 127.0, 77.0)),
            (Anchor::Left, (127.0, 540.0)),
            (Anchor::Center, (960.0, 540.0)),
            (Anchor::Right, (1793.0, 540.0)),
            (Anchor::BottomLeft, (127.0, 1080.0 - 77.0)),
            (Anchor::Bottom, (960.0, 1003.0)),
            (Anchor::BottomRight, (1793.0, 1003.0)),
        ] {
            let got = at(anchor, 0.0, 0.0).middle(whole, (200.0, 100.0));
            assert!(
                near(got.0, middle.0) && near(got.1, middle.1),
                "{anchor:?}: {got:?}"
            );
        }
        // Moved by shares of the picture: a tenth of its width left, a fifth of its height up.
        let got = at(Anchor::BottomRight, -0.1, -0.2).middle(whole, (200.0, 100.0));
        assert!(
            near(got.0, 1793.0 - 192.0) && near(got.1, 1003.0 - 216.0),
            "{got:?}"
        );
    }

    #[test]
    fn a_picture_is_as_wide_as_its_share_of_the_frame_and_a_text_as_high() {
        let picture = Arc::new(NativePicture {
            width: 400,
            height: 100,
            ..NativePicture::default()
        });
        let place = Place {
            anchor: Anchor::BottomRight,
            x: 0.0,
            y: 0.0,
            size: 0.25,
            opacity: 0.5,
        };
        // Fitted to 1920 × 1080 it is 1920 × 480; a quarter of the width is 480 × 120.
        let layer = pictured(&picture, &place, (1920, 1080));
        assert!(near(layer.transform.scale, 0.25), "{:?}", layer.transform);
        let middle = (1920.0 - 27.0 - 240.0, 1080.0 - 27.0 - 60.0);
        assert!(near(layer.transform.x, middle.0 / 1920.0 - 0.5));
        assert!(near(layer.transform.y, middle.1 / 1080.0 - 0.5));
        assert!((layer.opacity - 0.5).abs() < 1e-6);
        assert!(matches!(layer.source, Source::Picture(_, 0)));
        // A text: letters 0.05 of 1080 high, 54 pixels, a line of 68 with a box of 18 about
        // it, its right side a margin and the box in from the right edge.
        let place = Place {
            size: 0.05,
            ..place
        };
        let layer = lettered("01:00:00:00", &place, (1920, 1080), true);
        let Source::Title(text) = &layer.source else {
            panic!("a title");
        };
        let style = &text.style;
        assert_eq!(text.text, "01:00:00:00");
        assert!(near(style.size, 54.0));
        assert_eq!(style.align, TextAlign::Right);
        assert!(near(style.x * 1920.0, 1920.0 - 27.0 - 18.0), "{}", style.x);
        assert!(
            near(style.y * 1080.0, 1080.0 - 27.0 - f64::midpoint(68.0, 36.0)),
            "{}",
            style.y
        );
        let behind = style.background.as_ref().unwrap();
        assert_eq!(behind.color, Rgba([0, 0, 0, 128]));
        assert!(near(behind.padding, 18.0));
        // Without a box it has none, and lies a margin in.
        let bare = lettered("Draft", &place, (1920, 1080), false);
        let Source::Title(text) = &bare.source else {
            panic!("a title");
        };
        assert!(text.style.background.is_none());
        assert!(near(text.style.x * 1920.0, 1920.0 - 27.0));
    }

    #[test]
    fn the_data_are_the_parts_asked_for_in_their_order_and_the_subtitles_those_chosen() {
        let mut project = Project::sample();
        let mut track = Track::new("S1", TrackKind::Subtitle);
        track.enabled = false;
        track.cues = vec![Cue {
            id: "q1".into(),
            start: 10,
            length: 5,
            text: "Hidden, and burned in".into(),
            words: Vec::new(),
        }];
        project.timelines[0].tracks.push(track.into());
        let timeline = &project.timelines[0];
        let rate = Rate {
            num: 30000,
            den: 1001,
        };
        let clips: Vec<String> = timeline
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .map(|clip| clip.id.clone())
            .collect();
        let frame = |number, start| Frame {
            project: &project,
            timeline,
            clips: &clips,
            shown: 12,
            number,
            rate,
            start,
        };
        let burn = Burn::new(
            request(
                json!({"data": {"timecode": true, "source_timecode": true, "frame": true,
                "text": "Reel 1"}}),
            ),
            vec!["S1".into()],
        )
        .unwrap()
        .unwrap();
        let data = burn.data.clone().unwrap();
        // Without a start timecode, from 00:00:00:00, counted without dropping; the source
        // says no timecode, and that part is not there.
        assert_eq!(data.line(&frame(31, None)), "00:00:01:01  31  Reel 1");
        // From a start that drops frames: a minute on, two numbers are dropped.
        let start = Timecode {
            hours: 1,
            minutes: 0,
            seconds: 59,
            frames: 28,
            drop_frame: true,
        };
        assert_eq!(data.line(&frame(2, Some(start))), "01:01:00;02  2  Reel 1");
        // The name of the clip is that of its media, of the clip on top that has one.
        let named = Data {
            timecode: false,
            source_timecode: false,
            frame: false,
            text: None,
            clip_name: true,
            ..data
        };
        let name = clips
            .iter()
            .rev()
            .find_map(|clip| clip_name(&project, timeline, clip, 12));
        assert_eq!(
            named.line(&frame(0, None)),
            name.clone().unwrap_or_default()
        );
        assert_eq!(source_timecode(&project, timeline, &clips[0], 12), None);
        // The scene: of the size of the pictures, the line of data its one layer, and the
        // subtitles of the track chosen, though it is hidden, at the frame shown.
        let scene = burn.scene((1280, 720), &frame(31, None));
        assert_eq!(
            (scene.width, scene.height, scene.layers.len()),
            (1280, 720, 1)
        );
        assert_eq!(scene.subtitles, ["Hidden, and burned in"]);
        let Source::Title(text) = &scene.layers[0].source else {
            panic!("a title");
        };
        assert_eq!(text.text, "00:00:01:01  31  Reel 1");
        // A frame that no cue covers has no subtitles.
        let later = Frame {
            shown: 20,
            ..frame(40, None)
        };
        assert_eq!(
            burn.scene((1280, 720), &later).subtitles,
            [] as [std::string::String; 0]
        );
    }

    /// White letters a tenth of the height of the picture high, the word being said red, in the
    /// middle of the picture, its words highlighted as they are said.
    fn highlighted() -> clavilux_model::captions::CaptionStyle {
        clavilux_model::captions::CaptionStyle {
            font: String::new(),
            size: 0.1,
            color: Rgba([255, 255, 255, 255]),
            highlight: Rgba([255, 0, 0, 255]),
            outline: None,
            background: None,
            x: 0.5,
            y: 0.5,
            align: TextAlign::Center,
            animation: clavilux_model::captions::CaptionAnimation::WordHighlight,
        }
    }

    /// [`Project::sample`] with its timeline of 320 × 180 and two tracks of subtitles after its
    /// own, each with a subtitle from frame 100 for 20 frames: S1 drawn plainly, saying "Plain",
    /// and S2 of the style `style`, saying "HHHH HHHH", its two words said from frames 0 and 10
    /// of it for 10 frames each.
    fn captioned(style: clavilux_model::captions::CaptionStyle) -> Project {
        let word = |from, to, at| clavilux_model::captions::CueWord {
            from,
            to,
            at,
            length: 10,
        };
        let mut project = Project::sample();
        let timeline = &mut project.timelines[0];
        (timeline.width, timeline.height) = (320, 180);
        let mut plain = Track::new("S1", TrackKind::Subtitle);
        plain.cues = vec![Cue {
            id: "q1".into(),
            start: 100,
            length: 20,
            text: "Plain".into(),
            words: Vec::new(),
        }];
        let mut styled = Track::new("S2", TrackKind::Subtitle);
        styled.caption_style = Some(style);
        styled.cues = vec![Cue {
            id: "q2".into(),
            start: 100,
            length: 20,
            text: "HHHH HHHH".into(),
            words: vec![word(0, 4, 0), word(5, 9, 10)],
        }];
        timeline.tracks.push(plain.into());
        timeline.tracks.push(styled.into());
        project
    }

    /// The frame of a film of 25 frames a second that shows frame `shown` of the first timeline
    /// of `project`, numbered so too, of no clip.
    fn frame_at(project: &Project, shown: i64) -> Frame<'_> {
        Frame {
            project,
            timeline: &project.timelines[0],
            clips: &[],
            shown,
            number: shown,
            rate: Rate { num: 25, den: 1 },
            start: None,
        }
    }

    #[test]
    fn a_track_with_a_style_is_burned_in_as_its_captions_and_one_without_as_its_subtitles() {
        let project = captioned(highlighted());
        let timeline = &project.timelines[0];
        let burn = Burn::new(None, vec!["S1".into(), "S2".into()])
            .unwrap()
            .unwrap();
        let scene = burn.scene((640, 360), &frame_at(&project, 105));
        assert_eq!(scene.subtitles, ["Plain"]);
        // The captions of the frame, on a picture of the size of the file, are those that the
        // preview makes of it.
        let cues = clavilux_model::resolve::cues_at(timeline, 105);
        let (texts, preview) = clavilux_compose::captions::shown(timeline, &cues, 105, (640, 360));
        assert_eq!(texts, ["Plain"]);
        assert_eq!(scene.captions, preview);
        assert_eq!(scene.captions.len(), 1);
        assert_eq!(scene.captions[0].text, "HHHH HHHH");
        // Chosen alone, the track with a style burns in no subtitle.
        let alone = Burn::new(None, vec!["S2".into()]).unwrap().unwrap();
        let scene = alone.scene((640, 360), &frame_at(&project, 105));
        assert_eq!(scene.subtitles, [] as [std::string::String; 0]);
        assert_eq!(scene.captions, preview);
        // Without its style it is burned in as subtitles always were, after the first.
        let mut plain = project.clone();
        plain.timelines[0].tracks[3].caption_style = None;
        let scene = burn.scene((640, 360), &frame_at(&plain, 105));
        assert_eq!(scene.subtitles, ["Plain", "HHHH HHHH"]);
        assert_eq!(
            scene.captions,
            [] as [clavilux_compose::captions::Caption; 0]
        );
        // A frame that no subtitle covers has neither.
        let scene = burn.scene((640, 360), &frame_at(&project, 125));
        assert_eq!(scene.subtitles, [] as [std::string::String; 0]);
        assert_eq!(
            scene.captions,
            [] as [clavilux_compose::captions::Caption; 0]
        );
    }

    /// A caption burned into a picture of an export is the one that the preview draws: drawn
    /// over a black picture of the export and read back as Y'CbCr, its luma is that of the
    /// preview's R'G'B' within the rounding of the codes, pixel by pixel. On the card, one test
    /// at a time.
    #[test]
    fn a_caption_burned_in_is_drawn_as_the_preview_draws_it() {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let project = captioned(highlighted());
        let burn = Burn::new(None, vec!["S2".into()]).unwrap().unwrap();
        let size: (u32, u32) = (320, 180);
        let scene = burn.scene(size, &frame_at(&project, 105));
        assert_eq!(scene.captions.len(), 1);
        let mut compositor = clavilux_compose::Compositor::new(Arc::clone(&gpu));
        // The preview: the caption over black, read back as it is drawn.
        let preview = clavilux_compose::Target::preview(&gpu, size.0, size.1).unwrap();
        compositor.render(&scene, &preview).unwrap();
        let drawn = preview.read_floats().unwrap();
        // The export: a picture of black, the caption burned in over it.
        let base = clavilux_compose::Target::export(&gpu, size.0, size.1, 8).unwrap();
        let black = Scene {
            width: size.0,
            height: size.1,
            ..Scene::default()
        };
        compositor.render(&black, &base).unwrap();
        let over = clavilux_compose::Target::export_over(&base).unwrap();
        compositor.render(&scene, &over).unwrap();
        let mut picture = clavilux_media::Picture::default();
        over.read_picture(&mut picture).unwrap();
        // Luma of BT.709 of limited range, of 8 bits.
        let mut lit = 0;
        for y in 0..size.1 as usize {
            for x in 0..size.0 as usize {
                let place = (y * size.0 as usize + x) * 4;
                let [red, green, blue] = [drawn[place], drawn[place + 1], drawn[place + 2]];
                let wanted = 16.0 + 219.0 * (0.2126 * red + 0.7152 * green + 0.0722 * blue);
                let got = f32::from(picture.luma[y * picture.luma_stride + x]);
                assert!(
                    (got - wanted).abs() <= 1.0,
                    "({x}, {y}): {got}, and {wanted} was wanted"
                );
                lit += usize::from(got > 100.0);
            }
        }
        assert!(lit > 20, "{lit} pixels of letters");
    }
}

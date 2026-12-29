//! Captions: the subtitles of a track of subtitles that has a style (AI Animated Subtitles,
//! Reference Manual 20, p. 1096), drawn in a preview and burned into an export by the text
//! machinery of titles (`crate::text`), their words animated as they are said.
//!
//! A track of subtitles without a style draws its subtitles as it always did: white with a black
//! outline, in the middle at the bottom ([`crate::Scene::subtitles`]). One with a style
//! (`clavilux_model::captions::CaptionStyle`) gives a [`Caption`] for each of its subtitles
//! that a frame shows ([`shown`], [`of_track`]): its text, its style in pixels of the canvas
//! ([`CaptionDrawn`]), how far each of its words is said at the frame and when each began, and
//! how long since the subtitle began. The block of its lines is centred where its style puts it,
//! its lines aligned within the block, in its font, size and colour, with its outline (drawn as
//! the stroke of a title is) and its box behind the whole block. Its words, where it has them (a
//! subtitle made from a transcript), are drawn as its animation says at the frame, each by a
//! look that the text machinery draws (`crate::text::WordLook`); a word keeps its place in the
//! lines whatever its look, so that the lines never move:
//!
//! - **Word Highlight**: the word being said in the colour of the highlight, the others in the
//!   colour of the letters; none between words.
//! - **Karaoke**: the words said in the colour of the highlight, and the word being said filled
//!   with it from the side its line begins on, as far across it as it is said.
//! - **Pop**: a word is not drawn before it is said; from the frame that it begins on it grows
//!   from half its size to its size over [`POP_SECONDS`], about its own middle.
//! - **Word by Word**: a word is not drawn before it is said.
//!
//! A subtitle without words (one changed by hand loses them) is drawn whole in its style, none of
//! it animated; so is every subtitle of a style without animation.
//!
//! A frame is taken at its middle: a word that begins at frame `at` of its subtitle and lasts
//! `length` frames is `(f + 0.5 − at) / length` said at frame `f` of the subtitle, from 0 before
//! its first frame to 1 after its last, and so being said (between the two) on its own frames
//! alone; a word of no frames is said all at once, at its frame. The monitor and an export make
//! the captions of a frame by these functions and draw them by the same compositor, so that what
//! is burned in is what the preview showed.

use std::ops::Range;

use clavilux_model::captions::{CaptionAnimation, CaptionStyle, CueWord};
use clavilux_model::project::{Cue, TextAlign, Timeline, Track, TrackKind};
use clavilux_model::Rate;

use crate::text::{Backing, Dress, Fill, Spec, Stroke, WordLook};

/// How long a word takes under Pop to grow to its size, from the frame that it begins on.
pub const POP_SECONDS: f32 = 0.15;

/// How large a word is drawn under Pop on the frame that it begins on, as a share of its size.
const POP_FROM: f32 = 0.5;

/// The highest letters of a caption that are drawn, in pixels, as of a title.
const HIGHEST: f64 = 4096.0;

/// A caption at a frame: a subtitle of a track with a style, as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Caption {
    /// What it says, its lines apart by `\n`.
    pub text: String,
    /// The style of its track, in pixels of the canvas.
    pub style: CaptionDrawn,
    /// Its words, in their order, at the frame; none for a subtitle without words.
    pub words: Vec<CaptionWord>,
    /// The seconds from the first frame of the subtitle to the frame.
    pub age: f32,
}

/// A word of a caption at a frame: the characters of the text that it is, how far it is said,
/// and when it began to be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptionWord {
    /// Its first character in the text, counted in characters from 0.
    pub from: u32,
    /// The character after its last.
    pub to: u32,
    /// How far it is said at the frame: 0 before it is, 1 after, and between while it is.
    pub said: f32,
    /// The seconds from the first frame of the subtitle to the first that it is said on.
    pub begins: f32,
}

/// The style of a track of subtitles in pixels of a canvas: the
/// `clavilux_model::captions::CaptionStyle` of the track, whose lengths are shares of the
/// picture.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptionDrawn {
    /// The family of the font, or none for the engine's.
    pub font: Option<String>,
    /// How high the letters are.
    pub size: f64,
    /// The colour of the letters, R'G'B'A, not premultiplied.
    pub color: [u8; 4],
    /// The colour of the word being said (Word Highlight), and of the words said (Karaoke).
    pub highlight: [u8; 4],
    /// The outline about the letters.
    pub outline: Option<DrawnOutline>,
    /// The box behind the lines.
    pub background: Option<DrawnBox>,
    /// Where the middle of the block of lines is, across the canvas.
    pub x: f64,
    /// Where the middle of the block of lines is, down the canvas.
    pub y: f64,
    /// How the lines are aligned within the block.
    pub align: TextAlign,
    /// How the words come as they are said.
    pub animation: CaptionAnimation,
}

/// The outline about the letters of a caption: its colour, and how far it reaches beyond them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnOutline {
    pub color: [u8; 4],
    pub width: f64,
}

/// The box behind the lines of a caption: its colour, how far it reaches beyond them, and the
/// radius of its corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnBox {
    pub color: [u8; 4],
    pub padding: f64,
    pub radius: f64,
}

impl CaptionDrawn {
    /// `style` in pixels of a canvas of `canvas` pixels: its letters its share of the height of
    /// the canvas high, its outline and its box as long as their shares of the letters, and the
    /// middle of its block at its shares of the width and the height.
    #[must_use]
    pub fn of(style: &CaptionStyle, canvas: (u32, u32)) -> CaptionDrawn {
        let (width, height) = (f64::from(canvas.0), f64::from(canvas.1));
        let size = style.size * height;
        CaptionDrawn {
            font: (!style.font.is_empty()).then(|| style.font.clone()),
            size,
            color: style.color.0,
            highlight: style.highlight.0,
            outline: style.outline.as_ref().map(|outline| DrawnOutline {
                color: outline.color.0,
                width: outline.width * size,
            }),
            background: style.background.as_ref().map(|back| DrawnBox {
                color: back.color.0,
                padding: back.padding * size,
                radius: back.radius * size,
            }),
            x: style.x * width,
            y: style.y * height,
            align: style.align,
            animation: style.animation,
        }
    }
}

impl CaptionWord {
    /// `word` of a subtitle at frame `after` of it (0 its first), of a timeline of `rate`.
    #[must_use]
    pub fn at(word: &CueWord, after: i64, rate: Rate) -> CaptionWord {
        CaptionWord {
            from: word.from,
            to: word.to,
            said: said(word, after),
            begins: seconds(word.at, rate),
        }
    }
}

impl Caption {
    /// Subtitle `cue` of a track of style `style` at frame `frame` of its timeline, of `rate`,
    /// on a canvas of `canvas` pixels.
    #[must_use]
    pub fn of(
        style: &CaptionStyle,
        cue: &Cue,
        frame: i64,
        rate: Rate,
        canvas: (u32, u32),
    ) -> Caption {
        let after = frame.saturating_sub(cue.start);
        Caption {
            text: cue.text.clone(),
            style: CaptionDrawn::of(style, canvas),
            words: cue
                .words
                .iter()
                .map(|word| CaptionWord::at(word, after, rate))
                .collect(),
            age: seconds(after, rate),
        }
    }
}

/// The captions that `track` shows at frame `frame` of its timeline, of `rate`, on a canvas of
/// `canvas` pixels: one for each of its subtitles that covers the frame, in their order, where
/// it is a track of subtitles with a style; none where it has none.
#[must_use]
pub fn of_track(track: &Track, frame: i64, rate: Rate, canvas: (u32, u32)) -> Vec<Caption> {
    let style = track
        .caption_style
        .as_ref()
        .filter(|_| track.kind == TrackKind::Subtitle);
    let Some(style) = style else {
        return Vec::new();
    };
    track
        .cues
        .iter()
        .filter(|cue| covers(cue, frame))
        .map(|cue| Caption::of(style, cue, frame, rate, canvas))
        .collect()
}

/// What frame `frame` of `timeline` shows of the subtitles `cues` that cover it, as
/// `clavilux_model::resolve::cues_at` gives them of `timeline` itself, on a canvas of `canvas`
/// pixels: the texts of those of tracks without a style, in their order, drawn as subtitles
/// always were; and the captions of those of tracks with one, in their order. Where no track of
/// the timeline has a style, the texts of all of them, as a frame always showed them. A cue
/// found among the subtitles of no track of the timeline (one of a copy of it) is a text.
#[must_use]
pub fn shown(
    timeline: &Timeline,
    cues: &[&Cue],
    frame: i64,
    canvas: (u32, u32),
) -> (Vec<String>, Vec<Caption>) {
    let styled: Vec<&Track> = timeline
        .tracks
        .iter()
        .map(|track| &**track)
        .filter(|track| track.kind == TrackKind::Subtitle && track.caption_style.is_some())
        .collect();
    if styled.is_empty() {
        return (
            cues.iter().map(|cue| cue.text.clone()).collect(),
            Vec::new(),
        );
    }
    let mut subtitles = Vec::with_capacity(cues.len());
    let mut captions = Vec::new();
    for cue in cues {
        let style = styled
            .iter()
            .find(|track| holds(track, cue))
            .and_then(|track| track.caption_style.as_ref());
        if let Some(style) = style {
            captions.push(Caption::of(style, cue, frame, timeline.rate, canvas));
        } else {
            subtitles.push(cue.text.clone());
        }
    }
    (subtitles, captions)
}

/// Whether `cue` is one of the subtitles of `track` itself, by where it lies in memory, and not
/// one alike of another track.
fn holds(track: &Track, cue: &Cue) -> bool {
    track.cues.as_ptr_range().contains(&std::ptr::from_ref(cue))
}

/// Whether `cue` is shown at frame `frame`, as the subtitles that a frame shows are found.
fn covers(cue: &Cue, frame: i64) -> bool {
    cue.start <= frame && frame < cue.start.saturating_add(cue.length)
}

/// What the text machinery lays out and draws of `caption`, `per` of its pixels to a pixel of
/// the canvas: its text in its font, size, colour and alignment, its outline as the stroke of a
/// title, its box, and the look of each of its words at the frame ([`looks`]). It has nothing of
/// the outline of subtitles.
#[allow(
    clippy::cast_possible_truncation,
    reason = "lengths in pixels drawn, of some thousands at most"
)]
pub(crate) fn spec(caption: &Caption, per: f64) -> Spec {
    let style = &caption.style;
    let drawn = |length: f64| ((length * per) as f32).max(0.0);
    Spec {
        text: caption.text.clone(),
        family: style.font.clone(),
        size: drawn(style.size.min(HIGHEST)).max(1.0),
        align: style.align,
        color: style.color,
        outline: 0,
        dress: Dress {
            max_width: None,
            stroke: style.outline.map(|outline| Stroke {
                color: outline.color,
                width: drawn(outline.width),
            }),
            shadow: None,
            background: style.background.map(|back| Backing {
                color: back.color,
                padding: drawn(back.padding),
                radius: drawn(back.radius),
            }),
            runs: Vec::new(),
            words: looks(caption),
        },
    }
}

/// Where the top left corner of the block of the lines of `caption`, `block` pixels of the
/// canvas large, is put: its middle where its style puts it, in whole pixels, so that the
/// letters are drawn as they were made.
pub(crate) fn placed(
    caption: &Caption,
    block: (f64, f64),
    canvas: (f64, f64),
    occupied: &[[f64; 4]],
) -> (f64, f64) {
    let pad = caption
        .style
        .background
        .map_or(0.0, |b| b.padding)
        .max(caption.style.outline.map_or(0.0, |s| s.width))
        .ceil();
    let fit = |wanted: f64, span: f64, limit: f64, safe: f64| {
        let last = limit - span - pad;
        if last < pad {
            return (limit - span) * 0.5;
        }
        wanted.clamp(pad, (last - safe).max(pad))
    };
    let (x, y) = origin(caption, block);
    let x = fit(x, block.0, canvas.0, 0.0);
    let y = fit(y, block.1, canvas.1, canvas.1 * 0.05);
    let free = |top: f64| {
        occupied.iter().all(|r| {
            r[2] <= x - pad
                || r[0] >= x + block.0 + pad
                || r[3] <= top - pad
                || r[1] >= top + block.1 + pad
        })
    };
    if free(y) {
        return (x, y);
    }
    // Seek a free row above the requested position, then below it.
    let above = occupied
        .iter()
        .map(|r| (r[1] - pad - block.1).floor())
        .filter(|&v| v >= pad && v < y && free(v))
        .reduce(f64::max);
    let below = || {
        occupied
            .iter()
            .map(|r| (r[3] + pad).ceil())
            .filter(|&v| v > y && v + block.1 + pad <= canvas.1 && free(v))
            .reduce(f64::min)
    };
    (x, above.or_else(below).unwrap_or(y))
}

pub(crate) fn origin(caption: &Caption, block: (f64, f64)) -> (f64, f64) {
    let style = &caption.style;
    (
        (style.x - block.0 / 2.0).round(),
        (style.y - block.1 / 2.0).round(),
    )
}

/// The look of each word of `caption` at its frame, as its animation says, in the order of the
/// words; none where it has no words or its style no animation, so that it is drawn whole.
fn looks(caption: &Caption) -> Vec<WordLook> {
    let animation = caption.style.animation;
    if animation == CaptionAnimation::None || caption.words.is_empty() {
        return Vec::new();
    }
    // Where each character begins, and where the text ends.
    let text = &caption.text;
    let starts: Vec<usize> = text
        .char_indices()
        .map(|(at, _)| at)
        .chain([text.len()])
        .collect();
    let byte = |index: u32| {
        usize::try_from(index)
            .ok()
            .and_then(|index| starts.get(index).copied())
            .unwrap_or(text.len())
    };
    caption
        .words
        .iter()
        .map(|word| {
            let bytes = byte(word.from)..byte(word.to);
            look(animation, word, caption.age, caption.style.highlight, bytes)
        })
        .collect()
}

/// The look of `word`, of the bytes `bytes` of the text, at the frame of a caption of
/// `animation`, `age` seconds after its subtitle began, whose highlight is `highlight`.
fn look(
    animation: CaptionAnimation,
    word: &CaptionWord,
    age: f32,
    highlight: [u8; 4],
    bytes: Range<usize>,
) -> WordLook {
    let said = word.said;
    let (seen, scale, fill) = match animation {
        CaptionAnimation::None => (true, 1.0, None),
        CaptionAnimation::WordHighlight => {
            let being = said > 0.0 && said < 1.0;
            let fill = being.then_some(Fill {
                color: highlight,
                share: 1.0,
            });
            (true, 1.0, fill)
        }
        CaptionAnimation::Karaoke => {
            let fill = (said > 0.0).then_some(Fill {
                color: highlight,
                share: said.min(1.0),
            });
            (true, 1.0, fill)
        }
        CaptionAnimation::Pop => (said > 0.0, popped(age - word.begins), None),
        CaptionAnimation::WordByWord => (said > 0.0, 1.0, None),
    };
    WordLook {
        bytes,
        seen,
        scale,
        fill,
    }
}

/// How large a word is drawn under Pop `since` seconds after it began to be said, as a share of
/// its size: [`POP_FROM`] at once, growing fast and then slowly (a cubic easing out), and its
/// size from [`POP_SECONDS`] on.
fn popped(since: f32) -> f32 {
    if since.is_nan() {
        return POP_FROM;
    }
    let along = (since / POP_SECONDS).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - along).powi(3);
    POP_FROM + (1.0 - POP_FROM) * eased
}

/// How far `word` is said at frame `after` of its subtitle (0 its first), taken at the middle of
/// the frame: 0 before its first frame, 1 after its last, and between on its frames; a word of
/// no frames is said all at once, at its frame.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "frames of a subtitle, and a share from 0 to 1"
)]
fn said(word: &CueWord, after: i64) -> f32 {
    if word.length <= 0 {
        return if after >= word.at { 1.0 } else { 0.0 };
    }
    let into = after.saturating_sub(word.at) as f64 + 0.5;
    (into / word.length as f64).clamp(0.0, 1.0) as f32
}

/// How many seconds `frames` frames of `rate` last.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "frames of a subtitle, some minutes of them at most"
)]
fn seconds(frames: i64, rate: Rate) -> f32 {
    (frames as f64 * f64::from(rate.den) / f64::from(rate.num.max(1))) as f32
}

#[cfg(test)]
mod tests {
    //! The bounds below of counts and shares of pixels are guesses until the tests run (the
    //! letters are those of the fonts of the system):
    //!
    //! | bound | what |
    //! |---|---|
    //! | 20 | the fewest pixels of a word of four letters 36 pixels high |
    //! | 0.3 to 0.6 | where across the lit letters of a word filled 0.45 its fill ends |
    //! | 0.4 to 0.62 | how wide a word drawn at half its size is, of its width |
    //! | 3 | how far apart, in pixels, the middles of a word drawn at two sizes are |

    use clavilux_model::captions::{CaptionBox, CaptionOutline};
    use clavilux_model::project::Rgba;
    use clavilux_model::shared::shared;

    use super::*;
    use crate::text::{draw, lay_out};

    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLACK: [u8; 4] = [0, 0, 0, 255];

    /// 25 frames a second: a frame lasts 0.04 seconds.
    const RATE: Rate = Rate { num: 25, den: 1 };

    /// A canvas of 1920 × 1080: letters a twentieth of its height are 54 pixels high.
    const CANVAS: (u32, u32) = (1920, 1080);

    /// A style of white letters a twentieth of the height of the picture high, the word being
    /// said red, centred in the middle of the picture, its words come by `animation`.
    fn styled(animation: CaptionAnimation) -> CaptionStyle {
        CaptionStyle {
            font: String::new(),
            size: 0.05,
            color: Rgba(WHITE),
            highlight: Rgba(RED),
            outline: None,
            background: None,
            x: 0.5,
            y: 0.5,
            align: TextAlign::Center,
            animation,
        }
    }

    fn word(from: u32, to: u32, at: i64, length: i64) -> CueWord {
        CueWord {
            from,
            to,
            at,
            length,
        }
    }

    /// A subtitle from frame 100, for 30 frames, saying "one two three": its words said from
    /// frame 0 of it for 10 frames, from frame 10 for 5, and at frame 20 for none.
    fn cue() -> Cue {
        Cue {
            id: "q1".into(),
            start: 100,
            length: 30,
            text: "one two three".into(),
            words: vec![word(0, 3, 0, 10), word(4, 7, 10, 5), word(8, 13, 20, 0)],
        }
    }

    /// The caption of [`cue`] at frame `frame` of the timeline, in a style of `animation`.
    fn caption_at(animation: CaptionAnimation, frame: i64) -> Caption {
        Caption::of(&styled(animation), &cue(), frame, RATE, CANVAS)
    }

    /// Whether each of `got` is within a millionth of each of `wanted`.
    fn close(got: &[f32], wanted: &[f32]) -> bool {
        got.len() == wanted.len()
            && got
                .iter()
                .zip(wanted)
                .all(|(got, wanted)| (got - wanted).abs() < 1e-6)
    }

    #[test]
    fn a_style_is_drawn_in_pixels_of_its_canvas() {
        let mut style = styled(CaptionAnimation::Karaoke);
        style.font = "Georgia".into();
        style.outline = Some(CaptionOutline {
            color: Rgba(BLACK),
            width: 0.1,
        });
        style.background = Some(CaptionBox {
            color: Rgba([0, 0, 0, 128]),
            padding: 0.5,
            radius: 0.25,
        });
        (style.x, style.y) = (0.25, 0.9);
        let drawn = CaptionDrawn::of(&style, CANVAS);
        let near = |got: f64, wanted: f64| (got - wanted).abs() < 1e-9;
        // Letters 54 pixels high, a twentieth of 1080, the middle of the block at a quarter of
        // the width and 0.9 of the height.
        assert!(near(drawn.size, 54.0), "{drawn:?}");
        assert!(near(drawn.x, 480.0) && near(drawn.y, 972.0), "{drawn:?}");
        // The outline and the box as long as their shares of the letters.
        let outline = drawn.outline.unwrap();
        assert_eq!(outline.color, BLACK);
        assert!(near(outline.width, 5.4), "{outline:?}");
        let back = drawn.background.unwrap();
        assert_eq!(back.color, [0, 0, 0, 128]);
        assert!(
            near(back.padding, 27.0) && near(back.radius, 13.5),
            "{back:?}"
        );
        assert_eq!((drawn.color, drawn.highlight), (WHITE, RED));
        assert_eq!(drawn.font.as_deref(), Some("Georgia"));
        assert_eq!(
            (drawn.align, drawn.animation),
            (TextAlign::Center, CaptionAnimation::Karaoke)
        );
        // The engine's font where it names none, and neither outline nor box where it has none.
        let plain = CaptionDrawn::of(&styled(CaptionAnimation::None), (64, 36));
        assert_eq!(
            (plain.font, plain.outline, plain.background),
            (None, None, None)
        );
    }

    #[test]
    fn a_word_is_said_from_its_first_frame_to_its_last_each_taken_at_its_middle() {
        let said = |frame: i64| -> Vec<f32> {
            let caption = caption_at(CaptionAnimation::WordHighlight, frame);
            caption.words.iter().map(|word| word.said).collect()
        };
        // The first frame of the subtitle: the middle of the first of the ten frames of "one".
        assert!(close(&said(100), &[0.05, 0.0, 0.0]), "{:?}", said(100));
        assert!(close(&said(109), &[0.95, 0.0, 0.0]), "{:?}", said(109));
        assert!(close(&said(110), &[1.0, 0.1, 0.0]), "{:?}", said(110));
        assert!(close(&said(114), &[1.0, 0.9, 0.0]), "{:?}", said(114));
        // A word of no frames is said all at once, at its frame.
        assert!(close(&said(119), &[1.0, 1.0, 0.0]), "{:?}", said(119));
        assert!(close(&said(120), &[1.0, 1.0, 1.0]), "{:?}", said(120));
        // When each begins, and how long since the subtitle began, in seconds of 25 frames.
        let caption = caption_at(CaptionAnimation::WordHighlight, 110);
        let begins: Vec<f32> = caption.words.iter().map(|word| word.begins).collect();
        assert!(close(&begins, &[0.0, 0.4, 0.8]), "{begins:?}");
        assert!(close(&[caption.age], &[0.4]), "{}", caption.age);
        assert_eq!(caption.text, "one two three");
        assert_eq!((caption.words[1].from, caption.words[1].to), (4, 7));
    }

    #[test]
    fn word_highlight_colours_the_word_being_said_and_none_between_words() {
        let filled = |frame: i64| -> Vec<Option<Fill>> {
            let caption = caption_at(CaptionAnimation::WordHighlight, frame);
            looks(&caption).into_iter().map(|look| look.fill).collect()
        };
        let red = Some(Fill {
            color: RED,
            share: 1.0,
        });
        assert_eq!(filled(100), [red, None, None]);
        assert_eq!(filled(109), [red, None, None]);
        assert_eq!(filled(110), [None, red, None]);
        // Between the second word and the third none is said; and the third, of no frames, is
        // never being said.
        assert_eq!(filled(117), [None, None, None]);
        assert_eq!(filled(125), [None, None, None]);
        // Every word is seen, as large as it is laid out.
        let caption = caption_at(CaptionAnimation::WordHighlight, 105);
        assert!(looks(&caption)
            .iter()
            .all(|look| look.seen && (look.scale - 1.0).abs() < f32::EPSILON));
    }

    #[test]
    fn karaoke_fills_the_words_said_and_the_one_being_said_as_far_as_it_is() {
        let shares = |frame: i64| -> Vec<f32> {
            let caption = caption_at(CaptionAnimation::Karaoke, frame);
            looks(&caption)
                .into_iter()
                .map(|look| look.fill.map_or(0.0, |fill| fill.share))
                .collect()
        };
        assert!(close(&shares(105), &[0.55, 0.0, 0.0]), "{:?}", shares(105));
        assert!(close(&shares(112), &[1.0, 0.5, 0.0]), "{:?}", shares(112));
        assert!(close(&shares(125), &[1.0, 1.0, 1.0]), "{:?}", shares(125));
        // In the colour of the highlight; none before a word is said.
        let caption = caption_at(CaptionAnimation::Karaoke, 105);
        let fills: Vec<Option<[u8; 4]>> = looks(&caption)
            .iter()
            .map(|look| look.fill.map(|fill| fill.color))
            .collect();
        assert_eq!(fills, [Some(RED), None, None]);
    }

    #[test]
    fn pop_and_word_by_word_draw_no_word_before_it_is_said() {
        // At frame 110 "one" is said and grown, "two" begins: half its size; "three" is not said.
        let pop = looks(&caption_at(CaptionAnimation::Pop, 110));
        let seen: Vec<bool> = pop.iter().map(|look| look.seen).collect();
        assert_eq!(seen, [true, true, false]);
        assert!(close(&[pop[0].scale, pop[1].scale], &[1.0, 0.5]), "{pop:?}");
        // A frame on, 0.04 seconds of 0.15, it has grown by more than its share of the time; by
        // 0.15 seconds it is whole.
        let next = looks(&caption_at(CaptionAnimation::Pop, 111))[1].scale;
        assert!(next > 0.5 + 0.5 * 0.04 / 0.15 && next < 1.0, "{next}");
        let grown = looks(&caption_at(CaptionAnimation::Pop, 114))[1].scale;
        assert!(close(&[grown], &[1.0]), "{grown}");
        assert!(pop.iter().all(|look| look.fill.is_none()));
        // Word by Word: the words said, as they are laid out; the others not seen.
        let by_word = looks(&caption_at(CaptionAnimation::WordByWord, 110));
        let seen: Vec<bool> = by_word.iter().map(|look| look.seen).collect();
        assert_eq!(seen, [true, true, false]);
        assert!(by_word
            .iter()
            .all(|look| look.fill.is_none() && (look.scale - 1.0).abs() < f32::EPSILON));
        let first: Vec<bool> = looks(&caption_at(CaptionAnimation::WordByWord, 100))
            .iter()
            .map(|look| look.seen)
            .collect();
        assert_eq!(first, [true, false, false]);
    }

    #[test]
    fn a_subtitle_without_words_or_of_no_animation_is_drawn_whole_in_its_style() {
        let mut bare = cue();
        bare.words.clear();
        let mut style = styled(CaptionAnimation::WordByWord);
        style.outline = Some(CaptionOutline {
            color: Rgba(BLACK),
            width: 0.1,
        });
        style.background = Some(CaptionBox {
            color: Rgba([0, 0, 0, 128]),
            padding: 0.5,
            radius: 0.0,
        });
        let caption = Caption::of(&style, &bare, 100, RATE, CANVAS);
        assert_eq!(caption.words, [] as [CaptionWord; 0]);
        let drawn = spec(&caption, 1.0);
        assert_eq!(drawn.dress.words, [] as [WordLook; 0]);
        // In its style: its outline the stroke of a title, its box behind it, nothing of the
        // outline of subtitles.
        assert_eq!(drawn.dress.stroke.map(|stroke| stroke.color), Some(BLACK));
        assert!(drawn
            .dress
            .stroke
            .is_some_and(|stroke| (stroke.width - 5.4).abs() < 1e-4));
        assert!(drawn
            .dress
            .background
            .is_some_and(|back| (back.padding - 27.0).abs() < 1e-4 && back.radius.abs() < 1e-6));
        assert_eq!(drawn.outline, 0);
        assert!((drawn.size - 54.0).abs() < 1e-4, "{}", drawn.size);
        assert_eq!(
            (drawn.text.as_str(), drawn.color, drawn.align),
            ("one two three", WHITE, TextAlign::Center)
        );
        // Laid out half as large, its lengths are half as long.
        let half = spec(&caption, 0.5);
        assert!((half.size - 27.0).abs() < 1e-4, "{}", half.size);
        assert!(half
            .dress
            .stroke
            .is_some_and(|stroke| (stroke.width - 2.7).abs() < 1e-4));
        // A style of no animation draws the words of a subtitle whole too.
        let still = caption_at(CaptionAnimation::None, 105);
        assert_eq!(still.words.len(), 3);
        assert_eq!(looks(&still), [] as [WordLook; 0]);
    }

    #[test]
    fn the_words_of_a_caption_are_cut_from_its_text_by_characters() {
        let cue = Cue {
            id: "q1".into(),
            start: 0,
            length: 10,
            text: "你好 world\n再见".into(),
            words: vec![word(0, 2, 0, 3), word(3, 8, 3, 3), word(9, 11, 6, 3)],
        };
        let caption = Caption::of(&styled(CaptionAnimation::WordByWord), &cue, 4, RATE, CANVAS);
        let bytes: Vec<Range<usize>> = looks(&caption).into_iter().map(|look| look.bytes).collect();
        assert_eq!(bytes, [0..6, 7..12, 13..19]);
    }

    #[test]
    fn the_block_of_a_caption_is_centred_where_its_style_puts_it_in_whole_pixels() {
        let caption = caption_at(CaptionAnimation::None, 100);
        assert_eq!(origin(&caption, (200.0, 60.0)), (860.0, 510.0));
        assert_eq!(origin(&caption, (201.0, 61.0)), (860.0, 510.0));
    }

    #[test]
    fn a_frame_shows_the_subtitles_of_tracks_without_a_style_as_it_did_and_others_as_captions() {
        let mut plain = Track::new("S1", TrackKind::Subtitle);
        plain.cues = vec![Cue {
            id: "q2".into(),
            start: 90,
            length: 20,
            text: "Plain".into(),
            words: Vec::new(),
        }];
        let mut animated = Track::new("S2", TrackKind::Subtitle);
        animated.cues = vec![cue()];
        let mut timeline = Timeline::new("t1", "Timeline 1", RATE);
        timeline.tracks = shared([plain.clone(), animated.clone()]);
        let cues_of = |timeline: &Timeline| -> Vec<String> {
            let cues: Vec<&Cue> = timeline
                .tracks
                .iter()
                .flat_map(|track| &track.cues)
                .collect();
            shown(timeline, &cues, 105, CANVAS).0
        };
        // No track has a style: each subtitle is a text, as a frame always showed it.
        assert_eq!(cues_of(&timeline), ["Plain", "one two three"]);
        // The second has one: its subtitle is a caption, and the first's a text as it was.
        animated.caption_style = Some(styled(CaptionAnimation::Karaoke));
        timeline.tracks = shared([plain, animated.clone()]);
        let cues: Vec<&Cue> = timeline
            .tracks
            .iter()
            .flat_map(|track| &track.cues)
            .collect();
        let (texts, captions) = shown(&timeline, &cues, 105, CANVAS);
        assert_eq!(texts, ["Plain"]);
        let wanted = Caption::of(
            &styled(CaptionAnimation::Karaoke),
            &cue(),
            105,
            RATE,
            CANVAS,
        );
        assert_eq!(captions, [wanted]);
        // A subtitle alike of a copy of the track is not of the timeline: a text.
        let copy = cue();
        let (texts, captions) = shown(&timeline, &[&copy], 105, CANVAS);
        assert_eq!(
            (texts, captions),
            (vec!["one two three".to_owned()], Vec::new())
        );
        // A track gives the captions of the subtitles that cover the frame, where it has a style.
        assert_eq!(
            of_track(&animated, 105, RATE, CANVAS),
            captions_of(&timeline)
        );
        assert_eq!(of_track(&animated, 130, RATE, CANVAS), [] as [Caption; 0]);
        assert_eq!(
            of_track(&timeline.tracks[0], 105, RATE, CANVAS),
            [] as [Caption; 0]
        );
    }

    /// The captions that `timeline` shows at frame 105, of the subtitles of all its tracks.
    fn captions_of(timeline: &Timeline) -> Vec<Caption> {
        let cues: Vec<&Cue> = timeline
            .tracks
            .iter()
            .flat_map(|track| &track.cues)
            .collect();
        shown(timeline, &cues, 105, CANVAS).1
    }

    /// A caption of "HHHH HHHH", letters 36 pixels high on a canvas 720 high, its two words of
    /// four letters each said for 10 frames from frames 0 and 10 of the subtitle, at frame
    /// `frame` of it, in a style of `animation`, with a black outline where `outlined`.
    fn two_words(animation: CaptionAnimation, frame: i64, outlined: bool) -> Caption {
        let mut style = styled(animation);
        if outlined {
            style.outline = Some(CaptionOutline {
                color: Rgba(BLACK),
                width: 0.1,
            });
        }
        let cue = Cue {
            id: "q1".into(),
            start: 0,
            length: 20,
            text: "HHHH HHHH".into(),
            words: vec![word(0, 4, 0, 10), word(5, 9, 10, 10)],
        };
        Caption::of(&style, &cue, frame, RATE, (1280, 720))
    }

    /// The whole of what `caption` draws, laid out a pixel to a pixel of the canvas: its width,
    /// and its pixels, R'G'B'A premultiplied, a row after another.
    fn drawn(caption: &Caption) -> (u32, Vec<[u8; 4]>) {
        let mut laid = lay_out(&spec(caption, 1.0));
        let (width, height) = laid.full();
        let raster = draw(&mut laid, [0, 0, width, height]);
        let mut pixels = Vec::new();
        for y in 0..raster.height as usize {
            let at = raster.start + y * raster.row as usize;
            pixels.extend_from_slice(&raster.pixels[at..at + raster.width as usize]);
        }
        (raster.width, pixels)
    }

    /// x0, y0, x1, y1 of the pixels of a text `width` wide that `keep` keeps, the last beyond;
    /// x0 above x1 where it keeps none.
    #[allow(clippy::cast_possible_truncation, reason = "pixels of a caption")]
    fn bounds(pixels: &[[u8; 4]], width: u32, keep: impl Fn(u32, [u8; 4]) -> bool) -> [u32; 4] {
        let mut found = [u32::MAX, u32::MAX, 0, 0];
        for (index, pixel) in pixels.iter().enumerate() {
            let (x, y) = (index as u32 % width, index as u32 / width);
            if keep(x, *pixel) {
                found = [
                    found[0].min(x),
                    found[1].min(y),
                    found[2].max(x + 1),
                    found[3].max(y + 1),
                ];
            }
        }
        found
    }

    #[test]
    fn a_caption_whose_words_are_all_as_they_are_laid_out_is_drawn_as_its_text_alone() {
        // Both words said, under Word by Word: seen, as large as they are, not filled.
        let animated = two_words(CaptionAnimation::WordByWord, 15, true);
        assert_ne!(looks(&animated), [] as [WordLook; 0]);
        let mut whole = animated.clone();
        whole.words.clear();
        assert_eq!(drawn(&animated), drawn(&whole));
    }

    #[test]
    fn a_word_not_yet_said_is_neither_drawn_nor_outlined_and_keeps_its_place() {
        let (width, before) = drawn(&two_words(CaptionAnimation::WordByWord, 5, true));
        let (whole_width, after) = drawn(&two_words(CaptionAnimation::WordByWord, 15, true));
        assert_eq!(width, whole_width, "the block is as wide");
        let middle = width / 2;
        let at = |x: u32| x < middle;
        // The first word, and its outline, as they are once the second is said.
        let first = |pixels: &[[u8; 4]]| -> Vec<[u8; 4]> {
            pixels
                .iter()
                .enumerate()
                .filter(|(index, _)| at(u32::try_from(*index).unwrap() % width))
                .map(|(_, pixel)| *pixel)
                .collect()
        };
        assert_eq!(first(&before), first(&after));
        // Nothing of the second, neither its letters nor its outline.
        let second = bounds(&before, width, |x, pixel| !at(x) && pixel[3] > 0);
        assert!(second[0] > second[2], "{second:?}");
        let said = bounds(&after, width, |x, pixel| !at(x) && pixel[3] > 0);
        assert!(said[0] < said[2], "{said:?}");
    }

    #[test]
    fn a_word_filled_partly_is_in_the_highlight_up_to_the_edge_of_its_fill() {
        let mut caption = two_words(CaptionAnimation::Karaoke, 4, false);
        // One word of the whole text, said 0.45 at frame 4.
        caption.text = "HHHHHHHH".into();
        caption.words.truncate(1);
        caption.words[0].to = 8;
        let (width, pixels) = drawn(&caption);
        let red = bounds(&pixels, width, |_, pixel| pixel[0] > 128 && pixel[1] < 64);
        let white = bounds(&pixels, width, |_, pixel| pixel[1] > 128);
        let lit = bounds(&pixels, width, |_, pixel| pixel[3] > 128);
        assert!(red[0] < red[2] && white[0] < white[2], "{red:?} {white:?}");
        // The red from the left, the white after it.
        assert!(red[2] <= white[0] + 1, "{red:?} {white:?}");
        let along = f64::from(red[2] - lit[0]) / f64::from(lit[2] - lit[0]);
        assert!((0.3..=0.6).contains(&along), "{along}: {red:?} in {lit:?}");
    }

    #[test]
    fn a_word_popping_in_is_drawn_smaller_about_its_middle_and_the_others_where_they_are() {
        // At frame 10 the second word begins: half its size; at 15, 0.2 seconds on, its size.
        let (width, small) = drawn(&two_words(CaptionAnimation::Pop, 10, false));
        let (whole_width, grown) = drawn(&two_words(CaptionAnimation::Pop, 15, false));
        assert_eq!(width, whole_width);
        let middle = width / 2;
        let second =
            |pixels: &[[u8; 4]]| bounds(pixels, width, |x, pixel| x > middle && pixel[3] > 128);
        let (small_word, word) = (second(&small), second(&grown));
        let ratio = f64::from(small_word[2] - small_word[0]) / f64::from(word[2] - word[0]);
        assert!(
            (0.4..=0.62).contains(&ratio),
            "{ratio}: {small_word:?} of {word:?}"
        );
        let centre = |found: [u32; 4]| (found[0] + found[2], found[1] + found[3]);
        let (small_centre, centre) = (centre(small_word), centre(word));
        assert!(
            small_centre.0.abs_diff(centre.0) <= 6 && small_centre.1.abs_diff(centre.1) <= 6,
            "{small_word:?} about {word:?}"
        );
        // The first word is drawn as it is.
        let first =
            |pixels: &[[u8; 4]]| bounds(pixels, width, |x, pixel| x < middle && pixel[3] > 128);
        assert_eq!(first(&small), first(&grown));
    }
}

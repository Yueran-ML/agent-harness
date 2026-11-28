//! Subtitles made from transcripts, and the styles that they are drawn in: the project's
//! Subtitles and Transcription settings (Reference Manual 20, p. 161), which Create Subtitles
//! from Audio starts from ([`SubtitleSettings`]); the words of a subtitle made from a transcript,
//! each a run of characters of its text and when it is said ([`CueWord`]); and the style of a
//! track of subtitles, which animates its words (AI Animated Subtitles, [`CaptionStyle`]). A track
//! with no style draws its subtitles as it always did.

use serde::{Deserialize, Serialize};

use crate::ai::{chars_within, range, within};
use crate::ops::OpError;
use crate::project::{Rgba, TextAlign};

/// The most characters of the family of the font of a style.
pub const LONGEST_FONT: usize = 256;

/// Project Settings > Subtitles and Transcription (p. 161).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubtitleSettings {
    /// Max Characters Per Line: 1..=200, 60.
    #[serde(default = "sixty")]
    pub max_line: u32,
    /// Minimum Caption Duration in milliseconds: 0..=60000, 3000.
    #[serde(default = "three_thousand")]
    pub min_duration_ms: u32,
    /// Maximum Characters Per Second: 1..=100, 30.
    #[serde(default = "thirty")]
    pub max_per_second: u32,
    /// Lines: 1 or 2, 1.
    #[serde(default = "one")]
    pub lines: u8,
    /// Gap Between Subtitles in frames: 0..=100, 0.
    #[serde(default)]
    pub gap_frames: u32,
    /// Transcription Language: a short BCP 47 tag, or empty for Auto.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
}

impl Default for SubtitleSettings {
    fn default() -> Self {
        Self {
            max_line: sixty(),
            min_duration_ms: three_thousand(),
            max_per_second: thirty(),
            lines: one(),
            gap_frames: 0,
            language: String::new(),
        }
    }
}

impl SubtitleSettings {
    /// Whether they are the defaults: such are not written.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Check them: each within the bounds that its comment gives, and a language that is a
    /// short tag of BCP 47 (a language of 2 or 3 letters, then subtags of 1 to 8 letters and
    /// digits, each after a `-`, in at most 35 characters) or empty.
    ///
    /// # Errors
    /// [`OpError::OutOfRange`] of `subtitle_settings`.
    pub fn check(&self) -> Result<(), OpError> {
        let fits = (1..=200).contains(&self.max_line)
            && self.min_duration_ms <= 60_000
            && (1..=100).contains(&self.max_per_second)
            && (1..=2).contains(&self.lines)
            && self.gap_frames <= 100
            && is_language(&self.language);
        if fits {
            Ok(())
        } else {
            Err(range("subtitle_settings"))
        }
    }
}

/// A word of a subtitle made from a transcript (AI Animated Subtitles): which characters of its
/// text it is, and when it is said, in frames of the timeline after the subtitle's first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CueWord {
    /// Its first character in the text of the subtitle, counted in characters from 0.
    pub from: u32,
    /// The character after its last.
    pub to: u32,
    /// The frame that it begins to be said at, after the subtitle's first.
    pub at: i64,
    /// How many frames it is said for.
    pub length: i64,
}

/// Check the words of a subtitle against its text and its length: each word is of one character
/// of `text` at least, within it (by characters, not bytes), after the word before it and not
/// over it; and each is said from a frame at or after the subtitle's first (`at` of 0 or more),
/// for no frames or more, and ends within the subtitle (`at + length` of at most `length` of the
/// subtitle).
///
/// # Errors
/// [`OpError::OutOfRange`] of `words`.
pub fn check_words(words: &[CueWord], text: &str, length: i64) -> Result<(), OpError> {
    let characters = text.chars().count();
    let mut free = 0;
    for word in words {
        let (from, to) = (char_index(word.from), char_index(word.to));
        let ends = word.at.checked_add(word.length);
        let fits = free <= from
            && from < to
            && to <= characters
            && word.at >= 0
            && word.length >= 0
            && ends.is_some_and(|end| end <= length);
        if !fits {
            return Err(range("words"));
        }
        free = to;
    }
    Ok(())
}

/// The style of a track of subtitles (AI Animated Subtitles): drawn in the preview and burned
/// in; plain subtitles (no style) are drawn as they always were.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionStyle {
    /// The family of the font, or empty for the engine's: at most [`LONGEST_FONT`] characters.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub font: String,
    /// The height of the letters as a share of the height of the picture: 0.01..=0.3.
    pub size: f64,
    /// The colour of the letters.
    pub color: Rgba,
    /// The colour of the word being said (Word Highlight, Karaoke).
    pub highlight: Rgba,
    /// The outline about the letters, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<CaptionOutline>,
    /// The box behind the lines, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<CaptionBox>,
    /// The centre of the block of lines across the picture, as a share of its width: 0..=1.
    pub x: f64,
    /// The centre of the block of lines down the picture, as a share of its height: 0..=1.
    pub y: f64,
    /// How the lines are aligned.
    pub align: TextAlign,
    /// How the words come as they are said: none unless it is given.
    #[serde(default)]
    pub animation: CaptionAnimation,
}

/// The outline about the letters of a style.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionOutline {
    /// Its colour.
    pub color: Rgba,
    /// Its width, as a share of the size of the letters: 0..=0.5.
    pub width: f64,
}

/// The box behind the lines of a style.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionBox {
    /// Its colour.
    pub color: Rgba,
    /// How far it reaches past the lines, as a share of the size of the letters: 0..=2.
    pub padding: f64,
    /// The radius of its corners, as a share of the size of the letters: 0..=2.
    pub radius: f64,
}

/// How the words of a styled subtitle come as they are said.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptionAnimation {
    /// Every word at once, as it is.
    #[default]
    None,
    /// The word being said in the colour of the highlight.
    WordHighlight,
    /// Each word scaled in as it is said.
    Pop,
    /// The words filled with the colour of the highlight as they are said.
    Karaoke,
    /// The words shown as they are said.
    WordByWord,
}

impl CaptionStyle {
    /// Check it: a font of at most [`LONGEST_FONT`] characters; a size from 0.01 to 0.3; an
    /// outline of a width from 0 to 0.5; a box of a padding and a radius from 0 to 2; and a
    /// centre within the picture, x and y from 0 to 1: each a finite number.
    ///
    /// # Errors
    /// [`OpError::OutOfRange`] of `caption_style`.
    pub fn check(&self) -> Result<(), OpError> {
        let outline = self
            .outline
            .as_ref()
            .is_none_or(|outline| within(outline.width, 0.0, 0.5));
        let background = self
            .background
            .as_ref()
            .is_none_or(|each| within(each.padding, 0.0, 2.0) && within(each.radius, 0.0, 2.0));
        let fits = chars_within(&self.font, 0, LONGEST_FONT)
            && within(self.size, 0.01, 0.3)
            && outline
            && background
            && within(self.x, 0.0, 1.0)
            && within(self.y, 0.0, 1.0);
        if fits {
            Ok(())
        } else {
            Err(range("caption_style"))
        }
    }
}

/// The place of a character that a word names, as a count of characters.
fn char_index(at: u32) -> usize {
    usize::try_from(at).unwrap_or(usize::MAX)
}

/// Whether a tag is empty or a short tag of BCP 47: a language of 2 or 3 letters, and then
/// subtags of 1 to 8 letters and digits, each after a `-`, in at most 35 characters.
fn is_language(tag: &str) -> bool {
    if tag.is_empty() {
        return true;
    }
    let mut parts = tag.split('-');
    let language = parts.next().unwrap_or_default();
    tag.len() <= 35
        && (2..=3).contains(&language.len())
        && language.bytes().all(|byte| byte.is_ascii_alphabetic())
        && parts.all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

const fn sixty() -> u32 {
    60
}

const fn three_thousand() -> u32 {
    3000
}

const fn thirty() -> u32 {
    30
}

const fn one() -> u8 {
    1
}

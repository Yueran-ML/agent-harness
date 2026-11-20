//! The names of the files that the jobs of the queue write (plan T9, Q2): the name of a file
//! may hold variables, written `{timeline}`, as the names of exported photos are
//! (`crate::photo::export`), which are filled when the job starts.
//!
//! | variable | what it is filled with |
//! |---|---|
//! | `{timeline}` | the name of the timeline |
//! | `{project}` | the name of the folder of the project |
//! | `{preset}` | the name of the preset that the job was made from; nothing where it was made from none |
//! | `{codec}` | the codec of the picture (`h264`), or of the sound of a job of sound alone |
//! | `{resolution}` | the size of the picture of the file, `1920x1080` |
//! | `{width}`, `{height}` | each side of it |
//! | `{fps}` | the frames a second of the timeline: `25`, `29.97`, `23.976` |
//! | `{date}` | the day the job starts, `2026-11-20` |
//! | `{time}` | the time of the day it starts, `153045` |
//! | `{counter}` | the first number from `001` whose file is not there yet |
//! | `{clip}`, `{reel}`, `{index}`, `{track}`, `{stem}` | of a job that renders each clip as a file of its own (`mode: "clips"`) alone: left as they are, for the export to fill for each clip |
//!
//! A variable is named in any case of its letters, and by the name that `DaVinci Resolve` has for
//! it too (`{Timeline Name}`, `{Render Resolution}`). The name that the variables make is made
//! safe as the name of a file ([`safe`]), as `fileNameOf` of the desktop and the names of
//! exported photos are. Only the name is a pattern: the folder is taken as it is written, and so
//! is the extension, what follows the last dot of the name.
//!
//! # The names of the clips
//!
//! The export of each clip as a file of its own names its files by a pattern of its own
//! (`clips.name` of `render.start`), which takes exactly `{stem}`, `{index}`, `{clip}`, `{reel}`
//! and `{track}`. The queue works its own variables out first and hands that pattern on with
//! only those five left in it ([`Pattern::clips_name`]): what a variable of the queue is filled
//! with is written into it plainly, without a brace or a stroke of a folder.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::rpc::Fault;

/// The longest that a name is made, in characters, before its extension.
const LONGEST: usize = 180;

/// The most numbers that `{counter}` is tried with.
const MOST_COUNT: u32 = 9999;

/// What a name is filled with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variable {
    Timeline,
    Project,
    Preset,
    Codec,
    Resolution,
    Width,
    Height,
    Fps,
    Date,
    Time,
    Counter,
    Clip,
    Reel,
    Index,
    Track,
    Stem,
}

impl Variable {
    /// Whether it is of each clip of an export of clips, filled by the export and not by the
    /// queue.
    #[must_use]
    pub fn of_a_clip(self) -> bool {
        matches!(
            self,
            Self::Clip | Self::Reel | Self::Index | Self::Track | Self::Stem
        )
    }

    /// The name that it is written by.
    #[must_use]
    pub fn name(self) -> &'static str {
        NAMES
            .iter()
            .find(|(_, variable)| *variable == self)
            .map_or("", |(name, _)| *name)
    }
}

/// The variables by their names, and by those that `DaVinci Resolve` has for them, in lower case
/// with `_` for each blank.
const NAMES: [(&str, Variable); 25] = [
    ("timeline", Variable::Timeline),
    ("project", Variable::Project),
    ("preset", Variable::Preset),
    ("codec", Variable::Codec),
    ("resolution", Variable::Resolution),
    ("width", Variable::Width),
    ("height", Variable::Height),
    ("fps", Variable::Fps),
    ("date", Variable::Date),
    ("time", Variable::Time),
    ("counter", Variable::Counter),
    ("clip", Variable::Clip),
    ("reel", Variable::Reel),
    ("index", Variable::Index),
    ("track", Variable::Track),
    ("stem", Variable::Stem),
    ("timeline_name", Variable::Timeline),
    ("project_name", Variable::Project),
    ("render_codec", Variable::Codec),
    ("render_resolution", Variable::Resolution),
    ("frame_rate", Variable::Fps),
    ("current_date", Variable::Date),
    ("current_time", Variable::Time),
    ("clip_name", Variable::Clip),
    ("reel_name", Variable::Reel),
];

/// A piece of a pattern of names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Filled(Variable),
}

/// A pattern of names: text and variables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern(pub Vec<Piece>);

/// The refusal of a pattern whose braces are not those of variables (`-32602`, `name`).
fn bad_pattern(message: String) -> Fault {
    Fault::params(message).with_data(json!({"reason": "name"}))
}

impl Pattern {
    /// The pattern written `text`.
    ///
    /// # Errors
    /// It names a variable that is none (`-32602`, `variable`, with the name), or has a brace
    /// that is not of one (`-32602`, `name`).
    pub fn parse(text: &str) -> Result<Pattern, Fault> {
        let mut pieces = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let brace = rest.find(['{', '}']).unwrap_or(rest.len());
            if brace > 0 {
                pieces.push(Piece::Text(rest[..brace].to_owned()));
            }
            rest = &rest[brace..];
            if rest.is_empty() {
                break;
            }
            if rest.starts_with('}') {
                return Err(bad_pattern(format!(
                    "the name {text:?} has a }} that ends nothing"
                )));
            }
            let end = rest.find('}').ok_or_else(|| {
                bad_pattern(format!("the name {text:?} has a {{ that is not ended"))
            })?;
            let written = &rest[1..end];
            let name = written.trim().to_lowercase().replace(' ', "_");
            let variable = NAMES
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, variable)| *variable)
                .ok_or_else(|| {
                    Fault::params(format!(
                        "the name {text:?} names {{{written}}}, which is no variable of the name \
                         of a file"
                    ))
                    .with_data(json!({"reason": "variable", "variable": written}))
                })?;
            pieces.push(Piece::Filled(variable));
            rest = &rest[end + 1..];
        }
        Ok(Pattern(pieces))
    }

    /// The pattern of the name of a file `file`, and its extension (what follows its last dot,
    /// where that holds no brace), which is no part of the pattern.
    ///
    /// # Errors
    /// As [`Pattern::parse`].
    pub fn of_file(file: &str) -> Result<(Pattern, Option<String>), Fault> {
        match file.rsplit_once('.') {
            Some((stem, extension))
                if !stem.is_empty() && !extension.is_empty() && !extension.contains(['{', '}']) =>
            {
                Ok((Pattern::parse(stem)?, Some(extension.to_owned())))
            }
            _ => Ok((Pattern::parse(file)?, None)),
        }
    }

    /// Whether it is filled with `variable`.
    #[must_use]
    pub fn has(&self, variable: Variable) -> bool {
        self.0.contains(&Piece::Filled(variable))
    }

    /// The variables that it is filled with, each once, in the order they are written, by
    /// their names.
    #[must_use]
    pub fn variables(&self) -> Vec<&'static str> {
        let mut found = Vec::new();
        for piece in &self.0 {
            if let Piece::Filled(variable) = piece {
                if !found.contains(&variable.name()) {
                    found.push(variable.name());
                }
            }
        }
        found
    }

    /// The first of what it is filled with that is of each clip of an export of clips.
    #[must_use]
    pub fn of_a_clip(&self) -> Option<Variable> {
        self.0.iter().find_map(|piece| match piece {
            Piece::Filled(variable) if variable.of_a_clip() => Some(*variable),
            _ => None,
        })
    }

    /// It without what is of each clip.
    #[must_use]
    pub fn without_clips(&self) -> Pattern {
        Pattern(
            self.0
                .iter()
                .filter(|piece| !matches!(piece, Piece::Filled(variable) if variable.of_a_clip()))
                .cloned()
                .collect(),
        )
    }

    /// The name that it makes of `facts`, `{counter}` being `counter`, made safe ([`safe`]);
    /// `export` where it makes nothing. What is of each clip makes nothing of it.
    #[must_use]
    pub fn name(&self, facts: &Facts, counter: u32) -> String {
        let mut name = String::new();
        for piece in &self.0 {
            match piece {
                Piece::Text(text) => name.push_str(text),
                Piece::Filled(variable) => name.push_str(&facts.filled(*variable, counter)),
            }
        }
        let made = safe(&name);
        if made.is_empty() {
            "export".to_owned()
        } else {
            made
        }
    }

    /// The pattern of the names of the clips of an export of clips (`clips.name` of
    /// `render.start`) that it makes of `facts`: what is of each clip left as it is written
    /// (`{clip}`), and each variable of the queue filled, plainly, so that nothing of what it
    /// is filled with is read as a part of that pattern or as a folder.
    #[must_use]
    pub fn clips_name(&self, facts: &Facts) -> String {
        let mut name = String::new();
        for piece in &self.0 {
            match piece {
                Piece::Text(text) => name.push_str(text),
                Piece::Filled(variable) if variable.of_a_clip() => {
                    let _ = write!(name, "{{{}}}", variable.name());
                }
                Piece::Filled(variable) => {
                    for c in facts.filled(*variable, 1).chars() {
                        let plain = !matches!(c, '{' | '}' | '/' | '\\');
                        name.push(if plain { c } else { '_' });
                    }
                }
            }
        }
        name
    }

    /// The file in `folder` that it names of `facts`, with `extension`: where it has a
    /// `{counter}`, the first from 1 that `taken` does not say is taken (the last tried, where
    /// all are).
    #[must_use]
    pub fn file(
        &self,
        folder: &Path,
        extension: Option<&str>,
        facts: &Facts,
        taken: impl Fn(&Path) -> bool,
    ) -> PathBuf {
        let at = |counter: u32| {
            let name = self.name(facts, counter);
            folder.join(match extension {
                Some(extension) => format!("{name}.{extension}"),
                None => name,
            })
        };
        if !self.has(Variable::Counter) {
            return at(1);
        }
        (1..=MOST_COUNT)
            .map(&at)
            .find(|path| !taken(path))
            .unwrap_or_else(|| at(MOST_COUNT))
    }
}

/// What a name is made of.
#[derive(Clone, Debug, Default)]
pub struct Facts<'a> {
    pub timeline: &'a str,
    pub project: &'a str,
    pub preset: &'a str,
    pub codec: &'a str,
    pub width: u32,
    pub height: u32,
    /// The frames of the timeline in so many seconds.
    pub rate: (u32, u32),
    /// The seconds since 1970 by the clock of the place: those of UTC and the offset of the job.
    pub now: i64,
}

impl Facts<'_> {
    /// What `variable` is filled with, `{counter}` being `counter`; nothing, of what is of each
    /// clip of an export of clips.
    fn filled(&self, variable: Variable, counter: u32) -> String {
        let (year, month, day, hour, minute, second) = civil(self.now);
        match variable {
            Variable::Timeline => self.timeline.to_owned(),
            Variable::Project => self.project.to_owned(),
            Variable::Preset => self.preset.to_owned(),
            Variable::Codec => self.codec.to_owned(),
            Variable::Resolution => format!("{}x{}", self.width, self.height),
            Variable::Width => self.width.to_string(),
            Variable::Height => self.height.to_string(),
            Variable::Fps => fps(self.rate),
            Variable::Date => format!("{year:04}-{month:02}-{day:02}"),
            Variable::Time => format!("{hour:02}{minute:02}{second:02}"),
            Variable::Counter => format!("{counter:03}"),
            Variable::Clip
            | Variable::Reel
            | Variable::Index
            | Variable::Track
            | Variable::Stem => String::new(),
        }
    }
}

/// The frames a second of `rate` as they are said: `25`, `29.97`, `23.976`.
#[must_use]
pub fn fps(rate: (u32, u32)) -> String {
    let (num, den) = (u64::from(rate.0), u64::from(rate.1.max(1)));
    if num.is_multiple_of(den) {
        return (num / den).to_string();
    }
    let thousandths = (num * 1000 + den / 2) / den;
    let said = format!("{}.{:03}", thousandths / 1000, thousandths % 1000);
    said.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The year, month, day, hour, minute and second of `seconds` after 1970 (H. Hinnant's
/// `civil_from_days`).
#[must_use]
pub fn civil(seconds: i64) -> (i64, i64, i64, i64, i64, i64) {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day, rest / 3600, rest % 3600 / 60, rest % 60)
}

/// `seconds` after 1970 in RFC 3339, to the second, in UTC.
#[must_use]
pub fn rfc3339(seconds: i64) -> String {
    let (year, month, day, hour, minute, second) = civil(seconds);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// `name` made safe as the name of a file on Windows, macOS and Linux, as the names of exported
/// photos are (`crate::photo::export`): what a name cannot hold (`<>:"/\|?*`, controls) made
/// `_`, white space at its ends and dots at its end taken away, a name of a device of Windows
/// (`CON`, `NUL`, `COM1` …) given a `_`, and cut to 180 characters.
#[must_use]
pub fn safe(name: &str) -> String {
    let made: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .take(LONGEST)
        .collect();
    // Windows takes no name that ends in a dot or a blank, however many of either there are.
    let mut made = made
        .trim_start()
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace())
        .to_owned();
    let stem = made
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if device {
        made.push('_');
    }
    made
}

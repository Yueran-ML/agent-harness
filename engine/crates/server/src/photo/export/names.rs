//! The names of exported files: made from a pattern of the original's name and what the photo
//! is ([`Pattern`]), made safe as the name of a file ([`safe`]), and kept from those that are
//! there, from those of the media of the project and from those that the export wrote before
//! ([`Names`]).
//!
//! # Collisions
//!
//! A name taken (a file or anything else there, the file of media of the project or of its
//! proxy, or a name that this export gave another photo, in any case of its letters) is made
//! another by ` (2)`, ` (3)` and on, before its extension. With `overwrite`, a file that is
//! there is replaced, but never the file of media or a name that the export gave another photo.
//! The file is written beside where it goes under a name of its own, and put in its place once
//! it is whole: without `overwrite` it is put there only where nothing is there by then (a file
//! made there meanwhile makes it take the next name), so that nothing is ever written over that
//! was not asked to be; a file that is not made whole (the export failed or was cancelled) is
//! taken away.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::json;
use tempfile::{NamedTempFile, TempPath};

use crate::paths::plain;
use crate::render::output::identity;
use crate::rpc::{self, Fault};

/// The longest that a name is made, in characters, before its suffix, its number and its
/// extension.
const LONGEST: usize = 180;

/// How many numbers a name is tried with before the export gives up on it.
const MOST_TRIES: u32 = 10_000;

/// A piece of a pattern of names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// `{name}`: the name of the original's file, without its extension.
    Name,
    /// `{photo}`: the photo's id.
    Photo,
    /// `{version}`: the name of its current version.
    Version,
    /// `{index}`: its place in the export, from 1, with as many figures as the last.
    Index,
    /// `{title}`: its title.
    Title,
    /// `{date}`: the day it was taken, `YYYY-MM-DD`.
    Date,
}

/// A pattern of names: text and `{name}`, `{photo}`, `{version}`, `{index}`, `{title}`,
/// `{date}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern(pub Vec<Piece>);

impl Default for Pattern {
    fn default() -> Pattern {
        Pattern(vec![Piece::Name])
    }
}

/// The refusal of a pattern of names that cannot be read.
fn bad_pattern(message: String) -> Fault {
    Fault::params(message).with_data(json!({"reason": "name"}))
}

impl Pattern {
    /// The pattern written `text`.
    ///
    /// # Errors
    /// It names what is not one of the six, or has a brace that is not of one (`-32602`,
    /// `name`).
    pub fn parse(text: &str) -> Result<Pattern, Fault> {
        let mut pieces = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let brace = rest.find(['{', '}']).unwrap_or(rest.len());
            if brace > 0 {
                if rest[..brace].chars().any(|c| {
                    c.is_control()
                        || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
                }) {
                    return Err(bad_pattern("the name pattern contains a path separator or another invalid file name character".to_owned()));
                }
                pieces.push(Piece::Text(rest[..brace].to_owned()));
            }
            rest = &rest[brace..];
            if rest.is_empty() {
                break;
            }
            if rest.starts_with('}') {
                return Err(bad_pattern(format!(
                    "the pattern of names {text:?} has a }} that ends nothing"
                )));
            }
            let end = rest.find('}').ok_or_else(|| {
                bad_pattern(format!(
                    "the pattern of names {text:?} has a {{ that is not ended"
                ))
            })?;
            pieces.push(match &rest[1..end] {
                "name" => Piece::Name,
                "photo" => Piece::Photo,
                "version" => Piece::Version,
                "index" => Piece::Index,
                "title" => Piece::Title,
                "date" => Piece::Date,
                other => {
                    return Err(bad_pattern(format!(
                        "the pattern of names {text:?} names {{{other}}}, which is none of \
                         {{name}}, {{photo}}, {{version}}, {{index}}, {{title}} and {{date}}"
                    )))
                }
            });
            rest = &rest[end + 1..];
        }
        Ok(Pattern(pieces))
    }

    /// The name that it makes of `facts`, made safe ([`safe`]); the photo's id where it makes
    /// nothing.
    #[must_use]
    pub fn name(&self, facts: &Facts) -> String {
        let mut name = String::new();
        for piece in &self.0 {
            match piece {
                Piece::Text(text) => name.push_str(text),
                Piece::Name => name.push_str(facts.name),
                Piece::Photo => name.push_str(facts.photo),
                Piece::Version => name.push_str(facts.version),
                Piece::Index => {
                    let figures = facts.count.max(1).to_string().len();
                    let _ = write!(name, "{:0figures$}", facts.index);
                }
                Piece::Title => name.push_str(facts.title),
                Piece::Date => name.push_str(facts.date.unwrap_or("")),
            }
        }
        let made = safe(&name);
        if made.is_empty() {
            safe(facts.photo)
        } else {
            made
        }
    }
}

/// What a name is made of.
#[derive(Clone, Debug, Default)]
pub struct Facts<'a> {
    pub name: &'a str,
    pub photo: &'a str,
    pub version: &'a str,
    /// Its place in the export, from 1, and how many photos the export writes.
    pub index: usize,
    pub count: usize,
    pub title: &'a str,
    pub date: Option<&'a str>,
}

/// `name` made safe as the name of a file on Windows, macOS and Linux: what a name cannot hold
/// (`<>:"/\|?*`, controls) made `_`, white space at its ends and dots at its end taken away, a
/// name of a device of Windows (`CON`, `NUL`, `COM1` …) given a `_`, and cut to 180 characters.
#[must_use]
pub fn safe(name: &str) -> String {
    let mut made: String = name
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
    let trimmed = made
        .trim_start()
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace())
        .to_owned();
    made = trimmed;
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

/// The names of an export: where it writes, whether it writes over what is there, the files
/// that it must not write over, and the names it gave.
pub struct Names {
    folder: PathBuf,
    overwrite: bool,
    sources: HashSet<PathBuf>,
    given: HashSet<String>,
}

impl Names {
    /// The names of an export into `folder` (canonical), never onto the files of `sources` (the
    /// media of the project and their proxies).
    #[must_use]
    pub fn new(folder: PathBuf, overwrite: bool, sources: &[PathBuf]) -> Names {
        Names {
            folder,
            overwrite,
            sources: sources.iter().map(|source| identity(source)).collect(),
            given: HashSet::new(),
        }
    }

    /// The name of file `base`, `suffix` after it, of extension `extension`, numbered `number`
    /// (from 1, which has no number).
    fn file_name(base: &str, suffix: &str, number: u32, extension: &str) -> String {
        if number <= 1 {
            format!("{base}{suffix}.{extension}")
        } else {
            format!("{base}{suffix} ({number}).{extension}")
        }
    }

    /// Whether `path` may be written, and over what is there only with `overwrite`.
    fn free(&self, name: &str, path: &Path, overwrite: bool) -> bool {
        if self.given.contains(&name.to_lowercase()) || self.sources.contains(&identity(path)) {
            return false;
        }
        match fs::symlink_metadata(path) {
            Ok(meta) => overwrite && meta.file_type().is_file(),
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        }
    }

    /// The first of the names of `base` that may be written, from `number` on, and its number.
    fn first_free(
        &self,
        base: &str,
        suffix: &str,
        extension: &str,
        number: u32,
        overwrite: bool,
    ) -> Result<(PathBuf, u32), Fault> {
        for number in number..=MOST_TRIES {
            let name = Self::file_name(base, suffix, number, extension);
            let path = self.folder.join(&name);
            if self.free(&name, &path, overwrite) {
                return Ok((path, number));
            }
        }
        let folder = plain(self.folder.clone());
        Err(Fault::new(
            rpc::REFUSED,
            format!(
                "no name of {base}{suffix}.{extension} is free in {}",
                folder.display()
            ),
        )
        .with_data(json!({"reason": "exists", "path": folder.join(Self::file_name(base, suffix, 1, extension))})))
    }

    /// A file to write a photo into, in the folder where it goes.
    ///
    /// # Errors
    /// It cannot be made (`-32001`, `write`).
    pub fn staged(&self) -> Result<NamedTempFile, Fault> {
        tempfile::Builder::new()
            .prefix(".clavilux-photo-")
            .suffix(".part")
            .tempfile_in(&self.folder)
            .map_err(|error| {
                // After the reason, `tempfile` says the path of its file, which is canonical.
                let said = error.to_string();
                let why = said.split(" at path ").next().unwrap_or(&said);
                write_failed(&self.folder, &io::Error::new(error.kind(), why))
            })
    }

    /// Put `written`, the whole file of a photo, in its place as `base`, `suffix` after it, of
    /// `extension`: the first of its names that may be written (see the module). Gives where.
    ///
    /// # Errors
    /// No name is free (`-32001`, `exists`), or it cannot be put there (`-32001`, `write`).
    pub fn publish(
        &mut self,
        mut written: TempPath,
        base: &str,
        suffix: &str,
        extension: &str,
    ) -> Result<PathBuf, Fault> {
        let mut number = 1;
        loop {
            let (path, found) = self.first_free(base, suffix, extension, number, self.overwrite)?;
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let there = fs::symlink_metadata(&path).is_ok();
            let put = if self.overwrite && there {
                written.persist(&path)
            } else {
                crate::persist::persist_new(written, &path)
            };
            match put {
                Ok(()) => {
                    self.given.insert(name);
                    return Ok(path);
                }
                // Made there since it was found free: the next name.
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                    written = error.path;
                    number = found + 1;
                }
                Err(error) => return Err(write_failed(&path, &error.error)),
            }
        }
    }
}

/// The refusal of a file that cannot be written.
#[must_use]
pub fn write_failed(path: &Path, error: &io::Error) -> Fault {
    let path = plain(path.to_owned());
    Fault::new(
        rpc::REFUSED,
        format!("{} cannot be written: {error}", path.display()),
    )
    .with_data(json!({"reason": "write", "path": path}))
}

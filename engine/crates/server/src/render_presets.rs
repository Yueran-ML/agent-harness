//! Render presets (plan of phase 5, T10): the settings of an export under a name. Those that
//! come with the studio ([`builtin`]), and the user's own, which they save, rename, remove,
//! export to a file and import from one. A preset applied to a timeline gives the settings of a
//! job of the render queue, or of `render.start`.
//!
//! # A preset
//!
//! ```text
//! {"name": "YouTube 1080p", "note": "...", "extension": "mp4",
//!  "settings": {"codec": "h264", "quality": "high", "profile": "high",
//!               "size": {"width": 1920, "height": 1080, "scaling": "fit"},
//!               "bitrate": {"average": 8000000, "max": 12000000},
//!               "audio": {"codec": "aac", "bitrate": 320000, "rate": 48000}},
//!  "high_rate_bitrate": {"average": 12000000, "max": 18000000},
//!  "keyframe_seconds": 0.5, "quick_export": true}
//! ```
//!
//! `settings` are params of `render.start`, those that are of no one export: nothing of a
//! timeline, a file or a range ([`OF_AN_EXPORT`]), no bus of its sound, no tracks of its clips
//! and no picture of a watermark (a file of one computer). What else `render.start` takes, a
//! preset may hold: what is burned in (`burn_in`), HDR (`hdr`), another frame rate (`rate`,
//! `rate_conversion`), how subtitles are written (`subtitle_formats`), each clip as a file
//! (`mode`, `clips`). What a preset leaves out follows the timeline: its size, where
//! `settings` has no `size`; its frame rate, where it has no `rate`; and by the frame rate of
//! the film, the rate of bits above 30 frames a second (`high_rate_bitrate`) and the interval
//! of key frames (`keyframe_seconds`). A preset is checked as it is saved and as it is read: its
//! settings are read as `render.start` reads them, so that a preset says nothing that the
//! engine does not know.
//!
//! # The library
//!
//! The user's presets are this user's, shared by every project (Q16), as the presets of the
//! Photo page are: `%CLAVILUX_HOME%\render-presets`, else `%USERPROFILE%\.clavilux\render-presets`,
//! or the folder that `CLAVILUX_RENDER_PRESETS` names. Each is a file of JSON of its own,
//! `<id>.json`, which says what it is (`"format": "clavilux.render_preset"`); its id is the name
//! of its file, made of the name it was first saved under, and stays when it is renamed. A file
//! is written whole (beside itself, then put in its place). A file of the folder that is no
//! preset is listed as unusable, with why, and the others are listed all the same; a file whose
//! name begins with `._` is not listed at all, since it is the `AppleDouble` file that macOS
//! writes beside a preset on a volume that keeps no extended attributes
//! ([`clavilux_media::is_apple_double`]), and no id is made to begin so. No project names a
//! preset: a job keeps the settings that a preset gave it, and its name to read.

pub mod builtin;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use clavilux_model::Project;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};

use crate::legacy;
use crate::render_queue::names::safe;
use crate::render_queue::{blocking, params_or_default};
use crate::rpc::{self, Fault};
use crate::session::{self, Connection, Engine, Reply};
use builtin::PREFIX;

/// The variable that names the folder of the user's render presets.
pub const VARIABLE: &str = "CLAVILUX_RENDER_PRESETS";
/// What a file of the library says it is.
pub const PRESET_FORMAT: &str = "clavilux.render_preset";
/// What a file of presets, exported, says it is.
pub const FILE_FORMAT: &str = "clavilux.render_presets";
/// The version of both that this engine writes and reads.
pub const VERSION: u32 = 1;
/// The longest name of a preset, and the longest note, in characters.
const LONGEST_NAME: usize = 100;
const LONGEST_NOTE: usize = 1000;
/// The most bytes of a file that is read.
const MOST_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// The most presets of a file of presets, and of the library.
const MOST_IN_FILE: usize = 200;
const MOST_PRESETS: usize = 1000;
/// The params of `render.start` that are of one export, and of no preset.
pub const OF_AN_EXPORT: [&str; 7] = [
    "timeline",
    "path",
    "range",
    "replace",
    "revision",
    "subtitle_tracks",
    "start_timecode",
];
/// The least and the most seconds from a key frame to the next that a preset asks for.
const KEYFRAME_SECONDS: (f64, f64) = (0.1, 60.0);
/// The most frames from a key frame to the next that `render.start` takes.
const MOST_KEY_INTERVAL: f64 = 6000.0;
/// The frames a second above which a preset's rate of bits is its higher one.
const HIGH_RATE: f64 = 30.5;

/// One change of the library at a time in this engine.
static CHANGING: Mutex<()> = Mutex::new(());

/// The `bitrate` of `render.start`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bitrate {
    pub average: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u64>,
}

/// A preset: what it is saved as.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub name: String,
    /// What it is for and where its numbers are from, for a person to read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The extension of the file that it writes, in lower case, which says its container.
    pub extension: String,
    /// Params of `render.start`, but those of one export ([`OF_AN_EXPORT`]).
    pub settings: Map<String, Value>,
    /// The `bitrate` of a timeline of more than 30 frames a second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high_rate_bitrate: Option<Bitrate>,
    /// The seconds from a key frame to the next, made frames of the timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyframe_seconds: Option<f64>,
    /// Whether it is offered in Quick Export.
    #[serde(default)]
    pub quick_export: bool,
}

/// A preset as it is listed: one of the studio's or of the user's.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: String,
    pub builtin: bool,
    /// Of the studio's, `bilibili`, `douyin`, `youtube`, `master` or `audio`; of the user's,
    /// `user`.
    pub group: String,
    /// Of the studio's, whether its numbers are those that its platform publishes.
    pub official: Option<bool>,
    pub preset: Preset,
}

impl Listed {
    /// As `render.presets.list` gives it: the preset, with its id, whose it is and its group.
    #[must_use]
    pub fn json(&self) -> Value {
        let mut listed = serde_json::to_value(&self.preset).unwrap_or_else(|_| json!({}));
        listed["id"] = json!(self.id);
        listed["builtin"] = json!(self.builtin);
        listed["group"] = json!(self.group);
        if let Some(official) = self.official {
            listed["official"] = json!(official);
        }
        listed
    }

    fn of_studio(preset: builtin::Builtin) -> Listed {
        Listed {
            id: preset.id(),
            builtin: true,
            group: preset.group.to_owned(),
            official: Some(preset.official),
            preset: preset.preset,
        }
    }

    fn of_user(id: String, preset: Preset) -> Listed {
        Listed {
            id,
            builtin: false,
            group: "user".to_owned(),
            official: None,
            preset,
        }
    }
}

/// The folder of the library, where there is a home to put it in.
#[must_use]
pub fn folder() -> Option<PathBuf> {
    std::env::var_os(VARIABLE)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| crate::gallery::clavilux_home().map(|home| home.join("render-presets")))
}

/// The folder of the library.
///
/// # Errors
/// There is none (`-32002`, `render_presets`).
pub fn root() -> Result<PathBuf, Fault> {
    folder().ok_or_else(|| {
        Fault::new(
            rpc::CANNOT_READ,
            "there is no folder for render presets: set CLAVILUX_HOME or CLAVILUX_RENDER_PRESETS",
        )
        .with_data(json!({"reason": "render_presets"}))
    })
}

/// A fault of the folder of the library, or of a file of presets (`-32002`, `render_presets`).
fn library_fault(message: &str, path: &Path) -> Fault {
    Fault::new(rpc::CANNOT_READ, message.to_owned()).with_data(json!({
        "reason": "render_presets",
        "path": path.to_string_lossy(),
        "message": message,
    }))
}

/// A preset that is not there (`-32602`, `missing`).
fn missing(id: &str) -> Fault {
    Fault::params(format!("there is no render preset {id}"))
        .with_data(json!({"reason": "missing", "what": "preset", "id": id}))
}

/// A refusal of a change (`-32001`).
fn refused(reason: &str, message: &str, fields: Value) -> Fault {
    let mut data = json!({"reason": reason, "message": message});
    if let (Some(data), Value::Object(fields)) = (data.as_object_mut(), fields) {
        data.extend(fields);
    }
    Fault::new(rpc::REFUSED, message.to_owned()).with_data(data)
}

/// A preset of the studio, which is not changed (`-32001`, `builtin`).
fn builtin_refused(id: &str) -> Fault {
    refused(
        "builtin",
        &format!("the preset {id} comes with the studio and is not changed: save a copy of it"),
        json!({"id": id}),
    )
}

fn name_taken(name: &str) -> Fault {
    refused(
        "name_taken",
        &format!("there is a render preset named {name} already"),
        json!({"name": name}),
    )
}

/// A preset that is not one (`-32602`): its `reason`, and what is wrong with it.
fn not_one(reason: &str, message: String) -> Fault {
    Fault::params(message).with_data(json!({"reason": reason}))
}

/// A name of 1 to 100 characters, not all spaces and with no control; kept as it was given,
/// trimmed.
fn checked_name(name: &str) -> Result<String, Fault> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > LONGEST_NAME || name.chars().any(char::is_control)
    {
        return Err(Fault::params(format!(
            "a name of a render preset is of 1 to {LONGEST_NAME} characters"
        ))
        .with_data(json!({"reason": "out_of_range", "what": "name"})));
    }
    Ok(name.to_owned())
}

/// The settings of `preset` as `render.start` would be asked them, of a timeline `timeline`
/// into a file of its extension: read as that reads them.
fn as_asked(settings: &Map<String, Value>, extension: &str, timeline: &str) -> Result<(), String> {
    let mut asked = settings.clone();
    asked.insert("timeline".to_owned(), json!(timeline));
    asked.insert("path".to_owned(), json!(format!("preset.{extension}")));
    serde_json::from_value::<crate::render::Request>(Value::Object(asked))
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// A rate of bits that is one: a mean, and a most that is no less.
fn rate_is_one(rate: Bitrate) -> bool {
    rate.average > 0 && rate.max.is_none_or(|max| max >= rate.average)
}

/// `preset` as it is kept: its name trimmed, its extension in lower case, and all of it
/// checked.
///
/// # Errors
/// Its name or its note is too long (`-32602`, `out_of_range`); its extension is not one
/// (`extension`); its settings name what is of one export, are neither of a picture with a codec
/// and a quality nor of the sound alone, or are not read as `render.start` reads them
/// (`settings`); its size is not of even sides from 2 to 16384 (`size`); or what follows the
/// frame rate cannot (`video_bitrate`, `keyframe_interval`).
#[allow(
    clippy::too_many_lines,
    reason = "each thing that a preset may not be, in turn"
)]
pub fn checked(mut preset: Preset) -> Result<Preset, Fault> {
    preset.name = checked_name(&preset.name)?;
    let note = preset.note.trim().to_owned();
    preset.note = note;
    if preset.note.chars().count() > LONGEST_NOTE {
        return Err(Fault::params(format!(
            "a note of a render preset is of {LONGEST_NOTE} characters at the most"
        ))
        .with_data(json!({"reason": "out_of_range", "what": "note"})));
    }
    preset.extension = preset.extension.trim().to_ascii_lowercase();
    let extension = &preset.extension;
    if extension.is_empty()
        || extension.len() > 8
        || !extension.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return Err(not_one(
            "extension",
            "the extension of a render preset is of 1 to 8 letters and figures, as mp4".to_owned(),
        ));
    }
    let settings = &preset.settings;
    if let Some(key) = OF_AN_EXPORT.iter().find(|key| settings.contains_key(**key)) {
        return Err(not_one(
            "settings",
            format!("{key} is of one export, and of no preset"),
        ));
    }
    if settings
        .get("audio")
        .is_some_and(|audio| audio.get("bus").is_some())
    {
        return Err(not_one(
            "settings",
            "the bus of the sound is of one timeline, and of no preset".to_owned(),
        ));
    }
    // A picture of a file is a name of one computer, and the tracks of clips are of one
    // timeline.
    let names_a_file = settings
        .get("burn_in")
        .and_then(|burn| burn.get("watermark"))
        .is_some_and(|watermark| watermark.get("image").is_some());
    if names_a_file {
        return Err(not_one(
            "settings",
            "the picture of a watermark is a file of one computer, and of no preset: a preset \
             burns in a line of text"
                .to_owned(),
        ));
    }
    if settings
        .get("clips")
        .is_some_and(|clips| clips.get("tracks").is_some())
    {
        return Err(not_one(
            "settings",
            "the tracks whose clips are rendered are of one timeline, and of no preset".to_owned(),
        ));
    }
    let alone = settings.contains_key("video");
    let (codec, quality) = (
        settings.contains_key("codec"),
        settings.contains_key("quality"),
    );
    // The sound alone has neither; a picture has both.
    let fits = if alone {
        !codec && !quality
    } else {
        codec && quality
    };
    if !fits {
        return Err(not_one(
            "settings",
            "a render preset is of a picture, with a codec and a quality, or of the sound alone \
             (video null)"
                .to_owned(),
        ));
    }
    as_asked(settings, extension, "t").map_err(|error| {
        not_one(
            "settings",
            format!("the settings of a render preset are params of render.start: {error}"),
        )
    })?;
    if let Some(size) = settings.get("size") {
        let even = |side: &str| {
            size.get(side)
                .and_then(Value::as_u64)
                .is_some_and(|side| (2..=16384).contains(&side) && side.is_multiple_of(2))
        };
        if !even("width") || !even("height") {
            return Err(not_one(
                "size",
                "size: a picture is written with an even width and height from 2 to 16384"
                    .to_owned(),
            ));
        }
    }
    if let Some(rate) = preset.high_rate_bitrate {
        if !settings.contains_key("bitrate") || !rate_is_one(rate) {
            return Err(not_one(
                "video_bitrate",
                "high_rate_bitrate: a mean of bits and a most that is no less, of a preset that \
                 has a bitrate"
                    .to_owned(),
            ));
        }
    }
    if let Some(seconds) = preset.keyframe_seconds {
        let within =
            seconds.is_finite() && (KEYFRAME_SECONDS.0..=KEYFRAME_SECONDS.1).contains(&seconds);
        if !within || settings.contains_key("keyframe_interval") {
            return Err(not_one(
                "keyframe_interval",
                "keyframe_seconds: 0.1 to 60 seconds, of a preset that has no keyframe_interval"
                    .to_owned(),
            ));
        }
    }
    Ok(preset)
}

/// Write `bytes` to `path` whole: to a file beside it, then put in its place, the file beside it
/// taken away where that fails.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::durable::write(path, bytes)
}

/// The file of the library that holds the user's preset `id`: `<root>/<id>.json`. An id is the
/// name of a file, and nothing that leads out of the folder.
fn file_of(root: &Path, id: &str) -> Result<PathBuf, Fault> {
    if id.is_empty() || safe(id) != id {
        return Err(missing(id));
    }
    Ok(root.join(format!("{id}.json")))
}

/// The preset that the file `path` of the library holds.
fn read_file(path: &Path) -> Result<Preset, String> {
    let meta = fs::metadata(path).map_err(|error| error.to_string())?;
    if !meta.is_file() {
        return Err("it is not a file".to_owned());
    }
    if meta.len() > MOST_FILE_BYTES {
        return Err(format!("it is longer than {MOST_FILE_BYTES} bytes"));
    }
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let mut value: Value = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    let Some(members) = value.as_object_mut() else {
        return Err("it is not an object".to_owned());
    };
    // An older version wrote its own name (`legacy`).
    let format = members.remove("format");
    if format != Some(json!(PRESET_FORMAT)) && format != Some(json!(legacy::RENDER_PRESET_FORMAT)) {
        return Err(format!("it does not say that it is {PRESET_FORMAT}"));
    }
    let version = members.remove("version");
    if version != Some(json!(VERSION)) {
        return Err(format!(
            "it is of version {}, and this engine reads version {VERSION}",
            version.unwrap_or(Value::Null)
        ));
    }
    let preset: Preset = serde_json::from_value(value).map_err(|error| error.to_string())?;
    checked(preset).map_err(|fault| fault.message)
}

/// The user's presets, by their names, and the files of the folder that are none, each with
/// why: `{"id", "file", "message"}`. The `AppleDouble` files of the folder are neither.
fn read_all(root: &Path) -> Result<(Vec<Listed>, Vec<Value>), Fault> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((Vec::new(), Vec::new()))
        }
        Err(error) => {
            return Err(library_fault(
                &format!("cannot read the folder {}: {error}", root.display()),
                root,
            ))
        }
    };
    let (mut usable, mut unusable) = (Vec::new(), Vec::new());
    for entry in entries.flatten() {
        let path = entry.path();
        let json = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
        let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if !json || clavilux_media::is_apple_double(id) {
            continue;
        }
        match read_file(&path) {
            Ok(preset) => usable.push(Listed::of_user(id.to_owned(), preset)),
            Err(message) => unusable.push(json!({
                "id": id,
                "file": path.to_string_lossy(),
                "message": message,
            })),
        }
    }
    usable.sort_by_key(|listed| (listed.preset.name.to_lowercase(), listed.id.clone()));
    unusable.sort_by_key(|file| file["id"].as_str().unwrap_or_default().to_owned());
    Ok((usable, unusable))
}

/// The presets of the studio, in their order, then the user's, by their names; and the files of
/// the library that are no presets.
///
/// # Errors
/// The folder of the library cannot be read (`-32002`, `render_presets`).
pub fn list(root: &Path) -> Result<(Vec<Listed>, Vec<Value>), Fault> {
    let (mine, unusable) = read_all(root)?;
    let presets = builtin::all()
        .into_iter()
        .map(Listed::of_studio)
        .chain(mine)
        .collect();
    Ok((presets, unusable))
}

/// The preset `id`, of the studio or of the user's.
///
/// # Errors
/// There is none (`-32602`, `missing`); or its file is no preset (`-32002`, `render_presets`).
pub fn get(root: &Path, id: &str) -> Result<Listed, Fault> {
    if id.starts_with(PREFIX) {
        return builtin::find(id)
            .map(Listed::of_studio)
            .ok_or_else(|| missing(id));
    }
    let path = file_of(root, id)?;
    if !path.is_file() {
        return Err(missing(id));
    }
    let preset = read_file(&path).map_err(|why| {
        library_fault(
            &format!("{} is not a render preset: {why}", path.display()),
            &path,
        )
    })?;
    Ok(Listed::of_user(id.to_owned(), preset))
}

/// Write `preset` as the file of the user's preset `id`.
fn write_preset(root: &Path, id: &str, preset: &Preset) -> Result<(), Fault> {
    let path = file_of(root, id)?;
    let mut file =
        serde_json::to_value(preset).map_err(|error| library_fault(&error.to_string(), &path))?;
    file["format"] = json!(PRESET_FORMAT);
    file["version"] = json!(VERSION);
    let bytes = serde_json::to_vec_pretty(&file)
        .map_err(|error| library_fault(&error.to_string(), &path))?;
    fs::create_dir_all(root)
        .and_then(|()| write_whole(&path, &bytes))
        .map_err(|error| library_fault(&format!("cannot write {}: {error}", path.display()), &path))
}

/// Whether a preset but `but` has the name `name`: of the studio's, or of the user's `mine`.
fn taken(name: &str, mine: &[Listed], but: Option<&str>) -> bool {
    builtin::all()
        .iter()
        .any(|preset| preset.preset.name == name)
        || mine
            .iter()
            .any(|listed| listed.preset.name == name && Some(listed.id.as_str()) != but)
}

/// An id that no file of the library has: the name made safe as the name of a file, then with
/// ` (2)`, ` (3)`, … A name that begins with `._` is made to begin with `__`, since the file of
/// such an id would not be listed ([`read_all`]).
fn free_id(root: &Path, name: &str) -> String {
    let stem = match safe(name) {
        stem if stem.is_empty() => "preset".to_owned(),
        stem if clavilux_media::is_apple_double(&stem) => format!("_{}", &stem[1..]),
        stem => stem,
    };
    let there = |id: &str| fs::symlink_metadata(root.join(format!("{id}.json"))).is_ok();
    if !there(&stem) {
        return stem;
    }
    let numbered = (2..=MOST_PRESETS + 2)
        .map(|n| format!("{stem} ({n})"))
        .find(|id| !there(id));
    numbered.unwrap_or(stem)
}

/// A name that no preset has: `name`, else `name (2)`, `name (3)`, …, cut to 100 characters.
fn free_name(name: &str, mine: &[Listed]) -> String {
    if !taken(name, mine, None) {
        return name.to_owned();
    }
    (2..=MOST_PRESETS + 2)
        .map(|n| {
            let tail = format!(" ({n})");
            let room = LONGEST_NAME - tail.chars().count();
            let head: String = name.chars().take(room).collect();
            format!("{}{tail}", head.trim_end())
        })
        .find(|candidate| !taken(candidate, mine, None))
        .unwrap_or_else(|| name.to_owned())
}

/// Keep `preset` as a preset of the user's: a new one, or in place of the user's preset
/// `replace` (Update), which keeps its id.
///
/// # Errors
/// It is not a preset (as [`checked`]); a preset has its name already (`-32001`, `name_taken`);
/// `replace` is of the studio's (`builtin`) or is not there (`missing`); the library holds 1000
/// (`too_many`); or its file cannot be written (`-32002`, `render_presets`).
pub fn save(root: &Path, preset: Preset, replace: Option<&str>) -> Result<Listed, Fault> {
    let preset = checked(preset)?;
    if let Some(id) = replace.filter(|id| id.starts_with(PREFIX)) {
        return Err(builtin_refused(id));
    }
    let _changing = CHANGING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (mine, _) = read_all(root)?;
    if taken(&preset.name, &mine, replace) {
        return Err(name_taken(&preset.name));
    }
    let id = if let Some(id) = replace {
        if !file_of(root, id)?.is_file() {
            return Err(missing(id));
        }
        id.to_owned()
    } else {
        if mine.len() >= MOST_PRESETS {
            return Err(too_many());
        }
        free_id(root, &preset.name)
    };
    write_preset(root, &id, &preset)?;
    Ok(Listed::of_user(id, preset))
}

fn too_many() -> Fault {
    refused(
        "too_many",
        &format!("the library holds {MOST_PRESETS} render presets at most"),
        json!({"most": MOST_PRESETS}),
    )
}

/// Rename the user's preset `id`, which keeps its id; one of the studio's is not renamed.
///
/// # Errors
/// As [`save`].
pub fn rename(root: &Path, id: &str, name: &str) -> Result<Listed, Fault> {
    if id.starts_with(PREFIX) {
        return Err(builtin_refused(id));
    }
    let mut preset = get(root, id)?.preset;
    name.clone_into(&mut preset.name);
    save(root, preset, Some(id))
}

/// Remove the user's preset `id`, for good (a client asks first); one of the studio's is not
/// removed. Jobs made from it keep their settings.
///
/// # Errors
/// It is of the studio's (`builtin`), or is not there (`missing`); or its file cannot be taken
/// away (`-32002`, `render_presets`).
pub fn remove(root: &Path, id: &str) -> Result<(), Fault> {
    if id.starts_with(PREFIX) {
        return Err(builtin_refused(id));
    }
    let path = file_of(root, id)?;
    let _changing = CHANGING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(missing(id)),
        Err(error) => Err(library_fault(
            &format!("cannot remove {}: {error}", path.display()),
            &path,
        )),
    }
}

/// A path of a file of presets: absolute, in a folder that is there.
fn checked_path(path: &Path) -> Result<(), Fault> {
    if !path.is_absolute() {
        return Err(
            Fault::params(format!("{} is not an absolute path", path.display()))
                .with_data(json!({"reason": "relative", "path": path.to_string_lossy()})),
        );
    }
    let folder = path.parent().filter(|folder| folder.is_dir());
    if folder.is_none() || path.file_name().is_none() {
        return Err(
            Fault::params(format!("{} is not in a folder", path.display()))
                .with_data(json!({"reason": "not_a_folder", "path": path.to_string_lossy()})),
        );
    }
    Ok(())
}

/// Write the presets `ids` (of the studio or of the user's, in that order, each once) into the
/// file `path`, an absolute path in a folder that is there; a file there is replaced only with
/// `overwrite`.
///
/// # Errors
/// There are none or more than 200, or one twice (`-32602`, `presets`); one is not there
/// (`missing`); the path is not one (`relative`, `not_a_folder`); a file is there (`-32001`,
/// `exists`); or it cannot be written (`write`).
pub fn export(root: &Path, ids: &[String], path: &Path, overwrite: bool) -> Result<usize, Fault> {
    if ids.is_empty() || ids.len() > MOST_IN_FILE {
        return Err(
            Fault::params(format!("a file holds 1 to {MOST_IN_FILE} render presets"))
                .with_data(json!({"reason": "presets"})),
        );
    }
    checked_path(path)?;
    let mut presets = Vec::with_capacity(ids.len());
    for (at, id) in ids.iter().enumerate() {
        if ids[..at].contains(id) {
            return Err(Fault::params(format!("{id} is named twice"))
                .with_data(json!({"reason": "presets"})));
        }
        presets.push(get(root, id)?.preset);
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() || !overwrite => {
            return Err(refused(
                "exists",
                &format!("{} is there already", path.display()),
                json!({"path": path.to_string_lossy()}),
            ))
        }
        _ => {}
    }
    let file = json!({"format": FILE_FORMAT, "version": VERSION, "presets": presets});
    let bytes = serde_json::to_vec_pretty(&file)
        .map_err(|error| library_fault(&error.to_string(), path))?;
    write_whole(path, &bytes).map_err(|error| {
        refused(
            "write",
            &format!("cannot write {}: {error}", path.display()),
            json!({"path": path.to_string_lossy()}),
        )
    })?;
    Ok(ids.len())
}

/// Read the file of presets `path` and keep every preset of it as a new preset of the user's,
/// a name that a preset has already given ` (2)`, ` (3)`, …; none, where one of them is not
/// one.
///
/// # Errors
/// The path is not one (`relative`, `not_a_folder`); the file is not a file of presets, or one
/// of its presets is not one (`-32002`, `render_presets`); or the library would hold more than
/// 1000 (`too_many`).
pub fn import(root: &Path, path: &Path) -> Result<Vec<Listed>, Fault> {
    checked_path(path)?;
    let not_a_file = |why: &str| {
        library_fault(
            &format!("{} is not a file of render presets: {why}", path.display()),
            path,
        )
    };
    let meta = fs::metadata(path).map_err(|error| not_a_file(&error.to_string()))?;
    if !meta.is_file() {
        return Err(not_a_file("it is not a file"));
    }
    if meta.len() > MOST_FILE_BYTES {
        return Err(not_a_file(&format!(
            "it is longer than {MOST_FILE_BYTES} bytes"
        )));
    }
    let bytes = fs::read(path).map_err(|error| not_a_file(&error.to_string()))?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|error| not_a_file(&error.to_string()))?;
    // An older version wrote its own name (`legacy`).
    if value["format"] != FILE_FORMAT && value["format"] != legacy::RENDER_PRESETS_FORMAT {
        return Err(not_a_file(&format!(
            "it does not say that it is {FILE_FORMAT}"
        )));
    }
    if value["version"] != VERSION {
        return Err(not_a_file(&format!(
            "it is of version {}, and this engine reads version {VERSION}",
            value["version"]
        )));
    }
    let presets: Vec<Preset> = serde_json::from_value(value["presets"].clone())
        .map_err(|error| not_a_file(&error.to_string()))?;
    if presets.is_empty() || presets.len() > MOST_IN_FILE {
        return Err(not_a_file(&format!("it holds 1 to {MOST_IN_FILE} presets")));
    }
    let mut read = Vec::with_capacity(presets.len());
    for (at, preset) in presets.into_iter().enumerate() {
        read.push(
            checked(preset)
                .map_err(|fault| not_a_file(&format!("preset {}: {}", at + 1, fault.message)))?,
        );
    }
    let _changing = CHANGING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (mut mine, _) = read_all(root)?;
    if mine.len() + read.len() > MOST_PRESETS {
        return Err(too_many());
    }
    let mut kept = Vec::with_capacity(read.len());
    for mut preset in read {
        preset.name = free_name(&preset.name, &mine);
        let id = free_id(root, &preset.name);
        write_preset(root, &id, &preset)?;
        let listed = Listed::of_user(id, preset);
        mine.push(listed.clone());
        kept.push(listed);
    }
    Ok(kept)
}

/// The settings that `preset` gives an export of the timeline `timeline` of `project`: its
/// settings with the timeline, the rate of bits and the interval of key frames that its frame
/// rate chooses, and what the page is to warn of.
///
/// ```text
/// {"preset": "YouTube 1080p", "extension": "mp4",
///  "settings": {"timeline": "t1", "codec": "h264", ...},
///  "warnings": [{"warning": "crop", "message": "..."}]}
/// ```
///
/// The settings lack only what is of the one export: its `path` (of that extension), its
/// `range`, its `subtitle_tracks` and `replace`.
///
/// # Errors
/// There is no such timeline (`-32602`, `missing`); the output of the project is of HDR and
/// the preset writes H.264 (`hdr_codec`); or the settings are not read as `render.start` reads
/// them, as those of a codec that this engine does not write (`-32001`, `unsupported`).
#[allow(
    clippy::too_many_lines,
    reason = "what follows the timeline, what cannot be, and what is warned of, in turn"
)]
pub fn apply(preset: &Preset, project: &Project, timeline: &str) -> Result<Value, Fault> {
    let found = project
        .timelines
        .iter()
        .find(|found| found.id == timeline)
        .ok_or_else(|| {
            Fault::params(format!("there is no timeline {timeline} in the project"))
                .with_data(json!({"reason": "missing", "timeline": timeline}))
        })?;
    let mut settings = preset.settings.clone();
    settings.insert("timeline".to_owned(), json!(timeline));
    // The frames a second of the film: those that the preset asks for, or the timeline's.
    let whole = |part: &str| {
        settings
            .get("rate")
            .and_then(|rate| rate.get(part))
            .and_then(Value::as_u64)
            .and_then(|part| u32::try_from(part).ok())
    };
    let (num, den) = whole("num")
        .zip(whole("den"))
        .unwrap_or((found.rate.num, found.rate.den));
    let fps = f64::from(num) / f64::from(den.max(1));
    if let Some(rate) = preset.high_rate_bitrate.filter(|_| fps > HIGH_RATE) {
        settings.insert("bitrate".to_owned(), json!(rate));
    }
    if let Some(seconds) = preset.keyframe_seconds {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a whole number from 1 to 6000"
        )]
        let frames = (fps * seconds).round().clamp(1.0, MOST_KEY_INTERVAL) as u32;
        settings.insert("keyframe_interval".to_owned(), json!(frames));
    }
    let hdr =
        crate::managed::output_of_settings(&project.color).is_ok_and(|output| output.hdr.is_some());
    if hdr && settings.get("codec").and_then(Value::as_str) == Some("h264") {
        return Err(
            Fault::params(crate::render::HDR_CODECS).with_data(json!({"reason": "hdr_codec"}))
        );
    }
    as_asked(&settings, &preset.extension, timeline).map_err(|error| {
        refused(
            "unsupported",
            &format!(
                "this engine does not write what the preset {} asks for: {error}",
                preset.name
            ),
            json!({"preset": preset.name}),
        )
    })?;
    let mut warnings = Vec::new();
    let side = |name: &str| {
        settings
            .get("size")
            .and_then(|size| size.get(name))
            .and_then(Value::as_u64)
    };
    if let (Some(width), Some(height)) = (side("width"), side("height")) {
        let (of_width, of_height) = (u64::from(found.width), u64::from(found.height));
        let scaling = settings
            .get("size")
            .and_then(|size| size.get("scaling"))
            .and_then(Value::as_str)
            .unwrap_or("fit");
        let same_shape = width * of_height == height * of_width;
        if scaling == "fit" && !same_shape {
            warnings.push(json!({
                "warning": "bars",
                "message": format!("fitting {of_width}x{of_height} to {width}x{height} adds bars"),
                "timeline": {"width": of_width, "height": of_height},
                "size": {"width": width, "height": height},
            }));
        }
        if scaling == "fill" && !same_shape {
            warnings.push(json!({
                "warning": "crop",
                "message": format!(
                    "the picture of the timeline ({of_width}x{of_height}) is cut to its middle to \
                     fill {width}x{height}"
                ),
                "timeline": {"width": of_width, "height": of_height},
                "size": {"width": width, "height": height},
            }));
        }
        let (wider, taller) = (width > of_width, height > of_height);
        let enlarged = match scaling {
            "fit" => wider && taller,
            _ => wider || taller,
        };
        if enlarged {
            warnings.push(json!({
                "warning": "enlarged",
                "message": format!(
                    "the picture of the timeline ({of_width}x{of_height}) is enlarged to \
                     {width}x{height}"
                ),
                "timeline": {"width": of_width, "height": of_height},
                "size": {"width": width, "height": height},
            }));
        }
    }
    Ok(json!({
        "preset": preset.name,
        "extension": preset.extension,
        "settings": settings,
        "warnings": warnings,
    }))
}

/// Whether `method` is one of this module's.
pub fn is_method(method: &str) -> bool {
    method.starts_with("render.presets.")
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    preset: String,
}

/// `render.presets.save`: the preset, and the user's preset that it is put in place of.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    #[serde(default)]
    preset: Option<String>,
    name: String,
    #[serde(default)]
    note: String,
    extension: String,
    settings: Map<String, Value>,
    #[serde(default)]
    high_rate_bitrate: Option<Bitrate>,
    #[serde(default)]
    keyframe_seconds: Option<f64>,
    #[serde(default)]
    quick_export: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rename {
    preset: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    presets: Vec<String>,
    path: PathBuf,
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Apply {
    preset: String,
    timeline: String,
}

fn answer(connection: &Connection, id: &RawValue, result: &Value) -> Reply {
    match connection.queue(rpc::result_line(id, result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    }
}

/// `render.presets.list`, `.get`, `.save`, `.rename`, `.remove`, `.export`, `.import` and
/// `.apply` (PROTOCOL.md, Render presets). A change of the library is told to every client
/// (`render.presets.changed`) before it is answered.
pub async fn call(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let root = root()?;
    let result = match method {
        "render.presets.list" => {
            params_or_default::<Nothing>(method, "{}", params)?;
            let (presets, unusable) = blocking(move || list(&root)).await?;
            let presets: Vec<Value> = presets.iter().map(Listed::json).collect();
            return Ok(answer(
                connection,
                id,
                &json!({"presets": presets, "unusable": unusable}),
            ));
        }
        "render.presets.get" => {
            let request: Named =
                rpc::params(method, r#"{"preset": "builtin:youtube_1080p"}"#, params)?;
            let preset = blocking(move || get(&root, &request.preset)).await?;
            return Ok(answer(connection, id, &preset.json()));
        }
        "render.presets.apply" => {
            let request: Apply = rpc::params(
                method,
                r#"{"preset": "builtin:youtube_1080p", "timeline": "t1"}"#,
                params,
            )?;
            let name = request.preset.clone();
            let preset = blocking(move || get(&root, &name)).await?;
            let applied = session::read_project(engine, |project| {
                apply(&preset.preset, project, &request.timeline)
            })
            .await?;
            return Ok(answer(connection, id, &applied));
        }
        "render.presets.export" => {
            let request: Export = rpc::params(
                method,
                r#"{"presets": ["builtin:youtube_1080p", ...], "path": "C:/Presets/Mine.json", "overwrite"?: false}"#,
                params,
            )?;
            let path = request.path.clone();
            let count =
                blocking(move || export(&root, &request.presets, &request.path, request.overwrite))
                    .await?;
            // The library is not changed: no one is told.
            return Ok(answer(
                connection,
                id,
                &json!({"path": path.to_string_lossy(), "presets": count}),
            ));
        }
        "render.presets.save" => {
            let request: Save = rpc::params(
                method,
                r#"{"name": "Mine", "extension": "mp4", "settings": {...}, "preset"?: "Mine", "note"?: "...", "high_rate_bitrate"?: {"average", "max"?}, "keyframe_seconds"?: 0.5, "quick_export"?: false}"#,
                params,
            )?;
            let preset = Preset {
                name: request.name,
                note: request.note,
                extension: request.extension,
                settings: request.settings,
                high_rate_bitrate: request.high_rate_bitrate,
                keyframe_seconds: request.keyframe_seconds,
                quick_export: request.quick_export,
            };
            let replace = request.preset;
            blocking(move || save(&root, preset, replace.as_deref()))
                .await?
                .json()
        }
        "render.presets.rename" => {
            let request: Rename =
                rpc::params(method, r#"{"preset": "Mine", "name": "Mine 2"}"#, params)?;
            blocking(move || rename(&root, &request.preset, &request.name))
                .await?
                .json()
        }
        "render.presets.remove" => {
            let request: Named = rpc::params(method, r#"{"preset": "Mine"}"#, params)?;
            let preset = request.preset.clone();
            blocking(move || remove(&root, &preset)).await?;
            json!({"removed": request.preset})
        }
        "render.presets.import" => {
            let request: Import =
                rpc::params(method, r#"{"path": "C:/Presets/Mine.json"}"#, params)?;
            let kept = blocking(move || import(&root, &request.path)).await?;
            json!({"imported": kept.iter().map(Listed::json).collect::<Vec<_>>()})
        }
        _ => {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method}"),
            )
            .into())
        }
    };
    session::tell_everyone(engine, "render.presets.changed", &json!({})).await;
    Ok(answer(connection, id, &result))
}

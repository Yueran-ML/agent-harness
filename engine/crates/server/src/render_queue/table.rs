//! The table of the jobs of the queue, and its file, `<project folder>/renders.json` (plan T9,
//! Q15):
//!
//! ```text
//! {"format": 1, "next": 4, "jobs": [{"id": "job-3", "name", "kind", "settings", "status", ...}]}
//! ```
//!
//! It is no part of the project file and of no step of its history. It is written whole (to a
//! file beside it, then put in its place), as the other files beside a project are
//! (`gallery.json`), each time a job is added, changed, taken away or ends. A job that the file
//! says is rendering was rendering when its engine ended: it is read as interrupted. A file
//! that is not a table of this format is set aside as `renders.json.unreadable`, never written
//! over, and the queue starts empty.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::log::log;
use crate::paths::plain;

/// The format of `renders.json`.
pub const FORMAT: u32 = 1;
/// The name of the file of the table, in the folder of the project.
pub const FILE: &str = "renders.json";
/// What the id of a job starts with, before its number.
pub const PREFIX: &str = "job-";

/// Where a job stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// It waits to be rendered, and follows the project until it starts.
    Queued,
    Rendering,
    Done,
    Failed,
    /// It was stopped.
    Cancelled,
    /// Its engine ended while it rendered.
    Interrupted,
}

impl Status {
    /// Whether the job was rendered, one way or another, and is not rendering.
    #[must_use]
    pub fn ended(self) -> bool {
        matches!(
            self,
            Self::Done | Self::Failed | Self::Cancelled | Self::Interrupted
        )
    }
}

/// What a job renders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A timeline: its settings are the params of `render.start`.
    #[default]
    Timeline,
    /// Photos: its settings are the params of `photo.export`.
    Photos,
}

/// How far a job has come, as `render.progress` tells it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    pub frame: u64,
    pub frames: u64,
    pub fps: f64,
}

/// A job of the queue.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    /// `job-<n>`, never given twice in a project.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: Kind,
    /// What it renders: the params of `render.start` (or of `photo.export`) without
    /// `revision`. The name of the file of its `path` may hold variables
    /// ([`super::names`]).
    pub settings: Map<String, Value>,
    /// The name of the preset that it was made from, for a person to read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// The minutes that the clock of the place is ahead of UTC, for `{date}` and `{time}`.
    #[serde(default)]
    pub utc_offset: i32,
    pub status: Status,
    /// The file that it writes (of photos and of a job of clips, the folder): as its name was
    /// made when the job was added or changed, and as it is made again when the job starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Every file that it writes, as `render.files` says them of its settings: the film, or
    /// the film of each clip, and what is written beside it; then the films that were written.
    /// None, of photos.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// When it was added, started and ended, in RFC 3339, UTC.
    pub added: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
    /// The revision of the project that it rendered: that of the snapshot taken as it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    /// While it renders, the job that `render.cancel` knows it by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render: Option<String>,
    /// What it came to, once it is done: what the last `render.progress` of it told (`path`,
    /// `frames`, `encoder`, `message`, ...), and the `bytes` of its file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// Why it failed, or was stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Job {
    /// Make it wait again, as it was when it was added: nothing of its last rendering is kept.
    pub fn requeue(&mut self) {
        self.status = Status::Queued;
        self.progress = None;
        self.started = None;
        self.ended = None;
        self.revision = None;
        self.render = None;
        self.result = None;
        self.error = None;
    }
}

/// The table of the jobs, in the order they are rendered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    pub format: u32,
    /// The number of the next id.
    pub next: u64,
    pub jobs: Vec<Job>,
}

impl Default for Table {
    fn default() -> Table {
        Table {
            format: FORMAT,
            next: 1,
            jobs: Vec::new(),
        }
    }
}

impl Table {
    /// Where the job `id` is.
    #[must_use]
    pub fn at(&self, id: &str) -> Option<usize> {
        self.jobs.iter().position(|job| job.id == id)
    }

    /// A new id.
    pub fn new_id(&mut self) -> String {
        let id = format!("{PREFIX}{}", self.next);
        self.next += 1;
        id
    }
}

/// The table that `bytes` write: of this format, no id twice, and its next id after every one
/// that it holds.
fn parse(bytes: &[u8]) -> Result<Table, String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let format = value["format"].as_u64().ok_or("it has no format")?;
    if format != u64::from(FORMAT) {
        return Err(format!(
            "it is of format {format}, and this engine reads format {FORMAT}"
        ));
    }
    let mut table: Table = serde_json::from_value(value).map_err(|error| error.to_string())?;
    for (at, job) in table.jobs.iter().enumerate() {
        if table.jobs[..at].iter().any(|other| other.id == job.id) {
            return Err(format!("it has two jobs {}", job.id));
        }
        let number = job
            .id
            .strip_prefix(PREFIX)
            .and_then(|number| number.parse::<u64>().ok());
        if let Some(number) = number {
            table.next = table.next.max(number.saturating_add(1));
        }
    }
    Ok(table)
}

/// The file beside `path` that it is written to before it is put in its place, or that it is
/// set aside as: `<path>.<suffix>`.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Write `path` as other programs write it ([`plain`]).
fn write_plainly(path: &mut String) {
    *path = plain(PathBuf::from(path.as_str()))
        .to_string_lossy()
        .into_owned();
}

/// Write each `path` that `result` says, at any depth, as other programs write it.
fn write_each_plainly(result: &mut Value) {
    match result {
        Value::Array(items) => items.iter_mut().for_each(write_each_plainly),
        Value::Object(fields) => {
            if let Some(Value::String(path)) = fields.get_mut("path") {
                write_plainly(path);
            }
            fields.values_mut().for_each(write_each_plainly);
        }
        _ => {}
    }
}

/// The table of the project in `dir`, and the file that what was there was set aside as, where
/// it was no table: empty where there is no file, every job that was rendering interrupted,
/// and the paths of every job of photos as other programs write them.
#[must_use]
#[cfg(test)]
pub fn read(dir: &Path) -> (Table, Option<PathBuf>) {
    let (table, aside, _) = open_table(dir);
    (table, aside)
}

pub(super) fn open_table(dir: &Path) -> (Table, Option<PathBuf>, Option<String>) {
    let path = dir.join(FILE);
    let mut attempts = 0;
    let read = loop {
        match fs::read(&path) {
            Ok(bytes) => break parse(&bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return (Table::default(), None, None)
            }
            Err(error) if attempts >= 2 => {
                return (Table::default(), None, Some(error.to_string()))
            }
            Err(_) => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
        }
    };
    match read {
        Ok(mut table) => {
            for job in &mut table.jobs {
                if job.status == Status::Rendering {
                    job.status = Status::Interrupted;
                    job.render = None;
                    job.error = Some("the engine ended while the job rendered".to_owned());
                }
                // An older engine kept the folder of an export of photos, and the files in it,
                // as `std::fs::canonicalize` gives them.
                if job.kind == Kind::Photos {
                    if let Some(output) = &mut job.output {
                        write_plainly(output);
                    }
                    if let Some(result) = &mut job.result {
                        write_each_plainly(result);
                    }
                }
            }
            (table, None, None)
        }
        Err(why) => {
            let aside = beside(&path, ".unreadable");
            let kept = fs::rename(&path, &aside);
            log(
                "render_queue_unreadable",
                &json!({
                    "path": path.to_string_lossy(),
                    "message": why,
                    "set_aside": kept.is_ok(),
                }),
            );
            match kept {
                Ok(()) => (Table::default(), Some(aside), None),
                Err(error) => (
                    Table::default(),
                    None,
                    Some(format!("{why}. Cannot preserve queue: {error}")),
                ),
            }
        }
    }
}

/// Write `table` as the table of the project in `dir`, whole: to a file beside it, then put in
/// its place, the file beside it taken away where that fails.
///
/// # Errors
/// The file cannot be written.
pub fn write(dir: &Path, table: &Table) -> std::io::Result<()> {
    let path = dir.join(FILE);
    let bytes = serde_json::to_vec_pretty(table).map_err(std::io::Error::other)?;
    crate::durable::write(&path, &bytes)
}

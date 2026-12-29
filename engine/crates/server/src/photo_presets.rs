//! Presets of the Photo page (plan P7): the looks that come with the studio
//! (`clavilux_model::photo_preset::builtin`), and the user's own, which they save from a photo,
//! rename, delete, export to a file and import from one; one click applies one to the photos
//! chosen, at an amount (`clavilux_model::photo_preset`).
//!
//! # The library
//!
//! The user's presets are this user's, shared by every project as the `PowerGrades` and the
//! window presets are (`crate::window_presets`): `%CLAVILUX_HOME%\photo_presets`, else
//! `%USERPROFILE%\.clavilux\photo_presets`, or the folder that `CLAVILUX_PHOTO_PRESETS` names.
//! No project names a preset of the library: a photo keeps the look of the last preset applied
//! to it whole, so that a preset renamed or deleted changes no photo, and no change of the
//! library is a step of a project's history.
//!
//! ```text
//! <root>/presets.json   {"format": 1, "next": 3, "presets": [{"id": "pp1", "name": "Mine", "look": {...}}]}
//! <root>/.lock          held while the library is read or changed (a folder)
//! ```
//!
//! The index is written whole (to a file beside it, then put in its place), one change at a time
//! of this engine and of others that share it; one of another format is refused, and left as it
//! is. The presets are in the order they were saved; their ids are `pp<n>`, never given twice.
//! Each look is checked as it is saved and as it is read, so that a library written by hand
//! cannot put a look that is not one in a photo.
//!
//! # Files of presets
//!
//! `photo_presets.export` writes presets into a file of JSON that `photo_presets.import` reads
//! back, here or on another computer: `{"format": "clavilux.photo_presets", "version": 1,
//! "presets": [{"name", "look"}]}`. A file is read whole, 4 MiB at most, with 1 to 200 presets;
//! every preset of it is checked before any is kept, so that a file that is not one changes
//! nothing; the presets imported are given new ids, and a name that a preset has already is given
//! ` (2)`, ` (3)`, … The desktop's main process calls both with a file chosen in the dialog of the
//! system; the page names no file.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use clavilux_model::grade::basic::SETTINGS;
use clavilux_model::grade::{Basic, BasicChange, NodeKind};
use clavilux_model::photo_preset::builtin::{self, Category};
use clavilux_model::photo_preset::{PresetLook, LONGEST_NAME};
use clavilux_model::Project;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::legacy;
use crate::log::log;
use crate::rpc::{self, Fault};
use crate::session::{self, Connection, Engine, Reply};

/// The format of `presets.json`.
pub const FORMAT: u32 = 1;
/// The variable that names the folder of the presets of the Photo page.
pub const VARIABLE: &str = "CLAVILUX_PHOTO_PRESETS";
/// What a file of presets says it is.
pub const FILE_FORMAT: &str = "clavilux.photo_presets";
/// The version of a file of presets that this engine writes and reads.
pub const FILE_VERSION: u32 = 1;
/// The most bytes of a file of presets that is read.
const MOST_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// The most presets of a file.
const MOST_IN_FILE: usize = 200;
/// The most presets of the library.
const MOST_PRESETS: usize = 2000;
/// How long a lock that is not let go is waited for before it is taken as left behind.
const STALE_LOCK: Duration = Duration::from_secs(30);
/// How long a lock is waited for at most.
const LOCK_WITHIN: Duration = Duration::from_secs(5);

/// One change of the library at a time in this engine; other engines wait on the lock folder.
static CHANGING: Mutex<()> = Mutex::new(());

/// A preset of the user's: its id, its name and its look.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    pub id: String,
    pub name: String,
    pub look: PresetLook,
}

/// A preset as `photo_presets.list` gives it: one of the studio's or of the user's.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Listed {
    pub id: String,
    /// Its name: of the studio's, in English.
    pub name: String,
    pub builtin: bool,
    /// Its group: of the studio's, its [`Category`]; of the user's, `user`.
    pub category: String,
    pub look: PresetLook,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Library {
    format: u32,
    /// The number of the next id.
    next: u64,
    presets: Vec<Saved>,
}

/// A preset as a file of presets holds it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InFile {
    name: String,
    look: PresetLook,
}

/// A file of presets.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: String,
    version: u32,
    presets: Vec<InFile>,
}

/// The folder of the library, where there is a home to put it in.
pub fn folder() -> Option<PathBuf> {
    std::env::var_os(VARIABLE)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| crate::gallery::clavilux_home().map(|home| home.join("photo_presets")))
}

/// A fault of the folder of the library, or of a file of presets (`-32002`, `reason`
/// `photo_presets`).
fn library_fault(message: &str, path: &Path) -> Fault {
    Fault::new(rpc::CANNOT_READ, message.to_string()).with_data(json!({
        "reason": "photo_presets",
        "path": path.to_string_lossy(),
        "message": message,
    }))
}

/// A preset that is not there (`-32602`, `reason` `missing`).
fn missing(id: &str) -> Fault {
    Fault::params(format!("there is no photo preset {id}"))
        .with_data(json!({"reason": "missing", "what": "preset", "id": id}))
}

/// A refusal of a change (`-32001`).
fn refused(reason: &str, message: &str, fields: Value) -> Fault {
    let mut data = json!({"reason": reason, "message": message});
    if let (Some(data), Value::Object(fields)) = (data.as_object_mut(), fields) {
        data.extend(fields);
    }
    Fault::new(rpc::REFUSED, message.to_string()).with_data(data)
}

/// A preset of the studio, which is not changed (`-32001`, `reason` `builtin`).
fn builtin_refused(id: &str) -> Fault {
    refused(
        "builtin",
        &format!("the preset {id} comes with the studio and is not changed: save a copy of it"),
        json!({"id": id}),
    )
}

/// A look that is not one (`-32602`, `reason` `out_of_range`, `what` as the model names it).
fn look_fault(error: &clavilux_model::OpError) -> Fault {
    let data = serde_json::to_value(error).unwrap_or(Value::Null);
    Fault::params(format!("the look of a preset is not one: {error}")).with_data(data)
}

/// A name of 1 to 100 characters, not all spaces and with no control; kept as it was given,
/// trimmed.
fn checked_name(name: &str) -> Result<String, Fault> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > LONGEST_NAME || name.chars().any(char::is_control)
    {
        return Err(Fault::params(format!(
            "a name of a photo preset is of 1 to {LONGEST_NAME} characters"
        ))
        .with_data(json!({"reason": "out_of_range", "what": "name"})));
    }
    Ok(name.to_string())
}

/// A look as it is kept: its links in order, and checked.
fn checked_look(mut look: PresetLook) -> Result<PresetLook, Fault> {
    look.sort_links();
    look.check().map_err(|error| look_fault(&error))?;
    Ok(look)
}

/// The lock folder of the library, taken away when it is dropped.
struct Lock(PathBuf);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

fn take_lock(root: &Path) -> Result<Lock, Fault> {
    let path = root.join(".lock");
    let start = Instant::now();
    loop {
        match fs::create_dir(&path) {
            Ok(()) => return Ok(Lock(path)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let stale = fs::symlink_metadata(&path)
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(|modified| modified.elapsed().ok())
                    .is_some_and(|age| age > STALE_LOCK);
                if stale {
                    log(
                        "photo_presets_lock_stale",
                        &json!({"path": path.to_string_lossy()}),
                    );
                    match fs::remove_dir(&path) {
                        Ok(()) => continue,
                        Err(error) if start.elapsed() > LOCK_WITHIN => {
                            return Err(library_fault(
                                &format!("cannot remove stale lock {}: {error}", path.display()),
                                &path,
                            ));
                        }
                        Err(_) => {}
                    }
                }
                if start.elapsed() > LOCK_WITHIN {
                    return Err(library_fault(
                        &format!(
                            "the photo presets {} are held by another engine",
                            root.display()
                        ),
                        root,
                    ));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                return Err(library_fault(
                    &format!("cannot lock the photo presets {}: {error}", root.display()),
                    root,
                ))
            }
        }
    }
}

/// The library opened, read while its lock is held.
struct Opened {
    file: PathBuf,
    library: Library,
    _lock: Lock,
}

impl Opened {
    fn open(root: &Path) -> Result<Opened, Fault> {
        if let Err(error) = fs::create_dir_all(root) {
            return Err(library_fault(
                &format!("cannot make the folder {}: {error}", root.display()),
                root,
            ));
        }
        match fs::symlink_metadata(root) {
            Ok(meta) if meta.is_dir() && !meta.is_symlink() => {}
            _ => {
                return Err(library_fault(
                    &format!(
                        "{} is not a folder of the engine's own (a link or a junction?)",
                        root.display()
                    ),
                    root,
                ))
            }
        }
        let lock = take_lock(root)?;
        let file = root.join("presets.json");
        let library = match fs::read(&file) {
            Ok(bytes) => read_library(&crate::durable::recover_json(&file, bytes), &file)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Library {
                format: FORMAT,
                next: 1,
                presets: vec![],
            },
            Err(error) => {
                return Err(library_fault(
                    &format!("cannot read {}: {error}", file.display()),
                    &file,
                ))
            }
        };
        Ok(Opened {
            file,
            library,
            _lock: lock,
        })
    }

    /// Write the index whole: to a file beside it, then put in its place.
    fn save(&self) -> Result<(), Fault> {
        let bytes = serde_json::to_vec_pretty(&self.library)
            .map_err(|error| library_fault(&error.to_string(), &self.file))?;
        crate::durable::write_index(&self.file, &bytes).map_err(|error| {
            library_fault(
                &format!("cannot write {}: {error}", self.file.display()),
                &self.file,
            )
        })
    }

    fn at(&self, id: &str) -> Result<usize, Fault> {
        self.library
            .presets
            .iter()
            .position(|preset| preset.id == id)
            .ok_or_else(|| missing(id))
    }

    /// A name that no preset of the library has: `name`, else `name (2)`, `name (3)`, …, cut
    /// to [`LONGEST_NAME`] characters.
    fn free_name(&self, name: &str) -> String {
        let taken = |candidate: &str| self.library.presets.iter().any(|p| p.name == candidate);
        if !taken(name) {
            return name.to_owned();
        }
        // Of more numbers than the library holds names, one is free.
        (2..=MOST_PRESETS + 2)
            .map(|n| {
                let tail = format!(" ({n})");
                let room = LONGEST_NAME - tail.chars().count();
                let head: String = name.chars().take(room).collect();
                format!("{}{tail}", head.trim_end())
            })
            .find(|candidate| !taken(candidate))
            .expect("one of more numbers than presets is free")
    }

    /// Keep a new preset of `name` and `look`, after the others, under a new id.
    fn add(&mut self, name: String, look: PresetLook) -> Result<Saved, Fault> {
        if self.library.presets.len() >= MOST_PRESETS {
            return Err(refused(
                "too_many",
                &format!("the library holds {MOST_PRESETS} photo presets at most"),
                json!({"most": MOST_PRESETS}),
            ));
        }
        let preset = Saved {
            id: format!("pp{}", self.library.next),
            name,
            look,
        };
        self.library.next += 1;
        self.library.presets.push(preset.clone());
        Ok(preset)
    }
}

/// Write `bytes` to `path` whole: to a file beside it, then put in its place, the file beside it
/// taken away where that fails.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::durable::write(path, bytes)
}

fn read_library(bytes: &[u8], path: &Path) -> Result<Library, Fault> {
    let not_one = |why: &str| {
        library_fault(
            &format!("{} is not an index of photo presets: {why}", path.display()),
            path,
        )
    };
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| not_one(&error.to_string()))?;
    let format = value["format"]
        .as_u64()
        .ok_or_else(|| not_one("it has no format"))?;
    if format != u64::from(FORMAT) {
        return Err(library_fault(
            &format!(
                "{} is of format {format}, and this engine reads format {FORMAT}",
                path.display()
            ),
            path,
        ));
    }
    let mut library: Library =
        serde_json::from_value(value).map_err(|error| not_one(&error.to_string()))?;
    for preset in &mut library.presets {
        preset.look.sort_links();
        preset
            .look
            .check()
            .map_err(|error| not_one(&format!("the look of {}: {error}", preset.id)))?;
    }
    Ok(library)
}

/// Run `work` with the library in `root` open, one change at a time in this engine.
fn with<T>(root: &Path, work: impl FnOnce(&mut Opened) -> Result<T, Fault>) -> Result<T, Fault> {
    let _changing = CHANGING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut opened = Opened::open(root)?;
    work(&mut opened)
}

/// The name of a group as it is written.
fn category_name(category: Category) -> String {
    serde_json::to_value(category)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The presets of the studio, in their order, then the user's, in the order they were saved.
pub fn list(root: &Path) -> Result<Vec<Listed>, Fault> {
    let mine = with(root, |opened| Ok(opened.library.presets.clone()))?;
    let studio = builtin::all().into_iter().map(|preset| Listed {
        id: preset.id(),
        name: preset.name.to_owned(),
        builtin: true,
        category: category_name(preset.category),
        look: preset.look,
    });
    let user = mine.into_iter().map(|preset| Listed {
        id: preset.id,
        name: preset.name,
        builtin: false,
        category: "user".to_owned(),
        look: preset.look,
    });
    Ok(studio.chain(user).collect())
}

/// The preset `id`, of the studio or of the user's: its id, its name and its look.
pub fn get(root: &Path, id: &str) -> Result<Saved, Fault> {
    if let Some(preset) = builtin::find(id) {
        return Ok(Saved {
            id: preset.id(),
            name: preset.name.to_owned(),
            look: preset.look,
        });
    }
    if id.starts_with(builtin::PREFIX) {
        return Err(missing(id));
    }
    with(root, |opened| {
        let at = opened.at(id)?;
        Ok(opened.library.presets[at].clone())
    })
}

/// Keep `look` as a new preset of the user's named `name`. A name that a preset of the user's
/// has already is refused (`name_taken`), so that each is known by its name.
pub fn save_new(root: &Path, name: &str, look: PresetLook) -> Result<Saved, Fault> {
    let name = checked_name(name)?;
    let look = checked_look(look)?;
    with(root, |opened| {
        if opened
            .library
            .presets
            .iter()
            .any(|preset| preset.name == name)
        {
            return Err(name_taken(&name));
        }
        let preset = opened.add(name, look)?;
        opened.save()?;
        Ok(preset)
    })
}

fn name_taken(name: &str) -> Fault {
    refused(
        "name_taken",
        &format!("there is a photo preset named {name} already"),
        json!({"name": name}),
    )
}

/// Rename the user's preset `id`; one of the studio's is not renamed (`builtin`).
pub fn rename(root: &Path, id: &str, name: &str) -> Result<Saved, Fault> {
    let name = checked_name(name)?;
    if id.starts_with(builtin::PREFIX) {
        return Err(builtin_refused(id));
    }
    with(root, |opened| {
        let at = opened.at(id)?;
        if opened
            .library
            .presets
            .iter()
            .any(|preset| preset.name == name && preset.id != id)
        {
            return Err(name_taken(&name));
        }
        opened.library.presets[at].name = name;
        opened.save()?;
        Ok(opened.library.presets[at].clone())
    })
}

/// Delete the user's preset `id`, for good (a client asks first); one of the studio's is not
/// deleted (`builtin`). Photos that it was applied to keep their looks.
pub fn delete(root: &Path, id: &str) -> Result<(), Fault> {
    if id.starts_with(builtin::PREFIX) {
        return Err(builtin_refused(id));
    }
    with(root, |opened| {
        let at = opened.at(id)?;
        opened.library.presets.remove(at);
        opened.save()
    })
}

/// Write the presets `ids` (of the studio or of the user's, in that order, each once) into the
/// file `path`, an absolute path in a folder that is there; a file there is replaced only with
/// `overwrite` (`exists`).
pub fn export(root: &Path, ids: &[String], path: &Path, overwrite: bool) -> Result<usize, Fault> {
    if ids.is_empty() || ids.len() > MOST_IN_FILE {
        return Err(
            Fault::params(format!("a file holds 1 to {MOST_IN_FILE} photo presets"))
                .with_data(json!({"reason": "presets"})),
        );
    }
    checked_path(path)?;
    let mut presets = Vec::with_capacity(ids.len());
    for (k, id) in ids.iter().enumerate() {
        if ids[..k].contains(id) {
            return Err(Fault::params(format!("{id} is named twice"))
                .with_data(json!({"reason": "presets"})));
        }
        let preset = get(root, id)?;
        presets.push(InFile {
            name: preset.name,
            look: preset.look,
        });
    }
    let file = File {
        format: FILE_FORMAT.to_owned(),
        version: FILE_VERSION,
        presets,
    };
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

/// Read the file of presets `path` and keep every preset of it as a new preset of the user's;
/// none, where one of them is not one.
pub fn import(root: &Path, path: &Path) -> Result<Vec<Saved>, Fault> {
    checked_path(path)?;
    let not_one = |why: &str| {
        library_fault(
            &format!("{} is not a file of photo presets: {why}", path.display()),
            path,
        )
    };
    let meta = fs::metadata(path).map_err(|error| not_one(&error.to_string()))?;
    if !meta.is_file() {
        return Err(not_one("it is not a file"));
    }
    if meta.len() > MOST_FILE_BYTES {
        return Err(not_one(&format!(
            "it is longer than {MOST_FILE_BYTES} bytes"
        )));
    }
    let bytes = fs::read(path).map_err(|error| not_one(&error.to_string()))?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|error| not_one(&error.to_string()))?;
    // An older version wrote its own name (`legacy`).
    if value["format"] != FILE_FORMAT && value["format"] != legacy::PHOTO_PRESETS_FORMAT {
        return Err(not_one(&format!(
            "it does not say that it is {FILE_FORMAT}"
        )));
    }
    if value["version"] != FILE_VERSION {
        return Err(not_one(&format!(
            "it is of version {}, and this engine reads version {FILE_VERSION}",
            value["version"]
        )));
    }
    let file: File = serde_json::from_value(value).map_err(|error| not_one(&error.to_string()))?;
    if file.presets.is_empty() || file.presets.len() > MOST_IN_FILE {
        return Err(not_one(&format!("it holds 1 to {MOST_IN_FILE} presets")));
    }
    let mut checked = Vec::with_capacity(file.presets.len());
    for (k, preset) in file.presets.into_iter().enumerate() {
        let name = checked_name(&preset.name).map_err(|_| {
            not_one(&format!(
                "preset {} has no name of 1 to 100 characters",
                k + 1
            ))
        })?;
        let look = checked_look(preset.look)
            .map_err(|fault| not_one(&format!("preset {}: {}", k + 1, fault.message)))?;
        checked.push((name, look));
    }
    with(root, |opened| {
        if opened.library.presets.len() + checked.len() > MOST_PRESETS {
            return Err(refused(
                "too_many",
                &format!("the library holds {MOST_PRESETS} photo presets at most"),
                json!({"most": MOST_PRESETS}),
            ));
        }
        let mut kept = Vec::with_capacity(checked.len());
        for (name, look) in checked {
            let name = opened.free_name(&name);
            kept.push(opened.add(name, look)?);
        }
        opened.save()?;
        Ok(kept)
    })
}

/// Which parts of the current version of a photo a preset saved from it keeps.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parts {
    /// The sliders of the Photo tab, every one of the thirteen as it is (0 where the grade has no
    /// node of the Photo tab).
    pub sliders: bool,
    /// The nodes of the grade after the node of the Photo tab, the whole of them.
    pub grade: bool,
}

/// The look of the current version of photo `photo` of `project`, of the parts `parts`.
///
/// # Errors
/// There is no such photo (`-32602`, `missing`), or the look of those parts is not one: neither
/// part, a grade of no node or not complete (`-32602`, `out_of_range`, `look`).
pub fn look_of(project: &Project, photo: &str, parts: Parts) -> Result<PresetLook, Fault> {
    let found = project
        .photos
        .iter()
        .find(|each| each.id == photo)
        .ok_or_else(|| {
            Fault::params(format!("there is no photo {photo} in the project"))
                .with_data(json!({"reason": "missing", "photo": photo}))
        })?;
    let version = found.current().ok_or_else(|| {
        Fault::params(format!("photo {photo} has no current version"))
            .with_data(json!({"reason": "version"}))
    })?;
    let grade = &version.grade;
    let basic = parts.sliders.then(|| {
        let values = match grade.photo_node().map(|node| &node.kind) {
            Some(NodeKind::Photo(basic)) => (**basic).clone(),
            _ => Basic::default(),
        };
        let mut change = BasicChange::default();
        for (value, (name, _)) in values.values().iter().zip(SETTINGS) {
            if let Some(setting) = change.setting_mut(name) {
                *setting = Some(*value);
            }
        }
        change
    });
    let nodes = grade.without_photo_node();
    let look = PresetLook {
        basic,
        grade: (parts.grade && !nodes.is_empty()).then_some(nodes),
    };
    checked_look(look)
}

/// Whether `method` is one of this module's.
pub fn is_method(method: &str) -> bool {
    method.starts_with("photo_presets.")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    name: String,
    photo: String,
    parts: Parts,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Duplicate {
    preset: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rename {
    preset: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    preset: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Apply {
    preset: String,
    photos: Vec<String>,
    #[serde(default = "full")]
    amount: f64,
    #[serde(default)]
    revision: Option<u64>,
}

fn full() -> f64 {
    clavilux_model::photo_preset::FULL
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

/// Run `work` on a thread of its own, where it may read and write files.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Fault> + Send + 'static,
) -> Result<T, Fault> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?
}

/// The folder of the library.
///
/// # Errors
/// There is none (`-32002`, `photo_presets`).
pub fn root() -> Result<PathBuf, Fault> {
    folder().ok_or_else(|| {
        Fault::new(
            rpc::CANNOT_READ,
            "there is no folder for photo presets: set CLAVILUX_HOME or CLAVILUX_PHOTO_PRESETS",
        )
        .with_data(json!({"reason": "photo_presets"}))
    })
}

/// The edit that applies the preset `preset` to `photos` at `amount`, as the wire writes it.
#[must_use]
pub fn apply_edit(preset: &Saved, photos: &[String], amount: f64) -> Value {
    json!({
        "edit": "apply_photo_preset",
        "photos": photos,
        "preset": {"id": preset.id, "name": preset.name, "look": preset.look},
        "amount": amount,
    })
}

/// `photo_presets.list`, `.save`, `.duplicate`, `.rename`, `.delete`, `.apply`, `.export` and
/// `.import`.
#[allow(clippy::too_many_lines, reason = "an arm a method")]
pub async fn call(
    engine: &Engine,
    connection: &Connection,
    kind: session::Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let root = root()?;
    let result = match method {
        "photo_presets.list" => {
            if params.is_some_and(|p| !matches!(p.get().trim(), "{}" | "null")) {
                return Err(Fault::params("photo_presets.list takes {}").into());
            }
            let answer_value = blocking(move || {
                Ok(match list(&root) {
                    Ok(presets) => json!({"presets": presets}),
                    Err(fault) => {
                        let presets: Vec<_> = builtin::all()
                            .into_iter()
                            .map(|preset| Listed {
                                id: preset.id(),
                                name: preset.name.to_owned(),
                                builtin: true,
                                category: category_name(preset.category),
                                look: preset.look,
                            })
                            .collect();
                        json!({"presets": presets, "problem": fault.message})
                    }
                })
            })
            .await?;
            return Ok(answer(connection, id, &answer_value));
        }
        "photo_presets.save" => {
            let request: Save = rpc::params(
                method,
                r#"{"name": "Mine", "photo": "p1", "parts": {"sliders": true, "grade": true}}"#,
                params,
            )?;
            checked_name(&request.name)?;
            let look = session::read_project(engine, |project| {
                look_of(project, &request.photo, request.parts)
            })
            .await?;
            let name = request.name;
            json!(listed_mine(
                blocking(move || save_new(&root, &name, look)).await?
            ))
        }
        "photo_presets.duplicate" => {
            let request: Duplicate = rpc::params(
                method,
                r#"{"preset": "builtin:film_warm", "name": "Mine"}"#,
                params,
            )?;
            let saved = blocking(move || {
                let preset = get(&root, &request.preset)?;
                save_new(&root, &request.name, preset.look)
            })
            .await?;
            json!(listed_mine(saved))
        }
        "photo_presets.rename" => {
            let request: Rename =
                rpc::params(method, r#"{"preset": "pp1", "name": "Mine"}"#, params)?;
            let saved = blocking(move || rename(&root, &request.preset, &request.name)).await?;
            json!(listed_mine(saved))
        }
        "photo_presets.delete" => {
            let request: Named = rpc::params(method, r#"{"preset": "pp1"}"#, params)?;
            let preset = request.preset.clone();
            blocking(move || delete(&root, &preset)).await?;
            json!({"deleted": request.preset})
        }
        "photo_presets.export" => {
            let request: Export = rpc::params(
                method,
                r#"{"presets": ["pp1", ...], "path": "C:/Presets/Mine.json", "overwrite"?: false}"#,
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
        "photo_presets.import" => {
            let request: Import =
                rpc::params(method, r#"{"path": "C:/Presets/Mine.json"}"#, params)?;
            let kept = blocking(move || import(&root, &request.path)).await?;
            json!({"imported": kept.into_iter().map(listed_mine).collect::<Vec<_>>()})
        }
        "photo_presets.apply" => {
            let request: Apply = rpc::params(
                method,
                r#"{"preset": "builtin:film_warm", "photos": ["p1", ...], "amount"?: 100, "revision"?: 7}"#,
                params,
            )?;
            let name = request.preset.clone();
            let preset = blocking(move || get(&root, &name)).await?;
            return session::apply_worked_out(
                engine,
                connection,
                kind,
                id,
                request.revision,
                |_| Ok(vec![apply_edit(&preset, &request.photos, request.amount)]),
            )
            .await;
        }
        _ => {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method}"),
            )
            .into())
        }
    };
    session::tell_everyone(engine, "photo_presets.changed", &json!({})).await;
    Ok(answer(connection, id, &result))
}

/// A preset of the user's as `photo_presets.list` gives it.
fn listed_mine(preset: Saved) -> Listed {
    Listed {
        id: preset.id,
        name: preset.name,
        builtin: false,
        category: "user".to_owned(),
        look: preset.look,
    }
}

fn answer(connection: &Connection, id: &RawValue, result: &Value) -> Reply {
    match connection.queue(rpc::result_line(id, result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    }
}

#[cfg(test)]
mod tests;

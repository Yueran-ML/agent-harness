//! The plugins that read camera raw: which are installed, whether each can be used, and
//! `plugins.list`, as `PROTOCOL.md` tells it (Plugins).
//!
//! # Where plugins are
//!
//! A plugin is a folder of this user's, shared by every project: `%CLAVILUX_HOME%\plugins\<id>`,
//! else `%USERPROFILE%\.clavilux\plugins\<id>`, or a folder of the folder that
//! `CLAVILUX_PLUGINS` names (an absolute path), which the tests give. The folder holds the
//! program of the plugin, whatever that program needs (the library of the maker of a camera,
//! its licence), and `plugin.json`, its manifest:
//!
//! ```text
//! {"manifest": 1, "id": "blackmagic-raw", "name": "Blackmagic RAW", "version": "1.0.0",
//!  "executable": "clavilux-braw.exe", "args": [], "protocol": 1, "vendor": "…",
//!  "formats": [{"id": "braw", "name": "Blackmagic RAW", "extensions": ["braw"]}]}
//! ```
//!
//! The manifest is all that is read of a plugin until it is first needed: its program is not
//! started to list it. What the manifest says is held to strictly ([`read_manifest`]), since it
//! names a program that the engine will run: the id is the name of the folder, the program is a
//! file of that folder and named by its name alone, and the extensions that it claims are none
//! that the engine reads itself, nor any that a plugin before it (by their ids) claims. A
//! member that this engine does not know is not looked at, so that a plugin made for a later
//! engine is still read. A plugin whose manifest is not right is listed as one that cannot be
//! used, with why, and is never started; nothing of a plugin is ever looked for on `PATH`.
//!
//! # How they run
//!
//! [`clavilux_media::plugin`] runs them. Each process of a plugin is made to end with the
//! engine ([`crate::proxy::end_with_engine`]: a job of the system on Windows, the reaper of the
//! engine on macOS, for which it is prepared as it is started,
//! [`crate::proxy::prepare_to_end_with_engine`]), so that none goes on however the engine ends;
//! what a plugin writes on stderr goes into the log of the engine (`plugin_said`), up to a
//! measure; and as the engine ends, every plugin is asked to end, and ended if it has not in a
//! moment ([`stop`]).
//!
//! The plugins that can be used are the sources of camera raw of the process
//! ([`clavilux_media::raw::shared`]): a file whose extension one of them claims is read by it,
//! by `media.import` and by whatever else reads a file, and never by libav.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use clavilux_media::plugin::message::{is_id, MAJORS};
use clavilux_media::plugin::{Launch, Plugin, PluginSource, State};
use clavilux_media::raw::{self, RawSource};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::log::log;
use crate::rpc::{self, Fault};
use crate::session::{Connection, Reply};

/// The variable that names the folder of the plugins.
pub const VARIABLE: &str = "CLAVILUX_PLUGINS";

/// The variable that keeps plugins from the graphics card, where it is `0`.
pub const GPU_VARIABLE: &str = "CLAVILUX_PLUGIN_GPU";

/// The name of the manifest of a plugin, in its folder.
pub const MANIFEST: &str = "plugin.json";

/// The format of a manifest that this engine reads.
pub const FORMAT: u32 = 1;

/// The most bytes of a manifest.
const LONGEST_MANIFEST: u64 = 64 * 1024;

/// The most plugins that are read of the folder.
const MOST_PLUGINS: usize = 64;

/// Extensions that no plugin may claim: those of the files that the engine reads itself.
const OWN_EXTENSIONS: [&str; 33] = [
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "ts", "mts", "m2ts", "mpg", "mpeg", "vob", "mxf",
    "wav", "mp3", "flac", "ogg", "aac", "m4a", "png", "jpg", "jpeg", "webp", "tif", "tiff", "exr",
    "heic", "heif", "avif", "dng", "srt", "cube", "json",
];

/// A manifest as it is written, before it is looked at.
#[derive(Deserialize)]
struct Written {
    manifest: u32,
    id: String,
    name: String,
    version: String,
    executable: String,
    #[serde(default)]
    args: Vec<String>,
    protocol: u32,
    formats: Vec<Format>,
    #[serde(default)]
    vendor: Option<String>,
}

/// A format of files that a plugin reads, as its manifest says it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Format {
    /// Its id among the formats of the plugin.
    pub id: String,
    /// Its name, as it is shown.
    pub name: String,
    /// The extensions of its files, in lowercase, without their dots.
    pub extensions: Vec<String>,
}

/// The manifest of a plugin that can be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub vendor: Option<String>,
    /// Its program: the full path of a file of its folder.
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub formats: Vec<Format>,
}

impl Manifest {
    /// Every extension that it claims.
    fn extensions(&self) -> Vec<String> {
        self.formats
            .iter()
            .flat_map(|format| format.extensions.iter().cloned())
            .collect()
    }
}

/// Whether a text is a name that can be shown: of 1 to `most` characters, none of them a
/// control character, with no space at either end.
fn is_name(text: &str, most: usize) -> bool {
    (1..=most).contains(&text.chars().count())
        && text.trim() == text
        && !text.chars().any(char::is_control)
}

/// Whether a text is an extension: 1 to 16 of `a`–`z` and `0`–`9`.
fn is_extension(text: &str) -> bool {
    (1..=16).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// The program that a manifest names, as the full path of a file of the folder of its plugin.
fn program(dir: &Path, name: &str) -> Result<PathBuf, String> {
    // The name of a file, and nothing that leads anywhere: no folder, no drive, no `..`.
    let plain = !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':', '\0'])
        && Path::new(name).file_name().is_some_and(|file| file == name);
    if !plain {
        return Err(format!(
            "its program {name:?} is not the name of a file of its folder"
        ));
    }
    let path = dir.join(name);
    if !path.is_file() {
        return Err(format!("its program {name} is not in its folder"));
    }
    // A link that leads out of the folder is not a file of the folder.
    let inside = match (std::fs::canonicalize(&path), std::fs::canonicalize(dir)) {
        (Ok(file), Ok(folder)) => file.parent() == Some(folder.as_path()),
        _ => false,
    };
    if !inside {
        return Err(format!("its program {name} is not a file of its folder"));
    }
    Ok(path)
}

/// Check the formats that a manifest names.
fn checked_formats(formats: &[Format]) -> Result<(), String> {
    if formats.is_empty() || formats.len() > 16 {
        return Err("it names no format, or more than 16".into());
    }
    let mut claimed: Vec<&str> = Vec::new();
    for format in formats {
        if !is_id(&format.id) || !is_name(&format.name, 100) {
            return Err(format!(
                "its format {:?} has no id or no name that can be one",
                format.id
            ));
        }
        if format.extensions.is_empty() || format.extensions.len() > 8 {
            return Err(format!(
                "its format {} names no extension, or more than 8",
                format.id
            ));
        }
        for extension in &format.extensions {
            if !is_extension(extension) {
                return Err(format!(
                    "its extension {extension:?} is not 1 to 16 of a-z and 0-9"
                ));
            }
            if OWN_EXTENSIONS.contains(&extension.as_str()) {
                return Err(format!(
                    "it claims files of .{extension}, which the engine reads itself"
                ));
            }
            if claimed.contains(&extension.as_str()) {
                return Err(format!("it claims files of .{extension} twice"));
            }
            claimed.push(extension);
        }
    }
    Ok(())
}

/// Read the manifest of the plugin of a folder, whose name is `folder`.
///
/// # Errors
/// There is none, or it cannot be read, or it is not what a manifest is; or what it says is not
/// held to: the error says what, to be shown.
pub fn read_manifest(dir: &Path, folder: &str) -> Result<Manifest, String> {
    let path = dir.join(MANIFEST);
    let size = std::fs::metadata(&path)
        .map_err(|_| format!("it has no {MANIFEST}"))?
        .len();
    if size > LONGEST_MANIFEST {
        return Err(format!("its {MANIFEST} is longer than 64 KiB"));
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("its {MANIFEST} cannot be read: {error}"))?;
    checked_manifest(dir, folder, &text)
}

/// The manifest that a text is, of the plugin of a folder.
fn checked_manifest(dir: &Path, folder: &str, text: &str) -> Result<Manifest, String> {
    let written: Written = serde_json::from_str(text)
        .map_err(|error| format!("its {MANIFEST} is not what a manifest is: {error}"))?;
    if written.manifest != FORMAT {
        return Err(format!(
            "its manifest is of format {}, and this engine reads format {FORMAT}",
            written.manifest
        ));
    }
    if !is_id(&written.id) || !written.id.as_bytes()[0].is_ascii_lowercase() {
        return Err(format!(
            "its id {:?} is not 1 to 64 of a-z, 0-9, _ and -, a letter first",
            written.id
        ));
    }
    if written.id != folder {
        return Err(format!(
            "its id is {}, and its folder is named {folder}: they are to be the same",
            written.id
        ));
    }
    if !is_name(&written.name, 100) {
        return Err("its name is not 1 to 100 characters".into());
    }
    if !is_name(&written.version, 40) || written.version.contains(' ') {
        return Err("its version is not 1 to 40 characters without a space".into());
    }
    if written
        .vendor
        .as_deref()
        .is_some_and(|vendor| !is_name(vendor, 100))
    {
        return Err("its vendor is not 1 to 100 characters".into());
    }
    if !MAJORS.contains(&written.protocol) {
        return Err(format!(
            "it speaks version {} of the protocol of plugins, and this engine speaks version {}",
            written.protocol, MAJORS[0]
        ));
    }
    let args_fit = written.args.len() <= 32
        && written
            .args
            .iter()
            .all(|arg| arg.len() <= 1024 && !arg.contains('\0'));
    if !args_fit {
        return Err("its args are more than 32, or longer than 1024 bytes each".into());
    }
    checked_formats(&written.formats)?;
    Ok(Manifest {
        executable: program(dir, &written.executable)?,
        id: written.id,
        name: written.name,
        version: written.version,
        vendor: written.vendor,
        args: written.args,
        formats: written.formats,
    })
}

/// A plugin that was found.
struct Entry {
    /// The name of its folder: its id, where its manifest is right.
    folder: String,
    dir: PathBuf,
    /// The text of its manifest, by which it is known again when the folder is read again.
    text: Option<String>,
    /// Its manifest and what runs it; or why it cannot be used.
    found: Result<(Manifest, Arc<Plugin>), String>,
}

/// The plugins of a folder: each folder in it, by their names.
fn folders(root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut folders: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| Some((entry.file_name().to_str()?.to_owned(), entry.path())))
        .filter(|(name, _)| !name.starts_with('.'))
        .collect();
    folders.sort();
    folders.truncate(MOST_PLUGINS);
    folders
}

/// The plugins that are installed.
pub struct Plugins {
    /// Where they are, if there is a home to look in.
    root: Option<PathBuf>,
    /// Whether they may develop on the graphics card.
    gpu: bool,
    entries: Mutex<Vec<Entry>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Plugins {
    /// The plugins of a folder, read now; none where there is no folder.
    pub fn of(root: Option<PathBuf>, gpu: bool) -> Plugins {
        let plugins = Plugins {
            root,
            gpu,
            entries: Mutex::new(Vec::new()),
        };
        plugins.rescan();
        plugins
    }

    /// How a plugin is started.
    fn launch(&self, manifest: &Manifest, dir: &Path) -> Launch {
        let mut launch = Launch::new(&manifest.id, manifest.executable.clone(), dir.to_owned());
        launch.name.clone_from(&manifest.name);
        launch.args.clone_from(&manifest.args);
        launch.extensions = manifest.extensions();
        launch.gpu = self.gpu;
        launch.contain = Some(Arc::new(crate::proxy::end_with_engine));
        launch.prepare = Some(Arc::new(crate::proxy::prepare_to_end_with_engine));
        launch.log = Some(Arc::new(log));
        launch
    }

    /// Read the folder again. A plugin whose manifest is as it was goes on as it is; one whose
    /// manifest changed, or is gone, is stopped, and what is there now is taken in its place.
    pub fn rescan(&self) {
        let found = self.root.as_deref().map(folders).unwrap_or_default();
        let mut entries = lock(&self.entries);
        let mut before = std::mem::take(&mut *entries);
        // The extensions that the plugins before each claim, by their ids.
        let mut claimed: Vec<(String, String)> = Vec::new();
        for (folder, dir) in found {
            let text = std::fs::read_to_string(dir.join(MANIFEST)).ok();
            let manifest = read_manifest(&dir, &folder).and_then(|manifest| {
                let taken = manifest.extensions().into_iter().find_map(|extension| {
                    let (_, by) = claimed.iter().find(|(taken, _)| *taken == extension)?;
                    Some(format!(
                        "it claims files of .{extension}, which the plugin {by} reads"
                    ))
                });
                match taken {
                    Some(why) => Err(why),
                    None => Ok(manifest),
                }
            });
            // The plugin that it was before, where it is as it was: what is left in `before`
            // is stopped.
            let same = before.iter().position(|entry| {
                entry.folder == folder
                    && entry.text == text
                    && matches!((&entry.found, &manifest), (Ok((kept, plugin)), Ok(now)) if kept == now && plugin.status().state != State::Unusable)
            });
            let kept = same
                .and_then(|at| before.swap_remove(at).found.ok())
                .map(|(_, plugin)| plugin);
            let found = manifest.map(|manifest| {
                let plugin = kept.unwrap_or_else(|| Plugin::new(self.launch(&manifest, &dir)));
                (manifest, plugin)
            });
            if let Ok((manifest, _)) = &found {
                for extension in manifest.extensions() {
                    claimed.push((extension, manifest.id.clone()));
                }
            }
            entries.push(Entry {
                folder,
                dir,
                text,
                found,
            });
        }
        drop(entries);
        // What is no longer there, or is no longer what it was, is stopped.
        for entry in before {
            if let Ok((_, plugin)) = entry.found {
                plugin.stop();
            }
        }
    }

    /// Make the plugins that can be used the sources of camera raw of the process, and name
    /// those that cannot, so that a file of theirs is refused with why.
    pub fn publish(&self) {
        let entries = lock(&self.entries);
        let mut usable: Vec<Arc<dyn RawSource>> = Vec::new();
        let mut unusable = Vec::new();
        for entry in &*entries {
            match &entry.found {
                Ok((_, plugin)) => usable.push(Arc::new(PluginSource::new(Arc::clone(plugin)))),
                Err(why) => unusable.push((entry.folder.clone(), why.clone())),
            }
        }
        raw::shared().set(usable, unusable);
    }

    /// The plugins, as `plugins.list` answers them. With `start`, each that can be used and does
    /// not run is started first, which blocks for as long as each takes to greet.
    pub fn list(&self, start: bool) -> Value {
        let plugins: Vec<Arc<Plugin>> = lock(&self.entries)
            .iter()
            .filter_map(|entry| entry.found.as_ref().ok())
            .map(|(_, plugin)| Arc::clone(plugin))
            .collect();
        if start {
            for plugin in &plugins {
                // One that cannot be started is listed with why.
                let _ = plugin.start();
            }
        }
        let entries = lock(&self.entries);
        let listed: Vec<Value> = entries.iter().map(listed).collect();
        let known: Vec<Value> = raw::KNOWN_RAW
            .iter()
            .map(|known| {
                let installed = entries.iter().any(|entry| {
                    entry.found.as_ref().is_ok_and(|(manifest, _)| {
                        manifest.extensions().iter().any(|e| e == known.extension)
                    })
                });
                json!({
                    "extension": known.extension,
                    "format": known.format,
                    "plugin": known.plugin,
                    "name": known.plugin_name,
                    "installed": installed,
                })
            })
            .collect();
        json!({
            "folder": self.root.as_ref().map(|root| root.to_string_lossy()),
            "protocol": MAJORS[0],
            "plugins": listed,
            "known": known,
            "builtin": builtin(raw::shared()),
        })
    }

    /// End every plugin, as the engine ends. This blocks for a few seconds at most.
    pub fn stop(&self) {
        let entries = lock(&self.entries);
        for entry in &*entries {
            if let Ok((_, plugin)) = &entry.found {
                plugin.stop();
            }
        }
    }
}

/// The sources of camera raw that the engine has itself, as `plugins.list` lists them beside the
/// plugins: `ProRes` RAW, with why it cannot be read now (switched off in `registry`, or a libav
/// before FFmpeg 9), then `CinemaDNG` and the raw files of cameras (`LibRaw`, always there), each
/// with the settings of its developing, which the defaults of a project are made of.
fn builtin(registry: &raw::Registry) -> Value {
    use clavilux_media::{cinema_dng, prores_raw, raw_still};
    let problem = prores_raw::problem(
        registry.prores_raw_on(),
        prores_raw::avcodec_major(),
        prores_raw::has_decoder(),
    );
    json!([
        {
            "id": prores_raw::ID,
            "name": prores_raw::NAME,
            "format": prores_raw::FORMAT,
            "problem": problem,
            "settings": prores_raw::specs(0),
        },
        {
            "id": cinema_dng::ID,
            "name": cinema_dng::NAME,
            "format": cinema_dng::FORMAT,
            "problem": null,
            "settings": cinema_dng::specs(0),
        },
        {
            "id": raw_still::ID,
            "name": raw_still::NAME,
            "format": raw_still::FORMAT,
            "problem": null,
            "settings": cinema_dng::specs(0),
        },
    ])
}

/// A plugin, as `plugins.list` lists it.
fn listed(entry: &Entry) -> Value {
    let directory = entry.dir.to_string_lossy();
    match &entry.found {
        Err(why) => json!({
            "id": entry.folder,
            "name": entry.folder,
            "version": "",
            "directory": directory,
            "formats": [],
            "state": State::Unusable.name(),
            "problem": why,
            "pids": [],
        }),
        Ok((manifest, plugin)) => {
            let status = plugin.status();
            let formats: Vec<Value> = manifest
                .formats
                .iter()
                .map(|format| {
                    json!({
                        "id": format.id,
                        "name": format.name,
                        "extensions": format.extensions,
                    })
                })
                .collect();
            let mut listed = json!({
                "id": manifest.id,
                "name": manifest.name,
                "version": manifest.version,
                "directory": directory,
                "formats": formats,
                "state": status.state.name(),
                "pids": status.pids,
            });
            if let Some(vendor) = &manifest.vendor {
                listed["vendor"] = json!(vendor);
            }
            if let Some(problem) = &status.problem {
                listed["problem"] = json!(problem);
            }
            if let Some(hello) = &status.hello {
                listed["said"] = serde_json::to_value(&**hello).unwrap_or(Value::Null);
            }
            listed
        }
    }
}

/// The folder of the plugins, where there is a home to put it in.
pub fn folder() -> Option<PathBuf> {
    std::env::var_os(VARIABLE)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| crate::gallery::clavilux_home().map(|home| home.join("plugins")))
}

static SHARED: OnceLock<Plugins> = OnceLock::new();

/// The plugins of this user, read when they are first asked for.
pub fn shared() -> &'static Plugins {
    SHARED.get_or_init(|| {
        let gpu = std::env::var_os(GPU_VARIABLE).is_none_or(|value| value != "0");
        Plugins::of(folder(), gpu)
    })
}

/// Find the plugins of this user, and make those that can be used the sources of camera raw of
/// the engine: before any file is read.
pub fn install() {
    let plugins = shared();
    plugins.publish();
    let listed = plugins.list(false);
    let brief: Vec<Value> = listed["plugins"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|plugin| {
            json!({
                "id": plugin["id"],
                "version": plugin["version"],
                "state": plugin["state"],
                "problem": plugin["problem"],
            })
        })
        .collect();
    log(
        "plugins",
        &json!({ "folder": listed["folder"], "plugins": brief }),
    );
}

/// End every plugin, as the engine ends. This blocks for a few seconds at most.
pub fn stop() {
    if let Some(plugins) = SHARED.get() {
        plugins.stop();
    }
}

/// Whether a method is one of this module.
pub fn is_method(method: &str) -> bool {
    method == "plugins.list"
}

/// The params of `plugins.list`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    #[serde(default)]
    start: bool,
    #[serde(default)]
    rescan: bool,
}

/// `plugins.list`.
pub async fn call(
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked: List = if params.is_some_and(|params| params.get().trim() != "null") {
        rpc::params(
            method,
            r#"{"start": false, "rescan": false} (optional)"#,
            params,
        )?
    } else {
        List::default()
    };
    let listing = tokio::task::spawn_blocking(move || {
        let plugins = shared();
        if asked.rescan {
            plugins.rescan();
            plugins.publish();
        }
        plugins.list(asked.start)
    });
    let listed = listing
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?;
    Ok(match connection.queue(rpc::result_line(id, &listed)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of plugins, and in it a plugin of `id` whose manifest is `manifest` and whose
    /// program is a file named `program`, where one is named.
    fn plugin(root: &Path, id: &str, manifest: &Value, program: Option<&str>) -> PathBuf {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST), manifest.to_string()).unwrap();
        if let Some(program) = program {
            std::fs::write(dir.join(program), b"a program").unwrap();
        }
        dir
    }

    /// A manifest that is right, of a plugin of `id` that reads files of `extension`.
    fn manifest(id: &str, extension: &str) -> Value {
        json!({
            "manifest": 1, "id": id, "name": "Fake RAW", "version": "1.2.3",
            "executable": "fake.exe", "args": ["--serial"], "protocol": 1, "vendor": "Clavilux",
            "formats": [{"id": "fraw", "name": "Fake RAW", "extensions": [extension]}],
        })
    }

    #[test]
    fn a_manifest_that_is_right_is_read_with_the_full_path_of_its_program() {
        let root = tempfile::tempdir().unwrap();
        let mut written = manifest("fake-raw", "fraw");
        // What a later engine reads of a manifest is not looked at by this one.
        written["sandbox"] = json!({"network": false});
        let dir = plugin(root.path(), "fake-raw", &written, Some("fake.exe"));
        let read = read_manifest(&dir, "fake-raw").unwrap();
        assert_eq!(
            read,
            Manifest {
                id: "fake-raw".into(),
                name: "Fake RAW".into(),
                version: "1.2.3".into(),
                vendor: Some("Clavilux".into()),
                executable: dir.join("fake.exe"),
                args: vec!["--serial".into()],
                formats: vec![Format {
                    id: "fraw".into(),
                    name: "Fake RAW".into(),
                    extensions: vec!["fraw".into()],
                }],
            }
        );
        assert!(read.executable.is_absolute());
    }

    #[test]
    fn a_manifest_that_is_not_right_is_refused_with_what_is_wrong_with_it() {
        let root = tempfile::tempdir().unwrap();
        let refused = |change: &dyn Fn(&mut Value)| {
            let mut written = manifest("fake-raw", "fraw");
            change(&mut written);
            let dir = plugin(root.path(), "fake-raw", &written, Some("fake.exe"));
            read_manifest(&dir, "fake-raw").unwrap_err()
        };
        let set = |name: &'static str, value: Value| {
            move |written: &mut Value| written[name] = value.clone()
        };
        assert_eq!(
            refused(&set("manifest", json!(2))),
            "its manifest is of format 2, and this engine reads format 1"
        );
        assert_eq!(
            refused(&set("id", json!("Fake RAW"))),
            "its id \"Fake RAW\" is not 1 to 64 of a-z, 0-9, _ and -, a letter first"
        );
        assert_eq!(
            refused(&set("id", json!("9raw"))),
            "its id \"9raw\" is not 1 to 64 of a-z, 0-9, _ and -, a letter first"
        );
        assert_eq!(
            refused(&set("id", json!("other-raw"))),
            "its id is other-raw, and its folder is named fake-raw: they are to be the same"
        );
        assert_eq!(
            refused(&set("name", json!(" "))),
            "its name is not 1 to 100 characters"
        );
        assert_eq!(
            refused(&set("version", json!("1.0 beta"))),
            "its version is not 1 to 40 characters without a space"
        );
        assert_eq!(
            refused(&set("protocol", json!(2))),
            "it speaks version 2 of the protocol of plugins, and this engine speaks version 1"
        );
        assert_eq!(
            refused(&set("args", json!(vec!["x"; 33]))),
            "its args are more than 32, or longer than 1024 bytes each"
        );
        assert_eq!(
            refused(&set("formats", json!([]))),
            "it names no format, or more than 16"
        );
        // A program is a file of the folder, named by its name alone.
        for name in [
            "",
            "..",
            "../fake.exe",
            "bin/fake.exe",
            "bin\\fake.exe",
            "C:fake.exe",
            "C:\\Windows\\System32\\cmd.exe",
            "/bin/sh",
        ] {
            assert_eq!(
                refused(&set("executable", json!(name))),
                format!("its program {name:?} is not the name of a file of its folder"),
            );
        }
        assert_eq!(
            refused(&set("executable", json!("gone.exe"))),
            "its program gone.exe is not in its folder"
        );
        // What is not what a manifest is.
        assert!(refused(&set("formats", json!("braw")))
            .starts_with("its plugin.json is not what a manifest is: "));
        assert!(refused(&|written: &mut Value| {
            written.as_object_mut().unwrap().remove("executable");
        })
        .starts_with("its plugin.json is not what a manifest is: missing field `executable`"));
    }

    #[test]
    fn the_extensions_that_a_manifest_claims_are_held_to() {
        let root = tempfile::tempdir().unwrap();
        let refused = |formats: Value| {
            let mut written = manifest("fake-raw", "fraw");
            written["formats"] = formats;
            let dir = plugin(root.path(), "fake-raw", &written, Some("fake.exe"));
            read_manifest(&dir, "fake-raw").unwrap_err()
        };
        let format =
            |extensions: Value| json!([{"id": "fraw", "name": "Fake", "extensions": extensions}]);
        assert_eq!(
            refused(format(json!(["mp4"]))),
            "it claims files of .mp4, which the engine reads itself"
        );
        assert_eq!(
            refused(format(json!(["FRAW"]))),
            "its extension \"FRAW\" is not 1 to 16 of a-z and 0-9"
        );
        assert_eq!(
            refused(format(json!([".fraw"]))),
            "its extension \".fraw\" is not 1 to 16 of a-z and 0-9"
        );
        assert_eq!(
            refused(format(json!([]))),
            "its format fraw names no extension, or more than 8"
        );
        assert_eq!(
            refused(format(json!(["fraw", "fraw"]))),
            "it claims files of .fraw twice"
        );
        assert_eq!(
            refused(json!([{"id": "Not An Id", "name": "Fake", "extensions": ["fraw"]}])),
            "its format \"Not An Id\" has no id or no name that can be one"
        );
    }

    #[test]
    fn a_folder_without_a_manifest_or_with_one_that_is_no_json_cannot_be_used() {
        let root = tempfile::tempdir().unwrap();
        let empty = root.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(
            read_manifest(&empty, "empty").unwrap_err(),
            "it has no plugin.json"
        );
        std::fs::write(empty.join(MANIFEST), "not json").unwrap();
        assert!(read_manifest(&empty, "empty")
            .unwrap_err()
            .starts_with("its plugin.json is not what a manifest is: "));
        std::fs::write(empty.join(MANIFEST), vec![b' '; 70_000]).unwrap();
        assert_eq!(
            read_manifest(&empty, "empty").unwrap_err(),
            "its plugin.json is longer than 64 KiB"
        );
    }

    /// The plugins that are listed, each as its id, its state and why it cannot be used.
    fn states(plugins: &Plugins) -> Vec<(String, String, String)> {
        plugins.list(false)["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .map(|plugin| {
                let text = |name: &str| plugin[name].as_str().unwrap_or("").to_owned();
                (text("id"), text("state"), text("problem"))
            })
            .collect()
    }

    #[test]
    fn the_plugins_of_a_folder_are_listed_by_their_ids_each_as_it_can_be_used_or_why_not() {
        let root = tempfile::tempdir().unwrap();
        plugin(
            root.path(),
            "fake-raw",
            &manifest("fake-raw", "fraw"),
            Some("fake.exe"),
        );
        // Its manifest names a program that is not there; and a folder with no manifest.
        plugin(root.path(), "broken", &manifest("broken", "brk"), None);
        std::fs::create_dir_all(root.path().join("empty")).unwrap();
        // The same extension as a plugin before it, by their ids.
        plugin(
            root.path(),
            "zeta",
            &manifest("zeta", "fraw"),
            Some("fake.exe"),
        );
        // What is no folder, and a folder that is hidden, are no plugins.
        std::fs::write(root.path().join("readme.txt"), "plugins").unwrap();
        std::fs::create_dir_all(root.path().join(".cache")).unwrap();
        let plugins = Plugins::of(Some(root.path().to_owned()), true);
        assert_eq!(
            states(&plugins),
            [
                (
                    "broken",
                    "unusable",
                    "its program fake.exe is not in its folder"
                ),
                ("empty", "unusable", "it has no plugin.json"),
                ("fake-raw", "installed", ""),
                (
                    "zeta",
                    "unusable",
                    "it claims files of .fraw, which the plugin fake-raw reads"
                ),
            ]
            .map(|(id, state, problem)| (
                id.to_owned(),
                state.to_owned(),
                problem.to_owned()
            ))
        );
        let listed = plugins.list(false);
        assert_eq!(listed["folder"], json!(root.path().to_string_lossy()));
        assert_eq!(listed["protocol"], 1);
        assert_eq!(
            listed["plugins"][2],
            json!({
                "id": "fake-raw", "name": "Fake RAW", "version": "1.2.3", "vendor": "Clavilux",
                "directory": root.path().join("fake-raw").to_string_lossy(),
                "formats": [{"id": "fraw", "name": "Fake RAW", "extensions": ["fraw"]}],
                "state": "installed", "pids": [],
            })
        );
        assert_eq!(
            listed["plugins"][1],
            json!({
                "id": "empty", "name": "empty", "version": "",
                "directory": root.path().join("empty").to_string_lossy(),
                "formats": [], "state": "unusable", "problem": "it has no plugin.json",
                "pids": [],
            })
        );
        // Blackmagic RAW is known to need a plugin, which is not among these.
        assert_eq!(
            listed["known"],
            json!([{
                "extension": "braw", "format": "Blackmagic RAW", "plugin": "blackmagic-raw",
                "name": "Blackmagic RAW", "installed": false,
            }])
        );
    }

    #[test]
    fn no_folder_of_plugins_is_no_plugin() {
        let none = Plugins::of(None, true);
        assert_eq!(
            none.list(false),
            json!({"folder": null, "protocol": 1, "plugins": [], "known": [{
                "extension": "braw", "format": "Blackmagic RAW", "plugin": "blackmagic-raw",
                "name": "Blackmagic RAW", "installed": false,
            }], "builtin": builtin(raw::shared())})
        );
        let root = tempfile::tempdir().unwrap();
        let gone = Plugins::of(Some(root.path().join("plugins")), true);
        assert_eq!(states(&gone), [] as [(String, String, String); 0]);
    }

    #[test]
    fn prores_raw_is_listed_beside_the_plugins_with_its_settings_and_why_it_cannot_be_read() {
        let registry = raw::Registry::new();
        registry.set_prores_raw(false);
        let listed = builtin(&registry);
        let prores = &listed[0];
        assert_eq!(prores["id"], "prores-raw");
        assert_eq!(prores["name"], "ProRes RAW (FFmpeg decoder)");
        assert_eq!(prores["format"], "ProRes RAW");
        assert_eq!(
            prores["problem"],
            "it is switched off in the settings of camera raw"
        );
        let settings = prores["settings"].as_array().map_or(0, Vec::len);
        assert_eq!(settings, 6);
        assert_eq!(prores["settings"][0]["id"], "white_balance");
    }

    #[test]
    fn a_plugin_that_claims_blackmagic_raw_is_listed_as_installed_for_it() {
        let root = tempfile::tempdir().unwrap();
        let mut written = manifest("blackmagic-raw", "braw");
        written["name"] = json!("Blackmagic RAW");
        plugin(root.path(), "blackmagic-raw", &written, Some("fake.exe"));
        let plugins = Plugins::of(Some(root.path().to_owned()), true);
        assert_eq!(plugins.list(false)["known"][0]["installed"], true);
    }

    #[test]
    fn a_folder_read_again_keeps_what_is_as_it_was_and_takes_what_changed() {
        let root = tempfile::tempdir().unwrap();
        plugin(
            root.path(),
            "fake-raw",
            &manifest("fake-raw", "fraw"),
            Some("fake.exe"),
        );
        let plugins = Plugins::of(Some(root.path().to_owned()), true);
        let of = |plugins: &Plugins, id: &str| {
            lock(&plugins.entries)
                .iter()
                .find(|entry| entry.folder == id)
                .and_then(|entry| entry.found.as_ref().ok())
                .map(|(_, plugin)| Arc::clone(plugin))
        };
        let first = of(&plugins, "fake-raw").unwrap();
        // Read again with nothing changed, it is the same plugin, and one that was installed
        // meanwhile is there.
        plugin(
            root.path(),
            "other-raw",
            &manifest("other-raw", "oraw"),
            Some("fake.exe"),
        );
        plugins.rescan();
        assert!(Arc::ptr_eq(&first, &of(&plugins, "fake-raw").unwrap()));
        assert_eq!(
            states(&plugins),
            [
                ("fake-raw", "installed", ""),
                ("other-raw", "installed", "")
            ]
            .map(|(id, state, problem)| (
                id.to_owned(),
                state.to_owned(),
                problem.to_owned()
            ))
        );
        // Its manifest changed: it is another plugin, and the one before is stopped.
        let mut newer = manifest("fake-raw", "fraw");
        newer["version"] = json!("2.0.0");
        plugin(root.path(), "fake-raw", &newer, Some("fake.exe"));
        plugins.rescan();
        let second = of(&plugins, "fake-raw").unwrap();
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(first.status().state, State::Stopped);
        assert_eq!(second.status().state, State::Installed);
        // Taken away, it is listed no more, and is stopped.
        std::fs::remove_dir_all(root.path().join("fake-raw")).unwrap();
        plugins.rescan();
        assert_eq!(
            states(&plugins),
            [(
                "other-raw".to_owned(),
                "installed".to_owned(),
                String::new()
            )]
        );
        assert_eq!(second.status().state, State::Stopped);
    }

    #[test]
    fn a_plugin_is_started_as_its_manifest_says() {
        let root = tempfile::tempdir().unwrap();
        let dir = plugin(
            root.path(),
            "fake-raw",
            &manifest("fake-raw", "fraw"),
            Some("fake.exe"),
        );
        let plugins = Plugins::of(Some(root.path().to_owned()), false);
        let manifest = read_manifest(&dir, "fake-raw").unwrap();
        let launch = plugins.launch(&manifest, &dir);
        assert_eq!(
            (launch.id.as_str(), launch.name.as_str()),
            ("fake-raw", "Fake RAW")
        );
        assert_eq!(launch.executable, dir.join("fake.exe"));
        assert_eq!(launch.directory, dir);
        assert_eq!(launch.args, ["--serial"]);
        assert_eq!(launch.extensions, ["fraw"]);
        assert!(!launch.gpu, "as the engine was told");
        assert!(launch.contain.is_some() && launch.prepare.is_some() && launch.log.is_some());
    }
}

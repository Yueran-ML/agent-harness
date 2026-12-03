//! The room that the cache folder of a project takes (plan of phase 6, RC3 with P11): one
//! account of what its folders hold, the room of the project and the space left free on its
//! volume, and the deleting that `cache.clean` asks for.
//!
//! The folder of a project's caches (`<project>/cache`) holds four of them, and may hold others:
//!
//! - `render`, the entries of the render cache ([`columbina_cache::Store`]), counted from its
//!   index, with no file read;
//! - `proxies`, the proxies ([`crate::proxy`]);
//! - `thumbs` and `waveforms`, the thumbnails and the waveforms ([`crate::analysis`]);
//! - any other folder or file, counted as `other`.
//!
//! The entries and the proxies take of one room, that of the project (100 GiB unless the
//! settings of the studio say otherwise), and the volume keeps what is to be left free whatever
//! that room (20 GiB unless they say otherwise): the store keeps to both, and deletes only its
//! own entries for room ([`columbina_cache::Store::make_room`]). The proxies, the thumbnails and
//! the waveforms are counted, and deleted only when `cache.clean` asks for it: the proxies that
//! no media names, and the thumbnails and the waveforms whole, which are made again when they
//! are next asked for. A folder that a link or a junction leads out of the project is not
//! followed, and nothing is deleted through it.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use columbina_cache::{Budget, Key, Store, Volume};
use columbina_model::Project;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::background::{Pause, Permit, Said};
use crate::proxy;
use crate::rpc::{self, Fault};
use crate::session::{self, Connection, Engine, Reply};
use crate::volume::SystemVolume;

/// The name of the folder of the thumbnails, in the cache folder of a project.
pub const THUMBNAILS: &str = "thumbs";

/// The name of the folder of the waveforms, in the cache folder of a project.
pub const WAVEFORMS: &str = "waveforms";

/// The name of the folder of the proxies, in the cache folder of a project.
pub const PROXIES: &str = "proxies";

/// How long a file of a proxy is kept after it was written, whether media names it or not.
const FRESH: std::time::Duration = std::time::Duration::from_mins(1);

/// The least room of a project that may be set: 1 GiB.
pub const LEAST_PROJECT_BYTES: u64 = 1024 * 1024 * 1024;

/// The most that may be set to be left free on the volume: 1 TiB.
pub const MOST_FREE_BYTES: u64 = 1024 * 1024 * 1024 * 1024;

/// What each folder of the cache folder holds, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Used {
    /// The entries of the render cache.
    pub render: u64,
    /// The proxies.
    pub proxies: u64,
    /// The thumbnails.
    pub thumbnails: u64,
    /// The waveforms.
    pub waveforms: u64,
    /// Every other file.
    pub other: u64,
}

impl Used {
    /// What takes of the room of the project: the entries and the proxies.
    #[must_use]
    pub const fn counted(&self) -> u64 {
        self.render.saturating_add(self.proxies)
    }
}

/// What `cache.clean` deletes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Clean {
    /// Every entry of the render cache (Delete Render Cache > All).
    Render,
    /// The entries of the render cache that no timeline of the project asks for (> Unused).
    RenderUnused,
    /// The files of the proxies that no media of the project names.
    ProxiesUnused,
    /// The thumbnails and the waveforms.
    Analysis,
    /// The four.
    All,
}

/// What was deleted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Cleaned {
    /// How many files.
    pub deleted: u64,
    /// How many bytes they took.
    pub bytes: u64,
}

impl Cleaned {
    fn add(&mut self, bytes: u64) {
        self.deleted += 1;
        self.bytes = self.bytes.saturating_add(bytes);
    }

    fn and(self, other: Self) -> Self {
        Self {
            deleted: self.deleted + other.deleted,
            bytes: self.bytes.saturating_add(other.bytes),
        }
    }
}

/// The bytes of the files under `path` (or of the file itself), its folders followed and no
/// link: 0 of what is not there.
#[must_use]
pub fn bytes_under(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let Ok(listed) = fs::read_dir(path) else {
        return 0;
    };
    listed
        .flatten()
        .map(|entry| bytes_under(&entry.path()))
        .fold(0, u64::saturating_add)
}

/// The files under `dir` deleted, the folders kept, no link followed: what they were.
fn delete_under(dir: &Path) -> Cleaned {
    let mut cleaned = Cleaned::default();
    let Ok(listed) = fs::read_dir(dir) else {
        return cleaned;
    };
    for entry in listed.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            cleaned = cleaned.and(delete_under(&path));
        } else if meta.is_file() && fs::remove_file(&path).is_ok() {
            cleaned.add(meta.len());
        }
    }
    cleaned
}

/// The folder `name` of the cache folder `root` (which is canonical), where it is there and no
/// link or junction leads it elsewhere.
fn inside(root: &Path, name: &str) -> Option<PathBuf> {
    let dir = root.join(name);
    (dir.canonicalize().ok()? == dir).then_some(dir)
}

/// The cache folder of a project: its store of the render cache, the room that it keeps to, and
/// what its folders hold.
pub struct Folder {
    /// The folder of the project, as it was given.
    project: PathBuf,
    /// `<project>/cache`, as it was given.
    dir: PathBuf,
    /// The store of the render cache; none where it could not be opened (the folder may not be
    /// written, or a link leads it out of the project), and nothing is then cached. It is shared
    /// with the timeline monitor, which draws from it and writes into it (`crate::play::cache`).
    store: Option<Arc<Mutex<Store>>>,
    /// Why the store could not be opened.
    failed: Option<String>,
    /// The room, where there is no store to keep it.
    budget: Budget,
    /// What is kept free on the volume (`free_bytes` of the budget, Kept free on the disk),
    /// shared with the derived cache of video AI, which keeps to it too ([`Folder::kept_free`]).
    kept_free: Arc<AtomicU64>,
    /// What tells which entries the timelines of a project ask for (`crate::cache_render`);
    /// none until the engine gives it, and then none until a table of keys was made: every
    /// entry is then taken as asked for.
    live: Option<Live>,
}

/// What tells the keys of the frames that the timelines of a project ask of the render cache;
/// none where that is not known yet.
pub(crate) type Live = std::sync::Arc<dyn Fn(&Project) -> Option<HashSet<Key>> + Send + Sync>;

/// The store, whoever held it last: a reader that failed while it held the lock left nothing half
/// written in it (each write is a file put whole into its place).
fn store_of(store: &Mutex<Store>) -> MutexGuard<'_, Store> {
    store.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the timeline monitor reads of the settings of the cache of the project
/// (`crate::play::cache::Marks`): its mode, the marks of its clips, whether User mode keeps
/// the compositions that are not marked, and the format of its entries.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ProjectMarks;

impl crate::play::cache::Marks for ProjectMarks {
    fn mode(&self, project: &Project) -> crate::play::cache::Mode {
        use crate::play::cache::Mode;
        use columbina_model::render_cache::CacheMode;
        match project.cache.mode {
            CacheMode::Off => Mode::None,
            CacheMode::Smart => Mode::Smart,
            CacheMode::User => Mode::User,
        }
    }

    fn mark(&self, _project: &Project, clip: &columbina_model::Clip) -> crate::play::cache::Mark {
        use crate::play::cache::Mark;
        use columbina_model::render_cache::Mark as Marked;
        match clip.cache.fusion_output {
            Marked::Auto => Mark::Auto,
            Marked::On => Mark::On,
            Marked::Off => Mark::Off,
        }
    }

    fn compositions_in_user_mode(&self, project: &Project) -> bool {
        project.cache.user_fusion_effects
    }

    fn format(&self, project: &Project) -> columbina_cache::Format {
        use columbina_model::render_cache::CacheFormat;
        match project.cache.format {
            CacheFormat::Lossless => columbina_cache::Format::Lossless,
            CacheFormat::Lossy => columbina_cache::Format::Lossy,
        }
    }
}

impl Folder {
    /// The cache folder of the project in `project_dir`, its store opened with room for
    /// `budget`.
    #[must_use]
    pub fn open(project_dir: &Path, budget: Budget) -> Self {
        let mut folder = Self {
            project: project_dir.to_path_buf(),
            dir: project_dir.join("cache"),
            store: None,
            failed: None,
            budget,
            kept_free: Arc::new(AtomicU64::new(budget.free_bytes)),
            live: None,
        };
        // A cache folder that a link or a junction leads out of the project is not opened: the
        // store would make its folder there.
        let led_out = folder.dir.exists() && folder.root().is_none();
        if led_out {
            folder.failed = Some(format!("{} leads out of the project", folder.dir.display()));
            return folder;
        }
        match Store::open(&folder.dir, budget) {
            Ok(store) => folder.store = Some(Arc::new(Mutex::new(store))),
            Err(error) => folder.failed = Some(error.to_string()),
        }
        folder
    }

    /// What is kept free on the volume, as the budget says it now and whenever it is set again
    /// (`cache.budget`): the derived cache of video AI keeps to it as the render cache does.
    pub(crate) fn kept_free(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.kept_free)
    }

    /// The cache folder as the system finds it, where it is there and is in the project itself.
    fn root(&self) -> Option<PathBuf> {
        let cache = self.project.canonicalize().ok()?.join("cache");
        (self.dir.canonicalize().ok()? == cache).then_some(cache)
    }

    /// The store of the render cache, to be shared with the timeline monitor; none where it
    /// could not be opened.
    pub(crate) fn store(&self) -> Option<Arc<Mutex<Store>>> {
        self.store.clone()
    }

    /// The room that is kept to.
    #[must_use]
    pub fn budget(&self) -> Budget {
        self.store
            .as_ref()
            .map_or(self.budget, |store| store_of(store).budget())
    }

    /// What the folders hold now: the entries as the store counts them, the rest as the files
    /// are; the store is told of the proxies, which take of its room.
    pub fn used(&mut self) -> Used {
        let mut used = Used::default();
        let root = self.root();
        let listed = root.as_deref().and_then(|root| fs::read_dir(root).ok());
        for entry in listed.into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let bytes = || bytes_under(&path);
            match name.to_str() {
                Some(columbina_cache::RENDER_DIR) => {
                    used.render = self
                        .store
                        .as_ref()
                        .map_or_else(bytes, |store| store_of(store).index().bytes());
                }
                Some(PROXIES) => used.proxies = bytes(),
                Some(THUMBNAILS) => used.thumbnails = bytes(),
                Some(WAVEFORMS) => used.waveforms = bytes(),
                _ => used.other = used.other.saturating_add(bytes()),
            }
        }
        if let Some(store) = &self.store {
            store_of(store).count_proxies(used.proxies);
        }
        used
    }

    /// Tell which entries the timelines of a project ask for with `live` from now on.
    pub(crate) fn set_live(&mut self, live: Live) {
        self.live = Some(live);
    }

    /// The keys that the timelines of `project` ask for, where that is known.
    fn live_keys(&self, project: &Project) -> Option<HashSet<Key>> {
        self.live.as_ref().and_then(|live| live(project))
    }

    /// The room set anew, as the settings of the studio have it, and the cache brought within
    /// it at once: the entries that no timeline of `project` asks for go first, then the longest
    /// unused.
    pub fn set_budget(&mut self, budget: Budget, volume: &dyn Volume, project: &Project) {
        self.budget = budget;
        self.kept_free.store(budget.free_bytes, Ordering::Relaxed);
        self.used();
        let live = self.live_keys(project);
        if let Some(store) = &self.store {
            let mut store = store_of(store);
            store.set_budget(budget);
            // Until the keeper of the keys of the timelines tells which entries are asked for,
            // every one is taken as asked for: the longest unused go first.
            let asked = |key: Key| live.as_ref().is_none_or(|keys| keys.contains(&key));
            store.trim(volume, &asked);
        }
    }

    /// What `what` names deleted, of `project`. An entry that is being read is kept, and so is
    /// a proxy that media names, and a file that is being written.
    pub fn clean(&mut self, what: Clean, project: &Project) -> Cleaned {
        let root = self.root();
        let mut cleaned = Cleaned::default();
        if matches!(what, Clean::Render | Clean::All) {
            cleaned = cleaned.and(self.clean_render(&|_| false));
        }
        if what == Clean::RenderUnused {
            // Until the keeper of the keys of the timelines (`crate::cache_render`) tells which
            // entries are asked for, every one is taken as asked for: none is deleted as unused.
            let live = self.live_keys(project);
            let asked = |key: Key| live.as_ref().is_none_or(|keys| keys.contains(&key));
            cleaned = cleaned.and(self.clean_render(&asked));
        }
        if let Some(root) = &root {
            if matches!(what, Clean::ProxiesUnused | Clean::All) {
                if let Some(dir) = inside(root, PROXIES) {
                    cleaned = cleaned.and(unnamed_proxies(&dir, project));
                }
            }
            if matches!(what, Clean::Analysis | Clean::All) {
                for name in [THUMBNAILS, WAVEFORMS] {
                    if let Some(dir) = inside(root, name) {
                        cleaned = cleaned.and(delete_under(&dir));
                    }
                }
            }
        }
        self.used();
        cleaned
    }

    /// The entries of the render cache that `live` does not ask for deleted, but those being
    /// read.
    fn clean_render(&mut self, live: &dyn Fn(Key) -> bool) -> Cleaned {
        let mut cleaned = Cleaned::default();
        if let Some(store) = &self.store {
            for evicted in store_of(store).delete_unused(live) {
                cleaned.add(evicted.bytes);
            }
        }
        cleaned
    }

    /// What `cache.status` answers, with the volume asked at once and `background` beside it.
    pub fn status(&mut self, volume: &dyn Volume, background: &Value) -> Value {
        let used = self.used();
        let budget = self.budget();
        let volume_free = volume.free_bytes(&self.dir).ok();
        let full = used.counted() >= budget.project_bytes
            || volume_free.is_none_or(|free| free <= budget.free_bytes);
        json!({
            "dir": self.dir.to_string_lossy(),
            "used": used,
            "counted": used.counted(),
            "project_bytes": budget.project_bytes,
            "free_bytes": budget.free_bytes,
            "volume_free": volume_free,
            "full": full,
            "failed": self.failed,
            "background": background,
        })
    }
}

/// The files of the proxies in `dir` that no media of `project` names, deleted: only files named
/// as proxies are (never a file in the making, nor what the maker keeps of its failures), and
/// not one written in the last minute, which the maker may be about to set on its media. Paths
/// are compared as the system finds them, however they were written.
fn unnamed_proxies(dir: &Path, project: &Project) -> Cleaned {
    let canonical = |path: &Path| path.canonicalize().ok();
    let named: Vec<PathBuf> = project
        .media
        .iter()
        .filter_map(|media| media.proxy.as_ref())
        .filter_map(|made| canonical(Path::new(&made.path)))
        .collect();
    let mut cleaned = Cleaned::default();
    let Ok(listed) = fs::read_dir(dir) else {
        return cleaned;
    };
    for entry in listed.flatten() {
        let path = entry.path();
        let is_proxy = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(proxy::proxy_name);
        let Some(found) = canonical(&path) else {
            continue;
        };
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let fresh = meta
            .modified()
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_none_or(|age| age < FRESH);
        if !is_proxy || fresh || named.contains(&found) {
            continue;
        }
        if proxy::delete(dir, &path) {
            cleaned.add(meta.len());
        }
    }
    cleaned
}

/// The cache folder of a project, shared by the threads of the engine.
pub type Shared = Arc<Mutex<Folder>>;

/// Whether a method is one of this module.
pub fn is_method(method: &str) -> bool {
    matches!(
        method,
        "app.presence" | "background.pause" | "cache.status" | "cache.budget" | "cache.clean"
    )
}

/// The params of `cache.budget`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    #[serde(default)]
    project_bytes: Option<u64>,
    #[serde(default)]
    free_bytes: Option<u64>,
}

/// The params of `cache.status`, where it is given any: nothing.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

/// The params of `cache.clean`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cleaning {
    what: Clean,
}

/// The room asked for, checked, over the room kept now.
fn budget_of(asked: &Asked, now: Budget) -> Result<Budget, Fault> {
    let budget = Budget {
        project_bytes: asked.project_bytes.unwrap_or(now.project_bytes),
        free_bytes: asked.free_bytes.unwrap_or(now.free_bytes),
    };
    if budget.project_bytes < LEAST_PROJECT_BYTES {
        return Err(Fault::params(format!(
            "project_bytes is at least {LEAST_PROJECT_BYTES}"
        )));
    }
    if budget.free_bytes > MOST_FREE_BYTES {
        return Err(Fault::params(format!(
            "free_bytes is at most {MOST_FREE_BYTES}"
        )));
    }
    Ok(budget)
}

fn locked(folder: &Shared) -> std::sync::MutexGuard<'_, Folder> {
    folder.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a method of this module answers, worked out apart from the runtime: the files of the
/// cache are read and deleted here.
fn answer(
    folder: &Shared,
    permit: &Permit,
    project: &Project,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Value, Fault> {
    let now = Instant::now();
    match method {
        "app.presence" => {
            let said: Said = rpc::params(method, r#"{"front": true, "idle_ms": 1200}"#, params)?;
            permit.told(
                now,
                said.front,
                std::time::Duration::from_millis(said.idle_ms),
            );
            Ok(permit.answer(now))
        }
        "background.pause" => {
            let pause: Pause = rpc::params(method, r#"{"paused": true}"#, params)?;
            permit.set_paused(pause.paused);
            Ok(permit.answer(now))
        }
        "cache.budget" => {
            let asked: Asked = rpc::params(
                method,
                r#"{"project_bytes"?: 107374182400, "free_bytes"?: 21474836480}"#,
                params,
            )?;
            let mut folder = locked(folder);
            let budget = budget_of(&asked, folder.budget())?;
            folder.set_budget(budget, &SystemVolume, project);
            Ok(folder.status(&SystemVolume, &permit.answer(now)))
        }
        "cache.clean" => {
            let cleaning: Cleaning = rpc::params(
                method,
                r#"{"what": "render" | "render_unused" | "proxies_unused" | "analysis" | "all"}"#,
                params,
            )?;
            let mut folder = locked(folder);
            let cleaned = folder.clean(cleaning.what, project);
            let mut status = folder.status(&SystemVolume, &permit.answer(now));
            status["deleted"] = json!(cleaned.deleted);
            status["bytes"] = json!(cleaned.bytes);
            Ok(status)
        }
        _ => {
            if params.is_some_and(|params| params.get().trim() != "null") {
                let _: Nothing = rpc::params(method, "none, or {}", params)?;
            }
            let mut status = locked(folder).status(&SystemVolume, &permit.answer(now));
            // The settings of the cache of the project, for the Playback menu of the timeline.
            status["settings"] = json!(project.cache);
            Ok(status)
        }
    }
}

/// `app.presence`, `background.pause`, `cache.status`, `cache.budget` and `cache.clean`.
pub async fn call(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let project = session::snapshot(engine).await;
    let folder = Arc::clone(engine.cache_folder());
    let permit = engine.background().clone();
    let method_owned = method.to_owned();
    let params_owned: Option<Box<RawValue>> = params.map(ToOwned::to_owned);
    let answered = tokio::task::spawn_blocking(move || {
        answer(
            &folder,
            &permit,
            &project,
            &method_owned,
            params_owned.as_deref(),
        )
    })
    .await
    .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?;
    let answered = answered?;
    if method == "app.presence" {
        let said: Said = rpc::params(method, r#"{"front": true, "idle_ms": 1200}"#, params)?;
        // Said every two seconds: the saver asks for a snapshot only as the window leaves the
        // front, not each time that it says that it is behind.
        let state = engine.state.lock().await;
        if let Some(saver) = &state.saver {
            if said.front {
                saver.foregrounded();
            } else {
                saver.backgrounded();
            }
        }
    }
    Ok(match connection.queue(rpc::result_line(id, &answered)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    /// A volume with as much free as it is given, or one that does not say.
    struct Free(Option<u64>);

    impl Volume for Free {
        fn free_bytes(&self, _dir: &Path) -> io::Result<u64> {
            self.0.ok_or_else(|| io::Error::other("not said"))
        }
    }

    /// A file of `bytes` bytes, written two minutes ago.
    fn write(path: &Path, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![7u8; bytes]).unwrap();
        let then = std::time::SystemTime::now() - std::time::Duration::from_mins(2);
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(then)
            .unwrap();
    }

    /// A project folder whose cache holds a proxy named by media, one that is not, a file of a
    /// proxy in the making, two thumbnails, a waveform and a file of another kind.
    fn filled() -> (tempfile::TempDir, Project) {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let named = cache.join(PROXIES).join("m1-0123456789ab.mov");
        write(&named, 1000);
        write(&cache.join(PROXIES).join("m9-0123456789ab.mov"), 300);
        write(&cache.join(PROXIES).join("m2-0123456789ab.mov.part"), 50);
        write(&cache.join(THUMBNAILS).join("m1-a.png"), 20);
        write(&cache.join(THUMBNAILS).join("m1-b.png"), 30);
        write(&cache.join(WAVEFORMS).join("m1-c.bin"), 40);
        write(&cache.join("notes").join("kept.txt"), 5);
        let mut project = Project::sample();
        let canonical = named.canonicalize().unwrap();
        project.media[0].proxy = Some(columbina_model::Proxy {
            path: canonical.to_string_lossy().into_owned(),
            width: 1920,
            height: 1080,
            codec: "hevc".into(),
            digest_of_source: "0".repeat(64),
        });
        (dir, project)
    }

    #[test]
    fn each_folder_of_the_cache_is_counted_and_the_proxies_take_of_the_room_of_the_project() {
        let (dir, _) = filled();
        let mut folder = Folder::open(dir.path(), Budget::default());
        let used = folder.used();
        assert_eq!(
            used,
            Used {
                render: 0,
                proxies: 1350,
                thumbnails: 50,
                waveforms: 40,
                other: 5,
            }
        );
        assert_eq!(used.counted(), 1350);
        assert_eq!(store_of(folder.store.as_ref().unwrap()).used(), 1350);
    }

    #[test]
    fn the_status_says_the_room_and_that_the_cache_is_full_where_the_volume_keeps_too_little() {
        let (dir, _) = filled();
        let budget = Budget {
            project_bytes: 10_000,
            free_bytes: 5_000,
        };
        let mut folder = Folder::open(dir.path(), budget);
        let roomy = folder.status(&Free(Some(1_000_000)), &json!(null));
        assert_eq!(roomy["project_bytes"], 10_000);
        assert_eq!(roomy["free_bytes"], 5_000);
        assert_eq!(roomy["counted"], 1350);
        assert_eq!(roomy["full"], false);
        assert_eq!(
            folder.status(&Free(Some(4_000)), &json!(null))["full"],
            true
        );
        // A volume that does not say what is free is taken for full: nothing is written.
        assert_eq!(folder.status(&Free(None), &json!(null))["full"], true);
        folder.set_budget(
            Budget {
                project_bytes: 1_000,
                free_bytes: 5_000,
            },
            &Free(Some(1_000_000)),
            &Project::sample(),
        );
        assert_eq!(
            folder.status(&Free(Some(1_000_000)), &json!(null))["full"],
            true
        );
    }

    #[test]
    fn the_proxies_that_no_media_names_are_cleaned_and_the_named_one_and_one_in_the_making_are_kept(
    ) {
        let (dir, project) = filled();
        let mut folder = Folder::open(dir.path(), Budget::default());
        let cleaned = folder.clean(Clean::ProxiesUnused, &project);
        assert_eq!(
            cleaned,
            Cleaned {
                deleted: 1,
                bytes: 300,
            }
        );
        let proxies = dir.path().join("cache").join(PROXIES);
        assert!(proxies.join("m1-0123456789ab.mov").is_file());
        assert!(proxies.join("m2-0123456789ab.mov.part").is_file());
        assert!(!proxies.join("m9-0123456789ab.mov").exists());
    }

    #[test]
    fn cleaning_the_analysis_deletes_the_thumbnails_and_the_waveforms_and_nothing_else() {
        let (dir, project) = filled();
        let mut folder = Folder::open(dir.path(), Budget::default());
        let cleaned = folder.clean(Clean::Analysis, &project);
        assert_eq!(
            cleaned,
            Cleaned {
                deleted: 3,
                bytes: 90,
            }
        );
        let used = folder.used();
        assert_eq!((used.thumbnails, used.waveforms), (0, 0));
        assert_eq!((used.proxies, used.other), (1350, 5));
    }

    #[test]
    fn cleaning_all_leaves_the_named_proxy_and_what_is_not_of_the_caches() {
        let (dir, project) = filled();
        let mut folder = Folder::open(dir.path(), Budget::default());
        let cleaned = folder.clean(Clean::All, &project);
        assert_eq!(cleaned.deleted, 4);
        assert_eq!(cleaned.bytes, 390);
        let used = folder.used();
        assert_eq!(
            used,
            Used {
                render: 0,
                proxies: 1050,
                thumbnails: 0,
                waveforms: 0,
                other: 5,
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_cache_folder_that_a_link_leads_out_of_the_project_is_neither_opened_nor_cleaned() {
        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(&outside.path().join(THUMBNAILS).join("m1-a.png"), 20);
        std::os::unix::fs::symlink(outside.path(), project.path().join("cache")).unwrap();
        let mut folder = Folder::open(project.path(), Budget::default());
        assert_ne!(folder.failed, None);
        assert!(!outside.path().join(columbina_cache::RENDER_DIR).exists());
        let cleaned = folder.clean(Clean::All, &Project::sample());
        assert_eq!(cleaned, Cleaned::default());
        assert!(outside.path().join(THUMBNAILS).join("m1-a.png").is_file());
        assert_eq!(folder.used(), Used::default());
    }

    #[test]
    fn a_room_too_small_or_a_free_space_too_large_is_refused() {
        let now = Budget::default();
        let small = Asked {
            project_bytes: Some(1000),
            free_bytes: None,
        };
        assert_eq!(budget_of(&small, now).map_err(|_| ()), Err(()));
        let large = Asked {
            project_bytes: None,
            free_bytes: Some(MOST_FREE_BYTES + 1),
        };
        assert_eq!(budget_of(&large, now).map_err(|_| ()), Err(()));
        let set = Asked {
            project_bytes: Some(50 * LEAST_PROJECT_BYTES),
            free_bytes: None,
        };
        assert_eq!(
            budget_of(&set, now).map_err(|_| ()),
            Ok(Budget {
                project_bytes: 50 * LEAST_PROJECT_BYTES,
                free_bytes: now.free_bytes,
            })
        );
    }
}

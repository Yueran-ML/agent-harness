//! What the engine takes away from a project as it opens it (see `Store::open_with`): of the
//! files that it makes of media, the proxies and the scaled files (Super Scale), each that the
//! project names and that is not where the engine keeps them. The engine reads such a file in
//! place of its media, and may delete proxies once it makes another. Finished Super Scale files
//! are retained. A project or journal cannot have the engine use another file as its own.
//!
//! [`owned_files_only_json`] makes the change to the JSON of a project that is read from its
//! JSON, and [`owned_files_only`] makes it to a project that is read straight from the bytes of
//! its file. The two make the same change, so that a project is opened as the same project
//! whichever way it is read. The records of the journal, which are then done to the project,
//! may name such files too, and one that is refused may leave a part of what it did: where
//! there was any whole record, done or refused, [`owned_files_only`] makes the change once more.
//!
//! The records that are added after that were made on a project without those files, and until
//! the project is written whole, each opening does them to one that has them. They do the same
//! to both: no operation is refused because media has a proxy or a scaled file, or has none,
//! and none does anything else differently for it. An operation that sets one, or that takes
//! media away, gives the one that was there back in its inverse, which is let go once the
//! record is done. And where media is checked again, its proxy and its scaled file are checked
//! by what each says alone, as they were when they were set or read.
//!
//! Before that, the paths of media, proxies and scaled files that an older version wrote in the
//! folder of the workspace that it named `.columbina` are written where the files are now, in
//! `.clavilux`, the folder that it is renamed ([`crate::legacy`]): only where the file is no
//! longer at the old path and is at the new one, which is the same whichever way the project
//! is read and however often it is done.

use std::path::Path;

use clavilux_model::Project;
use serde_json::{json, Value};

use crate::legacy;
use crate::log::log;
use crate::proxy;
use crate::video_ai::made::super_scale;
use crate::video_ai::scaled_file;

/// Classify paths lexically before any proxy, media probe or thumbnail can
/// contact a remote share. Consent belongs to the launcher, never the project.
pub fn check_media_shares(project: &Project) -> Result<(), String> {
    use crate::session::interchange::{reach, Reach};
    use std::collections::BTreeSet;

    let allowed = std::env::var("CLAVILUX_ALLOWED_MEDIA_SHARES")
        .ok()
        .and_then(|raw| serde_json::from_str::<BTreeSet<String>>(&raw).ok())
        .unwrap_or_default();
    let mut needed = BTreeSet::new();
    for media in &project.media {
        match reach(&media.path) {
            Reach::Here => {}
            Reach::Share(share) => {
                if !allowed.contains(&share) {
                    needed.insert(share);
                }
            }
            Reach::Elsewhere => return Err("Unsafe device path in project media".to_owned()),
        }
    }
    if needed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Media share permission required: {}",
            json!(needed)
        ))
    }
}

/// Take away from the JSON of a project, before it is read as a project, every proxy
/// ([`proxy::owned_only`]) and every scaled file ([`scaled_file`]) that is not where the engine
/// keeps them, in `dir`, the directory of the project; and log each. One that names no path, or
/// one that is not absolute, which the project could not be read with, is taken away too.
pub fn owned_files_only_json(project: &mut Value, dir: &Path) {
    renamed_folder_json(project, dir);
    proxy::owned_only(project, &proxy::proxy_dir(dir));
    let generated = dir.join(super_scale::FOLDER);
    let Some(media) = project.get_mut("media").and_then(Value::as_array_mut) else {
        return;
    };
    for media in media {
        let id = media.get("id").cloned().unwrap_or_default();
        let Some(scaled) = media
            .get_mut("ai")
            .and_then(|ai| ai.get_mut("scaled"))
            .filter(|scaled| !scaled.is_null())
        else {
            continue;
        };
        let path = scaled.get("path").and_then(Value::as_str);
        let owned = id
            .as_str()
            .zip(path)
            .is_some_and(|(id, path)| scaled_file(&generated, Some(id), Path::new(path)));
        if owned {
            continue;
        }
        let path = path.map(str::to_owned);
        *scaled = Value::Null;
        log_scaled(&id, path.as_deref());
    }
}

/// Take away from `project`, before it is checked or after the records of its journal, what
/// [`owned_files_only_json`] takes away from the JSON of a project, and log each as it does.
/// `dir` is the directory of the project.
pub fn owned_files_only(project: &mut Project, dir: &Path) {
    renamed_folder(project, dir);
    let proxies = proxy::proxy_dir(dir);
    let generated = dir.join(super_scale::FOLDER);
    for media in &mut project.media {
        if let Some(proxy) = &media.proxy {
            if !proxy::owned(&proxies, Path::new(&proxy.path)) {
                let path = proxy.path.clone();
                media.proxy = None;
                log(
                    "proxy_dropped",
                    &json!({
                        "media": media.id,
                        "path": path,
                        "message": "the proxy is not in the directory of the proxies of the project",
                    }),
                );
            }
        }
        if let Some(scaled) = &media.ai.scaled {
            if !scaled_file(&generated, Some(media.id.as_str()), Path::new(&scaled.path)) {
                let path = scaled.path.clone();
                media.ai.scaled = None;
                log_scaled(&json!(media.id), Some(path.as_str()));
            }
        }
    }
}

/// Write in the JSON of a project the paths of its media, its proxies and its scaled files that
/// an older version wrote in the folder of the workspace that it named `.columbina`, and that are
/// now in `.clavilux`, the folder of `dir`, as that folder was renamed ([`legacy::moved`]); and
/// log each. They are then the engine's own again, where they are.
fn renamed_folder_json(project: &mut Value, dir: &Path) {
    let Some((old, new)) = legacy::renamed_folder(dir) else {
        return;
    };
    let Some(media) = project.get_mut("media").and_then(Value::as_array_mut) else {
        return;
    };
    for media in media {
        let id = media.get("id").cloned().unwrap_or_default();
        move_path(media.get_mut("path"), &id, (&old, &new));
        move_path(
            media
                .get_mut("proxy")
                .and_then(|proxy| proxy.get_mut("path")),
            &id,
            (&old, &new),
        );
        move_path(
            media
                .get_mut("ai")
                .and_then(|ai| ai.get_mut("scaled"))
                .and_then(|scaled| scaled.get_mut("path")),
            &id,
            (&old, &new),
        );
    }
}

/// [`renamed_folder_json`], for a project that is read straight.
fn renamed_folder(project: &mut Project, dir: &Path) {
    let Some((old, new)) = legacy::renamed_folder(dir) else {
        return;
    };
    let folders = (old.as_path(), new.as_path());
    for media in &mut project.media {
        let id = json!(media.id);
        if let Some(moved) = legacy::moved(&media.path, folders) {
            log_moved(&id, &media.path, &moved);
            media.path = moved;
        }
        if let Some(moved) = media
            .proxy
            .as_ref()
            .and_then(|proxy| legacy::moved(&proxy.path, folders))
        {
            if let Some(proxy) = &mut media.proxy {
                log_moved(&id, &proxy.path, &moved);
                proxy.path = moved;
            }
        }
        if let Some(moved) = media
            .ai
            .scaled
            .as_ref()
            .and_then(|scaled| legacy::moved(&scaled.path, folders))
        {
            if let Some(scaled) = &mut media.ai.scaled {
                log_moved(&id, &scaled.path, &moved);
                scaled.path = moved;
            }
        }
    }
}

/// Write the path in `field`, of the media `id`, where it moved from `old` to `new`.
fn move_path(field: Option<&mut Value>, id: &Value, (old, new): (&Path, &Path)) {
    let Some(field) = field else {
        return;
    };
    let Some(moved) = field
        .as_str()
        .and_then(|path| legacy::moved(path, (old, new)))
    else {
        return;
    };
    log_moved(id, field.as_str().unwrap_or_default(), &moved);
    *field = Value::String(moved);
}

/// Log that a path of the media `id` was written where its file is now.
fn log_moved(id: &Value, from: &str, to: &str) {
    log(
        "path_moved",
        &json!({
            "media": id,
            "from": from,
            "to": to,
            "message": "the folder .columbina of the workspace is now .clavilux",
        }),
    );
}

/// Log that the scaled file at `path` was taken away from the media `id`.
fn log_scaled(id: &Value, path: Option<&str>) {
    log(
        "scaled_dropped",
        &json!({
            "media": id,
            "path": path,
            "message": "it is not a scaled file of the media in the project's generated folder",
        }),
    );
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use clavilux_model::super_scale::{Scaled, SuperScale};
    use clavilux_model::{History, Media, Op, Proxy};
    use clavilux_store::{Saver, Store, JOURNAL_FILE, PROJECT_FILE};

    use super::*;

    /// The directory of a project, with the folders where the engine keeps the proxies and the
    /// scaled files, and one where it keeps neither.
    struct Folders {
        root: tempfile::TempDir,
        proxies: PathBuf,
        generated: PathBuf,
        elsewhere: PathBuf,
    }

    impl Folders {
        fn new() -> Folders {
            let root = tempfile::tempdir().unwrap();
            let proxies = proxy::proxy_dir(root.path());
            let generated = root.path().join(super_scale::FOLDER);
            let elsewhere = root.path().join("elsewhere");
            for folder in [&proxies, &generated, &elsewhere] {
                std::fs::create_dir_all(folder).unwrap();
            }
            Folders {
                root,
                proxies,
                generated,
                elsewhere,
            }
        }

        /// The project, opened as the engine opens it.
        fn open(&self) -> Project {
            let dir = self.root.path();
            let (_, project) = Store::open_with(
                dir,
                |project| owned_files_only_json(project, dir),
                |project| owned_files_only(project, dir),
            )
            .unwrap();
            project
        }
    }

    /// A proxy of the media `id` in `folder`, named as the engine names it.
    fn proxy(folder: &Path, id: &str) -> Proxy {
        let path = folder.join(format!("{id}-0123456789ab.mov"));
        Proxy {
            path: path.to_str().unwrap().to_owned(),
            width: 960,
            height: 540,
            codec: "prores".to_owned(),
            digest_of_source: "0".repeat(64),
        }
    }

    /// A scaled file of the media `id` in `folder`, named as the engine names it.
    fn scaled(folder: &Path, id: &str) -> Scaled {
        let path = folder.join(format!("{id}-ss2-0123456789ab.mov"));
        Scaled {
            path: path.to_str().unwrap().to_owned(),
            width: 3840,
            height: 2160,
            codec: "prores".to_owned(),
            digest_of_source: "0".repeat(64),
            settings: "0123456789abcdef0123456789abcdef".to_owned(),
        }
    }

    /// The media of the sample as `id`, with a Super Scale, and the proxy and the scaled file
    /// given.
    fn media(id: &str, proxy: Option<Proxy>, scaled: Option<Scaled>) -> Media {
        let mut media = Media::clone(&Project::sample().media[0]);
        media.id = id.to_owned();
        media.proxy = proxy;
        media.ai.super_scale = Some(SuperScale::new(2));
        media.ai.scaled = scaled;
        media
    }

    /// The bytes of `project` in the two ways that a project is read: as the engine writes it,
    /// `schema` first, which is read straight; and from a `Value`, its keys in order, so that
    /// `schema` is not first and it is read from its JSON.
    fn both_ways(project: &Project) -> [Vec<u8>; 2] {
        let value = serde_json::to_value(project).unwrap();
        [
            serde_json::to_vec_pretty(project).unwrap(),
            serde_json::to_vec_pretty(&value).unwrap(),
        ]
    }

    /// Whether each media of `project` has a proxy, and whether it has a scaled file.
    fn held(project: &Project) -> Vec<(bool, bool)> {
        project
            .media
            .iter()
            .map(|media| (media.proxy.is_some(), media.ai.scaled.is_some()))
            .collect()
    }

    #[test]
    fn a_project_opened_straight_or_from_its_json_keeps_only_the_files_of_its_own() {
        let folders = Folders::new();
        let (proxies, generated) = (&folders.proxies, &folders.generated);
        let elsewhere = &folders.elsewhere;
        // Each scaled file named below by its whole path is there, but that of m7: each other
        // that is taken away is so for where it lies, or for the media that it is named by.
        for folder in [generated, elsewhere] {
            for id in ["m1", "m3", "m4", "m5"] {
                std::fs::write(scaled(folder, id).path, b"scaled").unwrap();
            }
        }
        let mut project = Project::sample();
        // Above the numbers of the ids below, so that it is opened as it is written.
        project.next_id = 100;
        project.media = vec![
            // Both the engine's own.
            media(
                "m1",
                Some(proxy(proxies, "m1")),
                Some(scaled(generated, "m1")),
            )
            .into(),
            // Both at paths that are not absolute, with which the project could not be read.
            media(
                "m2",
                Some(proxy(Path::new("cache/proxies"), "m2")),
                Some(scaled(Path::new("generated"), "m2")),
            )
            .into(),
            // Both elsewhere, and each alone.
            media(
                "m3",
                Some(proxy(elsewhere, "m3")),
                Some(scaled(elsewhere, "m3")),
            )
            .into(),
            media(
                "m4",
                Some(proxy(proxies, "m4")),
                Some(scaled(elsewhere, "m4")),
            )
            .into(),
            media(
                "m5",
                Some(proxy(elsewhere, "m5")),
                Some(scaled(generated, "m5")),
            )
            .into(),
            // A scaled file of other media, and one that is gone.
            media("m6", None, Some(scaled(generated, "m1"))).into(),
            media("m7", None, Some(scaled(generated, "m7"))).into(),
        ];
        let kept = [
            (true, true),
            (false, false),
            (false, false),
            (true, false),
            (false, true),
            (false, false),
            (false, false),
        ];
        // Nothing else of the project is changed.
        let mut expected = project.clone();
        for (media, (proxy, scaled)) in expected.media.iter_mut().zip(kept) {
            if !proxy {
                media.proxy = None;
            }
            if !scaled {
                media.ai.scaled = None;
            }
        }

        for bytes in both_ways(&project) {
            std::fs::write(folders.root.path().join(PROJECT_FILE), bytes).unwrap();
            let opened = folders.open();
            assert_eq!(held(&opened), kept);
            assert_eq!(opened, expected);
        }
    }

    #[test]
    fn the_files_that_an_older_version_named_in_its_folder_are_found_in_the_folder_renamed() {
        let workspace = tempfile::tempdir().unwrap();
        let dir = workspace.path().join(legacy::FOLDER).join("studio");
        let old_dir = workspace.path().join(legacy::PROJECT_FOLDER).join("studio");
        let (proxies, generated) = (proxy::proxy_dir(&dir), dir.join(super_scale::FOLDER));
        for folder in [&proxies, &generated] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let (old_proxies, old_generated) = (
            proxy::proxy_dir(&old_dir),
            old_dir.join(super_scale::FOLDER),
        );
        // The files, moved with the folder: those of m1, and none of m2.
        std::fs::write(proxy(&proxies, "m1").path, b"proxy").unwrap();
        std::fs::write(scaled(&generated, "m1").path, b"scaled").unwrap();
        std::fs::write(generated.join("still.png"), b"png").unwrap();
        let mut project = Project::sample();
        project.next_id = 100;
        let mut first = media(
            "m1",
            Some(proxy(&old_proxies, "m1")),
            Some(scaled(&old_generated, "m1")),
        );
        first.path = old_generated.join("still.png").to_str().unwrap().to_owned();
        let second = media(
            "m2",
            Some(proxy(&old_proxies, "m2")),
            Some(scaled(&old_generated, "m2")),
        );
        let elsewhere = second.path.clone();
        project.media = vec![first.into(), second.into()];

        for bytes in both_ways(&project) {
            std::fs::write(dir.join(PROJECT_FILE), bytes).unwrap();
            let (_, opened) = Store::open_with(
                &dir,
                |project| owned_files_only_json(project, &dir),
                |project| owned_files_only(project, &dir),
            )
            .unwrap();
            let [first, second] = opened.media.as_slice() else {
                panic!("two media");
            };
            assert_eq!(first.path, generated.join("still.png").to_str().unwrap());
            assert_eq!(
                first.proxy.as_ref().map(|proxy| proxy.path.as_str()),
                Some(proxy(&proxies, "m1").path.as_str())
            );
            assert_eq!(
                first.ai.scaled.as_ref().map(|scaled| scaled.path.as_str()),
                Some(scaled(&generated, "m1").path.as_str())
            );
            // What is not in the renamed folder is left as it was, or taken away as before.
            assert_eq!(second.path, elsewhere);
            assert_eq!(held(&opened)[1], (false, false));
        }
    }

    #[test]
    fn a_scaled_file_that_names_no_path_does_not_keep_a_project_from_being_opened() {
        let folders = Folders::new();
        for scaled in [json!({}), json!({ "path": 5 }), json!("m1.mov")] {
            let mut value = serde_json::to_value(Project::sample()).unwrap();
            value["media"][0]["ai"] = json!({ "scaled": scaled });
            std::fs::write(
                folders.root.path().join(PROJECT_FILE),
                serde_json::to_vec_pretty(&value).unwrap(),
            )
            .unwrap();
            assert_eq!(folders.open(), Project::sample(), "{scaled}");
        }
    }

    /// Write `bytes` as the project of `dir`, with a journal beside it that holds a record of
    /// each of `ops`, as an engine that ended suddenly leaves the two. The saver that is given
    /// writes the project whole when it is dropped.
    fn left(dir: &Path, bytes: &[u8], ops: &[Op]) -> Saver {
        std::fs::write(dir.join(PROJECT_FILE), bytes).unwrap();
        // With a journal beside it, though one that holds nothing yet, a project is not written
        // whole at its first change: that is kept by a record, as those after it are.
        std::fs::write(dir.join(JOURNAL_FILE), b"").unwrap();
        let (store, project) = Store::open(dir).unwrap();
        let saver = Saver::with_period(store, Duration::from_millis(1), |_| {}).unwrap();
        let mut history = History::new(project);
        for op in ops {
            let applied = history.apply(vec![op.clone()], "agent").unwrap();
            saver.committed(history.snapshot(), applied.next_id, &applied.done);
        }
        assert!(saver.settle(), "the records were not kept");
        assert_eq!(saver.saves(), 0, "the project was written whole");
        saver
    }

    #[test]
    fn a_file_elsewhere_that_a_record_of_the_journal_names_is_taken_away_after_it_is_done() {
        let folders = Folders::new();
        let (proxies, generated) = (&folders.proxies, &folders.generated);
        let elsewhere = &folders.elsewhere;
        for (folder, id) in [(generated, "m1"), (elsewhere, "m2"), (elsewhere, "new")] {
            std::fs::write(scaled(folder, id).path, b"scaled").unwrap();
        }
        let set_proxy = |folder: &Path, id: &str| Op::SetProxy {
            media: id.to_owned(),
            proxy: Some(proxy(folder, id)),
        };
        let set_scaled = |folder: &Path, id: &str| Op::SetMediaAi {
            id: id.to_owned(),
            transcript: None,
            people: None,
            sound: None,
            beats: None,
            super_scale: None,
            scaled: Some(Some(scaled(folder, id))),
        };
        let ops = vec![
            set_proxy(proxies, "m1"),
            set_scaled(generated, "m1"),
            set_proxy(elsewhere, "m2"),
            set_scaled(elsewhere, "m2"),
            Op::AddMedia {
                media: media(
                    "new",
                    Some(proxy(elsewhere, "new")),
                    Some(scaled(elsewhere, "new")),
                ),
                index: None,
            },
        ];
        let mut project = Project::sample();
        project.media.push(media("m2", None, None).into());

        for bytes in both_ways(&project) {
            let saver = left(folders.root.path(), &bytes, &ops);
            // Every record is done to the project.
            let (_, done) = Store::open(folders.root.path()).unwrap();
            assert_eq!(held(&done), [(true, true); 3]);
            // And then what is elsewhere is taken away, and what is the engine's own is kept.
            let opened = folders.open();
            assert_eq!(
                held(&opened),
                [(true, true), (false, false), (false, false)]
            );
            assert_eq!(opened.media[0], done.media[0]);
            drop(saver);
        }
    }
}

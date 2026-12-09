//! What Columbina, as Clavilux was called before it was renamed, left behind it, and what the
//! engine still reads of it: what an older version wrote is read by either name, and what this
//! one writes has the new name.
//!
//! - **The environment** ([`copy_environment`]): each `COLUMBINA_<X>` is given to the engine,
//!   and to every process that it starts, as `CLAVILUX_<X>` where that is not set.
//! - **The files of presets** that an older version wrote or exported say that they are
//!   [`PHOTO_PRESETS_FORMAT`], [`RENDER_PRESET_FORMAT`] or [`RENDER_PRESETS_FORMAT`].
//! - **The folder of the project**: a workspace kept the files of the program in
//!   [`PROJECT_FOLDER`], which the program that starts the engine renames [`FOLDER`] once; the
//!   project names its proxies, its scaled files and its media there by their whole paths
//!   (`opening`).
//! - **The folder of this user** (`.columbina` in the home folder) and the user's folder of AI
//!   are found by `clavilux_infer::paths`.

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

/// What the variables of the environment of an older version began with.
pub const VARIABLE_PREFIX: &str = "COLUMBINA_";

/// What they begin with now.
const NEW_VARIABLE_PREFIX: &str = "CLAVILUX_";

/// What a file of presets of the Photo page said that it was (`photo_presets::FILE_FORMAT`).
pub const PHOTO_PRESETS_FORMAT: &str = "columbina.photo_presets";

/// What a render preset of the library said that it was (`render_presets::PRESET_FORMAT`).
pub const RENDER_PRESET_FORMAT: &str = "columbina.render_preset";

/// What a file of render presets, exported, said that it was (`render_presets::FILE_FORMAT`).
pub const RENDER_PRESETS_FORMAT: &str = "columbina.render_presets";

/// The folder of a workspace that the files of the program are kept in (`<workspace>/.clavilux`,
/// the project being `<workspace>/.clavilux/studio`).
pub const FOLDER: &str = ".clavilux";

/// What that folder was called by an older version.
pub const PROJECT_FOLDER: &str = ".columbina";

/// Give each variable of the environment of an older version, `COLUMBINA_<X>`, its new name,
/// `CLAVILUX_<X>`, where that is not set, so that the engine and every process that it starts
/// read it by the new name. It is the first thing that `main` does, before any thread is
/// started, since the environment of a process is not to be changed while another thread may
/// read it.
pub fn copy_environment() {
    let old: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    for (name, value) in old {
        let Some(new) = new_name(&name) else {
            continue;
        };
        if std::env::var_os(&new).is_none() {
            std::env::set_var(new, value);
        }
    }
}

/// The new name of a variable of an older version (`COLUMBINA_HOME` is `CLAVILUX_HOME`), or none
/// where `name` is not one. Windows does not tell the case of the names apart, and here neither
/// does this.
#[must_use]
pub fn new_name(name: &OsStr) -> Option<OsString> {
    let name = name.to_str()?;
    let (prefix, rest) = name.split_at_checked(VARIABLE_PREFIX.len())?;
    let same = if cfg!(windows) {
        prefix.eq_ignore_ascii_case(VARIABLE_PREFIX)
    } else {
        prefix == VARIABLE_PREFIX
    };
    (same && !rest.is_empty()).then(|| OsString::from(format!("{NEW_VARIABLE_PREFIX}{rest}")))
}

/// Where the project in `dir` is in the folder of the program in its workspace
/// (`<workspace>/.clavilux/…`): that folder as an older version named it, `.columbina` beside it,
/// and the folder itself. None where `dir` is not in such a folder.
#[must_use]
pub fn renamed_folder(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let folder = dir
        .ancestors()
        .find(|folder| folder.file_name() == Some(OsStr::new(FOLDER)))?;
    Some((folder.with_file_name(PROJECT_FOLDER), folder.to_owned()))
}

/// `path`, which a project wrote when its folder was `old` (`<workspace>/.columbina`), in the
/// folder `new` that it is now: only where it is in `old`, by plain names, is not there, and the
/// same path in `new` is. None otherwise, where it is to be left as it is.
#[must_use]
pub fn moved(path: &str, (old, new): (&Path, &Path)) -> Option<String> {
    let rest = Path::new(path).strip_prefix(old).ok()?;
    if !rest
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let there = |path: &Path| std::fs::symlink_metadata(path).is_ok();
    let moved = new.join(rest);
    if there(Path::new(path)) || !there(&moved) {
        return None;
    }
    moved.to_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_of_an_older_version_has_its_new_name() {
        let named = |name: &str| new_name(OsStr::new(name)).map(|name| name.into_string().unwrap());
        assert_eq!(named("COLUMBINA_HOME").as_deref(), Some("CLAVILUX_HOME"));
        assert_eq!(
            named("COLUMBINA_AI_HOME").as_deref(),
            Some("CLAVILUX_AI_HOME")
        );
        for other in [
            "COLUMBINA_",
            "COLUMBINA",
            "CLAVILUX_HOME",
            "HOME",
            "XCOLUMBINA_HOME",
            "",
        ] {
            assert_eq!(named(other), None, "{other}");
        }
        // Windows does not tell the case of the names of its variables apart.
        let lower = named("columbina_home");
        if cfg!(windows) {
            assert_eq!(lower.as_deref(), Some("CLAVILUX_home"));
        } else {
            assert_eq!(lower, None);
        }
    }

    #[test]
    fn the_folder_of_a_project_as_an_older_version_named_it_is_beside_it() {
        let workspace = Path::new("work").join("film");
        let (old, new) = renamed_folder(&workspace.join(FOLDER).join("studio")).unwrap();
        assert_eq!(old, workspace.join(PROJECT_FOLDER));
        assert_eq!(new, workspace.join(FOLDER));
        assert_eq!(renamed_folder(&workspace.join("studio")), None);
        assert_eq!(
            renamed_folder(&workspace.join(PROJECT_FOLDER).join("studio")),
            None
        );
    }

    #[test]
    fn a_path_in_the_folder_of_an_older_version_is_moved_where_the_file_now_is() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join(PROJECT_FOLDER);
        let new = root.path().join(FOLDER);
        std::fs::create_dir_all(new.join("studio").join("generated")).unwrap();
        std::fs::write(new.join("studio").join("generated").join("p1.png"), b"p").unwrap();
        let folders = (old.as_path(), new.as_path());
        let path = |folder: &Path, name: &str| {
            folder
                .join("studio")
                .join("generated")
                .join(name)
                .to_str()
                .unwrap()
                .to_owned()
        };

        assert_eq!(
            moved(&path(&old, "p1.png"), folders),
            Some(path(&new, "p1.png"))
        );
        // Not where the file is not in the new folder either.
        assert_eq!(moved(&path(&old, "p2.png"), folders), None);
        // Not where it is outside the old folder, or reaches out of it.
        assert_eq!(moved(&path(&new, "p1.png"), folders), None);
        let outside = root.path().join("p1.png");
        assert_eq!(moved(outside.to_str().unwrap(), folders), None);
        let up = old.join("..").join(FOLDER).join("studio");
        assert_eq!(moved(up.to_str().unwrap(), folders), None);
        // Not where the file is still in the old folder.
        std::fs::create_dir_all(old.join("studio").join("generated")).unwrap();
        std::fs::write(old.join("studio").join("generated").join("p1.png"), b"p").unwrap();
        assert_eq!(moved(&path(&old, "p1.png"), folders), None);
    }
}

//! The models and runtimes that the engine knows (§12.4 of the photo tiers spec): what each is,
//! where its files are downloaded from, how they are checked, what they hold, and the licence
//! texts that go with them. The registry is `models.json`, built into the engine.
//!
//! A file whose `sha256` is not pinned (`null` until the author pins the files he mirrored) cannot
//! be downloaded, only imported by hand; every entry holds its licence texts as files of its own
//! (role `licence`), mirrored and downloaded with it, so that every model on a user's computer
//! carries its licence.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::InferError;

/// The registry that the engine is built with.
const MODELS_JSON: &str = include_str!("models.json");

/// What a URL of the registry begins with where it is under the mirror.
const MIRROR: &str = "<mirror>";

/// The version of the registry's format that this engine reads.
pub const FORMAT: u32 = 1;

/// The id of the GPU runtime: ONNX Runtime with `DirectML`.
pub const GPU_RUNTIME: &str = "onnxruntime-directml";

/// The models whose versions are in the key of a photo's analysis (§13.2.4): faces, their
/// meshes, the poses of people and the parts of people.
pub const ANALYSIS_MODELS: [&str; 4] = [
    "blazeface_full",
    "face_mesh",
    "pose_full",
    "selfie_multiclass",
];

/// The models and runtimes that the engine knows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    /// The version of the format, [`FORMAT`].
    pub version: u32,
    /// The folder of the mirror that `<mirror>` stands for in the URLs.
    pub mirror: String,
    /// The runtimes downloaded on demand (the GPU runtime).
    pub runtimes: Vec<Entry>,
    /// The models.
    pub models: Vec<Entry>,
}

/// Whether an entry of the registry is a runtime or a model: where its files are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Runtime,
    Model,
}

/// A model or a runtime, as the registry holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub version: String,
    pub title: String,
    /// What the engine uses it for: the kinds of the jobs that run it (`subject`, `people`,
    /// `object`, `sky`, `remove`, `upscale`, `analyze`, `beauty`, `skin`, `blemishes`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub purpose: Vec<String>,
    /// The licence of its weights (or of the runtime).
    pub licence: String,
    /// What its licence or its model card asks to be said: the terms of its training data, and
    /// for a model that the author converted to ONNX, that it was converted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    /// Its model card, or the page it is published on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The bytes that it is estimated to take once its sessions are made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<u64>,
    pub files: Vec<File>,
}

/// A file of an entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    /// Its name in the entry's folder.
    pub name: String,
    /// Its size in bytes, where pinned.
    pub size: Option<u64>,
    /// Its SHA-256 in lowercase hexadecimal, where pinned: a file without one cannot be
    /// downloaded.
    pub sha256: Option<String>,
    /// Where it is downloaded from, tried in this order (the mirror first).
    pub urls: Vec<String>,
    /// `licence` for a licence text, a notice or a model card that goes with the entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// The inputs of a model's file, in the order they are bound.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<TensorSpec>,
    /// The outputs of a model's file, in the order they are given back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<TensorSpec>,
}

/// What a file of an entry is for, beside what runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// A licence text, a notice, or a model card that goes with the entry.
    Licence,
}

/// An input or an output of a model's file, as the registry assumes it until the file is
/// converted and checked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TensorSpec {
    pub name: String,
    #[serde(rename = "type")]
    pub element: Element,
    /// Its dimensions, -1 where one is dynamic.
    pub shape: Vec<i64>,
    /// How a picture's samples are laid out in it, where it is a picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
    /// The values it holds, low and high, where they are bounded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<[f64; 2]>,
}

/// The type of a tensor's samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Element {
    F32,
    U8,
    I64,
}

/// How a picture's samples are laid out in a tensor: channels first (`nchw`), or each pixel's
/// channels together (`nhwc`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Nchw,
    Nhwc,
}

impl Registry {
    /// The registry that the engine is built with (`models.json`), read once. Should it not be
    /// well formed (the tests of this crate say it is), it is empty: no model is known.
    #[must_use]
    pub fn builtin() -> &'static Registry {
        static BUILTIN: OnceLock<Registry> = OnceLock::new();
        BUILTIN.get_or_init(|| Registry::parse(MODELS_JSON).unwrap_or_else(|_| Registry::empty()))
    }

    /// A registry that knows nothing.
    #[must_use]
    pub fn empty() -> Registry {
        Registry {
            version: FORMAT,
            mirror: String::new(),
            runtimes: Vec::new(),
            models: Vec::new(),
        }
    }

    /// A registry read from its JSON, checked, with `<mirror>` at the start of a URL made the
    /// mirror's folder.
    ///
    /// # Errors
    /// [`InferError::Corrupt`] where the JSON is not a registry of [`FORMAT`], an id is given
    /// twice, an id, a version or a file's name is not a plain name of a file (it becomes a
    /// folder or a file under the data root), a file's name is given twice in an entry or is
    /// one that the engine writes itself (`imported.json`, a part), or a SHA-256 is not 64
    /// lowercase hexadecimal digits.
    pub fn parse(json: &str) -> Result<Registry, InferError> {
        let mut registry: Registry = serde_json::from_str(json)
            .map_err(|error| InferError::Corrupt(format!("the registry ({error})")))?;
        registry.check()?;
        let mirror = registry.mirror.clone();
        for entry in registry.runtimes.iter_mut().chain(&mut registry.models) {
            for file in &mut entry.files {
                for url in &mut file.urls {
                    if let Some(rest) = url.strip_prefix(MIRROR) {
                        *url = format!("{mirror}{rest}");
                    }
                }
            }
        }
        Ok(registry)
    }

    fn check(&self) -> Result<(), InferError> {
        let refused = |why: String| Err(InferError::Corrupt(format!("the registry ({why})")));
        if self.version != FORMAT {
            return refused(format!("its format is {}, not {FORMAT}", self.version));
        }
        // Ids and names are folders and files of their own, which Windows tells apart only by
        // more than their letter case.
        let mut ids = BTreeSet::new();
        for entry in self.runtimes.iter().chain(&self.models) {
            if !ids.insert(entry.id.to_ascii_lowercase()) {
                return refused(format!("{} is given twice", entry.id));
            }
            for name in [&entry.id, &entry.version] {
                if !plain_name(name) {
                    return refused(format!("{name} of {} is not a plain name", entry.id));
                }
            }
            let mut names = BTreeSet::new();
            for file in &entry.files {
                if !plain_name(&file.name) || file.name.eq_ignore_ascii_case(crate::paths::IMPORTED)
                {
                    return refused(format!(
                        "{} of {} is not a name it may have",
                        file.name, entry.id
                    ));
                }
                if !names.insert(file.name.to_ascii_lowercase()) {
                    return refused(format!("{} of {} is given twice", file.name, entry.id));
                }
                if file
                    .sha256
                    .as_deref()
                    .is_some_and(|sha256| !is_sha256(sha256))
                {
                    return refused(format!("the SHA-256 of {} of {}", file.name, entry.id));
                }
            }
        }
        Ok(())
    }

    /// The model of id `id`.
    #[must_use]
    pub fn model(&self, id: &str) -> Option<&Entry> {
        self.models.iter().find(|entry| entry.id == id)
    }

    /// The runtime of id `id`.
    #[must_use]
    pub fn runtime(&self, id: &str) -> Option<&Entry> {
        self.runtimes.iter().find(|entry| entry.id == id)
    }

    /// The entry of id `id`, a runtime or a model, and which.
    #[must_use]
    pub fn entry(&self, id: &str) -> Option<(Kind, &Entry)> {
        self.runtime(id)
            .map(|entry| (Kind::Runtime, entry))
            .or_else(|| self.model(id).map(|entry| (Kind::Model, entry)))
    }

    /// Every entry, the runtimes first, then the models, each in the registry's order.
    pub fn entries(&self) -> impl Iterator<Item = (Kind, &Entry)> {
        let runtimes = self.runtimes.iter().map(|entry| (Kind::Runtime, entry));
        runtimes.chain(self.models.iter().map(|entry| (Kind::Model, entry)))
    }

    /// The GPU runtime, ONNX Runtime with `DirectML`.
    #[must_use]
    pub fn gpu(&self) -> Option<&Entry> {
        self.runtime(GPU_RUNTIME)
    }

    /// The versions of the models of a photo's analysis ([`ANALYSIS_MODELS`]) in the registry
    /// that the engine is built with, by id: what the key of an analysis holds (§13.2.4), so
    /// that an analysis made by other models is never taken for one of these.
    #[must_use]
    pub fn analysis_versions() -> BTreeMap<String, String> {
        let registry = Registry::builtin();
        ANALYSIS_MODELS
            .iter()
            .filter_map(|id| {
                registry
                    .model(id)
                    .map(|entry| ((*id).to_owned(), entry.version.clone()))
            })
            .collect()
    }
}

impl Entry {
    /// Its file named `name`.
    #[must_use]
    pub fn file(&self, name: &str) -> Option<&File> {
        self.files.iter().find(|file| file.name == name)
    }

    /// Whether every file of it has its SHA-256 pinned, so that it can be downloaded.
    #[must_use]
    pub fn pinned(&self) -> bool {
        self.files.iter().all(|file| file.sha256.is_some())
    }

    /// Its files that run: those that are not licence texts.
    pub fn running_files(&self) -> impl Iterator<Item = &File> {
        self.files.iter().filter(|file| !file.is_licence())
    }

    /// Its licence texts, notices and model cards.
    pub fn licence_files(&self) -> impl Iterator<Item = &File> {
        self.files.iter().filter(|file| file.is_licence())
    }
}

impl File {
    /// Whether it is a licence text, a notice or a model card.
    #[must_use]
    pub fn is_licence(&self) -> bool {
        self.role == Some(Role::Licence)
    }
}

/// Whether `name` may be a folder or a file of its own under the data root: not empty, no
/// separator of folders, not `.` or `..`, not a part, and nothing that Windows refuses in a name.
fn plain_name(name: &str) -> bool {
    let refused = |c: char| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    };
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(refused)
        && !std::path::Path::new(name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("part"))
}

/// Whether `text` is a SHA-256 as the registry writes one: 64 lowercase hexadecimal digits.
fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
